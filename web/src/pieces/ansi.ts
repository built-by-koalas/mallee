// A command's output with the colours it wrote, as runs of text and a class each. Never markup: an escape code that isn't a
// colour says nothing and is left out, as is one that the server's cut of a long line broke off.

export interface Run {
  text: string;
  /** none: the card's own colour */
  cls?: string;
}

// (the eight, then their bright ones; black and white are the page's own greys, which can be read on both grounds)
const COLOURS = ["an-plain", "an-red", "an-green", "an-yellow", "an-blue", "an-magenta", "an-cyan", "an-plain"];

// CSI ("ESC [ … letter"), OSC ("ESC ] … BEL or ESC \"), any other escape, and one without its end.
const ESCAPE = /\x1b(?:\[([0-9;:?]*)[ -/]*([@-~])?|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[@-_]?)/g;
const CONTROL = /[\x00-\x08\x0b-\x1f\x7f]/g;

interface Pen {
  colour?: string | undefined;
  bold?: boolean;
  dim?: boolean;
}

function colourOf(n: number): string | undefined {
  if (n >= 30 && n <= 37) return COLOURS[n - 30];
  if (n >= 90 && n <= 97) return n === 90 ? "an-grey" : COLOURS[n - 90];
  return undefined;
}

/** "ESC [ params m" changes the pen. A background isn't drawn, and of the 256 colours only the first sixteen are known. */
function paint(pen: Pen, params: string): void {
  const all = params.split(/[;:]/).map(Number);
  for (let i = 0; i < all.length; i++) {
    const n = all[i]!;
    if (n === 0) {
      pen.colour = undefined;
      pen.bold = pen.dim = false;
    } else if (n === 1) pen.bold = true;
    else if (n === 2) pen.dim = true;
    else if (n === 22) pen.bold = pen.dim = false;
    else if (n === 39) pen.colour = undefined;
    else if (n === 38 || n === 48) {
      const of = all[i + 1];
      const at = all[i + 2];
      if (n === 38) pen.colour = of === 5 && at !== undefined && at < 16 ? colourOf(at < 8 ? 30 + at : 82 + at) : undefined;
      i += of === 5 ? 2 : of === 2 ? 4 : 0;
    } else pen.colour = colourOf(n) ?? pen.colour;
  }
}

/** Each line's runs. A colour left open goes on into the next line, as in a terminal. */
export function ansiLines(lines: readonly string[]): Run[][] {
  const pen: Pen = {};
  return lines.map((line) => {
    // (a line written over itself, as a progress is, reads as what it ended with)
    const shown = line.replace(/\r+$/, "");
    const runs: Run[] = [];
    const say = (said: string): void => {
      const text = said.replace(CONTROL, "");
      if (text === "") return;
      const cls = [pen.colour, pen.bold && "an-bold", pen.dim && "an-dim"].filter(Boolean).join(" ");
      runs.push(cls === "" ? { text } : { text, cls });
    };
    const from = shown.lastIndexOf("\r") + 1;
    let at = 0;
    for (const found of shown.matchAll(ESCAPE)) {
      if (found.index >= from) say(shown.slice(Math.max(at, from), found.index));
      if (found[2] === "m") paint(pen, found[1] ?? "");
      at = found.index + found[0].length;
    }
    say(shown.slice(Math.max(at, from)));
    return runs;
  });
}

/** The words alone, as they are copied. */
export const plain = (lines: readonly Run[][]): string => lines.map((runs) => runs.map((r) => r.text).join("")).join("\n");
