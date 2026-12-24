// The keys of the two layouts (CANVAS.md), apart from the page so that they can be tested.
export interface Pressed { code: string; key: string; ctrl: boolean; alt: boolean; meta: boolean; shift: boolean; composing: boolean }

/** Ctrl+N as in the terminal; Alt+N where the browser keeps Ctrl+N. On a Mac Alt+N types a letter, and AltGr is Ctrl with Alt. */
export const turns = ({ code, ctrl, alt, meta, shift }: Pressed, mac: boolean): boolean => code === "KeyN" && !meta && !shift && (ctrl ? !alt : alt && !mac);

/** From the page, Enter goes to the writing line, and only goes there: that press never sends. */
export const goesToLine = ({ key, ctrl, alt, meta, shift, composing }: Pressed): boolean => key === "Enter" && !ctrl && !alt && !meta && !shift && !composing;
