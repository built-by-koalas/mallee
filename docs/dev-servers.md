# Keep a dev server running

Run the things you leave running, such as a dev server, a watcher or a long test, as **jobs**. They keep going when you close mallee, and you can see their output from any conversation.

## Start it

In the checkout:

```sh
mallee run web --ready "listening" -- npm run dev
```

`--ready` waits until the server prints that word, so you know it's up before you carry on. For something that finishes, `--wait` waits and returns its exit status:

```sh
mallee run test --wait -- npm test
```

Your agents use the same command for servers, because mallee's hooks tell them to. That way a server an agent starts doesn't die with its turn, and you can see it too.

## Watch it

Press **Ctrl+Z** then **J** for **Jobs**: what's running in this checkout and its latest output. **Enter** opens a job's terminal; **Ctrl+\\** comes back with it still running.

![Jobs: a passed test run and a ready web server](../site/assets/screens/jobs.png)

From a shell:

```sh
mallee jobs                  # what's running
mallee logs web --lines 40   # its output
mallee jobs stop web         # Ctrl-C to it
mallee jobs history web      # earlier runs
```

## A button for it

Put a button on the toolbar that runs it, in `~/.config/mallee/tui.toml`:

```toml
[[buttons]]
label = "Tests"
run = "npm test"
```

See [Customize](customize.md#add-your-own-buttons).
