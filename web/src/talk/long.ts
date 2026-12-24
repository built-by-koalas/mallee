/** Whether a message is so long that Canvas shows its beginning only: over six lines of about 70 letters. */
export const long = (text: string): boolean => text.split("\n").reduce((n, line) => n + Math.max(1, Math.ceil(line.length / 70)), 0) > 6;
