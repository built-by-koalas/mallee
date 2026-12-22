#!/bin/sh
# Package the desktop app as Mallee.app in a zip. Run on a Mac of the requested architecture.
set -eu
version=${1:?usage: macos/package-desktop.sh VERSION MALLEE_DESKTOP OUTPUT}
app=$(realpath "${2:?path to mallee-desktop}")
mkdir -p "${3:?output directory}"
out=$(realpath "$3")
root=$(cd "$(dirname "$0")/.." && pwd)
arch=$(uname -m)
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
test "$(lipo -archs "$app")" = "$arch" || {
    echo "Expected a Mac $arch executable at $app" >&2
    exit 1
}
test "$("$app" --version)" = "mallee-desktop $version" || {
    echo "Expected mallee-desktop $version at $app" >&2
    exit 1
}
# A library from Homebrew or the build folder would be missing on another Mac.
if otool -L "$app" | tail -n +2 | grep -vE '^[[:space:]]+(/System/Library/|/usr/lib/)'; then
    echo "$app needs a library that macOS does not have" >&2
    exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
contents="$tmp/Mallee.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$tmp/Mallee.iconset"
install -m 755 "$app" "$contents/MacOS/mallee-desktop"
install -m 644 "$root/LICENSE" "$contents/Resources/LICENSE.txt"
install -m 644 "$root/src/notes_vendor/LICENSES.txt" "$contents/Resources/NOTES-LICENSES.txt"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z $size $size "$root/macos/mallee-desktop.png" --out "$tmp/Mallee.iconset/icon_${size}x$size.png" >/dev/null
    sips -z $double $double "$root/macos/mallee-desktop.png" --out "$tmp/Mallee.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns -o "$contents/Resources/Mallee.icns" "$tmp/Mallee.iconset"

# macOS 12: gpui compiles its Metal shaders for it. The usage texts are for the agents, shells and jobs
# started from the app: macOS asks in its name, and refuses some of these outright when the text is missing.
# Web content: a preview follows plain http links, which only an app in a bundle is refused.
cat >"$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleName</key><string>Mallee</string>
    <key>CFBundleDisplayName</key><string>Mallee</string>
    <key>CFBundleIdentifier</key><string>dev.mllee.desktop</string>
    <key>CFBundleExecutable</key><string>mallee-desktop</string>
    <key>CFBundleIconFile</key><string>Mallee</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>12.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoadsInWebContent</key><true/></dict>
    <key>NSDesktopFolderUsageDescription</key><string>An agent or command running in Mallee wants to use files on your Desktop.</string>
    <key>NSDocumentsFolderUsageDescription</key><string>An agent or command running in Mallee wants to use files in your Documents folder.</string>
    <key>NSDownloadsFolderUsageDescription</key><string>An agent or command running in Mallee wants to use files in your Downloads folder.</string>
    <key>NSLocalNetworkUsageDescription</key><string>Mallee reaches your other machines, and servers your agents use, over the local network.</string>
    <key>NSAppleEventsUsageDescription</key><string>An agent or command running in Mallee wants to control another app.</string>
    <key>NSMicrophoneUsageDescription</key><string>An agent running in Mallee wants to use the microphone, for voice input.</string>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"

# "-" is an ad-hoc signature: it needs no account, and Apple Silicon starts nothing unsigned. A real one goes
# here: --sign "Developer ID Application: …" --options runtime --timestamp, then notarytool and stapler.
codesign --force --sign - "$tmp/Mallee.app"

name=mallee-desktop-macos-$(echo "$arch" | sed 's/^arm64$/aarch64/').zip
rm -f "$out/$name"
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$tmp/Mallee.app" "$out/$name"
# What a person unpacks is whole, signed and the program built here (signing changes its bytes, not its version).
mkdir "$tmp/unpacked"
ditto -x -k "$out/$name" "$tmp/unpacked"
codesign --verify --deep --strict "$tmp/unpacked/Mallee.app"
test "$(env -i PATH=/usr/bin:/bin "$tmp/unpacked/Mallee.app/Contents/MacOS/mallee-desktop" --version)" = "mallee-desktop $version"
cd "$out"
shasum -a 256 "$name" > "$name.sha256"
