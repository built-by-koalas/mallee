import assert from "node:assert/strict";
import { test } from "node:test";
import { inline, pieces } from "./markdown.ts";

const said = (line: string): string => inline(line).map((p) => (p.kind === "link" ? `<${p.text}|${p.to}${p.host === undefined ? "" : `|${p.host}`}>` : p.kind === "code" ? `\`${p.text}\`` : p.bold ? `*${p.text}*` : p.text)).join("");

test("words, code, bold and links", () => {
  assert.equal(said("Run `a ** b` **now `x` ok** then"), "Run `a ** b` *now *`x`* ok* then");
  assert.equal(said("see [the docs](https://shop.example/a), or https://shop.example/b."), "see <the docs|https://shop.example/a|shop.example>, or <https://shop.example/b|https://shop.example/b>.");
  assert.equal(said("one ` alone"), "one ` alone");
});

test("a link leads to a web page only, and says which", () => {
  for (const to of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "file:///etc/passwd", "/api/do", "vbscript:x"]) {
    assert.deepEqual(inline(`[here](${to})`).map((p) => p.kind), ["text"].concat(to.includes("(") ? ["text"] : []), to);
  }
  const evil = "https://evil.example/x";
  for (const words of ["https://bank.example", " https://bank.example", "\u200bhttps://bank.example", "bank.example"]) assert.equal(said(`[${words}](${evil})`), `<${words}|${evil}|evil.example>`);
  assert.ok(!said("https://bank.example@evil.example/a").startsWith("<"), "a name before the host");
  assert.ok(!said("https://shop.example/\u202egnp.exe").includes("\u202e"), "drawn as it is written, not backwards");
});

test("HTML is only text", () => {
  assert.deepEqual(inline("<img src=x onerror=alert(1)>"), [{ kind: "text", text: "<img src=x onerror=alert(1)>", bold: false }]);
});

test("blocks", () => {
  const got = pieces("# Plan\n1. Till\n   - sums\n> said\n\n````md\n```\nx\n```\n````\n| a | b |\n|---|---|\n| 1 | 2 |\nend");
  assert.deepEqual(got.map((p) => p.kind), ["heading", "item", "item", "quote", "gap", "code", "table", "text"]);
  assert.deepEqual(got[5], { kind: "code", lang: "md", text: "```\nx\n```" });
  assert.deepEqual(pieces("```ts\nlet a").at(-1), { kind: "code", lang: "ts", text: "let a" }, "still being written");
  assert.deepEqual(pieces("a | b\nno table").map((p) => p.kind), ["text", "text"]);
});

test("odd lines don't hold the window still", () => {
  const from = performance.now();
  inline("[".repeat(40_000));
  inline("[".repeat(3900));
  pieces(`| a |\n|--${" ".repeat(40_000)}x`);
  pieces(`| a |\n|--${" ".repeat(3900)}x`);
  assert.ok(performance.now() - from < 500, `${performance.now() - from} ms`);
});
