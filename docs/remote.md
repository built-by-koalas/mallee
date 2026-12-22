# Other machines

Mallee can reach another computer over SSH, such as a build server, to start worktrees there, see its agents from here, and move a conversation and its work back and forth.

## What you need

On the other machine: Git, tmux, the **same version of mallee** (an older one there keeps its old faults until you update it), the agents you want to run, and a clone of the repository with shared history. The SSH host must already work without a password prompt (keys, or an alias in `~/.ssh/config`, including Tailscale hosts). Only add machines you trust.

## Add a machine

From your local checkout:

```sh
mallee machine add lab dev@buildbox     # a name, and the ssh target
mallee machine check lab                # shows the remote folder and its worktrees
mallee machine list
```

Mallee looks for the clone at the same path under the remote home folder. If it lives elsewhere, point it there with `mallee machine map lab '~/work/my app'`; `mallee machine unmap lab` undoes that.

**Ctrl+W** shows every machine and its worktrees. **Responding** means the host replied; **Not checked** means there's no result yet.

## Start a worktree there

**Ctrl+Z** then **N**, and in **On** choose `lab` with **←** **→**. The branch starts from the remote clone.

## Start a sub there

```sh
mallee sub start claude --worktree fix-login --on lab "Fix the login test"
```

The worktree is made in the checkout on `lab`, and nothing is checked out here. If you already have the branch, its commits go to `lab` over SSH, without a push to GitHub. Uncommitted changes stay here. If `lab` has no folder for the repository yet, Mallee makes one from your commits. The agent must be installed and signed in on `lab`.

## Take your work there, and back

From a local worktree on a named branch, with an empty prompt, press **Ctrl+K** and choose **Continue on lab**. Mallee copies the conversation, commits, uncommitted changes and untracked files (not ignored ones) to the same branch there, and opens the session. Check `git status --short` for secrets first, and don't keep working on both copies.

To bring the result back:

```sh
mallee context connect lab
mallee context list @lab                 # find the thread; copy its key
mallee context pull lab KEY --with-files
```

## Join a session there

`mallee go <worktree>@lab` puts this terminal on that worktree's session on the other machine.

## Shared context

`mallee context connect lab` lets this project see the other machine's conversations and memory. In **Ctrl+K**, type `@lab` and words to search them: **Open** joins the original over SSH, **Continue here** puts an excerpt in your draft. Nothing copies files except `pull --with-files`.

Mallee checks about every 30 seconds and keeps the last snapshot readable if the machine goes offline. The cache, under mallee's config folder, can hold sensitive text. `mallee context disconnect lab` clears it.
