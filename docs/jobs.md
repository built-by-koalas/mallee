# Jobs and popups

## Run a command and watch it

A **job** is a command mallee runs for you in tmux, such as tests or a dev server. It keeps running after you leave mallee.

```sh
mallee run check -- cargo test                 # start it
mallee run check --wait -- cargo test          # start it and wait; returns its exit status
mallee run web --ready "listening" -- npm run dev   # wait until the server prints "listening"
mallee jobs                                    # what's running here
mallee logs check --lines 40                   # its output
mallee wait check --timeout 120                # wait for it to finish
mallee jobs stop web                           # send it Ctrl-C
mallee jobs history check                      # earlier runs
```

In mallee, **Ctrl+Z** then **J** opens **Jobs and servers**. **↑** **↓** preview recent output; **Enter** opens a job's terminal, and **Ctrl+\\** comes back with it still running.

![Jobs and servers](screens/jobs.png)

- `--cwd <dir>` runs it in a folder relative to the checkout root; `--env KEY` passes a variable through.
- Mallee keeps up to 20 earlier runs of each job, with their status and Git revision. It doesn't keep the arguments or environment, but output can still contain secrets.
- Claude and Codex are told, through mallee's hooks, to use `mallee run` for servers, so you can see them here too.

## Your own buttons

Add a button that runs a job, sends a message or does an action. See [Customize](customize.md#add-your-own-buttons).

## Popups

A **popup** is a small program that floats over mallee, such as lazygit. Open the list with **Ctrl+Z U**, `/popup`, or **Ctrl+K** and its name.

![The popup list](screens/popups.png)

Mallee comes with one, a **typing game** (`/popup type`, needs Python 3), which picks a line from a file in this checkout.

To add your own, put an executable in `~/.config/mallee/popups/` (for you) or `.mallee/popups/` (for this project). For lazygit:

```sh
mkdir -p ~/.config/mallee/popups
printf '#!/bin/sh\nexec lazygit\n' > ~/.config/mallee/popups/lazygit
chmod +x ~/.config/mallee/popups/lazygit
```

Then `/popup lazygit`. `mallee popup list` shows what's available. A popup runs in the current checkout with `MALLEE_ROOT`, `MALLEE_AGENT` and `MALLEE_POPUP` set. Check a project's popups before you run them: they're programs from the repository.

## Tasks in New layout

Each checkout has a board. Completed work is under Done. A task taken by an agent is under Working unless its conversation or a run in that conversation needs an answer. In that case it appears under Waiting on you. Everything unassigned is under To do. Not done clears the result and the owner and leaves past assignments in the history.

In New layout, a run waiting for review has one Inbox entry and one notice keyed by the decision ID. Its originating conversation can show the same wait. Open the step to see the current question. Answering it there clears the pending decision for every client. Reconnecting shows what still waits without announcing it again.
