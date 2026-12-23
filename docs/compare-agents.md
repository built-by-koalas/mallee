# Compare two agents

Not sure which agent handles a task best? Give the same task to two and read both answers.

## Ask both

From koala, or any agent's shell:

```sh
mallee sub start claude,codex --name search "why does an empty search return every product? Don't change anything; explain and propose a fix"
mallee sub wait search-claude search-codex
```

Each gets the same task, in its own conversation. `wait` prints what each said. For code changes, give each its own worktree so they don't edit the same files:

```sh
mallee sub start claude --worktree empty-search-claude "make an empty search return nothing, and test it"
mallee sub start codex --worktree empty-search-codex "make an empty search return nothing, and test it"
```

Then review each worktree with **Ctrl+R** and keep the better one.

## Switch agent or model for one conversation

Press **Ctrl+P**, or **Tab** with an empty prompt: agent, model and effort. **↑** **↓** go from row to row, **←** **→** choose; type to find a model, a command, a conversation or a file. A line says what will happen before you press Enter.

![The model picker](screens/models.png)

## A second opinion on a change

Hand one agent's result to another for review:

```sh
mallee sub pass search-claude search-codex "review this change; list anything wrong with file and line"
```

Or open the change with `mallee review open` and ask an agent to file findings with `mallee review add`. You decide what's resolved.
