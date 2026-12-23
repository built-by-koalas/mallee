"""The release workflow without the desktop app: the CLI ships, the platform is marked and the run goes red.
Runs the steps' own scripts from package.yml in temporary folders, with stand-ins for what they build and call.
Run python3 tests/release_fallback.py [workflow file]."""
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import textwrap

VERSION = "9.8.7"
root = Path(__file__).resolve().parent.parent
workflow = Path(sys.argv[1]) if len(sys.argv) > 1 else root / ".github/workflows/package.yml"


def steps(job):
    """The job's steps as text, in order."""
    found = re.search(rf"^  {job}:\n((?:    .*\n|\n)+)", workflow.read_text() + "\n", re.M)
    if not found or "    steps:\n" not in found[1]:
        raise SystemExit(f"No {job} job with steps in {workflow}")
    return re.split(r"^      - ", found[1].split("    steps:\n", 1)[1], flags=re.M)[1:]


def script(job, name):
    """The step's script, and the command GitHub runs it with."""
    step = next((step for step in steps(job) if step.startswith(f"name: {name}\n")), "")
    found = re.search(r"^        run: \|\n((?:          .*\n|\n)+)", step, re.M)
    if not found:
        raise SystemExit(f"No step '{name}' with a script in the {job} job of {workflow}")
    text = textwrap.dedent(found[1])
    assert "${{" not in text, f"'{name}' has an expression only GitHub can fill in"
    strict = re.search(r"^        shell: bash$", step, re.M)
    return text, ["bash", "--noprofile", "--norc", "-eo", "pipefail"] if strict else ["bash", "-e"]


# Stand-ins. FAIL names the one that fails; each leaves what the real one leaves for the next.
CARGO = r"""#!/bin/sh
case "$*" in
  *desktop/Cargo.toml*)
    test "$FAIL" != build || exit 101
    mkdir -p desktop/target/release && echo app > desktop/target/release/mallee-desktop ;;
  *)
    for bin in target/release "target/$(uname -m)-unknown-linux-musl/release"; do
      mkdir -p "$bin" && printf '#!/bin/sh\necho "mallee %s"\n' "$VERSION" > "$bin/mallee" && chmod +x "$bin/mallee"
    done ;;
esac
"""
PACKAGE_CLI = r"""#!/bin/sh
cp "$2" "$3/mallee-$PLATFORM"
for file in "" .deb .rpm; do echo sum > "$3/mallee-$PLATFORM$file.sha256"; done
echo deb > "$3/mallee-$PLATFORM.deb"; echo rpm > "$3/mallee-$PLATFORM.rpm"
"""
# a failed packaging has already left a file behind
PACKAGE_DESKTOP = r"""#!/bin/sh
test -s "$2" || exit 1
echo package > "$3/mallee-desktop-$PLATFORM.package"
test "$FAIL" != package || exit 1
echo sum > "$3/mallee-desktop-$PLATFORM.package.sha256"
"""
ASSETS = """import os, sys
print("asset check:", *sys.argv[1:])
if os.environ["FAIL"] == "assets" and "--without-desktop" not in sys.argv:
    raise SystemExit("Unmapped build path")
"""


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    path.chmod(0o755)


def run(step, folder, **env):
    text, shell = step
    write(folder / "step.sh", text)
    env = dict(os.environ, PATH=f"{folder}/bin:{os.environ['PATH']}", VERSION=VERSION, **env)
    done = subprocess.run([*shell, "step.sh"], cwd=folder, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
    return done.returncode, done.stdout


def files(folder):
    return {path.name for path in folder.iterdir()} if folder.is_dir() else set()


package = script("package", "Build and verify native assets")
for platform, system, machine in [("macos-aarch64", "macOS", "arm64"), ("linux-x86_64", "Linux", "x86_64")]:
    cli = {f"mallee-{platform}"} | ({f"mallee-{platform}.deb", f"mallee-{platform}.rpm"} if system == "Linux" else set())
    cli |= {name + ".sha256" for name in cli}
    app = {f"mallee-desktop-{platform}.package", f"mallee-desktop-{platform}.package.sha256"}
    for fail in ["", "build", "package", "assets"]:
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp).resolve()
            write(temp / "bin/cargo", CARGO)
            write(temp / "bin/uname", f"#!/bin/sh\necho {machine}\n")
            write(temp / "bin/shasum", "#!/bin/sh\necho sum\n")
            for name in ["sudo", "rustup", "codesign"]:
                write(temp / "bin" / name, "#!/bin/sh\nexit 0\n")
            write(temp / "linux/package.sh", PACKAGE_CLI)
            write(temp / "linux/desktop-build-deps", "")
            write(temp / platform.split("-")[0] / "package-desktop.sh", PACKAGE_DESKTOP)
            write(temp / "tests/release_assets.py", ASSETS)
            write(temp / "tests/update.py", "")
            code, output = run(package, temp, FAIL=fail, PLATFORM=platform, RUNNER_OS=system)
            case = f"{platform}, {fail or 'nothing'} fails"
            # the CLI always ships
            assert code == 0, f"{case}: the step ends with {code}\n{output}"
            assert files(temp / "dist") == cli | (set() if fail else app), f"{case}: dist has {sorted(files(temp / 'dist'))}\n{output}"
            assert files(temp / "missing") == ({platform} if fail else set()), f"{case}: marked {files(temp / 'missing')}\n{output}"
            if fail:
                assert (temp / "missing" / platform).read_text() == platform + "\n", case
            warned = f"::warning::mallee-desktop was not packaged for {platform}" in output.splitlines()
            assert warned == bool(fail), f"{case}: warned {warned}\n{output}"
            # what ships is checked last, as it is
            last = [line for line in output.splitlines() if line.startswith("asset check:")][-1].split()
            assert last[2:5] == ["dist", "--platform", platform] and ("--without-desktop" in last) == bool(fail), f"{case}: {last}"
            print(f"PASS {case}: exit 0, the CLI ships, {'without the app, marked missing' if fail else 'with the app, no marker'}")

name = "Fail when the desktop app is missing"
last = script("release", name)
assert steps("release")[-1].startswith(f"name: {name}\n"), f"'{name}' is not the release job's last step"
for markers in [[], ["macos-aarch64"], ["macos-aarch64", "linux-x86_64"]]:
    with tempfile.TemporaryDirectory() as temp:
        temp = Path(temp).resolve()
        for platform in markers:
            write(temp / "missing" / platform, platform + "\n")
        code, output = run(last, temp)
        error = f"::error::v{VERSION} was drafted without mallee-desktop: it failed to build or package on {','.join(sorted(markers))}\n"
        assert (code, output) == ((1, error) if markers else (0, "")), f"markers {markers}: exit {code}\n{output}"
        print(f"PASS release job's last step, markers {markers}: exit {code}")
