// An agent's words as tokens. Never HTML: Markdown.tsx draws each token as an element, and its text as text.

export type Inline = { kind: "text" | "code"; text: string; bold: boolean } | { kind: "link"; text: string; to: string; host?: string; bold: boolean };

export type Piece =
  | { kind: "text"; of: Inline[]; level: number }
  | { kind: "heading"; of: Inline[]; level: number }
  | { kind: "item"; mark: string; of: Inline[]; level: number }
  | { kind: "quote"; of: Inline[] }
  | { kind: "code"; lang: string; text: string }
  | { kind: "table"; head: Inline[][]; rows: Inline[][][] }
  | { kind: "gap" };

/** Longer lines are drawn as they are: no one reads one, and to take it apart would hold the window still. */
const LONG = 4000;

/** Where a link may lead: a web page, and nowhere else. One with a name before its host looks like that name's page. */
export function webAddress(to: string): string | undefined {
  if (!URL.canParse(to)) return undefined;
  const url = new URL(to);
  return (url.protocol === "https:" || url.protocol === "http:") && url.username === "" && url.password === "" ? url.href : undefined;
}

export function inline(line: string): Inline[] {
  if (line.length > LONG) return [{ kind: "text", text: line, bold: false }];
  const out: Inline[] = [];
  let bold = false;
  const text = (words: string): void => void (words && out.push({ kind: "text", text: words, bold }));
  const link = (words: string, to: string): void => {
    const url = webAddress(to);
    // Words can say another place than the one it leads to: its real host stands beside them.
    if (url === undefined) text(words);
    else if (words === to) out.push({ kind: "link", text: url, to: url, bold });
    else out.push({ kind: "link", text: words, to: url, host: new URL(url).host, bold });
  };
  line.split("`").forEach((part, i, all) => {
    if (i % 2 === 1 && i < all.length - 1) return void out.push({ kind: "code", text: part, bold });
    // A backtick with no other is only itself.
    const words = i % 2 === 1 ? `\`${part}` : part;
    words.split("**").forEach((p, j) => {
      if (j > 0) bold = !bold;
      let end = 0;
      for (const m of p.matchAll(/!?\[([^\]]*)\]\(([^)\s]+)\)|https?:\/\/[^\s<>"')\]]*[^\s<>"')\].,;:!?]/g)) {
        text(p.slice(end, m.index));
        link(m[1] ?? m[0], m[2] ?? m[0]);
        end = m.index + m[0].length;
      }
      text(p.slice(end));
    });
  });
  return out;
}

const cells = (line: string): Inline[][] => line.trim().replace(/^\||\|$/g, "").split("|").map((c) => inline(c.trim()));

export function pieces(words: string): Piece[] {
  const out: Piece[] = [];
  const lines = words.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const t = line.trimStart();
    const level = Math.min(line.length - t.length, 16);
    const fence = /^(`{3,}|~{3,})(.*)$/.exec(t);
    if (fence?.[1] && !(fence[1][0] === "`" && fence[2]?.includes("`"))) {
      const open = fence[1];
      const code: string[] = [];
      // One that isn't closed yet is still being written.
      while (++i < lines.length) {
        const next = (lines[i] ?? "").trim();
        if (next.startsWith(open) && next.replaceAll(open.charAt(0), "") === "") break;
        code.push(lines[i] ?? "");
      }
      out.push({ kind: "code", lang: fence[2]?.trim().split(" ")[0] ?? "", text: code.join("\n") });
      continue;
    }
    if (t === "") {
      out.push({ kind: "gap" });
      continue;
    }
    const under = lines[i + 1] ?? "";
    if (t.includes("|") && under.includes("|") && Math.max(t.length, under.length) < LONG && /^\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(under)) {
      const head = cells(t);
      const rows: Inline[][][] = [];
      for (i += 2; (lines[i] ?? "").includes("|"); i++) rows.push(cells(lines[i] ?? ""));
      i--;
      out.push({ kind: "table", head, rows });
      continue;
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(t);
    const item = /^(?:[-*•]|(\d+[.)]))\s+(.*)$/.exec(t);
    if (heading) out.push({ kind: "heading", level: heading[1]?.length ?? 1, of: inline(heading[2] ?? "") });
    else if (item) out.push({ kind: "item", mark: item[1] ?? "•", of: inline(item[2] ?? ""), level });
    else if (t.startsWith("> ")) out.push({ kind: "quote", of: inline(t.slice(2)) });
    else out.push({ kind: "text", of: inline(t), level });
  }
  return out;
}
