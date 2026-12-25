# Keys

The defaults. **F1** searches them in mallee, and `mallee keys show` prints yours. To change them, see [Customize](customize.md#keys).

![F1: every shortcut, searchable](screens/shortcuts.png)

## Everywhere

| Key | Does |
| --- | --- |
| **Ctrl+K** | On an empty prompt: the same panel as **Ctrl+P**. Type to find a command, a thread or a file. From a file or a diff too |
| **F1** | Search the shortcuts |
| **Ctrl+L** | Inbox: what's waiting on you (beside a review or the right sidebar, moves focus there; **Ctrl+Z** then **X** opens the Inbox) |
| **Ctrl+R** | Review (on a thread) |
| **Ctrl+W** | Every machine and its worktrees (on a thread) |
| **Ctrl+N** | Switch Canvas and Chat (on a thread) |
| **Ctrl+P** | Agent and model (on a thread). What you have written stays |
| **Ctrl+C** | Clear (**Ctrl+Z** then **D** brings it back), stop, or twice to leave |
| **PgUp** **PgDn** | Scroll |

On the Inbox, Notes and Worktrees pages, **Ctrl+R**, **Ctrl+W**, **Ctrl+N**, **Ctrl+P** and **Ctrl+X** do not apply; use **Esc** or **Ctrl+Z** there.

## Writing

| Key | Does |
| --- | --- |
| **Enter** | Send; while the agent works, steer it |
| **Alt+Enter** | Send when its turn ends |
| **Alt+↑** | Take queued messages back |
| **Enter** | On an empty prompt, the agent at rest: send the first queued message |
| **Shift+Enter** or **Ctrl+J** | New line |
| **↑** **↓** | On an empty prompt: back through the thread (on the home: this project's threads) |
| **Tab** | On an empty prompt: agents and models. While a sub asks in the thread: to its question (the lowest first, then the one above), there arrows or a number choose, **Enter** sends, **Esc** goes back |
| **Shift+Tab** | The agent's modes |
| **/** | Commands and skills |
| **@** | Attach a file |
| **Ctrl+V** | Attach a clipboard image |

## The agent

| Key | Does |
| --- | --- |
| **Esc** | Stop its current turn |
| **Ctrl+X** | Stop menu: its turn, the agent and its subs, or the thread, whose queue waits with it; checkouts always stay |
| **Ctrl+G** | Read the thread: **v** select, **y** copy, **c** comment, **m** remember |
| **Ctrl+O** | Show or hide tool calls |
| **Ctrl+T** | Show or hide thinking |
| **Ctrl+S** | Its subs |
| **Ctrl+F** | Fork its thread to a sub |
| **Ctrl+←** **Ctrl+→** | Between it and its subs |
| **Ctrl+\\** | Its own terminal, and back |
| **Ctrl+Alt+H** **Ctrl+Alt+L** | The thread, the review |

With **Vim keys** on (**Ctrl+Z** then **,**, or `mallee layout set vim-keys true`), **Esc** at rest reads the thread, or edits your message in vim's normal mode. The message box says which mode you are in.

## Ctrl+Z, then

| Key | Does |
| --- | --- |
| **P** | Projects |
| **W** | Worktrees |
| **N** | New worktree |
| **L** | Threads |
| **S** | Branch stack |
| **J** | Jobs and servers |
| **V** | Review this checkout |
| **A** or **M** | Agent and model |
| **O** | The agent's own terminal |
| **B** | Show or hide the sidebar |
| **E** | Focus the sidebar |
| **I** | Show or hide the right sidebar |
| **F** | Show only this worktree |
| **Q** | The queue |
| **R** | Reconnect |
| **D** | Recover a draft |
| **,** | Layout |
| **H** | Thinking |
| **T** | Tool calls |
| **U** | Popups |
| **K** | Open this thread [in the browser](browser.md) |
| **C** | Switch Chat and Canvas |
| **X** | Inbox |
| **G** | Agents, board and memory |
| **$** | Shell |
| **/** | Agent commands |
| **Y** | Turn stats |
| **%** | Usage |
| **!** | Stop all agents, or lift that stop |
| **:** | Commands |
| **?** | This list |

## Ctrl+Q, then (tabs and panes)

| Key | Does |
| --- | --- |
| **C** | [New tab menu](#new-tab-menu) |
| **Shift+C** | New shell tab |
| **P** **N** | Previous, next tab of the thread (a file, diff or design); with none open, previous or next tab |
| **L** | Last tab |
| **Enter** | List thread tabs and shared terminals. **S** creates a shared terminal. **Enter** opens the selected tab. **X** detaches a shared terminal or closes a private tab. |
| **G** | Browse files |
| **Shift+T** | A shell beside the thread, with the keys in it; **F12** or a click goes back |
| **Shift+X** | Close the thread's tab |
| **0**–**9** | Tab by number |
| **\|** or **%** | Split right with a shell |
| **-** or **"** | Split below with a shell |
| **←** **↑** **→** **↓**, **H** **J** **K**, **O** | Move between panes (**H** left, **J** down, **K** up, **O** next) |
| **Z** | Zoom a pane |
| **Q** | Pane numbers |
| **!** | Move a pane to its own tab |
| **,** | Name the tab; empty gives its own name back |
| **B** | Show or hide the sidebar |
| **E** | Focus the sidebar |
| **F** | Show only this worktree |
| **W** | Switch worktree |
| **V** | The agent's terminal |
| **[** | Read the thread |
| **:** | Search commands |
| **?** | Shortcuts |
| **Ctrl+Q** | A literal Ctrl+Q |

### The rows of tabs

The top row has mallee's own tabs: threads, shells and other machines. The second row belongs to the thread in front. Its first tab is the thread, and the others are the files, diffs and terminals you opened in it.

| Sign | The thread or one of its subs |
| --- | --- |
| **◆** | asks you something |
| **●** | is working |
| **✓** | is done |
| **✕** | failed |

**‹** and **›** show that there are more tabs than fit.

## Sidebar (when focused)

| Key | Does |
| --- | --- |
| **j** **k** or **↓** **↑** | Down, up |
| **Enter** | Open |
| **l** or **→** | Unfold, or open |
| **h** or **←** | Fold |
| **Space** | Fold or unfold |
| **z** | Fold or unfold all worktrees of the project |
| **[** **]** | Previous, next worktree |
| **g** **G** | First, last |
| **Shift+J** **Shift+K** | Move down, up by hand |
| **n** | New worktree here |
| **a** | Archive the thread |
| **.** | Menu of the thread or worktree |
| **o** | List options |
| **p** **w** | Projects, focus on one worktree |
| **f** | Show only this worktree |
| **q** | Close |
| **Esc** or **Tab** | Back to your draft |

## New tab menu

**Ctrl+Q** then **C**, or a click on **+ New tab**. The menu names the project and folder the new tab starts in.

| Key | Opens in a new tab |
| --- | --- |
| **1**–**9** | A new thread with that agent |
| **t** | A terminal |
| **p** | Another project |
| **m** | Another machine |
| **o** | A thread you have |

Your [popups](jobs.md) are in the menu too. **↑** **↓** and **Enter** or a click also pick, and **Esc** closes it. If mallee's tabs were started by an older version, you get a plain new tab until you restart mallee.

## Worktrees list

| Key | Does |
| --- | --- |
| **j** **k** or **↓** **↑** | Next, previous row |
| **Home** **End** | First, last row |
| **PgUp** **PgDn** | Page up, down |
| **Enter** | Open |
| **n** | New worktree from the selected branch |
| **a** | Add a folder |
| **p** | Branch prefix |
| **d** | Remove |
| **r** | Refresh |
| **f** | Forget a project |
| **/** | Filter |
| **q** | Close |
| **Esc** | Clear filter or back |

## Branch stack

| Key | Does |
| --- | --- |
| **↑** **↓**, **Enter** | Select, switch |
| **n** | New layer |
| **i** | Insert a layer |
| **r** | Restack |
| **v** | Review against its parent |
| **p** | Copy the pull request commands |
| **x** twice | Take a layer out |
| **Esc** | Back |

For the review screen, see [Review](review.md#read-it).

## New layout

Use **Ctrl+K** to search while writing. Type a name, move with **↑** and **↓**, then press **Enter** to open it or **Esc** to return to the draft. **Ctrl+P** opens agent and model choices. Press **Ctrl+Z** then **,** for [Settings](customize.md#new-layout).

![Finding the Tasks page in the terminal](screens/frame-find.png)

The opt-in layout uses the same `keys.toml` in both clients. Run
`mallee keys show` for the resolved bindings and `mallee keys check` after
editing. Each leader has its own table. For example, this moves Inbox to
Shift+J and leaves the pane bindings alone.

```toml
[workspace]
inbox = "J"
```

| Leader | New layout defaults |
| --- | --- |
| Ctrl+Z | B sidebar, E enter sidebar, L group by state, P group by project, I right side |
| Ctrl+Z | X Inbox, V Changes, % Usage, Space find, Enter notice, Z zoom, Shift+F focus, ? all keys |
| Ctrl+Q | H J K L direction, O next pane, N P next and previous tab, ; last tab, 1–9 tab by number |
| Ctrl+Q | C new tab, Shift+X close, Shift+T shell, &#124; split beside, - split below, Z zoom, Shift+F focus |

In the new terminal layout, **F5** continues a stopped turn when the prompt
and queue are empty. If an agent exits early, **F6** shows its last terminal
lines when available. Press **Esc** to return. **F5** sends “Go on from
where you stopped.” in the same conversation. A draft stays yours to send.

The menus use lower-case letters unless Shift is specified. A grey action
has a reason from the backend. Settings for the new layout do not change
the default bindings of the old layout.
