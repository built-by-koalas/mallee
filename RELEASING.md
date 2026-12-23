# Preparing a GitHub release

Mallee ships from [built-by-koalas/mallee](https://github.com/built-by-koalas/mallee). One workflow builds the packages and can draft a release. Only a maintainer publishes it, which also creates the tag.

## 1. Choose the source

Review the diff and author identity before sharing the source. Match the root Cargo version, lockfile and release notes in `docs/releases/vVERSION.md`. The first candidate uses `0.1.0`. Check that the intended tag is unused. Keep the exact commit SHA for the rest of the process.

The tests run on our own machines, not on GitHub. The workflow only builds packages, and only when a maintainer starts it.

## 2. Build review artifacts

After the reviewed commit reaches main, open **Actions → Package a release → Run workflow**. Select **main** and enter the exact numeric version without `v`. Confirm the run SHA matches the commit you reviewed. A version mismatch, missing notes or a different branch stops packaging.

The [workflow](.github/workflows/package.yml) uses [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners), [checkout](https://github.com/actions/checkout/releases/tag/v7.0.1) and [upload-artifact](https://github.com/actions/upload-artifact/releases/tag/v7.0.2). Cargo uses the crates.io dependencies pinned in `Cargo.lock`. Linux builds use the target standard library from Rust via rustup and Ubuntu's `musl-tools binutils dpkg-dev rpm rpm2cpio cpio`. macOS builds use the runners' native toolchains. No signing secrets are required.

## 3. Check the downloads

Extract the contents of all four job archives into one empty directory. Keep the archive wrappers outside it. Use the verifier from the reviewed checkout.

```sh
python3 tests/release_assets.py /path/to/extracted-assets
```

Expect **eight files plus eight matching `.sha256` files**.

| Platform | Standalone executable | Extra packages |
| --- | --- | --- |
| Apple Silicon | `mallee-macos-aarch64` | |
| Intel Mac | `mallee-macos-x86_64` | |
| Linux ARM64 | `mallee-linux-aarch64` | `.deb`, `.rpm` |
| Linux x86-64 | `mallee-linux-x86_64` | `.deb`, `.rpm` |

- Check all four builds on compatible machines. Restore the executable bit on extracted binaries. Run `--version`, `--help`, `hooks on --dry-run` and `python3 tests/tui_terminal.py /path/to/binary` in disposable environments.
- On clean Debian 13 and Fedora systems for both architectures, install the matching local package, compare `/usr/bin/mallee` with its standalone file using `cmp`, and repeat the checks. Verify the package metadata and bundled notices.
- On a Debian or Ubuntu and a Fedora system with `mallee` and `mallee-desktop` 0.4.8, run `mallee update` and check that it goes through and takes `mallee-desktop` off.
- Check the release notes, third-party notices and macOS signing disclosure. Review source and binaries for credentials, local paths and private metadata. The automated checks cover common paths and file formats. They cannot establish provenance or verify every license.

## 4. Publish only after approval

The workflow has drafted **Mallee VERSION** with the notes from `docs/releases/` and all 16 individual files, targeting the exact SHA it built. If you packaged elsewhere, draft it by hand the same way: tag `vVERSION`, the tested SHA, the notes and the files with their original names. Check the draft and publish as the latest stable release only when approved. Keep published versions immutable.

From a fresh download, verify the checksums and compare the GitHub asset digests with the reviewed files. Run `mallee update --check` and confirm it reports the intended tag. The updater reads the latest stable release and requires GitHub's SHA-256 digest for the chosen asset. If a published build is wrong, prepare a higher patch version and repeat the checks.
