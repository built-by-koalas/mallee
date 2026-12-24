#!/usr/bin/env bash
# A warm incremental build, selected answer/mode/typing tests, and four private
# terminal scenes. Does not cover all agents, layouts, browsers, platforms,
# permissions, recovery races, release packages or real signed-in agents.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/mallee-quick.XXXXXX")
unset TMUX TMUX_PANE
export TMUX_TMPDIR="$tmp" MALLEE_MUX_TMUX_SOCKET="$tmp/mux.sock"
export MALLEE_TEST_LAYOUT=chat
cleanup() {
  jobs -pr | xargs -r kill 2>/dev/null || true
  wait 2>/dev/null || true
  [ ! -S "$MALLEE_MUX_TMUX_SOCKET" ] || tmux -S "$MALLEE_MUX_TMUX_SOCKET" kill-server 2>/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP

started=$(date +%s)
build_at=$started
cargo build --locked -p mallee --bin mallee >"$tmp/build.log" 2>&1 || { cat "$tmp/build.log"; exit 1; }
cargo test --locked -p mallee -p mallee-driver -p mallee-threads --lib --bins --no-run >"$tmp/compile.log" 2>&1 || { cat "$tmp/compile.log"; exit 1; }
echo "build: $(($(date +%s) - build_at))s"
target=${CARGO_TARGET_DIR:-target}
bin="$(cd "$target" && pwd)/debug/mallee"

one_rust() {
  local package=$1 target_kind=$2 name=$3 output
  output=$(cargo test --locked -p "$package" "$target_kind" "$name" -- --exact 2>&1) || { printf '%s\n' "$output"; return 1; }
  printf '%s\n' "$output" | grep -Eq 'test result: ok\. [1-9][0-9]* passed' || { printf '%s\n' "$output"; return 1; }
}
drivers() {
  one_rust mallee-driver --lib asks::tests::no_key_takes_another_choice_than_the_one_picked || return 1
  one_rust mallee-driver --lib agents::tests::an_agent_started_again_keeps_the_mode_its_screen_shows || return 1
}
threads() {
  one_rust mallee-threads --lib claude::tests::questions_asked_together_keep_their_order_their_choices_and_whose_words_an_answer_is || return 1
}
answers() {
  one_rust mallee --bin=mallee plan_comments::a_question_is_answered_only_by_a_choice || return 1
  one_rust mallee --bin=mallee plan_comments::no_key_or_click_answers_a_question_that_was_not_on_the_screen || return 1
  one_rust mallee --bin=mallee plan_comments::words_typed_at_an_approval_never_answer_it || return 1
  one_rust mallee --bin=mallee sub::tests::only_a_shown_permission_mode_allows_reuse || return 1
}
permission() {
  PYTHONPATH=tests python3 -c 'from approvals_terminal import confirm; from tui_terminal import isolated; isolated(confirm)' "$bin"
}
timed() {
  local name=$1 start status=0
  shift
  start=$(date +%s)
  "$@" >"$tmp/$name.log" 2>&1 || status=$?
  echo "$name: $(($(date +%s) - start))s (exit $status)"
  if [ "$status" -ne 0 ]; then cat "$tmp/$name.log"; fi
  return "$status"
}

timed driver drivers & p1=$!
timed threads threads & p2=$!
timed answers answers & p3=$!
timed permission permission & p4=$!
timed new-card python3 tests/unseen_yes.py "$bin" thread_enter_just & p5=$!
timed message python3 tests/second_task.py "$bin" given_while_the_first_is_typed & p6=$!
timed stop-resume python3 tests/words_terminal.py "$bin" ends & p7=$!
failed=0
for pid in "$p1" "$p2" "$p3" "$p4" "$p5" "$p6" "$p7"; do wait "$pid" || failed=1; done
echo "total: $(($(date +%s) - started))s"
exit "$failed"
