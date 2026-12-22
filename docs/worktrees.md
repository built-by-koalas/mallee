# Worktrees and stacks

## Projects

**Ctrl+Z** then **P** (or `/projects`) lists the repositories you've opened mallee in.

![Projects](screens/projects.png)
 **a** opens a new folder, **/** filters, **Enter** shows its checkouts, and **f** forgets one from the list (its files stay). On a wide screen, the selected project's conversations sit beside it: **Tab** moves to them, **p** pins one, **a** archives it.

## Worktrees in the sidebar

When a project has more than one worktree, the sidebar groups its threads by worktree. Each heading shows the worktree's name and branch, its machine if it is on another one, and its added and removed lines if the sidebar is wide enough. The project's own folder is called **main checkout**.

- Worktrees where something waits for you come first, then those where an agent works, then the main checkout, then the rest by last activity.
- A worktree is open while something in it waits or works, or while you are in one of its threads. If you fold or open it yourself, it stays that way.
- Pinned threads, your own sections and hidden threads keep their own places. Older threads are under **Earlier**.
- Worktrees without threads are counted in one row, such as **3 more worktrees**. **Enter** there lists them.

**.** or a right-click on a heading opens its menu: open it, start a thread there, rename it, show its stack or delete it. The menu shows only what can be done with that worktree.

To group by project only, or not at all, press **o** in the sidebar and choose under **Group**.

## Switch worktree

**Ctrl+Z** then **W** (or `/worktrees`) lists the current project's checkouts. **Enter** opens one; **r** refreshes Git status and agents; **/** filters; **Esc** goes back. Each worktree has its own agents, terminals and jobs.

![The Worktrees list](screens/worktrees.png)

## Focus on one worktree

Press **f** in the sidebar to see only the worktree of the selected row. **Ctrl+Z** then **F** does it from anywhere, for the worktree you are in. Press it again, or click **show all**, to see them all. **w** in the sidebar picks which one.

Mallee then goes to a thread in that worktree, or to a new thread's page if there is none. If the thread you are in is from elsewhere, it stays in the list under **Open from another worktree**.

All of mallee's tabs in the window share the focus, and the next window starts with it. The Inbox and notifications are not narrowed: **2 waiting elsewhere** in the sidebar leads to the Inbox. To move threads by hand, show all worktrees first.

## Make a worktree

In the list, highlight the branch to start from and press **n**. Type the new branch name, then **Enter** to create it and **Enter** again to open it.

**Ctrl+Z** then **N** (or `/worktree fix/login`) opens the full form. **Tab** or **↑** **↓** move between fields, **←** **→** change a choice:

- **From**: the branch to start from. Defaults to the project's base.
- **On**: this computer, or a [machine](remote.md) you've added.
- **With**: mallee, an agent with an optional first task, or a shell with an optional command.

![The New worktree form](screens/new-worktree.png)

From a shell:

```sh
mallee worktree new fix/login --from main          # prints the new folder
folder=$(mallee worktree new fix/login --from main) && cd "$folder" && mallee
mallee worktree new fix/login --with codex --say "fix the login redirect"
```

Leave out `--from` to use an existing branch or start from the project's base.

## Branch prefix

To start every new branch in a project with, say, `team/`: highlight the project in **Projects** or **Worktrees** and press **p**, or run `mallee worktree prefix team/`. Then `fix/login` becomes `team/fix/login`. `mallee worktree prefix --clear` turns it off. Existing branches keep their names.

## Name folders after places

New worktree folders can take names from a list rather than the branch. Put it in `~/.config/mallee/places.toml`:

```toml
names = ["sydney", "perth", "canberra", "adelaide"]
```

Mallee takes the first free name, then tries `sydney-2` and so on. Names use letters, digits, `-` and `_`. With no file, or `names = []`, folders use the branch name.

To label a worktree without renaming anything, run `mallee worktree rename "CRM UI"` (or ask an agent to). `mallee worktree rename sydney --clear` takes the label off.

## The branch stack

**Ctrl+Z** then **S** (or `/stack`) shows the stack, base first. **●** marks the branch checked out here; **on #2** means a branch builds on branch 2.

![The branch stack](screens/stack.png)

| Key | Does |
| --- | --- |
| **↑** **↓**, **Enter** | Select, switch to it |
| **n** | New layer on the checked-out branch |
| **i** | Insert a layer between it and its children |
| **r** | Restack: rebase each layer onto its parent |
| **v** | Review the branch against its parent |
| **p** | Copy the `gh pr create` lines, base first |
| **x** twice | Take a layer out; its branch stays, its children move onto its parent |

From a shell: `mallee stack`, `mallee stack new <name> [--insert] [--worktree]`, `mallee stack go <branch>`, `mallee stack restack`, `mallee stack pr`. Mallee prints pull request commands but never pushes or opens them.

## All worktrees

The **more worktrees** row in the sidebar opens a page with every worktree of the project, on this computer and your other machines. They are grouped under **Waiting or working**, **At rest** and **No threads**. The threads of the selected one are shown below if the window is high enough.

| Key | Does |
| --- | --- |
| **Enter** | Focus on it |
| **o** | Open it |
| **t** | New thread there |
| **r** | Rename it |
| **s** | Its stack, if you are in that worktree |
| **n** | New worktree |
| **d** | Delete it |
| **/** | Find by name, branch, machine or thread |
| **Esc** | Back |

**t**, **r** and **d** work for worktrees on this computer.

When you press **d**, mallee looks at what is in the worktree and shows it. Type `remove` and press **Enter** to delete it; its branch stays. If something changed since mallee looked, nothing is deleted. If ignored files hold it back, mallee gives you the command that deletes them too.

## Remove a worktree

In **Worktrees**, select it and press **d**. Only a clean checkout with nothing running can be removed; type `remove` to confirm. Its branch is kept.

From a shell, preview first and pass the preview's stamp:

```sh
mallee worktree preview . sydney --json
mallee worktree remove . sydney --confirm <stamp>
```

Ignored files are deleted with the folder only with `--include-ignored`.

Name the worktree by its name, its branch or the full path of its own top folder. If a name fits more than one, nothing is removed and mallee shows the paths to choose from.
