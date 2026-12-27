"""Simulate Claude in Chrome (PW set to playwright-core) or the TUI (TEST_TUI=1). Pass the Mallee binary as argv[1]."""
import os
import re
import subprocess
import time
from frame_terminal import ui

with ui.TEMP:
    ui.make_home()
    ui.frame_settings_file()
    (ui.HOME/'config/mallee/projects').write_text(str(ui.SHOP)+'\n')
    (ui.HOME/'bin/claude').write_text("""#!/bin/sh
printf '────────────────────\\n Trust this folder?\\n\\n %s\\n\\n Files here can run code without asking. Learn more\\n\\n ❯ No, exit\\n   Yes, I trust this folder\\n\\n enter to confirm · esc to cancel\\n' "$PWD"
stty raw -echo
dd bs=1 count=3 of="$HOME/pick" 2>/dev/null
printf '\\033[2J\\033[H────────────────────\\r\\n Trust this folder?\\r\\n\\r\\n %s\\r\\n\\r\\n Files here can run code without asking. Learn more\\r\\n\\r\\n   No, exit\\r\\n ❯ Yes, I trust this folder\\r\\n\\r\\n enter to confirm · esc to cancel\\r\\n' "$PWD"
dd bs=1 count=1 of="$HOME/confirm" 2>/dev/null
printf '\\033[2J\\033[HWaiting for first message'
exec sleep 60
""")
    for a in ['codex','opencode','agy','pi','grok','gh']:
        stub=ui.HOME/'bin'/a;stub.write_text('#!/bin/sh\nexit 1');stub.chmod(0o700)
    screen=None
    terminal=os.getenv("TEST_TUI")
    try:
        if terminal:
            screen=ui.Screen(ui.SHOP, "claude", "--new", "--say", "keep this", outside=True)
            screen.wait("Trust this folder?",secs=15)
            screen.wait("Files here can run code",secs=5)
            screen.keys("2", "Enter")
        else:
            url=re.search(r'https?://\S+',ui.mallee('web','--no-open',cwd=ui.SHOP)).group()
            subprocess.run(['node','-e','''(async()=>{
        const b=await require(process.env.PW).chromium.launch({channel:"chrome"});try{
        const p=await b.newPage();await p.goto(process.env.URLQA);
        await p.locator(".frame-side button").filter({hasText:"shop"}).first().waitFor({timeout:10000});
        await p.goto(new URL("/new",p.url()).href);
        await p.getByLabel("Agent",{exact:true}).selectOption("claude");
        await p.getByLabel("Where it works",{exact:true}).selectOption("folder");
        let box=p.getByRole("textbox",{name:"What should be done"});await box.fill("keep this");
        await p.getByRole("button",{name:"Start",exact:true}).click();
        await p.getByText(/Yes, I trust this folder/).first().waitFor({timeout:18000});
        await p.getByText("Files here can run code without asking.",{exact:true}).waitFor();
        await p.getByText("keep this",{exact:true}).first().waitFor();
        await p.getByText("Try again",{exact:true}).first().waitFor();
        const choice=p.locator(".q-option").filter({hasText:"Yes, I trust this folder"});
        await choice.locator("input:enabled").waitFor({state:"attached"});
        // A moving approval card deliberately ignores early clicks.
        await p.waitForTimeout(1700);
        await choice.click();
        await p.getByText("Not sent yet.",{exact:true}).waitFor();
        await p.getByText("Send answer",{exact:true}).click({timeout:5000});
        await p.locator(".q-options").waitFor({state:"hidden",timeout:10000});

     }finally{await b.close()}})()'''],env={**ui.env(),'URLQA':url,'PW':os.environ['PW']},check=True,timeout=45)
        for name, expected in [('pick', b'\x1b[B'), ('confirm', b'\r')]:
            for _ in range(60):
                if (ui.HOME/name).exists() and (ui.HOME/name).read_bytes() == expected:
                    break
                time.sleep(.1)
            else:
                raise AssertionError(f"Claude did not receive {name}")
        print("Confirmed the exact choice and Enter on the simulated startup screen")
    finally:
        if screen:
            screen.close()
        elif not terminal:
            ui.mallee('web','stop',cwd=ui.SHOP)
        for sock in [ui.SOCK,ui.HOME/'private.sock']:
            if sock.is_socket():ui.sh('tmux','-S',str(sock),'kill-server',env=ui.env(),check=False)
