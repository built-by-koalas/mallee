"""PW=/path/to/playwright-core python3 tests/changes_web.py target/debug/mallee"""
import os
import re
import subprocess
from frame_terminal import ui

from words_terminal import CLAUDE


def play():
    import json
    ui.make_home()
    (ui.HOME / "bin/claude").write_text(CLAUDE)
    screen = None
    try:
        screen = ui.new_frame()
        url = re.search(r'https?://\S+', ui.mallee("web","--no-open")).group()
        env = {**ui.env(), "FRAME_URL":url, "CHANNEL":"chrome", "FRAME_CHANGES":"1",
               "PW":os.environ.get("PW","playwright-core")}
        subprocess.run(["node","web/src/check.mjs"],env=env,check=True,timeout=100)
        received = (ui.HOME / "told").read_text().splitlines()
        assert len(received) == 2
        for raw in received:
            _, text = json.loads(raw)
            assert text.count("src/search.js:") == 2 and text.count("test/search.test.js:") == 1
            assert text.count("\n> ") == 3 and text.count("capital letters") == 1
    finally:
        ui.mallee("web","stop",check=False)
        if screen:
            screen.close()
        for sock in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
            if sock.is_socket():
                ui.sh("tmux","-S",str(sock),"kill-server",env=ui.env(),check=False)


if __name__ == "__main__":
    with ui.TEMP:
        play()
