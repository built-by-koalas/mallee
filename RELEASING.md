# Preparing a GitHub release

Mallee ships from [built-by-koalas/mallee](https://github.com/built-by-koalas/mallee). The workflows have read-only repository access. They can store temporary build artifacts. Only a maintainer creates the tag and publishes a release.

## 1. Choose the source

Review the diff and author identity before sharing the source. Match the root Cargo version, lockfile and release notes in `docs/releases/vVERSION.md`. The first candidate uses `0.1.0`. Check that the intended tag is unused. Keep the exact commit SHA for the rest of the process.

**Check and package** runs the locked workspace, updater, review, thread and terminal checks on pull requests and pushes to main. A manual run without a version also runs just the checks. The updater test uses a local stand-in for GitHub.

The desktop job (clippy, tests and `--version` for `desktop/`) runs its steps on a pull request or push only when something it builds from changed: `desktop/`, `src/`, `crates/`, the root `Cargo.toml` or `Cargo.lock`, `linux/package-desktop.sh`, `linux/desktop-build-deps`, `linux/mallee-desktop.*` or the workflow itself. Otherwise it passes without building, so required checks still report. Manual runs always build it. Every run checks that `desktop/Cargo.lock` is up to date; when it fails, run `(cd desktop && cargo metadata --format-version 1 >/dev/null)` and commit the lock file.

## 2. Build review artifacts

After the reviewed commit reaches main, open **Actions → Check and package → Run workflow**. Select **main** and enter the exact numeric version without `v`. Confirm the run SHA matches the commit you reviewed. A version mismatch, missing notes or a different branch stops packaging.

Packaging waits only for the CLI checks, not the desktop job. If `mallee-desktop` fails to build or package on any platform, the CLI still ships: the draft leaves out the desktop packages for every platform, its notes end with a line saying so, and the run goes red. Check the desktop job and the package logs, then decide whether to publish without the app or fix it and package again.

The [workflow](.github/workflows/check.yml) uses [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners), [checkout](https://github.com/actions/checkout/releases/tag/v7.0.1) and [upload-artifact](https://github.com/actions/upload-artifact/releases/tag/v7.0.2). Cargo uses the crates.io dependencies pinned in `Cargo.lock`. Checks use Ubuntu's `tmux` and `lsof`. Linux builds use the target standard library from Rust via rustup and Ubuntu's `musl-tools binutils dpkg-dev rpm rpm2cpio cpio`, and the desktop app's glibc build uses the packages in `linux/desktop-build-deps`. macOS builds use the runners' native toolchains. `macos/package-desktop.sh VERSION MALLEE_DESKTOP OUTPUT` makes `Mallee.app` with an ad-hoc signature and zips it; a real signature would go at its `codesign` line. No signing secrets are required.

## 3. Check the downloads

Extract the contents of all four job archives into one empty directory. Keep the archive wrappers outside it. Use the verifier from the reviewed checkout.

```sh
python3 tests/release_assets.py /path/to/extracted-assets
```

Expect **fourteen files plus fourteen matching `.sha256` files**. If the draft left the desktop app out, expect eight plus eight and add `--without-desktop`.

| Platform | Standalone executable | Extra packages |
| --- | --- | --- |
| Apple Silicon | `mallee-macos-aarch64` | `mallee-desktop-macos-aarch64.zip` |
| Intel Mac | `mallee-macos-x86_64` | `mallee-desktop-macos-x86_64.zip` |
| Linux ARM64 | `mallee-linux-aarch64` | `.deb`, `.rpm`; `mallee-desktop-linux-aarch64.deb`, `.rpm` |
| Linux x86-64 | `mallee-linux-x86_64` | `.deb`, `.rpm`; `mallee-desktop-linux-x86_64.deb`, `.rpm` |

- Check all four builds on compatible machines. Restore the executable bit on extracted binaries. Run `--version`, `--help`, `hooks on --dry-run` and `python3 tests/tui_terminal.py /path/to/binary` in disposable environments.
- On clean Debian 13 and Fedora systems for both architectures, install the matching local package, compare `/usr/bin/mallee` with its standalone file using `cmp`, and repeat the checks. Verify the package metadata and bundled notices.
- Install `mallee-desktop` next to `mallee` on the same systems. The desktop app needs glibc 2.39 or newer (Debian 13+, Ubuntu 24.04+, Fedora 40+). Run `mallee-desktop --version`, then start it from the launcher in a graphical session, open a thread, a terminal tab and the palette, and close the window with its own control or Ctrl-W.
- On an Apple Silicon and an Intel Mac, download the zip in a browser, unzip it, drag Mallee to Applications and open it from Finder as the [README](README.md#install) says. Check that it finds your projects and agents, open a thread, a terminal tab and a preview, and allow notifications when asked.
- Check the release notes, third-party notices and macOS signing disclosure. Review source and binaries for credentials, local paths and private metadata. The automated checks cover common paths and file formats. They cannot establish provenance or verify every license.

## 4. Publish only after approval

In GitHub Releases, draft **Mallee 0.1.0** with tag `v0.1.0` targeting the exact tested SHA. Paste [the release notes](docs/releases/v0.1.0.md) and attach all 28 individual files (16 without the desktop app) with their original names. Check the draft and publish as the latest stable release only when approved. Keep published versions immutable.

From a fresh download, verify the checksums and compare the GitHub asset digests with the reviewed files. Run `mallee update --check` and confirm it reports the intended tag. The updater reads the latest stable release and requires GitHub's SHA-256 digest for the chosen asset. If a published build is wrong, prepare a higher patch version and repeat the checks.
