// Pure helpers for the read-only Changes view.
import type { Changes, DiffRow, ThreadId } from "../wire.ts";

export interface FileEntry {
  id: string;
  path: string;
  base: string;
  dir: string;
  added: number;
  removed: number;
  title: string;
  why: string;
  rows: readonly DiffRow[];
  /** some of its lines, or all, aren't in `rows` */
  cut: boolean;
  /** what became of the file, in the server's word; missing: it is as it was */
  change?: Changes["stops"][number]["change"];
  /** a renamed one's old name */
  from?: string;
  /** a picture's: another whenever its bytes are */
  blob?: string;
  /** its old side's, in the change's base */
  was?: string;
  /** open findings on this part; missing: none */
  open?: number;
  /** it was here as the page was opened, and has no changes any more */
  gone?: true;
}

export interface FileListItem {
  id: string;
  path: string;
  base: string;
  dir: string;
  added: number;
  removed: number;
  /** in place of the counts, where there are none */
  told: string;
}

export function fileParts(path: string): { base: string; dir: string } {
  const cut = path.lastIndexOf("/");
  if (cut < 0) return { base: path, dir: "" };
  return { base: path.slice(cut + 1), dir: path.slice(0, cut) };
}

function slugOf(path: string): string {
  return path.replace(/[^a-zA-Z0-9-]/g, (ch) => (ch === "_" ? "__" : `_${ch.charCodeAt(0).toString(16)}_`));
}

/** Leaves out non-file stops (such as general remarks) and gives each stop a stable file-based id. */
export function fileEntries(changes: Changes): FileEntry[] {
  const seen = new Map<string, number>();
  const entries: FileEntry[] = [];
  for (const stop of changes.stops) {
    if (stop.file.trim() === "") continue;
    const count = (seen.get(stop.file) ?? 0) + 1;
    seen.set(stop.file, count);
    const slug = slugOf(stop.file);
    const id = count === 1 ? `ch-file-${slug}` : `ch-file-${slug}--${count}`;
    const { base, dir } = fileParts(stop.file);
    entries.push({
      id,
      path: stop.file,
      base,
      dir,
      added: stop.added,
      removed: stop.removed,
      title: stop.title,
      why: stop.why,
      rows: stop.rows,
      cut: stop.cut,
      ...(stop.blob !== undefined && { blob: stop.blob }),
      ...(stop.was !== undefined && { was: stop.was }),
      ...(stop.change !== undefined && { change: stop.change }),
      ...(stop.from !== undefined && { from: stop.from }),
      ...(stop.findings?.some((f) => f.state === "open") && { open: stop.findings.filter((f) => f.state === "open").length }),
    });
  }
  return entries;
}

/** What is read anew while the page is open: each stays where it stands, a new one comes below, and a file that is gone
 *  leaves its row. The next time the page is opened all are in their usual places. */
export function inPlace(was: readonly FileEntry[], now: readonly FileEntry[]): FileEntry[] {
  const left = new Map(now.map((e) => [e.id, e]));
  const files = new Set(now.map((e) => e.path));
  const known = new Set<string>();
  const stay = was.flatMap((e): FileEntry[] => {
    const its = left.get(e.id);
    left.delete(e.id);
    if (its) return [its];
    // (a file in several parts leaves one row; one that only has fewer parts is still there)
    if (files.has(e.path) || known.has(e.path)) return [];
    known.add(e.path);
    return [{ ...e, added: 0, removed: 0, title: "", why: "", rows: [], cut: false, gone: true }];
  });
  return [...stay, ...left.values()];
}

/** What stands in place of "+0". */
export function toldOf(parts: readonly Pick<FileEntry, "added" | "removed" | "rows" | "gone" | "change">[]): string {
  if (parts.some((e) => e.added + e.removed > 0)) return "";
  if (parts.every((e) => e.gone)) return "no longer changed";
  const became = parts[0]?.change;
  if (became !== undefined && became !== "changed") return became;
  // (a review can stop at lines that are as they were)
  return parts.every((e) => e.rows.length > 0 && e.rows.every((r) => r.kind === "same" || r.old !== undefined)) ? "unchanged" : "changed";
}

/** A file's parts, together and in the order they came: one card a file. */
export function byFile(entries: readonly FileEntry[]): FileEntry[][] {
  const files = new Map<string, FileEntry[]>();
  for (const entry of entries) {
    const parts = files.get(entry.path);
    if (parts) parts.push(entry);
    else files.set(entry.path, [entry]);
  }
  return [...files.values()];
}

/** A line as it was and as it is, side by side; a side that has none is left out. */
export interface Across<T=DiffRow> { left?: T; right?: T }

/** Each removed line beside the added one that took its place, in order; the others as they are. */
export function across<T extends {kind:string}>(rows: readonly T[]): Across<T>[] {
  const out: Across<T>[] = [];
  let i = 0;
  while (i < rows.length) {
    const row = rows[i]!;
    if (row.kind !== "del" && row.kind !== "add") {
      out.push({ left: row, right: row });
      i++;
      continue;
    }
    const gone: T[] = [];
    const come: T[] = [];
    while (rows[i]?.kind === "del") gone.push(rows[i++]!);
    while (rows[i]?.kind === "add") come.push(rows[i++]!);
    for (let k = 0; k < Math.max(gone.length, come.length); k++) {
      const left = gone[k];
      const right = come[k];
      out.push({ ...(left && { left }), ...(right && { right }) });
    }
  }
  return out;
}

export type Range = readonly [from: number, to: number];

/** What of two lines is not in both, word by word; nothing where they share no word, as all of them is new then. */
export function changedWords(was: string, is: string): [Range[], Range[]] {
  const words = (line: string): string[] => line.match(/\w+|\s+|[^\w\s]/g) ?? [];
  const a = words(was);
  const b = words(is);
  // ponytail: a table of every word against every word; a very long line goes unmarked
  if (a.length * b.length > 40000) return [[], []];
  const same = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--) same[i]![j] = a[i] === b[j] ? same[i + 1]![j + 1]! + 1 : Math.max(same[i + 1]![j]!, same[i]![j + 1]!);
  const marks: [Range[], Range[]] = [[], []];
  const at = [0, 0];
  const mark = (side: 0 | 1, word: string): void => {
    const last = marks[side].at(-1);
    const from = at[side]!;
    at[side] = from + word.length;
    if (last && last[1] === from) marks[side][marks[side].length - 1] = [last[0], at[side]!];
    else marks[side].push([from, at[side]!]);
  };
  let i = 0;
  let j = 0;
  let shared = false;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      shared ||= a[i]!.trim() !== "";
      at[0] = at[0]! + a[i++]!.length;
      at[1] = at[1]! + b[j++]!.length;
    } else if (j >= b.length || (i < a.length && same[i + 1]![j]! >= same[i]![j + 1]!)) mark(0, a[i++]!);
    else mark(1, b[j++]!);
  }
  return shared ? marks : [[], []];
}

/** How many lines stand between two parts of a file; nothing, where one of them already says so or they can't be counted. */
export function between(before: readonly DiffRow[], after: readonly DiffRow[]): number | undefined {
  if (before.at(-1)?.kind === "skip" || after[0]?.kind === "skip") return undefined;
  const last = before.findLast((r) => r.kind !== "skip" && r.new !== undefined);
  const next = after.find((r) => r.kind !== "skip" && r.new !== undefined);
  if (last === undefined || next === undefined || last.kind === "skip" || next.kind === "skip") return undefined;
  const lines = next.new! - last.new! - 1;
  return lines > 0 ? lines : undefined;
}

/** What was looked at, to know a later change by.
 *  ponytail: only the lines the page is given; where a file is cut, a change further down is not seen. */
export function hashOf(parts: readonly Pick<FileEntry, "added" | "removed" | "rows" | "blob">[]): string {
  let hash = 2166136261;
  for (const part of parts) {
    const read = `${part.added} ${part.removed}\n${part.rows.map((r) => `${r.kind} ${r.text}`).join("\n")}${part.blob ?? ""}`;
    for (let i = 0; i < read.length; i++) hash = Math.imul(hash ^ read.charCodeAt(i), 16777619);
  }
  return (hash >>> 0).toString(36);
}

/** Groups multiple stops on the same file into one sidebar entry pointing to the first stop. */
export function fileList(entries: readonly FileEntry[]): FileListItem[] {
  const byPath = new Map<string, FileListItem>();
  const list: FileListItem[] = [];
  for (const entry of entries) {
    const existing = byPath.get(entry.path);
    if (existing !== undefined) {
      existing.added += entry.added;
      existing.removed += entry.removed;
    } else {
      const item: FileListItem = {
        id: entry.id,
        path: entry.path,
        base: entry.base,
        dir: entry.dir,
        added: entry.added,
        removed: entry.removed,
        told: toldOf(entries.filter((e) => e.path === entry.path)),
      };
      byPath.set(entry.path, item);
      list.push(item);
    }
  }
  return list;
}

/** True when a stop title adds information beyond the file's full path or bare filename. */
export function showNote(entry: Pick<FileEntry, "title" | "path" | "base">): boolean {
  return entry.title !== "" && entry.title !== entry.path && entry.title !== entry.base;
}

/** Scroll offset delta needed to keep an anchor card at its saved viewport position. */
export function scrollDelta(anchorTop: number, containerTop: number, savedOffset: number): number {
  return anchorTop - containerTop - savedOffset;
}

/** Counts open review findings across all stops, including "The whole change". */
export function openFindings(changes: Changes): number {
  const seen = new Set<string>();
  for (const stop of changes.stops) {
    for (const f of stop.findings ?? []) {
      if (f.state === "open") seen.add(f.id);
    }
  }
  return seen.size;
}

export function findingsNote(count: number): string {
  if (count <= 0) return "";
  return `${count} finding${count === 1 ? "" : "s"}, in the terminal’s Review`;
}

export function diffRowNumber(row: DiffRow): number | undefined {
  if (row.kind === "skip") return undefined;
  if (row.kind === "del") return row.old;
  return row.new ?? row.old;
}

export function diffRowSign(row: DiffRow): "" | " " | "-" | "+" {
  if (row.kind === "add") return "+";
  if (row.kind === "del") return "-";
  if (row.kind === "same") return " ";
  return "";
}

/** Whether a name in the conversation is this file: it can be the whole path or from the root of the folder. */
export const sameFile = (said: string, file: string): boolean => said === file || said.endsWith(`/${file}`);

/** The files under their folders, in the order they stand: none moves, so a folder that comes again is named again. */
export function byFolder<T extends { dir: string }>(files: readonly T[]): [string, T[]][] {
  const runs: [string, T[]][] = [];
  for (const file of files) {
    const last = runs.at(-1);
    if (last?.[0] === file.dir) last[1].push(file);
    else runs.push([file.dir, [file]]);
  }
  return runs;
}

/** From this many files on they stand as a tree. */
export const TREE_FROM = 8;

export type TreeRow<T> = { depth: number } & ({ folder: string; path: string; open: boolean } | { file: T });

interface Folder<T> {
  folders: Map<string, Folder<T>>;
  /** its files and folders, in the order each first came */
  order: ({ name: string } | { file: T })[];
}

/** The files as a tree, row by row: a folder that only holds a folder is named with it, and nothing under a closed one. */
export function treeRows<T extends { dir: string }>(files: readonly T[], closed: ReadonlySet<string>): TreeRow<T>[] {
  const fresh = (): Folder<T> => ({ folders: new Map(), order: [] });
  const root = fresh();
  for (const file of files) {
    let at = root;
    for (const name of file.dir.split("/").filter(Boolean)) {
      let next = at.folders.get(name);
      if (!next) {
        at.folders.set(name, (next = fresh()));
        at.order.push({ name });
      }
      at = next;
    }
    at.order.push({ file });
  }
  const rows: TreeRow<T>[] = [];
  const walk = (at: Folder<T>, under: string, depth: number): void => {
    for (const its of at.order) {
      if ("file" in its) {
        rows.push({ depth, file: its.file });
        continue;
      }
      let names = its.name;
      let inner = at.folders.get(its.name)!;
      while (inner.order.length === 1 && "name" in inner.order[0]!) {
        const next = inner.order[0].name;
        names += `/${next}`;
        inner = inner.folders.get(next)!;
      }
      const path = under + names;
      const open = !closed.has(path);
      rows.push({ depth, folder: names, path, open });
      if (open) walk(inner, `${path}/`, depth + 1);
    }
  };
  walk(root, "", 0);
  return rows;
}

export interface Step {
  to: "file" | "change" | "finding";
  way: 1 | -1;
}

/** The terminal review's keys: J and K a file, n and N a finding, "]" or "[" then h (a change), f (a file) or t (a finding). */
export function stepOf(before: string, key: string): Step | undefined {
  if (before === "]" || before === "[") {
    const to = key === "h" ? "change" : key === "f" ? "file" : key === "t" ? "finding" : undefined;
    return to && { to, way: before === "]" ? 1 : -1 };
  }
  if (key === "J" || key === "K") return { to: "file", way: key === "J" ? 1 : -1 };
  if (key === "n" || key === "N") return { to: "finding", way: key === "n" ? 1 : -1 };
  return undefined;
}

/** Of places down a page, the next one past `from`, or the one before it. */
export function nextAt(tops: readonly number[], from: number, way: 1 | -1): number | undefined {
  const i = way === 1 ? tops.findIndex((top) => top > from + 2) : tops.findLastIndex((top) => top < from - 2);
  return i === -1 ? undefined : i;
}

/** A file the server can show as a picture: it says by the first bytes whether it is one. Never an svg, which is text. */
export const isPicture = (path: string): boolean => /\.(png|jpe?g|gif|webp)$/i.test(path);

export interface OpenedFileState<T = unknown, P = unknown> {
  thread: ThreadId;
  path: string;
  result?: T;
  picture?: P;
  error?: string;
}

/** Starts or continues loading an opened file: switching thread or file resets it, while refreshing on `mark` keeps the shown file. */
export function beginOpenedFile<T, P>(
  prev: OpenedFileState<T, P> | undefined,
  thread: ThreadId,
  path: string,
): { state: OpenedFileState<T, P>; fresh: boolean } {
  if (prev?.thread === thread && prev.path === path) return { state: prev, fresh: false };
  return { state: { thread, path }, fresh: true };
}

/** Applies a `file` RPC answer: jumps focus only on the initial load, and clears stale content if a refresh fails. */
export function applyOpenedFile<T, P>(
  prev: OpenedFileState<T, P> | undefined,
  thread: ThreadId,
  path: string,
  answer: { result: T; picture?: P } | { error: string },
): { state: OpenedFileState<T, P>; jump: boolean } {
  if ("error" in answer) return { state: { thread, path, error: answer.error }, jump: false };
  const initial = prev?.thread !== thread || prev.path !== path || prev.result === undefined;
  return {
    state: { thread, path, result: answer.result, ...(answer.picture !== undefined && { picture: answer.picture }) },
    jump: initial,
  };
}

/** How wide to decode a picture so that neither of its sides is over `MOST`; undefined: as it is. */
export function fitWidth(width: number, height: number): number | undefined {
  const over = Math.max(width, height) / MOST_PIXELS;
  return over > 1 ? Math.max(1, Math.floor(width / over)) : undefined;
}
const MOST_PIXELS = 1600;
