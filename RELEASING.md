# Preparing a GitHub release

Mallee ships from [built-by-koalas/mallee](https://github.com/built-by-koalas/mallee). The workflows have read-only repository access. They can store temporary build artifacts. Only a maintainer creates the tag and publishes a release.

## 1. Choose the source

Review the diff and author identity before sharing the source. Match the root Cargo version, lockfile and release notes in `docs/releases/vVERSION.md`. The first candidate uses `0.1.0`. Check that the intended tag is unused. Keep the exact commit SHA for the rest of the process.

**Check and package** runs the locked workspace, updater, review, thread and terminal checks on pull requests and pushes to main. A manual run without a version also runs just the checks. The updater test uses a local stand-in for GitHub.

## 2. Build review artifacts

After the reviewed commit reaches main, open **Actions → Check and package → Run workflow**. Select **main** and enter the exact numeric version without `v`. Confirm the run SHA matches the commit you reviewed. A version mismatch, missing notes or a different branch stops packaging.

The [workflow](.github/workflows/check.yml) uses [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners), [checkout](https://github.com/actions/checkout/releases/tag/v7.0.1) and [upload-artifact](https://github.com/actions/upload-artifact/releases/tag/v7.0.2). Cargo uses the crates.io dependencies pinned in `Cargo.lock`. Checks use Ubuntu's `tmux` and `lsof`. Linux builds use the target standard library from Rust via rustup and Ubuntu's `musl-tools binutils dpkg-dev rpm rpm2cpio cpio`, and the desktop app's glibc build uses the packages in `linux/desktop-build-deps`. macOS builds use the runners' native toolchains. No signing secrets are required.

## 3. Check the downloads

Extract the contents of all four job archives into one empty directory. Keep the archive wrappers outside it. Use the verifier from the reviewed checkout.

```sh
python3 tests/release_assets.py /path/to/extracted-assets
```

Expect **twelve files plus twelve matching `.sha256` files**.

| Platform | Standalone executable | Extra packages |
| --- | --- | --- |
| Apple Silicon | `mallee-macos-aarch64` | |
| Intel Mac | `mallee-macos-x86_64` | |
| Linux ARM64 | `mallee-linux-aarch64` | `.deb`, `.rpm`; `mallee-desktop-linux-aarch64.deb`, `.rpm` |
| Linux x86-64 | `mallee-linux-x86_64` | `.deb`, `.rpm`; `mallee-desktop-linux-x86_64.deb`, `.rpm` |

- Check all four builds on compatible machines. Restore the executable bit on extracted binaries. Run `--version`, `--help`, `hooks on --dry-run` and `python3 tests/tui_terminal.py /path/to/binary` in disposable environments.
- On clean Debian 13 and Fedora systems for both architectures, install the matching local package, compare `/usr/bin/mallee` with its standalone file using `cmp`, and repeat the checks. Verify the package metadata and bundled notices.
- Install `mallee-desktop` next to `mallee` on the same systems. The desktop app needs glibc 2.39 or newer (Debian 13+, Ubuntu 24.04+, Fedora 40+). Run `mallee-desktop --version`, then start it from the launcher in a graphical session, open a thread, a terminal tab and the palette, and close the window with its own control or Ctrl-W.
- Check the release notes, third-party notices and macOS signing disclosure. Review source and binaries for credentials, local paths and private metadata. The automated checks cover common paths and file formats. They cannot establish provenance or verify every license.

## 4. Publish only after approval

In GitHub Releases, draft **Mallee 0.1.0** with tag `v0.1.0` targeting the exact tested SHA. Paste [the release notes](docs/releases/v0.1.0.md) and attach all 24 individual files with their original names. Check the draft and publish as the latest stable release only when approved. Keep published versions immutable.

From a fresh download, verify the checksums and compare the GitHub asset digests with the reviewed files. Run `mallee update --check` and confirm it reports the intended tag. The updater reads the latest stable release and requires GitHub's SHA-256 digest for the chosen asset. If a published build is wrong, prepare a higher patch version and repeat the checks.
