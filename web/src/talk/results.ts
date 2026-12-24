// "418 passed, 3 failed", only where it is read for sure (PARTS-AGENTS.md): the command is a known runner, alone on its
// line, and the output has that runner's own summary. Anything else stays the plain output.
export interface Results { passed: number; failed: number; /** the names of failed tests that the output still has */ names: string[] }

interface Runner { runs: RegExp; /** says it in several places, so the whole output is needed */ parts?: true; read(lines: readonly string[]): { passed: number; failed: number } | undefined; failed: RegExp }

const count = (line: string | undefined, of: RegExp): number => Number(line?.match(of)?.[1] ?? 0);
const last = (lines: readonly string[], of: RegExp): string | undefined => lines.findLast((l) => of.test(l));

const RUNNERS: Runner[] = [
  {
    runs: /^cargo test\b/,
    parts: true,
    // one line per test binary: all of them, summed
    read: (lines) => {
      const all = lines.filter((l) => /^test result: (ok|FAILED)\. \d+ passed; \d+ failed;/.test(l));
      return all.length === 0 ? undefined : { passed: all.reduce((n, l) => n + count(l, /(\d+) passed/), 0), failed: all.reduce((n, l) => n + count(l, /(\d+) failed/), 0) };
    },
    failed: /^test (\S+) \.\.\. FAILED$/,
  },
  {
    runs: /^(python3? -m )?pytest\b/,
    read: (lines) => {
      const sum = last(lines, /^=+ .*\b\d+ (passed|failed)\b.* in [\d.]+s.*=+$/);
      return sum === undefined ? undefined : { passed: count(sum, /(\d+) passed/), failed: count(sum, /(\d+) failed/) };
    },
    failed: /^FAILED (\S+)/,
  },
  {
    runs: /^(npm (run )?test|node --test|pnpm test|yarn test)\b/,
    // node's own summary; a script that runs something else prints none of it
    read: (lines) => {
      const passed = last(lines, /^(#|ℹ) pass \d+$/), failed = last(lines, /^(#|ℹ) fail \d+$/);
      return passed === undefined || failed === undefined ? undefined : { passed: count(passed, /(\d+)/), failed: count(failed, /(\d+)/) };
    },
    failed: /^(?:not ok \d+ -|✖) (.+?)(?: \([\d.]+ms\))?$/,
  },
];

/** `command` as it was run; `output`, which is only its last lines unless `whole`. */
export function results(command: string, output: string, whole: boolean): Results | undefined {
  // (a pipe or a second command could print a summary of its own)
  if (/[\n|;&<>]/.test(command.trim())) return undefined;
  const runner = RUNNERS.find((r) => r.runs.test(command.trim()));
  if (!runner || (runner.parts && !whole)) return undefined;
  const lines = output.split("\n").map((l) => l.trimEnd());
  const sum = runner.read(lines);
  if (!sum) return undefined;
  const names = sum.failed === 0 ? [] : [...new Set(lines.flatMap((l) => l.match(runner.failed)?.[1] ?? []))];
  return { ...sum, names };
}
