// A trial, not part of the page: five of UI SDK's parts in Preact, under mallee's own policy. See features/web-next/PARTS-FROM.md.
import "@ui-sdk/web/dialog";
import "@ui-sdk/web/menu";
import "@ui-sdk/web/trigger-menu";
import "@ui-sdk/web/tree";
import "@ui-sdk/web/resizable";
import { render } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import "./trial.css";

/** A part says what happened by an event of its own, with `detail`. */
function useOn<D>(event: string, then: (detail: D) => void) {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    const at = ref.current;
    const hear = (e: Event) => then((e as CustomEvent<D>).detail);
    at?.addEventListener(event, hear);
    return () => at?.removeEventListener(event, hear);
  }, [event, then]);
  return ref;
}

const TRIGGERS = [
  { char: "/", items: ["compact", "clear", "model"] },
  { char: "@", items: ["src/till.ts", "src/print.css", "README.md"] },
];
const THREADS = [
  { value: "shop", label: "shop", children: [{ value: "till", label: "Fix the till total" }, { value: "labels", label: "Price labels" }] },
  { value: "garden", label: "garden", children: [{ value: "beds", label: "Water the beds" }, { value: "frost", label: "Frost warning" }] },
];

function Page() {
  const [log, setLog] = useState<string[]>([]);
  const say = (what: string) => setLog(all => [...all, what]);
  const menu = useOn<{ value?: string }>("action", d => say(`menu ${d.value ?? ""}`));
  const dialog = useOn<{ value: boolean; reason: string }>("openchange", d => say(`dialog ${d.value ? "open" : "closed"} ${d.reason}`));
  const tree = useOn<{ value: string | null }>("valuechange", d => say(`tree ${d.value ?? ""}`));
  // (ours: Escape that no part took counts towards "twice stops")
  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape" && !e.defaultPrevented) say("esc reached the page"); };
    addEventListener("keydown", esc);
    return () => removeEventListener("keydown", esc);
  }, []);
  return (
    <ui-resizable class="split">
      <ui-resizable-panel default-size="28" min-size="15">
        <ui-tree aria-label="Threads" ref={tree} default-expanded="shop garden" items={THREADS} />
      </ui-resizable-panel>
      <ui-resizable-handle aria-label="Resize the threads" />
      <ui-resizable-panel>
        <header>
          <b>Fix the till total</b>
          <ui-menu ref={menu}>
            <ui-menu-trigger><button aria-label="Thread menu">⋯</button></ui-menu-trigger>
            <ui-menu-content>
              <ui-menu-item value="rename">Rename</ui-menu-item>
              <ui-menu-item value="archive">Archive</ui-menu-item>
              <ui-menu-separator />
              <ui-menu-item value="delete">Delete…</ui-menu-item>
            </ui-menu-content>
          </ui-menu>
          <ui-dialog ref={dialog}>
            <ui-dialog-trigger><button>Delete…</button></ui-dialog-trigger>
            <ui-dialog-backdrop hidden />
            <ui-dialog-content hidden>
              <ui-dialog-title>Delete this thread?</ui-dialog-title>
              <ui-dialog-description>Its conversation is removed from this computer.</ui-dialog-description>
              <div class="row">
                <ui-dialog-close><button>Cancel</button></ui-dialog-close>
                <button class="bad" onClick={() => say("deleted")}>Delete</button>
              </div>
            </ui-dialog-content>
          </ui-dialog>
        </header>
        <ui-trigger-menu triggers={TRIGGERS}>
          <ui-trigger-menu-input><textarea aria-label="Message" rows={3} placeholder="Write to claude" /></ui-trigger-menu-input>
        </ui-trigger-menu>
        <pre id="log">{log.join("\n")}</pre>
      </ui-resizable-panel>
    </ui-resizable>
  );
}
render(<Page />, document.getElementById("root")!);
