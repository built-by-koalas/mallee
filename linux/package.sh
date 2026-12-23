#!/bin/sh
# Run on a Debian build host for the requested architecture. The binary can be a
# static cross-build copied in.
set -eu
# The desktop app (mallee-desktop, to 0.4.8) needs a mallee of its own version: both packages say that they take its
# place, or mallee update stops at it on Fedora.
version=${1:?usage: linux/package.sh VERSION MALLEE OUTPUT}
cli=${2:?path to mallee}
mkdir -p "${3:?output directory}"
out=$(realpath "$3")
arch=$(uname -m)
case "$arch" in
    x86_64) deb=amd64 ;;
    aarch64) deb=arm64 ;;
    *) echo "Unsupported Linux architecture $arch" >&2; exit 1 ;;
esac
case "$version" in *[!0-9.]*|"" ) echo "Expected a numeric version" >&2; exit 1 ;; esac
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
machine() { objdump -f "$1" | awk '/^architecture:/ { print $2 }'; }
host=$(machine /bin/sh)
test -n "$host"
test -x "$cli" && test "$(machine "$cli")" = "$host" || {
    echo "Expected a Linux $arch executable at $cli" >&2
    exit 1
}
headers=$(readelf -lW "$cli")
case "$headers" in *INTERP*) echo "Expected a static Linux binary" >&2; exit 1 ;; esac
reported=$("$cli" --version)
test "$(printf '%s\n' "$reported" | head -1)" = "mallee $version" || {
    echo "Binary version does not match $version" >&2
    exit 1
}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
usr="$tmp/root/usr"
install -Dm755 "$cli" "$usr/bin/mallee"
root=$(cd "$(dirname "$0")/.." && pwd)
install -Dm644 "$root/LICENSE" "$usr/share/doc/mallee/copyright"
install -Dm644 "$root/src/notes_vendor/LICENSES.txt" "$usr/share/doc/mallee/NOTES-LICENSES.txt"

cd "$tmp"
mkdir -p root/DEBIAN
cat >root/DEBIAN/control <<DEB
Package: mallee
Version: $version
Architecture: $deb
Maintainer: Mallee
Homepage: https://github.com/built-by-koalas/mallee
Section: devel
Priority: optional
Depends: git, tmux, lsof, procps
Conflicts: mallee-desktop
Replaces: mallee-desktop
Recommends: curl, xdg-utils, wl-clipboard | xclip
Description: Mallee, a terminal workspace for coding agents
DEB
name=mallee-linux-$arch
dpkg-deb --root-owner-group --build root "$out/$name.deb"

cat >mallee.spec <<SPEC
Name: mallee
Version: $version
Release: 1
Summary: Terminal workspace for coding agents
License: MIT
URL: https://github.com/built-by-koalas/mallee
Requires: git-core, tmux, lsof, procps-ng
Recommends: curl, xdg-utils
Obsoletes: mallee-desktop < $version
%description
Mallee, a terminal workspace for coding agents.
%install
cp -a "$tmp/root/usr" "%{buildroot}/"
%files
/usr/bin/mallee
/usr/share/doc/mallee
SPEC
rpmbuild --define "_topdir $tmp/rpmbuild" --define "_build_id_links none" --define "__os_install_post %{nil}" --define "_buildhost localhost" -bb mallee.spec
cp "rpmbuild/RPMS/$arch/mallee-$version-1.$arch.rpm" "$out/$name.rpm"
install -m755 "$usr/bin/mallee" "$out/$name"
# The updater verifies the installed executable against the standalone digest.
dpkg-deb -x "$out/$name.deb" deb
cmp "$out/$name" deb/usr/bin/mallee
rpm2cpio "$out/$name.rpm" > package.cpio
cpio -i --to-stdout ./usr/bin/mallee < package.cpio > rpm-mallee
cmp "$out/$name" rpm-mallee
cd "$out"
for asset in "$name" "$name.deb" "$name.rpm"; do
    sha256sum "$asset" > "$asset.sha256"
done
