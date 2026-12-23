def inbox_agent(name, who, shows, parent="a1b2c3d4", **tags):
    """An agent under the thread in front, its question on a screen high enough for all of it."""
    host, main = pane_of(parent)
    # (claude's hook says which question it is: without that the page leads to the thread)
    if "❯" in shows: tags = {"permission": name + "-1", **tags}
    pane = agent(host, main, name, who, "asks", since=str(int(time.time()) - 360), **tags)
    private("resize-window", "-t", pane, "-x", "120", "-y", "70")
    private("respawn-pane", "-k", "-t", pane, "sh", "-c", 'printf "%s" "$0"; exec sleep 3000', shows)
    return pane

def inbox_open(*asked):
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty"); s.wait("Both tests pass")
    for name, who, shows, tags in asked: inbox_agent(name, who, shows, **tags)
    # the page alone, without the agents that open beside it
    if asked and COLS >= 100: s.wait("hides this"); s.keys("C-s"); s.wait("Both tests pass", gone="hides this")
    s.keys("C-l")
    return s

INBOX_PLATFORM = """Which platform should the phone app target first?

❯ 1. iOS (Recommended)
     SwiftUI · simulator
  2. Android
     Compose · emulator on box
  3. Both
     Shared Rust core · two apps
  4. Type something.

Enter to select · ↑/↓ to navigate · Esc to cancel
"""

def choose_in_inbox(s, number):
    """Nothing is chosen in a question by itself, and none is taken while it has only just come."""
    s.wait("Tell claude something else"); time.sleep(1); s.keys(number)

def inbox_command(lines):
    return ("─" * 60 + "\n Bash command\n" + "".join(f"   {line}\n" for line in lines)
            + " Do you want to proceed?\n ❯ 1. Yes\n   2. No\n Esc to cancel\n")

@scene
def page_inbox_question():
    s = inbox_open(("phone-app", "claude", INBOX_PLATFORM, {"machine": "box"}))
    choose_in_inbox(s, "1"); s.wait("Send “iOS”"); s.shot("page-inbox-question")
    return s

@scene
def page_inbox_two():
    s = inbox_open(("phone-app", "claude", INBOX_PLATFORM, {}), ("old-builds", "claude", inbox_command(["rm -rf build/old"]), {}))
    s.wait("◆2"); s.wait("claude on this computer"); s.shot("page-inbox-two")
    return s

@scene
def page_inbox_empty():
    s = inbox_open()
    s.wait("Nothing waits on you"); s.shot("page-inbox-empty")
    return s

@scene
def page_inbox_long():
    """A command of 40 lines: cut over its choices, which stay in sight, and nothing chosen."""
    s = inbox_open(("old-builds", "claude", inbox_command([f"rm -rf build/part-{n:02}" for n in range(1, 41)]), {}))
    s.wait("shows all"); s.wait("2  No"); s.shot("page-inbox-long")
    for _ in range(20):
        if "lines shown" in s.text(): break
        was = s.text(); s.keys("PageDown")
        end = time.monotonic() + 10
        while s.text() == was and time.monotonic() < end: time.sleep(.1)
    s.wait("lines shown"); s.shot("page-inbox-long-end")
    return s

@scene
def page_inbox_codex():
    """codex's own approval: read here, answered in its terminal."""
    s = inbox_open(("plan-tests", "codex", "  Would you like to run the following command?\n\n  $ cargo test --test plans\n\n"
                    "› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n", {}))
    s.wait("Answer in Terminal"); s.shot("page-inbox-codex")
    return s

@scene
def page_inbox_words():
    """The longest words: a name, a question and choices wider than the page."""
    asks = ("Which of these should the search page do when somebody types only spaces into it, " * 3).strip(", ") + "?"
    s = inbox_open(("an-agent-with-a-name-that-goes-on-for-longer-than-its-column-is-wide", "claude",
                    asks + "\n\n❯ 1. " + "Show nothing at all and say so in a line under the field " * 3 + "\n  2. Show every product\n  3. Type something.\n\n"
                    "Enter to select · ↑/↓ to navigate · Esc to cancel\n", {}))
    s.wait("Show every product"); s.shot("page-inbox-words")
    return s

@scene
def page_inbox_unread():
    """An agent that waits with nothing on its screen a list could show."""
    s = inbox_open(("signs-in", "claude", "Open this page to sign in\n", {}))
    s.wait("Waiting on you", secs=30); s.wait("signs-in", gone="Reading the question"); s.shot("page-inbox-unread")
    return s

@scene
def page_inbox_offline():
    """A machine that can't be reached: said under what waits here."""
    # (`machine add` keeps only one that answers: written down as if it had, and an ssh of the scene's own that never gets there)
    known = HOME / "config/mallee/runtimes.json"
    known.write_text('[{"name": "mini", "ssh": "mini.invalid"}]')
    ssh = HOME / "bin/ssh"
    ssh.write_text("#!/bin/sh\necho 'ssh: connect to host mini.invalid port 22: No route to host' >&2\nexit 255\n"); ssh.chmod(0o755)
    s = inbox_open(("phone-app", "claude", INBOX_PLATFORM, {}))
    choose_in_inbox(s, "1"); s.wait("Send “iOS”"); s.wait("mini offline", secs=90); s.shot("page-inbox-offline")
    known.unlink(); ssh.unlink()    # the other scenes have no such machine
    return s

@scene
def page_inbox_typed():
    """An answer of your own, begun and not sent."""
    s = inbox_open(("phone-app", "claude", INBOX_PLATFORM, {}))
    choose_in_inbox(s, "4"); s.wait("Your own answer"); s.keys("lit:Android first, then iOS")
    s.wait("Android first, then iOS"); s.shot("page-inbox-typed")
    return s
