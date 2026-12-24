import { Fragment } from "preact";
import { memo } from "preact/compat";
import { pieces, type Inline } from "./markdown.ts";
import { CodeLine } from "./pieces/Cards.tsx";
import { Copy } from "./Unsaid.tsx";

/** An agent's words, each piece an element and each text a text. */
export const Markdown = memo(function Markdown({ text, reply, stats }: { text: string; /** the whole reply that ends with these words */ reply?: string | undefined; /** what the turn took, beside its Copy */ stats?: string | undefined }) {
  return (
    <div class="prose">
      {pieces(text).map((p, i) => {
        switch (p.kind) {
          case "gap":
            return <div key={i} class="gap" />;
          case "heading":
            return <div key={i} class="heading" role="heading" aria-level={Math.min(p.level + 1, 6)}><Words of={p.of} /></div>;
          case "item":
            return (
              <div key={i} class="item" style={{ paddingLeft: `${p.level * 7}px` }}>
                <span class="mark">{p.mark}</span>
                <span><Words of={p.of} /></span>
              </div>
            );
          case "quote":
            return <blockquote key={i}><Words of={p.of} /></blockquote>;
          case "code":
            return (
              <div key={i} class="pre">
                <pre tabIndex={0}>
                  <code>{p.text.split("\n").map((line, k) => <Fragment key={k}><CodeLine text={line} lang={p.lang} />{"\n"}</Fragment>)}</code>
                </pre>
                <Copy text={p.text} says="Copy" named="Copy code" look="mc-copy" sign />
              </div>
            );
          case "table":
            return (
              <div key={i} class="table" tabIndex={0}>
                <table>
                  <thead><tr>{p.head.map((c, k) => <th key={k} scope="col"><Words of={c} /></th>)}</tr></thead>
                  <tbody>{p.rows.map((r, k) => <tr key={k}>{r.map((c, l) => <td key={l}><Words of={c} /></td>)}</tr>)}</tbody>
                </table>
              </div>
            );
          default:
            return <div key={i}><Words of={p.of} /></div>;
        }
      })}
      {/* (inside: the thread counts what stands in its column) */}
      {reply !== undefined && <div class="leads turn-end">{stats !== undefined && <span class="turn-foot">{stats}</span>}<Copy text={reply} says="Copy reply" look="more" sign /></div>}
    </div>
  );
});

export function Words({ of }: { of: Inline[] }) {
  return (
    <>
      {of.map((p, i) => {
        const word =
          p.kind === "code" ? <code key={i}>{p.text}</code>
          : p.kind === "link" ? <Fragment key={i}><a href={p.to} title={p.to} target="_blank" rel="noopener noreferrer">{p.text}</a>{p.host !== undefined && <span class="host"> ({p.host})</span>}</Fragment>
          : p.text;
        return p.bold ? <strong key={i}>{word}</strong> : word;
      })}
    </>
  );
}
