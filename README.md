<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="design/mallee-mark.svg"><img src="design/mallee-mark-light.svg" width="144" alt="The mallee koala: a cream pixel koala with a long orange nose"></picture></p>

# Mallee

Mallee runs your coding agents in the terminal. You talk to **koala**, the main orchestrator. It runs Claude Code, Codex and the other agents for you, each task in its own Git worktree. You review what they changed without leaving the terminal.

- **Nothing is lost when you close the window.** Agents keep running inside tmux. Open mallee again and you're back where you were.
- **One task, one worktree.** Each piece of work gets its own checkout and branch, so agents never edit over each other.
- **Review built in.** Read the diff and findings next to the conversation, then send them back to the agent.
- **Other machines over SSH.** Carry on with the same worktrees on a server or a second computer.

[Docs](https://mllee.dev/docs/) · [Changelog](https://mllee.dev/changelog/) · [Releases](https://github.com/built-by-koalas/mallee/releases)

## What you need

- **macOS or Linux.**
- **Git** and **tmux**: `brew install git tmux` on macOS, or `sudo apt install git tmux` on Debian and Ubuntu.
- **At least one coding agent**, installed and signed in, such as [Claude Code](https://docs.anthropic.com/en/docs/claude-code) or [Codex](https://github.com/openai/codex). Mallee runs them with your account and your permissions, so use it in repositories you trust.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/built-by-koalas/mallee/main/install.sh | sh
```

It downloads the build for your computer, checks it against its published checksum, and puts it in `~/.local/bin`. [Read the script](install.sh) first if you like; it's 30 lines. If `~/.local/bin` isn't on your PATH yet, it prints the line to add.

**The Mac app**, for macOS 12 or newer, is a window on the same threads. It uses the `mallee` command, so install that first. Then download `mallee-desktop-macos-aarch64.zip` (Apple Silicon) or `mallee-desktop-macos-x86_64.zip` (Intel) from the [release page](https://github.com/built-by-koalas/mallee/releases), unzip it and drag **Mallee** to Applications.

Apple hasn't signed the app, so macOS stops it the first time. Open it once and click **Done**. Then go to **System Settings → Privacy & Security**, scroll down to **Security**, click **Open Anyway** next to Mallee, and confirm. The button stays for about an hour after you tried to open the app. On macOS 14 or older, you can Control-click the app and choose **Open** instead. After that it opens like any other app.

<details>
<summary>Other ways to install</summary>

**Download by hand.** On the [release page](https://github.com/built-by-koalas/mallee/releases), pick the file for your system and its `.sha256`:

| System | Apple Silicon or ARM64 | Intel or AMD64 |
| --- | --- | --- |
| macOS | `mallee-macos-aarch64` | `mallee-macos-x86_64` |
| Linux | `mallee-linux-aarch64` | `mallee-linux-x86_64` |

**Linux packages.** The same names with `.deb` or `.rpm` on the end. After checking the checksum: `sudo apt install ./mallee-linux-$(uname -m).deb` on Debian or Ubuntu, `sudo dnf install ./mallee-linux-$(uname -m).rpm` on Fedora.

**From source**, with Rust 1.95 or newer:

```sh
cargo install --locked --git https://github.com/built-by-koalas/mallee
```

</details>

## Your first five minutes

1. **Open a project.** `cd` into a Git repository and run `mallee`.

   The first time, mallee adds small hooks to your agents' settings so it can see when they're working, waiting or done. To see them first, run `mallee hooks on --dry-run`. To say no, run `mallee hooks off` before you start; it also takes them out later.

2. **Talk to koala.** You open on koala's home. Type what you want done and press **Enter**. koala starts the work, and can start other agents as its helpers.

3. **Give a task its own worktree.** Press **Ctrl+Z** then **N**, name the branch, and press **Enter**. The agent you start there works only in that checkout.

4. **Review what changed.** Press **Ctrl+R**. Move with the arrow keys or vim's keys, and type `/fix` to send what the review found back to the agent.

5. **Leave and come back.** Press **Ctrl+C** twice, or type `/quit`. Your agents keep running. Run `mallee` again to pick up where you left off.

Not sure where something is? **Ctrl+K** finds every command and conversation, and **F1** lists the shortcuts.

## Everyday keys

| To do this | Press |
| --- | --- |
| Find a command or conversation | **Ctrl+K** on an empty prompt |
| Search the shortcuts | **F1** |
| Answer an agent that's waiting | **Ctrl+L** |
| Open a past conversation | **Ctrl+Z** then **L** |
| Switch worktree, or make a new one | **Ctrl+Z** then **W**, or **N** |
| Switch project | **Ctrl+Z** then **P** |
| See your stack of branches | **Ctrl+Z** then **S** |
| Review the changes | **Ctrl+R** |
| See worktrees on every machine | **Ctrl+W** |
| Pick another agent or model | **Tab** |
| Show or hide the sidebar | **Ctrl+Q** then **B** |
| See the agent's own terminal | **Ctrl+Q** then **V**; **F12** comes back |
| Stop the agent's current turn | **Esc** |

Every key can be changed: `mallee keys show` prints them all and where the file is.

## Leaving, stopping, updating

- **Ctrl+C** twice or `/quit` leaves; your agents keep running.
- `/stop` ends this agent and its helpers, then leaves.
- `mallee stop` ends every agent mallee is running in this repository.
- `mallee update --check` looks for a new version; `mallee update` installs it after checking its checksum. Restart mallee afterwards.
- `mallee version` says which copy is running, and warns if there are others on your PATH.

## Uninstall

```sh
mallee stop          # in each repository where agents are still running
mallee hooks off     # take mallee's hooks out of your agents' settings
rm ~/.local/bin/mallee
rm -rf ~/.config/mallee ~/.local/share/mallee ~/.cache/mallee   # settings, history and cache
```

If you installed a Linux package, use `sudo apt remove mallee` or `sudo dnf remove mallee` instead of removing the binary. Your repositories and their worktrees stay as they are.

## When something goes wrong

- **"its screen needs a terminal".** Mallee was run from a script or a pipe. Run it in a terminal window. From scripts, `mallee sub`, `mallee thread` and `mallee memory` still work.
- **An old version keeps starting.** Run `mallee version`: it lists every mallee on your PATH, and the first one wins.
- **Keys don't reach mallee.** Mallee uses **Ctrl+Q** and **Ctrl+Z** as prefixes. If your terminal or your own tmux uses them, change `prefix` and `workspace-prefix` in `keys.toml` (`mallee keys show` prints where it is).
- **The screen looks out of date.** **Ctrl+Z** then **R** reconnects. **Ctrl+Z** then **D** brings back a draft you lost.
- **An agent seems stuck.** **Ctrl+L** shows what it's waiting on. **Esc** stops its current turn.

Still stuck? [Open an issue](https://github.com/built-by-koalas/mallee/issues) with what you ran and what `mallee version` prints.

## Going further

The [iPhone app](ios/README.md) shows the threads of all your machines over SSH: answer agents, start work, and read plans and changes. Build it from source for iOS 26.

The [docs](docs/index.md) cover [how mallee works](docs/concepts.md), [worktrees and stacks](docs/worktrees.md), [review](docs/review.md), [jobs](docs/jobs.md), [other machines](docs/remote.md), [customizing](docs/customize.md), and every [key](docs/keys.md), [command](docs/commands.md) and [file](docs/files.md). They're also at [mllee.dev/docs](https://mllee.dev/docs/).

## Development

`cargo test --workspace --locked` runs the Rust tests. `python3 tests/tui_terminal.py target/release/mallee` drives the real interface in a private tmux. Maintainers: [Linux packages](linux/README.md) and the [release checklist](RELEASING.md).

## License

[MIT](LICENSE). The bundled Notes editor and Markdown libraries have [their own notices](src/notes_vendor/LICENSES.txt). The desktop app on Linux includes IBM Plex Sans, under the [SIL Open Font License](desktop/fonts/LICENSE-IBMPlexSans.txt).
