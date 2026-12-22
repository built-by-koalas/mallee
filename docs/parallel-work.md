# Work on several things at once

Agents are slow and you're not: the trick is to keep several working. Give each task its own worktree, and they never edit over each other.

## Let koala split it up

Run `mallee` and tell koala everything you want, in one message:

> in ~/code/shop: fix the empty search bug, and in parallel have codex draft the results page

koala makes a worktree per task, starts an agent in each, waits for them, and tells you what each came back with.

![koala splitting one request between claude and codex, each in its own worktree](screens/koala.png)

## Or do it by hand

1. **Ctrl+Z** then **N**: a worktree for the first task, with an agent and its task.
2. **Ctrl+Z** then **N** again for the second.
3. **Ctrl+Z** then **W** moves between them.

![Two worktrees of one project](screens/worktrees.png)

The sidebar shows every worktree and its conversations, and which agents are working or waiting. **Ctrl+L** lists everything waiting on you, across all of them, so you can answer each agent without hunting.

## Keep an eye on them

| To | Press |
| --- | --- |
| See every worktree and its agents | the sidebar (**Ctrl+Q** then **B** shows it) |
| Show only one worktree | **Ctrl+Q** then **F** |
| Answer whoever's waiting | **Ctrl+L** |
| Jump to any conversation | **Ctrl+Z** then **L**, or **Ctrl+K** |

## Subagents, from any agent

koala isn't the only one that can do this. Any agent with a shell can start others as its subs:

```sh
mallee sub start codex --worktree results-page "add src/results.js that renders search results, with a test"
mallee sub wait results-page
```

When a sub asks something, `wait` and `mallee sub read` print the question with its id. Answer that question and no other:

```sh
mallee sub answer results-page --ask <id> 1
```

`--worktree` gives the sub its own branch, so its edits stay out of yours. **Ctrl+S** shows an agent's subs and **Ctrl+←** **Ctrl+→** moves between them. See [Commands](commands.md#subagents).
