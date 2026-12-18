# Working across checkouts

Run `mallee` in a repository to talk to the coordinator. Its conversation
header shows the agent's name and starting folder, usually
`~/.config/mallee/agent`. **Project** identifies the checkout used for Review,
new terminals and worktrees. Narrow windows prioritize the agent folder.

To work directly in the checkout, use `mallee --here` or choose an agent from
**+ New tab**. Use `mallee claude --new` for a fresh Claude session there.
The sidebar groups worktrees under each project. Each worktree has its own
agents, terminals and background commands.
**Ctrl+L** or **/inbox** goes to work that needs your attention across worktrees.

## Terminal projects and worktrees

Press **Ctrl+Z** to open the **Projects & tools** popup. Click an action or press
**W** to switch worktrees, **N** to create one, **V** to review the current
checkout, or **J** to see its jobs. **Esc** closes the popup.

Use the links at the top of the sidebar to browse projects or worktrees.
Set `projects = true` in `~/.config/mallee/tui.toml` to keep the project
list in the sidebar too. **Ctrl+Q then E** focuses the sidebar. **Esc**
returns to the composer.

Click the remote status or press **Ctrl+W** to see machines and checkouts.
**R** refreshes the results. Use **↑/↓**, **Page Up/Down**, **Home/End** or
the mouse wheel to scroll the list under the fixed status line. **Enter**
opens a selected checkout. Long messages wrap under the machine name.
The same checkout stays selected across refreshes and resizes as long as
it is still listed. **Not checked** means there is no SSH result.

Press **Ctrl+Z then P** or enter `/projects`. Use **a** to open a folder,
**/** to filter, arrows or **j/k** to select, and **Enter** to inspect its
checkouts. **Home**, **End**, **Page Up** and **Page Down** move through
long lists. In a path, branch or search field, use **Left** and **Right** to
edit, **Ctrl+W** to erase a word or **Ctrl+U** to clear the field.

**f** forgets an inactive project from Mallee’s recent list on this
computer. Its files stay on disk.

On a screen 90 columns or wider, the list is a page: each project says how it
stands (its threads, when it was last at work, what is running) and the
highlighted project's threads sit beside it, pinned first. Press **Tab** to move
to the threads, **Enter** to open one, **a** to archive it or bring it back,
**p** to pin it, and **Tab** again to return to the projects. Archived threads
fold into **Archived** at the bottom; press **Enter** on it to show them.

On a new conversation, **Left** and **Right** choose an agent. When the
sidebar is closed, recent threads appear below the writing line in Canvas
and above the composer in Chat. Click a thread to resume it.

With an empty draft, **Tab** opens the model picker. **Tab** and **Shift+Tab**
switch agents. **↑/↓** select a model and **←/→** change effort when the model
offers a choice. Type to search across agents. **Enter** or a click applies the
selection. **Esc** returns to your draft.

Press **Ctrl+Z then W** or enter `/worktrees` to browse the current project.
From the sidebar, **w** starts at the highlighted project or checkout.
**Enter** opens a checkout
in this terminal. If you have other panes in this tmux window, Mallee opens
the checkout in a new window and leaves the old panes together. Private drafts
stay in the original checkout. Return and press **Ctrl+Z then D** to recover
the draft. Finish slash commands and queued messages before switching.
**r** refreshes Git status and agents. **Esc** clears a filter or goes back.

In standalone mode, select a starting branch and press **n**. Type the new
branch name, check the destination and press **Enter** to create it. The new
row stays selected. Press **Enter** again to open it. Press **d** to inspect
removal. Only a clean, inactive checkout can be removed. Type `remove` to
confirm. Its branch stays.

### Set a project branch prefix

In **Projects** or **Worktrees**, highlight a project or checkout and press
**p**. Enter a prefix including its separator, such as `team/` or `fix-`.
**Enter** saves it, **Esc** cancels and **Ctrl+U** then **Enter** clears it.
From a shell, use `mallee worktree prefix team/` to set it,
`mallee worktree prefix` to read it or `mallee worktree prefix --clear` to
disable it for this project. The setting is shared by the repository’s
linked checkouts.

With `team/` set, typing `fix/login` previews the Git branch `team/fix/login`
and folder `<repo>.fix-login`. New stack layers also use the prefix. Mallee
keeps an already prefixed name and respects an exact existing local or
`origin` branch. Existing branches keep their names.

### Name checkouts after places

In standalone Mallee, add a list to `~/.config/mallee/places.toml` (or
`$XDG_CONFIG_HOME/mallee/places.toml`).

```toml
names = ["sydney", "perth", "canberra"]
```

Mallee tries the names in order, then `sydney-2`, `perth-2` and so on.
Use letters, digits, underscores and hyphens, starting with a letter or digit.
Mallee lowercases names. The folder preview is an estimate until creation.
The destination machine chooses the name for a remote checkout.
With no file or an empty list, new folders use the branch name. Changing
the list leaves existing folders and branches alone.

### Branch stack

Press **Ctrl+Z then S** or enter `/stack` to open the stack on its own page.
**Esc** returns to your conversation and draft. The sidebar, stack page and
`mallee stack` list branches base first. **●** marks the checked-out branch.
The sidebar previews up to three branches. **Show all** expands the list.
**on #2** means that branch builds on branch 2, even in a fork.

Use **↑/↓**, **Page Up/Down**, **Home/End** or the mouse wheel to move
the **›** selection. The checkout stays put until you press **Enter** or
click a branch row. A branch checked out elsewhere opens in that worktree.

- **n** adds a layer on the checked-out branch. **i** inserts it between
  that branch and its existing children. To give a new layer its own
  worktree, run `mallee stack new checkout --worktree` from the parent.
- **r** restacks the current stack, rebasing layers onto their parents.
- **p** shows and copies the current stack’s `gh pr create` commands in
  order. Mallee leaves pushing and opening pull requests to you.
- **v** reviews the selected branch against the parent named in its row.
- **x** twice takes the selected layer out of the stack. Its Git branch
  stays and its children move onto its parent.

Run `mallee stack --help` for the command-line equivalents.

### Create and open in one step

Press **Ctrl+Z then N**, enter `/worktree` or type `/worktree fix/login`
to fill in the branch. In the sidebar, **n** uses the highlighted project
or branch. **Tab** or **↑↓** moves through fields. **←→** changes a choice
or moves the cursor in text. **Esc** cancels without disturbing your draft.

- **From** starts at the project base unless you choose another checkout.
- **On** defaults to this computer. A remote machine needs Mallee and a copy
  of the repository at the same relative path under your home folder.
- **With** defaults to Mallee locally. Choose an agent to give it an optional
  first task, or **shell** to run an optional command in the new folder.
  These are separate fields. **Enter** creates the checkout and starts your
  selection.

From a shell in the repository, run `mallee worktree new fix/login --from main`.
It prints the path to the checkout. To change directory and open Mallee there
only after creation succeeds, run

```sh
folder=$(mallee worktree new fix/login --from main) && cd "$folder" && mallee
```

Leave out `--from` to use an existing branch or create one from the project
base. `mallee worktrees` lists checkouts. `mallee worktree new --help` lists
the launch options, including `--with codex` and `--with shell`.

### Terminal navigation and recovery

Run `mallee` in a terminal with tmux installed. Mallee starts a private tmux
session for its tabs and panes, even inside an existing tmux window. Your
outer tabs and bindings stay as they are. Herdr keeps its own controls.

Click **+ New tab** or press **Ctrl+Q** then **C** to open an agent, a terminal
or a tool in the current checkout. Click an item, use **↑/↓** and **Enter**
or press its displayed key. **T** opens a terminal. **Esc** cancels.

Tabs show the first line of the task once a conversation starts. Click a tab
to switch to it. The **×** on the active tab asks before closing **all panes
in that tab**, including any shell processes. Press **y** to confirm or
**Enter** to keep the tab. To close just one shell, type `exit` in it.

In Mallee, **Ctrl+Q** opens the tabs and panes menu. Click an action or press
its key immediately. **?** opens the searchable shortcut list. **Esc** or
a click outside closes the menu. In a standalone shell tab, **Ctrl+Q p**
returns to the previous tab. Press **Ctrl+Q** twice for a literal Ctrl+Q
at the shell prompt. Neovim and nested tmux receive their own keys.
Leave Mallee with `/quit`. Closing the last pane ends the private session.
Agents run separately and stay available.

| After Ctrl+Q | Action |
| --- | --- |
| **b** / **e** | Toggle the Mallee sidebar or move keyboard focus into it |
| **f** | Show only the selected worktree, or return to all worktrees |
| **w** | Switch worktree by label, directory or branch |
| **:** | Search commands while keeping your draft |
| **c** | Choose a new tab in the active checkout |
| **p** / **n** / **l** | Previous, next or last visited tab |
| **0–9** | Select a tab by its tmux window number |
| **\|** or **%** | Split right with a shell |
| **-** or **"** | Split below with a shell |
| **←** / **→** | Previous or next tab in a single pane, left or right neighbor in a split |
| **↑** / **↓** / **o** | Focus above, below or cycle panes |
| **z** / **!** | Toggle zoom or move the pane to its own tab |
| **v** / **[** | View the agent's terminal or read the thread |
| **Esc** | Cancel the prefix |

In the sidebar, use **j/k** to move and **f** to isolate a worktree without
changing the draft or opening a checkout. Press **f** again or click **All
worktrees** to return. **Enter** opens a row and **Esc** returns to your draft.
**run** means working, **ask** needs your answer and **open** means an agent
pane is available. A place and its branch share one keyboard stop. The
worktree picker (**Ctrl+Z w**) shows the full branch alongside the place.
Select a running job to see its terminal. [Customize the sidebar and keys](#personalize-the-terminal).

Drag over text in a conversation to highlight it. Releasing the mouse copies
the selection. Press **Esc** to clear the highlight.

Drag a dividing line to resize what it separates: the sidebar, the agents
panel, a review beside the conversation, or the review's file list. Widths last
until Mallee closes; set the sidebar's lasting width with `sidebar-width`.

Use **Ctrl+Z P** to choose a project and **Ctrl+Z W** to choose a worktree.
Mallee focuses an existing checkout in the host session when possible.
**Ctrl+Z L** finds a specific conversation across that project's worktrees.
Returning to a conversation restores its reading position. Scroll back to
the bottom to follow new replies.

Press **Ctrl+\\** or **Ctrl+Z then O** to see the running agent's own terminal.
Press **Ctrl+\\** again or click **Back to Mallee** to return. For both views
in tmux, use `/split` and choose the agent's screen. **Open in Chat** closes
the extra view and leaves the agent running.

**Ctrl+Z B** toggles the sidebar. **Ctrl+Z E** opens and focuses it.
Use **j/k** to move and **Enter** to open a worktree or conversation.
Click the arrow or press **Space** to fold a checkout or time group. The
number beside a time group counts its conversations.
Press **q** to hide the sidebar or **Esc** to focus the draft. In narrow
terminals the sidebar opens as a temporary drawer.
Type **/** for slash commands. **Ctrl+K** finds commands in an empty draft
and cuts to the end of the line
when writing. **Ctrl+Q** then **:** searches commands in either case.
**Ctrl+L** or **/inbox** shows waiting questions across opened projects
and configured SSH machines. Use **Refresh** for a new snapshot. Select a row
with the arrows. Click an option or press its number for a single choice.
Mallee checks the live question before sending a remote answer. Press **Enter**
to open the agent for approvals, checklists and write-ins. Remote previews and
answers require a compatible Mallee on that machine. **/links** lists
file and review references in the displayed conversation. With no matches it opens the checkout’s file browser.

**/terminal**, **/nvim** and **/lazygit** use the active checkout.
Below 96 columns the focused review takes the full width. Press Esc to return.
If a file changes under a comment, select the refreshed line and press **c**
to recover your words. An outdated finding stays in the issues list.

In a conversation, questions use a separate field. A number highlights a
choice when the agent also accepts text. Press Enter to choose it, or keep
typing for a write-in. To answer with a single digit, choose the write-in
field first. On a checklist, click or press Space to toggle options and
Enter to continue. **Reset** or **Backspace** restores the agent's original
checkboxes. With edits pending, choose **Next** or **Reset** before switching
questions. Review grouped answers before choosing **Submit answers**.
Scroll inside the card with the wheel or **Page Up/Down**. The selection stays
put. If it has scrolled out of view, **Enter** reveals it first. Use **Ctrl+J**
or **Shift+Enter** for another line. **Esc** leaves the field and keeps the
text available on that question. Pick the write-in option to resume it.
The text stays in memory while the question is open.

If the agent exits, choose **Reconnect** or **Ctrl+Z R**. For **Delivery
unconfirmed**, check the original terminal before retrying. **Recover draft**
or **Ctrl+Z d** restores the text without resending it. Unsent text in the agent's
terminal blocks a chat send until you finish or clear it there. If Codex
reports that commands remain after an interrupt, use **Ctrl+\\** and
`/ps` to inspect them before retrying.

After a forced exit, reopen the same checkout and conversation and press
**Ctrl+Z then D** in an empty field to recover a private draft. If several drafts are available, filter them by typing, then use the arrows and Enter to choose one.
Mallee stores draft text and attachment paths as a user-only file under
`~/.config/mallee/terminal-drafts` (or your XDG config directory). Clearing a
draft or seeing its delivery in the transcript removes that copy.
Slash commands are excluded. Recovery
does not send anything. Each terminal keeps its own draft. Drafts still open in another terminal become available for recovery when that terminal exits.

### Personalize the terminal

Press **Ctrl+K**, type `settings`, and choose **Settings · Layout and appearance**.
You can also use **More → Layout**, `/layout`, or **Ctrl+Z** then **,**.
Press **/** to search all pages. **Enter** or a click jumps to the matching
setting. **Esc** leaves search without changing a setting.
**Tab** and **Shift+Tab** move between Window, Canvas, Chat, Home bar,
Thread bar and Questions. Use **‹** and **›** in a narrow window.
Select a row with **↑/↓** and change it with **←/→**.
On a button page, **Space** adds or removes a button and **←/→** moves it.
You can also click the tabs, rows and arrows. **Enter** saves the preview.
**Esc** discards it. With the toolbar hidden, `/layout` still works.

Settings live in `~/.config/mallee` or `$XDG_CONFIG_HOME/mallee` on the machine
running the TUI. Run `mallee layout show` and `mallee keys` to see the exact
paths and effective values. Add just the fields you want. Mallee reloads valid
changes while running and keeps its previous settings on a bad edit. If a file
changes during a preview, cancel and reopen Layout before saving.
Open Layout again and choose **Undo** (default **u**) to reverse the last
save. You can also use `/layout undo` in the composer or `mallee layout undo`
in a shell. Mallee keeps one private copy in `tui.undo.json` and refuses to
undo over a later manual edit or through a symlink.

#### Ask your agent to change and test the interface

Try “Show details only for the selected option. Require confirmation before
sending choices, keep questions to eight rows and run the Mallee layout test.”
An agent with shell access can apply this with
`mallee layout set questions.notes focused questions.confirm true questions.rows 8`.
The Questions page controls both Chat and Canvas. Click a sample answer
to preview the setting without sending anything. With confirmation on, a
click or digit previews a choice. Use **Enter** or click **Choose** to send.
With focused notes, the explanation appears below the choices so the rows
stay in place. In tight spaces it scrolls with the selected answer.
Inbox previews require a separate confirmation too. Mallee pauses its own
`/auto` answers while confirmation or focused notes are active. These
settings leave the provider's permission policy alone.

If Claude reports that it cannot check actions in auto mode, choose
**Stay in auto mode** to review the proposed command separately, or
**Cancel** to stop. Mallee waits for you on both prompts even with `/auto`.
Open Terminal if you want to change Claude's permission mode.

For Codex questions that offer **Add note**, highlight a choice with the
arrows, then press **Tab** or click **Add note**. Type the details and use
**Enter** or **Send #… + note**. To give a different answer, highlight
**None of the above** first. **Esc** pauses your note. **Resume note**
brings it back while that question is open. Use **←/→** or click **Q1**,
**Q2** to move between questions. On a return visit, Codex keeps your
attached note if you choose a different option. **Add note** replaces it.

`mallee layout test` reloads a copy of your effective layout and shortcuts
in a private tmux session and answers a question at 46 columns. It checks
whether your settings require a second click. A second session with sample
settings tests hooks, live changes, remapped keys, grouped answers and undo.
The final session checks replacing a Codex note and stops before sending a
mismatched paste. These tests use scripted Claude and Codex screens in temporary
homes. They need Python 3 and tmux, use no model credentials and leave your
settings in place.

#### Check agent hooks

Open `/mallee-hooks` or choose **Agent hooks** from Commands. Type a provider
name or a state such as `blocked` to filter. Press **Enter** or click **refresh**
after fixing a file. **Esc** returns to your draft. The provider's own
`/hooks` command remains available.

An agent can inspect the same files with `mallee hooks status --json`.
**Current** means Mallee's hooks match the local file. A running provider
may still need to reload or approve them. **Blocked** includes invalid
settings, symlinks and plugins owned by someone else. Other integrations
can update independently.

Preview installation with `mallee hooks on --dry-run`. Run `mallee hooks on`
to update the files and enable automatic installation on startup. Use
`mallee hooks off` to remove Mallee's commands and disable automatic installation.
Restart affected agents to pick up changes.

#### Put a quiet Canvas next to your worktrees

This example for `tui.toml` puts worktrees on the right, keeps projects hidden
and puts the main controls at the bottom. On a narrow screen, **Ctrl+Q b**
opens the worktree drawer. **More** holds actions that don't fit.

```toml
mode = "canvas"
sidebar = "right"
sidebar-open = true
sidebar-width = 32
projects = false
branches = true
tabs = "top"
background = "transparent"
toolbar = "bottom"
home-buttons = ["worktrees", "new", "inbox", "layout"]
thread-buttons = ["mode", "terminal", "review", "servers"]
width = 100
centered = true
accent = "#68b3ae"

[canvas]
tools = "folded"
thoughts = "hidden"
turn-stats = false

[canvas.tool]
"claude:Edit" = "expanded"

[chat]
tools = "expanded"
output-lines = 3
compact = true

[questions]
confirm = true
notes = "focused"
rows = 8
```

* Set `sidebar-width` to 24–80 columns or 0 for automatic sizing. Use
  `width = 0` for a full-width thread or choose at least 40 columns.
* **Canvas** reads like a page. Your words, replies and the next editable
  line share a left margin. Scrolling up takes the draft with the page.
  Type, page down or click **lines below** to return to the end.
* **Chat** keeps your messages on the right, replies on the left and a
  shaded composer at the bottom of the conversation column.
* **Ctrl+N** switches layouts without sending or clearing your draft. In
  both layouts, **Shift+Enter** adds a line. **Ctrl+J** also works when
  the terminal cannot distinguish Shift+Enter. **Enter** or **Send** submits
  the draft. **Shift+Tab** opens the running agent’s modes. While they’re
  open, **Enter** selects the highlighted mode and **Esc** cancels.
  Short windows use compact spacing and a single row of mode choices.
* In `[questions]`, use `rows = 0` for automatic height or a limit of 6–40 rows.
  The defaults are `notes = "all"` and `confirm = false`. Focused details always
  let you review the selection first.
* `tabs` and `toolbar` accept `top`, `bottom` or `hidden`. Tab placement applies
  to Mallee’s private tmux host. Your existing tmux session keeps its own bar.
  Top tabs leave one blank row above the panes. On tmux versions with
  `pane-scrollbars`, shells get the same two-column left inset as Mallee.
* **Layout → Window → Background** applies to both Canvas and Chat.
  `transparent` (the default) uses the terminal background, including any
  opacity set in Kitty. Use `mallee layout set background solid` for a dark
  background across Mallee and its private shell panes. Return with
  `mallee layout set background transparent`. Programs can still paint their
  own colors.
* `[canvas]` and `[chat]` each control spacing, message backgrounds, Markdown,
  highlighting, images, past question choices, subagent steps, commit and
  compaction markers, turn stats and the context meter. Live questions and
  approvals remain actionable.

#### Add your own buttons

Each `[[buttons]]` entry in `tui.toml` adds a button to the thread toolbar,
**More** and the command palette. Give it a label and exactly one of:

```toml
[[buttons]]
label = "Compact"
send = "/compact"        # a message, or any /command (Mallee's or the agent's)

[[buttons]]
label = "Tools"
action = "tools"         # a workspace action named in keys.toml: thinking, sidebar, review, jobs…

[[buttons]]
label = "Tests"
run = "cargo test"       # a job named after the label, run at the checkout root; its output opens
```

A message from a button leaves your draft alone. A run button reruns its job
once it has ended, keeping past runs in **Jobs and servers**. While it is still
running, the button shows its output.
A button can also open a [popup](#open-a-popup): `send = "/popup type"`. Mallee ships no editor
or Git client of its own: add yours as a popup, for example `~/.config/mallee/popups/lazygit`
containing `#!/bin/sh` and `exec lazygit`, then `/popup lazygit` or a button with
`send = "/popup lazygit"`.

#### Show a new tool or transcript item

Ask your agent “Show the results of Claude's PreviewMaps tool as Markdown in
Canvas. Leave Chat alone.” Or open **Layout → Canvas** and scroll past the
general settings. The list includes names found in this conversation.
New agents that load Mallee’s startup context get instructions for making these
changes. For an existing agent, ask it to read `mallee layout --help` first.
To check a tool name yourself, use `mallee thread list` to find the conversation
ID and look for `name` in `mallee thread show <id> --last 20 --json`.

```sh
mallee layout set canvas.tool.claude:PreviewMaps markdown
mallee layout check
mallee layout show
# Remove just that override
mallee layout set canvas.tool.claude:PreviewMaps inherit
```

An exact `agent:Tool` rule wins over `Tool`, then the mode’s `tools` setting.
With `tools = "folded"` (the default), edits and writes still show their diff, as
Claude Code does; fold them with a rule such as `"claude:Edit" = "folded"`.
Choose `folded`, `expanded` or `hidden`. Failures, rejections and interruptions
still appear. For named tools, `text`, `markdown` and `diff` show recorded output
in the selected format. An expanded tool shows its first `output-lines` (default 4,
up to 8) under a ⎿, as Claude Code does. With 0, ordinary previews stay off and
explicitly formatted tools can use all eight.
Mallee can only show what the agent’s transcript reader captured. Changing a rule
doesn't rerun a command or rewrite a message. A rule applies across conversations
on this machine, so choose tools whose output you want visible.

For example, Claude records local slash commands separately from tool calls.
Ask “Show my Claude slash commands and their replies as text in Canvas only.”
Or choose **Layout → Canvas → Event · claude:command** in a conversation that
contains one. From the shell, use the first line to show them and the last to
remove the override.

```sh
mallee layout set canvas.event.claude:command text
# Restore the inherited setting
mallee layout set canvas.event.claude:command inherit
```

Extra items stay hidden by default. When a reader adds a new kind of record,
use its `kind` from `mallee thread show <id> --last 20 --json` in place of
`command`. Pick `text`, `markdown` or `diff` to see a preview. Built-in items
such as questions and approvals keep their own controls. If the reader doesn't
yet expose the item, use **Open Terminal** to see the original agent screen.

#### Change shortcuts

**F1** searches the current bindings. Copy the actions you want from
`mallee keys` into `keys.toml`.
Check the file with `mallee keys check`. This example uses **Ctrl+Q s** for the
sidebar, **F6 i** for Layout and **x** to close the focused sidebar.

```toml
prefix = "ctrl-q"
workspace-prefix = "f6"

[panes]
sidebar = "s"
new-tab = "t"
split-right = ["|", "x"]

[workspace]
layout = "i"

[sidebar]
close = "x"

[worktrees]
new-worktree = "c"
find = "g"

[layout]
save = ["enter", "s"]

[questions]
up = ["up", "k"]
down = ["down", "j"]
submit = "f4"
note = "f6"

[terminal]
ctrl-y = "ctrl-r"
ctrl-r = "none"
```

* Put `prefix` (default **Ctrl+Q**) and `workspace-prefix` (default **Ctrl+Z**)
  above all sections. Choose distinct keys your terminal passes through.
  Use `"none"` to disable either one. If you use **Ctrl+Z** for panes, set a
  different workspace prefix to keep access to both menus.
* `[panes]` and `[workspace]` choose the second key in their respective menus.
  Use a letter, symbol or arrow name. Digits select tabs. The standalone shell
  also accepts pane prefixes and aliases using Ctrl+letter, Alt+alphanumeric
  or a function key.
* `[questions]` remaps the choice list. `note` defaults to **Tab** and moves to the
  next question when notes aren't offered. Its other actions are `toggle`, `reset`, `previous`,
  `next`, `cancel`, `page-up` and `page-down`. Digits select options. Letters
  typed inside a write-in field stay text. Use **Enter** there to send.
* `[sidebar]`, `[worktrees]` and `[layout]` apply only when focused. Worktree
  picker bindings leave letters in branch names and filters alone. A list gives an action
  multiple bindings. Set an action to `"none"` to disable its shortcut.
* `[terminal]` maps a physical key to the Mallee key it should send.
  The example moves Review to **Ctrl+Y** and disables the original **Ctrl+R**.
  Ordinary letter mappings here affect typing. Prefer scoped actions for letters.

### Archive a conversation

Use **Ctrl+Z E** to focus the sidebar, select a conversation and press
**a**. Or open **Ctrl+Z L**, select a conversation, and click **Archive**.
Open **Archived** in the sidebar and choose **Restore** to bring one back.
Archiving keeps the transcript in place and does not stop an agent.

`mallee threads search <words>` searches local transcripts, including
archived ones. `mallee context search <words>` searches those transcripts
and cached excerpts from connected machines. It works offline. Use
`mallee thread show <id>` to read the original local conversation.

## Run a command and inspect it

Run the CLI in the checkout. These examples assume a Rust project.

```sh
mallee run check -- cargo test
mallee jobs
mallee logs check --lines 40
mallee wait check --timeout 120
mallee jobs history check
```

`mallee run check --wait -- cargo test` combines launch and wait. Waiting returns
the command's exit status. A timeout ends the wait and leaves the command running.
For a server, use `mallee run web --ready "listening" -- npm run dev` with a literal
message the server prints while running. This checks terminal output only.

In the TUI, open **Jobs** (under **More** on narrow screens) or **Ctrl+Z J**.
Use **↑/↓** to preview recent output. Click a job or press **Enter** to open
its terminal. **Ctrl+\\** returns to Mallee and leaves the server running.
Claude and Codex receive instructions through Mallee's startup hooks to use
`mallee run` for persistent servers. Commands launched directly in an agent's
shell stay under that agent's control.

- The job starts in the current directory. `--cwd package` selects a directory
  relative to the checkout root. Repeat `--env KEY` to pass values from the
  calling environment. Jobs inherit tmux's base environment.
- `mallee jobs stop web` interrupts the current run with Ctrl-C.
  A program can ignore it. A live job cannot be overwritten or cleared.
- Jobs survive closing Mallee while the local tmux server stays up. A rerun starts
  fresh output. `logs` reads the current run within tmux's scrollback limit.
  History holds up to 20 earlier runs, limited to 12 KiB, plus the current run.
  It records the program, checkout, directory, start time, Git revision, status
  and owner. A recognized agent pane can also supply the thread ID. Arguments
  and environment values are omitted from history. Program output can still
  contain sensitive data.
- `mallee jobs --all --json` lists jobs across checkouts on the same tmux server.
  For scripts, pass the returned `id` as `--run-id` to `history`, `stop` or
  `clear`. This prevents acting on a newer run with the same name.
  `mallee jobs clear check` discards a finished job, its history and its output.
  After removing a checkout, use `mallee jobs --all history check --run-id <id>`
  to check the saved run or `mallee jobs --all clear check --run-id <id>` to
  discard it. Stopping a job always requires its own checkout.

## Open a popup

Choose **Popups ▾** on the toolbar or home footer. On smaller screens, use
**More ▾ → Popups** or type `/popup` and press **Enter**. Type to filter the
list, then click a row or use **↑/↓** and **Enter**. **Esc** returns to your draft.
To add the picker to a custom toolbar, include `"popups"` in `home-buttons` or
`thread-buttons`.

* **Typing game** comes with Mallee and uses Python 3. Run `/popup type` or
  search for **typing** in **Ctrl+K**. The game picks a line from a tracked
  file in this checkout, with a practice sentence for empty repositories.
  **Esc** quits. [View the game source](popups/type).
* To complete a name, type `/popup ` followed by a few letters. **Tab**
  fills in the highlighted name. **Enter** opens it.
* Run `mallee popup list` to see available names and paths. Add an executable
  to `.mallee/popups/` for a checkout or `~/.config/mallee/popups/` for
  personal use. A project popup takes precedence over a personal one.
  Either can replace the built-in `type` game. Check the source shown in
  the picker before running a project executable.

Inside tmux the popup floats over Mallee. Elsewhere it takes the terminal
until it exits. It runs in the displayed checkout with `MALLEE_ROOT` set to
that folder, `MALLEE_AGENT` to the current agent and `MALLEE_POPUP` to its name.

## Remove a worktree

Run `mallee worktree preview . <worktree> --json` from the main checkout and
review the paths and running processes. Save edits, handle untracked files and
close affected sessions first. Then run
`mallee worktree remove . <worktree> --confirm <stamp>` with the preview's
current stamp. Ignored files and directories are deleted with the checkout and
need an explicit `--include-ignored` after the stamp. Review again if the
preview changes. Removal keeps the branch.

## Working on another machine

Open your local clone. The other machine needs a clone with shared Git
history, Git, tmux, Mallee and any agents or tools you want to run there.
Use a trusted SSH host that already works without a password prompt.
Use the same Mallee version on both ends.

Add the machine from the local checkout. For a project under your home
directory, Mallee checks the same relative path under the remote home
directory. For a project outside your home, it tries the same absolute
path. Use `map` to point at an existing clone in a different location.

```sh
mallee machine add lab dev@buildbox
mallee machine map lab '~/work/my app'
mallee machine check lab
mallee machine list
```

Use `mallee machine unmap lab` to restore the default folder. If Mallee
reports missing history, check the clone and fetch missing history on
shallow checkouts. A matching folder name alone is insufficient.

**Ctrl+W** displays remote checkouts. **Responding** means the host replied.
If the row also shows a directory error, check the mapping before creating
a worktree. A successful `mallee machine check lab` shows the remote path
and worktree count. The UI periodically checks all configured machines.

### Create there or continue there

To **start fresh on the remote**, open **New worktree** with **Ctrl+Z**
then **N**. Use **←/→** in **On** to select `lab`. The remote clone supplies
the starting branch. An existing local draft or checkout stays local.

To **take your work with you**, start in a local worktree on a named branch
with a Claude, Pi or Codex thread. Both directions copy the thread, commits,
working changes and non-ignored untracked files. Inspect `git status --short`
for secrets first. Pause edits, keep the destination clean and avoid
continuing both copies of the thread independently.

1. With an empty draft, press **Ctrl+K** and select **Continue on lab**.
   Mallee copies the work into the corresponding branch on the other machine
   and opens the session there. Check the remote folder and branch before editing.
2. When the remote agent has finished, return to a terminal in the local
   project. Connect only to a trusted machine. This also imports context as
   described below. If already connected, use `mallee context refresh lab`.
3. Identify the remote thread by title and worktree. Copy the key from the
   first column and replace `KEY` in the last command.

```sh
mallee context connect lab
mallee context list @lab
mallee context pull lab KEY --with-files
```

Reopen the local worktree and verify the result with `git status --short`.
**Continue here** in the command palette only inserts an excerpt into your
draft. Use the CLI above for files. The original stays in place and later
edits do not sync automatically. Divergent branches or conflicting Codex
sessions require manual reconciliation. Inspect both checkouts before
retrying a failed import, which can leave files or a branch on the destination.

### Shared project context over SSH

Install a Mallee build with `mallee context` on both machines. Use the
existing SSH aliases, including Tailscale hosts. No relay or background
service is required. In each clone that should **receive** context, run

```sh
mallee machine list
mallee context connect lab
mallee context list checkout
```

Omit `lab` to trust all configured machines for this project. Only connect
machines you trust. Their project and global memory can guide your local
agents. Mallee labels imported facts, skips duplicates and never re-exports
imported facts as local memory. Use `mallee memory context` to inspect them.

In an empty terminal draft press **Ctrl+K**, type `@lab` and add search
words. **Open** connects to the original thread over SSH in a new tmux
tab. **Continue here** puts the cached excerpt in the current composer.
Review it before sending. Neither action copies the other machine's files.

The terminal checks for changes about every 30 seconds. If a host goes
offline, the last successful snapshot stays readable. The private local
cache under the Mallee config directory can contain sensitive text. It
holds up to 100 thread summaries, with up to 4,096 characters of recent
messages for the first 24 and live threads. Search covers this snapshot.

```sh
mallee context refresh lab
mallee context show lab KEY
mallee context open lab KEY
mallee context disconnect lab
```

Use the key from `mallee context list`. Disconnecting clears that host's
cache for this project and stops refreshes. It leaves existing drafts,
conversations and any files you copied in place.

If another clone on the destination already owns the generated worktree name
(for example, `feature-ssh` for `feature/ssh`), check the path in the error.
Map the intended clone or check out the destination branch in a clean,
differently named worktree, then retry the transfer.
