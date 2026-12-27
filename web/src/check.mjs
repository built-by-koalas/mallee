// The message box, Stop, what waits and a new thread, played in a browser on made-up data. With `npm run dev` running:
// PW=<path of playwright-core> [AT=http://127.0.0.1:5173] node src/check.mjs [part of a rule's name]
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { inChat } from "./chat.mjs";

const pw = createRequire(import.meta.url)(process.env.PW ?? "playwright-core");
const AT = process.env.AT ?? "http://127.0.0.1:5173";
const browser = inChat(await pw[process.env.BROWSER ?? "chromium"].launch({channel:process.env.CHANNEL}));

// A disposable opener captures the local launch file from the terminal's o key.
if(process.env.DOC_FROM_TERMINAL){
  try {
    const p=await browser.fresh();
    assert.equal(process.env.CHANNEL,"chrome");
    await p.goto(process.env.DOC_FROM_TERMINAL);
    await p.locator("aside .doc-tab").getByRole("button",{name:"Title, Phone",exact:true}).waitFor({timeout:12000});
    assert.equal(new URL(p.url()).hostname,"127.0.0.1");
    console.log("Opened the same design in Chrome");
  } finally {await browser.close()}
  process.exit(0);
}

// FRAME_URL is a fresh loopback address from an isolated mallee web --no-open
// with New layout on, fixture histories and no waiting questions.
if (process.env.FRAME_URL) {
  const url = new URL(process.env.FRAME_URL);
  assert.equal(url.hostname, "127.0.0.1");
  assert.equal(process.env.CHANNEL,"chrome");
  const p = await browser.fresh();
  p.setDefaultTimeout(6000);
  const errors=[];
  p.on("pageerror", e=>errors.push(e.message));
  p.on("response",r=>{if(r.status()>=400)console.error("HTTP",r.status(),new URL(r.url()).pathname)});
  p.on("console", m=>{ if (["error","warning"].includes(m.type())) errors.push(m.text()); });
  const dropPicture = pane => pane.evaluate(async section=>{
    const dataTransfer=new DataTransfer();
    const canvas=document.createElement("canvas");
    const blob=await new Promise(resolve=>canvas.toBlob(resolve));
    dataTransfer.items.add(new File([blob],"plot.png",{type:"image/png"}));
    for(const name of ["dragover","drop"])section.dispatchEvent(new DragEvent(name,{bubbles:true,cancelable:true,dataTransfer}));
  });
  const button = name => p.getByRole("button", {name,exact:true});
  const chord = async key => {await p.keyboard.press("Control+z"); await p.keyboard.press(key);};
  const side = p.locator("nav.frame-side");
  const tools = p.locator("aside[aria-label]");
  if(["loading","around","game","gone-link","large-search","peer-sidebar","peer-tabs","empty-docs","states","first","ended","missing-folder","signed-out","no-agents","all-settings","paired-settings"].includes(process.env.BUILD_MODE)){
    const width=Number(process.env.FRAME_RUNS),phone=width===390;
    const shot=async stage=>{
      for(const colorScheme of ["light","dark"]){
        await p.emulateMedia({colorScheme});
        await p.waitForTimeout(240);
        assert(await p.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth));
        await p.screenshot({path:process.env.OUT+"/around-"+stage+"-"+colorScheme+".png"});
      }
    };
    const {execFileSync}=await import("node:child_process");
    const call=command=>{
      const input=JSON.stringify({id:1,version:1,command})+"\n";
      const result=JSON.parse(execFileSync(process.env.BIN,["api"],{cwd:process.env.PROJECT,input,encoding:"utf8"}));
      assert(!result.error,JSON.stringify(result.error));
      return result.result.data;
    };
    function review(id){
      const app="repair",act=action=>call({op:"act",app,action});
      act({op:"create",id,title:"Search "+id,fields:{goal:"Fix search"}});
      const {stamp}=call({op:"preview",app,record:id,factory:"work"});
      const started=act({op:"start",id,factory:"work",request:"start-"+id,stamp});
      const {run}=started.records.find(r=>r.id===id).runs[0];
      act({op:"worker",id,run:run.id,step:"fix",attempt:1,command:{complete:{output:"Search fixed"}}});
    }
    try{
      let pending=0,peak=0;
      let projectsReady=()=>{};
      const projectGate=new Promise(resolve=>{projectsReady=resolve});
      if(process.env.BUILD_MODE==="loading"){
        await p.route("**/api/do",async route=>{
          const {method}=route.request().postDataJSON();
          if(method==="side")peak=Math.max(peak,++pending);
          if(method==="side")await projectGate;
          if(method==="settings")await new Promise(resolve=>setTimeout(resolve,1100));
          if(method==="side")pending--;
          await route.continue();
        });
      }
      if(process.env.BUILD_MODE==="states")await p.addInitScript(()=>{
        const get=window.fetch;
        let offline=false,changed=false,controller;
        window.disconnectFixture=(mode)=>{
          offline=mode==="offline";
          changed=mode==="updated";
          if(offline||changed)controller?.abort();
          else window.dispatchEvent(new Event("focus"));
        };
        window.fetch=(input,init)=>{
          if(input!=="/api/stream")return get(input,init);
          if(offline)return Promise.reject(new TypeError("fixture disconnected"));
          if(changed)return Promise.resolve(new Response(JSON.stringify({event:"hello",version:"test-update",stream:"test",host:"local",os:"mac",layout:{new_layout:true}})+"\n"));
          controller=new AbortController();
          return get(input,{...init,signal:AbortSignal.any([controller.signal,init.signal])});
        };
      });
      await p.setViewportSize({width,height:phone?844:width===1180?760:900});
      await p.goto(url.href);
      if(process.env.BUILD_MODE==="loading"){
        await side.getByText("Loading projects…",{exact:true}).waitFor();
        await button("Settings").first().click();
        await p.getByText("Loading settings…",{exact:true}).waitFor();
        await p.screenshot({path:process.env.OUT+"/loading.png"});
        await p.locator(".frame-settings .setting").first().waitFor();
        await button("Close Settings").click();
        await side.getByRole("button",{name:"Apps",exact:true}).click();
        await p.getByRole("tab",{name:"Apps",exact:true}).waitFor({timeout:4000});
        await side.getByRole("button",{name:/^Inbox/}).click();
        await p.getByRole("tab",{name:"Inbox",exact:true}).waitFor({timeout:4000});
        assert.equal(peak,1,"activity updates must not overlap a pending project scan");
        const fresh=new URL(p.url());
        fresh.pathname="/new";
        await p.goto(fresh.href);
        await p.getByRole("textbox",{name:"What should be done"}).waitFor({timeout:4000});
        await side.getByText("Loading projects…",{exact:true}).waitFor({timeout:4000});
        projectsReady();
        await side.getByRole("button",{name:/Empty search returns everything/}).first().waitFor();
        assert.deepEqual(errors,[]);
        console.log("Settings and projects loaded with slow requests");
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="no-agents"){
        await p.getByText("No agents here yet",{exact:true}).waitFor();
        await shot("no-agent");
        await button("How to install one").press("Enter");
        await p.getByText("Get an agent",{exact:true}).waitFor();
        await shot("install");
        assert.deepEqual(errors,[]);
        console.log("Installation help",width);
        await browser.close();
        process.exit(0);
      }
      if(["first","ended","missing-folder","signed-out"].includes(process.env.BUILD_MODE)){
        await p.getByText("No projects yet",{exact:true}).waitFor();
        const signedOut=process.env.BUILD_MODE==="signed-out";
        if(!signedOut)await shot("first");
        await button("Open a folder").click();
        const folder=p.getByRole("dialog");
        await folder.getByRole("button",{name:"Library demo",exact:true}).press("Enter");
        await folder.locator("footer .pri").click();
        const message=p.locator("main .first textarea");
        await p.locator('main select[aria-label="Agent"]').selectOption("claude");
        await message.fill("Describe the library");
        if(signedOut){
          const {writeFileSync,readFileSync}=await import("node:fs");
          writeFileSync(process.env.PROJECT+"/signed-out","yes");
          await message.press("Enter");
          await p.getByText("claude isn't signed in.",{exact:true}).waitFor({timeout:18000});
          const draft=p.locator("main .dock textarea").first();
          await draft.fill("Keep this question");
          await draft.press("Enter");
          await button("Sign in").press("Enter");
          await p.getByText(/Open this thread in Mallee/).waitFor();
          await shot("signed-out");
          assert.equal(await draft.inputValue(),"Keep this question");
          const told=readFileSync(process.env.PROJECT+"/told","utf8").trim().split("\n");
          assert.deepEqual(told.map(line=>JSON.parse(line)[1]),["Describe the library"]);
          assert.deepEqual(errors,[]);
          console.log("Signed out with draft intact",width);
          await browser.close();
          process.exit(0);
        }
        await shot("new");
        if(process.env.BUILD_MODE==="first"){
          const ready=Promise.withResolvers();
          await p.route("**/api/do",async route=>{
            if(route.request().postDataJSON().method==="begin")await ready.promise;
            return route.continue();
          });
          try{
            await message.press("Enter");
            const progress=p.getByText("Starting claude…",{exact:true});
            assert.equal(await progress.count(),0);
            await progress.waitFor({timeout:5000});
            await shot("starting");
          }finally{ready.resolve()}
        }else await message.press("Enter");
        await p.getByText("Done: Describe the library",{exact:true}).first().waitFor({timeout:18000});
        await shot("answered");
        const draft=p.locator("main .dock textarea").first();
        if(process.env.BUILD_MODE==="ended"){
          const {writeFileSync,readFileSync,unlinkSync}=await import("node:fs");
          const home=process.env.PROJECT;
          await draft.fill("work on the catalogue");
          await draft.press("Enter");
          await p.getByText("work on the catalogue",{exact:true}).first().waitFor();
          await draft.fill("Keep this question");
          await p.waitForTimeout(1000);
          writeFileSync(home+"/end-turn","yes");
          await p.getByText("It said: connection closed",{exact:true}).waitFor({timeout:12000});
          await shot("ended");
          await p.locator(".ending summary").press("Enter");
          await p.locator(".ending pre").filter({hasText:"connection closed"}).waitFor();
          await shot("ended-terminal");
          await p.waitForTimeout(2100); // A later observer poll must not replace the crash with a user stop.
          unlinkSync(home+"/end-turn");
          await button("Go on").click();
          await p.getByText("Done: Go on from where you stopped.",{exact:true}).first().waitFor({timeout:18000});
          assert.equal(await draft.inputValue(),"Keep this question");
          const told=readFileSync(home+"/told","utf8").trim().split("\n").map(line=>JSON.parse(line));
          assert.equal(new Set(told.map(([id])=>id)).size,1);
          assert.deepEqual(told.map(([,words])=>words),["Describe the library","work on the catalogue","Go on from where you stopped."]);
          assert.deepEqual(errors,[]);
          console.log("Agent exited and resumed once",width);
          await browser.close();
          process.exit(0);
        }
        if(process.env.BUILD_MODE==="missing-folder"){
          const {renameSync,readFileSync}=await import("node:fs");
          const home=process.env.PROJECT;
          await draft.fill("Keep this question");
          renameSync(home+"/Library demo",home+"/Moved library");
          const find=button("Find it");
          await find.waitFor({timeout:15000});
          await draft.press("Enter");
          assert.equal(await draft.inputValue(),"Keep this question");
          await p.getByText("Done: Describe the library",{exact:true}).first().waitFor();
          await shot("missing-folder");
          await p.reload();
          await find.waitFor({timeout:15000});
          await p.getByText("Done: Describe the library",{exact:true}).first().waitFor();
          assert.equal(await draft.inputValue(),"Keep this question");
          await draft.press("Enter");
          assert.equal(await draft.inputValue(),"Keep this question");
          await shot("reopened-missing");
          const saved=home+"/config/mallee/projects";
          const before=readFileSync(saved,"utf8");
          assert(before.split("\n").includes(home+"/Library demo"));
          await button("Forget this project").click();
          await button("Cancel").press("Enter");
          assert.equal(readFileSync(saved,"utf8"),before);
          await button("Forget this project").press("Enter");
          await button("Remove from recent projects").click();
          await p.getByText(/Removed from recent projects/).waitFor();
          assert.equal(readFileSync(saved,"utf8"),before.replace(home+"/Library demo\n",""));
          assert.equal(await draft.inputValue(),"Keep this question");
          // Wait through the next comments poll, which used to report a second checkout error.
          await p.waitForTimeout(4200);
          assert.equal(await p.getByText("Choose an existing checkout.",{exact:true}).count(),0);
          await shot("forgotten");
          await find.press("Enter");
          await folder.getByRole("button",{name:"Moved library",exact:true}).press("Enter");
          await folder.locator("footer .pri").click();
          await message.waitFor();
          assert.equal(await message.inputValue(),"");
          assert.equal(readFileSync(home+"/told","utf8").trim().split("\n").length,1);
          await p.getByPlaceholder("What should we do in Moved library?").waitFor();
          await shot("replacement");
          assert.deepEqual(errors,[]);
          console.log("Missing folder opened separately",width);
          await browser.close();
          process.exit(0);
        }
        await draft.fill("work on the catalogue");
        await draft.press("Enter");
        const stop=p.locator("main .dock .stop").first();
        await stop.waitFor();
        await p.waitForTimeout(800);
        await stop.click();
        const resume=p.locator("main .ending").getByRole("button",{name:"Continue",exact:true});
        await resume.waitFor();
        await draft.fill("Keep my next question");
        await shot("stopped");
        await resume.click();
        await p.getByText("Done: Go on from where you stopped.",{exact:true}).first().waitFor();
        await resume.waitFor({state:"hidden"});
        assert.equal(await draft.inputValue(),"Keep my next question");
        const {writeFileSync}=await import("node:fs");
        writeFileSync(process.env.FIXTURE_LIMIT,"yes");
        await draft.press("Enter");
        const another=button("Go on with another agent");
        await another.waitFor({timeout:12000});
        await draft.fill("Keep this after switching");
        await shot("limit");
        await another.click();
        await p.getByRole("dialog",{name:"Switch",exact:true}).waitFor();
        await p.keyboard.press("Escape");
        assert.equal(await draft.inputValue(),"Keep this after switching");
        assert.deepEqual(errors,[]);
        console.log("Empty workspace to first reply",width);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="gone-link"){
        await p.locator(".frame-pane").first().waitFor({timeout:15000});
        if(phone)await button("Show sidebar").first().click();
        await side.getByRole("button",{name:/Empty search returns everything/}).first().click();
        await p.locator("main .dock textarea").first().waitFor();
        await p.goto(new URL("/t/claude%3Amissing-thread",url).href);
        await p.getByText("That isn't here any more.",{exact:true}).waitFor({timeout:9000});
        await shot("gone-link");
        const back=p.getByRole("button",{name:"Back",exact:true});
        if(phone)await back.click();else await back.press("Enter");
        await p.waitForURL(u=>u.pathname==="/");
        await p.locator("main .dock textarea").first().waitFor({timeout:9000});
        assert.deepEqual(errors,[]);
        console.log("Missing thread link returned to workspace",width);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="large-search"){
        await p.locator(".frame-pane").first().waitFor({timeout:20000});
        await p.evaluate(()=>{
          window.searchPaint=new Promise(resolve=>window.addEventListener("keydown",function measure(e){
            if(e.key!=="k")return;
            window.removeEventListener("keydown",measure,true);
            const start=performance.now();
            function frame(){
              if(document.activeElement?.matches(".frame-find input"))resolve(performance.now()-start);
              else if(performance.now()-start>2000)resolve(Infinity);
              else requestAnimationFrame(frame);
            }
            requestAnimationFrame(frame);
          },true));
        });
        await p.keyboard.press("Control+k");
        const elapsed=await p.evaluate(()=>window.searchPaint);
        console.log("Search focused at Chrome frame (ms)",elapsed);
        const search=p.getByRole("dialog",{name:"Search",exact:true});
        await search.getByRole("textbox").fill("Catalogue entry 4999");
        await search.getByRole("button",{name:/Catalogue entry 4999.*Thread/}).first().waitFor({timeout:12000});
        await shot("large-search");
        const query=search.getByRole("textbox");
        const answer=p.locator("main").getByText("The red kite is back in stock.",{exact:true}).first();
        assert(!await answer.isVisible());
        await query.fill("kite");
        const older=search.getByRole("button",{name:/Catalogue entry 4998.*In older threads/});
        await older.waitFor({timeout:15000});
        await shot("older-match");
        if(phone)await older.click();
        else await query.press("Enter");
        await search.waitFor({state:"hidden"});
        await answer.waitFor({timeout:12000});
        await shot("older-open");
        await p.keyboard.press("Control+k");
        await query.fill("trims and lowercases");
        const other=search.getByRole("button",{name:/Empty search returns everything.*In older threads/});
        await other.waitFor({timeout:15000});
        if(phone)await query.press("Enter");
        else await other.click();
        await search.waitFor({state:"hidden"});
        await p.locator("main").getByText(/Both tests pass/).first().waitFor({timeout:12000});
        await shot("older-worktree");
        await p.keyboard.press("Control+k");
        await query.fill("Two independent tasks");
        await search.getByRole("button",{name:/Koala/i}).first().click({timeout:15000});
        await p.getByText(/Both are done/).first().waitFor({timeout:12000});
        assert(!await p.getByText("Choose a thread in this checkout").isVisible());
        const transcript=await p.locator("main").getByText(/Both are done/).first().boundingBox();
        assert(transcript && transcript.width>140,JSON.stringify(transcript));
        await shot("koala-history");
        assert(elapsed<100);
        assert.deepEqual(errors,[]);
        await browser.close();
        process.exit(0);
      }
      if(phone){await p.locator(".frame-pane").first().waitFor();await p.waitForTimeout(700);await button("Show sidebar").first().click()}
      if(process.env.BUILD_MODE==="peer-sidebar"){
        const tree=side.locator(".frame-worktree").filter({hasText:"fast · feature/"});
        await tree.waitFor({timeout:12000});
        const name=tree.locator(".frame-name");
        assert.equal(await name.innerText(),"shop");
        assert(await name.evaluate(el=>el.scrollWidth<=el.clientWidth+1),"The long branch must leave shop readable");
        await side.getByText("Sample",{exact:true}).waitFor();
        await shot("peer-tree");
        const byState=side.getByRole("button",{name:"Group by state"});
        if(phone)await byState.click();else await byState.press("Enter");
        await side.locator(".frame-thread").filter({hasText:"Sample"}).getByText("fast · shop",{exact:true}).waitFor();
        await shot("peer-state");
        assert.deepEqual(errors,[]);
        await browser.close();
        process.exit(0);
      }
      await side.getByRole("button",{name:/Empty search returns everything/}).first().press("Enter");
      const box=p.locator("main .dock textarea").first();
      const {readFileSync,existsSync}=await import("node:fs");
      const marker=process.env.PROJECT+"/popup-result";
      const pop=p.locator(".popup-card");
      const probe=pop.getByRole("button",{name:/probe/});
      if(process.env.BUILD_MODE==="peer-tabs"){
        await box.waitFor();
        await chord("i");
        const add=button("Add to Tools");
        await tools.getByRole("combobox").waitFor();
        const tab=tools.locator(".shell-screen[data-ready=true] .xterm textarea");
        const output=async text=>p.waitForFunction(t=>document.querySelector("aside .xterm-rows")?.textContent.includes(t),text);
        const open=async title=>{
          if(!await tools.getByRole("combobox").isVisible())await add.click();
          await tools.getByRole("combobox").fill(title);
          await tools.getByRole("option").filter({hasText:title}).first().click();
          await tab.waitFor({state:"attached"});
        };
        await open("Terminal on studio");
        await output("$");
        await tools.getByRole("tab",{name:/studio/,selected:true}).waitFor();
        await tab.focus();
        await p.keyboard.type("echo remote''ready; echo there > check-peer");
        await p.keyboard.press("Enter");
        await output("remoteready");
        await open("Terminal");
        await tools.getByRole("tab",{selected:true,name:/^Terminal/}).waitFor();
        await tab.focus();
        await p.keyboard.type("echo local''ready; echo here > check-local");
        await p.keyboard.press("Enter");
        await output("localready");
        await tools.getByRole("tab",{name:/studio/}).click();
        await output("remoteready");
        await shot("peer-tabs");
        await open("Editor on studio");
        await output("editor-ready");
        await tab.focus();
        await p.keyboard.type("Edited in Chrome");
        await p.keyboard.press("Enter");
        const dest=process.env.HOME+"/peer/remote project's files/";
        await tools.getByText(/Editor ended/).waitFor();
        assert.equal(readFileSync(dest+"edited","utf8").trim(),"Edited in Chrome");
        assert.equal(readFileSync(dest+"check-peer","utf8").trim(),"there");
        assert.equal(readFileSync(process.env.PROJECT+"/check-local","utf8").trim(),"here");
        assert(!existsSync(dest+"check-local")&&!existsSync(process.env.PROJECT+"/check-peer"));
        assert.deepEqual(errors,[]);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="empty-docs"){
        await box.waitFor();
        const search=p.getByRole("dialog",{name:"Search",exact:true});
        for(const [page,label] of [["Docs","No notes or designs yet"],["Notes","No notes yet"],["Designs","No designs yet"]]){
          await p.keyboard.press("Control+k");
          const input=search.getByRole("textbox");
          await input.fill(page);
          const target=search.getByRole("button",{name:new RegExp(page+".*Page")}).first();
          await target.waitFor();
          if(phone)await target.click();else await input.press("Enter");
          const index=p.locator("aside .docs-index");
          await index.getByText(label,{exact:true}).waitFor({timeout:7000});
          assert.equal(await index.getByRole("button").count(),0);
          await shot("empty-"+page.toLowerCase());
          if(page==="Notes"){
            call({op:"note",action:{op:"write",slug:"list",title:"Stock list",body:"A short list",base:0}});
            await index.getByText("Stock list",{exact:true}).waitFor({timeout:7000});
          }
        }
        assert.deepEqual(errors,[]);
        console.log("Empty document lists and live note",width);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="all-settings"){
        await box.waitFor();
        await chord(",");
        const settings=p.getByRole("dialog",{name:"Settings"});
        const field=settings.getByRole("textbox");
        const {writeFileSync}=await import("node:fs");
        const path=name=>process.env.PROJECT+"/"+name;
        const rows=JSON.parse(readFileSync(path("rows.json"),"utf8"));
        for(const [i,row] of rows.entries()){
          await field.fill(row.id==="width"?row.name:row.id);
          const pos=row.choices.findIndex(([v])=>v===row.value);
          const seen=async n=>{
            const [value,label]=row.choices[n];
            await p.waitForFunction(({kind,name,value,label})=>{
              const el=document.querySelector(".frame-settings .setting[data-selected=true]");
              if(!el?.querySelector(".setting-name")?.textContent.startsWith(name))return false;
              if(kind==="switch")return el.querySelector("[role=switch]")?.getAttribute("aria-checked")===value;
              if(kind==="few")return el.querySelector("[aria-pressed=true]")?.textContent===label;
              return el.querySelector(".setting-row span:last-child")?.textContent===label+" ▾";
            },{...row,value,label},{timeout:3000});
          };
          await seen(pos);
          while(!existsSync(path("ready-"+i)))await p.waitForTimeout(20);
          writeFileSync(path("browser-"+i),String(Date.now()));
          await field.press("ArrowRight");
          await seen((pos+1)%row.choices.length);
          await seen(pos);
          const elapsed=Date.now()-Number(readFileSync(path("terminal-"+i),"utf8"));
          console.log(row.id,"terminal to Chrome",elapsed);
          assert(elapsed<1000);
          writeFileSync(path("done-"+i),"");
        }
        assert.deepEqual(errors,[]);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="paired-settings"){
        await box.waitFor();
        await chord(",");
        const settings=p.getByRole("dialog",{name:"Settings"});
        await settings.getByRole("textbox").fill("notices.asks");
        const ask=settings.getByRole("switch",{name:"Questions"});
        await ask.waitFor();
        assert.equal(await ask.getAttribute("aria-checked"),"true");
        const {writeFileSync}=await import("node:fs");
        writeFileSync(process.env.PROJECT+"/browser-time",String(Date.now()));
        await ask.click();
        const changed=on=>p.waitForFunction(v=>document.querySelector('[aria-label="Questions"][role=switch]')?.getAttribute("aria-checked")===v,on,{timeout:3000});
        await changed("false");
        await changed("true");
        const elapsed=Date.now()-Number(readFileSync(process.env.PROJECT+"/terminal-time","utf8"));
        console.log("Terminal to Chrome",elapsed,"ms");
        assert(elapsed<1000);
        const problem=settings.getByText(/Line 2 of tui.toml/);
        await problem.waitFor();
        assert.equal(await ask.getAttribute("aria-checked"),"true");
        await shot("malformed");
        writeFileSync(process.env.PROJECT+"/seen-error","yes");
        await problem.waitFor({state:"hidden"});
        await shot("paired");
        assert.deepEqual(errors,[]);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="states"){
        await box.waitFor();
        const lost=p.getByText("Not connected. Your words are kept. Trying again…",{exact:true});
        await p.evaluate(()=>window.disconnectFixture("offline"));
        await lost.waitFor();
        await box.fill("Keep these words");
        await shot("disconnected");
        assert(await p.locator("main .dock").getByRole("button",{name:"Send",exact:true}).first().isDisabled());
        await p.evaluate(()=>window.disconnectFixture("online"));
        await lost.waitFor({state:"hidden"});
        await p.waitForTimeout(650);
        assert.equal(await box.inputValue(),"Keep these words");
        await p.keyboard.press("Control+k");
        const search=p.getByRole("dialog",{name:"Search",exact:true});
        const field=search.getByRole("textbox");
        const results=search.locator(".panel-result");
        await results.nth(1).waitFor();
        await field.press("ArrowDown");
        assert(await field.evaluate(el=>el===document.activeElement));
        await results.first().focus();
        await p.keyboard.press("ArrowDown");
        assert(await results.nth(1).evaluate(el=>el===document.activeElement),"Search focus follows the highlighted result");
        await field.fill("Tasks");
        await search.getByRole("button",{name:/Tasks.*Page/}).first().waitFor();
        await shot("find");
        await field.fill("xyznotaword");
        await search.getByText("Nothing matches.").waitFor();
        await p.keyboard.press("Escape");
        assert(await box.evaluate(el=>el===document.activeElement));
        await chord(",");
        const settings=p.getByRole("dialog",{name:"Settings"});
        const filter=settings.getByRole("textbox");
        await settings.getByText("Sidebar side",{exact:true}).waitFor();
        await shot("settings");
        const rows=settings.locator(".setting");
        await rows.first().locator("button").first().focus();
        await p.keyboard.press("ArrowDown");
        assert(await rows.nth(1).evaluate(el=>el.contains(document.activeElement)),"Settings focus follows the highlighted row");
        await filter.fill("Notices");
        const ask=settings.getByRole("switch",{name:"Questions"});
        await ask.waitFor();
        const enabled=()=>call({op:"settings",words:"Notices"}).pages[0].rows.find(r=>r.id==="notices.asks").value;
        const before=enabled();
        let full=true,breakPane=false;
        const pending=Promise.withResolvers();
        const reading=Promise.withResolvers();
        await p.route("**/api/do",async route=>{
          const request=route.request().postDataJSON();
          if(request.method==="checkout_diff")await reading.promise;
          if(breakPane&&request.method==="places"){
            breakPane=false;
            await pending.promise;
            return route.fulfill({json:{result:{machines:null}}});
          }
          if(full&&request.method==="set"&&request.params.id==="notices.asks"){
            full=false;
            return route.fulfill({json:{error:"No space left on device",kind:"full",undo:"Nothing was lost so far."}});
          }
          return route.continue();
        });
        await filter.press("ArrowRight");
        await settings.getByText(/The disk is full. Nothing was lost so far./).waitFor();
        await shot("full");
        assert.equal(enabled(),before);
        assert.equal(await filter.inputValue(),"Notices");
        await settings.getByRole("button",{name:"Try again"}).click();
        await settings.getByRole("alert").waitFor({state:"hidden"});
        await p.waitForFunction(value=>document.querySelector('[aria-label="Questions"][role=switch]')?.getAttribute("aria-checked")===value,before==="true"?"false":"true");
        assert.notEqual(enabled(),before);
        await shot("notices");
        await filter.fill("");
        await settings.getByText("Undo last change").click();
        await p.waitForTimeout(350);
        assert.equal(enabled(),before);
        call({op:"set",id:"notices.asks",value:"false"});
        await settings.getByRole("button",{name:"Notices",exact:true}).click();
        await p.waitForFunction(()=>document.querySelector('[aria-label="Questions"][role=switch]')?.getAttribute("aria-checked")==="false",undefined,{timeout:1000});
        await ask.click();
        await p.waitForTimeout(300);
        assert.equal(enabled(),"true");
        await p.keyboard.press("Escape");
        assert.equal(await box.inputValue(),"Keep these words");
        await p.keyboard.press("Control+k");
        await field.fill("Tasks");
        await search.getByRole("button",{name:/Tasks.*Page/}).first().click();
        const sheet=p.locator(".task-sheet");
        await sheet.getByText("No tasks yet").waitFor();
        const {writeFileSync,unlinkSync}=await import("node:fs");
        const board=process.env.FIXTURE_BOARD;
        const partial='[{"n":3,"what":"Keep me"},';
        writeFileSync(board,partial,{flag:"wx"});
        await sheet.getByText(/Couldn't read tasks/).waitFor();
        assert(await button("Add a task").isDisabled());
        await shot("board-error");
        assert.equal(readFileSync(board,"utf8"),partial);
        unlinkSync(board);
        await sheet.getByRole("button",{name:"Try again"}).click();
        await sheet.getByText("No tasks yet").waitFor();
        await p.keyboard.press("Control+k");
        await field.fill("Changes");
        await search.getByRole("button",{name:/Changes.*Page/}).first().click();
        const opening=p.getByText("Reading the changes…",{exact:true});
        try{
          await p.locator("aside").waitFor();
          await opening.waitFor();
          await shot("reading-changes");
        }finally{reading.resolve()}
        await opening.waitFor({state:"hidden"});
        await p.keyboard.press("Control+k");
        await field.fill("Machines");
        breakPane=true;
        await search.getByRole("button",{name:/Machines.*Page/}).first().click();
        try{
          await p.getByText("Reading machines…",{exact:true}).waitFor();
          await shot("loading");
        }finally{pending.resolve()}
        const broken=p.locator("aside").getByRole("alert").filter({hasText:"This didn’t work:"});
        await broken.waitFor();
        await shot("broken");
        assert.equal(await box.inputValue(),"Keep these words");
        // Keep the user's clipboard untouched. Compare exactly what would be copied with the visible error.
        await p.evaluate(()=>Object.defineProperty(navigator,"clipboard",{value:{writeText:async text=>{window.fixtureCopy=text}}}));
        await broken.getByRole("button",{name:"Copy details"}).click();
        assert.equal(await p.evaluate(()=>window.fixtureCopy),await broken.locator("p").innerText());
        await broken.getByRole("button",{name:"Try again"}).click();
        await p.locator(".machine-row").first().click();
        await p.getByRole("button",{name:"Add a project"}).waitFor();
        await p.locator(".machine-row").filter({hasText:"attic"}).getByText(/No answer since \d+:\d+/).waitFor();
        await p.getByText("Add or check a machine").click();
        await p.getByText(/mallee machine check NAME/).waitFor();
        await shot("machines");
        await p.evaluate(()=>window.disconnectFixture("updated"));
        await p.getByRole("button",{name:"Reload",exact:true}).waitFor();
        await shot("updated");
        assert.deepEqual(errors,[]);
        console.log("Search, Settings, live edit and undo",width);
        await browser.close();
        process.exit(0);
      }
      if(process.env.BUILD_MODE==="game"){
        const game=pop.getByRole("button",{name:/Typing game/i});
        const screen=pop.locator(".shell-screen[data-ready=true]");
        await p.waitForTimeout(1800);
        await chord("u");
        await game.click();
        await screen.waitFor();
        await p.waitForTimeout(600);
        await p.keyboard.type("testing");
        const id=()=>call({op:"popups",checkout:process.env.PROJECT}).find(row=>row.name==="type").open;
        const session=id();
        assert(session);
        review("interrupt");
        await pop.getByText(/asks you something/).waitFor({timeout:12000});
        await shot("game");
        await p.keyboard.press("Control+q");await p.keyboard.press("a");
        const question=p.locator(".run-step .run-question");
        await question.locator("[aria-pressed]").first().press("Enter");
        await question.getByText("Send answer",{exact:true}).click();
        await question.waitFor({state:"hidden"});
        await chord("u");
        await game.click();
        await screen.waitFor();
        assert.equal(id(),session);
        await p.waitForTimeout(500);
        await shot("resumed");
        await p.keyboard.press("Escape");
        await pop.waitFor({state:"hidden"});
        assert.deepEqual(errors,[]);
        console.log("Returned to the same game after answering",width);
        await browser.close();
        process.exit(0);
      }
      await chord("u");
      await probe.click();
      await button("Not now").click();
      assert(!existsSync(marker));
      await probe.click();
      await button("Run").click();
      const term=pop.locator(".shell-screen[data-ready=true]");
      await term.waitFor();
      await p.keyboard.type("first");await p.keyboard.press("Enter");
      await p.waitForTimeout(400);
      assert.equal(readFileSync(marker,"utf8"),"ready\nfirst\n");
      await p.keyboard.press("Control+q");await p.keyboard.press("h");
      await pop.waitFor({state:"hidden"});
      await chord("u");
      await pop.getByText("open",{exact:true}).waitFor();
      await shot("popups");
      await probe.press("Enter");
      await term.waitFor();
      await p.keyboard.type("second");await p.keyboard.press("Enter");
      await p.waitForTimeout(400);
      assert.equal(readFileSync(marker,"utf8"),"ready\nfirst\nsecond\n");
      await shot("popup");
      await button("Close popup").click();
      await pop.waitFor({state:"hidden"});
      await p.locator("main [data-switch]").first().click();
      const foot=p.locator(".plan-foot");
      await foot.getByText("Used of your plan").waitFor();
      await foot.scrollIntoViewIfNeeded();
      await shot("agent");
      await foot.getByRole("button",{name:/All usage/}).press("Enter");
      const plan=tools.locator(".plan-sheet");
      await plan.getByRole("table",{name:/Usage by Agent/}).waitFor();
      await shot("usage");
      for(const by of ["Project","Model","Day","Thread","Agent"]){
        await plan.getByRole("radio",{name:by,exact:true}).check();
        await plan.getByRole("table",{name:new RegExp("Usage by "+by)}).waitFor();
      }
      for(const days of ["Today","7 days","30 days"]){
        await plan.getByRole("radio",{name:days}).check();
        await plan.getByRole("table",{name:new RegExp(days)}).waitFor();
      }
      assert(await plan.evaluate(el=>el.scrollWidth<=el.clientWidth));
      if(phone)await button("Back to the agent").click();
      await box.fill("Existing draft");
      await chord("x");
      await tools.getByRole("button",{name:"Add to Tools"}).click();
      await tools.getByRole("option",{name:/Tasks/}).first().press("Enter");
      const tasks=p.locator(".task-sheet"),task=tasks.locator(".around-row").first();
      await tasks.getByText("No tasks yet").waitFor();
      await button("Add a task").press("a");
      const add=tasks.getByRole("textbox",{name:"Task"});
      await add.fill("Say in the README that blank searches show nothing");
      await add.press("Enter");
      await task.press("Enter");
      await button("Give to claude").click();
      await tasks.getByText("Send or set aside your message first.").waitFor();
      await button("Run Repair").click();
      const preview=tasks.getByRole("region",{name:"Start Repair"});
      await preview.getByText("Where").waitFor();
      await preview.getByText("Cancel").click();
      await button("Mark done").click();
      const result=tasks.getByRole("textbox",{name:"Result"});
      await result.fill("Updated the README");
      await result.press("Enter");
      await tasks.getByText("Updated the README").waitFor();
      await shot("tasks");
      await task.click();
      await button("Not done").click();
      await tasks.getByText("To do",{exact:false}).first().waitFor();
      await task.click();
      if(phone)await button("Back to the agent").click();
      assert.equal(await box.inputValue(),"Existing draft");
      await box.fill("");
      if(phone)await button("Open the right side").click();
      await button("Give to claude").click();
      await p.waitForFunction(()=>document.querySelector("main .dock textarea")?.value.startsWith("Say in the README"));
      await box.fill("Leave this text here");
      await box.press("ArrowLeft");
      const caret=await box.evaluate(b=>b.selectionStart);
      await p.waitForTimeout(2000);
      review("one");
      const notice=p.locator(".frame-news");
      await notice.waitFor({timeout:12000});
      assert.equal(await box.inputValue(),"Leave this text here");
      assert(await box.evaluate((b,n)=>document.activeElement===b&&b.selectionStart===n,caret));
      const pos=await notice.boundingBox(),dock=await p.locator("main .dock").first().boundingBox();
      assert(pos.y+pos.height<=dock.y || pos.y>=dock.y+dock.height || pos.x>=dock.x+dock.width);
      await shot("notice");
      review("two");
      await notice.getByText(/1 more/).waitFor({timeout:10000});
      await chord("Enter");
      const list=p.locator(".around-sheet");
      await list.getByText("Keep this change?").nth(1).waitFor();
      await shot("inbox");
      await list.locator(".around-row").first().press("Enter");
      const question=p.locator(".run-step .run-question");
      await question.locator("[aria-pressed]").first().press("Enter");
      await question.getByText("Send answer",{exact:true}).click();
      await question.waitFor({state:"hidden"});
      await chord("x");
      await list.getByText("Keep this change?").nth(1).waitFor({state:"detached"});
      assert.equal(await list.locator(".around-row").count(),1);
      assert.deepEqual(errors,[]);
      console.log("Inbox and two notices during typing",width);
    }catch(e){
      console.error(errors,await p.locator("body").innerText().then(s=>s.slice(-800)));
      await shot("failure");throw e;
    }finally{await browser.close()}
    process.exit(0);
  }
  if(process.env.FRAME_BUILDER){
    const width=Number(process.env.FRAME_BUILDER), phone=width===390;
    const shot=stage=>p.screenshot({path:process.env.OUT+"/builder-"+stage+".png"});
    try {
      await p.setViewportSize({width,height:phone?844:width===1180?760:900});
      await p.goto(url.href);
      if(phone){await p.locator(".frame-pane").first().waitFor();await p.waitForTimeout(700);await button("Show sidebar").first().click()}
      await side.getByRole("button",{name:"Apps",exact:true}).click();
      if(process.env.BUILD_MODE==="import"){
        const file=p.locator('input[aria-label="Choose mallee.toml"]');
        const pick=async source=>{
          const chooser=p.waitForEvent("filechooser");
          await button("Add from a folder").click();
          await (await chooser).setFiles({name:"mallee.toml",mimeType:"text/plain",buffer:Buffer.from(source)});
        };
        await file.waitFor({state:"attached"});
        await pick("invalid");
        await p.locator(".app-sheet [role=alert]").waitFor();
        await pick(`version=2
id="example"
name="Example"
entry="home"
permissions=["records","factories","pi","commands"]
pages=[{id="home",title="Home",fields=["notes"],actions=["work"]}]
[[factories]]
id="work"
title="Check"
steps=[
{id="draft",title="Draft",owner="Writer",action="pi",text="Write it",route={after=[]}},
{id="check",title="Check",owner="Check",action="command",text="true",route={after=["draft"]}}
]`);
        const board=p.locator(".flow-editor");
        await board.getByText("Not installed").waitFor();
        await board.getByRole("button",{name:"Install",exact:true}).click();
        const dialog=board.locator("dialog[open]");
        await dialog.getByText(/May run .*true/).waitFor();
        await dialog.getByText(/May use .*pi/).waitFor();
        await dialog.getByText(/New permissions .*commands/).waitFor();
        await shot("import");
        await dialog.getByText("Not now").click();
        await board.getByText("Not installed").waitFor();
        await board.getByRole("button",{name:"Install",exact:true}).click();
        await dialog.getByRole("button",{name:"Install",exact:true}).click();
        await board.getByText("Same as installed").waitFor();
        assert.deepEqual(errors,[]);
        console.log("Imported only after permissions review",width);
        await browser.close();
        process.exit(0);
      }
      await p.locator(".app-choice").filter({hasText:"Repair"}).first().click();
      await p.locator(".app-sheet").getByRole("button",{name:"Edit",exact:true}).click();
      const board=p.locator(".flow-editor"),nodes=board.locator("[data-node]");
      await nodes.first().waitFor();
      await p.waitForTimeout(500);
      await shot("graph");
      if(process.env.BUILD_MODE==="shared"){
        await nodes.first().click();
        const field=p.locator(".app-sheet").getByLabel("Name",{exact:true});
        await field.fill("Browser edit");
        await field.press("Tab");
        await nodes.first().getByText("Browser edit").waitFor();
        await nodes.nth(1).getByText("Terminal edit").waitFor({timeout:18000});
        await nodes.first().getByText("Browser edit").waitFor();
        await shot("shared");
        assert.deepEqual(errors,[]);
        console.log("Both live clients saw both edits");
        await browser.close();
        process.exit(0);
      }
      if(!phone){
        const tile=p.locator(".app-kinds").first().getByRole("button",{name:/Your decision/});
        await tile.dragTo(board.locator(".app-plus").last());
      }else{
        await board.locator(".app-plus").last().click();
        await board.getByRole("button",{name:/Your decision/}).click();
        await p.locator(".app-sheet").getByText("‹ Back").click();
      }
      await nodes.nth(2).waitFor();
      await nodes.nth(2).press("Alt+ArrowUp");
      await board.locator("[data-node=review-1]:visible").waitFor();
      await p.waitForFunction(()=>document.querySelectorAll("[data-node]")[1]?.dataset.node==="review-1");
      await board.getByRole("button",{name:"Undo"}).click();
      await p.waitForFunction(()=>document.querySelectorAll("[data-node]")[2]?.dataset.node==="review-1");
      await board.getByRole("button",{name:"Undo"}).click();
      await nodes.nth(2).waitFor({state:"detached"});
      await board.locator("form input").fill("Ask for one more decision");
      await button("Suggest change").click();
      await button("Apply").waitFor();await shot("suggestion");
      await button("Apply").click();
      await button("Apply").waitFor({state:"detached"});
      await board.locator("header").getByRole("button",{name:"Install"}).click();
      const dialog=board.locator("dialog[open]");
      await dialog.waitFor();await shot("install");
      assert.equal(await p.evaluate(()=>document.activeElement?.textContent),"Not now");
      await dialog.getByRole("button",{name:"Install",exact:true}).click();
      await dialog.waitFor({state:"detached"});
      await p.emulateMedia({colorScheme:"dark"});await p.waitForTimeout(350);await shot("dark");
      assert.equal(await p.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
      assert.deepEqual(errors,[]);
      const keys=process.env.BUILD_MODE==="keys";
      const activate=async el=>{
        await el.waitFor({timeout:12000});
        if(keys)await el.press("Enter");else await el.click();
      };
      const apps=async()=>{
        if(phone)await activate(button("Show sidebar").first());
        await activate(side.getByRole("button",{name:"Apps",exact:true}));
      };
      await apps();
      await activate(button("New app"));
      await board.getByText("Add a step or describe a change").waitFor();
      await board.locator(".app-plus").press("a");
      await board.locator(".app-menu .app-choice:focus").waitFor();
      await p.keyboard.press("Escape");
      await board.locator(".app-plus:focus").waitFor();
      if(keys||process.env.BUILD_MODE==="manual"){
        const settings=p.locator(".app-sheet[aria-label='Step settings']");
        const done=async()=>{if(phone)await activate(settings.getByText("‹ Back"))};
        async function add(name){
          if(keys)await board.locator(".app-plus").last().press("a");
          else await board.locator(".app-plus").last().click();
          await activate(board.locator(".app-menu").getByRole("button",{name}));
          await settings.waitFor();
        }
        await add(/^Agent/);
        if(keys)await settings.getByLabel("Agent").press("p");
        else await settings.getByLabel("Agent").selectOption("pi");
        await settings.getByText("External worker",{exact:true}).waitFor({state:"hidden"});
        await done();
        await board.getByText("pi",{exact:true}).waitFor();
        await add(/^Command/);
        const command=settings.getByLabel("Command");
        if(keys){await command.pressSequentially("true");await command.press("Tab")}
        else {await command.fill("true");await settings.locator("h2").click()}
        await settings.getByRole("alert").waitFor({state:"hidden"});
        await done();
        await board.getByText(/true/).waitFor();
        await add(/^Your decision/);
        await done();
      }else{
        await board.locator("form input").fill("Draft a sample, check it and wait for my approval");
        await activate(button("Suggest change"));
        await activate(button("Apply"));
        await button("Apply").waitFor({state:"detached"});
      }
      await nodes.nth(2).waitFor();
      await activate(board.getByRole("button",{name:"Try it"}));
      await activate(board.locator(".app-sample .app-close"));
      await activate(board.locator("header").getByRole("button",{name:"Install"}));
      await dialog.getByText(/May run .*true/).waitFor();
      await activate(dialog.getByRole("button",{name:"Install",exact:true}));
      await dialog.waitFor({state:"detached"});
      await apps();
      await activate(p.locator(".app-choice").filter({hasText:"My app"}).first());
      const sheet=p.locator(".app-sheet").filter({hasText:"May use"});
      if(keys)await sheet.getByLabel("Task").pressSequentially("Write the sample");
      else await sheet.getByLabel("Task").fill("Write the sample");
      await activate(sheet.getByRole("button",{name:"Run",exact:true}));
      await activate(sheet.getByRole("button",{name:"Start",exact:true}));
      const question=p.locator(".run-question");
      await activate(question.locator("[aria-pressed]").first());
      await activate(question.getByText("Send answer"));
      await p.locator(".run-graph").getByText(/Finished\./).waitFor();
      await shot("complete");
      assert.deepEqual(errors,[]);
      console.log("Built, tried, installed and ran an app",process.env.BUILD_MODE||"suggested",width);
    } catch(e){await shot("failure");console.error((await p.locator("body").innerText()).slice(-600),errors);throw e}
    finally {await browser.close()}
    process.exit(0);
  }
  if(process.env.FRAME_RUN_ANSWER){
    const width=Number(process.env.FRAME_RUN_ANSWER);
    try {
      p.setDefaultTimeout(12000);
      await p.setViewportSize({width,height:width===390?844:width===1180?760:900});
      await p.goto(url.href);
      if(width===390){
        await p.locator(".frame-pane").first().waitFor();
        await p.waitForTimeout(700);
        await button("Show sidebar").first().click();
      }
      await side.getByRole("button",{name:/Repair/}).first().click();
      const graph=p.locator(".run-graph");
      await graph.getByText("Keep this change?",{exact:true}).first().waitFor();
      assert.equal(await graph.locator(".run-node").count(),6);
      const q=graph.locator(".run-question");
      await q.getByRole("button",{name:/1 Approve/}).press("Enter");
      await p.waitForTimeout(650);
      await p.screenshot({path:process.env.OUT+"/repair-"+width+".png"});
      await q.getByText("Send answer").press("Enter");
      await graph.getByText(/Answered in the browser/).waitFor();
      assert.deepEqual(errors,[]);
    } catch(e){
      console.error((await p.locator("body").innerText()).slice(-650),errors);
      throw e;
    } finally {await browser.close()}
    process.exit(0);
  }
  if(process.env.FRAME_RUNS){
    const width=Number(process.env.FRAME_RUNS),phone=width===390;
    const shot=stage=>p.screenshot({path:process.env.OUT+"/run-"+width+"-"+(process.env.RUN_LONG?"long-":"")+stage+".png"});
    try {
      await p.setViewportSize({width,height:phone?844:width===1180?760:900});
      await p.goto(url.href);
      if(phone){await p.locator(".frame-pane").first().waitFor();await p.waitForTimeout(700);await button("Show sidebar").first().click()}
      await side.getByRole("button",{name:/Empty search returns everything/}).first().press("Enter");
      const box=p.locator("main .dock textarea").first();
      await box.fill("/repair Empty search returns every product");
      await box.press("Enter");
      const card=p.getByRole("region",{name:"Start Repair"});
      await card.getByText("Where").waitFor();
      await shot("before");
      await card.getByRole("button",{name:"See the steps"}).press("Enter");
      await card.getByRole("button",{name:"Start",exact:true}).press("Enter");
      const graph=p.locator(".run-graph");
      const node=graph.locator(".run-node").first();
      await node.waitFor();
      await shot("graph");
      await p.emulateMedia({colorScheme:"dark"});
      await p.waitForTimeout(300);
      await shot("graph-dark");
      await p.emulateMedia({colorScheme:"light"});
      if(process.env.RUN_LONG){
        assert.equal(await graph.locator(".run-node").count(),30);
        const active=graph.locator(".run-node[data-state=working]");
        assert.equal(await active.count(),4);
        await active.first().press("ArrowRight");
        await p.keyboard.press("x");
        await graph.getByText("Continue",{exact:true}).click();
        await graph.getByText("Stop",{exact:true}).waitFor();
        await graph.getByRole("button",{name:/^Part 1,/}).press("x");
        await graph.getByText("Start over",{exact:true}).click();
        await graph.getByRole("button",{name:/^Part 1, Writer, 2nd try/}).waitFor();
        assert.equal(await active.count(),4);
        await p.reload();
        if(phone)await button("Open graph").first().click();
        await graph.getByRole("button",{name:/^Part 1, Writer, 2nd try/}).waitFor();
        await graph.getByRole("button",{name:/^Part 1,/}).press("S");
        await graph.getByText("Keep running").click();
        await graph.getByText("Stop run",{exact:true}).click();
        await graph.getByRole("alertdialog").getByText("Stop run").click();
        await graph.getByText(/Stopped. Its work is kept/).waitFor();
        assert.deepEqual(errors,[]);
      }else{
      await node.press("ArrowDown");
      await graph.getByText("Follow").click();
      await node.press("x");
      await graph.getByText("Continue",{exact:true}).waitFor();
      await node.press("c");
      await graph.getByText("Stop",{exact:true}).waitFor();
      await node.press("Enter");
      const message=p.locator(".run-step textarea");
      await message.fill("Check spaces too");
      await message.press("Enter");
      if(phone)await p.locator(".run-step header button").click();
      const question=graph.locator(".run-question");
      await question.waitFor({timeout:11000});
      await question.locator("[aria-pressed]").nth(1).press("Enter");
      const answer=question.getByText("Send answer",{exact:true});
      assert(await answer.isDisabled());
      await question.locator("textarea").fill("Check spaces too");
      await shot("answer");
      await p.emulateMedia({colorScheme:"dark"});
      await p.waitForTimeout(300);
      await shot("answer-dark");
      await p.emulateMedia({colorScheme:"light"});
      await answer.press("Enter");
      await graph.getByRole("button",{name:/Fix, pi, 3rd try/}).waitFor();
      await question.locator("[aria-pressed]").first().click();
      await answer.click();
      await graph.getByText(/Finished\./).waitFor();
      await shot("done");
      }
      assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
      assert.deepEqual(errors,[]);
    } catch(e) {
      await shot("failure");
      console.error((await p.locator("body").innerText()).slice(-650),errors);
      throw e;
    } finally {await browser.close()}
    process.exit(0);
  }
  if(process.env.FRAME_DOCS){
    try {
      const {execFileSync}=await import("node:child_process");
      const out=process.env.OUT;
      let network=false;
      p.on("request",r=>{if(r.url().startsWith("https://example.invalid/"))network=true});
      p.setDefaultTimeout(13000);
      const width=Number(process.env.FRAME_DOCS);
      const phone=width===390;
      await p.setViewportSize({width,height:phone?844:width===1180?760:900});
      await p.goto(url.href);
      if(phone){await p.locator(".frame-pane").first().waitFor();await p.waitForTimeout(700);await button("Show sidebar").first().click()}
      const version=n=>p.waitForFunction(v=>document.querySelector("aside .doc-tab select")?.value===v,n);
      await side.getByRole("button",{name:/Empty search returns everything/}).first().click();
      const box=p.locator("main .dock textarea").first();
      await box.fill("draw the empty search results");
      await box.press("Enter");
      const card=p.locator(".docs-card").last();
      await card.waitFor();
      await card.click();
      const tab=p.locator("aside .doc-tab");
      await tab.waitFor();
      const pick=tab.getByRole("button",{name:"Title, Phone",exact:true});
      await pick.click();
      await p.getByText("About Title, Phone",{exact:true}).waitFor();
      assert(await tab.locator("iframe").evaluateAll(frames=>frames.length===2&&frames.every(f=>
        f.getAttribute("sandbox")==="allow-same-origin"&&!f.contentDocument.body.dataset.ran)));
      for(const colorScheme of ["dark","light"]){
        await p.emulateMedia({colorScheme});
        await p.waitForTimeout(400);
        if(phone)await box.focus();
        await tab.waitFor();
        await p.screenshot({path:out+"/design-"+colorScheme+"-"+width+".png"});
      }
      await box.fill("make it shorter");
      await box.press("Enter");
      await version("2");
      await tab.getByRole("button",{name:"Title, Phone",exact:true}).waitFor();
      await pick.click();
      await button("Edit text").click();
      const edit=tab.locator("textarea.edit");
      await edit.fill("Discarded");
      await edit.press("Escape");
      await button("Edit text").click();
      assert.equal(await edit.inputValue(),"No matches");
      await edit.fill("Snapshot three");
      const rejectEdit=async route=>{
        const {method,params}=route.request().postDataJSON();
        if(method==="design"&&params.action.op==="text")
          return route.fulfill({json:{error:"No space left on device",kind:"full",undo:"Nothing was lost so far."}});
        return route.continue();
      };
      await p.route("**/api/do",rejectEdit);
      await edit.press("Enter");
      await tab.getByRole("alert").waitFor();
      await p.unroute("**/api/do",rejectEdit);
      assert.equal(await edit.count(),1,"failed edit must stay open");
      assert.equal(await edit.inputValue(),"Snapshot three");
      await tab.getByRole("button",{name:"Try again"}).click();
      await version("3");
      await tab.locator("select").selectOption("1");
      await tab.getByText("Version 3 is newer").waitFor();
      const held=Promise.withResolvers();
      let readFails=true,writeFails=true;
      await p.route("**/api/do",async route=>{
        const {method,params}=route.request().postDataJSON();
        if(method==="design"&&params.action.op==="version"&&params.action.version===2)await held.promise;
        if(method==="note"&&readFails&&params.action.op==="read"){
          readFails=false;
          return route.fulfill({json:{error:"Temporary read failure"}});
        }
        if(method==="note"&&writeFails&&params.action.op==="write"){
          writeFails=false;
          return route.fulfill({json:{error:"No space left on device",kind:"full",undo:"Nothing was lost so far."}});
        }
        return route.continue();
      });
      const build=tab.getByRole("button",{name:"Build it"});
      await tab.locator("select").selectOption("2");
      try{
        assert(await build.isDisabled(),"cannot build the previous design while loading version 2");
        assert(await tab.getByRole("button",{name:"Use this one"}).isDisabled(),"cannot restore the previous design either");
      }finally{held.resolve()}
      await build.click();
      if(phone)await button("Back to the agent").click();
      await p.getByText("Built version 2",{exact:true}).first().waitFor();
      if(phone)await button("Show sidebar").first().click();
      await side.getByRole("button",{name:/Notes/}).last().click();
      await p.locator(".docs-index h2").filter({hasText:/Elsewhere/}).waitFor();
      await p.locator(".docs-index button").first().click();
      await tab.getByText("Temporary read failure").waitFor();
      await tab.getByRole("alert").waitFor({state:"hidden"});
      await p.frameLocator(".doc-note").locator(".ql-editor").waitFor();
      const editor=p.frameLocator(".doc-note").locator(".ql-editor");
      await editor.press("End");
      await editor.pressSequentially(" updated");
      await tab.getByText("The disk is full. Nothing was lost so far.",{exact:false}).waitFor();
      await p.screenshot({path:out+"/note-full-"+width+".png"});
      assert.match(await editor.innerText(),/updated/);
      await tab.getByRole("button",{name:"Try again"}).click();
      await tab.getByRole("alert").waitFor({state:"hidden"});
      await version("2");
      await p.screenshot({path:out+"/note-"+width+".png"});
      const write=(body,base)=>{
        const command={op:"note",action:{op:"write",slug:"search",body,base}};
        const input=JSON.stringify({id:1,version:1,command})+"\n";
        const reply=execFileSync(process.env.BIN,["api"],{cwd:process.env.PROJECT,input,encoding:"utf8"});
        assert.equal(JSON.parse(reply).result.data.version,base+1);
      };
      await editor.pressSequentially(" mine");
      write("Another edit",2);
      await button("See both").waitFor();
      const warned=()=>p.evaluate(()=>!window.dispatchEvent(new Event("beforeunload",{cancelable:true})));
      assert(await warned(),"unsaved note must warn before reload");
      await tools.getByRole("tab",{name:"Notes",exact:true}).click();
      await p.locator(".docs-index").waitFor();
      assert(await warned(),"a hidden note draft must still warn before reload");
      await p.locator(".docs-index button").first().click();
      await button("See both").click();
      const compare=p.locator(".doc-compare");
      assert.match(await compare.innerText(),/mine/);
      assert.match(await compare.innerText(),/Another edit/);
      await button("Keep mine").click();
      await version("4");
      assert(!await warned(),"the warning must clear after the last draft saves");
      await editor.pressSequentially(" again");
      write("Last edit",4);
      await button("Take theirs").click();
      await editor.getByText("Last edit").waitFor();
      await tab.locator("select").selectOption("1");
      await editor.getByText("Original text.").waitFor();
      await button("Use this one").click();
      await version("6");
      const linked=await p.context().newPage();
      await linked.goto(new URL("/p/"+encodeURIComponent(process.env.PROJECT)+"/design/empty-results",p.url()).href);
      await linked.locator("aside .doc-tab").getByRole("button",{name:"Title, Phone",exact:true}).waitFor({timeout:12000});
      await linked.close();
      await editor.pressSequentially(" unsaved");
      write("Edit during switch",6);
      await button("See both").waitFor();
      execFileSync(process.env.BIN,["layout","set","new-layout","false"],{cwd:process.env.PROJECT});
      await p.waitForTimeout(1400);
      assert(await warned());
      assert.match(await editor.innerText(),/unsaved/);
      assert(await tab.isVisible(),"Keep the note visible until the conflict is resolved");
      await button("Take theirs").click();
      await p.locator("[data-new-layout]").waitFor({state:"detached"});
      assert.equal(network,false);
      assert.deepEqual(errors.filter(e=>!e.startsWith("Blocked script execution in ")||!e.includes("/api/frame/")),[]);
    } finally {await browser.close()}
    process.exit(0);
  }
  // tests/changes_web.py supplies a private two-file checkout and a scripted agent.
  if(process.env.FRAME_CHANGES){
    try {
      await p.setViewportSize({width:1440,height:900});
      await p.goto(url.href);
      const thread=side.getByRole("button",{name:/Empty search returns everything/}).first();
      await thread.press("Enter");
      const box=p.locator("main .dock textarea").first();
      const paired=process.env.FRAME_CHANGES==="paired";
      if(paired){
        await p.getByText("With 1 comment",{exact:true}).waitFor();
        await box.press("Enter");
        await p.locator(".story-comment").filter({hasText:"From the terminal"}).first().waitFor();
        await p.locator(".with-remarks").waitFor({state:"hidden"});
      }
      await box.press("Control+r");
      const diff=tools.locator(".checkout-diff");
      const field=diff.getByPlaceholder("What about this line?");
      const row=diff.getByRole("button",{name:/^Line 4: .*query.trim/}).first();
      const words="Can we keep the capital letters in the result?";
      await row.waitFor();
      if(paired){
        await row.click();
        await field.fill("From Chrome");
        await field.press("Enter");
        await p.getByText("With 1 comment",{exact:true}).waitFor();
        assert.deepEqual(errors,[]);
        await browser.close();
        process.exit(0);
      }
      await diff.press("s");
      await diff.locator(".diff-pair").first().waitFor();
      await diff.press("s");
      await diff.locator(".diff-pair").first().waitFor({state:"detached"});
      await diff.press("/");
      const filter=diff.getByLabel("Filter files");
      await filter.fill("test");
      await diff.locator(".diff-index").getByText("search.test.js",{exact:true}).waitFor();
      await filter.press("Escape");
      for(const mouse of [false,true]){
        if(mouse)await row.click();
        else {
          await diff.focus();
          for(let i=0;i<4;i++)await p.keyboard.press("j");
          await p.keyboard.press("c");
        }
        await field.fill(words);
        if(mouse)await diff.getByText("Cancel",{exact:true}).click();
        else await field.press("Escape");
        assert(await row.evaluate(el=>el===document.activeElement));
        if(mouse)await row.click();else await row.press("c");
        assert.equal(await field.inputValue(),words);
        if(mouse)await diff.getByText("Add comment").click();else await field.press("Enter");
        await p.getByText("With 1 comment",{exact:true}).waitFor();
        assert(await row.evaluate(el=>el===document.activeElement));
        if(mouse)await diff.getByRole("button",{name:/^Line 5: .*if/}).first().click();
        else {await row.press("j");await p.keyboard.press("c")}
        await field.fill("Also when it is only a tab");
        if(!mouse){
          await field.press("Shift+Enter");
          assert((await field.inputValue()).endsWith("\n"));
          await field.press("Backspace");
        }
        if(mouse)await diff.getByText("Add comment").click();else await field.press("Enter");
        await p.getByText("With 2 comments",{exact:true}).waitFor();
        if(mouse)await diff.locator("section").last().locator("[data-point]").last().click();
        else {
          await p.keyboard.press("J");await p.keyboard.press("j");await p.keyboard.press("c");
        }
        await field.fill("Check the test too.");
        if(mouse)await diff.getByText("Add comment").click();else await field.press("Enter");
        await p.getByText("With 3 comments",{exact:true}).waitFor();
        assert.equal(await box.inputValue(),"");
        if(mouse)await p.locator("main .dock .sq.pri").click();else await box.press("Enter");
        const comments=p.locator(".story-comment");
        await comments.nth(mouse?5:2).waitFor({timeout:16000});
        await p.locator(".with-remarks").waitFor({state:"hidden",timeout:15000});
        assert.equal(await comments.count(),mouse?6:3);
        if(mouse)await comments.first().click();else await comments.first().press("Enter");
        await p.waitForFunction(()=>document.activeElement?.dataset.point===JSON.stringify(["src/search.js",4]));
      }
      assert.deepEqual(errors,[]);
      console.log("Changes: two messages with three comments each, keyboard and pointer.");
    } finally {await browser.close()}
    process.exit(0);
  }

  try {
    await p.setViewportSize({width:1440,height:900});
    if(process.env.FRAME_SHELL)await p.addInitScript(()=>{
      window.WebSocket=class extends WebSocket{
        constructor(...args){
          super(...args);
          if(this.url.endsWith("/api/terminals"))window.dropTerminal=()=>this.close();
        }
      };
    });
    await p.goto(url.href);
    if(process.env.BUILD_MODE==="frame")await side.getByRole("button",{name:/Empty search returns everything/}).first().click();
    await p.locator("main [role=tab]").first().waitFor();
    const menu=p.locator(".leader");
    const box=p.locator("main .dock textarea").first();
    await box.fill("half a message");
    await box.evaluate(el=>el.setSelectionRange(4,4));
    if(process.env.FRAME_STORY){
      await p.locator("main .story [role=log]").waitFor();
      const observer=await p.context().newPage();
      await observer.goto(url.href);
      await observer.locator("[data-new-layout]").waitFor();
      for(const mode of ["Chat","Canvas"]){
        await box.press("Control+n");
        await p.locator(".frame-error").filter({hasText:mode+":"}).waitFor();
        assert.equal(await box.inputValue(),"half a message");
        assert.equal(await box.evaluate(el=>el.selectionStart),4);
        await observer.waitForFunction(on=>document.documentElement.hasAttribute("data-canvas")===on,mode==="Canvas",{timeout:5500});
      }
      await observer.close();
    }
    const focusKey=async()=>{
      await p.keyboard.press("Control+q");await p.keyboard.press("Shift+F");
    };
    const modes=p.getByRole("dialog",{name:"Focus on"});
    await focusKey();
    await modes.waitFor();
    await p.keyboard.press("ArrowDown");await p.keyboard.press("Enter");
    await button("Prompt").waitFor();
    assert(!await side.isVisible());
    await focusKey();
    await side.waitFor();
    assert.equal(await box.inputValue(),"half a message");
    await box.focus();
    await box.evaluate(el=>el.setSelectionRange(4,4));
    for(const [key,count] of [["Control+q",20],["Control+z",29]]){
      await p.keyboard.press(key);
      await menu.locator("button").first().waitFor();
      assert.equal(await menu.locator("button").count(),count);
      await p.keyboard.press("Enter");
      await menu.waitFor({state:"hidden"});
      if(key==="Control+z")await tools.getByRole("tab",{name:"Inbox",selected:true}).waitFor();
      await tools.waitFor();
      await button("Close the right side").click();
      await tools.waitFor({state:"hidden"});
      await box.focus();
      assert.equal(await box.inputValue(),"half a message");
      assert.equal(await box.evaluate(el=>el.selectionStart),4);
    }
    await p.keyboard.press("Control+q"); await p.keyboard.press("y");
    await p.getByText("Nothing on y. Ctrl+Z then ? lists the keys.",{exact:true}).waitFor();
    await p.keyboard.press("F1");
    await p.getByRole("dialog",{name:"All keys"}).waitFor();
    await p.keyboard.press("Escape");
    await box.focus();
    assert(await box.evaluate(el=>["Dead","Process","z"].every(key=>el.dispatchEvent(new KeyboardEvent("keydown",
      {key,ctrlKey:true,isComposing:key==="z",bubbles:true,cancelable:true})))));
    assert.equal(await menu.count(),0);
    await p.keyboard.press("Escape");
    if(process.env.FRAME_VIM){
      await p.locator(".frame-normal").waitFor();
      await p.keyboard.press("j");
      assert(await p.locator("main .person:focus").count());
      await p.keyboard.press("Space");
      await menu.waitFor();
      await p.keyboard.press("Escape");
      await p.keyboard.press("i");
      assert(await box.evaluate(el=>document.activeElement===el && el.selectionStart===4));
    }else{
      await p.keyboard.press("Space");
      assert.equal(await box.inputValue(),"half  a message");
    }
    await box.fill("");
    if(process.env.FRAME_PANES){
      const sections=p.locator("main > section.frame-pane");
      const left=sections.first(), right=sections.nth(1);
      const field=section=>section.locator(".dock textarea").first();
      const paneKey=async key=>{await p.keyboard.press("Control+q");await p.keyboard.press(key)};
      await field(left).fill("keep in first");
      await paneKey("|");
      await right.locator(".frame-pages button").nth(1).click();
      await field(right).fill("only in second");
      assert.equal(await field(left).inputValue(),"keep in first");
      if(process.env.FRAME_STORY){
        await dropPicture(right);
        const view=right.getByRole("button",{name:"View plot.png"});
        await view.click();
        await right.getByRole("dialog",{name:"plot.png"}).waitFor();
        await p.keyboard.press("Escape");
        assert.equal(await left.locator(".added li").count(),0);
        await right.getByRole("button",{name:"Remove plot.png"}).click();
        await field(right).focus();
      }
      await paneKey("z");
      await button("Zoomed").waitFor();
      assert(!await left.isVisible());
      await button("Zoomed").click();
      await left.waitFor();
      await paneKey("h");
      await left.locator("[role=tab]:focus").waitFor();
      await paneKey("l");
      await right.locator("[role=tab]:focus").waitFor();
      assert.equal(await field(right).inputValue(),"only in second");
      await p.setViewportSize({width:1180,height:760});
      await button("Hide sidebar").click();
      assert.equal(await sections.count(),2);
      await p.setViewportSize({width:390,height:844});
      await right.waitFor({state:"detached"});
      assert.equal(await left.getByRole("tab").count(),2);
      await p.setViewportSize({width:1180,height:760});
      await right.waitFor();
      assert.equal(await field(left).inputValue(),"keep in first");
      await p.waitForFunction(()=>document.querySelectorAll("main .dock textarea")[1]?.value==="only in second");
      await field(right).focus();
      await paneKey("Shift+X");
      await right.waitFor({state:"detached"});
      assert.equal(await box.inputValue(),"keep in first");
      await box.fill("");
      await left.getByRole("tab").first().click({button:"right"});
      await button("Split below").click();
      await right.waitFor();
      assert(await left.evaluate(el=>el.getBoundingClientRect().bottom<=el.nextElementSibling.getBoundingClientRect().top+1));
      await right.getByRole("tab").press("Delete");
      await right.waitFor({state:"detached"});
      await p.setViewportSize({width:390,height:844});
      await left.getByRole("tab").first().click({button:"right"});
      await button("Split beside").click();
      await p.getByText("No room for two here. Make the window wider.",{exact:true}).waitFor();
      assert.equal(await sections.count(),1);
      await p.setViewportSize({width:1440,height:900});
      await button("Show sidebar").click();
    }
    await chord("b"); await side.waitFor({state:"hidden"});
    await chord("e"); await side.waitFor();
    await chord("l"); await button("Group by project").waitFor();
    await chord("p"); await button("Group by state").waitFor();
    await chord("i"); await tools.waitFor();
    await chord("i"); await tools.waitFor({state:"hidden"});
    await button("Hide sidebar").click();
    await button("Show sidebar").click();
    await button("Group by state").click();
    await button("Group by project").click();
    for(const name of ["Inbox","Apps","Machines"]) {
      await (name==="Inbox"?side.getByRole("button",{name:/^Inbox\b/}):button(name)).click();
      await tools.getByRole("tab",{name,selected:true}).waitFor();
    }
    await button("Close the right side").click();
    await tools.waitFor({state:"hidden"});
    await button("Open the right side").click();
    await tools.getByRole("tab",{name:"Machines",selected:true}).waitFor();
    for(const [width,height] of [[1440,900],[1180,760],[390,844]]) {
      await p.setViewportSize({width,height});
      if(width===390){
        await side.waitFor({state:"hidden"});
        await tools.getByRole("button",{name:"Show sidebar"}).click();
        await side.getByRole("button",{name:"Hide sidebar"}).click();
        await tools.waitFor();
      }
      for(const colorScheme of ["light","dark"]) {
        await p.emulateMedia({colorScheme});
        await p.evaluate(()=>document.fonts.ready);
        assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
        if(width===390) {
          const tabs=tools.getByRole("tablist");
          assert(await tabs.evaluate(el=>el.scrollWidth>el.clientWidth));
          await button("Back to the agent").click();
          await p.locator("main [role=tab]").first().waitFor();
          await button("Open the right side").click();
          await tools.waitFor();
        }
      }
    }
    await tools.getByRole("tab",{name:"Machines"}).focus();
    await p.keyboard.press("ArrowLeft");
    await p.keyboard.press("Enter");
    await tools.getByRole("tab",{name:"Apps",selected:true}).waitFor();
    await p.keyboard.press("Delete");
    await tools.getByRole("tab",{name:"Apps"}).waitFor({state:"detached"});
    // Only when launched against a disposable local checkout with a private shell.
    if(process.env.FRAME_SHELL){
      await p.setViewportSize({width:1440,height:900});
      await button("Add to Tools").click();
      const offers=tools.getByRole("combobox",{name:"Open something, or run a command"});
      await tools.getByRole("option",{selected:true}).first().waitFor();
      assert(await offers.evaluate(el=>el===document.activeElement));
      await offers.fill("printf 'from%s\\n' 'offer'");
      await tools.getByRole("option").filter({hasText:"Run it in a terminal"}).click();
      await p.waitForFunction(()=>document.querySelector("aside .xterm-rows")?.textContent.includes("fromoffer"));
      await p.evaluate(()=>window.dropTerminal());
      await tools.getByText("Not connected. Trying again…",{exact:true}).waitFor();
      await tools.locator(".shell-screen[data-ready=true] .xterm textarea").waitFor({state:"attached"});
      await p.waitForFunction(()=>document.querySelector("aside .xterm-rows")?.textContent.includes("fromoffer"));
      const term=tools.locator(".xterm textarea");
      await term.waitFor({state:"attached"});
      const {execFileSync}=await import("node:child_process");
      const origin=await p.evaluate(()=>performance.timeOrigin);
      await box.fill("still editing");
      for(const enabled of [false,true]){
        const start=Date.now();
        execFileSync(process.env.BIN,["layout","set","new-layout",String(enabled)],{cwd:process.env.PROJECT});
        await p.locator("[data-new-layout]").waitFor({state:enabled?"visible":"detached"});
        console.log("Live layout",enabled,Date.now()-start);
        assert.equal(await p.evaluate(()=>performance.timeOrigin),origin);
      }
      await p.waitForFunction(()=>document.querySelector("aside .xterm-rows")?.textContent.includes("fromoffer"));
      assert.equal(await box.inputValue(),"still editing");
      await box.fill("");
      await button("Focus").click();
      await modes.getByRole("button",{name:/^Code/}).click();
      await p.locator(".focus-strip").waitFor();
      if(process.env.FRAME_DECISION){
        // Only with an isolated Brief fixture waiting on this conversation.
        const send=button("Send answer");
        await send.waitFor();
        assert.equal(await button("Approve").getAttribute("aria-pressed"),"true");
        await button("Send back").click();
        await send.click();
        await p.getByText("Say what should change first.").waitFor();
        const reason=p.getByRole("textbox",{name:"Reason"});
        assert(await reason.evaluate(el=>el===document.activeElement));
        await reason.fill("Please verify the source.");
        await send.click();
        await button("Answered").waitFor();
        await box.waitFor({timeout:20000});
      }
      await term.focus();
      await p.keyboard.press("Control+q");await p.keyboard.press("j");
      await p.locator("main .dock textarea:focus").waitFor();
      await p.keyboard.press("Control+q");await p.keyboard.press("k");
      assert(await term.evaluate(el=>document.activeElement===el));
      await focusKey();
      await p.locator(".focus-strip").waitFor({state:"detached"});
      await term.focus();
      const output=tools.locator(".xterm-rows");
      const printed=text=>p.waitForFunction(t=>document.querySelector("aside .xterm-rows")?.textContent.includes(t),text);
      await p.keyboard.type(`python3 -c 'import tty,os;tty.setraw(0);print("test"+"ready",flush=True);print(bytes(os.read(0,1)[0] for _ in range(10)).hex(),flush=True)'`);
      await p.keyboard.press("Enter");
      await printed("testready");
      for(const key of ["Escape","Space","Control+w","Control+z","Control+c","Tab","ArrowUp"])await p.keyboard.press(key);
      assert.equal(await menu.count(),0);
      await p.keyboard.press("Control+q");
      await menu.waitFor();
      await p.keyboard.press("Control+q");
      await menu.waitFor({state:"hidden"});
      await printed("1b20171a03091b5b4111");
      assert((await output.innerText()).includes("1b20171a03091b5b4111"));
      if(process.env.FRAME_PANES){
        await p.keyboard.press("Control+q");
        await p.keyboard.press("|");
        const panes=tools.locator(".frame-pane");
        await panes.nth(1).locator(".xterm textarea").waitFor({state:"attached"});
        await panes.first().getByRole("tab",{selected:true}).click();
        await p.keyboard.press("Control+q");
        await p.keyboard.press("Shift+T");
        const command=async (i,words)=>{
          const input=panes.nth(i).locator(".shell-screen[data-ready=true] .xterm textarea");
          await input.focus();
          await p.keyboard.type(words);
          await p.keyboard.press("Enter");
        };
        for(const [step,i] of [0,1,0].entries()){
          const marker=i?"right":"left";
          await command(i,"echo "+marker+"''"+step);
          await p.waitForFunction(([i,t])=>document.querySelectorAll("aside .xterm-rows")[i]?.textContent.includes(t),[i,marker+step]);
          assert(!(await output.nth(1-i).innerText()).includes(marker+step));
        }
        await command(1,"sleep 60");
        const busy=button("Close sleep");
        await busy.waitFor({state:"attached"});
        await button("Close the right side").click();
        await button("Open the right side").click();
        await busy.click();
        await p.getByText("sleep is running. Close again to stop it.",{exact:true}).first().waitFor();
        await busy.click();
        await busy.waitFor({state:"detached"});
        await command(0,"exit");
      } else {
        await p.keyboard.type("exit");
        await p.keyboard.press("Enter");
      }
    }
    if(process.env.FRAME_REVIEW){
      // Only with two changed fixture files, a.js and b.js, and isolated nvim.
      await button("Focus").click();
      await modes.getByRole("button",{name:/^Review/}).click();
      await p.getByText("About a.js, line 1").waitFor();
      const editor=tools.locator(".shell-screen[data-ready=true] textarea");
      await editor.focus();
      await p.keyboard.type("]c");
      await p.getByText("About a.js, line 3").waitFor();
      await box.fill("");
      await box.press("ArrowDown");
      await p.getByText("About b.js, line 1").waitFor();
      await p.setViewportSize({width:390,height:844});
      await button("2 files").click();
      await button("a.js").click();
      await p.getByText("About a.js, line 3").waitFor();
      await p.setViewportSize({width:1440,height:900});
      await button("Review").click();
      await button("Focus").waitFor();
    }
    if(process.env.FRAME_BEGIN){
      // Only with a scripted Claude that answers "Everything is in order".
      await p.setViewportSize({width:1440,height:900});
      if(await tools.isVisible())await button("Close the right side").click();
      await box.fill("A draft to return to");
      await box.evaluate(t=>t.setSelectionRange(4,4));
      const last=p.locator('main [role=tab][aria-selected=true]').first();
      const original=await last.getAttribute("title");
      await button("Add to Conversations").click();
      const finder=p.getByRole("dialog",{name:"New tab"});
      const query=finder.getByRole("combobox");
      await finder.getByRole("option").first().waitFor();
      await query.press("ArrowDown");
      assert((await finder.getByRole("option",{selected:true}).innerText()).includes("codex"));
      await query.fill("claude");
      await finder.getByRole("listbox").and(p.locator('[aria-busy="false"]')).waitFor();
      await query.press("Enter");
      const field=p.locator("main .first textarea");
      await field.waitFor();
      await p.waitForFunction(()=>document.querySelector('select[aria-label="Where it works"]')?.value==="folder");
      await field.fill("Check the search results");
      const first=await field.boundingBox();
      await field.press("Enter");
      const answer=p.locator("main .story-agent").filter({hasText:"Everything is in order"});
      await answer.first().waitFor({timeout:12000});
      assert(Math.abs((await p.locator("main .story .person").first().boundingBox()).y-first.y)<=3);
      assert.equal(await p.getByRole("tab",{name:"New thread"}).count(),0);
      // A busy dot after the live region must not move the next line.
      const idle=await box.boundingBox();
      await p.locator("main .story .rest").first().evaluate(rest=>{
        const dot=document.createElement("span");
        dot.className="story-busy";
        rest.append(dot);
      });
      assert.equal((await box.boundingBox()).y,idle.y);
      await p.locator("main .story .rest > span.story-busy:empty").evaluate(dot=>dot.remove());
      await box.fill("Second line");
      const typed=await box.boundingBox();
      await box.press("Enter");
      const sent=p.locator(".story .person").filter({hasText:"Second line"}).first();
      await sent.waitFor();
      const checkLine=async()=>{
        const top=(await sent.boundingBox()).y;
        assert(Math.abs(top-typed.y)<=3,`Line moved from ${typed.y} to ${top}`);
      };
      await checkLine();
      await answer.nth(1).waitFor({timeout:10000});
      await checkLine();
      await dropPicture(p.locator("main .frame-pane").first());
      await p.locator("main .dock").getByRole("button",{name:"View plot.png"}).waitFor();
      assert.equal(await box.inputValue(),"");
      await box.press("Enter");
      await answer.nth(2).waitFor({timeout:10000});
      await p.context().setOffline(true);
      await box.fill("Offline draft");
      await p.context().setOffline(false);
      assert.equal(await box.inputValue(),"Offline draft");
      await p.getByRole("tab",{name:original,exact:true}).first().click();
      await p.waitForFunction(()=>document.querySelector("main .dock textarea")?.value==="A draft to return to");
      assert.equal(await box.evaluate(t=>t.selectionStart),4);
    }
    assert.deepEqual(errors,[]);
    console.log("ok     Frame");
  } finally { await browser.close(); }
  process.exit(0);
}

async function open(path) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 860 } });
  page.setDefaultTimeout(6000);
  page.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
  await page.goto(`${AT}${path}`);
  if (path.startsWith("/inbox")) await page.locator(".in-item").first().waitFor();
  else await box(page).waitFor();
  // (its agent stands under the box once the thread is open)
  if (path.startsWith("/t/")) await page.locator(".runs").waitFor();
  return page;
}
// (not New thread's field for a branch)
const box = (p) => p.getByRole("textbox").and(p.locator(":not(.branch input, .q-own)"));
const stop = (p) => p.getByRole("button", { name: /^Stop (?!all)/ });
const send = (p) => p.getByRole("button", { name: "Send", exact: true });
const said = (p, text) => p.locator(".person", { hasText: text });
const project = (p) => p.getByLabel("Project").evaluate((e) => e.selectedOptions[0].textContent);

/** How far the end of the thread is, seen from outside: not by the column, as the page itself reckons. The rest of a glide
 *  doesn't count, but one that lasts is as bad as a wrong place. */
const fromEnd = (p) => p.evaluate(() => {
  const s = document.querySelector(".log .scroll");
  const column = s.querySelector(".column");
  if (column.getAnimations().some((a) => a.effect.getTiming().duration > 300)) return 9999;
  return Math.max(0, Math.floor(s.scrollHeight - new DOMMatrix(getComputedStyle(column).transform).m42 - s.scrollTop - s.clientHeight));
});

/** An agent writes, in a low window, and its end is followed. */
async function writing() {
  const p = await open("/t/window?sample=writes");
  await p.setViewportSize({ width: 1280, height: 420 });
  await box(p).fill("Tell me");
  await box(p).press("Enter");
  await p.locator("[data-writing]").waitFor();
  await p.getByRole("button", { name: /To the latest/ }).click();
  await p.waitForTimeout(300);
  return p;
}

/** At the end of a long thread, six lines in the message box. `more`: the thread grows with a key, before a scroll is
 *  heard of. `far`: how far its end is, and how many buttons lead there. */
async function manyLines() {
  const p = await open("/t/till?sample=long");
  await p.locator(".log .scroll").waitFor();
  await box(p).fill("one\ntwo\nthree\nfour\nfive\nsix");
  await p.waitForTimeout(400);
  const more = (text) => p.evaluate((text) => {
    const words = document.querySelector("textarea");
    const last = [...document.querySelectorAll(".log .column > *:not(.rest)")].at(-1);
    last.style.paddingBottom = `${(parseFloat(last.style.paddingBottom) || 0) + 40}px`;
    words.value = text ?? `${words.value}x`;
    words.dispatchEvent(new Event("input", { bubbles: true }));
  }, text);
  const far = async () => [await fromEnd(p), await p.locator("button.end").count()];
  return Object.assign(p, { more, far });
}

/** A thread whose agent works for some seconds, with words half written. */
async function working() {
  const p = await open("/t/window?sample=shop");
  await box(p).fill("Go");
  await box(p).press("Enter");
  await stop(p).waitFor();
  return p;
}

// Where the pane is narrower than 900 px but the window isn't a phone's (at 800 here), the files of the changes are behind "Files".
// At 1199 and 420 they stand open by themselves.
async function files(p, width) {
  const fold = p.getByRole("button", { name: "Files", exact: true });
  assert.equal(await fold.isVisible(), width === 800, `${width}: the button "Files"`);
  if (width === 800) await fold.click();
}
const rules = {
  async "the start page has one left and one right edge, at any width, with a scrollbar and without"() {
    // (headless hides the scrollbar, which is what moves an edge: this one keeps it)
    const bars = inChat(await pw.chromium.launch({ channel:process.env.CHANNEL, ignoreDefaultArgs: ["--hide-scrollbars"] }));
    for (const width of [390, 1000, 1500, 2300]) {
      for (const height of [500, 1600]) {
        const p = await bars.newPage({ viewport: { width, height } });
        p.setDefaultTimeout(8000);
        await p.goto(`${AT}/?sample=shop`);
        await p.locator(".at-home .in-link").first().waitFor();
        const edges = await p.evaluate(() => {
          const at = (selector) => [...document.querySelectorAll(selector)].map((e) => {
            // (of a heading its words: padding would move them and not its box)
            const what = e.tagName === "H2" ? document.createRange() : undefined;
            what?.selectNodeContents(e);
            return (what ?? e).getBoundingClientRect();
          });
          return {
            // (the heading of an open question stands on its row's title, not on the edge)
            left: [".at-home > h2", ".at-home .in-section > h2", ".at-home .box", ".at-home .in-link > :first-child"].flatMap((s) => at(s).map((r) => [s, r.left])),
            right: [".at-home .box", ".at-home .in-link", ".at-home .in-link > :last-child"].flatMap((s) => at(s).map((r) => [s, r.right])),
          };
        });
        // (the pickers stand in the field, on its words' edge)
        const [words, picker] = await Promise.all([".at-home textarea", ".at-home .picks > .pick"].map((q) => p.locator(q).first().evaluate((e) => e.getBoundingClientRect().left)));
        assert.ok(Math.abs(words - picker) <= 0.5, `${width}x${height}: words at ${words}, pickers at ${picker}`);
        for (const side of ["left", "right"]) {
          const [, one] = edges[side][0];
          const off = edges[side].filter(([, x]) => Math.abs(x - one) > 0.5);
          assert.deepEqual(off, [], `${side} edge at ${width}x${height}: ${one} is the field's or the heading's`);
        }
        await p.close();
      }
    }
    await bars.close();
  },
  async "another project on the start page: the question there is asked again, no row stays grey, and its 0.7 s begin anew"() {
    for (const [way, to] of [["another project", "/p/garden"], ["the same address again", "/"]]) {
      const p = await browser.newPage({ viewport: { width: 1280, height: 844 } });
      p.setDefaultTimeout(8000);
      p.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
      await p.goto(`${AT}/?sample=shop`);
      const q = p.locator(".gl-scroll section.q");
      await q.locator("input").first().waitFor();
      await p.waitForTimeout(600);
      await q.locator("input").first().check();
      await p.waitForTimeout(900);
      // (what Back and Forward do; no link on this page leads here)
      await p.evaluate((to) => { history.pushState(null, "", to); dispatchEvent(new PopStateEvent("popstate")); }, to);
      if (to !== "/") {
        // At once, as the card is back: too early to count.
        await q.getByRole("button", { name: "Send answer" }).click();
        await p.waitForTimeout(200);
        assert.equal(await p.getByText("You answered").count(), 0, `${way}: a press counted before the card had stood`);
      }
      await p.waitForTimeout(1500);
      assert.equal(await p.locator(".gl-scroll").getByText("Reading the question").count(), 0, `${way}: grey rows stay`);
      assert.equal(await q.count(), 1, `${way}: no question card`);
      // (what was picked is kept by thread, as in the thread itself: it shows on this card and no other)
      assert.equal(await q.locator("input:checked").count(), 1, `${way}: the pick`);
      await q.getByRole("button", { name: "Send answer" }).click();
      await p.getByText("You answered").waitFor();
      await p.close();
    }
  },
  async "a question that waits is answered on the start page: nothing chosen, Enter alone never answers, and the thread isn't taken for the open one"() {
    for (const width of [1280]) {
      const p = await browser.newPage({ viewport: { width, height: 844 } });
      p.setDefaultTimeout(8000);
      p.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
      await p.goto(`${AT}/?sample=shop`);
      const q = p.locator(".gl-scroll section.q");
      await q.locator("input").first().waitFor();
      assert.equal(await q.count(), 1, "one question is open, the one that waits longest");
      assert.equal(await q.locator("input:checked").count(), 0);
      if (process.env.SHOTS) await p.screenshot({ path: `${process.env.SHOTS}/answer-${width}.png` });
      await p.keyboard.press("Enter");
      await p.waitForTimeout(200);
      assert.equal(await p.getByText("You answered").count(), 0);
      // (a card just drawn takes no choice)
      await p.waitForTimeout(400);
      await q.locator("input").first().check();
      await p.waitForTimeout(900);
      await q.getByRole("button", { name: "Send answer" }).click();
      await p.getByText("You answered").waitFor();
      assert.equal(new URL(p.url()).pathname, "/");
      await p.close();
    }
  },
  async "from 1200 wide the changes stand beside the thread, a file's name there leads to its changes, and the list folds away where the pane is narrow"() {
    for (const width of [1280, 1600, 2300]) {
      const p = await browser.newPage({ viewport: { width, height: 860 } });
      p.setDefaultTimeout(6000);
      await p.goto(`${AT}/t/till?sample=changes`);
      await p.locator(".main .nums").first().click();
      await p.locator(".beside .beside-talk textarea").waitFor();
      await p.locator(".beside-files .ch-card").first().waitFor();
      assert.equal(await p.locator(".ch-files").isVisible(), width === 2300, `${width}`);
      await p.locator(".beside-talk .mc-leads", { hasText: "src/till.ts" }).first().click();
      assert.equal(await p.evaluate(() => document.activeElement.textContent), "src/till.ts");
      if (width < 2300) {
        await p.locator(".ch-fold").click();
        assert.equal(await p.locator(".ch-files").isVisible(), true);
      }
      await p.getByRole("link", { name: /Close/ }).click();
      await p.locator(".beside-files").waitFor({ state: "detached" });
      await p.close();
    }
  },
  async "after a restart the start page offers what was working: nothing chosen, no click before it has stood, and one answer takes it away"() {
    for (const [width, says] of [[1280, "Go on"], [390, "Not now"]]) {
      const p = await browser.newPage({ viewport: { width, height: 844 } });
      p.setDefaultTimeout(6000);
      p.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
      await p.goto(`${AT}/?sample=back`);
      const block = p.getByRole("region", { name: "These were working" });
      await block.getByText("Paint the shelf").waitFor();
      await block.getByText("pi asks for nothing: it changes things without asking.").waitFor();
      await block.getByRole("button", { name: says }).click();
      await p.waitForTimeout(100);
      assert.equal(await block.count(), 1, "a click as it is drawn is none");
      assert.equal(await block.evaluate((b) => b.contains(document.activeElement) && document.activeElement.matches(":focus-visible")), false, "nothing is chosen");
      await p.waitForTimeout(800);
      await p.keyboard.press("Enter");
      await p.waitForTimeout(100);
      assert.equal(await block.count(), 1, "Enter with nothing chosen answers nothing");
      await p.mouse.move(0, 0);
      if (width === 390) for (const b of await block.locator(".bk-go button").all()) assert.ok((await b.boundingBox()).height >= 44, "44 px");
      if (process.env.SHOTS) await p.screenshot({ path: `${process.env.SHOTS}/back-${width}.png` });
      await block.getByRole("button", { name: says }).click();
      await block.waitFor({ state: "detached" });
      await p.close();
    }
  },
  async "switch marked agents together from the sidebar without changing the draft"() {
    const p = await open("/t/till?sample=listed");
    await box(p).fill("keep this draft");
    await p.getByRole("button", { name: "Switch models…" }).click();
    const marks = p.locator(".side input[type=checkbox]");
    await marks.nth(0).check();
    await marks.nth(1).check();
    await p.keyboard.press("Control+p");
    const panel = p.getByRole("dialog", { name: "Switch" });
    await panel.getByRole("radio", { name: /^claude/i }).click();
    await panel.getByRole("radio", { name: /^Sonnet/i }).click();
    await panel.getByText(/Switch 2 marked agents/).waitFor();
    await panel.getByRole("button", { name: "Switch", exact: true }).click();
    const lines = p.locator(".side [role=status] p");
    await lines.nth(1).waitFor();
    assert.equal(new Set(await lines.allTextContents()).size, 2);
    assert.equal(await box(p).inputValue(), "keep this draft");
    await p.close();
  },
  async "stop all asks first, names who works, stops them, and lifting frees them again; at 390 the question's buttons are high enough"() {
    for (const width of [1280, 390]) {
      const p = await browser.newPage({ viewport: { width, height: 844 } });
      p.setDefaultTimeout(6000);
      p.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
      await p.goto(`${AT}/?sample=stops`);
      const row = p.getByRole("group", { name: "All agents" });
      await row.getByRole("button", { name: "Stop all" }).click();
      const asked = p.getByRole("alertdialog", { name: "Stop all agents" });
      await asked.getByText("Every thread stays open.").waitFor();
      await asked.locator('button[aria-disabled="false"]', { hasText: "Stop their work" }).waitFor();
      if (width === 390) for (const b of await asked.locator(".dl-go button").all()) assert.ok((await b.boundingBox()).height >= 44, "44 px");
      if (process.env.SHOTS) await p.screenshot({ path: `${process.env.SHOTS}/stop-${width}.png` });
      await asked.getByRole("button", { name: "Stop their work" }).click();
      await row.getByText("shop is stopped").waitFor();
      assert.equal(await p.getByRole("alertdialog").count(), 0);
      if (process.env.SHOTS) await p.screenshot({ path: `${process.env.SHOTS}/stopped-${width}.png` });
      await row.getByRole("button", { name: "Lift the stop" }).click();
      const lift = p.getByRole("alertdialog", { name: "Lift the stop?" });
      await lift.locator('button[aria-disabled="false"]', { hasText: "Lift the stop" }).click();
      await row.getByText("shop is stopped").waitFor({ state: "detached" });
      await p.close();
    }
  },
  async "while the changes are open no row of the files moves: a new one comes below, one that is gone stays, and opened again all are in their places"() {
    for (const width of [1199, 800, 420]) {
      const p = await browser.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}/t/till/changes?sample=changes`);
      await p.locator(".ch-card").first().waitFor();
      await files(p, width);
      await p.locator(".ch-file-btn").first().waitFor();
      const rows = () => p.locator(".ch-file-btn").evaluateAll((all) => all.map((e) => [e.querySelector(".ch-file-base").textContent, Math.round(e.getBoundingClientRect().top), e.offsetHeight]));
      const before = await rows();
      assert.deepEqual(before.map(([name]) => name), ["shelf.ts", "till.ts", "till.test.ts", "receipt.png", "window.ts"]);
      const png = p.locator(".ch-file-btn", { hasText: "receipt.png" });
      assert.match(await png.innerText(), /changed$/);
      await p.waitForFunction(() => document.querySelectorAll(".ch-file-btn").length === 7);
      await p.waitForTimeout(200);
      const after = await rows();
      assert.deepEqual(after.slice(0, 5), before);
      assert.deepEqual(after.slice(5).map(([name]) => name), ["basket.ts", "crate.ts"]);
      assert.match(await png.innerText(), /no longer changed$/);
      assert.ok(!/\+0/.test(await p.locator(".main").innerText()));
      await p.locator(".ch-close").click();
      // (in a narrow window the way back to the changes is in the head's "…")
      await p.locator(".main .nums, .main .day-dots").first().waitFor();
      if (width > 720) await p.locator(".nums").click();
      else {
        await p.getByRole("button", { name: /^What to do with/ }).click();
        await p.getByRole("menuitem", { name: /^Changes/ }).click();
      }
      await p.locator(".ch-card").first().waitFor();
      await files(p, width);
      await p.locator(".ch-file-btn").first().waitFor();
      assert.deepEqual((await rows()).map(([name]) => name), ["basket.ts", "crate.ts", "shelf.ts", "till.ts", "till.test.ts", "window.ts"]);
      await p.close();
    }
  },
  async "the way to the changes is there where there is something to read, also with no counts, and a file's button has its words apart"() {
    let p = await open("/t/window?sample=shop");
    await p.getByRole("link", { name: "Changes", exact: true }).click();
    await p.locator(".ch-card").first().waitFor();
    p = await open("/t/labels?sample=shop");
    assert.equal(await p.locator(".nums").count(), 0);
    p = await browser.newPage({ viewport: { width: 1199, height: 860 } });
    await p.goto(`${AT}/t/till/changes?sample=shop`);
    await p.getByRole("button", { name: "till.ts src +3 −1", exact: true }).waitFor();
  },
  async "one of more than 40 changed files that is being read stays, as two others come"() {
    for (const width of [1200, 420]) {
      const p = await browser.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}/t/till/changes?sample=changesMany`);
      const card = p.locator(".ch-card", { hasText: "src/m38.ts" });
      await card.waitFor();
      await card.evaluate((e) => e.scrollIntoView({ block: "start" }));
      await p.waitForTimeout(100);
      const before = (await card.boundingBox()).y;
      await p.locator(".ch-files-head", { hasText: "47 files" }).waitFor({ state: "attached" });
      await p.waitForTimeout(200);
      assert.equal(await card.count(), 1, `${width}: not drawn any more`);
      assert.ok(Math.abs((await card.boundingBox()).y - before) <= 1, `${width}: from ${before} to ${(await card.boundingBox()).y}`);
      await p.close();
    }
  },
  async "changes tell how many open findings wait in the terminal’s Review, including on the whole change alone"() {
    const p = await browser.newPage({ viewport: { width: 1200, height: 700 } });
    await p.goto(`${AT}/t/till/changes?sample=changesFindings`);
    await p.locator(".ch-findings", { hasText: "3 findings, in the terminal’s Review" }).waitFor();
    await p.goto(`${AT}/t/shed/changes?sample=changesFindings`);
    await p.locator(".ch-findings", { hasText: "1 finding, in the terminal’s Review" }).waitFor();
    await p.goto(`${AT}/t/window/changes?sample=changesFindings`);
    await p.locator(".ch-card").first().waitFor();
    assert.equal(await p.locator(".ch-findings").count(), 0);
    await p.close();
  },
  async "when a finding arrives on refresh nothing above moves, at 1200, 800 and 420"() {
    for (const width of [1199, 800, 420]) {
      const p = await browser.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}/t/till/changes?sample=changesFindingsRefresh`);
      const card = p.locator(".ch-card").first();
      const row = p.locator(".ch-file-btn").first();
      await card.waitFor();
      await files(p, width);
      await row.waitFor();
      assert.equal(await p.locator(".ch-findings").count(), 0);
      const beforeCard = (await card.boundingBox()).y;
      const beforeRow = (await row.boundingBox()).y;
      await p.locator(".ch-findings", { hasText: "3 findings, in the terminal’s Review" }).waitFor();
      const afterCard = (await card.boundingBox()).y;
      const afterRow = (await row.boundingBox()).y;
      assert.ok(Math.abs(afterCard - beforeCard) <= 1, `${width}: card ${beforeCard} -> ${afterCard}`);
      assert.ok(Math.abs(afterRow - beforeRow) <= 1, `${width}: row ${beforeRow} -> ${afterRow}`);
      await p.close();
    }
  },
  async "an open thread removed from the list stays open with its heading, message box and question, and never says removed or moved"() {
    const p = await open("/t/window?sample=parity");
    await p.getByRole("heading", { name: "Dress the window" }).waitFor();
    await p.getByRole("heading", { name: "Keep the old sign?" }).waitFor();
    assert.equal(await p.locator(".side a[href='/t/window']").count(), 0);
    await p.getByRole("heading", { name: "Dress the window" }).waitFor();
    await p.getByRole("textbox", { name: "Message to opencode" }).waitFor();
    assert.equal(await p.getByText(/removed or moved/).count(), 0);
    await p.close();
    const gone = await browser.newPage({ viewport: { width: 1280, height: 860 } });
    await gone.goto(`${AT}/t/nope?sample=gone`);
    await gone.getByRole("heading", { name: "This thread can’t be found on this computer any more" }).waitFor();
    await gone.getByRole("button", { name: "Try again" }).waitFor();
    await gone.close();
  },
  async "sidebar shows pinned threads first, and muted threads only call for a question"() {
    const p = await open("/t/till?sample=parity");
    const shopLinks = await p.locator("section[aria-label='shop'] a.thread").evaluateAll((all) => all.map((e) => e.getAttribute("href")));
    assert.equal(shopLinks[0], "/t/shed", "pinned old thread stands first in shop");
    assert.match(await p.locator("a.thread[href='/t/shed']").innerText(), /pinned/);
    const watering = p.locator("a.thread[href='/t/watering']");
    assert.ok(!(await watering.evaluate((e) => e.classList.contains("unread"))), "muted thread is never unread");
    assert.match(await watering.innerText(), /muted/);
    await p.goto(`${AT}/inbox?sample=parity`);
    await p.locator(".main").getByText("Seed packets by season").waitFor();
    assert.equal(await p.locator(".main").getByText("Water the beds").count(), 0, "muted unread stays out of Inbox");
    await p.close();
  },
  async "with every file put back the head says so, over the rows that stay"() {
    const p = await browser.newPage({ viewport: { width: 1199, height: 700 } });
    await p.goto(`${AT}/t/till/changes?sample=changesBack`);
    const head = p.locator(".ch-files-head");
    await head.filter({ hasText: /^\d files? · / }).waitFor();
    const rows = await p.locator(".ch-file-btn").count();
    await head.filter({ hasText: /^No changes any more$/ }).waitFor();
    assert.equal(await p.locator(".ch-file-btn", { hasText: "no longer changed" }).count(), rows);
    await p.close();
  },
  async "changes that can't be read say so and are asked for again, and what is there stays"() {
    const p = await browser.newPage({ viewport: { width: 390, height: 700 } });
    await p.goto(`${AT}/t/till/changes?sample=changesFail`);
    await p.getByText("The changes can’t be read right now").waitFor();
    assert.ok((await p.locator(".main").innerText()).includes("Git didn’t answer."));
    assert.equal(await p.getByText(/No changes/).count(), 0);
    const again = p.getByRole("button", { name: "Try again" });
    assert.ok((await again.boundingBox()).height >= 44);
    const has = () => p.evaluate(() => document.activeElement.getAttribute("aria-label"));
    await again.focus();
    await p.keyboard.press("Enter");
    await p.locator(".ch-card").first().waitFor();
    assert.equal(await has(), "Changed lines", "the keyboard, as the button went");
    const at = () => p.evaluate(() => document.getElementById("ch-file-src_2f_till_2e_ts").getBoundingClientRect().top);
    await p.locator(".ch-split").evaluate((e) => e.scrollTo(0, 850));
    await p.waitForTimeout(200);
    const before = await at();
    const failed = p.getByText("Could not refresh changes.");
    await failed.waitFor();
    await p.waitForTimeout(100);
    const line = await failed.boundingBox();
    assert.ok(line.y > 0 && line.y + line.height <= 700, `told out of sight, at ${line.y}`);
    assert.ok(Math.abs((await at()) - before) <= 1, `failed again: from ${before} to ${await at()}`);
    assert.equal(await p.locator(".ch-card").count(), 5);
    await again.focus();
    await p.keyboard.press("Enter");
    await p.waitForFunction(() => document.querySelectorAll(".ch-card").length === 7);
    assert.equal(await has(), "Changed lines", "the keyboard, as the line at the edge went");
    assert.ok(Math.abs((await at()) - before) <= 1, `and as it was read: from ${before} to ${await at()}`);
    assert.equal(await p.getByText("Could not refresh changes.").count(), 0);
    await p.goto(`${AT}/t/shed/changes?sample=shop`);
    assert.ok((await p.locator(".ch-empty-act a").boundingBox()).height >= 44);
  },
  async "the file being read stays where it is as the one above it grows and others come"() {
    for (const width of [1199, 800, 420]) {
      const p = await browser.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}/t/till/changes?sample=changes`);
      await p.locator(".ch-card").first().waitFor();
      const at = () => p.evaluate(() => document.getElementById("ch-file-src_2f_till_2e_ts").getBoundingClientRect().top);
      await p.mouse.move(width / 2, 500);
      for (let i = 0; i < 60 && (await at()) > 45; i++) { await p.mouse.wheel(0, 100); await p.waitForTimeout(20); }
      await p.waitForTimeout(200);
      const before = await at();
      assert.ok(before <= 45 && (await p.locator(".ch-card").count()) === 5, `${width}: ${before}`);
      await p.waitForFunction(() => document.querySelectorAll(".ch-card").length === 7);
      await p.waitForTimeout(200);
      assert.ok(Math.abs((await at()) - before) <= 1, `${width}: from ${before} to ${await at()}`);
      assert.deepEqual(await p.evaluate(() => [scrollY, document.scrollingElement.scrollHeight - innerHeight]), [0, 0], `${width}`);
      await p.close();
    }
  },
  async "all words of the changes can be read, in light and dark"() {
    for (const colorScheme of ["light", "dark"]) for (const at of ["till", "shed"]) {
      const p = await browser.newPage({ viewport: { width: 1280, height: 860 }, colorScheme });
      await p.goto(`${AT}/t/${at}/changes?sample=shop`);
      await p.locator(at === "till" ? ".ch-card" : ".ch-empty-act").first().waitFor();
      await p.waitForTimeout(400);
      const seen = await p.locator(".main").evaluate((main) => {
        const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
        const parts = (color) => { pen.clearRect(0, 0, 1, 1); pen.fillStyle = color; pen.fillRect(0, 0, 1, 1); const [r, g, b, a] = pen.getImageData(0, 0, 1, 1).data; return { rgb: [r, g, b], a: a / 255 }; };
        const over = (top, a, under) => top.map((v, i) => v * a + under[i] * (1 - a));
        const light = (rgb) => { const [r, g, b] = rgb.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
        const ground = (e) => { const { rgb, a } = parts(getComputedStyle(e).backgroundColor); return a === 1 || !e.parentElement ? rgb : over(rgb, a, ground(e.parentElement)); };
        const words = [...main.querySelectorAll("*")].filter((e) => !e.closest(".hidden, .mc-sr, [aria-hidden=true]") && [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()));
        return words.map((e) => {
          let { rgb, a } = parts(getComputedStyle(e).color);
          for (let up = e; up; up = up.parentElement) a *= Number(getComputedStyle(up).opacity);
          const under = ground(e);
          const [one, two] = [light(over(rgb, a, under)), light(under)].sort((x, y) => y - x);
          return { text: e.textContent.trim().slice(0, 40), contrast: Math.round((one + 0.05) / (two + 0.05) * 10) / 10 };
        });
      });
      assert.ok(seen.length > 2, at);
      assert.deepEqual(seen.filter((s) => !(s.contrast >= 4.5)), [], `${at}, ${colorScheme}`);
      await p.close();
    }
  },
  async "the work stands in its place and at its width from the first frame, before the split's library is there"() {
    for (const width of [1509, 1280]) {
      const p = await browser.newPage({ viewport: { width, height: 860 } });
      let come;
      const held = new Promise((go) => { come = go; });
      await p.route(/resizable/, async (r) => { await held; await r.continue(); });
      await p.goto(`${AT}/t/till?sample=shop`);
      await p.getByRole("button", { name: "Show the work" }).click();
      const tab = p.getByRole("tab", { name: "Changes" });
      await tab.waitFor();
      const at = async () => [await tab.boundingBox(), await p.locator(".beside-files").boundingBox()];
      const before = await at();
      assert.equal(await p.evaluate(() => customElements.get("ui-resizable")), undefined, "the library was not held back");
      come();
      await p.waitForFunction(() => customElements.get("ui-resizable"));
      await p.waitForTimeout(300);
      (await at()).forEach((box, i) => {
        for (const side of ["x", "width"]) assert.ok(Math.abs(box[side] - before[i][side]) <= 0.1, `${width}: ${side} from ${before[i][side]} to ${box[side]}`);
      });
      await p.close();
    }
  },
  async "the work's buttons show a sign, and say their words on hover, on focus and to a screen reader"() {
    for (const width of [1280, 390]) {
      const p = await browser.newPage({ viewport: { width, height: 844 } });
      await p.goto(`${AT}/t/till?sample=shop`);
      await p.getByRole("button", { name: "Show the work" }).click();
      const tabs = p.getByRole("tab");
      const places = () => tabs.evaluateAll((all) => all.map((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; }));
      const stood = await places();
      for (const name of ["Command", "Changes", "Plan", "Agents"]) {
        await p.getByRole("tab", { name }).click();
        assert.deepEqual(await places(), stood, `${width}: a sign moved as ${name} was chosen`);
      }
      const buttons = p.locator(".wk-head button:visible");
      for (const button of await buttons.all()) {
        const name = await button.getAttribute("aria-label");
        assert.ok(name, "a button without words has no name");
        assert.equal(await button.getAttribute("title"), null);
        const at = await button.boundingBox();
        assert.ok(at.width >= 28 && at.height >= 28 && at.x + at.width <= width, `${width} ${name}: ${JSON.stringify(at)}`);
        // (away first: what was just pressed says nothing until the pointer has left it)
        await p.mouse.move(0, 0);
        await button.hover();
        const words = p.locator("ui-tooltip-content:visible").filter({ hasText: name });
        await words.first().waitFor({ timeout: 2000 });
        assert.deepEqual(await button.boundingBox(), at, `${name}: moved under its words`);
        await p.keyboard.press("Escape");
        await words.first().waitFor({ state: "hidden" });
      }
      await p.close();
    }
  },
  async "one tooltip for the whole page, none before a button is asked about, and a row's … is one element"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 844 } });
    await p.goto(`${AT}/t/till?sample=shop`);
    await p.locator(".column .prose").first().waitFor();
    const count = () => p.evaluate(() => [document.querySelectorAll("tip-at").length, document.querySelectorAll("ui-tooltip, ui-tooltip-trigger, ui-tooltip-content").length, document.querySelectorAll(".day-dots *").length]);
    const [buttons, ...before] = await count();
    assert.ok(buttons > 1 && (await p.locator(".day-dots").count()) > 1, "nothing to count");
    assert.deepEqual(before, [0, 0]);
    for (const button of (await p.locator("tip-at > :visible").all()).slice(0, 3)) {
      await button.hover();
      await p.locator("ui-tooltip-content:visible").waitFor({ timeout: 2000 });
      assert.ok((await p.locator("ui-tooltip-content:visible").innerText()).startsWith(await button.getAttribute("aria-label")));
      assert.equal((await count())[1], 2);
      const [of, words] = [await button.boundingBox(), await p.locator("ui-tooltip-content:visible").boundingBox()];
      assert.ok(Math.abs(words.y - of.y) < 60 && words.x < of.x + of.width + 30 && words.x + words.width > of.x - 30, `the words are not at their button: ${JSON.stringify({ of, words })}`);
      await p.mouse.move(0, 0);
      await p.locator("ui-tooltip-content:visible").waitFor({ state: "hidden" });
    }
    await p.close();
  },
  async "the one tooltip leaves the button it was at: only the button it names now points at its words"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 844 } });
    await p.goto(`${AT}/t/till?sample=shop`);
    await p.locator(".column .prose").first().waitFor();
    const [first, second] = [p.getByRole("button", { name: "Show the work" }), p.locator(".main header tip-at > :not([aria-label='Show the work']):visible").first()];
    await p.keyboard.press("Tab"); // (focus() alone shows it only where the keyboard was used last)
    await first.focus();
    await p.locator("ui-tooltip-content:visible").waitFor({ timeout: 2000 });
    await second.hover();
    const name = await second.getAttribute("aria-label");
    await p.locator("ui-tooltip-content:visible").filter({ hasText: name }).waitFor({ timeout: 2000 });
    const described = await p.locator("[aria-describedby='tip-words']").evaluateAll((all) => all.map((e) => e.getAttribute("aria-label")));
    assert.deepEqual(described, [name]);
    await p.close();
  },
  async "one card a file; looked at, it folds, stays so, and its head stays while its lines pass"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 500 } });
    await p.goto(`${AT}/t/till/changes?sample=shop`);
    await p.locator(".ch-card").first().waitFor();
    assert.deepEqual(await p.locator(".ch-card").evaluateAll((all) => all.map((c) => c.getAttribute("aria-label"))), ["src/till.ts", "src/till.test.ts", "docs/receipt.png"]);
    const card = p.locator('.ch-card[aria-label="src/till.ts"]');
    assert.equal(await card.locator(".ch-card-stop").count(), 2);
    const top = () => card.locator(".ch-card-head").evaluate((e) => e.getBoundingClientRect().top);
    const before = await top();
    await p.mouse.move(400, 300);
    await p.mouse.wheel(0, before + 40);
    await p.waitForTimeout(300);
    const held = await top();
    await p.mouse.wheel(0, 40);
    await p.waitForTimeout(300);
    assert.ok(Math.abs((await top()) - held) <= 1, `the head left: from ${held} to ${await top()}`);
    await card.getByRole("button", { name: "Looked at" }).click();
    assert.equal(await card.locator(".mc-row").count(), 0);
    await p.reload();
    await card.getByRole("button", { name: "Looked at", pressed: true }).waitFor();
    assert.equal(await card.locator(".mc-row").count(), 0);
    await card.getByRole("button", { name: "Open" }).click();
    assert.ok((await card.locator(".mc-row").count()) > 0);
    await p.close();
  },
  async "the file being read is marked, changed words are too, two columns only where there is room, and no line is cut"() {
    // (in a wide window the changes stand beside the talk, so the window is far wider than the lines)
    for (const [width, room] of [[2560, true], [800, false]]) {
      const p = await browser.newPage({ viewport: { width, height: 500 } });
      await p.goto(`${AT}/t/till/changes?sample=shop`);
      await p.locator(".ch-card").first().waitFor();
      assert.equal(await p.locator(".ch-file-btn[aria-current]").count(), 1);
      await p.getByText("0 of 3 looked at").waitFor();
      assert.ok((await p.locator(".mc-add .mc-word").count()) > 0);
      assert.equal(await p.getByRole("button", { name: "Two columns" }).count(), room ? 1 : 0, `${width}`);
      if (room) {
        await p.getByRole("button", { name: "Two columns" }).click();
        const sides = await p.locator(".ch-two").first().evaluate((e) => [...e.children].slice(0, 2).map((c) => c.getBoundingClientRect().x));
        assert.ok(sides[1] > sides[0]);
      }
      await p.getByRole("button", { name: "Wrap long lines" }).click();
      assert.ok(await p.locator(".ch-scroll").evaluateAll((all) => all.every((e) => e.scrollWidth <= e.clientWidth)), `${width}: a line runs past its card`);
      await p.close();
    }
  },
  async "a changed picture stands before and after, side by side or one over the other, a new or deleted one alone, one too big in words"() {
    for (const [width, beside] of [[2560, true], [390, false]]) {
      const p = await browser.newPage({ viewport: { width, height: 1600 } });
      await p.goto(`${AT}/t/till/changes?sample=changesPictures`);
      const card = (name) => p.getByRole("group", { name: `art/${name}` });
      for (const name of ["shelf.png", "sign.png", "old-sign.png", "window.jpg"]) {
        await card(name).scrollIntoViewIfNeeded();
        await card(name).locator(".ch-pic").first().waitFor();
      }
      const [was, is] = await card("shelf.png").locator(".ch-pic").evaluateAll((all) => all.map((e) => e.getBoundingClientRect().toJSON()));
      assert.ok(beside ? is.x > was.x && is.y === was.y : is.y > was.y && is.x === was.x, `${width}`);
      assert.match(await card("shelf.png").locator("figcaption").first().innerText(), /^Before · 480 × 320 · /);
      assert.equal(await card("sign.png").getByRole("img", { name: "New: art/sign.png" }).count(), 1);
      assert.equal(await card("sign.png").locator(".ch-pic").count(), 1);
      assert.match(await card("old-sign.png").locator("figcaption").innerText(), /^Deleted · /);
      for (const [name, told] of [["sign.png", "new"], ["old-sign.png", "deleted"], ["shelf.png", "changed"]]) {
        assert.equal(await card(name).locator(".ch-card-head .ch-told").innerText(), told);
        if (beside) assert.equal(await p.locator(".ch-file-btn", { hasText: new RegExp(`^${name.replace(".", "\\.")}`) }).locator(".ch-told").textContent(), told);
      }
      await card("window.jpg").getByText("Too big to show: at most 5 MB.").first().waitFor();
      // (the talk beside the changes has lines of its own)
      assert.equal(await p.locator(".ch-card .mc-row").count(), 0);
      assert.ok(await p.locator(".ch-pic canvas").evaluateAll((all) => all.every((e) => e.getBoundingClientRect().right <= e.closest(".ch-card").getBoundingClientRect().right)), `${width}: a picture runs past its card`);
      await p.close();
    }
  },
  async "a picture far out of sight is let go of, its place kept, and is drawn again as it comes back"() {
    const p = await browser.newPage({ viewport: { width: 390, height: 500 } });
    await p.goto(`${AT}/t/till/changes?sample=changesPictures`);
    const first = p.getByRole("group", { name: "art/shelf.png" });
    await first.locator("canvas").first().waitFor();
    const tall = (await first.boundingBox()).height;
    // Each decoded picture can move the next card down before it reaches the viewport.
    for (const name of ["sign.png", "old-sign.png", "window.jpg"]) {
      const card = p.getByRole("group", { name: `art/${name}` });
      await card.scrollIntoViewIfNeeded();
      await card.locator(".ch-pic").first().waitFor();
    }
    await first.locator("canvas").first().waitFor({ state: "detached" });
    assert.ok(Math.abs((await first.boundingBox()).height - tall) < 2);
    await first.scrollIntoViewIfNeeded();
    await first.locator("canvas").first().waitFor();
    await p.close();
  },
  async "with many files only the pane scrolls, a head hides the lines under it, and the list drops from the line at the top"() {
    for (const [at, width] of [["changesMany", 1280], ["shop", 1544]]) {
      const p = await browser.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}/t/till?sample=${at}`);
      await p.getByRole("button", { name: "Show the work" }).click();
      await p.getByRole("tab", { name: "Changes" }).click();
      await p.locator(".ch-card").first().waitFor();
      const where = p.locator(".ch-where");
      const stood = (await where.boundingBox()).y;
      // a little into a file, where its head has to stay
      await p.locator(".ch-split").evaluate((e) => {
        const cards = e.querySelectorAll(".ch-card");
        e.scrollTop += (cards[5] ?? cards[0]).getBoundingClientRect().top - e.querySelector(".ch-stays").getBoundingClientRect().bottom + 10;
      });
      await p.waitForTimeout(200);
      assert.deepEqual(await p.evaluate(() => [document.scrollingElement.scrollHeight - innerHeight, document.scrollingElement.scrollWidth - innerWidth]), [0, 0], `${at}: the page scrolls`);
      assert.ok(Math.abs((await where.boundingBox()).y - stood) <= 4, `${at}: the line left the top`);
      const through = await p.evaluate(() => {
        const under = document.querySelector(".ch-stays").getBoundingClientRect().bottom;
        const head = [...document.querySelectorAll(".ch-card-head")].find((h) => Math.abs(h.getBoundingClientRect().top - under) <= 1);
        if (!head) return "no head stays";
        const r = head.getBoundingClientRect();
        if (!head.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2))) return "lines lie over the head";
        return getComputedStyle(head).backgroundColor.startsWith("rgba") ? "the head is see-through" : "";
      });
      assert.equal(through, "", at);
      await where.click();
      assert.ok(await p.locator(".ch-files").evaluate((e) => e.scrollWidth <= e.clientWidth), `${at}: the list scrolls sideways`);
      await p.keyboard.press("Escape");
      await p.locator(".ch-files").waitFor({ state: "detached" });
      await p.close();
    }
  },
  async "a line pointed at by its number joins the message being written, and nothing is sent"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 700 } });
    await p.goto(`${AT}/t/till?sample=shop`);
    await p.getByRole("button", { name: "Show the work" }).click();
    await p.getByRole("tab", { name: "Changes" }).click();
    const card = p.locator('.ch-card[aria-label="src/till.ts"]');
    await card.locator(".mc-num", { hasText: /^12$/ }).first().click();
    const [line, field] = [await card.locator(".mc-row.ch-about").boundingBox(), await card.locator(".ch-say").boundingBox()];
    assert.ok(Math.abs(field.y - (line.y + line.height)) <= 1, "the field is not under its line");
    await card.locator(".ch-say input").fill("keep this");
    await p.keyboard.press("Enter");
    const box = p.locator(".dock textarea");
    assert.equal(await card.locator(".mc-row.ch-said").count(), 1);
    await p.waitForFunction(() => document.querySelector(".dock textarea")?.value.includes("src/till.ts:12 keep this"));
    assert.equal(await card.locator(".ch-say").count(), 0);
    assert.equal(await box.evaluate((e) => e.value.trim()), "src/till.ts:12 keep this");
    await p.close();
  },
  async "nothing that can be pressed moves as the changes come"() {
    for (const width of [1199, 420]) for (const at of ["till", "shed"]) {
      const p = await browser.newPage({ viewport: { width, height: 860 } });
      await p.addInitScript(() => {
        window.moved = [];
        const were = new Map();
        const look = () => {
          for (const e of document.querySelectorAll(".main a, .main button")) {
            const { x, y } = e.getBoundingClientRect();
            const now = `${Math.round(x)} ${Math.round(y)}`;
            if (were.has(e) && were.get(e) !== now) window.moved.push(`${e.textContent}: ${were.get(e)} to ${now}`);
            were.set(e, now);
          }
          requestAnimationFrame(look);
        };
        requestAnimationFrame(look);
      });
      await p.goto(`${AT}/t/${at}/changes?sample=shop`);
      await p.locator(at === "till" ? ".ch-card" : ".ch-empty-act").first().waitFor();
      await p.waitForTimeout(1000);
      assert.deepEqual(await p.evaluate(() => window.moved), [], `${at}, ${width}`);
      await p.close();
    }
  },
  async "words are said once, and leave the box"() {
    const p = await open("/t/window?sample=shop");
    await box(p).fill("Dress it");
    await box(p).press("Enter");
    await p.getByText("Done: Dress it").waitFor();
    assert.equal(await box(p).inputValue(), "");
    assert.equal(await said(p, "Dress it").count(), 1);
  },
  async "a press begun on Stop sends nothing where the turn ends under it, nor does a click right after"() {
    const p = await working();
    await box(p).fill("half wri");
    const at = await stop(p).boundingBox();
    await p.mouse.move(at.x + 8, at.y + 8);
    // The click right after comes from the page: from here it can be more than those 500 ms late.
    await p.evaluate(() => {
      const watch = new MutationObserver(() => {
        const send = document.querySelector('button[aria-label="Send"]');
        if (!send) return;
        watch.disconnect();
        send.click();
      });
      watch.observe(document.body, { subtree: true, childList: true, attributes: true });
    });
    await p.mouse.down();
    await send(p).waitFor();
    await p.mouse.up();
    await p.waitForTimeout(200);
    assert.equal(await box(p).inputValue(), "half wri");
    assert.equal(await said(p, "half wri").count(), 0);
    await p.waitForTimeout(500);
    await p.mouse.click(at.x + 8, at.y + 8);
    await said(p, "half wri").waitFor();
  },
  async "a second click on Send doesn't stop what it began"() {
    const p = await open("/t/window?sample=shop");
    await box(p).fill("Go");
    await p.evaluate(() => {
      const watch = new MutationObserver(() => {
        const stop = document.querySelector(".stop");
        if (!stop) return;
        watch.disconnect();
        stop.click();
      });
      watch.observe(document.body, { subtree: true, childList: true, attributes: true });
    });
    await send(p).click();
    await p.getByText("Done: Go").waitFor();
    assert.equal(await p.getByText("You stopped").count(), 0);
  },
  async "nor does it where Stop comes late: a second click as it appears, long after the first"() {
    const p = await open("/t/window?sample=shop");
    await box(p).fill("Go");
    await p.evaluate(() => {
      // (the page is busy for a while after the press, as on a slow machine: Stop comes long after it)
      addEventListener("click", (e) => e.isTrusted && setTimeout(() => { const from = performance.now(); while (performance.now() - from < 900); }), { capture: true, once: true });
      const watch = new MutationObserver(() => {
        const stop = document.querySelector(".stop");
        if (!stop) return;
        watch.disconnect();
        stop.click();
      });
      watch.observe(document.body, { subtree: true, childList: true, attributes: true });
    });
    await send(p).click();
    await p.getByText("Done: Go").waitFor();
    assert.equal(await p.getByText("You stopped").count(), 0);
  },
  async "the keyboard goes on in the message box when its button is gone"() {
    const p = await open("/t/window?sample=shop");
    const at = () => p.evaluate(() => document.activeElement.tagName);
    await box(p).fill("Go");
    await send(p).focus();
    await p.keyboard.press("Enter");
    await stop(p).waitFor();
    assert.equal(await at(), "TEXTAREA", "after Send");
    await stop(p).focus();
    await p.getByText("Done: Go").waitFor();
    await p.waitForTimeout(100);
    assert.equal(await at(), "TEXTAREA", "after a turn that ended under Stop");
    await box(p).fill("Again");
    await box(p).press("Enter");
    await stop(p).waitFor();
    await stop(p).focus();
    await p.keyboard.press("Enter");
    await p.getByText("You stopped").waitFor();
    await p.waitForTimeout(100);
    assert.equal(await at(), "TEXTAREA", "after Stop, pressed at once");
    await box(p).fill("Once more");
    await box(p).press("Enter");
    await stop(p).waitFor();
    await box(p).fill("Later");
    await box(p).press("Alt+Enter");
    await stop(p).click();
    await p.getByText(/Stopped: it waits/).waitFor();
    await p.getByRole("button", { name: "Send now" }).focus();
    await p.keyboard.press("Enter");
    await said(p, "Later").waitFor();
    await stop(p).waitFor();
    assert.equal(await at(), "TEXTAREA", "after Send now");
    await stop(p).focus();
    await said(p, "Later").click();
    await p.getByText("Done: Later").waitFor();
    await p.waitForTimeout(100);
    assert.notEqual(await at(), "TEXTAREA", "a click in the thread is a wish to be there");
  },
  async "its changes looked at, a thread stands where it was left"() {
    const p = await open("/t/till?sample=shop");
    const top = () => p.evaluate(() => document.querySelector(".log .scroll").scrollTop);
    await p.locator(".log .scroll").hover();
    await p.mouse.wheel(0, -80);
    await p.waitForTimeout(200);
    const was = await top();
    await p.getByRole("link", { name: /^Changes/ }).click();
    await p.waitForTimeout(200);
    await p.goBack();
    await p.locator(".log .scroll").waitFor();
    await p.waitForTimeout(200);
    assert.ok(was > 0 && Math.abs(await top() - was) <= 1, `${was}, then ${await top()}`);
  },
  async "the Enter that ends a word in Korean, Japanese or Chinese sends nothing"() {
    const p = await open("/t/window?sample=shop");
    await box(p).fill("안녕");
    // (made events: Safari itself, which says it by 229 alone, has to be tried by hand)
    for (const [isComposing, keyCode] of [[false, 229], [true, 13]]) {
      await box(p).evaluate((e, [isComposing, keyCode]) => {
        const key = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, isComposing });
        Object.defineProperty(key, "keyCode", { value: keyCode });
        e.dispatchEvent(key);
      }, [isComposing, keyCode]);
      await p.waitForTimeout(100);
      assert.equal(await box(p).inputValue(), "안녕");
    }
  },
  async "what waits can be taken back, and goes once when its agent is done"() {
    const p = await working();
    for (const text of ["Then this", "And that"]) {
      await box(p).fill(text);
      await box(p).press("Alt+Enter");
    }
    await p.getByRole("button", { name: /Take it back/ }).nth(1).click();
    // (mallee takes it out of what waits first)
    await p.waitForFunction(() => document.querySelector("textarea").value !== "");
    assert.equal(await box(p).inputValue(), "And that");
    await p.getByText("Done: Then this").waitFor();
    assert.equal(await said(p, "Then this").count(), 1);
    assert.equal(await p.locator(".queue li").count(), 0);
  },
  async "one that is taken back says that it may still go until mallee answers, and then what became of it"() {
    const taking = "Taking it back. It may still be sent until Mallee answers.";
    for (const [text, told] of [["Kept", undefined], ["Gone", "It was already sent, so it couldn’t be taken back."], ["Lost", "It wasn’t taken back, and still waits to be sent."]]) for (const width of [1440, 390]) {
      const p = await open("/t/window?sample=takesBack");
      await p.setViewportSize({ width, height: 860 });
      await box(p).fill("Go");
      await box(p).press("Enter");
      await stop(p).waitFor();
      await box(p).fill(text);
      await box(p).press("Alt+Enter");
      const row = p.locator(".queue li", { hasText: text });
      const cross = row.getByRole("button", { name: /Take it back/ });
      await cross.waitFor();
      await p.waitForTimeout(200);
      const height = (await row.boundingBox()).height;
      await cross.focus();
      await p.keyboard.press("Enter");
      const says = row.getByText(taking);
      await says.waitFor({ state: "attached" });
      assert.equal(await says.evaluate((e) => getComputedStyle(e).visibility), "hidden", "not at once");
      assert.ok(await cross.isDisabled());
      assert.equal(await row.getByRole("button", { name: "Send now" }).count(), 0);
      await says.waitFor();
      assert.ok(await p.getByRole("status").filter({ hasText: taking }).count() > 0, "read aloud");
      assert.ok((await row.boundingBox()).height <= height + 1, `${width}: the row grew`);
      assert.equal(await p.evaluate(() => document.activeElement.tagName), "TEXTAREA");
      if (told === undefined) await p.waitForFunction((t) => document.querySelector("textarea").value === t, text);
      else {
        await p.getByRole("status").getByText(told).waitFor();
        await box(p).pressSequentially("On");
        assert.ok(await p.getByText(told).isVisible(), "until it was seen");
        await p.getByRole("button", { name: "Close this" }).click();
        await p.getByText(told).waitFor({ state: "detached" });
      }
      assert.equal(await p.getByText(taking).count(), 0);
      assert.equal(await row.count(), text === "Lost" ? 1 : 0);
      await p.close();
    }
  },
  async "pressed while the line is lost, its row says that it was not taken back, and it can be pressed again"() {
    for (const width of [1440, 390]) {
      const p = await open("/t/window?sample=takesBack");
      await p.setViewportSize({ width, height: 860 });
      await box(p).fill("Go");
      await box(p).press("Enter");
      await stop(p).waitFor();
      await box(p).fill("Off");
      await box(p).press("Alt+Enter");
      const row = p.locator(".queue li", { hasText: "Off" });
      const cross = row.getByRole("button", { name: /Take it back/ });
      await cross.click();
      const says = "Not taken back: not connected. It may still be sent.";
      await row.getByText(says).waitFor();
      assert.ok(await p.getByRole("status").filter({ hasText: says }).count() > 0, "read aloud");
      assert.equal(await p.getByText(/Nothing was sent|Taking it back/).count(), 0);
      assert.ok(await cross.isEnabled());
      await p.close();
    }
  },
  async "words that weren't typed, or perhaps were, say so and can come back"() {
    let p = await open("/t/window?sample=deaf");
    await box(p).fill("Hello");
    await box(p).press("Enter");
    await p.getByText(/Not sent. The agent did not start/).waitFor();
    await p.getByRole("button", { name: "Change it" }).click();
    await p.waitForTimeout(100);
    assert.equal(await box(p).inputValue(), "Hello");
    p = await open("/t/window?sample=unsure");
    await box(p).fill("Hello");
    await box(p).press("Enter");
    await p.getByText(/may or may not have arrived/).waitFor();
  },
  async "a new thread's models come when the list does, with no reload"() {
    const p = await open("/new/shop?sample=late");
    await p.getByLabel("Agent", { exact: true }).selectOption("claude");
    await p.getByRole("button", { name: /^Model:/ }).click({ timeout: 5000 });
    await p.getByRole("dialog", { name: "Models" }).getByRole("button", { name: /^opus/i }).waitFor({ timeout: 1000 });
    await p.close();
  },
  async "a new thread isn't offered a model that a rule of the person's forbids"() {
    const p = await open("/new/shop?sample=listed");
    await p.getByLabel("Agent", { exact: true }).selectOption("claude");
    await p.getByRole("button", { name: /^Model:/ }).click();
    const fable = p.getByRole("dialog", { name: "Models" }).getByRole("button", { name: /^fable/i });
    const list = p.getByRole("dialog", { name: "Models" });
    assert.equal(await fable.getAttribute("aria-disabled"), "true");
    assert.match(await fable.innerText(), /your rule: never/);
    assert.equal(await list.getByRole("button", { name: /^opus/i }).getAttribute("aria-disabled"), null);
    assert.equal(await list.getByRole("button").first().locator(".cut").innerText().then((t) => t.startsWith("default")), true);
    assert.match(await list.getByRole("button", { name: /^default/ }).innerText(), /62% of the week left, as of /);
    // (its own button closes it, and it stays closed)
    const button = p.getByRole("button", { name: /^Model:/ });
    const onButton = () => button.evaluate((b) => b === document.activeElement);
    await button.click();
    await list.waitFor({ state: "detached" });
    assert.ok(await onButton());
    // (the keyboard coming to it opens nothing; Enter and Space do, Esc closes and gives it back)
    await p.keyboard.press("Shift+Tab");
    await p.keyboard.press("Tab");
    assert.ok(await onButton());
    assert.equal(await list.count(), 0);
    for (const key of ["Enter", " "]) {
      await p.keyboard.press(key);
      await list.waitFor();
      await p.keyboard.press("Escape");
      await list.waitFor({ state: "detached" });
      assert.ok(await onButton(), key);
    }
    // (and tabbing away from it closes it, back and forth)
    await p.keyboard.press("Enter");
    await list.waitFor();
    await p.keyboard.press("Shift+Tab");
    await list.waitFor({ state: "detached" });
    await button.click();
    await list.getByRole("button").last().focus();
    await p.keyboard.press("Tab");
    await list.waitFor({ state: "detached" });
    await button.click();
    // (typing finds one, and Enter takes it)
    await list.getByRole("textbox", { name: "Find a model" }).fill("opus");
    await p.keyboard.press("Enter");
    await p.getByRole("button", { name: "Model: opus" }).waitFor();
    await p.close();
  },
  async "a new thread begins at a quick Enter, and no project that isn't there is taken for another"() {
    let p = await open("/new/shop?sample=shop");
    await p.getByLabel("Agent", { exact: true }).waitFor();
    await box(p).fill("Paint the door");
    await p.keyboard.press("Enter");
    await p.waitForURL(/\/t\/new/);
    await said(p, "Paint the door").waitFor();
    p = await open("/new/nowhere?sample=shop");
    await p.getByText(/not in mallee/).waitFor();
    await box(p).fill("Hello");
    await p.keyboard.press("Enter");
    await p.waitForTimeout(1500);
    assert.match(p.url(), /nowhere/);
  },
  async "a start nobody knows of stays in its own project"() {
    const p = await open("/new/garden?sample=lostStart");
    await p.getByLabel("Agent", { exact: true }).waitFor();
    await box(p).fill("Weed it");
    await p.keyboard.press("Enter");
    await p.getByText(/Nobody knows yet/).waitFor();
    await p.getByRole("region", { name: "shop" }).getByRole("link", { name: "New thread" }).click();
    await p.getByRole("heading", { name: "What should we do in shop?" }).waitFor();
    assert.equal(await project(p), "shop");
    assert.equal(await p.getByText(/Nobody knows yet/).count(), 0);
  },
  async "the list can be hidden, and light or dark chosen, by keys and over a reload"() {
    const p = await open("/t/window?sample=shop");
    const at = () => p.evaluate(() => document.activeElement.getAttribute("aria-label"));
    const ground = () => p.evaluate(() => getComputedStyle(document.body).backgroundColor);
    await p.emulateMedia({ colorScheme: "dark" });
    await p.waitForTimeout(100);
    const dark = await ground();
    await p.getByRole("button", { name: "Hide the list" }).press("Enter");
    assert.equal(await at(), "Show the list");
    await p.reload();
    await box(p).waitFor();
    assert.equal(await p.getByRole("navigation").isVisible(), false);
    await p.getByRole("button", { name: "Show the list" }).press("Enter");
    assert.equal(await at(), "Hide the list");
    await p.getByRole("button", { name: "Light or dark" }).press("Enter");
    const light = await ground();
    assert.notEqual(light, dark);
    await p.reload();
    await box(p).waitFor();
    assert.equal(await ground(), light);
    await p.emulateMedia({ colorScheme: "light" });
    await p.waitForTimeout(100);
    await p.getByRole("button", { name: "Light or dark" }).press("Enter");
    assert.equal(await ground(), dark);
    await p.getByRole("button", { name: "Light or dark" }).press("Enter");
    await p.emulateMedia({ colorScheme: "dark" });
    await p.waitForTimeout(100);
    assert.equal(await ground(), dark, "the computer's own again, so it goes along with it");
  },
  async "where a thread is gone, or this page's key, the words written there come back"() {
    for (const [kind, title, way] of [["goes", "This thread can’t be found on this computer any more", "New thread"], ["ends", "Go on in the new page", "Copy"]]) {
      const p = await open(`/t/window?sample=${kind}`);
      await box(p).fill("And put it at the top right.");
      await p.getByRole("heading", { name: title }).waitFor();
      await p.getByRole("region", { name: "Not sent from this window" }).getByText("And put it at the top right.").waitFor();
      await p.getByRole("button", { name: "Copy the words" }).waitFor();
      assert.equal(await p.evaluate(() => document.activeElement.textContent), title, "the keyboard goes on at what came");
      assert.ok(await p.locator(".sheet, .gone").getByText(way, { exact: true }).isVisible());
    }
  },
  async "an agent that ended goes on at one press, once"() {
    const p = await open("/t/labels?sample=shop");
    await p.getByRole("button", { name: "Go on from here" }).dblclick();
    await p.getByText("Done: Go on from where you stopped.").waitFor();
    assert.equal(await said(p, "Go on from where you stopped.").count(), 1);
    assert.equal(await p.getByRole("button", { name: "Go on from here" }).count(), 0);
  },
  async "a lost connection says so without moving anything, and not for a blink"() {
    const p = await open("/t/till?sample=lost");
    const top = () => p.evaluate(() => document.querySelector(".log").getBoundingClientRect().top);
    const was = await top();
    await p.getByText(/^Connection lost at/).waitFor();
    assert.equal(await top(), was);
    await p.getByRole("button", { name: "How to start it" }).click();
    await p.getByText("mallee web").waitFor();
    await p.getByRole("button", { name: "Try now" }).click();
    await p.waitForTimeout(200);
    assert.equal(await p.getByText(/^Connection lost at/).count(), 0);
    const q = await open("/t/window?sample=goes");
    await q.getByRole("heading", { name: "This thread can’t be found on this computer any more" }).waitFor();
    assert.equal(await q.locator(".lost").count(), 0);
  },
  async "every project shows its threads, and the earlier ones come some at a time"() {
    const p = await open("/t/window?sample=many");
    const shop = p.getByRole("region", { name: "shop" });
    await p.getByRole("region", { name: "garden" }).getByRole("link", { name: /Rake the paths/ }).waitFor();
    await p.getByRole("region", { name: "bakery" }).getByRole("link", { name: "New thread" }).waitFor();
    const count = () => shop.getByRole("link", { name: /Count shelf/ }).count();
    const was = await count();
    await shop.getByRole("button", { name: /^Earlier/ }).click();
    assert.ok(await count() <= was + 50, `${was}, then ${await count()}`);
    await shop.getByRole("button", { name: /^Show 50 more/ }).click();
    assert.ok(await count() > was + 50);
    await p.getByRole("button", { name: /Add a folder/ }).click();
    await p.getByRole("dialog").waitFor();
    await p.keyboard.press("Escape");
    await p.waitForTimeout(100);
    assert.equal(await p.evaluate(() => document.activeElement.innerText.trim()), "Add a folder…");
  },
  async "a reply comes evenly, its beginning stays in sight, and the page never jumps"() {
    const p = await open("/t/window?sample=writes");
    await box(p).fill("Tell me about the shelves");
    await box(p).press("Enter");
    await p.locator("[data-writing]").waitFor();
    const got = await p.evaluate(async () => {
      const scroll = document.querySelector(".log .scroll");
      const asked = [...document.querySelectorAll(".person")].at(-1);
      const top = scroll.getBoundingClientRect().top;
      const out = { frames: 0, most: 0, jump: 0, hidden: 0, back: 0 };
      let words = 0;
      let at = asked.getBoundingClientRect().top;
      for (;;) {
        await new Promise(requestAnimationFrame);
        const reply = document.querySelector("[data-writing]");
        if (!reply) break;
        const now = reply.innerText.split(/\s+/).length;
        const y = asked.getBoundingClientRect().top;
        out.frames++;
        if (words > 0) out.most = Math.max(out.most, now - words); // (what is there at first is shown at once)
        if (now < words) out.back++;
        out.jump = Math.max(out.jump, Math.abs(y - at));
        if (reply.getBoundingClientRect().top < top) out.hidden++;
        words = now;
        at = y;
      }
      return { ...out, words };
    });
    assert.ok(got.words > 390 && got.back === 0 && got.hidden === 0, JSON.stringify(got));
    console.log("      ", JSON.stringify(got), got.frames < 150 ? "(too few frames: evenness and jumps NOT judged)" : "");
    // (a computer that draws seldom draws more at once, and further on)
    assert.ok((got.most <= 16 && got.jump < 60) || got.frames < 150, JSON.stringify(got));
  },
  async "somebody who reads further up stays there while a reply comes"() {
    const p = await open("/t/window?sample=writes");
    await p.setViewportSize({ width: 1280, height: 420 });
    await box(p).fill("Tell me");
    await box(p).press("Enter");
    await p.locator("[data-writing]").waitFor();
    await p.waitForTimeout(1500);
    await p.locator(".log .scroll").hover();
    await p.mouse.wheel(0, -60);
    await p.waitForTimeout(300);
    const top = () => p.evaluate(() => document.querySelector(".log .scroll").scrollTop);
    const was = await top();
    await p.waitForTimeout(1500);
    assert.equal(await top(), was);
    assert.ok(await p.getByRole("button", { name: /To the latest/ }).isVisible());
  },
  async "what the person sends is in sight, also under a reply taller than the window"() {
    const p = await open("/t/window?sample=writes");
    await p.setViewportSize({ width: 1280, height: 420 });
    const seen = (text) => p.evaluate((text) => {
      const own = [...document.querySelectorAll(".person")].filter((e) => e.textContent.includes(text)).at(-1)?.getBoundingClientRect();
      const log = document.querySelector(".log .scroll").getBoundingClientRect();
      return own !== undefined && own.top >= log.top - 1 && own.bottom <= log.bottom + 1;
    }, text);
    await box(p).fill("Tell me");
    await box(p).press("Enter");
    await p.locator("[data-writing]").waitFor();
    await p.waitForTimeout(2500);
    await box(p).fill("And the lamps");
    await box(p).press("Enter");
    await said(p, "And the lamps").waitFor();
    assert.ok(await seen("And the lamps"), "while it is written");
    const q = await open("/t/window?sample=writes");
    await q.setViewportSize({ width: 1280, height: 420 });
    await box(q).fill("Tell me");
    await box(q).press("Enter");
    await q.locator("[data-writing]").waitFor();
    await q.locator("[data-writing]").waitFor({ state: "detached", timeout: 12000 });
    await box(q).fill("And the lamps");
    await box(q).press("Enter");
    await said(q, "And the lamps").waitFor();
    assert.ok(await q.evaluate(() => {
      const own = [...document.querySelectorAll(".person")].at(-1).getBoundingClientRect();
      const log = document.querySelector(".log .scroll").getBoundingClientRect();
      return own.top >= log.top - 1 && own.bottom <= log.bottom + 1;
    }), "after it");
  },
  async "to the latest stays at the end until somebody scrolls up"() {
    const p = await open("/t/window?sample=writes");
    await p.setViewportSize({ width: 1280, height: 420 });
    await box(p).fill("Tell me");
    await box(p).press("Enter");
    await p.locator("[data-writing]").waitFor();
    const latest = p.getByRole("button", { name: /To the latest/ });
    await latest.click();
    assert.equal(await p.evaluate(() => document.activeElement.className), "scroll", "the button's keyboard");
    for (let i = 0; i < 8; i++) {
      await p.waitForTimeout(200);
      const gap = await fromEnd(p);
      assert.ok(gap < 60 && await latest.count() === 0, `${gap} from the end`);
    }
    await p.locator(".log .scroll").hover();
    await p.mouse.wheel(0, -120);
    await latest.waitFor();
  },
  async "a question is told where the end of the thread isn't drawn"() {
    const p = await open("/t/till?sample=asksLate");
    await p.evaluate(async () => {
      const s = document.querySelector(".log .scroll");
      for (let i = 0; i < 12; i++) { s.scrollTop = 0; await new Promise((r) => setTimeout(r, 60)); }
    });
    assert.equal(await p.locator(".rest").isVisible(), false);
    await p.getByRole("status").filter({ hasText: "claude asks you something" }).waitFor({ state: "attached" });
    await p.getByRole("button", { name: /claude asks you something/ }).press("Enter");
    await p.locator("#q-title").waitFor();
    await p.waitForTimeout(200);
    assert.equal(await p.evaluate(() => document.activeElement.id), "q-title");
  },
  async "with reduced motion nothing moves"() {
    const p = await open("/t/window?sample=writes");
    await p.emulateMedia({ reducedMotion: "reduce" });
    await p.evaluate(() => {
      window.moves = 0;
      const { animate } = Element.prototype;
      Element.prototype.animate = function (...a) { window.moves++; return animate.apply(this, a); };
    });
    await box(p).fill("Tell me");
    await box(p).press("Enter");
    await p.locator("[data-writing]").waitFor();
    await p.waitForTimeout(800);
    await p.getByRole("link", { name: /^Inbox/ }).click();
    await p.waitForTimeout(200);
    assert.equal(await p.evaluate(() => window.moves + document.getAnimations().filter((a) => a.playState === "running").length), 0);
  },
  async "words that are sent go, whatever goes wrong as the page is drawn"() {
    const p = await open("/t/window?sample=shop");
    p.removeAllListeners("pageerror"); // (it is told as an error still: that is counted here)
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    await box(p).fill("Count the lamps");
    await p.evaluate(() => {
      // From the key itself on, however late that comes.
      document.addEventListener("keydown", () => {
        const { querySelectorAll } = document;
        document.querySelectorAll = () => { throw new Error("made up"); };
        setTimeout(() => (document.querySelectorAll = querySelectorAll), 150);
      }, { capture: true, once: true });
    });
    await box(p).press("Enter");
    await p.getByText("Done: Count the lamps").waitFor();
    assert.equal(await said(p, "Count the lamps").count(), 1);
    assert.ok(errors.length > 0 && errors.every((e) => e === "made up"), errors.join());
  },
  async "at its end a thread stays there while somebody types on in a long message and more comes"() {
    const p = await manyLines();
    for (let i = 0; i < 12; i++) { await p.more(); await p.waitForTimeout(i % 3 * 12); }
    await p.waitForTimeout(400);
    assert.deepEqual(await p.far(), [0, 0]);
  },
  async "at its end a thread stays there as a long message leaves the box and more comes with it"() {
    for (const text of ["", "one line"]) {
      const p = await manyLines();
      await p.evaluate((text) => {
        const words = document.querySelector("textarea");
        const scroll = document.querySelector(".log .scroll");
        const was = scroll.clientHeight;
        // As soon as the box is lower and the browser has moved the thread, before anybody hears of that, the thread grows.
        const seen = new MutationObserver(() => {
          if (scroll.clientHeight <= was) return;
          seen.disconnect();
          void scroll.scrollTop;
          [...document.querySelectorAll(".log .column > *:not(.rest)")].at(-1).style.paddingBottom = "80px";
        });
        seen.observe(words, { attributes: true });
        words.value = text;
        words.dispatchEvent(new Event("input", { bubbles: true }));
      }, text);
      await p.waitForTimeout(400);
      assert.deepEqual(await p.far(), [0, 0]);
    }
  },
  async "a folder that somebody adds by hand goes to its usual place, though it came late before"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 1000 } });
    p.setDefaultTimeout(6000);
    await p.goto(`${AT}/?sample=folders`);
    await p.locator(".side a", { hasText: "Count the crates" }).waitFor();
    const names = () => p.locator(".side h3").allInnerTexts();
    assert.deepEqual(await names(), ["garden", "shop", "bakery", "attic", "shop"]);
    await p.getByRole("button", { name: "Add a folder…" }).click();
    const dialog = p.getByRole("dialog");
    await dialog.getByText("bakery", { exact: true }).click();
    const use = dialog.locator("footer .pri");
    await use.click();
    await dialog.getByText("is inside the project").waitFor(); // (the made-up one has an id that isn't its path)
    await use.click();
    await p.waitForFunction(() => document.querySelector(".side h3").textContent === "bakery");
    assert.deepEqual(await names(), ["bakery", "garden", "shop", "attic", "shop"]);
  },
  async "a press on a thread while the folders are still to come opens that thread"() {
    for (const kind of ["shop", "folders"]) {
      const p = await browser.newPage({ viewport: { width: 1280, height: 1400 } });
      await p.goto(`${AT}/?sample=${kind}`, { waitUntil: "commit" });
      const at = await p.locator(".side a", { hasText: "Dress the window" }).boundingBox();
      await p.mouse.move(at.x + 60, at.y + at.height / 2);
      await p.mouse.down();
      await p.locator(".side h3", { hasText: "bakery" }).waitFor();
      if (kind === "folders") await p.locator(".side a", { hasText: "Count the crates" }).waitFor();
      await p.waitForTimeout(300);
      await p.mouse.up();
      await p.waitForTimeout(100);
      assert.equal(new URL(p.url()).pathname, "/t/window", kind);
      await p.close();
    }
  },
  async "nothing in the list that can be pressed moves as folders and another machine's threads come, in time or late"() {
    for (const [kind, late] of [["shop", false], ["folders", true]]) {
      const p = await browser.newPage({ viewport: { width: 1280, height: 1400 } });
      await p.addInitScript(() => {
        window.list = { moved: [], first: undefined, folders: undefined };
        const tops = new Map();
        const look = () => {
          const { list } = window;
          const rows = [...document.querySelectorAll(".side .list a, .side .list button")];
          if (rows.length > 0) list.first ??= performance.now();
          if ([...document.querySelectorAll(".side h3")].some((e) => e.textContent === "bakery")) list.folders ??= performance.now();
          for (const row of rows) {
            // (where it belongs: a new one comes in with a small move of its own)
            let top = 0;
            for (let e = row; e; e = e.offsetParent) top += e.offsetTop;
            if (tops.has(row) && tops.get(row) !== top) list.moved.push(`${row.textContent}: ${tops.get(row)} to ${top}`);
            tops.set(row, top);
          }
          requestAnimationFrame(look);
        };
        requestAnimationFrame(look);
      });
      await p.goto(`${AT}/?sample=${kind}`);
      await p.locator(".side h3", { hasText: "bakery" }).waitFor();
      if (late) await p.locator(".side a", { hasText: "Count the crates" }).waitFor(); // (a linked machine's, B33)
      await p.waitForTimeout(400);
      const { moved, first, folders } = await p.evaluate(() => window.list);
      assert.deepEqual(moved, [], kind);
      assert.equal(folders - first > 300, late, `${kind}: rows ${first}, folders ${folders}`);
      await p.close();
    }
  },
  async "the page is never higher than its window, and stays where it is as the wheel is turned on at the end"() {
    for (const path of ["/t/till?sample=long", "/t/till?sample=asksLate", "/t/window?sample=shop", "/?sample=many", "/inbox?sample=many", "/new/shop?sample=shop", "/start?sample=empty"]) await Promise.all([1280, 390].map(async (width) => {
      const p = await browser.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}${path}`);
      await p.locator(".main:visible, .side:visible").first().waitFor();
      if (path.includes("asksLate")) await p.locator(".q").waitFor({ timeout: 9000 });
      await p.waitForTimeout(400);
      for (const e of await p.locator(".scroll:visible, .list:visible").all()) {
        await e.evaluate((e) => { e.scrollTop = e.scrollHeight; });
        await e.hover();
        await p.mouse.wheel(0, 600);
      }
      await p.locator("body").press("End");
      await p.waitForTimeout(150);
      assert.deepEqual(await p.evaluate(() => [document.documentElement.scrollHeight - innerHeight, scrollY]), [0, 0], `${path}, ${width} wide`);
      await p.close();
    }));
  },
  async "one turn upwards ends the following at once, by wheel, finger or key, whatever the page still does itself"() {
    const ways = { wheel: 1, finger: 1, PageUp: 1, ArrowUp: 1, Home: 1, "Shift+Space": 1, "wheel over something that scrolls itself": 0, "wheel down": 0, "wheel sideways": 0, "finger up": 0, "finger sideways": 0, "ArrowUp in a field": 0, "Shift+ArrowUp": 0 };
    for (const [way, ends] of Object.entries(ways)) {
      const p = await writing();
      // Right after the page put itself at the end, so its own scroll is still to be heard of. Nothing scrolls here: as where the browser is late.
      const got = await p.evaluate(async (way) => {
        const s = document.querySelector(".log .scroll");
        const column = s.querySelector(".column");
        const inner = document.createElement("div");
        inner.style.cssText = "height: 20px; overflow: auto";
        inner.innerHTML = way.includes("field") ? "<textarea></textarea>" : "<p style='height: 90px'>x</p>";
        column.firstElementChild.append(inner);
        inner.scrollTop = 30;
        const at = way.includes("itself") || way.includes("field") ? inner.firstElementChild : column.lastElementChild;
        const before = s.scrollTop;
        await new Promise((done) => {
          const watch = new MutationObserver(() => { if (s.scrollTop > before) { watch.disconnect(); done(); } });
          watch.observe(column, { subtree: true, childList: true, characterData: true });
        });
        const tell = (type, more) => at.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), more));
        if (way.includes("wheel")) at.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: way.includes("down") ? 4 : way.includes("sideways") ? -1 : -4, deltaX: way.includes("sideways") ? 30 : 0 }));
        else if (way.includes("finger")) {
          tell("touchstart", { touches: [{ clientX: 100, clientY: 100 }] });
          for (let i = 1; i <= 6; i++) tell("touchmove", { touches: [way.includes("sideways") ? { clientX: 100 + 10 * i, clientY: 100 + i } : { clientX: 100, clientY: 100 + (way.includes("up") ? -i : i) }] });
        } else at.dispatchEvent(new KeyboardEvent("keydown", { key: way.split(" ")[0].replace("Shift+", "").replace("Space", " "), shiftKey: way.includes("Shift"), bubbles: true }));
        const from = [s.scrollTop, column.clientHeight];
        await new Promise((done) => setTimeout(done, 700));
        return { moved: s.scrollTop - from[0], grew: column.clientHeight - from[1], button: document.querySelectorAll("button.end").length };
      }, way);
      assert.ok(got.grew > 20, `${way}: the agent wrote on: ${JSON.stringify(got)}`);
      assert.deepEqual([got.moved > 0, got.button], ends ? [false, 1] : [true, 0], `${way}: ${JSON.stringify(got)}`);
      await p.close();
    }
  },
  async "a thread's head says its branch, also in a narrow window"() {
    const p = await open("/t/till?sample=shop");
    await p.setViewportSize({ width: 390, height: 700 });
    await p.locator(".top .who [title=Branch]", { hasText: "till" }).waitFor();
    await p.close();
  },
  async "Esc twice within a second stops the agent, and once or slowly does not"() {
    const p = await open("/t/till?sample=shop");
    await stop(p).waitFor();
    await box(p).press("Escape");
    await p.waitForTimeout(1200);
    await box(p).press("Escape");
    await p.waitForTimeout(400);
    assert.equal(await stop(p).count(), 1);
    await box(p).press("Escape");
    await stop(p).waitFor({ state: "detached" });
    await p.close();
  },
  async "Esc twice and Cmd-K pressed in the draw that brings what they act on both count"() {
    // (watched from before the page loads: the press comes in the same draw, before anything that waits for the paint)
    const pressed = async (path, there, keys) => {
      const p = await browser.newPage({ viewport: { width: 1280, height: 860 } });
      await p.addInitScript(([there, keys]) => {
        const seen = new MutationObserver(() => {
          if (!document.querySelector(there)) return;
          seen.disconnect();
          // (`mod`: the computer's own, as the page takes it: Command on a Mac, Control elsewhere)
          const mac = /Mac|iPhone|iPad/i.test(navigator.userAgent);
          for (const { mod, ...key } of keys) document.body.dispatchEvent(new KeyboardEvent("keydown", { ...key, ...(mod && { metaKey: mac, ctrlKey: !mac }), bubbles: true }));
        });
        seen.observe(document, { subtree: true, childList: true });
      }, [there, keys]);
      await p.goto(AT + path);
      return p;
    };
    const till = await pressed("/t/till?sample=shop", ".stop", [{ key: "Escape" }, { key: "Escape" }]);
    await till.locator(".log").waitFor();
    await stop(till).waitFor({ state: "detached" });
    await till.close();
    // (the list's keys: "n" among them, whose box only comes in a later draw than the first)
    const first = await pressed("/?sample=shop", ".skip", [{ key: "k", mod: true }]);
    await first.getByRole("dialog").waitFor({ timeout: 8000 });
    await first.close();
  },
  async "an @ lists files, and taking one only writes its name into the box"() {
    const p = await open("/t/window?sample=shop");
    await box(p).fill("read @READ");
    await p.getByRole("group", { name: "Files to name" }).getByRole("button", { name: "README.md" }).click();
    await p.waitForFunction(() => document.querySelector("textarea").value === "read @README.md ");
    await p.close();
  },
  async "New thread can start a koala, and name the branch of a new copy"() {
    const p = await open("/new?sample=shop");
    await p.getByLabel("New branch").fill("tidy-up");
    await p.getByLabel("Project").selectOption({ label: "New koala: no project" });
    await p.getByText("What should the koala see to?").waitFor();
    assert.equal(await p.getByLabel("Where it works").count() + await p.getByLabel("New branch").count(), 0);
    await box(p).fill("Mind the shop");
    await p.getByRole("button", { name: "Start", exact: true }).click();
    await p.waitForURL(/\/t\/new/);
    await p.close();
  },
  async "the start page sends no branch: one kept from a start nobody knows of is not seen there"() {
    const p = await open("/new?sample=lostStart");
    const sent = [];
    p.on("console", (m) => m.text().startsWith("start ") && sent.push(JSON.parse(m.text().slice(6))));
    await p.getByLabel("New branch").fill("tidy-up");
    await box(p).fill("Weed it");
    await p.getByRole("button", { name: "Start", exact: true }).click();
    await p.getByText(/Nobody knows yet/).waitFor();
    await p.evaluate(() => { history.pushState(undefined, "", "/"); dispatchEvent(new PopStateEvent("popstate")); });
    await p.getByText(/Start now begins another one/).waitFor();
    for (const words of ["Weed it", "Water it"]) {
      await box(p).fill(words);
      const before = sent.length;
      await p.getByRole("button", { name: "Start", exact: true }).click();
      // (a start whose answer is lost says so only after a while: the next one is pressed once it has)
      for (let i = 0; i < 200 && sent.length === before; i++) await p.waitForTimeout(100);
      assert.equal(sent.length, before + 1, words);
      await p.getByText("Starting…").waitFor({ state: "detached", timeout: 30000 });
    }
    assert.deepEqual(sent.map((s) => s.branch), ["tidy-up", undefined, undefined]);
    await p.close();
  },
  async "a new thread can work in a copy that is there already"() {
    const p = await open("/new?sample=shop");
    await p.getByLabel("Where it works").selectOption({ label: "In the copy “till”" });
    assert.equal(await p.getByLabel("Where it works").inputValue(), "copy:till");
    await p.getByText("Changes show up in till right away.").waitFor();
    await p.close();
  },
  async "Esc twice stops the agent as it is now, not as it was when its work began"() {
    const p = await open("/t/till?sample=retargets");
    await stop(p).waitFor();
    await p.waitForTimeout(1500);
    await box(p).press("Escape");
    await box(p).press("Escape");
    await stop(p).waitFor({ state: "detached" });
    await p.close();
  },
  async "what was added to the box is said with its name and size, and can be taken out"() {
    const p = await open("/t/window?sample=added");
    const files = p.getByRole("list", { name: "Added to the message" }).getByRole("listitem");
    await files.nth(1).waitFor();
    assert.deepEqual(await files.allTextContents(), ["receipt.png48 kB", "stock.csv612 B"]);
    await p.getByRole("button", { name: "Remove receipt.png" }).click();
    await files.nth(1).waitFor({ state: "detached" });
    await p.close();
  },
  async "a pasted picture is shown small with its ×, there is no + button, and a phone's … has Add a photo"() {
    const p = await open("/t/window?sample=added");
    await p.locator("input[type=file]").waitFor({ state: "attached" });
    assert.equal(await p.locator("label.attach").count(), 0);
    await box(p).evaluate(async (el) => {
      const c = new OffscreenCanvas(200, 100);
      c.getContext("2d").fillRect(0, 0, 200, 100);
      const data = new DataTransfer();
      data.items.add(new File([await c.convertToBlob()], "shot.png", { type: "image/png" }));
      el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    });
    const chip = p.getByRole("list", { name: "Added to the message" }).getByRole("listitem").last();
    await chip.locator("canvas").waitFor();
    assert.ok((await chip.boundingBox()).width < 150, "the picture and its × alone");
    await chip.getByRole("button", { name: "Remove shot.png" }).click();
    await p.getByRole("button", { name: "Remove shot.png" }).waitFor({ state: "detached" });
    await p.setViewportSize({ width: 390, height: 844 });
    await p.locator("header.top .day-dots").click();
    const [chooser] = await Promise.all([p.waitForEvent("filechooser"), p.getByRole("menuitem", { name: "Add a photo" }).click()]);
    await chooser.setFiles({ name: "till.csv", mimeType: "text/csv", buffer: Buffer.from("a,b") });
    await p.getByText("till.csv").waitFor();
    await p.close();
  },
  async "a picture added before this window came is drawn small too, and another file is not"() {
    const p = await open("/t/window?sample=added");
    const chips = p.getByRole("list", { name: "Added to the message" }).getByRole("listitem");
    await chips.filter({ hasText: "receipt.png" }).locator("canvas").waitFor();
    assert.equal(await chips.filter({ hasText: "stock.csv" }).locator("canvas").count(), 0);
    await p.close();
  },
  async "the agent shown for a new thread holds while other threads go on, on New thread and on the start page"() {
    for (const path of ["/new?sample=shop", "/?sample=shop"]) {
      const p = await open(path);
      const agent = p.getByLabel("Agent", { exact: true });
      await agent.waitFor();
      const shown = await agent.inputValue();
      await p.waitForTimeout(2500); // (the made-up list moves once a second, and another agent's thread becomes the newest)
      assert.equal(await agent.inputValue(), shown, path);
      await p.close();
    }
  },
  async "a picture pasted or dropped while a question stands is answered with a line, and nothing is added"() {
    const p = await open("/t/ask-permission?sample=cards");
    await p.locator("section.q").waitFor();
    const its = p.getByRole("textbox", { name: /^Message to/ });
    await its.fill("Then this one");
    for (const how of ["paste", "drop"]) {
      await its.evaluate((el, how) => {
        const data = new DataTransfer();
        data.items.add(new File(["x"], "shot.png", { type: "image/png" }));
        el.dispatchEvent(how === "paste" ? new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }) : new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: data }));
      }, how);
      const line = p.getByRole("alert").filter({ hasText: "Answer the question first, then add the picture." });
      await line.waitFor();
      assert.equal(await its.inputValue(), "Then this one");
      assert.equal(await p.getByRole("list", { name: "Added to the message" }).count(), 0);
      // (typing takes it away, so each way has to say it itself; the drop's stays for the answer below)
      if (how === "paste") {
        await its.fill("Then this one.");
        await line.waitFor({ state: "detached" });
        await its.fill("Then this one");
      }
    }
    await p.waitForTimeout(1000); // (a card just come takes no press yet)
    await p.locator(".q-option", { hasText: "Yes" }).first().click();
    await p.waitForTimeout(1000);
    await p.locator(".q-send button").click();
    await p.getByRole("alert").filter({ hasText: "Answer the question first" }).waitFor({ state: "detached" });
    await p.close();
  },
  async "a picture pasted or dropped before the thread has opened waits, is shown, and is added to it"() {
    for (const how of ["paste", "drop"]) {
      const p = await browser.newPage({ viewport: { width: 1280, height: 800 } });
      // (`slow`: connected, and the thread opened, seconds after the box is there)
      await p.goto(`${AT}/t/window?sample=slow`);
      await box(p).waitFor();
      await box(p).evaluate((el, how) => {
        const data = new DataTransfer();
        data.items.add(new File(["abc"], "shot.png", { type: "image/png" }));
        el.dispatchEvent(how === "paste" ? new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }) : new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: data }));
      }, how);
      await p.getByRole("list", { name: "Waiting to be added" }).getByText("shot.png").waitFor({ timeout: 1000 });
      await p.getByRole("list", { name: "Added to the message" }).getByRole("listitem").filter({ hasText: "shot.png" }).waitFor({ timeout: 15000 });
      assert.equal(await p.getByRole("list", { name: "Waiting to be added" }).count(), 0, how);
      await p.close();
    }
  },
  async "a pasted picture and a chosen file are added, and go with Send and not before"() {
    const p = await open("/t/window?sample=shop");
    const chips = p.getByRole("list", { name: "Added to the message" }).getByRole("listitem");
    await box(p).evaluate((el) => {
      const data = new DataTransfer();
      data.items.add(new File(["abc"], "shot.png", { type: "image/png" }));
      el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    });
    await p.locator("input[type=file]").setInputFiles({ name: "stock.csv", mimeType: "text/csv", buffer: Buffer.from("a,b") });
    await chips.nth(1).waitFor();
    // (words copied out of a document come with a picture of themselves: they are the words)
    assert.equal(await box(p).evaluate((el) => {
      const data = new DataTransfer();
      data.setData("text/plain", "three kettles");
      data.items.add(new File(["x"], "image.png", { type: "image/png" }));
      return el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    }), true);
    assert.deepEqual(await chips.allTextContents(), ["shot.png3 B", "stock.csv3 B"]);
    await box(p).fill("Look at these");
    await send(p).click();
    await chips.first().waitFor({ state: "detached" });
    await said(p, "Look at these").waitFor();
    await p.close();
  },
  async "a file dropped anywhere never opens in mallee's place: where none can go, that is said"() {
    // (the browser opens a dropped file unless both the drag over and the drop are kept from it)
    const drop = (where) => where.evaluate((on) => {
      const data = new DataTransfer();
      data.items.add(new File(["x"], "shot.png", { type: "image/png" }));
      return ["dragover", "drop"].map((type) => on.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data })));
    });
    const no = "A file can’t be added here. Nothing was opened or sent.";
    // where no box for words is: said
    for (const path of ["/usage?sample=shop", "/inbox?sample=shop", "/start?sample=shop"]) {
      // (`open` waits for a box, and these have none)
      const p = await browser.newPage({ viewport: { width: 1280, height: 860 } });
      p.setDefaultTimeout(6000);
      await p.goto(`${AT}${path}`);
      await p.locator("nav").first().waitFor();
      await p.waitForTimeout(500);
      for (const on of ["body", "nav"]) assert.deepEqual(await drop(p.locator(on).first()), [false, false], `${path} ${on}`);
      await p.getByText(no).waitFor().catch(() => assert.fail(`${path}: not said`));
      assert.equal(await p.getByText(no).count(), 1);
      await p.close();
    }
    // a box for words takes it, wherever on the page it fell
    for (const path of ["/?sample=shop", "/new?sample=shop", "/t/window?sample=shop"]) {
      const p = await open(path);
      const thread = path.startsWith("/t/");
      if (thread) await p.locator('input[type="file"]').first().waitFor({ state: "attached" });
      assert.deepEqual(await drop(p.locator("nav").first()), [false, false], path);
      // a thread's box has it; a new thread's says why not
      const answer = thread ? p.getByRole("list", { name: "Added to the message" }) : p.getByRole("alert");
      await answer.first().waitFor().catch(() => assert.fail(`${path}: nothing said`));
      assert.equal(await p.getByText(no).count(), 0, path);
      await p.close();
    }
  },
  async "a dropped picture is drawn small, goes without words and is named in the queue; one too big is said"() {
    const p = await open("/t/window?sample=shop");
    const drop = (name, size) => p.evaluate(async ([name, size]) => {
      const c = new OffscreenCanvas(200, 100);
      c.getContext("2d").fillRect(0, 0, 200, 100);
      const data = new DataTransfer();
      data.items.add(new File([size ? new Uint8Array(size) : await c.convertToBlob()], name, { type: "image/png" }));
      document.body.dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: data }));
    }, [name, size]);
    await box(p).waitFor();
    await drop("big.png", (20 << 20) + 1);
    await p.getByText("big.png is too big: at most 20 MB. It wasn’t added.").waitFor();
    await drop("shot.png");
    const chips = p.getByRole("list", { name: "Added to the message" });
    await chips.locator("canvas").waitFor();
    assert.equal(await chips.locator("canvas").evaluate((c) => c.height), 96);
    await chips.getByRole("button", { name: "Remove shot.png" }).focus();
    await p.keyboard.press("Enter");
    await chips.waitFor({ state: "detached" });
    assert.equal(await p.evaluate(() => document.activeElement.tagName), "TEXTAREA");
    await drop("shot.png");
    await chips.waitFor();
    await send(p).click();
    // (the agent's turn takes the bubble's place, with the file beside its words: not sent twice)
    await p.getByText("Sending…").waitFor({ state: "detached" });
    await p.waitForTimeout(1500);
    assert.equal(await p.getByRole("list", { name: "Sent with it" }).count(), 1);
    assert.equal(await p.getByRole("list", { name: "Sent with it" }).locator("canvas").count(), 1);
    assert.equal(await p.getByRole("button", { name: "Send it again" }).count(), 0);
    await p.close();
  },
  async "a new thread's files come by paste and drop on a wide window, and by Add a photo at 390"() {
    for (const width of [1280, 390]) {
      const p = await browser.newPage({ viewport: { width, height: 844 } });
      p.setDefaultTimeout(6000);
      p.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
      await p.goto(`${AT}/new?sample=listed`);
      // (chosen by itself is the agent started last here, which may take no files)
      await p.getByLabel("Agent", { exact: true }).selectOption("claude");
      await p.locator('input[type="file"]').waitFor({ state: "attached" });
      const chips = p.getByRole("list", { name: "Added to the message" }).getByRole("listitem");
      const sign = p.locator("label.attach");
      if (width === 390) {
        const { width: w, height: h } = await sign.boundingBox();
        assert.ok(w >= 44 && h >= 44, `${width}: the sign is ${w} by ${h}`);
        await p.getByLabel("Add a photo").setInputFiles({ name: "shot.png", mimeType: "image/png", buffer: Buffer.from("png") });
        await chips.first().waitFor();
      } else {
        assert.equal(await sign.isVisible(), false, `${width}: a sign to add by`);
        for (const how of ["paste", "drop"]) {
          await box(p).evaluate((on, how) => {
            const data = new DataTransfer();
            data.items.add(new File(["png"], `${how}.png`, { type: "image/png" }));
            on.dispatchEvent(how === "paste" ? new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }) : new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: data }));
          }, how);
        }
        await p.waitForFunction(() => document.querySelectorAll('[aria-label="Added to the message"] li').length === 2);
      }
      await p.close();
    }
  },
  async "a new thread takes a picture for an agent that takes files, and for no other"() {
    const p = await open("/new?sample=listed");
    await p.getByLabel("Agent", { exact: true }).selectOption("claude");
    const add = p.locator('input[type="file"]');
    await add.waitFor({ state: "attached" });
    const paste = () => box(p).evaluate((on) => {
      const data = new DataTransfer();
      data.items.add(new File(["png"], "shot.png", { type: "image/png" }));
      on.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    });
    await paste();
    const chips = p.getByRole("list", { name: "Added to the message" }).getByRole("listitem");
    await chips.first().waitFor();
    await p.getByLabel("Agent", { exact: true }).selectOption("codex");
    await add.waitFor({ state: "detached" });
    await paste();
    await p.getByText("Files can't be added to a new thread yet.").waitFor();
    assert.equal(await chips.count(), 1);
    await p.close();
  },
  async "a slash lists commands, and picking one only fills the box"() {
    const p = await open("/t/window?sample=shop");
    await box(p).fill("/re");
    await p.getByRole("group", { name: /commands and skills/ }).waitFor();
    await box(p).press("Tab");
    await p.waitForFunction(() => document.querySelector("textarea").value === "/review ");
    await box(p).fill("/co");
    await p.getByRole("button", { name: /^\/compact/ }).click();
    await p.waitForFunction(() => document.querySelector("textarea").value === "/compact ");
    await p.close();
  },
  async "one who has chosen nothing gets Canvas, and one who chose Chat keeps it"() {
    const p = await browser.fresh();
    await p.goto(`${AT}/t/till?sample=talk`);
    await p.locator(".log .person").first().waitFor();
    assert.equal(await p.locator(":root[data-canvas]").count(), 1);
    await p.evaluate(() => localStorage.setItem("mallee-mode", "chat"));
    await p.reload();
    await p.locator(".log .person").first().waitFor();
    assert.equal(await p.locator(":root[data-canvas]").count(), 0);
    await p.close();
  },
  async "in Canvas your words, the agent's and the writing line stand on one left edge"() {
    // (with a scrollbar that takes room, which a test's browser hides of itself)
    const bars = await pw.chromium.launch({ channel:process.env.CHANNEL, ignoreDefaultArgs: ["--hide-scrollbars"] });
    for (const width of [1000, 1500, 2300]) {
      const p = await bars.newPage({ viewport: { width, height: 700 } });
      await p.goto(`${AT}/t/till?sample=talk`);
      await p.locator(".log .person").first().waitFor();
      const edges = await p.evaluate(() => [".column > .person > .prose", ".column > .prose", ".dock textarea"].map((s) => [...document.querySelectorAll(s)].at(-1).getBoundingClientRect().left));
      assert.ok(Math.max(...edges) - Math.min(...edges) <= 0.5, `${width}: ${edges}`);
      await p.close();
    }
    await bars.close();
  },
  async "in Canvas the steps between two of the agent's words are one line, which opens to the cards"() {
    const p = await browser.fresh();
    await p.goto(`${AT}/t/till?sample=talk`);
    const line = p.locator(".column > .steps > button", { hasText: "failed" }).first();
    await line.waitFor();
    assert.equal(await p.locator(".column > .steps .mc-card").count(), 0);
    await line.click();
    assert.ok(await p.locator(".column > .steps .mc-card").count() > 0);
    await p.close();
  },
  async "a reply that ends with a plan can be copied too"() {
    const p = await open("/t/k2?sample=shop");
    await p.getByRole("button", { name: "Copy reply" }).waitFor();
    await p.close();
  },
  async "a whole reply is copied with one press"() {
    const q = await open("/t/window?sample=shop");
    await q.evaluate(() => { navigator.clipboard.writeText = async (text) => { window.copied = text; }; });
    await q.getByRole("button", { name: "Copy reply" }).click();
    await q.getByRole("button", { name: "Copied" }).waitFor();
    assert.match(await q.evaluate(() => window.copied), /^There is no folder[\s\S]*mkdir beds/);
    await q.close();
  },
  async "news from a helper leads to its thread"() {
    const p = await open("/t/k?sample=shop");
    await p.getByRole("link", { name: "Open price-check" }).click();
    await p.waitForURL(/\/t\/k2/);
    await p.close();
  },
  async "a block of code is copied whole with one press, and says so"() {
    const p = await open("/t/window?sample=shop");
    await p.evaluate(() => { navigator.clipboard.writeText = async (text) => { window.copied = text; }; });
    await p.locator(".prose .pre").getByRole("button", { name: "Copy code", exact: true }).click();
    await p.locator(".prose .pre").getByRole("button", { name: "Copied" }).waitFor();
    assert.equal(await p.evaluate(() => window.copied), "mkdir beds\nls beds");
    await p.close();
  },
  async "a turn up that moved nothing is taken back by one down, by wheel, finger or key"() {
    const p = await open("/t/till?sample=long");
    const latest = p.locator("button.end");
    await p.locator(".log .scroll").waitFor();
    await p.waitForTimeout(400);
    for (const way of ["wheel", "finger", "End", "PageDown", "ArrowDown", " "]) {
      const turn = (up) => p.locator(".log .column").evaluate((at, [way, up]) => {
        const touch = (type, clientY) => at.dispatchEvent(Object.assign(new Event(type, { bubbles: true }), { touches: [{ clientX: 9, clientY }] }));
        // (WebKit scrolls for a wheel that a script sends too, unless it is called off: nothing may move here)
        const wheel = new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: up ? -4 : 4 });
        wheel.preventDefault();
        if (up || way === "wheel") at.dispatchEvent(wheel);
        else if (way === "finger") { touch("touchstart", 100); touch("touchmove", 90); }
        else at.dispatchEvent(new KeyboardEvent("keydown", { key: way, bubbles: true }));
      }, [way, up]);
      await turn(true);
      await latest.waitFor();
      await turn(false);
      await latest.waitFor({ state: "detached", timeout: 2000 });
    }
  },
  async "who turns the wheel up while the agent writes stays there: one small turn, or a quick row, until they go to the end"() {
    for (const turns of [1, 8]) {
      const p = await writing();
      const top = () => p.locator(".log .scroll").evaluate((s) => s.scrollTop);
      const latest = p.getByRole("button", { name: /To the latest/ });
      await p.locator(".log .scroll").hover();
      for (let i = 0; i < turns; i++) { await p.mouse.wheel(0, -12); await p.waitForTimeout(60); }
      await latest.waitFor();
      await p.waitForTimeout(300); // (a browser can scroll softly)
      const there = await top();
      for (let i = 0; i < 5; i++) { await p.waitForTimeout(120); assert.equal(await top(), there, `${turns} turns`); }
      assert.ok(await fromEnd(p) > 20, `${turns} turns: ${await fromEnd(p)} from the end`);
      await latest.click();
      await p.waitForTimeout(500);
      assert.deepEqual([await fromEnd(p) < 60, await latest.count()], [true, 0], `${turns} turns, and to the latest again`);
      // Its agent done, who comes down to the end by themselves is at the end.
      await p.locator(".log .scroll").hover();
      await p.mouse.wheel(0, -60);
      await latest.waitFor();
      await p.locator("[data-writing]").waitFor({ state: "detached", timeout: 12000 });
      for (let i = 0; i < 20 && await latest.count() > 0; i++) { await p.mouse.wheel(0, 300); await p.waitForTimeout(60); }
      await p.waitForTimeout(500); // (a soft scroll is still under way as the button goes)
      assert.deepEqual([await fromEnd(p), await latest.count()], [0, 0], `${turns} turns, down again`);
      await p.close();
    }
  },
  async "who scrolls up from the end isn't taken back, also where something is drawn before that is heard"() {
    const p = await open("/t/till?sample=long");
    await p.locator(".log .scroll").waitFor();
    await p.waitForTimeout(600);
    const went = await p.evaluate(async () => {
      const scroll = document.querySelector(".log .scroll");
      // The page hears of it late, as where the next frame is slow.
      const late = (e) => e.stopImmediatePropagation();
      document.addEventListener("scroll", late, true);
      const before = scroll.scrollTop;
      scroll.scrollTop -= 300;
      const at = scroll.scrollTop;
      const words = document.querySelector("textarea");
      words.value = "One key";
      words.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise((done) => setTimeout(done, 400));
      document.removeEventListener("scroll", late, true);
      return { up: before - at, back: scroll.scrollTop - at };
    });
    assert.deepEqual(went, { up: 300, back: 0 });
    await p.getByRole("button", { name: /To the latest/ }).waitFor();
  },
  async "a long thread read back and down again keeps its place, and never draws all of it"() {
    const p = await open("/t/till?sample=long");
    await p.locator(".log .scroll").waitFor();
    // Each step scrolls as a wheel does. What stood in the window must have moved by just that much.
    const walk = (by, steps) => p.evaluate(async ([by, steps]) => {
      const scroll = document.querySelector(".log .scroll");
      const column = scroll.querySelector(".column");
      const frame = () => new Promise(requestAnimationFrame);
      let most = 0;
      const jumps = [];
      for (let i = 0; i < steps; i++) {
        const top = scroll.getBoundingClientRect().top;
        const seen = [...column.children].find((e) => !e.matches(".more, .rest") && e.getBoundingClientRect().bottom > top + 200);
        const was = seen.getBoundingClientRect().top;
        const at = scroll.scrollTop;
        scroll.scrollTop += by;
        const went = scroll.scrollTop - at;
        await frame();
        await frame();
        await new Promise((done) => setTimeout(done));
        if (Math.abs(was - went - seen.getBoundingClientRect().top) > 1.5) jumps.push([i, by, went, Math.round(seen.getBoundingClientRect().top - was + went), seen.isConnected, seen.className]);
        most = Math.max(most, column.children.length);
        if (went === 0 && !column.querySelector(".more") && by < 0) break;
      }
      return { most, jumps, more: column.querySelector(".more") !== null, end: scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight, rest: !column.querySelector(".rest").hidden };
    }, [by, steps]);
    const up = await walk(-700, 250);
    assert.deepEqual([up.jumps.length, up.most <= 320], [0, true], JSON.stringify(up));
    const down = await walk(700, 80);
    assert.deepEqual([down.jumps.length, down.most <= 320], [0, true], JSON.stringify(down));
    await p.getByRole("button", { name: /To the latest/ }).click();
    await p.waitForTimeout(200);
    const end = await walk(0, 1);
    assert.ok(end.end <= 1 && end.rest && end.most <= 130, JSON.stringify(end));
  },
  async "a stale reply stays hidden across marks, links, a new asked turn, and two said turns in one turn"() {
    const p = await open("/t/window?sample=echoReplyMore");
    await box(p).fill("First");
    await box(p).press("Enter");
    await p.locator("[data-writing]").waitFor();
    await stop(p).waitFor({ state: "detached" });
    await p.locator(".prose:not([data-writing] .prose)").filter({ hasText: "Status:" }).filter({ hasText: "the docs" }).waitFor();
    await p.waitForTimeout(200);
    assert.equal(await p.locator("[data-writing]").count(), 0, "italic, table, and link with address");
    assert.equal(await p.locator(".prose:not([data-writing] .prose)").filter({ hasText: "Status:" }).count(), 1);

    // Send a second question while `writing` still holds the first reply.
    await p.evaluate(() => {
      window.__staleSeen = { sawOld: false, sawFirstNote: false, badFirstNote: false };
      const watch = new MutationObserver(() => {
        const w = document.querySelector("[data-writing]");
        const text = w?.textContent ?? "";
        if (text.includes("Status:")) window.__staleSeen.sawOld = true;
        if (text.includes("First note here.")) window.__staleSeen.sawFirstNote = true;
        const firstSaid = [...document.querySelectorAll(".prose:not([data-writing] .prose)")].some((e) => (e.textContent ?? "").includes("First note here."));
        if (firstSaid && text.includes("First note here.")) window.__staleSeen.badFirstNote = true;
      });
      watch.observe(document.body, { subtree: true, childList: true, characterData: true });
      window.__staleStop = () => watch.disconnect();
    });
    await box(p).fill("Second");
    await box(p).press("Enter");
    await p.locator(".prose:not([data-writing] .prose)").filter({ hasText: "Second note here." }).waitFor();
    await stop(p).waitFor({ state: "detached" });
    await p.waitForTimeout(200);
    const seen = await p.evaluate(() => { window.__staleStop(); return window.__staleSeen; });
    assert.equal(seen.sawOld, false, "old reply reappeared after new asked turn");
    assert.equal(seen.sawFirstNote, true, "first note was never shown while writing");
    assert.equal(seen.badFirstNote, false, "first note reappeared or stayed twice after its turn arrived");
    assert.equal(await p.locator("[data-writing]").count(), 0, "first note still shown after second said");
    assert.equal(await p.locator(".prose:not([data-writing] .prose)").filter({ hasText: "First note here." }).count(), 1);
    assert.equal(await p.locator(".prose:not([data-writing] .prose)").filter({ hasText: "Second note here." }).count(), 1);
    await p.close();
  },
  async "a finished reply stands once in every frame, in either order, with Markdown and writing still sent"() {
    for (const kind of ["echoReplyIdleFirst", "echoReplyTurnFirst"]) {
      const p = await open(`/t/window?sample=${kind}`);
      await p.evaluate(() => {
        const seen = { started: false, bad: [], stop: () => {} };
        const count = () => {
          const re = /Done\.\s*See\s*till\.ts/;
          const w = [...document.querySelectorAll("[data-writing]")].filter((e) => re.test(e.textContent ?? "")).length;
          const t = [...document.querySelectorAll(".prose")].filter((e) => !e.closest("[data-writing]") && re.test(e.textContent ?? "")).length;
          return { w, t, total: w + t };
        };
        const look = (where) => {
          const c = count();
          if (c.total > 0) seen.started = true;
          if (seen.started && c.total !== 1) seen.bad.push({ where, ...c });
        };
        const watch = new MutationObserver(() => look("mutation"));
        watch.observe(document.body, { subtree: true, childList: true, characterData: true });
        let on = true;
        const tick = () => {
          if (!on) return;
          look("frame");
          requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
        seen.stop = () => { on = false; watch.disconnect(); };
        window.__replySeen = { seen, count };
      });
      await box(p).fill("Tell me the status");
      await box(p).press("Enter");
      await p.locator("[data-writing]").waitFor();
      await stop(p).waitFor({ state: "detached" });
      await p.locator(".prose:not([data-writing] .prose)").filter({ hasText: "Done." }).filter({ hasText: "till.ts" }).waitFor();
      // Past the trailing state() at 1800 ms that still carries `writing`.
      await p.waitForTimeout(1000);
      const result = await p.evaluate(() => {
        window.__replySeen.seen.stop();
        return { started: window.__replySeen.seen.started, bad: window.__replySeen.seen.bad, end: window.__replySeen.count() };
      });
      assert.equal(result.started, true, kind);
      assert.deepEqual(result.bad, [], `${kind}: ${JSON.stringify(result.bad)}`);
      assert.deepEqual(result.end, { w: 0, t: 1, total: 1 }, `${kind}: ${JSON.stringify(result.end)}`);
      await p.close();
    }
  },
  async "Ctrl+P opens the switch over a half written message, and only Enter or its button switches: Esc, arrows and a press beside it don't"() {
    const p = await open("/t/till?sample=shop");
    const message = p.getByRole("textbox", { name: /^Message to/ });
    const panel = p.getByRole("dialog", { name: "Switch" });
    const above = p.locator(".sw-chosen");
    await message.fill("Also show it in the search");
    for (const leave of [() => p.keyboard.press("Escape"), () => p.keyboard.press("Control+p"), () => p.locator(".top").click()]) {
      await p.keyboard.press("Control+p");
      assert.equal(await panel.getByRole("radio", { name: "Opus" }).isChecked(), true, "what runs, and not what was only looked at before");
      await panel.getByRole("radio", { name: "Opus" }).focus();
      await p.keyboard.press("ArrowRight");
      assert.equal(await panel.getByRole("radio", { name: "Sonnet" }).isChecked(), true);
      await leave();
      await panel.waitFor({ state: "detached" });
      assert.deepEqual([await above.count(), await message.inputValue()], [0, "Also show it in the search"]);
    }
    await p.keyboard.press("Control+p");
    await p.keyboard.press("Enter");
    assert.deepEqual([await panel.count(), await above.count()], [1, 0], "nothing was chosen");
    await panel.getByRole("radio", { name: "Sonnet" }).check();
    await panel.getByText("claude works to the end of this turn, then goes on with").waitFor();
    const lines = await panel.locator(".sw-pick").evaluateAll((all) => all.filter((l) => getComputedStyle(l).textDecorationLine.includes("underline")).map((l) => l.textContent));
    assert.deepEqual(lines, ["Opus, runs now"], "what runs is marked, for the eye and for the ear");
    await p.keyboard.press("Enter");
    await above.getByText("when claude is done").waitFor();
    assert.equal(await message.evaluate((e) => e === document.activeElement && e.value), "Also show it in the search");
    assert.match(await p.locator("[data-switch]").innerText(), /opus/, "the old name, until the new one runs");
    // Taken back beside it, or by choosing what runs now.
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "Opus" }).check();
    await panel.getByText("Takes your choice back: claude stays with Opus · high.").waitFor();
    await p.keyboard.press("Enter");
    await above.waitFor({ state: "detached" });
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "Haiku" }).check();
    await p.keyboard.press("Enter");
    await above.getByRole("button", { name: "Take it back" }).click();
    await above.waitFor({ state: "detached" });
  },
  async "what was typed stays in the box as the switch opens in the same moment, and the next letter comes behind it"() {
    const p = await open("/t/till?sample=shop");
    const [at, then] = await p.evaluate(async () => {
      const e = document.querySelector(".box textarea");
      const type = (text) => { e.value += text; e.dispatchEvent(new Event("input", { bubbles: true })); };
      type("Also show it");
      dispatchEvent(new KeyboardEvent("keydown", { key: "p", ctrlKey: true, cancelable: true }));
      // (the panel is drawn, and the page isn't yet: its draw is a timer)
      for (let i = 0; i < 20 && !document.querySelector(".box [role=dialog], .box dialog"); i++) await Promise.resolve();
      const at = e.value;
      type(" in the search");
      return [at, e.value];
    });
    assert.deepEqual([at, then], ["Also show it", "Also show it in the search"]);
    await p.waitForTimeout(300);
    assert.equal(await p.locator(".box textarea").inputValue(), "Also show it in the search");
  },
  async "Enter in the finder is for the row at the top alone, and held it doesn't go on to switch"() {
    const p = await open("/t/till?sample=shop");
    const panel = p.getByRole("dialog", { name: "Switch" });
    const heard = [];
    p.on("console", (m) => heard.push(m.text()));
    await p.keyboard.press("Control+p");
    await p.keyboard.type("fable");
    await panel.getByRole("button", { name: /tell-a-fable/ }).waitFor();
    assert.equal(await panel.locator("kbd").count(), 0, "the top one is grey: Enter is for none");
    await p.keyboard.press("Enter");
    assert.deepEqual([await panel.count(), heard.filter((t) => t.startsWith("command"))], [1, []]);
    await panel.getByRole("textbox").fill("sonn");
    assert.match(await panel.locator(".sw-row:has(kbd)").innerText(), /^Sonnet/);
    for (let i = 0; i < 4; i++) await p.keyboard.down("Enter"); // (held)
    await p.waitForTimeout(200);
    assert.deepEqual([await panel.getByRole("radio", { name: "Sonnet" }).isChecked(), await p.locator(".sw-chosen").count()], [true, 0]);
    await p.keyboard.up("Enter");
    await p.keyboard.press("Enter");
    await p.locator(".sw-chosen").getByText("when claude is done").waitFor();
  },
  async "after a Stop the switch that waited goes, and the message that waited stays; a held Enter leaves no lines in the box"() {
    const p = await open("/t/till?sample=shop");
    const panel = p.getByRole("dialog", { name: "Switch" });
    await box(p).fill("Then the window");
    await p.getByRole("button", { name: "Send when done" }).click();
    await box(p).fill("Half a message");
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "Sonnet" }).check();
    for (let i = 0; i < 5; i++) await p.keyboard.down("Enter"); // (held)
    await p.keyboard.up("Enter");
    await p.locator(".sw-chosen").getByText("when claude is done, or stopped").waitFor();
    assert.equal(await box(p).inputValue(), "Half a message");
    await stop(p).click();
    await p.locator(".sw-chosen").getByText("Switching to Sonnet").waitFor();
    await p.locator("[data-switch]", { hasText: "sonnet" }).waitFor();
    await p.locator(".queue li", { hasText: "Then the window" }).getByText("Stopped: it waits until you send something").waitFor();
    assert.equal(await box(p).inputValue(), "Half a message");
  },
  async "a turn that ends as somebody presses Stop puts nothing else under the pointer, and a fork is made once"() {
    const p = await open("/t/till?sample=shop");
    const heard = [];
    p.on("console", (m) => m.text().startsWith("act") && heard.push(m.text()));
    await box(p).fill("Half a message");
    await p.keyboard.press("Control+p");
    const row = (name) => p.locator(".sw-row", { hasText: new RegExp(`^${name}`) });
    const at = await row("Stop").boundingBox();
    // (stopped from elsewhere, the panel open)
    await p.evaluate(() => document.querySelector(".under .stop").dispatchEvent(new MouseEvent("click", { bubbles: true })));
    await row("Stop").getByText("claude isn’t working").waitFor();
    assert.deepEqual(await row("Stop").boundingBox(), at);
    await p.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
    await row("Stop").press("Enter");
    assert.deepEqual([heard, await box(p).first().inputValue(), await p.locator(".person").count()], [[], "", 1], "nothing done, and nothing sent");
    await row("Fork to a helper").click();
    await p.keyboard.press("Control+p");
    await row("Fork to a helper").getByText("on its way").waitFor();
    await row("Fork to a helper").click({ force: true });
    assert.deepEqual(heard, ["act fork"]);
  },
  async "lists that come anew change neither what is chosen nor what Enter means in the finder"() {
    const p = await open("/t/till?sample=shop");
    const panel = p.getByRole("dialog", { name: "Switch" });
    const heard = [];
    p.on("console", (m) => m.text().startsWith("command") && heard.push(m.text()));
    const anew = async () => { await p.evaluate(() => dispatchEvent(new Event("made-up-lists"))); await p.waitForTimeout(150); };
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "Sonnet" }).check();
    const names = () => panel.locator("fieldset").nth(1).locator("label").allTextContents();
    const before = await names();
    await anew();
    assert.notDeepEqual(await names(), before);
    assert.equal(await panel.getByRole("radio", { name: "Sonnet" }).isChecked(), true);
    assert.equal(await p.evaluate(() => document.activeElement?.closest("label")?.textContent), "Sonnet", "the keyboard is where it was");
    await panel.focus(); // (as after a click in Safari)
    await p.keyboard.press("Enter");
    await p.locator(".sw-chosen").getByText("Switches to Sonnet · high").waitFor();
    await p.keyboard.press("Control+p");
    await panel.getByRole("textbox").fill("some");
    const top = await panel.locator(".sw-row:has(kbd)").innerText();
    await anew();
    assert.equal(await panel.locator(".sw-row:has(kbd)").innerText(), top);
    await panel.getByRole("textbox").fill("/co");
    const command = (await panel.locator(".sw-row:has(kbd) .cut").innerText()).trim();
    await anew();
    await p.keyboard.press("Enter");
    await panel.waitFor({ state: "detached" });
    assert.deepEqual(heard, [`command ${command}`]);
  },
  async "two agents after a cut-off switch: nothing is sent, words stay, and one is kept only by a press while the other rests"() {
    const p = await open("/t/paths?sample=cutOff");
    const heard = [];
    p.on("console", (m) => m.text().startsWith("keep") && heard.push(m.text()));
    const card = p.getByRole("region", { name: "Two agents have this thread" });
    const one = (name) => card.getByRole("listitem", { name });
    const keep = one("carbon").getByRole("button", { name: "Keep this one" });
    await box(p).fill("Water them");
    await box(p).press("Enter");
    await box(p).press("Alt+Enter");
    assert.equal(await p.getByRole("button", { name: "Send", exact: true }).isDisabled(), true);
    assert.deepEqual([await box(p).inputValue(), await p.locator(".person").count(), await p.locator(".queue li").count()], ["Water them", 1, 0]);
    // The new one works: the old one can't be kept, for that would close it in the middle. Not all is known of it.
    await one("carbon").getByText("The other one is working: stop it first.").waitFor();
    await one("model not known").getByText("not known when it last did something").waitFor();
    assert.equal(await keep.isDisabled(), true);
    await one("model not known").getByRole("button", { name: "Stop" }).click();
    await p.waitForTimeout(500);
    // Refused: said, both stay, and it can be pressed again.
    await keep.click();
    await card.getByRole("alert").getByText("Words stand in the other agent’s own box").waitFor();
    assert.equal(await card.getByRole("listitem").count(), 2);
    await keep.click();
    await card.waitFor({ state: "detached" });
    const press = `keep ${JSON.stringify({ thread: "paths", pane: "%1", id: "s3", sides: [{ pane: "%1", pid: 7 }, { pane: "%2", pid: 9 }] })}`;
    assert.deepEqual([heard, await box(p).inputValue(), await p.locator(".person").count()], [[press, press], "Water them", 1], "chosen, and nothing sent");
    await box(p).press("Enter");
    await p.locator(".person", { hasText: "Water them" }).waitFor();
  },
  async "over mallee's own list the panel switches the model, and words for another agent take the person to its thread"() {
    const p = await open("/t/paths?sample=listed");
    const panel = p.getByRole("dialog", { name: "Switch" });
    const heard = [];
    p.on("console", (m) => m.text().startsWith("with") && heard.push(m.text()));
    await p.keyboard.press("Control+p");
    await panel.waitFor();
    assert.deepEqual((await panel.locator(".sw-row").allTextContents()).map((t) => /^(Stop|Compact|New thread|Fork to a helper|Review changes)/.exec(t)?.[0]), ["Stop", "Compact", "New thread", "Fork to a helper", "Review changes"], "only what this mallee can do");
    // Refused by a rule of the person's that the list didn't have yet: said in its words, and closed again.
    await panel.getByRole("radio", { name: "Haiku" }).check();
    await panel.getByRole("button", { name: "Switch" }).click();
    const refused = p.getByRole("alert").filter({ hasText: "Not switched to Haiku" });
    await refused.getByText("Your rule for claude:haiku says: never.").waitFor();
    await refused.getByRole("button", { name: "Close" }).click();
    await refused.waitFor({ state: "detached" });
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "Sonnet" }).check();
    await panel.getByRole("button", { name: "Switch" }).click();
    await p.locator("[data-switch]", { hasText: "sonnet" }).waitFor();
    await box(p).fill("Sweep them");
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "pi" }).check();
    await panel.getByRole("checkbox").check();
    await panel.getByRole("button", { name: "Choose pi" }).click();
    await p.getByText("pi takes over with this message").waitFor();
    // Another thread looked at meanwhile: words and choice stay together.
    await p.getByRole("link", { name: /Round the till/ }).first().click();
    await p.getByRole("textbox", { name: "Message to claude" }).waitFor();
    await p.goBack();
    await p.getByRole("textbox", { name: "Message to pi" }).press("Enter");
    await p.waitForURL(/\/t\/new/);
    await p.locator(".person", { hasText: "Sweep them" }).waitFor();
    assert.deepEqual(heard, ['with [{"agent":"pi","model":"kimi-k2","effort":""},true]']);
    await p.goBack();
    await p.getByRole("textbox", { name: "Message to claude" }).waitFor();
    assert.deepEqual([await box(p).inputValue(), await p.locator(".person", { hasText: "Sweep them" }).count()], ["", 0]);
  },
  async "of two agents the one that was told nothing yet is named as that, and nothing says that both have the thread"() {
    const p = await open("/t/watering?sample=cutOff");
    const card = p.getByRole("region", { name: "The hand-over was cut off. Which agent stays?" });
    await card.getByRole("listitem", { name: "grok" }).getByText("It doesn’t know this thread yet.").waitFor();
    assert.equal(await card.getByRole("listitem", { name: "agy" }).getByText("doesn’t know this thread").count(), 0);
    await card.getByText("Keeping the new one closes the other, which knows the thread.").waitFor();
    assert.equal(await p.getByText("Two agents have this thread").count(), 0);
  },
  async "a switch that waits or failed, chosen in any window, stands over the message box and can be put away"() {
    const p = await open("/t/till?sample=switching");
    const line = p.locator(".sw-chosen");
    await line.getByText("Switches to sonnet · high").waitFor();
    await line.getByText("when claude is done, or stopped").waitFor();
    await box(p).fill("Then the window");
    await p.getByRole("button", { name: "Send when done" }).click();
    await line.getByRole("button", { name: "Take it back" }).click();
    await line.waitFor({ state: "detached" });
    assert.equal(await p.locator(".queue li", { hasText: "Then the window" }).count(), 1);
    await p.goto(`${AT}/t/watering?sample=switching`);
    await line.getByText("waits: words stand in its own box").waitFor();
    await p.goto(`${AT}/t/paths?sample=switching`);
    await p.getByRole("alert").getByText("Not switched to haiku · high").waitFor();
    await line.getByText("that model can't be used now").waitFor();
    await line.getByRole("button", { name: "Close" }).click();
    await line.waitFor({ state: "detached" });
  },
  async "Ctrl+P pressed as soon as a thread is drawn opens Switch"() {
    const p = await open("/t/till?sample=listed");
    await p.locator("[data-switch]").waitFor();
    await p.evaluate(() => { history.pushState(null, "", "/t/window?sample=listed"); dispatchEvent(new PopStateEvent("popstate")); });
    await p.getByText("Dress the window").first().waitFor();
    // (from a page without the button, so that the press comes in the draw that brings it)
    await p.evaluate(() => { history.pushState(null, "", "/new?sample=listed"); dispatchEvent(new PopStateEvent("popstate")); });
    await p.locator("[data-switch]").waitFor({ state: "detached" });
    await p.evaluate(() => new Promise((done) => {
      const seen = new MutationObserver(() => {
        if (!document.querySelector("[data-switch]")) return;
        seen.disconnect();
        dispatchEvent(new KeyboardEvent("keydown", { key: "p", ctrlKey: true }));
        done();
      });
      seen.observe(document.body, { subtree: true, childList: true });
      history.back();
    }));
    await p.getByRole("dialog", { name: "Switch" }).waitFor();
  },
  async "from a real thread a fork takes the words along, and a new thread begins where the thread works, once each"() {
    const p = await open("/t/till?sample=listed");
    const panel = p.getByRole("dialog", { name: "Switch" });
    const row = (name) => panel.getByRole("button", { name: new RegExp(`^${name}`) });
    await stop(p).click();
    await stop(p).waitFor({ state: "detached" });
    await p.keyboard.press("Control+p");
    await row("Fork to a helper").getByText("Write its task in the message box first. Both work in the same folder.").waitFor();
    assert.equal(await row("Compact").getAttribute("aria-disabled"), null);
    await p.keyboard.press("Escape");
    await box(p).fill("Count the bags");
    await p.keyboard.press("Control+p");
    await row("Fork to a helper").click();
    await p.waitForURL(/\/t\/new/);
    await p.locator(".person", { hasText: "Count the bags" }).waitFor();
    await p.goBack();
    await p.waitForURL(/\/t\/till/);
    await p.locator("[data-switch]").waitFor();
    assert.equal(await box(p).inputValue(), "", "the helper has them");
    await p.keyboard.press("Control+p");
    await row("New thread").click();
    await p.waitForURL(/\/new\/shop/);
    await p.getByText("The old thread stays in the list, with claude in it. The new one knows nothing of it.").waitFor();
    assert.deepEqual([await p.getByLabel("Agent", { exact: true }).inputValue(), await p.getByLabel("Where it works").inputValue()], ["claude", "copy"]);
    // (garden has a copy of that name too: it isn't the thread's)
    await p.getByLabel("Project", { exact: true }).selectOption({ label: "garden" });
    assert.equal(await p.getByLabel("Where it works").inputValue(), "own");
  },
  async "a new thread stops nobody at work, and from a thread of another computer none begins on this one"() {
    const p = await open("/t/hinges?sample=listed");
    const row = (name) => p.locator(".sw-row", { hasText: new RegExp(`^${name}`) });
    await p.locator(".top", { hasText: "on fedora" }).waitFor();
    await box(p).fill("Count the bags");
    await p.locator("[data-switch]").click();
    for (const name of ["New thread", "Fork to a helper"]) {
      await row(name).getByText("only on fedora, where this thread is").waitFor();
      await row(name).click({ force: true });
    }
    assert.match(p.url(), /\/t\/hinges/);
    await p.goto(`${AT}/t/till?sample=listed`);
    await stop(p).waitFor();
    await p.locator("[data-switch]").click();
    await row("New thread").getByText("a new thread beside this one").waitFor();
    await row("New thread").click();
    await p.waitForURL(/\/new\/shop/);
    const both = p.getByText("claude isn’t done in till yet. Both would change the same files.");
    await both.waitFor();
    assert.equal(await p.getByLabel("Where it works").inputValue(), "copy", "nothing is chosen for the person");
    await p.getByLabel("Where it works").selectOption("own");
    await both.waitFor({ state: "detached" });
    await p.goBack();
    await stop(p).waitFor();
  },
  async "the agent chosen for a message is still chosen after the page is loaded again"() {
    const p = await open("/t/paths?sample=listed");
    await p.locator("[data-switch]").click();
    const panel = p.getByRole("dialog", { name: "Switch" });
    await panel.getByRole("radio", { name: "agy" }).check();
    await panel.getByRole("button", { name: "Choose agy" }).click();
    await p.locator(".sw-chosen").getByText("agy takes over with this message").waitFor();
    await p.reload();
    await p.locator(".sw-chosen").getByText("agy takes over with this message").waitFor();
    await p.getByRole("button", { name: "Stay with claude" }).click();
    await p.locator(".sw-chosen").waitFor({ state: "detached" });
    await p.reload();
    await p.locator("[data-switch]").waitFor();
    assert.equal(await p.locator(".sw-chosen").count(), 0);
  },
  async "in a narrow window all buttons under the message stand together at the right"() {
    const p = await open("/t/till?sample=shop");
    await p.setViewportSize({ width: 390, height: 844 });
    await box(p).fill("Half a message");
    await p.getByRole("button", { name: "Send now" }).waitFor();
    const at = await p.locator(".under .b").evaluateAll((all) => all.map((b) => b.getBoundingClientRect()).map((r) => ({ top: r.top, right: r.right })));
    assert.deepEqual([at.length, new Set(at.map((r) => r.top)).size], [3, 1], JSON.stringify(at));
    assert.ok(at[2].right > 350, JSON.stringify(at));
    assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    // Nor is a key named there, as on a phone.
    await p.locator("[data-switch]").click();
    await p.getByRole("textbox", { name: "Find a model, a command or a thread" }).fill("sonn");
    await p.locator(".sw-row", { hasText: "Sonnet" }).waitFor();
    assert.equal(await p.locator(".sw kbd").isVisible(), false);
  },
  async "the list at 390 wide, light and dark: Inbox, Apps, Usage and Find together, each row 44 high, nothing cut off or on top of another"() {
    const grounds = [];
    for (const colorScheme of ["light", "dark"]) for (const kind of ["shop", "listed", "parity"]) {
      const at = `${kind}, ${colorScheme}`;
      const p = await browser.newPage({ viewport: { width: 390, height: 844 }, colorScheme });
      p.setDefaultTimeout(6000);
      p.on("pageerror", (e) => { console.error(e); process.exitCode = 1; });
      await p.goto(`${AT}/?sample=${kind}`);
      await p.locator(".side h3", { hasText: "garden" }).waitFor();
      if (kind === "listed") await p.locator(".side .thread", { hasText: "Oil the hinges" }).getByText("fedora").waitFor();
      await p.waitForTimeout(400);
      if (process.env.SHOTS) await p.screenshot({ path: `${process.env.SHOTS}/list-${kind}-${process.env.BROWSER ?? "chromium"}-${colorScheme}-390.png` });
      // (on the start page the box and what waits come first: the four are one row under them)
      await p.locator(".side .gl-nav").scrollIntoViewIfNeeded();
      const seen = await p.locator(".side").evaluate((side) => {
        const text = (e) => e.textContent.trim().slice(0, 40);
        const box = (e) => e.getBoundingClientRect();
        const name = (row) => row.querySelector(".name");
        const top = [...side.querySelectorAll(".part:first-child .gl-nav > .row")].map((row) => {
          const { left, right, top, bottom, height } = box(row);
          const hit = document.elementFromPoint((left + right) / 2, (top + bottom) / 2);
          return { name: text(name(row)), height: Math.round(height), wide: Math.round(right - left), seen: top >= 0 && bottom <= innerHeight, pressed: row.contains(hit) };
        });
        const rows = [...side.querySelectorAll(".row")];
        const low = [...rows, ...side.querySelectorAll(".foot button, .fold, .day-dots")].filter((e) => box(e).height < 43.5).map((e) => `${text(e) || e.ariaLabel}: ${box(e).height}`);
        const out = [...side.querySelectorAll("*")].filter((e) => !e.closest("svg, .picks") && box(e).width > 0 && (box(e).left < -0.5 || box(e).right > innerWidth + 0.5)).map((e) => text(e) || e.className);
        // Only a thread's own title may be too long for its row, and then the whole of it is told.
        const cut = [...side.querySelectorAll(".name, .count, h2, h4, .elsewhere")].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== "inline" && !(e.matches(".thread .name") && e.title !== "" && e.textContent.startsWith(e.title) && !e.title.endsWith("…"))).map(text);
        /** What is drawn in a row, each with its place: words as far as they are seen, pictures, and the button at the end. */
        const drawn = (row) => {
          const all = [...row.querySelectorAll("svg, .logo, .koala, .day-dots")].filter((e) => !e.parentElement.closest("svg, .day-dots")).map((e) => ({ of: e, what: e.tagName, at: box(e) }));
          const walk = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
          for (let n = walk.nextNode(); n; n = walk.nextNode()) {
            if (!n.data.trim() || n.parentElement.closest("svg")) continue;
            const range = document.createRange(), ends = n.parentElement.closest(".name");
            range.selectNodeContents(n);
            for (const r of range.getClientRects()) all.push({ of: n, what: n.data.trim(), at: { left: r.left, right: ends ? Math.min(r.right, box(ends).right) : r.right, top: r.top, bottom: r.bottom } });
          }
          return all.filter(({ at }) => at.right - at.left > 1);
        };
        const touch = [], over = [];
        let end = -Infinity;
        for (const line of side.querySelectorAll(".line, .list .row:not(.line .row)")) {
          const its = drawn(line), all = box(line);
          if (all.top < end - 0.5 && !line.matches(".gl-nav > :not(:first-child)")) over.push(`${text(line)}: on the row before`);
          end = all.bottom;
          for (const [i, a] of its.entries()) {
            if (a.at.top < all.top - 0.5 || a.at.bottom > all.bottom + 0.5) over.push(a.what);
            // (a title cut by "…" has two boxes in Chromium, the cut one and the whole)
            for (const b of its.slice(i + 1)) if (a.of !== b.of && Math.min(a.at.right, b.at.right) - Math.max(a.at.left, b.at.left) > 0.5 && Math.min(a.at.bottom, b.at.bottom) - Math.max(a.at.top, b.at.top) > 2) touch.push(`${a.what} | ${b.what}`);
          }
        }
        const list = side.querySelector(".list");
        return { top, whole: list.clientWidth, count: rows.length, faults: { low, out, cut, touch, over, sideways: Math.max(document.documentElement.scrollWidth - innerWidth, list.scrollWidth - list.clientWidth) }, ground: getComputedStyle(side).backgroundColor };
      });
      const actions = ["Inbox", "Apps", "Usage", "Find"];
      assert.deepEqual(seen.top, actions.map((name) => ({ name, height: 44, wide: Math.round(seen.whole / actions.length), seen: true, pressed: true })), at);
      assert.ok(seen.count > 12, `${at}: only ${seen.count} rows looked at`);
      assert.deepEqual(seen.faults, { low: [], out: [], cut: [], touch: [], over: [], sideways: 0 }, at);
      grounds.push(seen.ground);
      await p.close();
    }
    assert.deepEqual([new Set(grounds.slice(0, 3)).size, new Set(grounds.slice(3)).size, grounds[0] === grounds[3]], [1, 1, false], `light and dark: ${grounds.join(", ")}`);
  },
  async "to pi goes only with a second yes, which doesn't stay for another choice, and the message box says who gets it"() {
    const p = await open("/t/paths?sample=shop");
    const panel = p.getByRole("dialog", { name: "Switch" });
    await p.locator("[data-switch]").click();
    const go = panel.getByRole("button", { name: "Choose pi" });
    const yes = panel.getByRole("checkbox");
    await panel.getByRole("radio", { name: "pi", exact: true }).check();
    assert.equal(await go.isDisabled(), true);
    await panel.getByText("claude stops before what is risky, pi never does.").waitFor();
    await panel.getByRole("radio", { name: "pi", exact: true }).press("Enter");
    assert.equal(await p.locator(".sw-chosen").count(), 0);
    await yes.check();
    assert.equal(await go.isEnabled(), true);
    await panel.getByRole("radio", { name: "some-model-1" }).check();
    assert.deepEqual([await yes.isChecked(), await go.isDisabled()], [false, true]);
    await yes.check();
    await go.click();
    await p.getByText("pi takes over with this message").waitFor();
    await p.getByRole("textbox", { name: "Message to pi" }).waitFor();
    await p.locator(".sw-chosen").getByText("never asks").waitFor();
    // claude begins to work meanwhile: the message waits for pi, and can't go into claude's turn.
    await box(p).fill("Water them");
    await box(p).press("Enter");
    await stop(p).waitFor();
    await box(p).fill("Then sweep");
    await p.getByText("Kept here until claude is done. Then send it to pi.").waitFor();
    await p.locator(".sw-chosen").getByText("once claude is done").waitFor();
    await box(p).press("Enter");
    await box(p).press("Alt+Enter");
    assert.deepEqual([await p.getByRole("button", { name: /^Send/ }).count(), await box(p).inputValue(), await p.locator(".queue li").count()], [0, "Then sweep", 0]);
    await p.getByRole("button", { name: "Stay with claude" }).click();
    await p.getByRole("textbox", { name: "Message to claude" }).waitFor();
  },
  async "in a thread whose agent doesn't run the choice goes with the message, and can be taken back"() {
    const p = await open("/t/labels?sample=shop");
    const panel = p.getByRole("dialog", { name: "Switch" });
    await box(p).fill("Print them again");
    await p.keyboard.press("Control+p");
    await panel.getByRole("radio", { name: "grok-4.6" }).check();
    await panel.getByText("grok goes on with grok-4.6 · high from this message.").waitFor();
    await panel.getByRole("button", { name: "Choose grok-4.6" }).click();
    await p.locator(".sw-chosen").getByText("from this message").waitFor();
    assert.equal(await box(p).inputValue(), "Print them again");
    await p.getByRole("button", { name: "Take it back" }).click();
    await p.locator(".sw-chosen").waitFor({ state: "detached" });
  },
  async "what can't be chosen says why, a found one is only chosen, and a helper's agent can't be switched"() {
    const p = await open("/t/till?sample=shop");
    const panel = p.getByRole("dialog", { name: "Switch" });
    await p.keyboard.press("Control+p");
    assert.deepEqual([await panel.getByRole("radio", { name: "codex" }).isDisabled(), await panel.getByRole("radio", { name: "Fable" }).isDisabled()], [true, true]);
    await panel.getByText(/Can’t be chosen: codex \(limit reached: goes on 01:00\).*Fable \(your rule: never\)/).waitFor();
    await panel.getByText("Can be tried: grok (limit reached, end not known).").waitFor();
    await p.keyboard.type("fable");
    await p.keyboard.press("Enter");
    assert.equal(await panel.getByRole("textbox").inputValue(), "fable", "nothing to choose");
    await panel.getByRole("textbox").fill("sonn");
    await p.keyboard.press("Enter");
    assert.equal(await panel.getByRole("radio", { name: "Sonnet" }).isChecked(), true);
    assert.equal(await p.locator(".sw-chosen").count(), 0);
    await p.goto(`${AT}/t/till1?sample=shop`);
    await p.getByRole("textbox", { name: /^Message to/ }).waitFor();
    await p.keyboard.press("Control+p");
    assert.deepEqual([await p.locator("[data-switch]").count(), await panel.count()], [0, 0]);
  },
  async "End asks first, with what ends and what stays, and names the agent that was looked at; Delete comes once nothing runs"() {
    const p = await open("/t/till?sample=shop");
    const asks = p.getByRole("alertdialog");
    const menu = (thread) => p.locator(`.side [data-menu="${thread}"]`).click();
    await menu("till");
    assert.equal(await p.getByRole("menuitem", { name: /^Delete/ }).count(), 0);
    await p.keyboard.press("x");
    for (const says of ["It is working right now: that stops.", "The helper it started ends too: till-review (working).", "Words may stand in claude’s own box. They would be lost.", "What it started in the background is asked to end too."]) await asks.getByText(says).waitFor();
    assert.equal(await p.evaluate(() => document.activeElement.textContent), "Cancel");
    // (pressed as soon as it can be)
    await asks.getByRole("button", { name: "End claude", exact: true }).click();
    await p.getByText("claude has ended in “Round the till’s totals once, at the end”, with its helper.").waitFor();
    assert.equal(await asks.count(), 0);
    await menu("till");
    assert.equal(await p.getByRole("menuitem", { name: /^End/ }).count(), 0);
    await p.keyboard.press("d");
    await asks.getByText("Its file moves to mallee’s own bin on this computer").waitFor();
    await p.keyboard.press("Escape");
    // Its row says codex, and claude has taken it over since. Esc ends nobody.
    await menu("seeds");
    await p.keyboard.press("x");
    await asks.getByRole("heading", { name: "End claude in “Seed packets by season”?" }).waitFor();
    await asks.getByRole("button", { name: "End claude", exact: true }).waitFor();
    await p.keyboard.press("Escape");
    await asks.waitFor({ state: "detached" });
    await menu("seeds");
    await p.getByRole("menuitem", { name: /^End/ }).waitFor();
  },
  async "a mode is chosen from the menu on the box, one that does things unasked only after a second yes"() {
    const p = await open("/t/paths?sample=modes");
    const heard = [];
    p.on("console", (m) => m.text().startsWith("mode ") && heard.push(JSON.parse(m.text().slice(5))));
    const mode = p.locator("[data-mode]");
    const has = () => p.evaluate(() => document.activeElement.innerText.split("\n")[0].trim());
    await mode.filter({ hasText: /^manual/ }).click();
    const rows = p.getByRole("menuitemradio");
    assert.deepEqual(await rows.locator("b").allInnerTexts(), ["Plan", "Manual", "Accept edits", "Auto"]);
    assert.equal(await p.getByRole("menuitemradio", { checked: true }).locator("b").innerText(), "Manual");
    assert.match(await has(), /^Manual/);
    await p.keyboard.press("ArrowUp");
    await p.keyboard.press("Enter");
    await mode.filter({ hasText: /^plan/ }).waitFor();
    assert.equal(await rows.count(), 0);
    assert.match(await has(), /^plan/, "the keyboard is back on the button");
    // Auto: the keyboard stands on the No, and Esc goes back to the list
    await p.keyboard.press("Enter");
    await p.keyboard.press("End");
    await p.keyboard.press("Enter");
    const second = p.getByRole("alertdialog");
    await second.getByText("Auto: edits and safe commands go ahead.").waitFor();
    assert.equal(await has(), "Not now");
    await p.keyboard.press("Escape");
    await rows.first().waitFor();
    assert.equal(heard.length, 1);
    // (a second click of the same press)
    await rows.filter({ hasText: "Auto" }).evaluate(async (row) => {
      row.click();
      for (let i = 0; i < 20 && !document.querySelector("[role=alertdialog]"); i++) await new Promise((r) => setTimeout(r, 5));
      [...document.querySelectorAll("[role=alertdialog] button")].at(-1).click();
    });
    await p.waitForTimeout(600);
    assert.equal(heard.length, 1, "no yes by a double click");
    await second.getByRole("button", { name: "Turn it on" }).click();
    await mode.filter({ hasText: /^auto/ }).waitFor();
    assert.deepEqual(heard.map((h) => [h.from, h.to, h.never_asks]), [["manual", "plan", undefined], ["plan", "auto", true]]);
    // back to a stricter one: nothing is asked
    await mode.click();
    await rows.filter({ hasText: "Manual" }).click();
    await mode.filter({ hasText: /^manual/ }).waitFor();
    assert.equal(heard.length, 3);
    await p.close();
  },
  async "Go on in the inbox opens the thread and sends it once, and to look at the thread sends nothing"() {
    const p = await open("/inbox?sample=shop");
    const row = p.locator(".in-item", { hasText: "Reprint the labels" });
    await row.getByRole("link").click();
    await p.waitForURL(/\/t\/labels/);
    await p.getByRole("button", { name: "Go on from here" }).waitFor();
    await p.waitForTimeout(400);
    assert.equal(await p.getByText("Go on from where you stopped.").count(), 0);
    await p.goBack();
    await row.getByRole("button", { name: /^Go on/ }).dblclick();
    await p.waitForURL(/\/t\/labels/);
    await p.getByText("Done: Go on from where you stopped.").waitFor();
    assert.equal(await p.getByText(/^Done: Go on/).count(), 1);
    await p.close();
  },
  async "Go on isn't sent when its thread is taken from another window later"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 860 } });
    p.setDefaultTimeout(6000);
    await p.goto(`${AT}/inbox?sample=elsewhere`);
    await p.locator(".in-item", { hasText: "Reprint the labels" }).getByRole("button", { name: /^Go on/ }).click();
    await p.getByRole("button", { name: "Use it here" }).click();
    await p.getByRole("button", { name: "Go on from here" }).waitFor();
    await p.waitForTimeout(800);
    assert.equal(await p.getByText("Go on from where you stopped.").count(), 0);
    await p.close();
  },
  async "Mark all read takes the rows that are done, by its button and by its key, and no other"() {
    for (const key of [false, true]) {
      const p = await open("/inbox?sample=shop");
      const done = p.locator(".in-section", { hasText: "Done, not looked at yet" });
      await done.locator(".in-item").first().waitFor();
      if (key) await p.keyboard.press("o");
      else await p.getByRole("button", { name: "Mark all read" }).click();
      await done.waitFor({ state: "detached" });
      assert.equal(await p.getByRole("button", { name: "Mark all read" }).count(), 0);
      await p.locator(".in-item", { hasText: "Reprint the labels" }).waitFor();
      await p.locator(".in-item", { hasText: "Which bed comes first?" }).waitFor();
      await p.close();
    }
  },
  async "looks: all of the inbox, light and dark, wide and 390, nothing cut off and buttons a finger can hit"() {
    for (const width of [1440, 390]) for (const colorScheme of ["light", "dark"]) {
      const p = await browser.newPage({ viewport: { width, height: 844 }, colorScheme });
      p.setDefaultTimeout(6000);
      await p.goto(`${AT}/inbox?sample=shop`);
      await p.getByRole("button", { name: /^Go on/ }).waitFor();
      const off = await p.locator(".main").evaluate((all) => [...all.querySelectorAll("*")].filter((e) => {
        const r = e.getBoundingClientRect();
        return !e.closest(".icon, .hidden, .me-sr, .logo, .koala, .cut") && r.width > 0 && (r.left < 0 || r.right > innerWidth || (e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1));
      }).map((e) => e.className || e.tagName));
      assert.deepEqual(off, [], `${width} ${colorScheme}`);
      if (width === 390) for (const b of await p.locator(".main button:visible").all()) assert.ok((await b.boundingBox()).height >= 44, await b.innerText());
      if (process.env.LOOKS) await p.screenshot({ path: `${process.env.LOOKS}/inboxall-${process.env.BROWSER ?? "chromium"}-${colorScheme}-${width}.png` });
      await p.close();
    }
  },
  async "a mode that isn't the chosen one is said, and a refusal stands there in the server's own words"() {
    const p = await open("/t/paths?sample=modes");
    await p.locator("[data-mode]").click();
    await p.getByRole("menuitemradio", { name: /^Accept edits/ }).click();
    await p.getByText("Accept edits: edits go ahead without asking.").waitFor();
    await p.waitForTimeout(600);
    await p.getByRole("button", { name: "Turn it on" }).click();
    await p.getByText("claude is in Auto now, not in Accept edits: edits and safe commands go ahead.").waitFor();
    await p.close();
    const no = await open("/t/window?sample=modes");
    await no.locator("[data-mode]").click();
    await no.getByRole("menuitemradio", { name: /^Plan/ }).click();
    await no.getByText("Its own screen is open in the terminal. Close it there first.", { exact: true }).waitFor();
    assert.match(await no.locator("[data-mode]").innerText(), /^build/);
    await no.close();
  },
  async "at work the modes are to be read and not to be chosen, and where the screen doesn't say it there is no menu"() {
    const p = await open("/t/till?sample=modes");
    const heard = [];
    p.on("console", (m) => m.text().startsWith("mode ") && heard.push(m.text()));
    await p.locator("[data-mode]").click();
    await p.getByText("claude is at work. Its mode can be changed once it rests.").waitFor();
    await p.getByRole("menuitemradio", { name: /^Plan/ }).click({ force: true });
    await p.waitForTimeout(300);
    assert.equal(await p.getByRole("menuitemradio").count(), 4);
    await p.keyboard.press("Escape");
    assert.equal(await p.getByRole("menu").count(), 0);
    assert.deepEqual(heard, []);
    await p.close();
    const codex = await open("/t/seeds?sample=modes");
    assert.equal(await codex.locator("[data-mode]").count(), 0);
    await codex.close();
  },
  async "looks: the modes, light and dark, wide and 390, nothing cut off and rows a finger can hit"() {
    for (const width of [1440, 390]) for (const colorScheme of ["light", "dark"]) {
      const p = await browser.newPage({ viewport: { width, height: 844 }, colorScheme });
      p.setDefaultTimeout(6000);
      await p.goto(`${AT}/t/paths?sample=modes`);
      await p.locator("[data-mode]").click();
      const look = async (name) => {
        const off = await p.locator(".onbox").evaluate((menu) => [menu, ...menu.querySelectorAll("*")].filter((e) => {
          const r = e.getBoundingClientRect();
          return !e.closest(".icon") && r.width > 0 && (r.left < 0 || r.right > innerWidth || r.top < 0 || e.scrollWidth > e.clientWidth + 1 && e.clientWidth > 0);
        }).map((e) => e.className || e.tagName));
        assert.deepEqual(off, [], `${name} ${width} ${colorScheme}`);
        if (width === 390) for (const b of await p.locator(".onbox button").all()) assert.ok((await b.boundingBox()).height >= 44, "44 px");
        if (process.env.SHOTS) await p.screenshot({ path: `${process.env.SHOTS}/${name}-${process.env.BROWSER ?? "chromium"}-${colorScheme}-${width}.png` });
      };
      await p.getByRole("menuitemradio").first().waitFor();
      await look("mode");
      await p.getByRole("menuitemradio", { name: /^Auto/ }).click();
      await p.getByRole("alertdialog").waitFor();
      await look("mode-second");
      await p.close();
    }
  },
  async "what ended early waits on the start page, and it doesn't say nothing does"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 860 } });
    await p.goto(`${AT}/?sample=early`);
    await p.getByRole("region", { name: "Waits for you" }).getByText("Reprint the labels").waitFor();
    assert.equal(await p.getByText("Nothing waits for you").count(), 0);
    await p.close();
  },
  async "the start page's box takes no keys by itself: ? opens the keys and n puts one in a box"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 860 } });
    await p.goto(`${AT}/?sample=shop`);
    await box(p).waitFor();
    await p.waitForTimeout(300);
    assert.equal(await p.evaluate(() => document.activeElement.tagName), "BODY");
    await p.keyboard.press("?");
    await p.getByRole("dialog", { name: /Keys/ }).waitFor();
    await p.keyboard.press("Escape");
    await p.getByRole("dialog").waitFor({ state: "detached" });
    await p.keyboard.press("n");
    await p.waitForFunction(() => document.activeElement.tagName === "TEXTAREA");
    await p.close();
  },
  async "on the start page the folder itself says that changes show at once"() {
    const p = await browser.newPage({ viewport: { width: 1280, height: 860 } });
    await p.goto(`${AT}/?sample=shop`);
    await p.getByLabel("Where it works").selectOption({ label: "In the folder itself" });
    await p.getByText(/^Changes show up in .+ right away\.$/).waitFor();
    await p.close();
  },
  async "opening and closing Changes beside the thread keeps the place in it"() {
    const p = await open("/t/till?sample=changes");
    // (the same element, not one drawn anew, and as far from the end as it was: at the end)
    await p.locator(".log .scroll").evaluate((e) => { window.was = e; });
    const same = () => p.evaluate(() => document.querySelector(".log .scroll") === window.was);
    await p.locator(".main .nums").first().click();
    await p.locator(".beside .ch-card").first().waitFor();
    assert.equal(await same(), true);
    await p.getByRole("link", { name: /Close/ }).click();
    await p.locator(".beside-files").waitFor({ state: "detached" });
    assert.equal(await same(), true);
    await p.close();
  },
};

const only = process.argv[2] ?? "";
const left = Object.entries(rules).filter(([name]) => name.includes(only));
// Five at a time: all at once a full computer doesn't even load the pages.
await Promise.all(Array.from({ length: 5 }, async () => {
  for (let next = left.shift(); next; next = left.shift()) {
    const [name, play] = next;
    try {
      await play();
      console.log("ok    ", name);
    } catch (e) {
      process.exitCode = 1;
      console.log("FAILED", name, "\n", e.message);
    }
  }
}));
await browser.close();
// (a rule that failed can have left a browser of its own open, which would hold this for ever)
process.exit(process.exitCode ?? 0);
