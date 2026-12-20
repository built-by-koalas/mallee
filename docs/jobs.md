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

![Jobs and servers](../site/assets/screens/jobs.png)

- `--cwd <dir>` runs it in a folder relative to the checkout root; `--env KEY` passes a variable through.
- Mallee keeps up to 20 earlier runs of each job, with their status and Git revision. It doesn't keep the arguments or environment, but output can still contain secrets.
- Claude and Codex are told, through mallee's hooks, to use `mallee run` for servers, so you can see them here too.

## Your own buttons

Add a button that runs a job, sends a message or does an action. See [Customize](customize.md#add-your-own-buttons).

## Popups

A **popup** is a small program that floats over mallee, such as lazygit. Open the list with **Popups** on the toolbar, `/popup`, or **Ctrl+K** and its name.

![The popup list](../site/assets/screens/popups.png)

Mallee comes with one, a **typing game** (`/popup type`, needs Python 3), which picks a line from a file in this checkout.

To add your own, put an executable in `~/.config/mallee/popups/` (for you) or `.mallee/popups/` (for this project). For lazygit:

```sh
mkdir -p ~/.config/mallee/popups
printf '#!/bin/sh\nexec lazygit\n' > ~/.config/mallee/popups/lazygit
chmod +x ~/.config/mallee/popups/lazygit
```

Then `/popup lazygit`. `mallee popup list` shows what's available. A popup runs in the current checkout with `MALLEE_ROOT`, `MALLEE_AGENT` and `MALLEE_POPUP` set. Check a project's popups before you run them: they're programs from the repository.
