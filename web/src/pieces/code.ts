export type Token = "plain" | "keyword" | "string" | "call" | "comment";

const KEYWORDS = new Set([
  "fn", "let", "mut", "pub", "use", "mod", "impl", "struct", "enum", "trait", "match", "if", "else", "for", "while", "loop", "in",
  "return", "break", "continue", "def", "class", "import", "from", "as", "with", "try", "except", "finally", "raise", "lambda",
  "pass", "yield", "async", "await", "func", "package", "go", "defer", "chan", "select", "case", "switch", "default", "type",
  "interface", "var", "const", "function", "new", "this", "self", "export", "extends", "of", "do", "true", "false", "nil",
  "null", "None", "True", "False", "undefined", "static", "where", "dyn", "ref", "move", "unsafe", "and", "or", "not", "is",
  "then", "fi", "done", "echo", "local", "elif", "range", "map", "throw", "catch", "void", "int", "string", "bool",
]);

const PROSE = new Set(["txt", "text", "md", "markdown"]);
const HASH = new Set(["python", "py", "sh", "bash", "zsh", "shell", "ruby", "rb", "yaml", "yml", "toml", "r", "perl"]);
const DASH = new Set(["sql", "lua", "haskell"]);

const SPACE = /\s/;
const ASCII_DIGIT = /[0-9]/;
const ASCII_NUM_PART = /[0-9a-zA-Z._]/;
const LETTER = /\p{L}/u;
const WORD = /[\p{L}\p{N}_]/u;

/** One word list for every language, with no state across lines, matching `transcript::code`. */
export function tokens(line: string, lang: string): { text: string; token: Token }[] {
  if (line === "") return [];
  if (PROSE.has(lang) || line.length > 4000) return [{ text: line, token: "plain" }];
  const hash = HASH.has(lang);
  const dash = DASH.has(lang);
  const chars = Array.from(line);
  const out: { text: string; token: Token }[] = [];
  let plain = "";
  const push = (text: string, token: Token): void => {
    if (plain !== "") {
      out.push({ text: plain, token: "plain" });
      plain = "";
    }
    out.push({ text, token });
  };
  let i = 0;
  while (i < chars.length) {
    const c = chars[i];
    if (c === undefined) break;
    const prev = i > 0 ? chars[i - 1] : undefined;
    const next = chars[i + 1];
    const free = prev === undefined || SPACE.test(prev);
    if (
      (free && c === "/" && next === "/") ||
      (hash && c === "#") ||
      (dash && c === "-" && next === "-" && chars[i + 2] === " ")
    ) {
      push(chars.slice(i).join(""), "comment");
      break;
    }
    if (c === '"' || c === "'" || c === "`") {
      let end = chars.length;
      for (let j = i + 1; j < chars.length; j++) {
        if (chars[j] === c && chars[j - 1] !== "\\") {
          end = j + 1;
          break;
        }
      }
      push(chars.slice(i, end).join(""), "string");
      i = end;
      continue;
    }
    if (ASCII_DIGIT.test(c) && (prev === undefined || !WORD.test(prev))) {
      let end = i;
      while (end < chars.length) {
        const ch = chars[end];
        if (ch === undefined || !ASCII_NUM_PART.test(ch)) break;
        end += 1;
      }
      plain += chars.slice(i, end).join("");
      i = end;
      continue;
    }
    if (LETTER.test(c) || c === "_") {
      let end = i;
      while (end < chars.length) {
        const ch = chars[end];
        if (ch === undefined || !WORD.test(ch)) break;
        end += 1;
      }
      const word = chars.slice(i, end).join("");
      const after = chars[end];
      if (KEYWORDS.has(word)) push(word, "keyword");
      else if (after === "(" || after === "!") push(word, "call");
      else plain += word;
      i = end;
      continue;
    }
    plain += c;
    i += 1;
  }
  if (plain !== "") out.push({ text: plain, token: "plain" });
  return out;
}
