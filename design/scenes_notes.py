# Scenes for the read-only Notes page (P9).

def _note_file(name, text):
    p = HOME / f".note-{name}.md"
    p.write_text(text)
    return p

def _seed_notes():
    relay_v1 = _note_file("relay-v1", (
        "Maya has a fix on her computer. Devon is on the train. He needs one test result and a question about the patch.\n\n"
        "## What the group sees\n"
        "Maya previews two lines and checks who's in #core before she posts.\n\n"
        "> All 12 tests passed.\n"
        "> What if I switch plans while writing a comment?\n\n"
        "## When someone joins\n"
        "A new member sees future posts by default.\n\n"
        "## Offline drafts\n"
        "The reply goes out when the connection returns.\n"
    ))
    relay_v2 = _note_file("relay-v2", (
        "Maya has a fix on her computer. Devon is on the train. He needs one test result and a question about the patch.\n\n"
        "## What the group sees\n"
        "Maya previews two lines and checks who's in #core before she posts.\n\n"
        "> All 12 tests passed.\n"
        "> What if I switch plans while writing a comment?\n\n"
        "## When someone joins\n"
        "New members see future posts. An owner or admin can share earlier posts separately. The preview lists each post and who will receive it.\n\n"
        "## Offline drafts\n"
        "Devon writes a reply offline. If the group has changed when he reconnects, Mallee shows him who joined and waits for him to send the draft.\n"
    ))
    iphone = _note_file("iphone", "The phone app uses one card for answers to an agent's questions.\n")
    shared = _note_file("shared", "Both people read the same post and keep private thoughts local.\n")
    order = _note_file("order", "Reviews open in reading order so the main change comes first.\n")
    mallee("notes", "write", "plan/iphone", "--title", "Mallee on iPhone", "--by", "codex", "--file", str(iphone))
    mallee("notes", "write", "plan/shared", "--title", "One shared thread", "--by", "claude", "--file", str(shared))
    mallee("notes", "write", "plan/order", "--title", "Review in reading order", "--by", "agy", "--file", str(order))
    mallee("notes", "write", "plan/relay", "--title", "Sharing a thread", "--by", "claude", "--file", str(relay_v1))
    # Give plan/relay the newest timestamp so it sits first under Last edited.
    time.sleep(1.1)
    mallee("notes", "write", "plan/relay", "--title", "Sharing a thread", "--by", "codex", "--file", str(relay_v2))
    mallee("notes", "comment", "plan/relay", "--quote", "who will receive it.", "--by", "claude",
           "What if a new reply quotes a post the person can't see?")
    mallee("notes", "comment", "plan/iphone", "--quote", "one card for answers", "--by", "codex",
           "Should a single question hide its number?")

def _open_notes():
    s = Screen(HOME / "code/sydney", "claude", "--thread", "a1b2c3d4-fix-empty")
    s.wait("Both tests pass")
    s.keys("C-z", "e")
    s.to("Notes")
    s.keys("Enter")
    s.wait("Notes")
    return s

@scene
def page_notes_full():
    _seed_notes()
    s = _open_notes()
    s.wait("Sharing a thread")
    s.shot("page-notes-full")
    return s

@scene
def page_notes_empty():
    s = _open_notes()
    s.wait("No notes yet.")
    s.shot("page-notes-empty")
    return s

@scene
def page_notes_note():
    _seed_notes()
    s = _open_notes()
    s.wait("Sharing a thread")
    s.keys("Enter")
    s.wait("When someone joins")
    s.wait("What if a new reply")
    s.shot("page-notes-note")
    return s

@scene
def page_notes_versions():
    _seed_notes()
    s = _open_notes()
    s.wait("Sharing a thread")
    s.keys("Enter")
    s.wait("plan/relay")
    s.keys("v")
    s.wait("2 passages changed")
    s.shot("page-notes-versions")
    return s

@scene
def page_notes_filter():
    _seed_notes()
    s = _open_notes()
    s.wait("Sharing a thread")
    s.keys("/", "lit:iPhone")
    s.wait("Mallee on iPhone", gone="Review in reading order")
    s.shot("page-notes-filter")
    return s

@scene
def page_notes_long():
    body = _note_file("long", (
        "This note has an unusually long paragraph to check wrapping across 80, 96, 100 and 160 columns without clipping any word or pushing past the right margin.\n\n"
        "## Very long heading for checking wrapping behavior across narrow and wide terminals alike\n"
        "- A bullet item that continues onto a second line so indentation after the bullet mark is easy to see.\n"
        "- A second item with `inline_code_identifier_that_is_fairly_long` inside the sentence.\n"
    ))
    mallee("notes", "write", "plan/very-long-note-name",
           "--title", "A very long note title that should truncate cleanly at eighty columns without spilling over",
           "--by", "claude", "--file", str(body))
    s = _open_notes()
    s.wait("A very long note title")
    s.shot("page-notes-long")
    return s

@scene
def page_notes_failure():
    notes_dir = SHOP / ".git/mallee-notes"
    notes_dir.mkdir(parents=True, exist_ok=True)
    (notes_dir / "notes.db").write_bytes(b"not a sqlite database")
    s = _open_notes()
    s.wait("not a database")
    s.shot("page-notes-failure")
    return s

@scene
def page_notes_missing():
    body = _note_file("gone", "Temporary note body that will be deleted while open.\n")
    mallee("notes", "write", "plan/gone", "--title", "Temporary note", "--by", "claude", "--file", str(body))
    s = _open_notes()
    s.wait("Temporary note")
    s.keys("Enter")
    s.wait("Temporary note body")
    (SHOP / ".git/mallee-notes/plan/gone.md").unlink()
    s.wait("no longer here", secs=15)
    s.shot("page-notes-missing")
    return s
