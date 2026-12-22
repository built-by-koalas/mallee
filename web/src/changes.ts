// Pure helpers for the read-only Changes view.
import type { Changes, DiffRow } from "./wire.ts";

export type ChangesState =
  | { at: "loading" }
  | { at: "ready"; changes: Changes }
  | { at: "error"; error: string };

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
      id: `changes-file-${i}`,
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

export function locationNote(project: string | undefined, agent: string | undefined, ownCopy: boolean | undefined): string | undefined {
  if (ownCopy === true) {
    if (project && agent) {
      return `They are in this thread\u2019s own copy, your ${project} folder is as it was. Tell ${agent} when you want them there.`;
    }
    return "They are in this thread\u2019s own copy.";
  }
  if (ownCopy === false && project) {
    return `They are in your ${project} folder already.`;
  }
  return undefined;
}
