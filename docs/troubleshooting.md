# Troubleshooting

## Common problems

**`mallee: command not found`**
: The folder it's in isn't on your PATH. Add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` or `~/.bashrc` and open a new terminal.

**An old version keeps starting**
: Run `mallee version`. It lists every mallee on your PATH; the first one wins. Remove the others, or move the right folder earlier in PATH.

**"its screen needs a terminal"**
: Mallee was started from a script or a pipe. Run it in a terminal window. From scripts, `mallee sub`, `mallee thread` and `mallee memory` still work.

**"tmux: command not found"**, or mallee won't start
: Install tmux: `brew install tmux` or `sudo apt install tmux`.

**Keys don't reach mallee**
: Mallee uses **Ctrl+Q** and **Ctrl+Z** as prefixes. If your terminal or your own tmux takes them, change `prefix` and `workspace-prefix` in `keys.toml` ([Customize](customize.md#keys)). Inside a mallee shell tab, **Ctrl+Q** twice sends a real Ctrl+Q.

**An agent doesn't show as working or waiting**
: Its hooks may be missing or blocked. Run `/mallee-hooks` in mallee, or `mallee hooks status`. Then `mallee hooks on` and restart that agent.

**An agent seems stuck**
: **Ctrl+L** shows whether it's waiting on you. **Ctrl+Q** then **V** shows its own screen. **Esc** stops its current turn.

**The agent exited**
: **Ctrl+Z** then **R** reconnects.

**I lost what I was typing**
: **Ctrl+Z** then **D** recovers drafts, even after a crash. It never sends them.

**"Delivery unconfirmed"**
: Mallee couldn't tell whether your message arrived. Look at the agent's own screen (**Ctrl+Q** then **V**) before sending it again. **Enter** sends what you typed since. The earlier message isn't sent again; **Ctrl+Z** then **D** brings it back.

**Another machine shows "Not checked" or an error**
: Run `mallee machine check <name>`. The SSH host must work without a password prompt, and both ends need the same version of mallee. If the folder is wrong, use `mallee machine map`.

**`mallee update` fails**
: There may be no newer release yet, or the download failed its checksum. Try again later, or [install again](install.md).

## Questions

**Does mallee send my code anywhere?**
: No. Mallee runs on your computer and reaches only the machines you add over SSH, and GitHub when you run `mallee update` (and, in Kitty, `gh` for your avatar). Your agents talk to their own providers, as they do without mallee.

**Does it replace Claude Code or Codex?**
: No. It runs them. You still need them installed and signed in.

**What happens when I close the terminal?**
: Nothing stops. Agents and jobs keep running in tmux until you `/stop` them or run `mallee stop`.

**Does it push or open pull requests?**
: Never. It prints `gh pr create` lines for you to run.

**Can I use it inside my own tmux?**
: Yes. Mallee runs its own private tmux session and leaves yours, and its bindings, alone.

**Windows?**
: Not yet. macOS and Linux only.

## Getting help

[Open an issue](https://github.com/built-by-koalas/mallee/issues) with what you ran, what you expected, and what `mallee version` prints.
