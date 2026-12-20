// mllee.dev: a conversation with koala. Each answer is an <article class="turn"> in the page;
// asking shows it at the end of the conversation, streamed in the way an agent answers.
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const wait = ms => new Promise(r => setTimeout(r, still ? 0 : ms));

const convo = $("[data-convo]"), input = $("[data-input]");
const turns = $$(".turn", convo);
const byQ = new Map(turns.map(t => [t.dataset.answer, t]));
const asked = [];

// The tree grows from its root, pixel by pixel; koala and the lit nodes come last.
async function grow(box) {
  const svg = await (await fetch(box.querySelector("img").src)).text();
  box.innerHTML = svg;
  const rects = $$("rect", box);
  const maxY = Math.max(...rects.map(r => +r.getAttribute("y")));
  for (const r of rects) {
    const [cr, cg, cb] = r.getAttribute("fill").match(/\w\w/g).map(h => parseInt(h, 16));
    const late = Math.max(cr, cg, cb) - Math.min(cr, cg, cb) < 45;   // greys, cream, white: koala and lights
    const y = +r.getAttribute("y");
    const d = late ? 1.5 + Math.random() * 0.5 : ((maxY - y) / maxY) * 1.3 + Math.random() * 0.15;
    r.style.setProperty("--d", `${d.toFixed(2)}s`);
  }
  box.setAttribute("role", "img");
  box.setAttribute("aria-label", "A pixel mallee tree growing, with a koala in it");
}

async function answer(turn) {
  if (turn.classList.contains("shown")) { turn.scrollIntoView({ block: "start" }); mark(turn); return; }
  convo.append(turn);
  turn.classList.add("shown");
  const parts = [...$(".koala", turn).children].slice(1);
  parts.forEach(p => p.classList.add("reveal"));
  const think = Object.assign(document.createElement("p"), { className: "thinking", textContent: "⠋ thinking" });
  $(".koala", turn).append(think);
  asked.push(turn);
  drawThreads(); drawSuggest(); mark(turn);
  turn.scrollIntoView({ block: "start" });
  await wait(450);
  think.remove();
  for (const p of parts) {
    if (p.matches("[data-grow]")) grow(p);
    p.classList.add("in");
    await wait(110);
  }
}

// Sidebar threads: every question asked, in order.
function drawThreads() {
  $("[data-threads]").replaceChildren(...asked.map(t => {
    const b = document.createElement("button");
    b.textContent = t.dataset.answer;
    b.onclick = () => answer(t);
    const li = document.createElement("li"); li.append(b); return li;
  }));
}
function mark(turn) {
  const i = asked.indexOf(turn);
  $$("[data-threads] button").forEach((b, j) => b.setAttribute("aria-current", String(i === j)));
}

// Suggestions: what has not been asked yet.
function drawSuggest() {
  $("[data-suggest]").replaceChildren(...turns.filter(t => !asked.includes(t)).map(t => {
    const b = Object.assign(document.createElement("button"), { type: "button", textContent: t.dataset.answer });
    b.onclick = () => answer(t);
    return b;
  }));
}

// Free text: the answer whose keywords match best, else say what koala knows.
const ROUTES = { "/docs": "/docs/", "/guide": "/docs/", "/changelog": "/changelog/", "/github": "https://github.com/built-by-koalas/mallee", "/releases": "https://github.com/built-by-koalas/mallee/releases" };
function ask(text) {
  const q = text.trim();
  if (!q) return;
  if (q.startsWith("/")) {
    if (q === "/koala") return location.reload();
    if (ROUTES[q]) return (location.href = ROUTES[q]);
  }
  const words = q.toLowerCase().match(/[a-z]+/g) || [];
  let best, score = 0;
  for (const t of turns) {
    const keys = t.dataset.keys.split(" ");
    const s = words.filter(w => keys.includes(w)).length;
    if (s > score) [best, score] = [t, s];
  }
  if (best) return answer(best);
  const t = document.createElement("article");
  t.className = "turn shown";
  t.innerHTML = `<div class="you"><span class="av">›</span><span class="who acc">You</span><p></p></div>
    <div class="koala"><div class="who"><img src="assets/mallee-mark.svg" alt="" class="av-k"> koala</div>
    <p>Here I only know about mallee. Try one of the questions below, or <a href="/docs/">the docs</a>.</p></div>`;
  $(".you p", t).textContent = q;
  convo.append(t);
  t.scrollIntoView({ block: "start" });
}
$("[data-prompt]").addEventListener("submit", e => { e.preventDefault(); ask(input.value); input.value = ""; });
$$("[data-ask]").forEach(b => b.addEventListener("click", () => ask(b.dataset.ask)));

// Copy, and the screenshot tabs.
document.addEventListener("click", async e => {
  const copy = e.target.closest("[data-copy]");
  if (copy) {
    await navigator.clipboard.writeText($("#" + copy.dataset.copy).textContent);
    copy.textContent = "copied"; setTimeout(() => (copy.textContent = "copy"), 1400);
  }
  const shot = e.target.closest("[data-shot]");
  if (shot) showShot(shot);
});
function showShot(b) {
  const fig = b.closest("figure"), img = $("[data-shot-out]", fig);
  $$("[data-shot]", fig).forEach(x => x.setAttribute("aria-selected", String(x === b)));
  img.src = `/assets/screens/${b.dataset.shot}.png`; img.alt = b.dataset.alt;
}
$$("figure.shots").forEach(f => showShot($("[data-shot]", f)));

// ⌃K: commands and questions in one list, as in the app.
const dlg = $("dialog.find"), fin = $("input", dlg), list = $("ul", dlg);
const COMMANDS = () => [
  ...turns.map(t => [t.dataset.answer, "", () => answer(t)]),
  ["Docs", "F1", () => (location.href = "/docs/")],
  ["Changelog", "/changelog", () => (location.href = "/changelog/")],
  ["Releases", "/releases", () => (location.href = ROUTES["/releases"])],
  ["GitHub", "/github", () => (location.href = ROUTES["/github"])],
  ["Hide or show the sidebar", "^Q B", () => document.documentElement.classList.toggle("side-off")],
  ["Back to koala", "/koala", () => location.reload()],
];
let hits = [], at = 0;
function drawFind() {
  const q = fin.value.toLowerCase();
  hits = COMMANDS().filter(([t]) => t.toLowerCase().includes(q));
  at = Math.min(at, Math.max(hits.length - 1, 0));
  list.innerHTML = "";
  hits.forEach(([t, k], i) => {
    const li = document.createElement("li");
    li.setAttribute("role", "option"); li.setAttribute("aria-selected", String(i === at));
    li.textContent = t;
    const s = document.createElement("span"); s.textContent = k; li.append(s);
    li.onclick = () => run(i);
    list.append(li);
  });
  $("[data-matches]", dlg).textContent = `· ${hits.length} matches`;
}
function run(i) { const h = hits[i]; if (!h) return; dlg.close(); h[2](); }
function openFind() { fin.value = ""; at = 0; drawFind(); dlg.showModal(); fin.focus(); }
$$("[data-find]").forEach(b => b.addEventListener("click", openFind));
fin.addEventListener("input", () => { at = 0; drawFind(); });
fin.addEventListener("keydown", e => {
  if (e.key === "ArrowDown") { at = Math.min(at + 1, hits.length - 1); drawFind(); e.preventDefault(); }
  if (e.key === "ArrowUp") { at = Math.max(at - 1, 0); drawFind(); e.preventDefault(); }
  if (e.key === "Enter") { e.preventDefault(); hits.length ? run(at) : (dlg.close(), ask(fin.value)); }
});

// Keys: ⌃K finds, / types, F1 opens the docs, ⌃Q then B hides the sidebar.
let leader = false;
document.addEventListener("keydown", e => {
  const typing = document.activeElement === input || document.activeElement === fin;
  if (e.ctrlKey && e.key.toLowerCase() === "k") { e.preventDefault(); openFind(); return; }
  if (e.ctrlKey && e.key.toLowerCase() === "q") { e.preventDefault(); leader = true; return; }
  if (leader) { leader = false; if (e.key.toLowerCase() === "b") { e.preventDefault(); document.documentElement.classList.toggle("side-off"); } return; }
  if (e.key === "F1") { e.preventDefault(); location.href = "/docs/"; return; }
  if (e.key === "Escape" && document.activeElement === input) { input.blur(); return; }
  if (!typing && e.key === "/" ) { e.preventDefault(); input.focus(); }
});

answer(byQ.get("what is mallee?"));
