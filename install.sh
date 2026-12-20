#!/bin/sh
# Installs the latest mallee release into ~/.local/bin (or $MALLEE_BIN), checked against its published checksum.
#   curl -fsSL https://raw.githubusercontent.com/built-by-koalas/mallee/main/install.sh | sh
set -eu
bin=${MALLEE_BIN:-$HOME/.local/bin}
os=$(uname -s | tr '[:upper:]' '[:lower:]' | sed 's/^darwin$/macos/')
arch=$(uname -m | sed 's/^arm64$/aarch64/')
case "$os-$arch" in
  macos-aarch64|macos-x86_64|linux-aarch64|linux-x86_64) ;;
  *) echo "mallee: no release build for $os-$arch; build from source: cargo install --locked --git https://github.com/built-by-koalas/mallee" >&2; exit 1 ;;
esac
file="mallee-$os-$arch"
url=https://github.com/built-by-koalas/mallee/releases/latest/download
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
curl -fsSLO "$url/$file"
curl -fsSLO "$url/$file.sha256"
if command -v sha256sum >/dev/null; then sha256sum -c "$file.sha256" >/dev/null; else shasum -a 256 -c "$file.sha256" >/dev/null; fi
mkdir -p "$bin"
install -m 755 "$file" "$bin/mallee"
"$bin/mallee" --version
case ":$PATH:" in
  *":$bin:"*) echo "Installed. Run mallee in a Git repository to start." ;;
  *) echo "Installed to $bin, which is not on your PATH yet. Add this line to ~/.zshrc or ~/.bashrc, then open a new terminal:"
     echo "  export PATH=\"$bin:\$PATH\"" ;;
esac
