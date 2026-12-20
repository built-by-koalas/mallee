# Work on a server

Run agents on a bigger machine, such as a build server or a box with a GPU, while you drive them from your laptop. With mallee on both, you can start work there, watch it from here, and move a conversation back and forth.

## Once: add the machine

The server needs Git, tmux, the same version of mallee, your agents signed in, and a clone of the repository. SSH to it must work without a password prompt. Then, in your local clone:

```sh
mallee machine add lab sam@buildbox
mallee machine check lab
```

`check` shows the folder it found there and its worktrees. If the clone lives somewhere else, `mallee machine map lab '~/work/shop'`.

## Start a worktree there

**Ctrl+Z** then **N**, and in **On** choose `lab` with **←** **→**. Give it an agent and a task. It runs on the server; you see it here.

**Ctrl+W** shows every machine and its worktrees.

![Ctrl+W: worktrees on every machine; here only this computer is set up](../site/assets/screens/machines.png)

## Take a conversation there

Already working locally and want the server to finish? In a worktree on a named branch, with an empty prompt, press **Ctrl+K** and choose **Continue on lab**. Mallee copies the conversation, commits, uncommitted changes and untracked files to the same branch there, and opens it. Check `git status --short` for secrets first.

## Bring it back

```sh
mallee context connect lab
mallee context list @lab                 # find it; copy its key
mallee context pull lab KEY --with-files
```

## Join a session there

`mallee go sydney@lab` puts this terminal on that worktree's session on the server, as if you'd SSHed in and run mallee there.

More in [Other machines](remote.md).
