# Pick up where you left off

Mallee runs your agents in tmux, so closing the terminal stops nothing. Coming back tomorrow, everything is where it was.

## Come back

Run `mallee` in the project. koala's home has **Resume conversation** at the top: **Ctrl+Z** then **L**.

![This project's conversations](../site/assets/screens/conversations.png)

**Enter** takes a conversation up again with its agent. **Tab** hands it to a different agent.

## Find an old conversation

- **Ctrl+K** on an empty prompt searches commands and conversations together.
- **Ctrl+Z** then **P** lists your projects, each with its conversations.
- From a shell, `mallee thread search <words>` finds the turns that said them, in every agent's conversations.

![Projects, and the conversations of the selected one](../site/assets/screens/projects.png)

![Ctrl+K: commands and conversations](../site/assets/screens/find.png)

## Ask why

`mallee thread why src/search.js:5` finds the conversation that made the commit that changed that line, and what was asked. It works with a commit too: `mallee thread why a1b2c3d`.

## Keep what matters

Decisions that should outlast a conversation, such as *"tests use node --test, not jest"*, go in memory:

```sh
mallee memory add "Tests use node --test, not jest"
```

Every agent mallee starts here is told them. Agents can add to it too when you settle something.

## Lost a draft?

**Ctrl+Z** then **D** brings back what you were typing, even after a crash. It never sends anything.
