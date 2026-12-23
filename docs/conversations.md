# Conversations

## Start one

- **Talk to koala:** run `mallee` and type. koala runs other agents for you, across projects.
- **One agent, here:** run `mallee --here`, `mallee claude` or `mallee codex`, or open **New conversation** and pick the agent with **←** **→**. `mallee claude --new` always starts a fresh Claude session.

![New conversation: pick the agent, then say what it should do](screens/new-conversation.png)

With an empty prompt, **Tab** opens the panel with agent, model and effort. **↑** **↓** go from row to row, **←** **→** choose, and typing searches the models of every agent, the commands, the conversations and the files. **Enter** applies it; **Esc** goes back to your draft.

A line under the choices says what a model is for. To have your own word there, write it in `~/.config/mallee/models.toml`; a model marked `never` is not started or switched to:

```toml
"claude:opus" = "first choice for the shop"
"*:*fable*" = "never"
```

A model at its limit can't be chosen in the panel until the limit is over.

## Write and send

| Key | Does |
| --- | --- |
| **Enter** | Send. While the agent works, it steers it |
| **Alt+Enter** | Send when its current turn ends |
| **Alt+↑** | Take queued messages back |
| **Shift+Enter** or **Ctrl+J** | New line |
| **Esc** | Stop the agent's current turn |
| **/** | Mallee's commands, the agent's own, and skills |
| **@** | Attach a file |
| **Ctrl+V** | Attach an image from the clipboard (on Linux, needs `wl-paste` or `xclip`) |
| **Shift+Tab** | The agent's modes, such as plan or auto |

**Ctrl+N** switches between two layouts without touching your draft: **Canvas** reads like a page, with your next line under the last reply; **Chat** labels each message with who said it and keeps the composer at the bottom.

![The same conversation in Chat](screens/chat.png)

## Answer questions

When an agent asks something, the question appears in the conversation with its choices.

- A new question comes with nothing chosen, and **Enter** alone doesn't answer it. **↑** **↓** choose, then **Enter** sends. A click answers at once, and so does a number, but only when the question has stood there for a moment. Where you can also type your own answer, the number marks the choice and **Enter** sends it; type on ("10 minutes") and it is your answer.
- On a checklist, **Space** ticks options, then **Enter** continues. At least one has to be ticked. **Backspace** resets them.
- To write your own answer, pick the write-in field and type.
- Codex questions that offer **Add note**: highlight a choice, press **Tab**, type the note, **Enter**.

### The Inbox

**Ctrl+L** opens the **Inbox**: every question waiting on you, across your projects and machines. The first one is shown in full and the others below it.

- Nothing is chosen for you. **↑** **↓** or a number picks an answer, and **Enter** sends it. **Space** ticks options on a checklist.
- To write your own answer, pick the row for it and type, where the question takes one. What you began is kept if you leave.
- **PgDn** shows the rest of a long question. You can't say yes to one before you have seen all of it.
- **Ctrl+L** again goes to the next question, **o** opens the thread and **Esc** goes back.

An answer goes only to the question you chose it for. If that question goes away first, nothing is sent and the page says so; press **Ctrl+L** to go on.

Some questions have to be answered in the thread or in the agent's own terminal, such as several questions at once. The page tells you which, and takes you there. While a machine is offline you can read its threads but not answer them.

## Read the project's notes

**Notes** in the sidebar lists the notes kept in this repository. You can read them there, but not write: ask an agent, or use `mallee notes`.

| Key | Does |
| --- | --- |
| **↑** **↓**, **Enter** | Select, open a note |
| **/** | Filter |
| **s** | Sort by date or by title |
| **n** | In a note: next open comment |
| **v** | In a note: compare its versions |
| **Tab** | From a note back to the list |
| **Esc** | Back |

## Read the agent's own screen

**Ctrl+Q** then **V** (or **Ctrl+\\**) shows the agent's own terminal, live; type there for anything mallee doesn't show. **F12**, **Ctrl+\\** or a click on **Back to Mallee** returns. The agent keeps running either way. Where an agent may be asking something, **Enter** doesn't open its terminal: a second Enter could answer there. The note says to press **Ctrl+\\**.

![Claude Code's own screen](screens/agent-terminal.png)

**Ctrl+O** shows or hides tool calls and **Ctrl+T** the agent's thinking. **Ctrl+G** reads the conversation: **v** to select, **y** to copy, **c** to comment, **m** to remember.

## Find an old conversation

- **Ctrl+Z** then **L** lists this project's conversations, across worktrees and agents.

  ![This project's conversations](screens/conversations.png)

- **Ctrl+K** on an empty prompt searches commands and conversations together.
- **↑** on an empty home prompt walks back through recent ones.
- From a shell: `mallee thread search <words>`, then `mallee thread show <id>`.

To archive one, focus the sidebar (**Ctrl+Z** then **E**), select it and press **a**. Archived conversations fold into **Archived**; **Restore** brings one back. Archiving never stops an agent.

**Delete…** in the menu of a conversation (**.**) moves its file to `~/.local/share/mallee/deleted`, and search forgets it. mallee refuses while an agent has the conversation open, or may have it open, and when something was written to it after you were asked. An agent that runs outside tmux isn't seen: mallee notices it only by what it writes, so close it before you delete.

## Subagents

koala, or any agent with a shell, can start other agents as its **subs** with `mallee sub start <agent> "<task>"`. **Ctrl+S** shows them, **Ctrl+F** forks the current thread to a new sub, and **Ctrl+←** **→** moves between an agent and its subs. See `mallee sub` in [Commands](commands.md#subagents).

## Memory

Facts that should outlast a conversation, such as a convention or a decision, can be kept with `mallee memory add "<one sentence>"`. Every agent mallee starts here is given them. Never keep secrets there.

## Recover

- **Ctrl+Z** then **R** reconnects to an agent that exited.
- What you typed and didn't send is in the prompt again when you open the thread. Queued messages wait there too. If the agent has ended, your next message starts it again in the same conversation.
- **Ctrl+Z** then **D** brings back a draft, for example after a crash. It never sends anything. A queued message that may have gone out just as mallee ended is there too, for you to check and send. Drafts are kept in a private file under `~/.config/mallee/terminal-drafts` until they're sent or cleared.
- **Delivery unconfirmed** means mallee couldn't tell whether a message arrived. Check the agent's own screen before sending again. **Enter** sends what you typed since, never the earlier message again.
