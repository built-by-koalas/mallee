# Mallee, the next version

Mallee is now in your browser too. Read your threads, write to your agents and answer their questions there, on the same computer and with the same agents as in the terminal. This version also mends many faults of the terminal app.

## Install or update

```sh
curl -fsSL https://raw.githubusercontent.com/built-by-koalas/mallee/main/install.sh | sh
```

If you already have mallee, `mallee update` works too. On Debian, Ubuntu or Fedora, install the new `mallee` and `mallee-desktop` packages together.

**Then close and open mallee once.** A mallee still open from before doesn't know what was done in the browser, and could send a waiting message in the middle of an agent's work. Update mallee on your other machines too: **Continue on** carries nothing to an older one.

## Mallee in the browser

Run `mallee web`, or press **Ctrl+Z** then **K** in a thread. `mallee web stop` closes it, and your agents go on.

- **The same threads, live.** You see what each agent says, does and changes, as it happens. **Changes** lists all changed files with their lines. A thread can be open in the terminal and in the browser at once.
- **Start work.** Add a folder, press **New thread** and say what you want. The agent works in its own copy, or in the folder itself if you choose that. An agent that nobody has signed in to has "(not signed in)" beside its name.
- **Write now or later.** While an agent works, Enter or **Send now** reaches it at once; **Send when done** waits for it.
- **Answer questions.** You pick an answer, and only **Send answer** sends it.
- **Inbox.** Who asks you something, who ended early, and who is done and not looked at yet.

**What you still do in the terminal:** search, rename and archive threads, change the model of a thread that has begun, approve plans, comment on a thread's changes, send pictures, use shells and jobs, and open threads on other machines. [Mallee in the browser](https://github.com/built-by-koalas/mallee/blob/main/docs/browser.md) has the whole list.

## What you will notice in the terminal

- **A number pressed too early no longer leads to a Yes.** If you pressed a number just before the agent's next question could take it, the Enter after it could send the marked choice. Now you have to choose first.
- **A question takes one answer.** If you answer the same question twice, for example in the terminal and on your phone, only the first answer is sent. The second no longer reaches the agent's next question.
- **Continue on no longer overwrites a Claude thread.** If the thread went on over there since you last carried it, its new turns could be erased. Now mallee refuses and says "The thread went on over there". `mallee thread resume` with `--in` does the same.
- **Waiting messages stay when an agent reaches its limit.** They used to go out one after another, and each was refused. Now they wait until you send something. **Alt+↑** takes them back into the message box.
- **Shift+Enter no longer sends half a message.** With the `@` or `/` menu open, and in the Inbox, it now starts a new line too.
- **Your words stay.** They are in the message box again after a quick look at a sub, and they no longer get lost when you open a list such as **Ctrl+K** just as a thread opens. **Ctrl+P** no longer empties the box. What you type while a worktree is being made stands in the new thread's box.
- **The Inbox is quicker and shorter.** An agent's next question could take up to 15 seconds to appear after you answered; now it comes sooner. A helper that is done no longer shows there, because the agent that started it reads what it did. One that asks you something still shows.
- **Switching the model no longer cuts off agy's work.** While it works, mallee says "agy is at work: esc stops it, then switch its model".
- **The help names the right keys**, in **Ctrl+K**, in **F1** and at the foot of the screen.
- **The agents panel needs far less of your computer.** While an agent worked, it took about 29% of one processor core; now it takes about 3%. We measured this on a Mac with 300 threads, 20 worktrees and 200 changed files, and counted the `git` that mallee starts.

## Also fixed

- **Answers.** A number and **Enter** send that choice, not words you had begun before. The number that opens the field for your own words no longer stands in front of them.
- **Reviews.** A comment can begin with a number. A reply stays a reply when you press **Ctrl+E**. The arrow keys work in the file filter. A finding on a line with wide letters, such as Chinese, stays in sight.
- **Keys.** Vim's normal mode leaves **Ctrl+X** and **Shift+Enter** alone. **Ctrl+C** after **Ctrl+Z** changes nothing. Searching while you read no longer opens a folded step.
- **Helpers.** A message to a helper no longer stays unsent in its box because mallee lost sight of the helper for a moment. A helper that asks something just as it gets its task is given the task once you have answered. Two helpers started at once no longer give their tasks to the same agent. A codex at its limit is no longer shown as at work.
- **Threads.** If you began a thread on the phone and then wrote to it from the list, mallee could start a second agent on the same conversation. It no longer does. If the row you chose in the sidebar goes away, the next key no longer archives the open thread. If you delete two copies of a thread, mallee keeps the files of both, no longer only the last.
- **Memory.** If you start plain `mallee` in a project, `/memory` shows that project's facts and keeps new ones there.
- **Notes.** A note that begins with `---` keeps its first part. `mallee notes sync` finds the folder you mapped on the other machine.
- **Worktrees and stacks.** Searching the Worktrees page for letters such as İ no longer crashes mallee. `mallee stack` no longer hangs on a loop.

## Good to know

**In the browser**

- **We recommend Chrome.** In Safari a new mallee tab may stay empty. Load it again.
- **Firefox on Ubuntu shows an error first.** Ubuntu's own Firefox is a snap and can't read the file mallee opens it with. Open the address that `mallee web` prints in the terminal after 20 seconds.
- **For agy, grok and opencode 2, "done" is read from their screen**, and for claude and codex too if mallee's hooks don't run there. If you stop such an agent, it can show as done too. It can also show as done once just after it starts. pi shows it only with mallee's hooks.
- **A very short turn may not show as done.** This can happen if it took less than about 2 seconds. Rarely, a message that waits behind such a turn needs **Send now**.
- **"(not signed in)" can be wrong** for a claude that gets its key another way. You can choose it all the same.
- **Two helpers asking at the same time:** the browser may not be able to tell their questions apart. The card then says "Answer this one in claude's own terminal. It can't be answered here."

**Everywhere**

- **After a Stop, waiting messages wait for you.** Press **Send now** beside one in the browser, or Enter in the terminal. They also follow the next message you send. If you don't want one any more, take it back first.
- **Two messages at almost the same time:** if another mallee wrote to the same agent less than 3 seconds ago, yours isn't sent. Mallee says "Another message has just gone there. Send it again in a moment." This holds on the phone too.
- **Once an agy has used a subagent of its own**, its questions can't be answered in the browser or on the phone. Answer them in the terminal.
- **A very long edit** can be allowed only in the agent's own terminal. In the browser and on the phone you can say no.
- **Deleted notes come back when you sync.** If the other machine still has the note, `mallee notes sync` brings it back. Delete it there too before you sync.
- [Docs](https://github.com/built-by-koalas/mallee/blob/main/docs/index.md) · [Troubleshooting](https://github.com/built-by-koalas/mallee/blob/main/docs/troubleshooting.md) · [MIT license](https://github.com/built-by-koalas/mallee/blob/main/LICENSE)
