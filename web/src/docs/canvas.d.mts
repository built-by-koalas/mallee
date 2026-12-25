import type { DesignFrame } from "../wire.ts";
export type FramePoint = { node: HTMLElement; path: number[]; tags: string[]; box: DOMRect };
export function frameStyle(frame: DesignFrame): string;
export function framePoint(root: Element, target: Element | null): FramePoint | null;
export const NO_TEXT: RegExp;
export function textField(hit: FramePoint): {ta: HTMLTextAreaElement; was: string};
