// Pure helpers and state transitions for the read-only Changes view.
import type { Changes, DiffRow, ThreadId } from "../wire.ts";

export interface ChangesState {
  thread: ThreadId;
  changes?: Changes;
  error?: string;
  loading: boolean;
}

export function beginChanges(prev: ChangesState | undefined, thread: ThreadId): ChangesState {
  if (prev !== undefined && prev.thread === thread) {
    return { ...prev, loading: true };
  }
  return { thread, loading: true };
}

export function finishChanges(prev: ChangesState, thread: ThreadId, changes: Changes): ChangesState {
  if (prev.thread !== thread) return prev;
  return { thread, changes, loading: false };
}

export function failChanges(prev: ChangesState, thread: ThreadId, error: string): ChangesState {
  if (prev.thread !== thread) return prev;
  return { ...prev, error, loading: false };
}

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

export function fileParts(path: string): { base: string; dir: string } {
  const cut = path.lastIndexOf("/");
  if (cut < 0) return { base: path, dir: "" };
  return { base: path.slice(cut + 1), dir: path.slice(0, cut) };
}

export function extOfPath(path: string): string {
  const { base } = fileParts(path);
  const dot = base.lastIndexOf(".");
  return dot >= 0 ? base.slice(dot + 1).toLowerCase() : "";
}

export function fileEntries(changes: Changes): FileEntry[] {
  return changes.stops.map((stop, i) => {
    const { base, dir } = fileParts(stop.file);
    return {
      id: `ch-file-${i}`,
      path: stop.file,
      base,
      dir,
      added: stop.added,
      removed: stop.removed,
      title: stop.title,
      why: stop.why,
      rows: stop.rows,
    };
  });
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
