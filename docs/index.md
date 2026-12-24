# Mallee docs

Mallee runs your coding agents in the terminal. You talk to **koala**, the main orchestrator. It runs Claude Code, Codex and the other agents for you, each task in its own Git worktree, and you review what they changed without leaving the terminal.

![koala's home in mallee: the sidebar with the shop project on the left; on the right mallee's koala, the actions Resume thread, New worktree, Switch project and Find commands, and the message box for koala](screens/home.png)

## Start here

1. **[Install](install.md)** mallee. It's one line on macOS or Linux.
2. **[Your first change](getting-started.md)** takes about five minutes: open a project, hand koala a task, review what it did.
3. **[How mallee works](concepts.md)** explains koala, agents, worktrees and sessions once, so the rest makes sense.

## Use cases

Step by step, with screenshots:

- **[Fix a bug](fix-a-bug.md)**: a worktree, an agent, a review, a commit.
- **[Work on several things at once](parallel-work.md)**: let koala split the work across agents and worktrees.
- **[Compare two agents](compare-agents.md)**: the same task to Claude and Codex.
- **[Stacked changes](stacked-changes.md)**: one big change as small layers, each its own pull request.
- **[Review a pull request](review-a-pull-request.md)**: a teammate's PR, with an agent's findings.
- **[Keep a dev server running](dev-servers.md)**: servers and tests that outlive the thread.
- **[Pick up where you left off](pick-up-later.md)**: old threads, search, memory.
- **[Work on a server](work-on-a-server.md)**: agents on a bigger machine, driven from your laptop.

## Find your way

| I want to… | Read |
| --- | --- |
| Talk to agents, answer their questions, find old threads | [Threads](conversations.md) |
| Work on several things at once | [Worktrees and stacks](worktrees.md) |
| Read and send back what changed | [Review](review.md) |
| Run tests or a dev server and watch them | [Jobs and popups](jobs.md) |
| Carry on with my work on a server or second computer | [Other machines](remote.md) |
| Use mallee in a browser on this computer | [Mallee in the browser](browser.md) |
| Read about experimental agent connections (disabled) | [Threads without a terminal pane](protocol.md) |
| Change the layout, buttons or keys | [Customize](customize.md) |
| Look up a key, a command or a file | [Keys](keys.md) · [Commands](commands.md) · [Files](files.md) |
| Fix something that isn't working | [Troubleshooting](troubleshooting.md) |

## Two keys to remember

- **Ctrl+K** on an empty prompt finds any command or thread.
- **F1** searches every shortcut.
