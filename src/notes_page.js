const params = new URLSearchParams(location.search);
// out of the address and the history at once, as on the designs page. Kept for the tab, so a reload still works
const KEY = params.get('k') || sessionStorage.getItem('mallee-key') || '';
sessionStorage.setItem('mallee-key', KEY);
params.delete('k');
history.replaceState(null, '', location.pathname + (params.size ? `?${params}` : ''));
const api = async (path, body) => {
  const r = await fetch(path, body ? { method: 'POST', headers: { 'X-Mallee-Key': KEY, 'Content-Type': 'application/json' }, body: JSON.stringify(body) } : { headers: { 'X-Mallee-Key': KEY } });
  const j = await r.json().catch(() => ({ error: 'no answer' }));
  if (!r.ok) { const e = new Error(j.error || r.statusText); e.status = r.status; throw e; }
  return j;
};
const $ = s => document.querySelector(s);
const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const ago = at => { const s = Math.max(0, Date.now() / 1000 - at); return s < 60 ? 'just now' : s < 3600 ? `${Math.floor(s / 60)}m ago` : s < 86400 ? `${Math.floor(s / 3600)}h ago` : `${Math.floor(s / 86400)}d ago`; };
const toast = t => { const d = document.createElement('div'); d.className = 'toast'; d.textContent = t; document.body.appendChild(d); setTimeout(() => d.remove(), 2200); };

// ---- markdown, drawn (what notes use: headings, lists and tasks, tables, code, quotes, links) ----
function inline(t) {
  return esc(t)
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, '$1<em>$2</em>')
    .replace(/\[([^\]]+)\]\((https?:[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>');
}
function md(src) {
  const lines = src.replace(/\r/g, '').split('\n');
  let out = '', i = 0, task = 0;
  const cells = l => l.trim().replace(/^\||\|$/g, '').split('|').map(c => c.trim());
  while (i < lines.length) {
    const l = lines[i];
    if (/^```/.test(l)) { let code = []; i++; while (i < lines.length && !/^```/.test(lines[i])) code.push(lines[i++]); i++; out += `<pre><code>${esc(code.join('\n'))}</code></pre>`; continue; }
    const h = l.match(/^(#{1,3})\s+(.*)/);
    if (h) { out += `<h${h[1].length}>${inline(h[2])}</h${h[1].length}>`; i++; continue; }
    if (/^\s*([-*_])\s*\1\s*\1\s*$/.test(l)) { out += '<hr>'; i++; continue; }
    if (/^\s*\|/.test(l) && i + 1 < lines.length && /^\s*\|?\s*:?-{2,}/.test(lines[i + 1])) {
      const head = cells(l); i += 2; let rows = '';
      while (i < lines.length && /^\s*\|/.test(lines[i])) rows += '<tr>' + cells(lines[i++]).map(c => `<td>${inline(c)}</td>`).join('') + '</tr>';
      out += `<table><thead><tr>${head.map(c => `<th>${inline(c)}</th>`).join('')}</tr></thead><tbody>${rows}</tbody></table>`; continue;
    }
    if (/^\s*([-*+]|\d+\.)\s/.test(l)) {
      const tag = /^\s*\d+\./.test(l) ? 'ol' : 'ul'; out += `<${tag}>`;
      while (i < lines.length && /^\s*([-*+]|\d+\.)\s/.test(lines[i])) {
        const item = lines[i].replace(/^\s*([-*+]|\d+\.)\s/, ''), t = item.match(/^\[([ xX])\]\s(.*)/);
        if (t) { const done = t[1] !== ' '; out += `<li class="task${done ? ' done' : ''}"><input type="checkbox" data-task="${task++}"${done ? ' checked' : ''}><span>${inline(t[2])}</span></li>`; }
        else out += `<li>${inline(item)}</li>`;
        i++;
      }
      out += `</${tag}>`; continue;
    }
    if (/^>\s?/.test(l)) { let q = []; while (i < lines.length && /^>\s?/.test(lines[i])) q.push(lines[i++].replace(/^>\s?/, '')); out += `<blockquote>${inline(q.join(' '))}</blockquote>`; continue; }
    if (!l.trim()) { i++; continue; }
    let p = [];
    while (i < lines.length && lines[i].trim() && !/^(#{1,3}\s|```|\s*([-*+]|\d+\.)\s|>|\s*\|)/.test(lines[i])) p.push(lines[i++]);
    if (!p.length) p.push(lines[i++]);
    out += `<p>${inline(p.join(' '))}</p>`;
  }
  return out;
}
// the title is the page's: a heading at the top saying it again is left out of the drawing
const bodyOf = (body, title) => body.startsWith('# ' + title) ? body.slice(2 + title.length).replace(/^\s*\n/, '') : body;

// ---- state ----
let places = { repo: null }, scope = 'repo', lists = { repo: [], mine: [] }, current = null;
let dirty = false, saveTimer = null, old = null, panel = null, threads = true, pending = null, stamp = '';
const repoName = () => (places.repo || '').split('/').pop();

// ---- every note ----
async function loadLists() {
  const q = $('#search').value.trim();
  for (const s of ['repo', 'mine']) {
    if (s === 'repo' && !places.repo) { lists.repo = []; continue; }
    try { lists[s] = await api(`/api/notes?scope=${s}&q=${encodeURIComponent(q)}`); } catch { lists[s] = []; }
  }
  drawHome();
}
function drawHome() {
  const tab = (sc, name) => `<button class="${scope === sc ? 'on' : ''}" data-scope="${sc}">${esc(name)}<small>${lists[sc].length}</small></button>`;
  $('#tabs').innerHTML = (places.repo ? tab('repo', repoName()) : '') + tab('mine', 'Mine');
  const items = lists[scope], on = current?.scope === scope ? current.slug : '';
  $('#list').innerHTML = items.length
    ? items.map(n => `<div class="item${n.slug === on ? ' on' : ''}" data-open="${esc(n.slug)}" title="${esc(n.slug)} · ${esc(n.by)} · ${ago(n.at)}"><span>${esc(n.title || n.slug)}</span>${n.new && n.slug !== on ? '<i title="Updated"></i>' : ''}</div>`).join('')
    : `<div class="none">${$('#search').value ? 'No note says that.' : `No notes yet. Start one, or ask an agent: <code>mallee notes write &lt;name&gt;</code>`}</div>`;
}

// ---- one note ----
async function openNote(s, slug, push = true) {
  if (dirty) await save();
  try {
    const r = await api(`/api/note?scope=${s}&slug=${encodeURIComponent(slug)}`);
    current = { scope: s, slug, ...r }; old = null; pending = null; $('#newer')?.remove();
    if (push) history.pushState({ s, slug }, '', `?scope=${s}&note=${encodeURIComponent(slug)}`);
    $('#home').hidden = true; $('#one').hidden = false; $('#app').classList.add('reading'); scrollTo(0, 0);
    drawNote(); drawHome();
  } catch (e) { toast(e.message); }
}
function showHome(push = true) {
  if (dirty) save();
  current = null; panel = null; $('#newer')?.remove();
  if (push) history.pushState({}, '', location.pathname);
  $('#one').hidden = true; $('#home').hidden = false; $('#app').classList.remove('reading');
  loadLists();
}
window.onpopstate = e => { const st = e.state || {}; st.slug ? openNote(st.s, st.slug, false) : showHome(false); };

const edited = (by, when, v) => `<span>Edited by <span class="who">${esc(by)}</span></span><span>· ${when}</span><span>· v${v}</span>`;
function setState(t) { $('#state').textContent = t; }
function drawNote() {
  const n = current.note, shown = old || n;
  $('#crumb').textContent = `${current.scope === 'repo' ? repoName() : 'Mine'} / ${n.slug}`;
  $('#commentsBtn').querySelector('.n')?.remove();
  if (current.comments.length) $('#commentsBtn').insertAdjacentHTML('beforeend', `<span class="n">${current.comments.length}</span>`);
  // who is on the note: everyone who wrote a version of it or has a comment open, the last writer first
  const who = [...new Set([n.by, ...current.history.map(h => h.by), ...current.comments.map(c => c.by)])];
  $('#whoOn').innerHTML = who.slice(0, 5).map(w => `<span title="${esc(w)}">${esc(w.slice(0, 1))}</span>`).join('');
  $('#commentsBtn').classList.toggle('on', threads);
  $('#historyBtn').classList.toggle('on', panel === 'history');
  $('#paper').innerHTML = `<div class="doc">
    ${old ? `<div class="banner"><span>Version ${old.v} · ${esc(old.by)} · ${ago(old.at)}</span><button id="restore">Restore it</button><button id="now">Back to now</button></div>` : ''}
    <div id="banner"></div>
    <input class="title" id="title" value="${esc(shown.title)}" placeholder="Untitled" ${old ? 'readonly' : ''}>
    <input class="summary" id="summary" value="${esc(n.summary)}" placeholder="Add a line on what it is" ${old ? 'readonly' : ''}>
    <div class="meta">${edited(n.by, ago(n.at), n.version)}${n.links.length ? `<span>· ${n.links.map(esc).join(', ')}</span>` : ''}</div>
    ${old ? `<div class="body md" id="body">${md(bodyOf(shown.body, shown.title))}</div>` : '<div class="flow" id="flow"><div id="editor"></div></div>'}
  </div>`;
  if (!old) makeEditor(n); else quill = null;
  $('#title').oninput = changed; $('#summary').oninput = changed;
  if (old) { $('#restore').onclick = restore; $('#now').onclick = () => { old = null; drawNote(); }; }
  drawPanel(); drawThreads();
}
// ---- the editor: Quill, the note in it as it reads; markdown in (marked) and out (turndown) ----
let quill = null;
const turndown = new TurndownService({ headingStyle: 'atx', bulletListMarker: '-', codeBlockStyle: 'fenced', emDelimiter: '*', strongDelimiter: '**' });
turndown.use(turndownPluginGfm.gfm);
// Quill writes every list as <ol><li data-list=…>: back to - , 1. and - [ ] items
turndown.addRule('quillList', {
  filter: node => node.nodeName === 'LI' && node.getAttribute('data-list'),
  replacement: (content, node) => {
    const kind = node.getAttribute('data-list'), text = content.replace(/^\n+|\n+$/g, '').replace(/\n/g, '\n    ');
    if (kind === 'ordered') return `${[...node.parentNode.children].indexOf(node) + 1}. ${text}\n`;
    return (kind === 'checked' ? '- [x] ' : kind === 'unchecked' ? '- [ ] ' : '- ') + text + '\n';
  },
});
turndown.addRule('quillCode', {
  filter: node => node.nodeName === 'PRE',
  replacement: (_, node) => '\n\n```\n' + node.textContent.replace(/\n$/, '') + '\n```\n\n',
});
// a table Quill keeps has no header row: its first row is the header in markdown
turndown.addRule('quillTable', {
  filter: node => node.nodeName === 'TABLE' && !node.querySelector('th'),
  replacement: (_, node) => {
    const rows = [...node.querySelectorAll('tr')].map(tr => '| ' + [...tr.children].map(td => turndown.turndown(td.innerHTML).replace(/\|/g, '\\|').replace(/\n+/g, ' ')).join(' | ') + ' |');
    if (!rows.length) return '';
    const cols = node.querySelector('tr').children.length;
    rows.splice(1, 0, '|' + ' --- |'.repeat(cols));
    return '\n\n' + rows.join('\n') + '\n\n';
  },
});
// Quill splits a list where an item's kind changes (done, to do, bullet): one list again in markdown
const toMd = () => turndown.turndown(quill.getSemanticHTML()).replace(/\n{3,}/g, '\n\n')
  .replace(/^(\s*(?:-|\d+\.) .*)\n\n(?=\s*(?:-|\d+\.) )/gm, '$1\n').trim() + '\n';
function toHtml(src) {
  // marked's task items (<li><input type=checkbox>) as Quill's checklist items
  return marked.parse(src, { gfm: true })
    .replace(/<li>\s*<input (checked="" )?disabled="" type="checkbox">\s*/g, (_, on) => `<li data-list="${on ? 'checked' : 'unchecked'}">`)
    .replace(/<ul>(\s*<li data-list)/g, '<ul data-checked>$1')
    // Quill's tables have no header cells: the header is the first row (and back again on the way out)
    .replace(/<\/?(thead|tbody)>/g, '').replace(/<th(\s[^>]*)?>/g, '<td>').replace(/<\/th>/g, '</td>');
}

function makeEditor(n) {
  quill = new Quill('#editor', {
    theme: 'bubble',
    placeholder: 'Write here… (# heading, - list, [] task, > quote, ``` code)',
    bounds: '#paper',
    modules: {
      table: true,
      toolbar: {
        container: [[{ header: 1 }, { header: 2 }, 'bold', 'italic', 'code', 'link'], [{ list: 'bullet' }, { list: 'ordered' }, { list: 'check' }, 'blockquote', 'code-block'], ['comment']],
        // Quill skips custom buttons without a handler when it builds the toolbar.
        handlers: { comment: toggleComments },
      },
      keyboard: { bindings: shortcuts() },
    },
  });
  const btn = document.querySelector('.ql-comment'); if (btn) btn.textContent = 'Comment';
  load(n.body, n.title);
  quill.on('text-change', (_, __, source) => { if (source === 'user') changed(); requestAnimationFrame(place); });
}
function load(body, title) {
  quill.setContents(quill.clipboard.convert({ html: toHtml(bodyOf(body, title)) }), 'silent');
  quill.history.clear();
}
// markdown typed at a line's start becomes what it says: # ## ### heading, > quote, ``` code
function shortcuts() {
  const at = (prefix, format) => ({
    key: ' ', collapsed: true, prefix, format: { 'code-block': false },
    handler(range, ctx) {
      const f = format(ctx.prefix);
      this.quill.deleteText(range.index - ctx.prefix.length, ctx.prefix.length, 'user');
      this.quill.formatLine(range.index - ctx.prefix.length, 1, f, 'user');
      return false;
    },
  });
  return {
    heading: at(/^#{1,3}$/, p => ({ header: p.length })),
    quote: at(/^>$/, () => ({ blockquote: true })),
    code: at(/^```$/, () => ({ 'code-block': true })),
  };
}

function drawPanel() {
  const p = $('#panel');
  p.hidden = !panel; if (!panel) return;
  p.innerHTML = `<h4>History <button data-close title="Close">×</button></h4>` + current.history.map((h, i) => `<div class="v${i === 0 ? ' now' : ''}${old && old.v === h.version ? ' on' : ''}" data-ver="${h.version}"><span class="rail"><i></i></span><div><b>${i === 0 ? 'Now' : 'Version ' + h.version} · ${esc(h.by)}</b><div>${ago(h.at)}</div></div></div>`).join('');
}

// ---- comments inline: a thread for each occurrence of the quoted words ----
const norm = t => t.replace(/\u00a0/g, ' ');
// Quill counts each embed as one position in selections and getLine, but skips it in getText.
const editorText = () => norm(quill.getContents().ops.map(op => typeof op.insert === 'string' ? op.insert : '\ufffc').join(''));
function drawThreads() {
  document.querySelectorAll('#flow .thread').forEach(t => t.remove());
  $('#gaps').textContent = '';
  if (!quill || !threads) return;
  const by = new Map();
  for (const c of current.comments) {
    const key = `${c.occurrence}:${norm(c.quote)}`;
    if (!by.has(key)) by.set(key, []);
    by.get(key).push(c);
  }
  const start = ({ quote, occurrence }, composer = false) => `<div class="thread"${composer ? ' id="composer"' : ''} data-quote="${esc(quote)}" data-occurrence="${occurrence}">${quote ? `<q>${esc(quote)}</q>` : ''}`;
  let h = '';
  for (const cs of by.values()) h += `${start(cs[0])}
    ${cs.map(c => `<div class="cm" data-card="${c.id}"><div class="by"><b>${esc(c.by)}</b>${ago(c.at)}</div>${esc(c.text)}</div>`).join('')}
    <div class="acts"><button data-reply>Reply</button><button data-resolve="${cs.map(c => c.id).join(',')}">Resolve</button></div></div>`;
  if (pending) h += `${start(pending, true)}<textarea id="newComment" placeholder="Comment, or ask an agent to change it"></textarea>
    <div class="acts"><button class="go" id="sendComment">Comment</button><button id="cancelComment">Cancel</button></div></div>`;
  $('#flow').insertAdjacentHTML('beforeend', h);
  place();
  if (pending) { $('#newComment').focus(); $('#cancelComment').onclick = () => { pending = null; drawThreads(); }; $('#sendComment').onclick = () => sendComment($('#newComment')); }
}
// each thread under the block its words are in (a list item, a paragraph); the block's bottom margin makes the room.
// Quill owns the editor's DOM, so the room is a rule in a style sheet of its own, never an edit there.
function place() {
  const flow = $('#flow'); if (!flow || !quill) return;
  const text = editorText(), room = new Map(), placed = [];
  const path = el => { let p = ''; for (; el !== quill.root; el = el.parentElement) p = ` > :nth-child(${[...el.parentElement.children].indexOf(el) + 1})` + p; return '.ql-editor' + p; };
  for (const t of flow.querySelectorAll('.thread')) {
    const quote = norm(t.dataset.quote);
    let at = quote ? text.indexOf(quote) : -1;
    for (let i = 0; at >= 0 && i < +t.dataset.occurrence; i++) at = text.indexOf(quote, at + 1);
    let el = at >= 0 ? quill.getLine(at)[0]?.domNode : null;
    while (el && el.parentElement !== quill.root && el.tagName !== 'LI') el = el.parentElement;
    t.classList.toggle('loose', !el);  // its words are no longer in the note: under it, after the rest
    if (!el) continue;
    const at2 = room.get(el) || 0; room.set(el, at2 + t.offsetHeight + 10); placed.push([t, el, at2]);
  }
  $('#gaps').textContent = [...room].map(([el, h]) => `${path(el)} { margin-bottom: ${h + 14}px !important; }`).join('\n');
  const top = flow.getBoundingClientRect().top;
  for (const [t, el, off] of placed) t.style.top = `${el.getBoundingClientRect().bottom - top + 8 + off}px`;
}
addEventListener('resize', () => place());
async function sendComment(field) {
  const text = field.value.trim(); if (!text) return;
  const { quote, occurrence } = field.closest('.thread').dataset;
  try { await api('/api/comment', { scope: current.scope, slug: current.slug, quote, occurrence: +occurrence, text }); await openNote(current.scope, current.slug, false); }
  catch (e) { toast(e.message); }
}

// saved as you type, from the version opened: a write that lost a race is shown, never lost
function changed() { dirty = true; setState('Editing…'); clearTimeout(saveTimer); saveTimer = setTimeout(save, 800); }
async function save() {
  clearTimeout(saveTimer);
  if (!dirty || !current) return;
  const body = quill && !old ? toMd() : current.note.body;
  const payload = { scope: current.scope, slug: current.slug, title: $('#title').value, summary: $('#summary').value, body, base: current.note.version };
  dirty = false; setState('Saving…');
  try {
    const n = await api('/api/write', payload);
    current.note = n; setState('Saved');
    const m = $('.meta'); if (m) m.innerHTML = edited('you', 'just now', n.version);
  } catch (e) { if (e.status === 409) conflict(payload); else { dirty = true; setState(e.message); } }
}
async function conflict(mine) {
  const r = await api(`/api/note?scope=${current.scope}&slug=${encodeURIComponent(current.slug)}`), theirs = r.note;
  $('#banner').innerHTML = `<div class="banner"><span>${esc(theirs.by)} changed this note while you wrote.</span><button id="takeTheirs">Take theirs</button><button id="keepMine">Keep mine</button></div>`;
  setState('Not saved'); dirty = true;
  $('#takeTheirs').onclick = () => { dirty = false; Object.assign(current, r); drawNote(); };
  $('#keepMine').onclick = async () => { mine.base = theirs.version; current.note = await api('/api/write', mine); dirty = false; $('#banner').innerHTML = ''; setState('Saved'); };
}
async function restore() {
  try { await api('/api/revert', { scope: current.scope, slug: current.slug, version: old.v, base: current.note.version }); toast(`Version ${old.v} restored`); }
  catch (e) { toast(e.status === 409 ? 'The note changed meanwhile: nothing was restored' : e.message); }
  await openNote(current.scope, current.slug, false);
}
async function newNote() {
  const name = prompt('Name the note (words, - and _, folders by /: spec/rollout)');
  if (!name) return;
  const slug = name.trim().toLowerCase().replace(/\s+/g, '-');
  try {
    await api('/api/write', { scope, slug, title: name.trim().split('/').pop().replace(/[-_]/g, ' ').replace(/^./, c => c.toUpperCase()), body: '' });
    await openNote(scope, slug); quill?.focus();
  } catch (e) { toast(e.message); }
}

// ---- what you do ----
document.addEventListener('click', async e => {
  const t = e.target.closest('[data-open],[data-scope],[data-ver],[data-resolve],[data-reply],[data-task],[data-close]');
  if (!t) return;
  if (t.dataset.open) return openNote(scope, t.dataset.open);
  if (t.dataset.scope) { scope = t.dataset.scope; return drawHome(); }
  if ('close' in t.dataset) { panel = null; old = null; return drawNote(); }
  if (t.dataset.ver) {
    const v = +t.dataset.ver;
    if (v === current.note.version) { old = null; return drawNote(); }
    old = { v, ...(await api(`/api/version?scope=${current.scope}&slug=${encodeURIComponent(current.slug)}&v=${v}`)) }; return drawNote();
  }
  // resolving a thread resolves every comment in it (one an agent resolved already is passed over)
  if (t.dataset.resolve) {
    const { scope: sc, slug } = current;
    for (const id of t.dataset.resolve.split(',')) await api('/api/resolve', { scope: sc, id: +id }).catch(() => {});
    return openNote(sc, slug, false);
  }
  if ('reply' in t.dataset) {
    const th = t.closest('.thread'), acts = t.parentElement;
    acts.insertAdjacentHTML('beforebegin', '<textarea placeholder="Reply"></textarea>');
    acts.innerHTML = '<button class="go" data-send>Reply</button><button data-cancel>Cancel</button>';
    const field = th.querySelector('textarea'); field.focus(); place();
    acts.querySelector('[data-send]').onclick = () => sendComment(field);
    acts.querySelector('[data-cancel]').onclick = drawThreads;
    return;
  }
  if (t.dataset.task) {
    // a task ticked in place: the nth task of the text flips
    let k = -1; const want = +t.dataset.task;
    current.note.body = current.note.body.replace(/^(\s*[-*+]\s\[)([ xX])(\]\s)/gm, (m, a, x, b) => ++k === want ? a + (x === ' ' ? 'x' : ' ') + b : m);
    dirty = true; return save().then(drawNote);
  }
});
$('#back').onclick = () => showHome();
$('#newBtn').onclick = newNote;
function toggleComments() {
  const r = quill?.getSelection();
  if (r && r.length) {
    const quote = norm(quill.getText(r.index, r.length)).trim().split('\n')[0];
    pending = null;
    if (quote) {
      const text = editorText();
      let occurrence = 0;
      for (let i = text.indexOf(quote); i >= 0 && i < r.index; i = text.indexOf(quote, i + 1)) occurrence++;
      pending = { quote, occurrence };
    }
    quill.setSelection(r.index + r.length, 0, 'silent');
    threads = true;
  } else threads = !threads;
  $('#commentsBtn').classList.toggle('on', threads); drawThreads();
}
$('#commentsBtn').onclick = toggleComments;
$('#historyBtn').onclick = () => { panel = panel === 'history' ? null : 'history'; if (!panel) old = null; drawNote(); };
$('#copyBtn').onclick = async () => { await navigator.clipboard.writeText(current.note.body); toast('Copied as markdown'); };
let searchTimer; $('#search').oninput = () => { clearTimeout(searchTimer); searchTimer = setTimeout(loadLists, 200); };
document.addEventListener('keydown', e => {
  const typing = /INPUT|TEXTAREA/.test(document.activeElement?.tagName);
  if ((e.metaKey || e.ctrlKey) && e.key === 's') { e.preventDefault(); save(); }
  else if (e.key === 'Escape') {
    if (panel) { panel = null; old = null; drawNote(); }
    else if (current && !typing && !quill?.hasFocus()) showHome();
  }
  else if (e.key === '/' && !typing && !quill?.hasFocus()) { e.preventDefault(); $('#search').focus(); }
});
window.addEventListener('beforeunload', () => { if (dirty) save(); });

function newer(by, from, to) {
  $('#newer')?.remove();
  const lines = diff(from, to).filter(([, l]) => l.trim()).map(([k, l]) => `<div class="${k}">${k === 'add' ? '+' : '−'} ${esc(l)}</div>`).join('');
  document.body.insertAdjacentHTML('beforeend', `<div class="newer" id="newer"><div class="row"><span><b>${esc(by)}</b> saved a newer version${dirty ? ' · your unsaved text is kept' : ''}</span>
    <button class="go" id="showChanges">Show changes</button><button id="hideNewer" title="Dismiss">×</button></div><pre class="diff" hidden>${lines || 'Only the title or summary changed.'}</pre></div>`);
  $('#showChanges').onclick = () => { const d = $('#newer .diff'); d.hidden = !d.hidden; $('#showChanges').textContent = d.hidden ? 'Show changes' : 'Hide changes'; };
  $('#hideNewer').onclick = () => $('#newer').remove();
}
// the lines taken out and put in, from one text to another (the lines both keep are left out)
// ponytail: an O(n·m) table over lines, fine for notes; Myers' diff if a note runs to thousands of lines
function diff(a, b) {
  const x = a.split('\n'), y = b.split('\n'), n = x.length, m = y.length;
  const L = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) L[i][j] = x[i] === y[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
  const out = [];
  for (let i = 0, j = 0; i < n || j < m;) {
    if (i < n && j < m && x[i] === y[j]) { i++; j++; }
    else if (j < m && (i === n || L[i][j + 1] >= L[i + 1][j])) out.push(['add', y[j++]]);
    else out.push(['del', x[i++]]);
  }
  return out;
}

// ---- live: an agent's write, a file edited by hand, a comment, as they land ----
function live() {
  new EventSource(`/api/events?k=${KEY}`).onmessage = async ev => {
    const s = JSON.parse(ev.data).stamp;
    if (s === stamp) return;
    const first = !stamp; stamp = s;
    if (first) return;
    await loadLists();
    const at = current; if (!at) return;
    const was = at.note, comments = at.comments.length;
    const r = await api(`/api/note?scope=${at.scope}&slug=${encodeURIComponent(at.slug)}`).catch(() => null);
    // another note opened while this one was asked for: its answer is not for it
    if (!r || current !== at || (r.note.version === was.version && r.comments.length === comments)) return;
    // While drafting, the version we save from stays behind the one the bar has already shown.
    if (!old && r.note.by !== 'you' && r.note.version > Math.max(was.version, at.announced ?? 0)) {
      at.announced = r.note.version;
      newer(r.note.by, was.body, r.note.body);
    }
    // text you have not saved yet (the note's, or a comment's) is kept: the bar says what changed, and saving offers theirs or yours
    const drafting = [...document.querySelectorAll('.thread textarea')].some(f => f.value.trim());
    if (dirty || drafting) return;
    // the note in hand redrawn only where you are not typing: in the editor, its text taken in place
    Object.assign(current, r);
    if (old) return;
    if (quill && quill.hasFocus()) { const sel = quill.getSelection(); load(r.note.body, r.note.title); if (sel) quill.setSelection(sel, 'silent'); $('#title').value = r.note.title; $('#summary').value = r.note.summary; drawThreads(); $('.meta').innerHTML = edited(r.note.by, 'just now', r.note.version); }
    else drawNote();
  };
}

(async () => {
  try { places = await api('/api/places?scope=mine'); } catch (e) { document.body.innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  scope = params.get('scope') || (places.repo ? 'repo' : 'mine');
  await loadLists();
  if (!places.repo || (!lists.repo.length && lists.mine.length)) scope = params.get('scope') || 'mine';
  const note = params.get('note');
  history.replaceState(note ? { s: scope, slug: note } : {}, '', location.href);
  if (note) await openNote(scope, note, false); else $('#home').hidden = false;
  // ?still: no live stream (a screenshot waits for the page to go quiet)
  if (!params.has('still')) live();
})();
