# Your first change

From a fresh install to a reviewed change, in about five minutes. You need mallee [installed](install.md) and one agent signed in.

## 1. Open a project

```sh
cd ~/code/my-project
mallee
```

Mallee opens on **koala's home**: the actions you'll use most, with their keys.

![koala's home](../site/assets/screens/home.png)

| Action | Keys | What it does |
| --- | --- | --- |
| Talk to koala | type, then **Enter** | Hand the task to koala, which runs agents for you |
| Resume conversation | **Ctrl+Z** then **L** | Pick up any earlier conversation in this project |
| New worktree | **Ctrl+Z** then **N** | A fresh checkout and branch for one task |
| Switch project | **Ctrl+Z** then **P** | Another repository you've opened before |
| Find commands | **Ctrl+K** | Every command and conversation, searchable |

## 2. Start a conversation

Type what you want done and press **Enter**. To talk to one agent directly, open **New conversation**: pick the agent along the top with **←** **→** and type the task.

![New conversation, with claude selected](../site/assets/screens/new-conversation.png)

While it works, **Enter** sends more and steers it, **Esc** stops its current turn, and **Shift+Enter** (or **Ctrl+J**) adds a new line. **Tab** on an empty prompt picks another agent or model.

## 3. Give the task a worktree

So agents never edit over each other, give each task its own checkout. Press **Ctrl+Z** then **W** for **Worktrees**, then **n**. Type a branch name and press **Enter**; **Enter** again opens it.

![The Worktrees list after creating feature-search](../site/assets/screens/worktrees.png)

For more control, **Ctrl+Z** then **N** opens the full form: the **Branch**, which branch it starts **From**, which machine it's **On**, and what it opens **With** (mallee, an agent or a shell).

![The New worktree form](../site/assets/screens/new-worktree.png)

## 4. Watch it work

**Ctrl+Q** then **V** shows the agent's own terminal: the same session, live. Type there for anything mallee doesn't show. **F12** or **Ctrl+\\** comes back.

![Claude Code's own screen](../site/assets/screens/agent-terminal.png)

When it needs you, the question appears in the conversation. Pick an answer with the arrows and **Enter**. **Ctrl+L** lists everything waiting on you, across worktrees.

## 5. Review what changed

Press **Ctrl+R**. Files on one side, the diff on the other; move with the arrows or vim's keys. Type `/fix` to send what the review found back to the agent.

![Review beside the conversation](../site/assets/screens/review.png)

## 6. Leave, and come back

Press **Ctrl+C** twice or type `/quit`. Your agents keep running in tmux. Run `mallee` again and you're back where you were.

![A finished conversation](../site/assets/screens/conversation.png)

## Next steps

- [How mallee works](concepts.md): koala, agents, worktrees and sessions.
- [Worktrees and stacks](worktrees.md): several branches, one on top of another.
- [Keys](keys.md): everything you can press.
