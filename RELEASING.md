# Preparing a GitHub release

Mallee ships from [built-by-koalas/mallee](https://github.com/built-by-koalas/mallee). Build macOS locally. Linux packages can come from local builds or GitHub Actions. Only a maintainer publishes it, which also creates the tag.

## 1. Choose the source

Review the diff and author identity before sharing the source. Match the root Cargo version, lockfile and release notes in `docs/releases/vVERSION.md`. Check that the intended tag is unused. Keep the exact commit SHA for the rest of the process.

The tests run on our own machines, not on GitHub. The workflow only builds packages, and only when a maintainer starts it.

## 2. Build review artifacts

Use a clean checkout of the reviewed main commit for every platform. Set `VERSION` to the numeric Cargo version without `v` and `SHA` to the full commit ID.

For Linux, follow [the local build instructions](linux/README.md) for both architectures or run **Actions → Package Linux binaries → Run workflow** on **main** with that version. Check the workflow SHA before downloading both archives. The [workflow](.github/workflows/package.yml) only uploads Linux artifacts and has read-only repository access.

For macOS, build both targets on an Apple Silicon Mac with both Rust targets installed. Running the Intel checks on Apple Silicon requires Rosetta and Python with x86-64 support. The updater test uses the architecture of its Python interpreter.

```sh
set -eu
export RUSTFLAGS="--remap-path-prefix=$PWD=/mallee --remap-path-prefix=$HOME=/builder"
export CARGO_PROFILE_RELEASE_STRIP=symbols
for cpu in arm64 x86_64; do
  arch=$(echo "$cpu" | sed 's/^arm64$/aarch64/')
  target="$arch-apple-darwin"
  name="mallee-macos-$arch"
  out="target/packages/$target"
  mkdir -p "$out"
  cargo build --locked --release --bin mallee --target "$target"
  cp "target/$target/release/mallee" "$out/$name"
  if [ "$cpu" = arm64 ]; then codesign --verify --strict "$out/$name"; fi
  (cd "$out" && shasum -a 256 "$name" > "$name.sha256")
  arch -"$cpu" /usr/bin/python3 tests/update.py "$out/$name"
  python3 tests/release_assets.py "$out" --platform "macos-$arch"
done
```

## 3. Check the downloads

Collect the four platforms’ files in an empty `dist/` directory. Keep the archive wrappers outside it. Use the verifier from the reviewed checkout.

```sh
python3 tests/release_assets.py dist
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
- On a Debian or Ubuntu and a Fedora system with `mallee` and `mallee-desktop` 0.4.9, run `mallee update` and check that it goes through and takes `mallee-desktop` off.
- Check the release notes, third-party notices and macOS signing disclosure. Review source and binaries for credentials, local paths and private metadata. The automated checks cover common paths and file formats. They cannot establish provenance or verify every license.

## 4. Publish only after approval

Create a draft from the verified files at the exact commit you tested.

```sh
gh release create "v$VERSION" dist/* --target "$SHA" --draft --title "Mallee $VERSION" --notes-file "docs/releases/v$VERSION.md"
```

Check the draft and publish as the latest stable release only when approved. Keep published versions immutable.

From a fresh download, verify the checksums and compare the GitHub asset digests with the reviewed files. Run `mallee update --check` and confirm it reports the intended tag. The updater reads the latest stable release and requires GitHub's SHA-256 digest for the chosen asset. If a published build is wrong, prepare a higher patch version and repeat the checks.
