# Customize

Everything here is kept in `~/.config/mallee` (or `$XDG_CONFIG_HOME/mallee`) on the computer running mallee. Mallee reloads a change while running, and keeps its old settings if a file has a mistake.

## Layout

Press **Ctrl+Z** then **,** (or `/layout`, or **Ctrl+K** and `settings`). **Tab** moves between the pages: Window, Canvas, Chat and Questions. **↑** **↓** pick a setting, **←** **→** change it, and you see the result as you go. **/** searches every page. **Enter** saves; **Esc** throws the preview away. **u** undoes the last save.

![Layout settings](screens/layout.png)

You can also ask an agent: *"Put the sidebar on the right and keep Chat quiet."* It uses the same command you can run yourself:

```sh
mallee layout set sidebar right width 100
mallee layout set background solid          # black (the default), transparent or solid
mallee layout set theme light               # dark (the default), or light for a light terminal
mallee layout set chat.thoughts hidden chat.output-lines 6
mallee layout show                          # the current settings and the file's path
mallee layout undo
```

### What a tab shows

The **Window** page also sets what each tab in the top row shows: its state sign, agent, number, project and machine, how long its title may be, and whether **+ New tab** is there. From a shell:

```sh
mallee layout set tabs-number true tabs-project true tabs-width 20
mallee layout set tabs-machine always       # another (the default: only other machines), always or off
mallee layout set tabs-new-button false     # Ctrl+Q then C still works
```

### An example `tui.toml`

```toml
mode = "canvas"              # or "chat"; Ctrl+N switches
sidebar = "right"            # left, right
sidebar-open = true
sidebar-width = 32           # 24–80, or 0 for automatic
tabs = "top"                 # top, bottom, hidden
tabs-state = true            # show state sign (◆ ● ✓ ✕) on each tab
tabs-agent = true            # show the agent's name after the title
tabs-number = false          # show the tab number for Ctrl+Q 1–9
tabs-project = false         # show the project before the title
tabs-machine = "another"     # another, always or off
tabs-width = 25              # longest title: 10–40, or 0 for all of it
tabs-new-button = true       # show + New tab at the right end
background = "black"   # black, transparent (your terminal's own) or solid (dark grey)
theme = "dark"         # light: dark words on light grounds, for a light terminal
width = 100                  # thread width; 0 (the default) for full width, prose still wrapping at 100
centered = true
vim-keys = false             # true: Esc at rest is vim's normal mode
accent = "#68b3ae"

[canvas]
tools = "folded"             # folded, expanded, hidden
thoughts = "hidden"

[chat]
tools = "expanded"
output-lines = 3             # up to 8

[questions]
confirm = true               # preview a choice before sending it
notes = "focused"            # all, or focused on the selected choice
rows = 8                     # 6–40, or 0 for automatic
```

## Add your own buttons

Each `[[buttons]]` in `tui.toml` adds a button to **Ctrl+Z** (the first nine, by number) and **Ctrl+K**. Give it a label and one of `send`, `action` or `run`:

```toml
[[buttons]]
label = "Compact"
send = "/compact"        # a message, or any /command, mallee's or the agent's

[[buttons]]
label = "Tools"
action = "tools"         # a workspace action from keys.toml

[[buttons]]
label = "Tests"
run = "cargo test"       # a job in this checkout; its output opens
```

## How tool calls show

Each tool can be shown `folded`, `expanded` or `hidden`, or its output as `text`, `markdown` or `diff`, separately in Canvas and Chat. A rule for one agent's tool wins over the tool name, which wins over the mode's `tools`:

```sh
mallee layout set canvas.tool.claude:Edit expanded
mallee layout set canvas.tool.claude:Edit inherit     # remove the rule
```

To find a tool's name, look for `name` in `mallee thread show <id> --last 20 --json`.

## Keys

**F1** searches the current keys. `mallee keys show` prints them all, with the file's path; copy what you want to change into `keys.toml`, then check it with `mallee keys check`.

```toml
prefix = "ctrl-q"             # the tabs and panes menu
workspace-prefix = "f6"       # the workspace menu, Ctrl+Z by default

[panes]
sidebar = "s"                 # Ctrl+Q then s

[workspace]
layout = "i"                  # F6 then i

[worktrees]
new-worktree = "c"

[terminal]
ctrl-y = "ctrl-r"             # Ctrl+Y now opens review
ctrl-r = "none"               # and Ctrl+R does nothing
```

- Put `prefix` and `workspace-prefix` above every section. Choose keys your terminal passes through; `"none"` turns one off.
- `[panes]` and `[workspace]` set the second key after each prefix. Digits after **Ctrl+Q** pick tabs.
- `[sidebar]`, `[worktrees]`, `[layout]` and `[questions]` apply only while that part has focus. A list gives an action several keys.
- `[terminal]` maps a key you press to the key mallee should receive.

See [Keys](keys.md) for every default.

## Images and your picture

In Kitty, mallee shows images, the agent icons and your GitHub avatar (when `gh` is signed in). Set `MALLEE_AVATAR` to an image file to use your own picture, or `MALLEE_IMAGES=blocks` to draw images with characters in other terminals.

### New layout

The Window page has a **New layout** switch shared by the terminal and browser.
It starts off. Enable it with `mallee layout set new-layout true` or disable
it with `mallee layout set new-layout false`. Editing another setting in a
fresh configuration does not add this line. Before going back to a version
that predates the switch, remove the entire `new-layout` line from
`tui.toml`. Older versions reject unknown settings even when set to false.

Open **Settings** from the sidebar or press **Ctrl+Z** then **,**. Type a filter such as `notices.asks` to find the switch for questions. **↑** and **↓** select a setting. **←** and **→** change it. **Esc** closes Settings. Changes apply to the shared file immediately. Clear the filter to find **Undo last change** when available.

![Terminal Settings with the Window page selected](screens/frame-settings.png)

## Popups in New layout

Use `mallee popup open type` for the built-in typing game. Executable files in a checkout's `.mallee/popups/` take precedence over your own in `~/.config/mallee/popups/` and the built-in game. The extension runs in that checkout, with `MALLEE_ROOT`, `MALLEE_AGENT` and `MALLEE_POPUP` set.

Opening a project popup asks for confirmation first. Review the executable before agreeing. Approval applies to that checkout, name and SHA-256. Changing even one byte requires a new approval. Mallee runs a private copy of the reviewed file, so use MALLEE_ROOT for paths to project resources. The executable has your account's access. Its dependencies and the rest of the project can change separately.

### Notices in New layout

The defaults in tui.toml are

```toml
[notices]
asks = true
failed = true
done = true
out = false
```

For instance, `mallee layout set notices.done false` silences completions while keeping questions and failures. Outside notices require a separate opt-in. They must never include the question.
