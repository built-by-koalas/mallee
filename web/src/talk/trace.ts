// A stack trace's frames in other people's code are folded away; the message and the project's own lines stay, and no
// line is lost (PARTS-AGENTS.md).
export interface Part { lines: readonly string[]; folded: boolean }

const THEIRS = /(?:^\s*at .*|^\s*File ")(?:.*[/\\])?(?:node_modules[/\\]|node:internal|\.cargo[/\\]registry|rustc[/\\]|site-packages[/\\])/;

/** The output in parts. A single foreign line stays: folding it would save nothing. */
export function folded(lines: readonly string[]): Part[] {
  const out: { lines: string[]; folded: boolean }[] = [];
  let run: string[] = [];
  const keep = (some: readonly string[]): void => {
    if (some.length === 0) return;
    const last = out.at(-1);
    if (last && !last.folded) last.lines.push(...some);
    else out.push({ lines: [...some], folded: false });
  };
  const end = (): void => {
    if (run.length > 1) out.push({ lines: run, folded: true });
    else keep(run);
    run = [];
  };
  for (const [i, line] of lines.entries()) {
    // (Python says the line of code under its frame)
    if (THEIRS.test(line) || (/^ {4}/.test(line) && /^\s*File "/.test(lines[i - 1] ?? "") && run.at(-1) === lines[i - 1])) run.push(line);
    else { end(); keep([line]); }
  }
  end();
  return out;
}
