// Geometry stays in frame coordinates, independent of the host's zoom.
export function frameStyle(f) {
  const name = CSS.escape(f.name);
  return `html, body { margin: 0 !important; padding: 0 !important } [data-frame]:not([data-frame="${name}"]) { display: none !important }
[data-frame="${name}"] { position: static !important; margin: 0 !important; box-sizing: border-box; width: ${f.width}px !important; height: ${f.height}px !important; overflow: hidden }`;
}

export function framePoint(root, t) {
  if (!t || !root.contains(t)) return null;
  const path = [], tags = [];
  for (let n = t; n !== root; n = n.parentElement) { path.unshift([...n.parentElement.children].indexOf(n)); tags.unshift(n.tagName.toLowerCase()); }
  return { node: t, path, tags, box: t.getBoundingClientRect() };
}

export const NO_TEXT = /^(img|input|br|hr|video|audio|iframe|canvas|svg|select|object|embed)$/;

export function textField(h) {
  const cs = getComputedStyle(h.node), ta = document.createElement('textarea'), b = h.box;
  // what is behind it: its own background, else the first an element around it has
  let bg = 'rgb(255, 255, 255)';
  for (let n = h.node; n; n = n.parentElement) { const c = getComputedStyle(n).backgroundColor; if (c !== 'rgba(0, 0, 0, 0)' && c !== 'transparent') { bg = c; break; } }
  ta.className = 'edit';
  ta.style.cssText += `;left:${b.left}px;top:${b.top}px;width:${b.width}px;height:${b.height}px;background:${bg};color:${cs.color};font:${cs.font};line-height:${cs.lineHeight};letter-spacing:${cs.letterSpacing};text-align:${cs.textAlign};text-transform:${cs.textTransform};padding:${cs.padding}`;
  // as it reads: its whitespace collapsed unless the element keeps it (a <pre>); a no-break space kept
  const was = /^pre|break-spaces/.test(cs.whiteSpace) ? h.node.textContent : h.node.textContent.replace(/[ \t\n\r\f]+/g, ' ').replace(/^ | $/g, '');
  return { ta, was };
}
