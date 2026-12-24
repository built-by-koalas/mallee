// Talk at the left, the work at the right, and the edge between them can be moved: UI SDK's resizable, the one part taken from it
// (features/web-next/ui-sdk/TRIAL.md: the others are too big for what they add).
import { h, type ComponentChildren, type VNode } from "preact";
import { useEffect } from "preact/hooks";

/** The left stays the same element whether there is a right or not: what is typed and where it was read to stay. */
export function Split({ left, right }: { left: ComponentChildren; right: ComponentChildren | undefined }): VNode {
  // (by `h`: a tag of the library's own needs no type of ours this way)
  // Loaded when the right side first opens, so the page doesn't wait for it: the tags upgrade where they stand.
  const beside = right !== undefined && right !== false;
  useEffect(() => { if (beside) void import("@ui-sdk/web/resizable"); }, [beside]);
  return h("ui-resizable", { class: right ? "beside" : "beside alone" },
    h("ui-resizable-panel", { key: "left", class: "beside-talk", "min-size": "30" }, left),
    right && h("ui-resizable-handle", { key: "handle", class: "beside-edge", "aria-label": "Resize the work" }),
    right && h("ui-resizable-panel", { key: "right", class: "beside-files", "default-size": "48", "min-size": "25" }, right));
}
