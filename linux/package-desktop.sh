#!/bin/sh
# Package the desktop app beside linux/package.sh's CLI packages. Run on a Debian
# build host for the requested architecture with the glibc build of the app and,
# beside it, mallee-preview, the preview's window.
set -eu
version=${1:?usage: linux/package-desktop.sh VERSION MALLEE_DESKTOP OUTPUT}
app=$(realpath "${2:?path to mallee-desktop}")
preview=$(dirname "$app")/mallee-preview
mkdir -p "${3:?output directory}"
out=$(realpath "$3")
arch=$(uname -m)
case "$arch" in
    x86_64) deb=amd64 ;;
    aarch64) deb=arm64 ;;
    *) echo "Unsupported Linux architecture $arch" >&2; exit 1 ;;
esac
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
machine() { objdump -f "$1" | awk '/^architecture:/ { print $2 }'; }
host=$(machine /bin/sh)
test -n "$host"
test -x "$app" && test "$(machine "$app")" = "$host" || {
    echo "Expected a Linux $arch executable at $app" >&2
    exit 1
}
test "$("$app" --version)" = "mallee-desktop $version" || {
    echo "Expected mallee-desktop $version at $app" >&2
    exit 1
}
test -x "$preview" && test "$(machine "$preview")" = "$host" || {
    echo "Expected a Linux $arch executable at $preview" >&2
    exit 1
}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
usr="$tmp/root/usr"
root=$(cd "$(dirname "$0")/.." && pwd)
install -Dm755 "$app" "$usr/bin/mallee-desktop"
install -Dm755 "$preview" "$usr/bin/mallee-preview"
install -Dm644 "$root/linux/mallee-desktop.desktop" "$usr/share/applications/mallee-desktop.desktop"
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "$root/linux/icons/$size.png" "$usr/share/icons/hicolor/${size}x${size}/apps/mallee-desktop.png"
done
install -Dm644 "$root/LICENSE" "$usr/share/doc/mallee-desktop/copyright"
install -Dm644 "$root/src/notes_vendor/LICENSES.txt" "$usr/share/doc/mallee-desktop/NOTES-LICENSES.txt"
cat "$root/linux/preview-licenses.txt" >> "$usr/share/doc/mallee-desktop/NOTES-LICENSES.txt"
{ printf '\n== IBM Plex Sans, in mallee-desktop\n'; cat "$root/desktop/fonts/LICENSE-IBMPlexSans.txt"; } >> "$usr/share/doc/mallee-desktop/NOTES-LICENSES.txt"

cd "$tmp"
# The libraries it links, plus the ones gpui opens at run time: Wayland, and EGL for OpenGL when
# there is no Vulkan. The app brings IBM Plex Sans for its own words; DejaVu Sans is required for the
# signs that lacks, with its Mono for terminals and code. Vulkan and a driver for it are recommended:
# gpui draws with them when present.
# mallee-preview is left out on purpose: it needs WebKitGTK, which is only recommended. Without it the
# helper doesn't start and the app opens the browser.
mkdir debian && touch debian/control
linked=$(dpkg-shlibdeps -O root/usr/bin/mallee-desktop 2>/dev/null | sed 's/^shlibs:Depends=//')
runtime="libwayland-client0, libegl1, fonts-dejavu-core"
mkdir -p root/DEBIAN
cat >root/DEBIAN/control <<DEB
Package: mallee-desktop
Version: $version
Architecture: $deb
Maintainer: Mallee
Homepage: https://github.com/built-by-koalas/mallee
Section: devel
Priority: optional
Depends: mallee (= $version), $linked, $runtime
Recommends: libvulkan1, mesa-vulkan-drivers | vulkan-icd, hicolor-icon-theme, libwebkit2gtk-4.1-0
Description: Mallee desktop, a window for your coding agents' threads
DEB
name=mallee-desktop-linux-$arch
dpkg-deb --root-owner-group --build root "$out/$name.deb"

cat >mallee-desktop.spec <<SPEC
%global __requires_exclude_from ^/usr/bin/mallee-preview$
Name: mallee-desktop
Version: $version
Release: 1
Summary: Desktop window for coding agents' threads
License: MIT AND OFL-1.1
URL: https://github.com/built-by-koalas/mallee
Requires: mallee = $version, libwayland-client, mesa-libEGL, dejavu-sans-fonts, dejavu-sans-mono-fonts
Recommends: vulkan-loader, mesa-vulkan-drivers, hicolor-icon-theme, webkit2gtk4.1
%description
Mallee desktop, a window for your coding agents' threads.
%install
cp -a "$tmp/root/usr" "%{buildroot}/"
%files
/usr/bin/mallee-desktop
/usr/bin/mallee-preview
/usr/share/applications/mallee-desktop.desktop
/usr/share/icons/hicolor/16x16/apps/mallee-desktop.png
/usr/share/icons/hicolor/24x24/apps/mallee-desktop.png
/usr/share/icons/hicolor/32x32/apps/mallee-desktop.png
/usr/share/icons/hicolor/48x48/apps/mallee-desktop.png
/usr/share/icons/hicolor/64x64/apps/mallee-desktop.png
/usr/share/icons/hicolor/128x128/apps/mallee-desktop.png
/usr/share/icons/hicolor/256x256/apps/mallee-desktop.png
/usr/share/icons/hicolor/512x512/apps/mallee-desktop.png
%dir /usr/share/doc/mallee-desktop
%license /usr/share/doc/mallee-desktop/copyright
%license /usr/share/doc/mallee-desktop/NOTES-LICENSES.txt
SPEC
rpmbuild --define "_topdir $tmp/rpmbuild" --define "_build_id_links none" --define "__os_install_post %{nil}" --define "_buildhost localhost" -bb mallee-desktop.spec
cp "rpmbuild/RPMS/$arch/mallee-desktop-$version-1.$arch.rpm" "$out/$name.rpm"
# Both packages hold the launcher, the icon and the executables built here, and need no WebKitGTK or GTK.
if { dpkg-deb -f "$out/$name.deb" Depends; rpm -qpR "$out/$name.rpm"; } | grep -iE 'webkit|javascriptcore|gtk'; then
    echo "WebKitGTK must stay a recommendation" >&2
    exit 1
fi
dpkg-deb -c "$out/$name.deb" > deb.list
rpm -qpl "$out/$name.rpm" > rpm.list
for file in /usr/bin/mallee-desktop /usr/bin/mallee-preview /usr/share/applications/mallee-desktop.desktop \
    /usr/share/icons/hicolor/16x16/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/24x24/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/32x32/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/48x48/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/64x64/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/128x128/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/256x256/apps/mallee-desktop.png \
    /usr/share/icons/hicolor/512x512/apps/mallee-desktop.png; do
    grep -q " \.$file\$" deb.list && grep -qx "$file" rpm.list || {
        echo "Missing $file in a package" >&2
        exit 1
    }
done
dpkg-deb -x "$out/$name.deb" deb
# The font's licence goes with every copy of it.
rpm2cpio "$out/$name.rpm" > package.cpio
for notices in deb/usr/share/doc/mallee-desktop/NOTES-LICENSES.txt rpm-notices; do
    [ "$notices" != rpm-notices ] || cpio -i --to-stdout ./usr/share/doc/mallee-desktop/NOTES-LICENSES.txt < package.cpio > rpm-notices
    grep -q 'SIL OPEN FONT LICENSE' "$notices" || { echo "The IBM Plex Sans licence is not in a package" >&2; exit 1; }
done
cmp "$app" deb/usr/bin/mallee-desktop
cmp "$preview" deb/usr/bin/mallee-preview
cpio -i --to-stdout ./usr/bin/mallee-desktop < package.cpio > rpm-app
cmp "$app" rpm-app
cpio -i --to-stdout ./usr/bin/mallee-preview < package.cpio > rpm-preview
cmp "$preview" rpm-preview
if command -v desktop-file-validate >/dev/null; then desktop-file-validate deb/usr/share/applications/mallee-desktop.desktop; fi
cd "$out"
for asset in "$name.deb" "$name.rpm"; do
    sha256sum "$asset" > "$asset.sha256"
done
