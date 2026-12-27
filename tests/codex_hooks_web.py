"""Real Codex and Chrome in a disposable workspace.

Set PW to playwright-core, MALLEE_TEST_CODEX_HOME to the signed-in profile,
MALLEE_SMOKE_BIN to the candidate binary and MALLEE_SMOKE_OUT for artifacts.
Pass MALLEE_TEST_CODEX if the real executable is not first on PATH.
"""
import json, os, re, shlex, signal, shutil, subprocess, tempfile
from pathlib import Path
source_home=Path(os.environ['MALLEE_TEST_CODEX_HOME'])
binary=Path(os.environ['MALLEE_SMOKE_BIN']).resolve()
out=Path(os.environ['MALLEE_SMOKE_OUT'])
out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='mallee-native-',dir='/tmp',ignore_cleanup_errors=True) as tmp:
    root=Path(tmp).resolve()
    project=root/'project'
    codex=root/'.codex'
    config=root/'config/mallee'
    for d in (codex, config, root/'tmux', root/'bin', project):
        d.mkdir(parents=True)
    shutil.copyfile(source_home/'auth.json',codex/'auth.json')
    (codex/'auth.json').chmod(0o600)
    (codex/'config.toml').write_text('model_reasoning_effort = "low"\nsandbox_mode = "read-only"\napproval_policy = "on-request"\n')
    def hook(command):
        (codex/'hooks.json').write_text(json.dumps({'hooks':{'SessionStart':[{'hooks':[{'type':'command','command':command}]}]}}))
    hook('printf MALLEE_HOOK_BEFORE')
    env={**os.environ,"HOME":str(root),"XDG_CONFIG_HOME":str(root/'config'),"XDG_DATA_HOME":str(root/'data'),
         "XDG_CACHE_HOME":str(root/'cache'),"TMUX_TMPDIR":str(root/'tmux'),"MALLEE_MUX_TMUX_SOCKET":str(root/'private.sock'),
         "PATH":str(root/'bin')+":"+os.environ["PATH"],"SHELL":"/bin/bash"}
    for key in ('TMUX','TMUX_PANE','CODEX_HOME','CLAUDE_CONFIG_DIR'):
        env.pop(key,None)
    executable=os.environ.get('MALLEE_TEST_CODEX') or shutil.which('codex')
    if not executable:
        raise RuntimeError('Install Codex or set MALLEE_TEST_CODEX')
    wrapper=root/'bin/codex'
    wrapper.write_text('#!/bin/sh\nexec '+shlex.quote(executable)+' "$@"\n')
    wrapper.chmod(0o700)
    for name in ('claude','pi','agy','opencode','grok','gh'):
        stub=root/'bin'/name
        stub.write_text('#!/bin/sh\nexit 1\n')
        stub.chmod(0o700)
    for args in (('init','-qb','main'),('-c','user.name=Test','-c','user.email=test@example.test','commit','--allow-empty','-qm','Scratch')):
        subprocess.run(['git',*args],cwd=project,env=env,check=True)
    (config/'tui.toml').write_text('new-layout = true\n')
    (config/'projects').write_text(str(project)+'\n')
    run=lambda *args,**opts: subprocess.run([str(binary),*args],cwd=project,env=env,**opts)
    try:
        web=run('web','--no-open',capture_output=True,text=True)
        if web.returncode: raise RuntimeError(web.stderr.strip())
        url=re.search(r'http://127.0.0.1:[0-9]+/\S+',web.stdout).group()
        test=r'''
const {chromium} = require(process.env.PW);
const fs=require("node:fs");
const assert=require("node:assert/strict");
(async()=>{
const chrome=await chromium.launch({channel:"chrome",headless:!process.env.MALLEE_VISIBLE_TEST});
const page=await chrome.newPage({viewport:{width:1400,height:950}});
try{
await page.goto(process.env.SMOKE_URL);
await page.locator(".frame-side button").filter({hasText:"project"}).first().waitFor({timeout:20000});
const u=new URL(page.url());u.pathname="/new";
await page.goto(u.href);
const agent=page.getByLabel("Agent",{exact:true});
await agent.selectOption("codex");
await page.getByLabel("Where it works",{exact:true}).selectOption("folder");
await page.getByRole("textbox",{name:"What should be done"}).fill("Reply with exactly MALLEE-NATIVE-CODEX-OK. Do not use tools or edit files.");
await page.getByRole("button",{name:"Start",exact:true}).click();
const dialog=page.getByRole("dialog",{name:"Review Codex hooks"});
const before=dialog.getByRole("region",{name:"sessionStart",exact:true}).filter({hasText:"MALLEE_HOOK_BEFORE"});
await before.getByText("printf MALLEE_HOOK_BEFORE",{exact:true}).waitFor({timeout:30000});
await page.screenshot({path:process.env.MALLEE_SMOKE_OUT+"/codex-hook-review.png"});
fs.writeFileSync(process.env.HOOK_FILE,JSON.stringify({hooks:{SessionStart:[{hooks:[{type:"command",command:"printf MALLEE_HOOK_AFTER > hook-proof"}]}]}}));
await before.getByRole("button",{name:"Approve this hook"}).click();
await dialog.getByText(/That hook changed or can no longer be approved/).waitFor({timeout:30000});
assert(!fs.readFileSync(process.env.CODEX_CONFIG,"utf8").includes("trusted_hash"));
await dialog.getByRole("button",{name:"Reload hooks"}).click();
const after=dialog.getByRole("region",{name:"sessionStart",exact:true}).filter({hasText:"MALLEE_HOOK_AFTER"});
await after.getByRole("button",{name:"Approve this hook"}).click();
await after.getByText("trusted",{exact:true}).waitFor({timeout:30000});
await dialog.getByRole("button",{name:/^Start Codex$|^Start with untrusted hooks skipped$/}).click();
await page.locator("main").getByText("MALLEE-NATIVE-CODEX-OK",{exact:true}).waitFor({timeout:80000});
assert.equal(await page.getByText("Unknown thread",{exact:true}).count(),0);
assert.match(new URL(page.url()).pathname,/^\/t\/codex(?:%3A|:)/i);
await page.screenshot({path:process.env.MALLEE_SMOKE_OUT+"/codex-live-reply.png"});
const box=page.getByRole("textbox",{name:/Message to codex/i});
await box.fill("Join MALLEE, WEB and AGAIN with hyphens. Reply with only the result. No tools or edits.");
await box.press("Enter");
await page.locator("main").getByText("MALLEE-WEB-AGAIN",{exact:true}).waitFor({timeout:80000});
console.log("Chrome received a second reply in the same thread");
const address=page.url();
await page.goto(new URL("/new",address).href);
await page.getByRole("textbox",{name:"What should be done"}).waitFor();
await page.locator(".frame-search button.row").click();
const search=page.getByRole("dialog",{name:"Search",exact:true});
await search.getByRole("textbox").fill("MALLEE-NATIVE-CODEX-OK");
await search.getByRole("button",{name:/MALLEE-NATIVE-CODEX-OK/}).first().click();
await page.waitForURL(u=>u.pathname===new URL(address).pathname);
await page.locator("main").getByText("MALLEE-WEB-AGAIN",{exact:true}).waitFor();
await page.screenshot({path:process.env.MALLEE_SMOKE_OUT+"/codex-web-reopened.png"});
console.log("Search reopened the exact Codex thread and follow-up in Chrome");
await box.fill("Join MALLEE, WEB and REOPENED with hyphens. Reply only with this result. No tools or edits.");
await box.press("Enter");
await page.locator("main").getByText("MALLEE-WEB-REOPENED",{exact:true}).waitFor({timeout:80000});
assert.equal(page.url(),address);
console.log("Follow-up delivered after reopening in Chrome");
await box.fill("Use apply_patch once to add a new file web-proof.txt containing just WEBPROOF. No shell or other tools. Reply only FILE-CREATED after success.");
await box.press("Enter");
const card=page.locator(".q-options");
await card.waitFor({timeout:80000});
await page.waitForTimeout(1800);
const question=await page.locator("main").innerText();
assert.match(question,/Allow it to change files\?[\s\S]*add [^\n]*web-proof\.txt[\s\S]*WEBPROOF/);
const yes=card.locator(".q-option").first();
assert.match(await yes.innerText(),/^\s*(1\s*)?Yes\s*$/);
await yes.click();
await page.getByText("Send answer",{exact:true}).click({timeout:5000});
await page.locator("main").getByText("FILE-CREATED",{exact:true}).waitFor({timeout:75000});
console.log("Chrome approved a Codex file change once");
const stop=require("node:child_process").spawnSync(process.env.MALLEE_SMOKE_BIN,["web","stop"],{timeout:10000,encoding:"utf8"});
assert.equal(stop.status,0,stop.stderr);
assert.match(stop.stdout,/is stopped/);
console.log("Stopped the web server with Chrome still open");
console.log("Chrome approved the exact changed hook after review, started real Codex, and displayed the reply automatically");
}catch(e){console.error((await page.locator("body").innerText()).slice(-2500)); throw e}finally{await chrome.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
'''
        subprocess.run(['node','-e',test],env={**env,'SMOKE_URL':url,'HOOK_FILE':str(codex/'hooks.json'),'CODEX_CONFIG':str(codex/'config.toml')},check=True,timeout=285)
        assert (project/'hook-proof').read_text()=='MALLEE_HOOK_AFTER', 'The approved hook did not run'
        assert (project/'web-proof.txt').read_text().strip()=='WEBPROOF'
        streams=root/'cache/mallee/streams'
        records=[p for p in streams.glob('w-*/wire') if p.read_text()=='codex']
        assert len(records)==1, "Codex was not managed by exactly one app-server stream"
        print("Verified one Mallee Codex app-server stream")
        # Only the outer test display runs in tmux. The agent must use the wire.
        import time
        def display(*args):
            return subprocess.check_output(['tmux','-S',str(root/'display.sock'),'-f','/dev/null',*args],env=env,cwd=project,text=True)
        def expect(text, timeout):
            until=time.monotonic()+timeout
            while time.monotonic()<until:
                screen=display('capture-pane','-pt','ui')
                if text in screen:
                    return screen
                time.sleep(.2)
            raise AssertionError(f"Missing {text!r}\n{screen}")
        display('new-session','-d','-s','ui','-x','150','-y','40','env','MALLEE_START=here',str(binary),'codex','--new')
        expect('codex',20)
        time.sleep(1)
        display('send-keys','-t','ui','-l','Join MALLEE, TUI and PASS with hyphens. Reply with only the result. No tools or edits.')
        expect('Join MALLEE',8)
        display('send-keys','-t','ui','Enter')
        screen=expect('MALLEE-TUI-PASS',80)
        display('send-keys','-t','ui','-l','Join MALLEE, TUI and AGAIN with hyphens. Reply with only the result. No tools or edits.')
        expect('TUI and AGAIN',8)
        display('send-keys','-t','ui','Enter')
        screen=expect('MALLEE-TUI-AGAIN',80)
        print('TUI received a second reply in the same thread')
        display('send-keys','-t','ui','C-k')
        expect('Search anything',8)
        display('send-keys','-t','ui','-l','MALLEE-NATIVE-CODEX-OK')
        expect('Ctrl+R read only',12)
        display('send-keys','-t','ui','Enter')
        expect('MALLEE-WEB-AGAIN',25)
        expect('MALLEE-WEB-REOPENED',15)
        display('send-keys','-t','ui','-l','Join MALLEE, CROSS and REOPENED with hyphens. Reply only with this result. No tools or edits.')
        expect('CROSS and REOPENED',8)
        display('send-keys','-t','ui','Enter')
        expect('MALLEE-CROSS-REOPENED',80)
        print('TUI sent a follow-up in the reopened Chrome conversation')
        display('send-keys','-t','ui','C-k')
        expect('Search anything',8)
        display('send-keys','-t','ui','-l','Join MALLEE, TUI and PASS')
        expect('Ctrl+R read only',12)
        display('send-keys','-t','ui','C-r')
        expect('Read only · recent messages',10)
        display('send-keys','-t','ui','Escape')
        expect('Ctrl+R read only',12)
        display('send-keys','-t','ui','Enter')
        time.sleep(1)
        screen=expect('MALLEE-TUI-AGAIN',15)
        assert 'Ctrl+R read only' not in screen and 'ambiguous' not in screen, screen
        print('TUI search returned to the Codex conversation')
        (out/'codex-tui.txt').write_text(screen)
        assert len(list(streams.glob('w-*/wire')))==2
        assert not (root/'private.sock').exists(), 'An agent started a tmux server'
        print('TUI displayed the real Codex response automatically')
        display('send-keys','-t','ui','-l','Use apply_patch once to create a file tui-proof.txt containing TUIPROOF. No other tools. If refused, stop and reply with only the uppercase form of declined.')
        display('send-keys','-t','ui','Enter')
        question=expect('Allow it to change files?',80)
        assert 'tui-proof.txt' in question and 'TUIPROOF' in question and 'No' in question,question
        time.sleep(1)  # The terminal rejects keys during the first 700 ms.
        display('send-keys','-t','ui','3','Enter')
        expect('DECLINED',60)
        assert not (project/'tui-proof.txt').exists()
        print('TUI refused a Codex file change')
    finally:
        (codex/'auth.json').unlink(missing_ok=True)
        run('web','stop',capture_output=True)
        for sock in [root/'display.sock',root/'private.sock', *root.glob('tmux/tmux-*/*')]:
            if sock.is_socket():
                subprocess.run(['tmux','-S',str(sock),'kill-server'],env=env,capture_output=True)
        for pidfile in (root/'cache/mallee/streams').glob('w-*/pid'):
            pid=int(pidfile.read_text())
            try:
                os.killpg(pid,signal.SIGTERM)
            except ProcessLookupError:
                pass
