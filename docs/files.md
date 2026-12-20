# Files

Mallee keeps its settings in `~/.config/mallee`, or `$XDG_CONFIG_HOME/mallee` if that's set, on the computer running it.

| File or folder | Holds |
| --- | --- |
| `tui.toml` | Layout, buttons and how tools show. See [Customize](customize.md#layout) |
| `keys.toml` | Your key bindings. See [Customize](customize.md#keys) |
| `places.toml` | Names for new worktree folders. See [Worktrees](worktrees.md#name-folders-after-places) |
| `popups/` | Your popups |
| `memory.json` | What [memory](conversations.md#memory) holds |
| `agent/` | koala's own working folder |
| `terminal-drafts/` | Unsent drafts, private to you, until sent or cleared |
| `tui.undo.json` | The last layout save, for undo |

Elsewhere:

| Where | Holds |
| --- | --- |
| `~/.local/share/mallee` (or `$XDG_DATA_HOME/mallee`) | Mallee's own records |
| `~/.cache/mallee` (or `$XDG_CACHE_HOME/mallee`) | Cache; safe to delete |
| `.mallee/popups/` in a repository | That project's popups |
| The repository's Git folder | Its reviews and notes, shared by every worktree |
| Your agents' settings, such as `~/.claude/settings.json` | Mallee's hooks; `mallee hooks off` takes them out |

`mallee layout show` and `mallee keys show` print the exact paths on your computer.

## Environment variables

| Variable | Does |
| --- | --- |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` | Move the folders above |
| `MALLEE_IMAGES=blocks` | Draw images with characters, for terminals without image support |
| `MALLEE_AVATAR` | An image file to use as your picture |
| `MALLEE_BIN` | Where the install script puts mallee (default `~/.local/bin`) |

Popups are given `MALLEE_ROOT` (the checkout), `MALLEE_AGENT` and `MALLEE_POPUP`.
