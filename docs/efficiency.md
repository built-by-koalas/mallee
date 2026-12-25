# Measuring subscription efficiency

Run the accounting baseline from the checkout with a built Mallee binary.

```sh
python3 tests/efficiency.py target/debug/mallee fixtures
```

The five cases replay synthetic response records through the real Usage reader in a temporary home. They cover a follow-up, a fresh helper, a failed build with a retry, an independent review and an interrupted handoff. Token totals and coverage are checked against hand sums. The outcomes, durations and speeds here are fixture inputs. These cases test accounting only.

## Measure ordinary work

Choose a single Codex rollout containing response-level usage records. Record the starting and ending Unix seconds, revision and outcome from your checks. Use a task label that contains no private material. Keep the output local.

```sh
python3 tests/efficiency.py target/debug/mallee live "$rollout" \
  --window "$start" "$end" --task "$task" --revision "$(git rev-parse HEAD)" \
  --attempts 1 --outcome pending
```

The window includes the start and excludes the end. Use a completed interval in the last 30 days. The reader copies only measurement fields into disposable files. No model is invoked. The report labels this as a live session window. If multiple tasks shared it, retain it as a session measure. Use `mallee usage --tasks` to reconcile known assignments.

Mark a result accepted only after the required checks pass. Use failed, interrupted or pending otherwise. Count the first attempt plus every retry. Rework counts attempts beyond the first. The outcome and number of attempts are supplied by the operator. Speed is the recorded service tier, or unknown. Coverage counts replies with enough information for the cache ratio, among the records actually observed.

Compare like tasks at the same revision, model and speed with the same verification requirements. Keep all retries. Report acceptance, rework and elapsed seconds alongside token deltas. Cache reads are included in the total. A smaller prompt or higher cache share alone cannot establish subscription savings. The report leaves quota delta unknown because account activity can include other sessions.

## Send a factory check to a manager

Use `mallee factory report <run>` to read the last recorded check in workflow order. Its first line names the job, the exit status or interruption, and the number of passing lines omitted. Use `mallee factory report <run> <job> --raw` to retrieve that same check after a retry. Set `MALLEE_COMPACT_REPORTS=0` to always get full output.

For a completed Rust test suite the short form drops ordinary passing test names when that saves space. Failure details and warnings remain in place. Unrecognized and interrupted output stays whole. The source is the private redacted log already captured by the factory, subject to terminal scrollback limits. The command never reruns a check or changes live output.

The run folder under the repository’s common Git directory contains `mallee/factory/<run>/reports.jsonl`. Each successful delivery appends a receipt with the job, time, exit, mode, omitted lines, source bytes and delivered bytes. For a comparison, add every delivery including expansions. These are bytes sent to the caller. Whether a model consumed them and how many tokens it used remain unknown.

## Controls and decisions

Use the `[efficiency]` section of your existing Mallee configuration. User defaults live in `$XDG_CONFIG_HOME/mallee/config.toml` (normally `~/.config/mallee/config.toml`). Project settings live in the common Git directory under `mallee/config.toml`. Linked worktrees share these settings.

```toml
[efficiency]
enabled = true
compact_reports = false
```

A false `enabled` at either scope switches off automatic reductions. Otherwise a project setting for `compact_reports` overrides the user default. Both switches default to true. An unreadable setting falls back to full reports. `--raw` and `MALLEE_COMPACT_REPORTS=0` take precedence for a single report or process. Changes apply on the next request. This optimization schedules no background jobs and cannot recall output already delivered.

Press **e** in terminal Usage or expand **Efficiency decisions** in browser Usage. The views read receipts for saved local projects on demand. The terminal and `mallee factory decisions` include the current checkout as well. The ten newest entries show the job, action, delivered bytes and reason. Use the job’s first eight characters as the run ID to retrieve the full report. A receipt never approves a request. Questions remain in Inbox, and the factory keeps its explicit model choice across restarts.

## Reuse a local result

Run `mallee context read src/main.rs` or `mallee context grep "fn run" src/main.rs src/context.rs` from a checkout. Paths are relative to its root. Keep the JSON result and its stamp together. For the same request use `mallee context read --since "$stamp" src/main.rs` or `mallee context grep --since "$stamp" "fn run" src/main.rs src/context.rs`.

An unchanged response includes the source paths, a renewed stamp and the age in seconds of the reference supplied. Reuse your original result only when `unchanged` is true. Without that original, omit `--since`. No results are stored by Mallee. Each request opens the current files under the checkout reader’s permission rules and checks their contents again. A hit saves repeated context and search formatting, not disk reads.

Search is a case-sensitive literal match in 1–16 explicitly listed files, including eligible untracked files. One request accepts up to 4 MiB of UTF-8 text and 10,000 matching lines. Other searches and all build or test commands keep their usual execution path. Set `local_reads = false` under `[efficiency]` to always return the full result.

## Project discoveries

```sh
mallee context discoveries add file --for codex,claude src/main.rs
mallee context discoveries add tests --for codex src/main.rs tests/factory.rs
mallee context discoveries list
mallee context discoveries rm "$id"
```

A `file` record confirms the presence and fingerprint of a readable text source. `entry`, `tests` and `all_entries` are hypotheses about entry points, related tests or an exhaustive list of entry points. A matching fingerprint never proves an interpretation. Inspect the sources before relying on them. Use one to eight checkout-relative paths, each at most 4 MiB. Submit the same claim and recipient set again to renew it. The command prints its identifier.

Records live in the common Git directory under `mallee/discoveries.json`. Each holds the kind, paths, permitted providers, observation time, revision and evidence fingerprint. The file stores no free-form notes, source text or chat. The list rechecks the current worktree. Source edits, lost access, a different revision or seven days of age require verification again. An exhaustive claim also depends on the visible file list, including eligible untracked paths. Remove a record to revoke it for future use.

### Source briefs

Preview with `mallee context brief codex Review main`. Local helpers receive
up to six current discovery paths matching the task by path or filename stem.
Only recipients named with `--for` qualify. Local edits are flagged, and the
helper must check actual behavior. Removing the record revokes subsequent use.
Set `sharing = false` under `[efficiency]` or start with `--no-brief`.
Use `mallee sub start claude --independent Review main` for a new conversation
without a prior investigation. Briefs never include a peer's diagnosis.
Fresh model handoffs keep the outstanding work and rebuild the source list.
Explicit conversation transfers still share the conversation you select.
Remote, plan, fork and image-argument starts omit automatic source briefs.

### Stable briefs

Local helper tasks with eligible evidence start with the same verification
instruction, then the original task, then unique source paths and local state.
Use `stable_context = false` in `[efficiency]` for the task-first layout.
No relevant sources means no extra instructions. Run `python3 tests/discoveries.py
target/debug/mallee` to compare both layouts in the offline efficiency harness.
Shared prefix bytes measure text only. They cannot establish a cache hit.

| Provider | Terminal | Protocol |
|---|---|---|
| Claude | Native memory hook when installed | Append system prompt unless the hook provides memory |
| Codex | Native CLI settings and instructions | Developer instructions |
| Grok | Existing CLI rules | ACP session rules |
| OpenCode | Installed memory hook | Hook or first task |
| agy | First task | First task |
| Pi | Native terminal | Unavailable |

The source list is optional task data. Mallee selects it on demand and leaves
native tool sets, permissions, hooks, effort and model choices intact. None
of these paths offers a verified equivalent way to defer individual native tools.

### Choosing a helper

`mallee sub start codex "Retest #22"` prefers a ready helper on the same
revision with the same task, then the same issue number. Only the first
80 characters of the previous task are available. Unrelated or stale work
gets a new thread. Missing revision or task evidence keeps the old idle
ordering. No requests are sent to keep helpers warm.

Use `--new` for a new thread or `--independent` to also exclude the reviewer
from future automatic reuse. Set `reuse = false` under `[efficiency]` to
always start fresh. To direct a follow-up, use `mallee sub ask NAME TASK`.
Choose `--from THREAD` for a native fork or conversation transfer, or
`--fresh-from THREAD` for a short handoff. These transfers require an explicit
thread choice. Automatic selection never opens an arbitrary archived thread.

### Overlap and ownership

An ordinary start can suggest a working sibling on the same issue or exact
short task. A filename alone never assigns work. `--no-overlap` dismisses
the hint. Set `overlap = false` under `[efficiency]` to silence hints.

For a shared investigation use `mallee sub start codex --coordinate "Check #42"`.
If a matching helper is already working, Mallee returns its ID and wait
command. This requires an identical single-line task shorter than 80 characters,
revision, provider, model, effort, mode and protocol selection. Otherwise the
ordinary start proceeds. This checks existing work, without reserving future
starts. Use `--independent` for reviews or `--new` to force another helper.
Set `coordination = false` to reject coordinated starts. Discovery recipient
permissions and `sharing` still apply independently.

### Manager events and verified dependencies

Use `mallee factory events RUN --follow` for newline-delimited JSON. Omit
`--follow` for one snapshot. A reconnect repeats the current state. Each
change includes the current step, commit, latest attempts, check results and
outstanding decision. A helper permission sets `needs_person` even if the
factory has no question of its own. Open the Inbox to answer. The stream
coalesces intermediate updates and never acknowledges a question or starts work.

The confirmed workflow owns dispatch. Put verification in a tests gate before
the dependent agent step. For a heavy check declare its actual argv as
`["mallee", "queue", "--", "sh", "suite.sh"]`. Queue waiting counts toward
the check timeout. A step waits for a helper slot in its worktree and rechecks
proof before starting. If the slot disappears during launch the run pauses.
Use `mallee factory open RUN` to recover a stopped carrier. An uncertain launch
requires reconciliation in the Inbox. Never start another copy from an event.

### Subscription routing

For local ask-mode helpers, `mallee sub start codex --mode ask --independent
--route review "Check #42"` permits a switch only under a matching project
rule in the common Git directory's `mallee/config.toml`. Example for a team
that considers these review settings equivalent and has verified that its
local Claude CLI uses a subscription

```toml
[routes.review]
primary = "codex"
independent = true
quality = "high"
subscriptions = [{agent = "claude", model = "opus", quality = "high"}]
```

The quality labels are your approval of equivalence. Mallee checks exact
labels and existing model rules. Only Codex and Claude default accounts are
eligible. A switch needs a current account-wide limit on the primary and
positive remaining capacity on all applicable reported alternative windows.
Observations over five minutes old or without a future reset cannot justify
moving work. Explicit models, effort, speed and held primary models stay put.
The CLI explains its selection. Omit `--route` or set `routing = false` in
`[efficiency]` to retain ordinary selection.

Mallee does not add API credentials or switch to an API billing path. Known
API key or endpoint overrides disqualify the alternative. The project owner
must verify local provider billing before listing a subscription. The CLI
cannot independently verify billing configured inside a provider.

### Refused turns

`mallee sub wait` reports the provider's limit and reset when known. A
refused helper retains its task and is excluded from automatic reuse. This
is a hold on its existing pane, without a timed resend. Wait for capacity,
inspect the work, then use `mallee sub ask NAME ...` on that helper. Cancel
with `mallee sub stop NAME`. Factory steps stay under the factory Inbox.

`mallee sub recover NAME` checks for pending delivery, permissions, jobs and
local edits. Keep near-complete work on the original helper. Reconcile edits,
commits and external command effects before authorizing a transfer. If the
checkout and transcript can be verified, the command prints a checkpoint ID.
Only the person can use `--to AGENT:MODEL --checked ID` to override the model
and request a short handoff. Unknown or exhausted target capacity keeps work
on the original helper. An interrupted transfer is never retried automatically.
Inspect both threads before taking any further action.

### Background learning

`mallee context learn` builds a local path-to-discovery index on demand.
`mallee context learn ID` is a single low-priority job for a valuable,
current discovery with multiple source paths approved for Claude. It never
runs merely because a reset is near. No daemon is installed. Example project
settings for a verified subscription

```toml
[efficiency]
proactive = true

[learning]
claude_subscription = true
model = "sonnet"
reserve = { "5 hours" = 25, week = 40 }
max_input_bytes = 512
max_cost_usd = 0.04
```

Every applicable reported window needs a reserve percentage and a current
reading. Missing, conflicting or stale readings pause admission. Work queues
behind another learning job and rechecks policy and foreground activity
before spending. Disable proactive work to prevent queued calls. An existing
call may finish. The input cap covers Mallee's prompt. Claude receives a
one-turn limit and the CLI budget cap. Verify your provider's subscription
and extra-usage settings before enabling it.

Only the discovery kind and paths go into the request. The summary is a
suggested first source, stored as a zero-based index on the original record.
It is withheld when evidence expires. Reverify stale claims before selecting
them. Background receipts live in the Git common directory under
`mallee/learning/usage.jsonl`. An unmatched start means usage is unknown.

### Context evaluation

Group comparable routine read-only tasks with `--low-risk docs`, for example
`mallee sub start codex --mode ask --model MODEL --low-risk docs "Read guide.md"`.
Use a real model name. Only immediate protocol or headless starts with relevant
approved sources participate. Queued, independent, comparison and factory
starts retain the normal layout. No extra provider request is made.

The printed observation ID accepts a complete list of operator-assessed
attempts in order, for example `mallee context outcome ID diagnostics accepted`.
Use `accepted`, `failed`, `diagnostics`, `verification`, `rework`, `permission`
or `interrupted`. Later reports may append attempts and cannot erase history.
Records in the Git common directory's `mallee/evaluation/context.json` store
the strategy version, cohort hash, baseline, actual layout, bytes and outcomes.
The cohort includes the group, agent, model, effort and protocol selection.

Set `experiments = true` under `[efficiency]` to allow a layout trial after
five straight single-attempt acceptances in the same cohort. After a trial
another five baseline acceptances are needed. Any outstanding report, retry
or regression holds that cohort at baseline. Switching experiments off keeps
baseline reporting available. No model, reasoning, tool or check is changed.
These observations do not establish provider cache or quota savings.
