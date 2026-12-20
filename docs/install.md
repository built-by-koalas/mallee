# Install

Mallee runs on **macOS** and **Linux**.

## What you need

- **Git** and **tmux.** On macOS: `brew install git tmux`. On Debian or Ubuntu: `sudo apt install git tmux`. On Fedora: `sudo dnf install git tmux`.
- **At least one coding agent**, installed and signed in, such as [Claude Code](https://docs.anthropic.com/en/docs/claude-code) or [Codex](https://github.com/openai/codex). Mallee also runs agy, grok, opencode and pi.

Mallee runs your agents with your account and your permissions. Use it in repositories you trust.

## Install mallee

```sh
curl -fsSL https://raw.githubusercontent.com/built-by-koalas/mallee/main/install.sh | sh
```

The [script](https://github.com/built-by-koalas/mallee/blob/main/install.sh) downloads the build for your computer, checks it against its published SHA-256 checksum and puts it in `~/.local/bin`. To put it somewhere else, set `MALLEE_BIN`:

```sh
curl -fsSL https://raw.githubusercontent.com/built-by-koalas/mallee/main/install.sh | MALLEE_BIN=/usr/local/bin sh
```

If `~/.local/bin` isn't on your PATH, the script prints the line to add to `~/.zshrc` or `~/.bashrc`. Open a new terminal afterwards.

### Other ways

**Download by hand.** On the [releases page](https://github.com/built-by-koalas/mallee/releases), pick the file for your system and its `.sha256`:

| System | Apple Silicon or ARM64 | Intel or AMD64 |
| --- | --- | --- |
| macOS | `mallee-macos-aarch64` | `mallee-macos-x86_64` |
| Linux | `mallee-linux-aarch64` | `mallee-linux-x86_64` |

Check it with `shasum -a 256 -c mallee-*.sha256`, then `chmod +x` it and move it onto your PATH as `mallee`. On macOS, a file downloaded in a browser is quarantined because the builds aren't signed by Apple yet; clear that with `xattr -d com.apple.quarantine mallee-macos-*`. The install script doesn't need this.

**Debian, Ubuntu, Fedora.** The same names with `.deb` or `.rpm` on the end. After checking the checksum:

```sh
sudo apt install ./mallee-linux-$(uname -m).deb    # Debian, Ubuntu
sudo dnf install ./mallee-linux-$(uname -m).rpm    # Fedora
```

**From source**, with Rust 1.95 or newer:

```sh
cargo install --locked --git https://github.com/built-by-koalas/mallee
```

## Check it worked

```sh
mallee --version
```

It prints `mallee 0.1.0` or newer. If it says `command not found`, `~/.local/bin` isn't on your PATH yet. If it prints an older version, run `mallee version`: it lists every copy on your PATH, and the first one wins.

## Agent hooks

The first time mallee starts, it adds small hooks to your agents' settings. They tell mallee when an agent is working, waiting for you, or done, and which conversation it has open. To see what it would change first:

```sh
mallee hooks on --dry-run
```

To say no, run `mallee hooks off` before you start mallee. The same command takes them out later. `mallee hooks status` shows where they stand.

## Update

```sh
mallee update --check   # is there a newer release?
mallee update           # install it, after checking its checksum
```

Restart mallee afterwards. A package installed with apt or dnf is updated through them, with sudo.

## Uninstall

```sh
mallee stop          # in each repository where agents are still running
mallee hooks off     # take mallee's hooks out of your agents' settings
rm ~/.local/bin/mallee
rm -rf ~/.config/mallee ~/.local/share/mallee ~/.cache/mallee
```

The last line removes your settings, history and cache; keep it if you might come back. For a package, use `sudo apt remove mallee` or `sudo dnf remove mallee` instead of removing the binary. Your repositories and their worktrees stay as they are.

Next: **[Your first change](getting-started.md)**.
