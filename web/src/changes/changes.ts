// Pure helpers for the read-only Changes view.
import type { Changes, DiffRow } from "../wire.ts";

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
}

export interface FileListItem {
  id: string;
  path: string;
  base: string;
  dir: string;
  added: number;
  removed: number;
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
    });
  }
  return entries;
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
