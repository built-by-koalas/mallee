const bodyOf = (body, title) => body.startsWith('# ' + title) ? body.slice(2 + title.length).replace(/^\s*\n/, '') : body;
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

function makeEditor(n, changed, place, toggleComments) {
  quill = new Quill('#editor', {
    theme: 'bubble',
    placeholder: 'Write here… (# heading, - list, [] task, > quote, ``` code)',
    bounds: '#paper',
    modules: {
      table: true,
      toolbar: {
        container: [[{ header: 1 }, { header: 2 }, 'bold', 'italic', 'code', 'link'], [{ list: 'bullet' }, { list: 'ordered' }, { list: 'check' }, 'blockquote', 'code-block'], ...(toggleComments ? [['comment']] : [])],
        // Quill skips custom buttons without a handler when it builds the toolbar.
        handlers: toggleComments ? { comment: toggleComments } : {},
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
