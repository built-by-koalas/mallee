# Mallee

Run coding agents in a terminal, give each task a Git worktree, and review the changes alongside the conversation. Mallee uses tmux to keep sessions running. Reopen a thread, answer a waiting agent, or continue on a machine you reach over SSH.

**Canvas** puts the draft on the page after the latest reply. **Chat** keeps the composer at the bottom and places your messages on the right. Switch with **Ctrl+N** without losing your draft.

[Workspace guide](docs/workspaces.md) · [SSH workflow](docs/workspaces.md#working-on-another-machine) · [Releases](https://github.com/built-by-koalas/mallee/releases) · [Roadmap](ROADMAP.md)

## Get started

You need Git, tmux and a coding agent you have installed and signed in to, such as Claude Code or Codex. Mallee runs your existing tools with your account's permissions. Use a repository you trust.

Build from this checkout with stable Rust 1.95 or newer, or use a [release download](#release-downloads) when available.

```sh
cargo build --locked --release
export PATH="$PWD/target/release:$PATH"
mallee --version
mallee hooks on --dry-run
```

**Before opening the UI**, review the hook preview. On startup Mallee automatically adds integrations to supported agents' configuration to track activity, questions and sessions. Run `mallee hooks off` before first launch to opt out. It also removes integrations Mallee previously installed. See [agent hooks](docs/workspaces.md#check-agent-hooks).

In your project, run `mallee --here` to work directly in the current checkout. Run `mallee` for the coordinator, which has its own working directory. The **Project** label shows the checkout used for new terminals, worktrees and review.

| To do this | Default keys |
| --- | --- |
| Find a command or conversation | **Ctrl+K** with an empty draft |
| Open projects, switch worktrees, or create one | **Ctrl+Z** then **P**, **W**, or **N** |
| Show the branch stack | **Ctrl+Z** then **S** |
| See local and remote checkouts | **Ctrl+W** |
| Toggle the sidebar or focus it | **Ctrl+Q** then **B** or **E** |
| Choose an agent mode | **Shift+Tab**, then **Enter** to select |
| Review changes | **Ctrl+R** |
| Search shortcuts | **F1** |

For a first task, ask your agent to explain the current branch and list changed files without editing them. Use **Ctrl+R** to inspect the diff. If two panes feel tight, hide the sidebar or use a separate tab.

## Release downloads

Visit the [release page](https://github.com/built-by-koalas/mallee/releases) and choose a binary and its matching `.sha256` file. If your asset is unavailable, use the source build above.

| System | Apple Silicon or ARM64 | Intel or AMD64 |
| --- | --- | --- |
| macOS | `mallee-macos-aarch64` | `mallee-macos-x86_64` |
| Linux | `mallee-linux-aarch64` | `mallee-linux-x86_64` |

The following example downloads the binary and checksum into a temporary directory. It replaces `~/.local/bin/mallee` if present. Add that directory to your PATH if needed.

```sh
(
  set -eu
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  cd "$tmp"
  os=$(uname -s | tr '[:upper:]' '[:lower:]' | sed 's/^darwin$/macos/')
  arch=$(uname -m | sed 's/^arm64$/aarch64/')
  file="mallee-$os-$arch"
  url=https://github.com/built-by-koalas/mallee/releases/latest/download
  curl -fLO "$url/$file"
  curl -fLO "$url/$file.sha256"
  if command -v sha256sum >/dev/null; then
    sha256sum -c "$file.sha256"
  else
    shasum -a 256 -c "$file.sha256"
  fi
  mkdir -p "$HOME/.local/bin"
  install -m 755 "$file" "$HOME/.local/bin/mallee"
  "$HOME/.local/bin/mallee" --version
)
```

Linux packages use the same base name with `.deb` or `.rpm` appended. After checking the matching checksum, install the local package with `sudo apt install ./mallee-linux-$(uname -m).deb` on Debian or Ubuntu, or `sudo dnf install ./mallee-linux-$(uname -m).rpm` on Fedora.

## Check and update Mallee

`mallee version` shows the running executable and warns about other copies on your PATH. Use `mallee update --check` to look for a newer release and `mallee update` to install it. The updater checks the GitHub asset's SHA-256 digest before replacing a standalone executable. For `/usr/bin/mallee` it invokes apt or dnf with sudo. Restart the UI to use the new version.

## Worktree names

Ask an agent in Mallee to “rename this worktree to CRM UI” or run `mallee worktree rename "CRM UI"`. To label another checkout, run `mallee worktree rename sydney "CRM UI"`. Restore the original with `mallee worktree rename sydney --clear`. Labels appear in the standalone terminal sidebar and worktree picker after refresh. Git branches, paths, and command targets stay unchanged. Use `mallee worktrees --json` to see both the original name and label.

For new worktrees, run `mallee worktree --help` to see the config path on the machine creating them. Edit the existing `names` list in `~/.config/mallee/places.toml` (or `$XDG_CONFIG_HOME/mallee/places.toml`). Create the directory and file if missing.

```toml
names = ["sydney", "perth", "canberra", "adelaide"]
```

Append a quoted name before the closing bracket. Start with an ASCII letter or digit. Hyphens and underscores are allowed after that. Mallee lowercases names, takes the first available one, then tries suffixes like `sydney-2`. Set `names = []` to use branch-based folders. Reopen **Ctrl+Z n** to preview the next folder.

## Personalize the terminal

Open **More → Layout** or press **Ctrl+Z** then **,**. Move the sidebar, toolbar and standalone tabs, change the buttons, and choose what appears in Canvas and Chat separately. Press **Enter** to save or **Esc** to discard the preview.

Try asking your agent “Show Claude’s edits expanded in Canvas and keep Chat quiet.” You can also run `mallee layout set canvas.tool.claude:Edit expanded chat.tools folded`. See the [layout and shortcut guide](docs/workspaces.md#personalize-the-terminal) for per-tool output formats, live changes and undo. **F1** searches shortcuts. `mallee keys` prints the terminal bindings.

## Agent menus and review in the terminal

Use **More → Agent commands** or `/native` to open the live Claude, Codex or Agy picker. Use `/native model` to select the agent’s own command when Mallee also has one. Confirm in the terminal and return with **F12**, **Ctrl+\** or a click anywhere on the Back to Mallee hint. This detaches the view and leaves the agent or server running. **Answer in Terminal** opens the same running prompt. In the sidebar, click a worktree name to open it and use its triangle or Space to fold the threads.

Use **Ctrl+V** to attach a clipboard image, or paste a local file path or file URL. On Linux clipboard images use `wl-paste` or `xclip`. Kitty can show full images, the bundled agent icons and your GitHub avatar when signed into `gh`. Set `MALLEE_AVATAR` to a local image to use your own picture. Other terminals can use `MALLEE_IMAGES=blocks`.

Code review is built in. In a Git checkout, run `mallee review open` for uncommitted changes or `mallee review open -r main..HEAD` for a range, and press **Ctrl+R** to read it: files, diff and findings, moved about as vim does. Agents file and address findings with the same `mallee review` command (`mallee review help` lists every verb); resolving them and the verdict stay yours. Reviews are kept in the repository's git directory. Pull requests need an authenticated `gh`.

## Create a worktree in the terminal

Run `mallee` in a Git repository. Enter `/worktrees`, highlight the starting branch, press **n**, type the new branch name and press **Enter**. Press **Enter** again to open the new checkout.

Press **p** in Projects or Worktrees to set a branch prefix for this project. With `team/` set, `mallee worktree new fix/login --from main` creates `team/fix/login` and prints the path to `<repo>.fix-login`. Omit `--from` to use the project base or check out a matching branch that already exists. See [terminal worktrees](docs/workspaces.md#terminal-projects-and-worktrees) for other launch options.

## Development

Use `cargo test --workspace --locked` for the Rust suite. Run `python3 tests/tui_terminal.py target/release/mallee` for a scripted terminal check with a private tmux server. Maintainers can [build Linux packages](linux/README.md) or follow the [release checklist](RELEASING.md).

## License

Mallee is licensed under the [MIT license](LICENSE). The bundled Notes editor and Markdown libraries have [their own notices](src/notes_vendor/LICENSES.txt).
