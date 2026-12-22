import assert from "node:assert/strict";
import { test } from "node:test";
import { inline, pieces } from "./markdown.ts";

const said = (line: string): string => inline(line).map((p) => (p.kind === "link" ? `<${p.text}|${p.to}>` : p.kind === "code" ? `\`${p.text}\`` : p.bold ? `*${p.text}*` : p.text)).join("");

test("words, code, bold and links", () => {
  assert.equal(said("Run `a ** b` **now `x` ok** then"), "Run `a ** b` *now *`x`* ok* then");
  assert.equal(said("see [the docs](https://shop.example/a), or https://shop.example/b."), "see <the docs|https://shop.example/a>, or <https://shop.example/b|https://shop.example/b>.");
  assert.equal(said("one ` alone"), "one ` alone");
});

test("a link leads to a web page only, and says which", () => {
  for (const to of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "file:///etc/passwd", "/api/do", "vbscript:x"]) {
    assert.deepEqual(inline(`[here](${to})`).map((p) => p.kind), ["text"].concat(to.includes("(") ? ["text"] : []), to);
  }
  assert.equal(said("[https://bank.example](https://evil.example/x)"), "<https://evil.example/x|https://evil.example/x>");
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
