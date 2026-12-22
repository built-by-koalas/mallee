#!/usr/bin/env python3
"""opencode's own box, made up: a long paste is drawn folded, and only Enter sends what is in it.
opencode_box.py <file>: what is sent, a JSON string a line. For the tests of every way words are sent."""
import json, os, select, sys, textwrap, time, tty

out = open(sys.argv[1], "a", buffering=1)
tty.setraw(0)
rows, box, folds = [], "", []


def lines(words):
    """As wide as its box."""
    return [row for line in words.split("\n") for row in textwrap.wrap(line, 84) or [""]]


def draw():
    shown = box
    for words, label in folds: shown = shown.replace(words, label)
    typed = "".join(f"  ┃  {line}\r\n" for line in lines(shown))
    os.write(1, ("\033[2J\033[H" + "".join(rows[-24:]) + f"{typed}  ┃\r\n  ┃  Build · Kimi K3.1 Pro OpenCode Go\r\n  ╹{'▀' * 90}\r\n  ~/src/garden:main").encode())


def said(words):
    print(json.dumps(words), file=out)
    rows.extend(["  ┃\r\n", *(f"  ┃  {line}\r\n" for line in lines(words)), "  ┃\r\n\r\n", *(f"     {line}\r\n" for line in lines("Reply to " + words)), "\r\n", "     Build · Kimi K3.1 Pro · 3.0s · 40 tok/s\r\n\r\n"])


def writes(other):
    """A long reply, its message scrolled off, until two Escapes: two read at once are one, as opencode reads them."""
    n = armed = 0
    while armed < 2:
        n += 1
        above = other() or "".join(f"     {i}. A line of the long reply.\r\n" for i in range(n + 30, n + 54))
        os.write(1, ("\033[2J\033[H" + above + f"  ┃\r\n  ┃  Build · Kimi K3.1 Pro OpenCode Go\r\n  ╹{'▀' * 90}\r\n   ⬝⬝■■ esc {'again to ' if armed else ''}interrupt").encode())
        if select.select([0], [], [], .1)[0]:
            keys = os.read(0, 64)
            with open(out.name + ".keys", "a") as log: print(json.dumps(keys.decode()), file=log)
            armed += b"\033" in keys


def main(sent=lambda words: None, other=lambda: ""):
    """`sent` is told each message too; `other` is what it draws while it writes long, if anything."""
    global box
    os.write(1, b"\033[?2004h")
    draw()
    typed = b""
    while piece := os.read(0, 65536):
        typed += piece
        while typed:
            if b"\033[200~".startswith(typed[:6]) and len(typed) < 6: break
            if typed.startswith(b"\033[200~"):
                if b"\033[201~" not in typed: break
                pasted, typed = typed[6:].split(b"\033[201~", 1)
                words = pasted.decode().replace("\r\n", "\n").replace("\r", "\n")
                count = words.strip().count("\n") + 1
                if count >= 3 or len(words.strip()) > 150:
                    folds.append((words.strip(), f"[Pasted ~{count} lines]"))
                    words = words.strip()
                if words.startswith(("slowly", "half way")):
                    # drawn in pieces over 4 seconds, or never the rest; Enter meanwhile sends what is there
                    whole, words = words, ""
                    for i in range(1, 9 if whole.startswith("slowly") else 5):
                        words = whole[:len(whole) * i // 8]
                        box += words
                        draw()
                        if select.select([0], [], [], .5)[0]: break
                        box = box[:len(box) - len(words)]
                    else: box += words
                    continue
                box += words
            elif typed[:1] == b"\x15":
                box, typed = "", typed[1:]
            elif typed[:1] == b"\r":
                typed = typed[1:]
                if box.strip():
                    sent(box)
                    if box.startswith("write long"): writes(other)
                    said(box)
                box = ""
                folds.clear()
            else:
                n = next((i for i, c in enumerate(typed) if c in (13, 21, 27)), len(typed)) or 1
                try: words = typed[:n].decode()
                except UnicodeDecodeError: break
                box, typed = box + words, typed[n:]
        draw()


if __name__ == "__main__": main()
