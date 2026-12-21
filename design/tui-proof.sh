#!/bin/sh
# The real TUI beside its design frame, at the three sizes the design is drawn for.
#   design/tui-proof.sh <layer> <design-frame> <scene>…   e.g. design/tui-proof.sh l1 tui-sidebar home
# Writes /tmp/tui-proof/<layer>/<scene>-<size>.png and <frame>.png (the design's shot, when it has one).
# Every capture runs in a private tmux server with a made-up home (design/screens.py).
set -e
# Never the person's tmux: no inherited server, and any fallback lands in a folder of its own.
unset TMUX TMUX_PANE
TMUX_TMPDIR=$(mktemp -d /tmp/tui-proof-tmux.XXXX); export TMUX_TMPDIR
trap 'rm -rf "$TMUX_TMPDIR"' EXIT
layer=$1 frame=$2; shift 2
out=/tmp/tui-proof/$layer
mkdir -p "$out"
cargo build -q
for size in 160x48 100x30 80x24; do
  tmp=$(mktemp -d)
  MALLEE_SCREENS_LOGOS=1 MALLEE_SCREENS_SIZE=$size MALLEE_SCREENS_OUT=$tmp python3 design/screens.py target/debug/mallee "$@"
  for f in "$tmp"/*.png; do [ -e "$f" ] && mv "$f" "$out/$(basename "$f" .png)-$size.png"; done
  rmdir "$tmp"
done
case $frame in
  tui-*) target/debug/mallee design shot tui "$frame" --out "$out/$frame.png" || echo "no frame $frame in design tui yet" ;;
  *) cp "/tmp/mac-design/mac-simple/$frame.png" "$out/" 2>/dev/null || echo "no shot $frame" ;;
esac
echo "$out"
