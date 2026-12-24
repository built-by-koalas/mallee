# Linux builds

For regular use, [install a release](../README.md#release-downloads). The [release workflow](../.github/workflows/package.yml) builds on each target architecture with Rust, the matching musl standard library and `musl-gcc`.

## Build and package locally

Use a Debian or Ubuntu machine of the target architecture with stable Rust 1.95 or newer, the target below and `musl-tools binutils dpkg-dev rpm rpm2cpio cpio`. Set `VERSION` to the numeric Cargo version without `v`. From the repository root, run

```sh
target="$(uname -m)-unknown-linux-musl"
export RUSTFLAGS="--remap-path-prefix=$PWD=/mallee --remap-path-prefix=$HOME=/builder"
export CARGO_PROFILE_RELEASE_STRIP=symbols
CC=musl-gcc cargo build --locked --release --bin mallee --target "$target"
./linux/package.sh "${VERSION:?set VERSION}" "target/$target/release/mallee" "target/packages/$target"
python3 tests/release_assets.py "target/packages/$target" --platform "linux-$(uname -m)"
```

You can also cross-compile with `cargo zigbuild --locked --release --bin mallee --target "$target"` and copy the executable to the packaging host. Use a fresh output directory. The packaging script runs the executable to confirm its version, so use a trusted build.

The script extracts each package and compares its executable with the standalone file. Mallee's updater depends on matching bytes. Before publishing, test the packages on clean Debian and Fedora systems as described in the [release checklist](../RELEASING.md).
