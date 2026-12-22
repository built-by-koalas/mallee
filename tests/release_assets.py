"""Verify an extracted release directory, or one native job's output."""
import argparse
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile

# Mach-O magic and CPU type, or ELF64 little-endian magic and e_machine.
mac = b"\xcf\xfa\xed\xfe"
elf = b"\x7fELF\x02\x01"
platforms = {
    "macos-aarch64": (mac, 4, b"\x0c\x00\x00\x01"),
    "macos-x86_64": (mac, 4, b"\x07\x00\x00\x01"),
    "linux-aarch64": (elf, 18, b"\xb7\x00"),
    "linux-x86_64": (elf, 18, b"\x3e\x00"),
}

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("directory", type=Path)
parser.add_argument("--platform", choices=platforms)
parser.add_argument("--without-desktop", action="store_true", help="expect no mallee-desktop packages")
args = parser.parse_args()
assets = {}
for platform in [args.platform] if args.platform else platforms:
    name = f"mallee-{platform}"
    assets[name] = platforms[platform]
    if platform.startswith("linux-"):
        packages = [name] if args.without_desktop else [name, f"mallee-desktop-{platform}"]
        for package in packages:
            assets[package + ".deb"] = (b"!<arch>\n", 0, b"")
            assets[package + ".rpm"] = (b"\xed\xab\xee\xdb", 0, b"")
    elif not args.without_desktop:
        assets[f"mallee-desktop-{platform}.zip"] = (b"PK\x03\x04", 0, b"")

expected = set(assets) | {name + ".sha256" for name in assets}
for path in args.directory.iterdir():
    if path.is_symlink() or not path.is_file() or path.name not in expected:
        raise SystemExit(f"Unexpected release entry: {path}")
    expected.remove(path.name)
if expected:
    raise SystemExit(f"Missing release files: {sorted(expected)}")

for name, (magic, offset, cpu) in assets.items():
    data = (args.directory / name).read_bytes()
    checksum = (args.directory / (name + ".sha256")).read_text()
    if checksum != f"{sha256(data).hexdigest()}  {name}\n":
        raise SystemExit(f"Incorrect checksum or filename for {name}")
    if not data.startswith(magic) or not data.startswith(cpu, offset):
        raise SystemExit(f"Incorrect format or architecture for {name}")
    if cpu:
        if b"https://api.github.com/repos/built-by-koalas/mallee/releases/" not in data:
            raise SystemExit(f"Missing release endpoint in {name}")
        if any(path in data for path in (b"/Users/", b"/home/", b"/private/tmp/")):
            raise SystemExit(f"Unmapped build path in {name}")

    if name.endswith(".zip"):
        with ZipFile(args.directory / name) as archive:
            entries = set(archive.namelist())
            app = "Mallee.app/Contents/"
            wanted = {app + "Info.plist", app + "MacOS/mallee-desktop", app + "Resources/Mallee.icns", app + "_CodeSignature/CodeResources"}
            if not wanted <= entries or not all(entry.startswith("Mallee.app/") for entry in entries):
                raise SystemExit(f"Not just a whole Mallee.app in {name}")
            data = archive.read(app + "MacOS/mallee-desktop")
        magic, offset, cpu = platforms[name.removeprefix("mallee-desktop-").removesuffix(".zip")]
        if not data.startswith(magic) or not data.startswith(cpu, offset):
            raise SystemExit(f"Incorrect format or architecture for the app in {name}")
        if any(path in data for path in (b"/Users/", b"/home/", b"/private/tmp/")):
            raise SystemExit(f"Unmapped build path in the app in {name}")

print(f"PASS {len(assets)} assets and checksums")
