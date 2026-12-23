import assert from "node:assert/strict";
import { test } from "node:test";
import { tokens } from "./code.ts";

const joined = (line: string, lang: string): string => tokens(line, lang).map((t) => t.text).join("");

test("recognizes keywords, calls, strings and comments while keeping numbers plain", () => {
  assert.deepEqual(tokens('let total = sum(42, "till") // shop total', "rust"), [
    { text: "let", token: "keyword" },
    { text: " total = ", token: "plain" },
    { text: "sum", token: "call" },
    { text: "(42, ", token: "plain" },
    { text: '"till"', token: "string" },
    { text: ") ", token: "plain" },
    { text: "// shop total", token: "comment" },
  ]);
  assert.deepEqual(tokens("open_shop # garden", "py"), [
    { text: "open_shop ", token: "plain" },
    { text: "# garden", token: "comment" },
  ]);
  assert.deepEqual(tokens("select * from shop -- kept", "sql"), [
    { text: "select", token: "keyword" },
    { text: " * ", token: "plain" },
    { text: "from", token: "keyword" },
    { text: " shop ", token: "plain" },
    { text: "-- kept", token: "comment" },
  ]);
  assert.deepEqual(tokens("https://shop.example/a", "ts"), [{ text: "https://shop.example/a", token: "plain" }]);
  assert.deepEqual(tokens("from the shop", "md"), [{ text: "from the shop", token: "plain" }]);
});

test("joining tokens always gives the line back", () => {
  const cases: [string, string][] = [
    ["", "ts"],
    ["", "txt"],
    ['const s = "open quote', "ts"],
    ['const s = "ends with \\', "ts"],
    ["const s = 'escaped \\' quote'", "ts"],
    ["\\", "sh"],
    ["fn shop_till() -> bool { return true; }", "rs"],
    ["println!(\"hi\");", "rs"],
    ["café(12.5) // résumé", "js"],
  ];
  for (const [line, lang] of cases) {
    assert.equal(joined(line, lang), line, `${lang}: ${line}`);
  }
  assert.deepEqual(tokens('const s = "ends with \\', "ts"), [
    { text: "const", token: "keyword" },
    { text: " s = ", token: "plain" },
    { text: '"ends with \\', token: "string" },
  ]);
  assert.deepEqual(tokens("", "ts"), []);
  assert.deepEqual(tokens("\\", "sh"), [{ text: "\\", token: "plain" }]);
});
