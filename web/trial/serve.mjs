// The built trial, sent with mallee's own headers, read from src/web.rs.
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
const rust = readFileSync(process.argv[2], "utf8");
const raw = rust.match(/const HEADERS: &str = "([\s\S]*?)";\n/)[1].replace(/\\\n/g, "").replace(/\\r\\n/g, "\n");
const headers = Object.fromEntries(raw.split("\n").filter(Boolean).map(l => [l.slice(0, l.indexOf(":")), l.slice(l.indexOf(":") + 2)]));
const types = { html: "text/html; charset=utf-8", js: "text/javascript", css: "text/css" };
createServer((req, res) => {
  const path = req.url === "/" ? "/index.html" : req.url.split("?")[0];
  try {
    const body = readFileSync(new URL("../trial-dist" + path, import.meta.url));
    res.writeHead(200, { ...headers, "Content-Type": types[path.split(".").pop()] ?? "application/octet-stream" });
    res.end(body);
  } catch { res.writeHead(404, headers); res.end(); }
}).listen(8765);
