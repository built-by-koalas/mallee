import type { Turn } from "../wire.ts";

export type PatchRow =
  | { kind: "file"; text: string }
  | { kind: "gap" }
  | { kind: "line"; n?: number; sign: "" | " " | "-" | "+"; text: string };

const DIGITS = /^\d+$/;

function parseUnsigned(text: string): number | undefined {
  return DIGITS.test(text) ? Number(text) : undefined;
}

export function splitLines(text: string): string[] {
  if (text === "") return [];
  return text.replace(/\r?\n$/, "").split(/\r?\n/);
}

function hunkStart(field: string | undefined, sign: "-" | "+"): number | undefined {
  if (!field?.startsWith(sign)) return undefined;
  const first = field.slice(1).split(",")[0];
  return first === undefined ? undefined : parseUnsigned(first);
}

/** The rows of an edit turn's diff, matching `patch_lines` and `diff_rows`. */
export function patchRows(turn: Turn): PatchRow[] {
  if (turn.status !== "ok") return [];
  const patch = turn.patch ?? "";
  if (patch === "") {
    return (turn.wrote ?? []).map((text) => ({ kind: "line", sign: "+", text }));
  }
  const rows: PatchRow[] = [];
  let offsets: { old: number; next: number } | undefined;
  let hunk = false;
  for (const line of splitLines(patch)) {
    if (line.startsWith("*** ")) {
      rows.push({ kind: "file", text: line.slice(4) });
      offsets = undefined;
      hunk = false;
    } else if (line.startsWith("@@")) {
      if (hunk) rows.push({ kind: "gap" });
      hunk = true;
      const fields = line.slice(2).trim().split(/\s+/);
      const oldStart = hunkStart(fields[0], "-");
      const newStart = hunkStart(fields[1], "+");
      offsets = oldStart !== undefined && newStart !== undefined ? { old: oldStart, next: newStart } : undefined;
    } else if (line.startsWith("\\")) {
      hunk = true;
      rows.push({ kind: "line", sign: "", text: line });
    } else {
      hunk = true;
      let sign: "" | " " | "-" | "+" = "";
      let text = line;
      if (line.startsWith("-")) {
        sign = "-";
        text = line.slice(1);
      } else if (line.startsWith("+")) {
        sign = "+";
        text = line.slice(1);
      } else if (line.startsWith(" ")) {
        sign = " ";
        text = line.slice(1);
      }
      if (offsets !== undefined) {
        const n = sign === "-" ? offsets.old : offsets.next;
        if (sign !== "+") offsets.old += 1;
        if (sign !== "-") offsets.next += 1;
        rows.push({ kind: "line", n, sign, text });
      } else {
        rows.push({ kind: "line", sign, text });
      }
    }
  }
  if (turn.file && !turn.files?.length) {
    return rows.filter((row) => row.kind !== "file");
  }
  return rows;
}

/** Lines added and removed by an edit turn, matching `diff_totals`. */
export function totals(turn: Turn): { added: number; removed: number } {
  const patch = turn.patch ?? "";
  if (patch !== "") {
    let added = 0;
    let removed = 0;
    for (const line of splitLines(patch)) {
      if (line.startsWith("+")) added += 1;
      else if (line.startsWith("-")) removed += 1;
    }
    return { added, removed };
  }
  let added = 0;
  let removed = 0;
  for (const word of turn.text.split(" ")) {
    if (word.startsWith("+")) {
      const n = parseUnsigned(word.slice(1));
      if (n !== undefined) added += n;
    } else if (word.startsWith("\u2212")) {
      const n = parseUnsigned(word.slice(1));
      if (n !== undefined) removed += n;
    }
  }
  if (added === 0 && removed === 0) {
    return { added: turn.wrote?.length ?? 0, removed: 0 };
  }
  return { added, removed };
}
