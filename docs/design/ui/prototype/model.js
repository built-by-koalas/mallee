// What happens in the prototype, with no screen in it: the browser page and the terminal program both run this.
// Pretend agents only: nothing here starts, reads or sends anything.
const REPAIR=()=>[
 [{id:"plan",t:"Plan",k:"agent",by:"claude",text:"Reproduce {bug}. Say what causes it, what to change and what proves the fix. Don't edit files."}],
 [{id:"ok1",t:"Approve the plan",k:"you",text:"Is this the right fix?",back:"plan"}],
 [{id:"fix",t:"Fix",k:"agent",by:"claude",text:"Follow {plan}. Work in this run's worktree and add a test. Don't push."}],
 [{id:"tests",t:"Run the tests",k:"cmd",text:"npm test",back:"fix",tries:2},{id:"review",t:"Review the change",k:"agent",by:"codex",text:"Review {change} against {plan}. Record each finding on its line."}],
 [{id:"ok2",t:"Approve the change",k:"you",text:"Keep this change?",back:"fix"}]];
const APPS=[["repair","Repair","Plan, fix, test and review a bug",5],["research","Research","Collect sources and write a report",4],["brief","Brief","Turn notes into a short summary",3]];
const LINES={ // each: [kind, words]
 plan:[[["tool","Read src/search.js"],["tool","Ran search('')"],["say","Every product comes back, because every name includes the empty string."],["out","Return nothing when the query is empty, ignore case, and add a test for a blank query."]]],
 fix:[[["tool","Read src/search.js"],["diff","search.js","+1","",[[3,"","export function search(query) {"],[4,"+","  if (query === '') return [];"],[5,"","  return products.filter((p) => p.name.includes(query));"]]],["tool","Edited search.test.js"],["out","An empty query now returns nothing. I added a test for a blank query."]],
      [["tool","Read the failed test"],["say","The test searches for two spaces, and I only checked for an empty string. I'll trim first."],["diff","search.js","+3","−2",[[4,"-","  if (query === '') return [];"],[5,"-","  return products.filter((p) => p.name.includes(query));"],[4,"+","  const q = query.trim().toLowerCase();"],[5,"+","  if (!q) return [];"],[6,"+","  return products.filter((p) => p.name.toLowerCase().includes(q));"]]],["out","The query is trimmed before the check, so spaces count as empty."]]],
 tests:[[["raw","$ npm test"],["raw","✔ finds by name"],["raw","✖ an empty query finds nothing"],["raw","  expected [], got 12"],["bad","1 of 2 tests failed"]],
        [["raw","$ npm test"],["raw","✔ finds by name"],["raw","✔ an empty query finds nothing"],["out","2 tests passed"]]],
 review:[[["tool","Read the change, 2 files"],["say","Only an exactly empty query is caught."],["out","A query of spaces still matches products. The tests should show it."]],[["tool","Read the change, 2 files"],["tool","Read src/products.js"],["say","Trimming happens before the check, so blank searches are covered."],["say","Next I'm checking what happens when a product has no name."],["out","One minor suggestion: a product without a name would throw at line 6 of search.js. Every product has one today."]]]};
const S={view:"chat",dock:"Tasks",mode:"run",sel:"",draft:REPAIR(),installed:REPAIR(),past:[],ver:1,run:null,card:"",text:"",say:"",ask:"",sugg:null,menu:null,pickOpt:1,why:"",dlg:"",toast:"",to:"",open:{},about:null,D:null,notes:[{id:"product",t:"Product results",by:"claude",at:"yesterday",v:3,old:true,P:["Each result shows its name, price and whether it is in stock.","Results load twenty at a time.","Out of stock products go last."]}],models:{},built:false,ver0:0,tested:"",goal:"",talk:[{k:"me",t:"Why does searching with nothing typed show every product?"},{k:"agent",by:"claude",at:"9:36",s:"ok",plan:[],log:[["tool","Read search.js"],["out","Every product name includes the empty string, so an empty query matches all of them. It's a bug in search.js, line 4."]]}],
 todo:["Say in the README that blank searches show nothing"],frozen:false,showStep:false};
const flat=r=>r.flat(), step=(rows,id)=>flat(rows).find(s=>s.id===id), rowOf=(rows,id)=>rows.findIndex(r=>r.some(s=>s.id===id));
const st=id=>S.run?.st[id]??{s:"later",n:0,log:[]};
const N=s=>s.k==="agent"?s.by:s.k==="cmd"?"Mallee":"You";
// ------------------------------------------------------------- the pretend run
function start(goal){ S.to="";S.open={};S.run={hist:[],goal,rows:structuredClone(S.installed),st:{},on:true,over:""}; S.card="run"; S.goal=goal; for(const s of flat(S.run.rows))S.run.st[s.id]={s:"later",n:0,log:[]}; begin(0); }
function begin(i){ const R=S.run,row=R.rows[i]; if(!row){R.on=false;R.over="Finished";return;} R.min=(R.min??0)+1; const at="9:"+(37+R.min), e={ids:[],n:{},at}; R.hist.push(e);
 for(const s of row){const o=R.st[s.id]; if(o.s==="ok")continue; o.n++; e.ids.push(s.id); e.n[s.id]=o.n; o.at=0; o.s=s.k==="you"?"ask":"work"; if(s.k==="agent"){ if(o.n>1)o.log.push(["back",R.why?.[s.id]??"The change was updated. Take another look.",at]); o.log.push(["who",at]); } else if(s.k==="cmd")o.log.push(["who",at]); if(R.why)delete R.why[s.id];}
 const lead=row.find(s=>s.k==="you")??row.find(s=>s.k==="agent")??row[0]; if(S.follow!==false){S.sel=lead.id;S.term=false;} S.pickOpt=1; S.why=""; }
function back(from,to,why){ const R=S.run,i=rowOf(R.rows,to); R.rows.slice(i).flat().forEach(s=>{const o=R.st[s.id]; if(s.id!==from||s.k==="you")o.s="later"; else o.s="later"; o.was=s.id===from;});
 R.why={[to]:why}; R.loop=from; begin(i); }
function settle(){ const R=S.run; if(!R?.on)return; const i=R.rows.findIndex(r=>r.some(s=>R.st[s.id].s!=="ok")); if(i<0){begin(R.rows.length);return;}
 const row=R.rows[i]; if(row.some(s=>["work","ask","stop"].includes(R.st[s.id].s)))return;
 const bad=row.find(s=>R.st[s.id].s==="fail"); if(bad){ const o=R.st[bad.id]; if(bad.back&&o.n<=(bad.tries??1)) back(bad.id,bad.back,`${bad.t}: ${o.log.at(-1)[1]}.`); else {R.on=false;R.over="Needs you";} return; }
 begin(i); }
function tickRun(){ const R=S.run; if(!R?.on)return false; let ch=false; for(const s of flat(R.rows)){const o=R.st[s.id]; if(o.s!=="work")continue; ch=true; 
  const all=LINES[s.id]??[[["say","This is a pretend step."],["out","Done."]]], L=all[Math.min(o.n,all.length)-1]; const l=L[o.at++]; if(l)o.log.push(l); if(o.at>=L.length)o.s=L.at(-1)[0]==="bad"?"fail":"ok"; }
 settle(); return ch; }
const doing=id=>{const s=step(S.run?.rows??S.draft,id),o=st(id),l=o.log.filter(x=>!["me","back","who"].includes(x[0])).at(-1), nth=o.n>1?` · ${o.n===2?"2nd":o.n===3?"3rd":o.n+"th"} try`:"";
 if(o.s==="ask")return"Waiting on you"; if(o.s==="stop")return N(s)+" · stopped"; if(o.s==="fail")return l?.[1]; if(o.s==="ok")return s.k==="you"?"Approved":s.k==="cmd"?l?.[1]:s.by+nth+" · done";
 if(o.s==="work"){ if(s.k==="cmd")return s.text; return s.by+" · "+(!o.at?"Starting":l[0]==="tool"?l[1]:l[0]==="diff"?"Edited "+l[1]:"Thinking"); } return s.k==="cmd"?s.text:N(s)};
const seg=(id,n)=>{let c=0;return st(id).log.filter(l=>{if(l[0]==="who"){c++;return false}return c===n&&l[0]!=="back"})}, result=L=>L.filter(l=>l[0]==="out"||l[0]==="bad").at(-1)?.[1]??"";
const nth=n=>n<2?"":n===2?"2nd try":n===3?"3rd try":n+"th try";
const waiting=()=>S.run&&flat(S.run.rows).find(s=>st(s.id).s==="ask"), count=()=>1+(waiting()?1:0);
const progress=()=>{const f=flat(S.run.rows);return[f.filter(s=>st(s.id).s==="ok").length,f.length]};
// ------------------------------------------------------------- models: each thread has its own
const MODELS={claude:["opus 5.6","sonnet 5.6","haiku 5.5"],codex:["gpt-5.5","gpt-5.5 mini"]};
const modelOf=(key,by)=>{const v=S.models[key+":"+by]??flat(S.run?.rows??S.draft).find(s=>s.id===key)?.model; return MODELS[by].includes(v)?v:MODELS[by][0];};
// ------------------------------------------------------------- a design an agent makes in this thread
const FR={wide:{t:"Wide",w:960,h:600},phone:{t:"Phone",w:390,h:600}}, EL={field:"Search box",title:"Title",sub:"Text under it",button:"Clear search",link:"See all products"};
const dv=(v=S.D.show||S.D.vs.length)=>S.D.vs[v-1];
function version(by,change,what){ const D=S.D,o=D.vs.at(-1); D.vs.push({...o,frames:[...o.frames],...change,by,what,at:clock()}); D.show=0; }
const clock=()=>"9:"+(44+(S.ver0=Math.min(15,(S.ver0??0)+1)));
const HINT="I'm only pretending. In this prototype I know “design the empty results page”, “make it shorter”, “add a button” and “build it”.";
function answerTo(t,about){ const D=S.D; if(about?.on==="code")return [["tool","Read "+about.f+", line "+(about.i+1)],["out","I'm only pretending, so I changed nothing. A real agent gets the file, the line and your words."]];
 if(about?.on==="note"){ const n=S.notes.find(n=>n.id===about.id); return /short/i.test(t)?[["tool","Read "+n.t],["para",n.id,about.i,n.P[about.i].split(/[,.]/)[0]+"."],["out","That line is shorter now."]]:[["out","I'm only pretending. On a note I know “make it shorter”."]]; }
 if(/\bbuild\b/i.test(t)) return D?[["tool","Read the design, "+D.name+" v"+D.vs.length],["diff","results.js","+4","−1",[[12,"-","  return <List items={[]} />;"],[12,"+","  return <Empty title={`"+dv(D.vs.length).title+"`}"],[13,"+","    text=\"Check the spelling or try a shorter word.\""],[14,"+",D.vs.at(-1).button?"    action={clearSearch}":"    query={query}"],[15,"+","  />;"]],"built"],["tool","Ran npm test"],["out","Built it from version "+D.vs.length+" of the design. 3 tests pass. Nothing is committed."]]:[["out","There's no design to build yet. Ask me to design the empty results page."]];
 if(!D&&/design|draw|mock|empty results/i.test(t)) return [["tool","Read src/results.js"],["tool","Read the shop's colours and type"],["say","Today the page is blank when nothing matches. I'll say what happened and give a way out."],["mk","wide"],["mk","phone"],["out","Both sizes are ready. Open it, click anything on it, and tell me what to change."]];
 if(D&&/short/i.test(t)) return [["tool","Read "+D.name],["set",{title:"Nothing matches “zzz”"},"title","Shortened the title"],["out","The title is shorter in both sizes."]];
 if(D&&/button|clear|way out/i.test(t)) return [["tool","Read "+D.name],["set",{button:true},"button","Added a button"],["out","There's a Clear search button now. On the phone it fills the width."]];
 if(/readme/i.test(t)) return [["tool","Read README.md"],["diff","README.md","+1","",[[9,"+","A blank search shows nothing."]]],["out","The README says so now."]];
 return [["out",HINT]]; }
const busyTalk=()=>S.talk.find(x=>x.k==="agent"&&x.s==="work"), lastTalk=()=>S.talk.filter(x=>x.k==="agent").at(-1);
const seen_=(imgs,about)=>{const L=[...(imgs??[]).map(i=>i.name),...(about?.on==="img"?[about.t]:[])];return L.map(n=>["tool","Looked at "+n])}, PRETEND="I'm only pretending, so I can't say what the picture shows. A real agent gets the picture itself.";
function tell(t,imgs){ const a=S.about,cms=S.cm; S.about=null; S.cm=[]; S.talk.push({k:"me",t,about:a,imgs,cms:cms.length?cms:undefined}); if(a?.on==="design")S.D.pins.push({el:a.id,fr:a.fr,t,done:false}); S.talk.push({k:"agent",by:"claude",at:clock(),s:"work",log:[],plan:cms.length?[...cms.map(c=>["tool","Read "+c.f+", line "+(c.i+1)]),["out",`I'm only pretending, so I changed nothing. A real agent gets ${cms.length===1?"your comment with its file and line":"all "+cms.length+" comments with their files and lines"}, in one message.`]]:imgs?.length||a?.on==="img"?[...seen_(imgs,a),...(t&&answerTo(t,a)[0][1]!==HINT?answerTo(t,a):[["out",PRETEND]])]:answerTo(t,a)}); }
function tickTalk(){ const x=busyTalk(); if(!x)return false; const l=x.plan.shift(); if(l){
  if(l[0]==="mk"){ S.D??={name:"Empty results",vs:[{title:"We couldn't find any products matching your search",sub:"Check the spelling or try a shorter word.",button:false,frames:[],by:"claude",what:"First version",at:clock()}],show:0,pins:[]}; S.D.vs[0].frames.push(l[1]); x.design=1; x.log.push(["tool","Drew "+FR[l[1]].t]); }
  else if(l[0]==="set"){ version("claude",l[1],l[3]); S.D.vs.at(-1).changed=l[2]; S.D.pins.forEach(p=>p.done=true); x.design=S.D.vs.length; x.log.push(["tool",l[3]]); }
  else if(l[0]==="para"){ const n=S.notes.find(n=>n.id===l[1]); n.P[l[2]]=l[3]; n.v++; x.log.push(["tool","Edited "+n.t]); }
  else { if(l[5]==="built")S.built=true; x.log.push(l); } }
 if(!x.plan.length)x.s="ok"; return true; }
function tick(){ const was={w:waiting()?.id,busy:S.ag.filter(agBusy).map(a=>a.id)}; const r=tick_(); watch(was); return r||!!S.notice; }
function tick_(){ const a=tickRun(), b=tickTalk(); if(st("plan").s==="ok"&&!S.notes.some(n=>n.id==="plan"))S.notes.unshift({id:"plan",t:"Blank searches",by:"claude",at:"9:38",v:1,P:["A blank search shows nothing, and says so.","Searching ignores capital letters.","A test covers a search with only spaces."]}); land(); return tickAgents()||a||b; }
// ------------------------------------------------------------- what a person can do, from either screen
const DO={
 send(t,imgs){ t=t.trim(); if(!t&&!imgs?.length&&!(S.cm.length&&!S.to))return; if(S.sys==="offline")return "Not connected. Your words are kept."; if(S.to){DO.say(S.to,t,imgs);return} const m=/^\/repair\s+(.+)/s.exec(t); if(m){ if(S.run?.on)return "Repair is already running here."; DO.offer(m[1],imgs); return} if(t[0]==="/")return "Only /repair runs in this prototype."; if(busyTalk())return "claude is still answering. Stop it first, or wait."; tell(t,imgs); },
 offer(goal,imgs){ S.goal=goal; S.talk=S.talk.filter(x=>x.k!=="card"); S.talk.push({k:"me",t:"/repair "+goal,imgs},{k:"card"}); S.card="plan"; S.run=null; S.talk=S.talk.filter(x=>x.k!=="run"); },
 start(){ S.talk=S.talk.map(x=>x.k==="card"?{k:"run"}:x); if(!S.talk.some(x=>x.k==="run"))S.talk.push({k:"me",t:"/repair "+S.goal},{k:"run"}); S.follow=true; start(S.goal); },
 cancel(){ const i=S.talk.findIndex(x=>x.k==="card"); S.talk.splice(i-1,2); S.card=""; },
 say(id,t,imgs){ const o=st(id); o.log.push(["me",t,imgs],...seen_(imgs),["say","Understood. I'll take that into account."]); if(o.s==="stop")o.s="work"; },
 stop(id){ st(id).s="stop"; }, cont(id){ st(id).s="work"; }, stopTalk(){ const x=busyTalk(); if(x)x.s="stop"; }, contTalk(){ const x=lastTalk(); if(x?.s==="stop")x.s="work"; },
 again(me){ const R=S.run,i=rowOf(R.rows,me); R.why={[me]:"Please run this step again."}; R.rows.slice(i+1).flat().forEach(s=>R.st[s.id].s="later"); R.st[me].s="later"; R.on=true;R.over="";R.loop=undefined; R.rows[i].forEach(s=>{if(s.id!==me&&R.st[s.id].log.length)R.st[s.id].s="ok"}); begin(i); S.sel=me; },
 stopRun(){ flat(S.run.rows).forEach(s=>{const o=st(s.id);if(["work","ask"].includes(o.s))o.s="stop"});S.run.on=false;S.run.over="Stopped"; },
 answer(id,opt,why){ S.follow=true; const s=step(S.run.rows,id); if(opt===1){st(id).s="ok";settle()} else if(opt===2){ if(!why?.trim())return false; S.run.hist.at(-1).back=why.trim(); back(id,s.back,"You said: "+why.trim())} else DO.stopRun(); return true; },
};
// the pretend shell: it answers from where the work is
function shell(c){ c=c.trim(); const f=st("fix"), half=f.n===1&&f.s!=="work", good=f.s==="ok"&&f.n>1; if(!c)return"";
 if(c==="npm test")return "✔ finds by name\n"+(good?"✔ an empty query finds nothing\n2 passed":half?"✖ an empty query finds nothing\n1 of 2 failed":"1 passed")+(S.built?"\n✔ the empty page says so":"");
 if(c==="git diff --stat"||c==="git status")return f.n?" src/search.js       | 4 +++-\n test/search.test.js | 4 ++++"+(S.built?"\n src/results.js      | 5 ++++-":""):"nothing changed";
 if(c==="ls")return "package.json  README.md  src  test"; if(c==="clear"){S.sh=[];return null} return c.split(" ")[0]+": this pretend shell knows npm test, git diff --stat, ls and clear"; }
// ------------------------------------------------------------- changing an app: always a draft until it is installed
const keep=()=>S.past.push(structuredClone(S.draft)); let uid=0;
const fresh=t=>({agent:{t:"New agent step",k:"agent",by:"claude",text:"Say what this agent should do."},cmd:{t:"New command",k:"cmd",text:"npm run lint",back:"fix",tries:1},you:{t:"New decision",k:"you",text:"Go on?",back:"plan"}}[t]);
function tidy(){S.draft=S.draft.filter(r=>r.length); flat(S.draft).forEach(s=>{ if(s.k==="agent")return; const b=S.draft.slice(0,rowOf(S.draft,s.id)).flat().filter(q=>q.k==="agent"); if(!b.some(q=>q.id===s.back))s.back=b.at(-1)?.id; });}
function place(what,row,beside){ keep(); let s; if(what.id){s=step(S.draft,what.id); const r=rowOf(S.draft,what.id); if(beside===r){S.past.pop();return} const mark=beside!=null?S.draft[beside]:S.draft[row]; S.draft[r]=S.draft[r].filter(q=>q!==s); if(beside!=null)mark.push(s); else {const i=mark?S.draft.indexOf(mark):S.draft.length; S.draft.splice(i,0,[s]);}} else {s={...fresh(what.t),id:"new"+(++uid)}; if(beside!=null)S.draft[beside].push(s); else S.draft.splice(row,0,[s]);} tidy(); if(JSON.stringify(S.draft)===JSON.stringify(S.past.at(-1)))S.past.pop(); S.sel=s.id; S.menu=null; S.tested=""; return s; }
function suggest(text){ if(!/lint/i.test(text))return "The pretend agent only knows “run the linter before the tests”."; const rows=structuredClone(S.draft),i=Math.max(0,rowOf(rows,"tests")); rows.splice(i,0,[{id:"lint",t:"Lint",k:"cmd",text:"npm run lint",back:"fix",tries:2}]); S.sugg={rows,add:"lint",say:"I'd add <b>Lint</b> before the tests. If it fails, it goes back to Fix."}; S.sel=""; }
const applyIt=()=>{keep();S.draft=S.sugg.rows;S.sel=S.sugg.add;S.sugg=null}, undoIt=()=>{if(S.past.length){S.draft=S.past.pop();S.sel="";S.tested=""}}, removeIt=()=>{keep();const i=rowOf(S.draft,S.sel);S.draft[i]=S.draft[i].filter(s=>s.id!==S.sel);tidy();S.sel=""}, installIt=()=>{S.installed=structuredClone(S.draft);S.past=[];S.ver++;S.talk.push({k:"note",t:"Repair changed. New runs use version "+S.ver})};
// ------------------------------------------------------------- the sidebar: one list, drawn by the browser and by the terminal
// k: top | head | gap | fold | thread | item | quiet | low;  d: depth;  g: state
const TITLE_="Empty search returns everything";
S.lay="canvas"; S.group="project"; S.set={};
// the settings Mallee has today (src/tui.rs), with the same names; [id, name, choices, what it is now]
const DET=["folded","expanded","hidden"], ON=["on","off"], THREAD_=[["tools","Tool calls",DET],["thoughts","Thinking",DET,"hidden"],["stats","Time, tokens and cost",ON],["compact","Compact spacing",ON,"off"],["commits","Commit markers",ON],["meter","Context meter",ON]];
const SETS={Window:[["mode","Composer",["canvas","chat"]],["vim-keys","Vim keys",ON],["sidebar","Sidebar side",["left","right"]],["sidebar-open","Show sidebar on launch",ON],["width","Thread width",["80","100","120","full"],"100"],["centered","Center thread",ON],["hints","Home hints",ON,"off"],["theme","Theme",["light","dark"]],["accent","Accent",["teal","orange","yellow","green","blue","purple"]]],
 Canvas:THREAD_.map(([i,...x])=>["canvas."+i,...x]), Chat:THREAD_.map(([i,...x])=>["chat."+i,...x]), Notices:[["notices.asks","An agent asks you something",ON],["notices.failed","An agent ended early",ON],["notices.done","An agent is done",ON],["notices.out","Also outside Mallee",ON,"off"]], Questions:[["questions.confirm","Confirm before sending",ON],["questions.notes","Option details",["all","focused"],"focused"],["questions.rows","Maximum rows",["automatic","6","8","12","16"],"8"]]};
const setOf=id=>id==="mode"?S.lay:S.set[id]??(x=>x[3]??x[2][0])(Object.values(SETS).flat().find(x=>x[0]===id)), vim=()=>setOf("vim-keys")==="on";
const setTo=(id,v)=>{ if(id==="mode")S.lay=v; else S.set[id]=v; if(id==="vim-keys"&&v==="off")S.norm=false; }, setNext=(id,d=1)=>{ const L=Object.values(SETS).flat().find(x=>x[0]===id)[2]; setTo(id,L[(L.indexOf(setOf(id))+d+L.length)%L.length]); };
const setRows=(q,page)=>{ q=(q??"").trim().toLowerCase(); return q?Object.entries(SETS).flatMap(([p,L])=>L.filter(x=>(p+" "+x[1]).toLowerCase().includes(q)).map(x=>[p,...x])):SETS[page].map(x=>[page,...x]); };
const flip=()=>{S.lay=S.lay==="canvas"?"chat":"canvas";return S.lay==="canvas"?"Canvas: your next line is under the last reply.":"Chat: the box stays at the bottom."};
// where a new thread works: the same choices as in Mallee
const PLACES={project:[["shop","shop"],["notes-app","notes-app"],["koala","koala, no project"]],where:[["own","In its own copy"],["folder","In the folder itself"],["sydney","In sydney"]]};
const asks=a=>a.project==="koala"?"What should the koala see to?":`What should we do in ${a.where==="sydney"?"sydney":a.project}?`, placeSaid=a=>a.project==="koala"?"The koala looks after every project.":a.where==="own"?"Your files stay as they are until you take the changes over.":`Changes show up in ${a.where==="folder"?a.project:"sydney"} right away.`;
function newThread(){ const a=startAgent("claude"); a.where="own"; a.project=S.L==="other"?"notes-app":"shop"; return a; }
function sidebar(){ const L=sidebar_(); if(S.group==="project")return L; const T=L.filter(r=>r.k==="thread"), g=r=>r.v==="chat"&&waiting()||r.g==="ask"?0:r.g==="work"||r.v==="chat"&&S.run?.on?1:2, H=["Waiting on you","Working","Idle"];
 return [...L.filter(r=>r.k==="top"),...H.flatMap((h,i)=>{const x=T.filter(r=>g(r)===i);return x.length?[{k:"head",t:h},...x.map(r=>({...r,d:0,g:"",sub:r.v==="other"?"notes-app":"shop"}))]:[]}),{k:"gap"},{k:"quiet",d:0,i:"plus",t:"New thread",v:"new"},...L.filter(r=>r.k==="low")]; }
function sidebar_(){ if(S.sys==="none"||S.sys==="loading")return[{k:"top",i:"find",v:"find",t:"Search"},{k:"top",i:"inbox",v:"inbox",t:"Inbox"},{k:"head",t:"Projects"},{k:"quiet",d:0,i:S.sys==="none"?"plus":"none",t:S.sys==="none"?"Open a folder":"Opening…",v:""},{k:"low",i:"machines",v:"machines",t:"Machines"},{k:"low",i:"settings",v:"settings",t:"Settings"}]; const R=S.run, all=R?flat(R.rows):[], g=!R?"":waiting()?"ask":all.some(s=>st(s.id).s==="stop")||(!R.on&&R.over!=="Finished")?"fail":R.on?"work":"ok";
 return [ {k:"top",i:"find",v:"find",t:"Search"}, {k:"top",i:"inbox",v:"inbox",t:"Inbox",n:1+(waiting()?1:0)}, {k:"top",i:"koala",v:"koala",t:"koala"}, {k:"head",t:"Projects"},
  {k:"fold",d:0,t:"shop"}, {k:"fold",d:1,t:"sydney",sub:"fix-empty-search"}, {k:"thread",d:2,v:"chat",by:"claude",g:busyTalk()?"work":"",t:TITLE_},
  ...(R?[{k:"item",d:3,v:"app",i:"apps",t:"Repair",g}]:[]), ...(S.D?[{k:"item",d:3,v:"design",i:"designs",t:S.D.name,g:""}]:[]),
  ...S.ag.filter(a=>a.where!=="own").map(a=>({k:"thread",d:2,v:a.id,by:a.by,g:agBusy(a)?"work":a.talk.findLast(x=>x.k==="agent")?.s==="stop"?"fail":a.talk.length?"ok":"later",t:a.t})),
  ...S.ag.filter(a=>a.where==="own"&&a.talk.length).flatMap(a=>[{k:"fold",d:1,t:"hobart"+(a.n??""),sub:"its own copy"},{k:"thread",d:2,v:a.id,by:a.by,g:agBusy(a)?"work":"",t:a.t}]),
  {k:"quiet",d:1,i:"more",t:"1 more worktree"}, {k:"quiet",d:2,i:"plus",t:"New thread",v:"new"}, {k:"gap"},
  {k:"fold",d:0,t:"notes-app"}, {k:"fold",d:1,t:"perth",sub:"sync-drops-edits"}, {k:"thread",d:2,v:"other",by:"codex",g:"ask",t:"Sync drops the last edit"}, {k:"quiet",d:2,i:"plus",t:"New thread",v:"new"},
  {k:"low",i:"notes",v:"notes",t:"Notes"}, {k:"low",i:"apps",v:"apps",t:"Apps"}, {k:"low",i:"designs",v:"designs",t:"Designs"}, {k:"low",i:"machines",v:"machines",t:"Machines"}, {k:"low",i:"settings",v:"settings",t:"Settings"} ]; }
// ------------------------------------------------------------- terminals as tabs: a shell, or any program, in the thread's worktree
// The programs are pretend. A real tab is a real terminal, so everything typed goes to the program, except Ctrl+Q, which leaves.
S.terms=[]; const HEAD_=["import { products } from './products.js';","","export function search(query) {"], TEST_=["import test from 'node:test';","import assert from 'node:assert';","import { search } from '../src/search.js';","","test('finds by name', () => {","  assert.equal(search('Kettle').length, 1);","});"], TEST2=[...TEST_,"","test('an empty query finds nothing', () => {","  assert.deepEqual(search('  '), []);","});"];
const VER={"src/search.js":[[...HEAD_,"  return products.filter((p) => p.name.includes(query));","}"],[...HEAD_,"  if (query === '') return [];","  return products.filter((p) => p.name.includes(query));","}"],[...HEAD_,"  const q = query.trim().toLowerCase();","  if (!q) return [];","  return products.filter((p) => p.name.toLowerCase().includes(q));","}"]],"test/search.test.js":[TEST_,TEST2,TEST2]};
const DISK={"src/search.js":[...VER["src/search.js"][0]],"test/search.test.js":[...TEST_],"README.md":["# shop","","Run it with npm run dev, test it with npm test."]};
const termOf=id=>S.terms.find(t=>t.id===id), termName=t=>t.ed?"nvim "+t.ed.f.split("/").pop():t.run||"Terminal", termBusy=t=>!!t.run||!!t.ed?.dirty;
function openTerm(cmd=""){ const t={id:"term"+(++uid),rows:[],line:"",hist:[],hi:0,ed:null,run:""}; S.terms.push(t); S.view=t.id; if(cmd)runLine(t,cmd); return t; }
function closeTerm(id,sure){ const t=termOf(id); if(!t)return""; if(termBusy(t)&&!sure&&!t.sure){t.sure=true; return t.ed?t.ed.f+" isn't saved. Close again to lose the change.":t.run+" is running. Close again to stop it."} S.terms=S.terms.filter(x=>x!==t); if(S.view===id)S.view=S.L; return""; }
// another agent, in the same worktree: a thread of its own, in a tab beside this one
S.ag=[]; const agOf=id=>S.ag.find(a=>a.id===id), agBusy=a=>a.talk.find(x=>x.s==="work");
function startAgent(by){ const a={id:"agent"+(++uid),by,t:"New thread",where:"sydney",project:"shop",talk:[],open:true}; S.ag.push(a); S.view=a.id; return a; }
function askAgent(a,t,imgs){ t=t.trim(); if(!t&&!imgs?.length)return""; if(agBusy(a))return a.by+" is still answering. Stop it first, or wait."; if(!a.talk.length&&t)a.t=t.length>34?t.slice(0,33)+"…":t[0].toUpperCase()+t.slice(1); a.talk.push({k:"me",t,imgs},{k:"agent",by:a.by,at:clock(),s:"work",log:[],plan:imgs?.length?[...seen_(imgs),["out",PRETEND]]:/test/i.test(t)?[["tool","Read test/search.test.js"],["tool","Ran npm test"],["out",shell("npm test").split("\n").find(l=>/passed|failed/.test(l))+"."]]:[["tool","Read src/search.js"],["out",""+(a.where==="own"?"I work in a copy of my own, so your files stay as they are.":"I see the same files as the other agents in "+(a.where==="folder"?a.project:"sydney")+".")+" I'm only pretending, so I changed nothing. Try “run the tests”."]]}); return""; }
const stopAgent=a=>{const x=agBusy(a);if(x)x.s="stop"}, goOnAgent=a=>{const x=a.talk.findLast(x=>x.k==="agent");if(x?.s==="stop")x.s="work"};
function tickAgents(){ let any=false; for(const a of S.ag){ const x=agBusy(a); if(!x)continue; any=true; const l=x.plan.shift(); if(l)x.log.push(l); if(!x.plan.length)x.s="ok"; } return any; }
const plusItems=q=>{ q=(q??"").trim(); const A=[["claude","Another agent, in sydney","@claude"],["codex","Another agent, in sydney","@codex"],["Terminal","A shell in sydney",""],["nvim","Edit the code yourself","nvim src/search.js"],["npm run dev","From package.json","npm run dev"],["npm test","From package.json","npm test"]], F=A.filter(a=>a[0].toLowerCase().includes(q.toLowerCase())); return !q?A:F.some(a=>a[0]===q)||/^(cl|co)/.test(q)&&F.length&&!q.includes(" ")?[...F,...(F.some(a=>a[0]===q)?[]:[[q,"Run it in a new tab",q]])]:[[q,"Run it in a new tab",q],...F]; };
const openTab=c=>c[0]==="@"?startAgent(c.slice(1)):openTerm(c);
function runLine(t,c){ c=c.trim(); t.rows.push([["ok","sydney "],["d","$ "],["",c]]); if(!c)return; t.hist.push(c); t.hi=t.hist.length; const [p,...a]=c.split(/\s+/), say=(x,k="")=>String(x).split("\n").forEach(l=>t.rows.push([[k,l]]));
 if(["nvim","vim","vi"].includes(p)){ const f=a[0]??"src/search.js", L=DISK[f]; t.ed={f,L:[...(L??[""])],x:0,y:0,top:0,m:"n",c:"",pend:"",dirty:false,msg:L?`"${f}" ${L.length} lines`:`"${f}" new file`}; }
 else if(c==="npm run dev"){ say("shop is at http://localhost:3000","b"); say("Watching src. Ctrl+C stops it.","d"); t.run=c; }
 else if(p==="exit")closeTerm(t.id,true); else if(p==="clear")t.rows=[]; else if(p==="cat")say(DISK[a[0]]?.join("\n")??"cat: "+(a[0]??"")+": no such file"); else if(p==="echo")say(a.join(" ")); else if(p==="pwd")say("~/code/sydney");
 else if(["npm test","git status","git diff --stat","ls"].includes(c))say(shell(c)); else say(p+": this pretend terminal knows nvim, npm run dev, npm test, git status, ls, cat, echo, clear and exit","d"); }
const isChar=k=>[...k].length===1&&k>=" "&&k!=="\x7f";
function keyTerm(t,k){ t.sure=false; const e=t.ed; if(e)return keyEd(t,e,k); if(t.run){ if(k==="\x03"){t.rows.push([["d","^C"]]);t.run=""} return }
 if(k==="enter"){const l=t.line;t.line="";runLine(t,l)} else if(k==="back")t.line=[...t.line].slice(0,-1).join(""); else if(k==="\x15")t.line=""; else if(k==="\x03"){t.rows.push([["ok","sydney "],["d","$ "],["",t.line+"^C"]]);t.line=""} else if(k==="\x04"){if(!t.line)closeTerm(t.id,true)} else if(k==="\x0c")t.rows=[]; else if(k==="up"||k==="down"){t.hi=Math.max(0,Math.min(t.hist.length,t.hi+(k==="up"?-1:1)));t.line=t.hist[t.hi]??""} else if(k==="tab"){const w=t.line.split(" ").pop(),f=Object.keys(DISK).filter(f=>w&&f.startsWith(w)); if(f.length===1)t.line=t.line.slice(0,-w.length||undefined)+f[0]} else if(isChar(k))t.line+=k; }
function keyEd(t,e,k){ const L=e.L, len=()=>L[e.y].length, fix=()=>{e.y=Math.max(0,Math.min(L.length-1,e.y));e.x=Math.max(0,Math.min(e.m==="i"?len():Math.max(0,len()-1),e.x))}, ch=()=>{e.dirty=true;e.msg=""}; if(k==="\x03")k="esc";
 if(e.m===":"){ if(k==="esc"){e.m="n";e.c=""} else if(k==="back"){e.c=e.c.slice(0,-1)} else if(k==="enter"){ const c=e.c.trim(); e.m="n";e.c=""; const w=()=>{DISK[e.f]=[...L];e.dirty=false;e.msg=`"${e.f}" ${L.length} lines written`}; if(c==="w")w(); else if(["wq","x"].includes(c)){w();t.ed=null} else if(c==="q"){ if(e.dirty)e.msg="Not saved. :w saves, :q! leaves without saving"; else t.ed=null } else if(c==="q!")t.ed=null; else if(/^\d+$/.test(c)){e.y=+c-1;fix()} else if(c)e.msg="The pretend nvim knows :w :q :wq :q!"; } else if(isChar(k))e.c+=k; return }
 if(k==="left")e.x--; else if(k==="right")e.x++; else if(k==="up")e.y--; else if(k==="down")e.y++;
 else if(e.m==="i"){ if(k==="esc"){e.m="n";e.x--} else if(k==="enter"){const s=L[e.y],i=/^ */.exec(s)[0];L[e.y]=s.slice(0,e.x);L.splice(++e.y,0,i+s.slice(e.x));e.x=i.length;ch()} else if(k==="back"){ if(e.x){L[e.y]=L[e.y].slice(0,e.x-1)+L[e.y].slice(e.x);e.x--;ch()} else if(e.y){const s=L.splice(e.y,1)[0];e.y--;e.x=len();L[e.y]+=s;ch()} } else if(k==="tab"){L[e.y]=L[e.y].slice(0,e.x)+"  "+L[e.y].slice(e.x);e.x+=2;ch()} else if(isChar(k)){L[e.y]=L[e.y].slice(0,e.x)+k+L[e.y].slice(e.x);e.x+=k.length;ch()} }
 else { const p=e.pend;e.pend=""; if(p+k==="dd"){L.splice(e.y,1);if(!L.length)L.push("");ch()} else if(p+k==="gg")e.y=0; else if((p==="]"||p==="[")&&k==="c"){ const D=diffOf(e.f,e.L),st_=D.flatMap((d,i)=>d[0]&&!D[i-1]?.[0]?[(D.slice(i).find(x=>x[2]!=null)??d)[2]??0]:[]), y=p==="]"?st_.find(y=>y>e.y):st_.findLast(y=>y<e.y); if(y==null)e.msg="No more changes in this file"; else e.y=y; } else if(k==="]"||k==="[")e.pend=k; else if(k==="d"||k==="g")e.pend=k; else if(k==="h")e.x--; else if(k==="l")e.x++; else if(k==="k")e.y--; else if(k==="j"||k==="enter")e.y++; else if(k==="0")e.x=0; else if(k==="$")e.x=len(); else if(k==="G")e.y=L.length-1; else if(k==="x"){if(len()){L[e.y]=L[e.y].slice(0,e.x)+L[e.y].slice(e.x+1);ch()}} else if(k===":"){e.m=":";e.msg=""} else if("iaAIoO".includes(k)){ e.m="i";e.msg=""; if(k==="a")e.x++; if(k==="A")e.x=len(); if(k==="I")e.x=/^ */.exec(L[e.y])[0].length; if(k==="o"||k==="O"){L.splice(e.y+(k==="o"?1:0),0,"");if(k==="o")e.y++;e.x=0;ch()} } } fix(); }
// what is on that screen: h rows of [colour, words]; "cur" is the cursor
function viewTerm(t,h){ const e=t.ed; if(!e){ const R=[...t.rows,...(t.run?[]:[[["ok","sydney "],["d","$ "],["",t.line],["cur"," "]]])]; return R.slice(-h); }
 const n=h-2, D=e.diff?diffOf(e.f,e.L):e.L.map((l,i)=>["",l,i]), at=D.findIndex(d=>d[2]===e.y), o=[]; if(at<e.top)e.top=at; if(at>=e.top+n)e.top=at-n+1; if(e.diff&&at>0&&D[at-1][0]==="-"&&e.top===at)e.top--;
 for(const d of Array.from({length:n},(_,i)=>D[e.top+i])){ if(!d){o.push([["r","~"]]);continue} const [g,l,i]=d, k=g==="+"?"ok":g==="-"?"no":"", lead=[...(e.diff?[[k||"d",g||" "]]:[]),[i===e.y?"a":"d",(i==null?"":String(i+1)).padStart(3)+" "]]; o.push(i===e.y&&e.m!==":"?[...lead,[k,l.slice(0,e.x)],["cur",l[e.x]??" "],[k,l.slice(e.x+1)]]:[...lead,[k,l]]); }
 o.push([["b",e.f],["w",e.dirty?" [+]":""],["d","   "+(e.y+1)+","+(e.x+1)]]); o.push(e.m===":"?[["",":"+e.c],["cur"," "]]:e.m==="i"?[["b","-- INSERT --"]]:[["d",e.msg||"i types, Esc stops typing, :wq saves and quits"]]); return o; }
// ------------------------------------------------------------- pictures: S.att holds what waits above each message box
S.att={}; const attach=(box,img)=>{(S.att[box]??=[]).push({id:"pic"+(++uid),...img})}, onCanvas=(img,x,y)=>{const p={id:"pic"+(++uid),name:img.name,src:img.src,w:img.w,h:img.h,x,y,s:Math.min(1,420/img.w)};(S.D.imgs??=[]).push(p);S.about={on:"img",id:p.id,t:p.name};return p};
// ------------------------------------------------------------- focus: what fills the window. The tab says the rest.
S.focus=false; S.review=false; S.bar=false;
const FOCUS=[["Everything","Agents and whatever is open beside them"],["Prompt","Only the conversation"],["Code","Only the terminal, with a line to the agent"],["Review","nvim on what changed, file by file"]];
const focusName=()=>!S.focus?"Everything":termOf(S.view)?(S.review?"Review":"Code"):isL(S.view)?"Prompt":"Focus";
// what the files were, what the agent makes of them, and the difference
const same=(a,b)=>a.length===b.length&&a.every((l,i)=>l===b[i]);
function land(){ const f=st("fix"), v=!f.n?0:f.s==="work"?f.n-1:f.n; for(let k=1;k<=Math.min(2,v);k++)for(const n in VER)if(same(DISK[n],VER[n][k-1])&&!same(DISK[n],VER[n][k])){ DISK[n]=[...VER[n][k]]; for(const t of S.terms)if(t.ed?.f===n&&!t.ed.dirty){t.ed.L=[...DISK[n]];t.ed.y=Math.min(t.ed.y,t.ed.L.length-1);t.ed.x=0;t.ed.msg="Changed by the agent, read again"} } }
function diffOf(f,B){ const A=VER[f]?.[0]??(f==="README.md"?B:[]),n=A.length,k=B.length,T=Array.from({length:n+1},()=>Array(k+1).fill(0)); for(let i=n-1;i>=0;i--)for(let j=k-1;j>=0;j--)T[i][j]=A[i]===B[j]?T[i+1][j+1]+1:Math.max(T[i+1][j],T[i][j+1]); const o=[]; let i=0,j=0; while(i<n||j<k){ if(i<n&&j<k&&A[i]===B[j]){o.push(["",B[j],j]);i++;j++} else if(i<n&&(j>=k||T[i+1][j]>=T[i][j+1])){o.push(["-",A[i]]);i++} else {o.push(["+",B[j],j]);j++} } return o; }
const changed=()=>Object.keys(VER).filter(f=>!same(DISK[f],VER[f][0])).map(f=>{const D=diffOf(f,DISK[f]);return{f,add:D.filter(d=>d[0]==="+").length,del:D.filter(d=>d[0]==="-").length}});
function reviewFile(f){ let t=S.terms.find(t=>t.ed&&t.ed.diff); if(t?.ed.dirty&&t.ed.f!==f)return t.ed.f+" isn't saved. :w saves it."; if(!t)t=openTerm("nvim "+f); else if(t.ed.f!==f){t.ed=null;runLine(t,"nvim "+f)} t.ed.diff=true; S.view=t.id; if(!t.ed.y){const D=diffOf(f,t.ed.L);t.ed.y=D.find(d=>d[0]==="+")?.[2]??0;t.ed.msg="]c next change, [c the one before"} return""; }
function setFocus(i){ S.bar=false; S.zoom=false; if(i===0){S.focus=false;S.review=false;S.terms.forEach(t=>{if(t.ed)t.ed.diff=false});return""} if(i===3){ const C=changed(); if(!C.length)return"Nothing has changed yet. Run Repair first."; const e=reviewFile(termOf(S.view)?.ed&&C.some(x=>x.f===termOf(S.view).ed.f)&&termOf(S.view).ed.diff?termOf(S.view).ed.f:C[0].f); if(e)return e; S.focus=true;S.review=true;return""} S.review=false; S.terms.forEach(t=>{if(t.ed)t.ed.diff=false}); if(i===1){if(!isL(S.view))S.view=S.L} else if(!termOf(S.view)){ const t=S.terms.at(-1); if(t)S.view=t.id; else openTerm("nvim src/search.js"); } S.focus=true; return""; }
const nextFile=d=>{const C=changed(),i=C.findIndex(c=>c.f===termOf(S.view)?.ed?.f);return C.length?reviewFile(C[(i+d+C.length)%C.length].f):""};
// the message line under a program knows where you are in it
function aim(){ const t=termOf(S.view); if(S.focus&&t?.ed&&!t.noaim)S.about={on:"code",f:t.ed.f,i:t.ed.y,t:t.ed.f+", line "+(t.ed.y+1)}; else if(S.about?.on==="code")S.about=null; }
const lastHere=()=>{const i=S.talk.findLastIndex(x=>x.k==="me"&&x.about?.on==="code");return i<0?null:S.talk[i+1]};

// ------------------------------------------------------------- two sides: agents on the left, everything else on the right
// S.view is where the person is. S.L and S.R are what each side shows; the right side and the sidebar can be closed.
S.L="chat"; S.R=""; S.tabsR=[]; S.right=false; S.nav=true; S.steps=[]; S.peek="";
const stepIn=v=>v?.startsWith("s:")?v.slice(2):"", isL=v=>v==="chat"||v==="setup"||!!stepIn(v)||!!agOf(v);
const hasR=v=>v.startsWith("d:")||["new","app","apps","inbox"].includes(v)||(v==="design"&&!!S.D)||(v==="note"&&!!S.note)||!!termOf(v);
// Each side can be split in two. S.P[side] is the pane that isn't in use there: its tabs, the one it shows, where it stands.
S.P={L:null,R:null}; S.was={L:"chat",R:""}; S.last={L:"",R:""}; S.zoom=false; S.norm=false; S.side=false; S.lead="";
const anyR=v=>S.tabsR.includes(v)||!!S.P.R?.tabs.includes(v);
const hasL=v=>v==="chat"||(v==="setup"&&S.mode==="edit"&&anyR("app"))||S.steps.includes(stepIn(v))||!!agOf(v)?.open;
const allL=()=>["chat",...S.steps.map(id=>"s:"+id),...(S.mode==="edit"&&anyR("app")?["setup"]:[]),...S.ag.filter(a=>a.open).map(a=>a.id)];
const tabsOf=s=>s==="R"?S.tabsR:allL().filter(v=>!S.P.L?.tabs.includes(v));
const ordered=s=>{const o=S.P[s];return !o?tabsOf(s):o.first?[...o.tabs,...tabsOf(s)]:[...tabsOf(s),...o.tabs]};
function swap(s){ const o=S.P[s],t=[...tabsOf(s)],c=t.includes(S[s])?S[s]:t.includes(S.was[s])?S.was[s]:t.at(-1); S.P[s]={tabs:t,cur:c,dir:o.dir,first:!o.first}; S[s]=o.cur; if(s==="R")S.tabsR=o.tabs; }
function adopt(s){ const o=S.P[s]; S.P[s]=null; S[s]=o.cur; if(s==="R")S.tabsR=o.tabs; }
function sync(){ if(S.stepsOf!==S.run){S.steps=[];S.peek="";S.stepsOf=S.run}
 for(const s of ["L","R"]){ const o=S.P[s]; if(!o)continue; o.tabs=o.tabs.filter(s==="L"?hasL:hasR); if(!o.tabs.length){S.P[s]=null;continue} if(!o.tabs.includes(o.cur))o.cur=o.tabs.at(-1);
  const v=isL(S.view)===(s==="L")?S.view:S[s]; if(o.tabs.includes(v)){swap(s);S[s]=v;if(!S.P[s].tabs.length){S.P[s]=null;continue}} if(!tabsOf(s).length&&!(s==="R"&&!isL(S.view)))adopt(s); }
 for(const t of S.terms)if(t.id!==S.view&&!anyR(t.id))S.tabsR.push(t.id);
 if(!isL(S.view)){ if(!hasR(S.view))S.view=S.L; else { if(!S.tabsR.includes(S.view)){const i=S.tabsR.indexOf("new");i<0?S.tabsR.push(S.view):S.tabsR[i]=S.view} S.R=S.view;S.right=true } }
 S.tabsR=S.tabsR.filter(hasR); if(isL(S.view))S.L=S.view; if(!tabsOf("L").includes(S.L))S.L=tabsOf("L")[0]; if(isL(S.view))S.view=S.L;
 if(!S.tabsR.length&&S.P.R)adopt("R"); if(!S.tabsR.includes(S.R))S.R=S.tabsR.at(-1)??""; if(!S.R)S.right=false; for(const x of ["L","R"])if(S.was[x]!==S[x]){S.last[x]=S.was[x];S.was[x]=S[x]} }
const here=()=>isL(S.view)?"L":"R";
// split the pane in use: its tab moves into the new one. Split again, and the tab goes to the pane that is already there.
function split(dir){ sync(); const s=here(),o=S.P[s],c=S[s],t=tabsOf(s),i=t.indexOf(c),rest=t.filter(v=>v!==c); S.zoom=false;
 if(o){ o.dir=dir; if(!rest.length)return""; if(s==="R")S.tabsR=rest; o.tabs.push(c); S[s]=S.was[s]=rest[Math.max(0,i-1)]; S.view=c; sync(); return""; }
 if(!rest.length&&s==="L")return"Open another agent first, then split."; if(!rest.length&&c==="new")return"Open something first, then split.";
 if(!rest.length){ S.P.R={tabs:[c],cur:c,dir,first:true}; S.tabsR=["new"]; S.R=S.view="new"; return""; }
 S.P[s]={tabs:rest,cur:rest.includes(S.last[s])?S.last[s]:rest[Math.max(0,i-1)],dir,first:true}; if(s==="R")S.tabsR=[c]; return""; }
// jump to the pane in that direction; left of everything is the sidebar
function go(d){ sync(); const s=here(),o=S.P[s]; S.zoom=false; if(S.side){ if(d==="l")S.side=false; return }
 if(o&&(o.dir==="right")===(d==="h"||d==="l")&&o.first===(d==="h"||d==="k")){ S.was[s]=S[s]; swap(s); S.view=S[s]; return }
 if(d==="h"&&s==="R"){ if(S.P.L?.dir==="right"&&!S.P.L.first)swap("L"); S.view=S.L } else if(d==="h"){S.nav=true;S.side=true}
 else if(d==="l"&&s==="L"&&S.right){ if(S.P.R?.dir==="right"&&S.P.R.first)swap("R"); S.view=S.R } }
function nextPane(){ sync(); S.zoom=false; const L=[]; for(const s of S.right?["L","R"]:["L"]){const o=S.P[s];o?(o.first?L.push(o.cur,S[s]):L.push(S[s],o.cur)):L.push(S[s])} S.view=L[(L.indexOf(S.view)+1)%L.length]; }
function tabGo(d){ sync(); const t=tabsOf(here()); S.view=t[(t.indexOf(S.view)+d+t.length)%t.length]; }
// the two menus: Space (or Ctrl+Z) for everything, Ctrl+Q for tabs and panes. The letters are the ones Mallee has today.
const LEAD={
 space:[["Go to",[["x","Inbox"],["v","Review"],["l","Threads by state"],["p","Threads by project"],["w","Worktrees"],["j","Jobs, servers"],["g","Agents, memory"]]],
  ["Show",[["b","Sidebar"],["i","Right side"],["z","Zoom this pane"],["F","Focus on"],["t","Tool calls"],["h","Thinking"],["%","Usage"],["u","Popups"]]],
  ["Agent",[["a","Model"],["/","Commands"],["$","Shell"],["o","Its terminal"],["q","Queue"],["d","Old draft"],["n","New worktree"],["s","Branch stack"]]],
  ["More",[["␣","Find anything"],["⏎","Open the notice"],["e","Go to the sidebar"],["f","This worktree"],[",","Settings"],["?","All keys"]]]],
 q:[["Go to",[["h j k l","Pane that way"],["o","Next pane"],["n p","Next, previous"],["a","The notice"],["1–9","Tab by number"],[";","Last tab"],["e","Sidebar"]]],
  ["Panes",[["|","Split beside"],["-","Split below"],["z","Zoom"],["F","Focus on"],["b","Sidebar on, off"]]],
  ["Tabs",[["c","New tab"],["X","Close tab"],["T","Shell"],[":","Find"]]]],
 keys:[["Move",[["h j k l","Left, down, up, right"],["gg G","First, last"],["⌃D ⌃U","Further down, up"],["gt gT","Next, previous tab"]]],
  ["Do",[["Enter","Open"],["i","Write"],["Esc","Stop writing"],["1 2 3","Answer"],["q","Close tab"],["/","Find"]]],
  ["Menus",[["Space","Everything"],["⌃Z","The same, while writing"],["⌃Q","Tabs and panes"],["?","These keys"]]]]};
// runs a menu's key. What only the screen can do comes back as a word.
function leadDo(m,k,single){ k={"%":m==="q"?"|":"%",'"':"-"," ":"␣"}[k]??k; const op=o=>({op:o}), v=x=>{S.view=x;return{}};
 if(k==="b"){S.nav=!S.nav;S.zoom=false;return{}} if(k==="z"){S.zoom=!S.zoom;S.focus=false;S.review=false;return{}} if(k==="e"){S.nav=true;S.side=true;S.zoom=false;return{}} if(m==="q"&&k==="a")return openNotice()?{}:{say:"No notice to open."}; if(k==="?")return op("keys"); if(k===":")return op("find"); if(m==="space"&&k===",")return op("settings"); if(m==="space"&&(k==="l"||k==="p")){S.group=k==="l"?"state":"project";S.nav=true;return{say:k==="l"?"Threads, by what needs you.":"Threads, by project."}} if(k==="F")return op("focus");
 if(m==="q"){ if("hjkl".includes(k)&&k){go(k);return{}} if(k==="o"){nextPane();return{}} if(k==="n"||k==="p"){tabGo(k==="n"?1:-1);return{}} if(/^[1-9]$/.test(k)){const t=(sync(),tabsOf(here()))[k-1];return t?v(t):{say:"There's no tab "+k+"."}}
  if(k===";"){sync();const x=S.last[isL(S.view)?"L":"R"];return x&&tabsOf(here()).includes(x)?v(x):{say:"There's no last tab yet."}}
  if(k==="|"||k==="-")return{say:split(k==="|"?"right":"below"),split:true}; if(k==="c")return isL(S.view)?op("plus"):v("new"); if(k==="X")return S.view==="chat"?{say:"The conversation stays open."}:{say:shut(S.view)}; if(k==="T")return op("shell"); if(k==="^q")return op("literal"); return{say:"Nothing on "+k+". Ctrl+Q then ? lists the keys."}; }
 if(k==="i"){S.zoom=false;pane(single);return{}} if(k==="x")return v("inbox"); if(k==="v")return v("d:Changes"); if(k==="%")return v("d:Usage"); if(k==="u")return op("pops"); if(k==="enter"||k==="Enter")return openNotice()?{}:{say:"No notice to open."}; if(k==="a"||k==="m")return op("model"); if(k==="$")return op("shell"); if(k==="␣")return op("find"); if(k==="/")return op("slash");
 const x=LEAD.space.flatMap(g=>g[1]).find(x=>x[0]===k); return{say:x?x[1]+" is in Mallee, not in this prototype.":"Nothing on "+k+". Space then ? lists the keys."}; }
// open or close the right side; where only one side fits, go there instead
function pane(single){ sync(); if(S.right&&!(single&&isL(S.view))){S.right=false;S.view=S.L} else S.view=S.R||"new"; }
// a step opens as its agent's tab. One that was only looked at gives its tab to the next.
function openStep(id,go=true){ sync(); if(!S.run||!step(S.run.rows,id))return; if(!S.steps.includes(id)){const i=S.steps.indexOf(S.peek);i<0?S.steps.push(id):S.steps[i]=id;S.peek=id} S.sel=id;S.follow=false;S.term=false;S.pickOpt=1;S.why=""; if(go||isL(S.view))S.view="s:"+id; else S.L="s:"+id; }
function shut(id){ sync(); if(id==="chat")return"The conversation stays open."; if(id==="setup"){S.mode="run";S.view="app";S.L="chat";return""}
 if(isL(id)){ const s=stepIn(id); if(s)S.steps=S.steps.filter(x=>x!==s); else agOf(id).open=false; if(S.L===id)S.L="chat"; if(S.view===id)S.view=S.L; return"" }
 const i=S.tabsR.indexOf(id), here=S.view===id; if(S.P.R?.tabs.includes(id)){S.view=id;sync();return shut(id)} if(termOf(id)){const e=closeTerm(id);if(e)return e} S.tabsR=S.tabsR.filter(x=>x!==id); const n=S.tabsR[Math.min(i,S.tabsR.length-1)]; if(S.R===id)S.R=n??""; if(here)S.view=n??S.L; if(!n){ if(S.P.R){adopt("R");if(here)S.view=S.R} else S.right=false } return""; }
// what a new tab on the right offers: [icon, name, what it is, where it goes]; "$…" is a command
function rightItems(q){ q=(q??"").trim(); const C=changed(), n=S.todo.length+(waiting()?1:0), O=[["term","Terminal","A shell in sydney","$"],["diff","Changes",(C.length?C.length+" files":"None yet")+(findings().length?", 1 finding":""),"d:Changes"],["tasks","Tasks",waiting()?"One waits on you":n?n+" to do":"","d:Tasks"],["notes","Docs","Notes and designs","d:Docs"],["files","Files","shop","d:Files"]],
  T=[...(S.run?[["apps","Repair","The run, as a graph","app"]]:[]),...(S.D?[["designs",S.D.name,"Design","design"]]:[]),...S.notes.filter(n=>!n.old).map(n=>["notes",n.t,"Note","note:"+n.id]),...C.map(c=>["term",c.f,"Open in nvim","$nvim "+c.f]),["term","npm run dev","From package.json","$npm run dev"]];
 const f=L=>L.filter(x=>x[1].toLowerCase().includes(q.toLowerCase())), run=q&&![...O,...T].some(x=>x[1].toLowerCase()===q.toLowerCase())?[["term",q,"Run it in a terminal","$"+q]]:[]; return{open:f(O),more:[...f(T),...run]}; }
function goR(v){ if(v[0]==="$")return openTerm(v.slice(1)); if(v.startsWith("note:")){S.note=v.slice(5);S.view="note"} else S.view=v; if(v==="app")S.mode="run"; S.about=null; }
// ------------------------------------------------------------- comments on lines: kept beside the line, sent together with the next message
S.cm=[]; S.cmAt=null; S.cmT=""; S.solved=false; S.notice=null; S.prog=null; S.sys="";
const findings=()=>st("review").s==="ok"&&!S.solved&&changed().some(c=>c.f==="src/search.js")?[{id:"f1",by:"codex",f:"src/search.js",i:5,t:"A product without a name would throw here. Every product has one today."}]:[];
const lineOf=c=>c.f.split("/").pop()+", line "+(c.i+1), cmSaid=(n=S.cm.length)=>n+(n===1?" comment":" comments");
function addCm(){ const t=S.cmT.trim(),a=S.cmAt; if(!a||!t)return; const o=S.cm.find(c=>c.f===a.f&&c.i===a.i&&!c.by); if(o)o.t=t; else S.cm.push({id:"c"+(++uid),f:a.f,i:a.i,t}); S.cmAt=null; S.cmT=""; }
const openCm=(f,i)=>{ if(S.cmAt?.f!==f||S.cmAt?.i!==i)S.cmT=S.cm.find(c=>c.f===f&&c.i===i&&!c.by)?.t??(S.aside?.f===f&&S.aside?.i===i?S.aside.t:""); S.cmAt={f,i}; }, dropCm=id=>{S.cm=S.cm.filter(c=>c.id!==id)}, fixIt=f=>{ if(!S.cm.some(c=>c.of===f.id))S.cm.push({id:"c"+(++uid),of:f.id,by:f.by,f:f.f,i:f.i,t:f.t}) };
// ------------------------------------------------------------- how much is used: the makers' limits, and what this thread took. Made-up numbers.
const USE={claude:{plan:"Max",lim:[["5 hours",34,"resets 14:10"],["Week",61,"resets Mon 09:00"]],here:["48k","3k","$0.42"]},codex:{plan:"Plus",lim:[["5 hours",12,"resets 13:00"],["Week",84,"resets Thu 08:00"]],here:["21k","1k","$0.11"]}};
const USED={agent:[["claude","1.9M","64k","$21.40"],["codex","640k","18k","$4.85"]],project:[["shop","1.6M","52k","$17.90"],["notes-app","940k","30k","$8.35"]],model:[["opus 5.6","1.7M","58k","$20.10"],["gpt-5.5","640k","18k","$4.85"],["haiku 5.5","200k","6k","$1.30"]],day:[["Today","410k","14k","$4.30"],["Yesterday","880k","27k","$9.15"]],thread:[["Empty search returns everything","69k","4k","$0.53"],["Sync drops the last edit","310k","9k","$3.20"]]};
S.uby="agent"; S.udays=30; const full=by=>USE[by]?.lim.filter(l=>l[1]>=80).sort((a,b)=>b[1]-a[1])[0];
// ------------------------------------------------------------- notices: one line in the corner, about a thread you aren't looking at
const NOTE={asks:["◆","asks you something"],failed:["✕","ended before it was done"],done:["✓","is done"]}, SAYS={asks:"on",failed:"on",done:"on"};
function notice(k,who,t,go){ if(setOf("notices."+k)==="off")return; S.notice={k,who,t,go,n:(S.notice?.n??0)+1,at:Date.now()}; }
const openNotice=()=>{ const n=S.notice; if(!n)return false; S.notice=null; if(S.prog)S.prog.hid=true; if(agOf(n.go))agOf(n.go).open=true; S.view=n.n>1?"inbox":n.go; return true; };
function watch(was){ for(const a of S.ag)if(was.busy.includes(a.id)&&!agBusy(a)&&S.L!==a.id)notice("done",a.by,a.t,a.id); const w=waiting(); if(w&&was.w!==w.id&&S.L!=="chat"&&stepIn(S.L)!==w.id)notice("asks","Repair",w.text,"chat"); if(S.notice&&Date.now()-S.notice.at>8000&&!S.held)S.notice=null; }
// what installing would change, and what the app could then do
function askInstall(){ const was=flat(S.installed),now=flat(S.draft),add=now.filter(s=>!step(S.installed,s.id)),gone=was.filter(s=>!step(S.draft,s.id)),ch=now.filter(s=>{const o=step(S.installed,s.id);return o&&JSON.stringify(o)!==JSON.stringify(s)}); return{add,gone,ch,cmds:now.filter(s=>s.k==="cmd").map(s=>s.text),ag:[...new Set(now.filter(s=>s.k==="agent").map(s=>s.by))]}; }
// ------------------------------------------------------------- popups: a program in a window of its own, over everything
const PROGS=[["type","Typing game","Built in"],["lazygit","Git, in a window","This project"]], WORDS="a blank search shows nothing and says so";
function openProg(n){ if(S.prog&&(S.prog.name===n||!n)){S.prog.hid=false;return} S.prog={id:"prog",name:n,rows:[],line:"",hist:[],hi:0,ed:null,run:"",g:0,miss:0}; }
function progRows(n){ const p=S.prog; return p.name==="type"?[[],[["b","Type this line"]],[],[["ok",WORDS.slice(0,p.g)],["cur",WORDS[p.g]??" "],["d",WORDS.slice(p.g+1)]],[],[["d",p.g>=WORDS.length?`Done, ${p.miss} missed. Enter starts again, Esc closes.`:`${p.miss} missed. Esc closes.`]]]:[[["b","Files"],["d","            Diff"]],[["ok"," M src/search.js"],["d","   + const q = query.trim().toLowerCase();"]],[["ok"," M test/search.test.js"]],[],[["d","This lazygit is pretend. q closes it."]]]; }
function keyProg(k){ const p=S.prog; if(p.name==="type"){ if(k==="esc"||k==="\x03")S.prog=null; else if(p.g>=WORDS.length){if(k==="enter"){p.g=0;p.miss=0}} else if([...k].length===1){if(k===WORDS[p.g])p.g++;else p.miss++} } else if(k==="q"||k==="\x03")S.prog=null; }
const MACH=[["This Mac","shop, notes-app","2 threads","ok"],["box","shop","No answer since 9:12","off"]];
// a change that matters to the conversation is noted where it happened
function pickModel(key,by,v){ const was=modelOf(key,by), T=key==="chat"?S.talk:agOf(key)?.talk; if(was===v)return; S.models[key+":"+by]=v; if(!T?.length)return; const l=T.at(-1), from=l.m?l.from:was; if(l.m)T.pop(); if(from!==v)T.push({k:"note",m:true,from,t:`Model changed from ${from} to ${v}`}); }
// a time is worth saying only after a gap
const timed=T=>{ let p=-99; return new Set(T.filter(x=>{ const a=["run","card"].includes(x.k)?"9:38":x.at; if(!a)return false; const [h,m]=a.split(":"),n=h*60+ +m; if(n-p<5)return false; p=n; return true; })); };
