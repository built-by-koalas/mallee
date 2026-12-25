# Mallee in the browser

Read your threads, write to your agents and answer their questions in a browser on this computer. It's the same work as in the terminal: the same projects, the same threads, the same agents. You can have a thread open in both at once.

## New layout

With [New layout](customize.md#new-layout) enabled, open a thread on the left and tools such as **Machines**, **Changes** or **Tasks** on the right. Use **Ctrl+K** to search. On a phone, use **Back to the agent** to return from tools.

![The first reply in an ordinary folder in Chrome, using a pretend agent](screens/frame-answer.png)

If the stream disconnects, the draft stays in the box. Reconnecting does not send it. If the server version changes, use **Reload** when you’re ready. If a send was already in progress, check the conversation before sending again.

### Local and remote tabs

Use **Add to Tools** to open a terminal beside a thread. To work on a [configured machine](remote.md), search for its name. **Terminal** opens its shell, **Editor** starts its configured editor and **Mallee** runs its terminal interface inside the tab. You can mix these tabs with local ones. Check the machine name before typing. In a remote Mallee tab, press **Ctrl+Q** twice to send one **Ctrl+Q** to the peer.

Both machines need Mallee 0.7 and New layout enabled. The selected project must have a Git checkout with shared history on the peer. If the paths differ, set the mapping with `mallee machine map`. After a connection drops, choose **Run again** to reconnect to a surviving process. Changing the destination requires a fresh selection. Closing a local tab disconnects the SSH session. To end the remote process, exit it first.

Switching layouts updates open clients. Finish editing a note, design or workflow to let a pending switch complete.

## Open it

In a terminal:

```sh
mallee web
```

Or from mallee, with a thread in front of you: **Ctrl+Z** then **K**, `/web`, or **Open in the browser** in the command list (**Ctrl+K**). The browser opens on that thread.

You can close the terminal. Mallee stays open in the browser until you stop it.

**If the browser shows nothing or an error**, open the address yourself. `mallee web` prints it after 20 seconds if the browser hasn't come. In mallee, type `/web address`; **C** copies it. An address works once, for 5 minutes. For a new one, run `mallee web` again.

`mallee web --no-open` only prints the address.

## Stop it

```sh
mallee web stop
```

Or type `/web stop` in mallee. This closes it in every browser window. Your agents go on.

## What you can do

- **Follow your threads.** The list has your projects, with their threads and helpers. Open a thread to see what its agent says, does and changes, as it happens. Longer steps are folded; press one to open it.
- **Start a thread.** Press **New thread** under a project, say what you want, and choose the agent and its model. An agent that nobody has signed in to says so in the list. **In its own copy** leaves your files as they are. **In the folder itself** changes them right away.
- **Add a project.** Press **Add a folder…** and choose its folder.
- **Write to an agent.** Enter sends, **Shift+Enter** starts a new line. While the agent works, Enter or **Send now** reaches it at once; **Send when done** (**Alt+Enter**, on a Mac **Option+Enter**) waits for it.
- **Switch the agent, model or effort.** Press the agent's name under the message box, or **Ctrl+P**. Choose, then press the button beside the line that says what will happen. If the agent is at work, a new model waits until it is done; for another agent, stop this one first. **Compact**, **New thread** and **Fork to a helper** are there too. For a fork, write the helper's task in the message box first; it works in the same folder. A helper's own agent and model can't be switched in the browser.
- **Read its changes.** Press **Changes** at the top of a thread for all changed files in its folder, with their added and removed lines. It is there once the agent has edited files. In the folder itself it lists only what isn't committed yet. If you opened a [review](review.md) in that folder, it is there too, and shows what that review covers. Very long changes are cut short, and the page says so. Of a file that can hold secrets, such as `.env`, it shows the name and the counts, not the lines. To take them over from its own copy, ask its agent to commit, then merge its branch with git. Mallee knows secret files by name and by git's renames: contents still show for a copied secret, a file git never tracked, and, in the main folder, a rename that is already committed.
- **Stop an agent** with the square button beside the message box. What it changed so far is kept.
- **Answer questions.** Pick an answer, then press **Send answer**. Picking alone sends nothing.
- **Start a plan, or comment on it.** **Start the plan** stands under a plan that waits for you. If claude asks about its plan, pick one of its answers there instead. Either counts only once you have seen all of the plan. To comment, press a line and write; all comments go as one message, and the agent makes the plan again.
- **Find a thread or a file.** Press **Find** in the list, or **Ctrl+K**, on a Mac **Cmd+K**, and type a part of its name, a file in the open thread's folder, or what was said in a thread. Older, archived and hidden threads are there too.
- **Rename, pin, mute, hide or archive a thread** in its menu: point at its row and press **…**, or press **.** with the thread open.
- **End an agent** in the same menu. Mallee first says what ends with it. The thread stays.
- **Delete a thread** there too, if its agent doesn't run. Its file moves to mallee's own bin on this computer. An agent that runs outside tmux isn't seen, so close it first. Threads of agy, and most of grok, can't be deleted: archive them.
- **Change the mode** of claude, agy, grok or opencode while it rests: press the mode at the message box.
- **Be told when an agent asks or ended early.** Press the bell at the foot of the list and turn it on; your browser asks you first. If you also want to hear when one is done, switch that on there. It works only while a mallee page is open.
- **See how much of your plans is used.** Press **Usage** in the list.
- **See the keys.** Press **?**. You can turn the one-letter keys off there.
- **See who waits for you.** The **Inbox** lists agents that ask something, ended early, or are done and not looked at yet. You can answer there; a helper's question opens its thread instead. A helper that is done isn't listed. For agy, grok and opencode 2, and for claude and codex without mallee's hooks, mallee reads "done" from the agent's screen: if you stop one, it can show as done too. pi shows it only with mallee's hooks. The browser tab's title shows a ◆ when someone waits.
- **Switch between light and dark** at the foot of the list.

If you have no agent or no project yet, the page leads you through it.

## Run a command beside a thread

Select **Terminal** below a local thread or its changes, or press **Ctrl + backtick**. The shell starts in the thread’s folder. Type commands there to run them yourself. The agent receives none of those keystrokes. **Ctrl+C** interrupts the foreground command.

Use **+** for another terminal. Each numbered tab has its own shell and shows the command running in it. Collapse the panel to read the thread or choose **Expand** for more space.

A private tmux server keeps the tabs for this folder running when you switch threads, close the browser or stop Mallee web. Reopen **Terminal** in the same folder to reconnect. Choose **×** and **End shell** to end the selected tab, or type `exit`. If the active shell ends, select another tab to resume typing. A machine restart ends these sessions.

In the terminal app, open the same local folder and press **Ctrl+Q** then **Enter**. Select **shared 1**, **shared 2** or another tab and press **Enter**. Press **s** in that list to create a shared terminal. The command palette also offers **New shared terminal**. Both clients see the same screen and send input to the same shell. Press **F12** to return from inline typing or **Ctrl+\** from a full-screen terminal. Closing a shared tab in the TUI detaches it. **Ctrl+Q** then **Shift+C** still creates a private shell.

Anyone with access to your authenticated browser session can run commands with your user permissions, including through an SSH tunnel. Keep the address and session private.

## Messages that wait

A message sent with **Send when done** goes out by itself when the agent is done, as long as a browser window has that thread open. Don't want it any more? Take it back with the **×** beside it: its words go back into the message box.

Sometimes it waits for you:

- **The agent finished while no window had the thread open, or it ended early.** Press **Send now** beside the message.
- **You pressed Stop.** The message waits until you press **Send now** or send something else; then it follows. If you used `/model` in the terminal after the Stop, it may need **Send now** too.
- **The agent's turn was very short.** The message normally follows by itself. Rarely it stays, for example when the agent wrote no reply. Then press **Send now**.
- **Mallee in the browser was stopped and opened again, or the agent was started anew.** The message says so. Take it back with the **×**, look at it, and send it again.

What you write and don't send is kept, also when you close the window.

## What you answer in the terminal

Some questions can't be answered in the browser. The card says so, and nothing is sent.

- **A plan mallee can't read.** While it can't show you the plan an agent asks about, you can't approve it in the browser.
- **A very long edit.** If it doesn't fit in the agent's own window, you can only say no in the browser. To allow it, use the agent's own terminal.
- **A command mallee can't show whole.** Here too you can only say no.
- **Questions of codex without mallee's hooks, and of opencode 2.** You can read them in the browser, but not answer them. If your tmux is older than 3.8, as on Ubuntu 24.04, the same goes for grok and for claude without mallee's hooks, and for all four on the phone too. `tmux -V` shows your version.
- **An agy that has used a subagent of its own.** From then on, its questions can't be answered in the browser or on the phone. Answer them in the terminal.
- **Two questions at once, or the same one again.** Mallee may not know which one your answer would reach. If two helpers ask at the same time, the card can say after 5 seconds: "Answer this one in claude's own terminal. It can't be answered here." If the same question comes again right after your answer, the card opens once the agent has taken that answer.

To get there, open a terminal and run `mallee`. Choose the thread in the list, then **Answer in Terminal**.

## Limits of the default browser layout

The default browser layout has fewer controls than the terminal app. New layout adds settings, reviews, documents, workflows and remote tools.

- Changing the mode of codex, pi or a helper
- Mallee's own commands, such as `/review` or `/fork`. The browser doesn't send these to the agent: it says so, and you keep your words. A skill of your own with the same name can't be called from the browser either. The agent's own commands, such as `/compact`, you can type; there is no menu for all of them.
- Naming a file with **@** from a menu
- Worktrees and stacks
- Memory
- Commenting on a thread's changes. In the browser you can read them.
- Pictures and attachments
- Managing jobs and dev servers
- Notes, designs and factory runs
- Layout, keys and other settings
- Working directly in a remote workspace. In New layout, open a machine tab as described above.

## Good to know

- **Only this computer can open it.** Other computers in your network can't. If you work on this computer over SSH, `/web address` shows the address and the `ssh` command to run first on the computer in front of you.
- **Three windows or tabs at most.** Open a fourth, and the one that has been out of sight longest rests: it says "This window rests." If none of the three can rest, because you can see them all or messages wait there, the new one does. Close one, then press **Use this window**.
- **A thread is open in one browser window at a time.** The other one says so and offers **Use it here**. If your phone or another app has it, close it there first.
- **Agents keep their own permissions.** What an agent may do without asking is the same as in the terminal. Its mode stands under the message box.

## Problems

**Firefox on Ubuntu shows an error first**
: Ubuntu's own Firefox is a snap, and it can't read the file mallee opens it with. Open the address that `mallee web` prints in the terminal.

**A new tab stays empty in Safari**
: Load it again. If that happens often, use Chrome.

**"Go on in the new page"**
: Mallee was started again, or the address was used already. Run `mallee web`; your browser opens a new page, and you can close the old one. If you had written something, the old page shows it with **Copy the words**.

**"Connection lost"**
: The page tries again by itself. If it stays so, run `mallee web`. Your agents go on.

**"This may or may not have arrived"**
: The connection broke while your message was on its way. Look at the thread first, then press **Send it again** or **Put it back in the box**.

**"The agent's own screen is open in the terminal. Close it there first."**
: You or someone else has the agent's own terminal open, and the browser doesn't type into that. Go back to the thread there, then send again.

**"Another message has just gone there. Send it again in a moment."**
: Someone wrote to the same agent from another mallee less than 3 seconds ago, for example you in the terminal. Yours wasn't sent. Try again.
