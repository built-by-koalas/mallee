# How mallee works

Six ideas explain all of mallee.

## koala and agents

An **agent** is a coding tool you already use: Claude Code, Codex, agy, grok, opencode or pi. Mallee doesn't replace them; it runs them, with your account and your settings.

**koala** is the main orchestrator. Run `mallee` and you talk to koala. It can start other agents as its **subs** (subagents), give each a task, answer their questions when your request settles them, and bring their results back. Its own working folder is `~/.config/mallee/agent`, so it works *across* your projects.

![koala splitting one request between two agents](../site/assets/screens/koala.png)

To talk to one agent in this checkout instead, run `mallee --here`, `mallee claude` or `mallee codex`, or pick it from **New conversation**.

## Projects and worktrees

A **project** is a Git repository you've opened mallee in. A **worktree** is one more checkout of it, in its own folder and on its own branch, made with `git worktree`. Mallee gives each task a worktree so two agents never edit the same files.

New worktrees sit beside the main checkout. Their folders can take names from a list you choose, such as `sydney` or `perth` (see [Worktrees](worktrees.md#name-folders-after-places)).

## Threads

A **thread** is one conversation with one agent. Mallee reads every agent's own transcripts, so all of a project's threads, from every agent, are searchable in one place: **Ctrl+Z** then **L**, or `mallee thread search <words>`.

## Sessions

Mallee runs everything inside **tmux**, in a private session of its own, even when you're already in tmux. Closing the window or leaving mallee doesn't stop your agents; open mallee again and they're where you left them. Your own tmux, its bindings and its status bar are left alone.

## The stack

A **stack** is a chain of branches, each built on the one below: a schema change, then the API on it, then the UI on that. Small layers review better than one big change. Mallee shows the stack, makes new layers, rebases them when a lower one moves, and prints the `gh pr create` lines in order. It never pushes or opens pull requests itself.

## Machines

A **machine** is another computer you reach over SSH, such as a build server. With mallee on both ends, you can start a worktree there, see its agents from here, and move a conversation and its work between them. See [Other machines](remote.md).
