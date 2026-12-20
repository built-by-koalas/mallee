// The docs: search over every section, a copy button on each code block, and "on this page" following the reader.
const box = document.querySelector(".docs-search"), list = document.querySelector(".docs-results");
let entries;
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
box.addEventListener("input", async () => {
  entries ??= await (await fetch("/docs/search.json")).json();
  const words = box.value.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) { list.hidden = true; return; }
  // every word must appear; a word in the heading counts more than in the text
  const hits = entries
    .map((e) => {
      const t = e.title.toLowerCase(), x = e.text.toLowerCase();
      return words.every((w) => t.includes(w) || x.includes(w)) ? [words.filter((w) => t.includes(w)).length, e] : null;
    })
    .filter(Boolean).sort((a, b) => b[0] - a[0]).slice(0, 8);
  list.innerHTML = hits.length
    ? hits.map(([, e]) => `<li><a href="${e.url}"><b>${esc(e.title)}</b><small>${esc(e.page)}</small></a></li>`).join("")
    : "<li class=\"none\">Nothing matches.</li>";
  list.hidden = false;
});
box.addEventListener("keydown", (e) => {
  if (e.key === "Enter") list.querySelector("a")?.click();
  if (e.key === "Escape") { box.value = ""; list.hidden = true; box.blur(); }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "/" && document.activeElement !== box) { e.preventDefault(); box.focus(); }
});

for (const pre of document.querySelectorAll(".docs-body pre")) {
  const b = document.createElement("button");
  b.type = "button"; b.className = "copy"; b.textContent = "copy";
  b.addEventListener("click", async () => {
    await navigator.clipboard.writeText(pre.querySelector("code").textContent);
    b.textContent = "copied"; setTimeout(() => (b.textContent = "copy"), 1200);
  });
  // the button sits on a wrapper that doesn't scroll, so a long line slides under nothing
  const wrap = document.createElement("div");
  wrap.className = "pre";
  pre.replaceWith(wrap); wrap.append(pre, b);
}

const toc = [...document.querySelectorAll(".docs-toc a")];
const heads = toc.map((a) => document.getElementById(decodeURIComponent(a.hash.slice(1)))).filter(Boolean);
const mark = () => {
  let at = 0;
  heads.forEach((h, i) => { if (h.getBoundingClientRect().top < 120) at = i; });
  toc.forEach((a, i) => a.classList.toggle("on", i === at));
};
addEventListener("scroll", mark, { passive: true }); mark();
