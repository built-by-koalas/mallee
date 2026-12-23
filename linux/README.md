# Linux builds

For regular use, [install a release](../README.md#release-downloads). The [release workflow](../.github/workflows/package.yml) builds on each target architecture with Rust, the matching musl standard library and `musl-gcc`.

## Build and package locally

Use a Debian or Ubuntu machine of the target architecture with stable Rust 1.95 or newer, the target below and `musl-tools binutils dpkg-dev rpm rpm2cpio cpio`. From the repository root, with the required tools already present, run

```sh
target="$(uname -m)-unknown-linux-musl"
export RUSTFLAGS="--remap-path-prefix=$PWD=/mallee --remap-path-prefix=$HOME=/builder"
export CARGO_PROFILE_RELEASE_STRIP=symbols
CC=musl-gcc cargo build --locked --release --bin mallee --target "$target"
./linux/package.sh 0.1.0 "target/$target/release/mallee" "target/packages/$target"
python3 tests/release_assets.py "target/packages/$target" --platform "linux-$(uname -m)"
```

You can also cross-compile with `cargo zigbuild --locked --release --bin mallee --target "$target"` and copy the executable to the packaging host. Use a fresh output directory. The packaging script runs the executable to confirm its version, so use a trusted build.

The script extracts each package and compares its executable with the standalone file. Mallee's updater depends on matching bytes. Before publishing, test the packages on clean Debian and Fedora systems as described in the [release checklist](../RELEASING.md).

## The desktop app

The desktop app (`desktop/`, its own Cargo workspace) links glibc and the system's graphics libraries, so it is a regular build, not musl. It ships as its own package, `mallee-desktop`, which depends on the `mallee` package of the same version and installs `/usr/bin/mallee-desktop`, its helper `/usr/bin/mallee-preview`, a launcher entry and its icon. On the same Debian or Ubuntu host, also install the packages in [desktop-build-deps](desktop-build-deps), then run

```sh
xargs sudo apt-get install -y --no-install-recommends < linux/desktop-build-deps
cargo build --locked --release --manifest-path desktop/Cargo.toml
./linux/package-desktop.sh 0.1.0 desktop/target/release/mallee-desktop "target/packages/$target"
```

The version must match the CLI's: the app reports mallee's own, and the script checks `mallee-desktop --version`. The script then checks that both packages hold the executable, the launcher entry and the icon, and that the packaged executable matches the one built.

The `.deb`'s library dependencies come from `dpkg-shlibdeps`. It also depends on the Wayland client library and EGL, which gpui opens at run time, and on the DejaVu fonts: on Linux the app embeds IBM Plex Sans (Regular, Italic, Medium, SemiBold and Bold), needs DejaVu Sans for signs IBM Plex Sans lacks, and uses a system monospace font, falling back to DejaVu Sans Mono. It recommends Vulkan (`libvulkan1` and a driver such as Mesa's): gpui draws with Vulkan when it is there and falls back to OpenGL through EGL. The app runs on Wayland or X11.

A page a job serves opens in a window of `mallee-preview`, the only program here that links WebKitGTK. Both packages recommend it (`libwebkit2gtk-4.1-0`, `webkit2gtk4.1`) and neither depends on it: without it the app opens the page in the browser. `package-desktop.sh` expects the helper beside `mallee-desktop`, where cargo puts it, and fails if a package comes to depend on it.

Built on Ubuntu 24.04, the app needs glibc 2.39 or newer: Debian 13 or newer, Ubuntu 24.04 or newer, Fedora 40 or newer. The CLI's static build has no such floor.
