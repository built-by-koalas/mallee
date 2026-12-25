"""Run with PW=/path/to/playwright-core python3 tests/documents_web.py target/debug/mallee."""
import json
import os
import re
import subprocess
from frame_terminal import ui
from words_terminal import CLAUDE

DESIGN = """<!--
Wide 960x600 at 0,0
Phone 390x600 at 1000,0
-->
<style>
body {margin:0;color:#203347;font:16px system-ui}
header {padding:20px;color:#234d6c;border-bottom:1px solid #ddd}
main {text-align:center;margin:128px auto 0;max-width:460px;padding:0 32px}
a {color:#234d6c;text-decoration:underline}
</style>
<script>document.body.dataset.ran='yes';fetch('https://example.invalid/')</script>
""" + "".join(f"""<section data-frame="{frame}"><header>shop　　[ zzz ]</header><main>
<h1>We couldn't find any products matching your search</h1>
<p>Check the spelling or try a shorter word.</p><a>See all products</a>
</main></section>""" for frame in ["Wide", "Phone"])

# The pretend provider uses the same versioned API as an agent writing a document.
PROVIDER = '''
def document(words):
    api=subprocess.Popen([BINARY, "api"],stdin=subprocess.PIPE, stdout=subprocess.PIPE,text=True)
    def call(**command):
        print(json.dumps(dict(id=1,version=1,command=command)),file=api.stdin,flush=True)
        result=json.loads(api.stdout.readline())
        assert "result" in result,result
        return result["result"].get("data")
    try:
        if words.startswith("Build it"):
            about=json.loads(words.split("Mallee context: ")[-1])["about"]
            version=about["version"]
            data=call(op="design",action=dict(op="version",slug=about["name"],version=version))
            Path("src/results.html").write_text(data["html"])
            return "Built version "+str(version)
        if words.startswith("draw") or words.startswith("make it shorter"):
            base=0 if words.startswith("draw") else 1
            html=DESIGN if not base else DESIGN.replace("We couldn't find any products matching your search","No matches")
            design=call(op="design",action=dict(op="write",slug="empty-results",html=html,base=base))
            call(op="link",link=dict(thread="claude:"+sid,revision=dict(kind="design",slug="empty-results",version=design["version"])))
            return "Both sizes are ready."
        return "Done"
    finally:
        api.stdin.close()
        api.wait()
'''


def prepare():
    ui.make_home()
    tools = f"BINARY={ui.BIN!r}\nDESIGN={DESIGN!r}\n" + PROVIDER
    script = CLAUDE.replace("tty.setraw(0)", tools + "\ntty.setraw(0)").replace('reply("Done: " + words.splitlines()[0])','reply(document(words))')
    (ui.HOME/"bin/claude").write_text(script)
    root = ui.HOME/"code/sydney"
    if os.getenv("DOC_PLAIN"):
        (root/".git").rename(root/".git-fixture")
        ui.SHOP=root
    write_note(root, "Original text.\n\nSearch the catalogue.\n", 0)
    return root


def write_note(root, body, base):
    action = dict(op="write",slug="search",body=body,base=base)
    request = dict(id=1,version=1,command=dict(op="note",action=action))
    result = subprocess.run([ui.BIN,"api"],cwd=root,env=ui.env(),input=json.dumps(request)+"\n",text=True,check=True,capture_output=True)
    assert json.loads(result.stdout)["result"]["data"]["version"] == base + 1


def play():
    root = prepare()
    screen = None
    try:
        screen=ui.new_frame()
        url=re.search(r'https?://\S+',ui.mallee("web","--no-open")).group()
        env={**ui.env(),"FRAME_URL":url,"CHANNEL":"chrome","FRAME_DOCS":os.environ.get("DOC_WIDTH","1440"),
             "PW":os.environ.get("PW","playwright-core"),"OUT":str(ui.OUT),"BIN":ui.BIN,"PROJECT":str(root)}
        subprocess.run(["node","web/src/check.mjs"],env=env,timeout=165,check=True)
        built = (root/"src/results.html").read_text()
        assert "No matches" in built and "Snapshot three" not in built
    finally:
        ui.mallee("web","stop",check=False)
        if screen:
            screen.close()
        for so in [*ui.ROOT.glob("tmux-*/mallee-ui-*"), *ui.ROOT.rglob("pty-*"), ui.SOCK, ui.HOME/"private.sock"]:
            if so.is_socket():
                ui.sh("tmux","-S",str(so),"kill-server",env=ui.env(),check=False)


if __name__ == "__main__":
    with ui.TEMP:
        play()
