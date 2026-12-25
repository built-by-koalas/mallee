import { createContext, type ComponentChildren } from "preact";
import { useContext, useLayoutEffect, useRef, useState } from "preact/hooks";
import { lettersOn, setLetters as keepLetters } from "../letters.ts";
import { nameOf } from "../list.ts";
import { Icon, Logo } from "../Marks.tsx";
import type { Route } from "../route.ts";
import { resolveOs } from "../start/logic.ts";
import type { Halt, StopAsk } from "../stop/calls.ts";
import { Halting, StopDialog } from "../stop/Stop.tsx";
import { Tell } from "../tells/Tell.tsx";
import type { Row, ThreadId } from "../wire.ts";
import type { FindAsk, Mark } from "./calls.ts";
import { Delete, End } from "./Delete.tsx";
import { Find } from "./Find.tsx";
import { Keys } from "./Keys.tsx";
import { heard, itemsOf, PHOTO, markOf, nextWaits, type Act } from "./menu.ts";
import { Menu, Name } from "./Menu.tsx";

type Where = "list" | "top";
interface Keeping {
  mac: boolean;
  host: string | undefined;
  /** whose name is being written, and where */
  renames: { thread: ThreadId; where: Where } | undefined;
  find: () => void;
  keys: () => void;
  tell: () => void;
  menu: (row: Row, at: Element, changes?: Changes) => void;
  rename: (row: Row, name: string) => Promise<string | undefined>;
  renamed: () => void;
}
const Here = createContext<Keeping | undefined>(undefined);

const dotsOf = (thread: ThreadId): HTMLElement | undefined =>
  [...document.querySelectorAll<HTMLElement>("[data-menu]")].find((el) => el.dataset["menu"] === thread && el.checkVisibility());

/** Finding a thread, the menu of each, and the keys, around the whole page. */
export function Day({ frame = false, ask, rows, stopped = [], host, open, switches, up, go, children }: { frame?: boolean; ask: FindAsk & StopAsk; rows: readonly Row[] | undefined; /** the stops of all agents that stand */ stopped?: readonly Halt[] | undefined; host: string | undefined; open: ThreadId | undefined; switches: boolean; up: boolean; go: (to: Route) => void; children: ComponentChildren }) {
  const [over, setOver] = useState<"find" | "keys" | "tell" | { row: Row; at: Element; asks?: "end" | "delete"; changes?: Changes | undefined }>();
  const [halts, setHalts] = useState<{ step: "stop" | "lift"; place?: string }>();
  const [renames, setRenames] = useState<Keeping["renames"]>();
  const [note, setNote] = useState<{ says: string; undo?: () => void }>();
  const [letters, setLetters] = useState(lettersOn);
  const mac = resolveOs(undefined); // (the computer the browser is on, not mallee's)
  const close = (): void => setOver(undefined);
  // (an answer can come long after the press, with another thread open)
  const now = useRef(open);
  now.current = open;

  const mark = (row: Row, to: Mark, undo?: Mark): void => {
    setNote(undefined);
    void ask("mark", { thread: row.thread, ...to }, crypto.randomUUID()).then((told) => {
      if ("error" in told) setNote({ says: told.code === "maybe" ? `Nobody knows whether that was done. ${told.error}` : `Nothing was changed. ${told.error}` });
      else if (undo) setNote({ says: `“${nameOf(row)}” ${"archived" in to ? "is archived" : "is hidden until it replies"}.`, undo: () => mark(row, undo) });
    });
  };
  const act = (what: Act, row: Row, at: Element): void => {
    if (what === "delete" || what === "end") return setOver({ row, at, asks: what });
    close();
    // (at once: a browser opens its chooser only within the press)
    if (what === "photo") document.getElementById("add-photo")?.click();
    else if (what === "rename") setRenames({ thread: row.thread, where: at.closest(".side") ? "list" : "top" });
    else mark(row, markOf(what, row), what === "hide" ? { hidden: false } : what === "archive" ? { archived: false } : undefined);
  };

  // The field is gone, and nothing else took the keyboard: it goes on at that thread.
  const named = useRef<ThreadId | undefined>(undefined);
  useLayoutEffect(() => {
    if (named.current !== undefined && !renames && document.activeElement === document.body) (dotsOf(named.current) ?? document.querySelector<HTMLElement>(".main h1"))?.focus();
    named.current = renames?.thread;
  }, [renames]);

  const latest = useRef<(e: KeyboardEvent) => void>(() => {});
  // (0 is when the page was loaded: a letter right after that isn't one after a "g")
  const g = useRef(-Infinity);
  latest.current = (e) => {
    if (e.defaultPrevented || document.querySelector("dialog[open]")) return;
    const writes = e.target instanceof Element && e.target.closest("textarea, select, [contenteditable], .sw, input:not([type=radio], [type=checkbox])") !== null;
    const goes = heard({ key: e.key, ctrl: e.ctrlKey, meta: e.metaKey, alt: e.altKey, no: e.repeat || e.isComposing || e.keyCode === 229, writes }, e.timeStamp - g.current < 1500, mac === "mac", letters);
    // (Shift alone, on the way to a "?", is no key)
    if (e.key !== "Shift") g.current = goes === "g" ? e.timeStamp : -Infinity;
    if (goes === undefined || goes === "g") return;
    // (the start page's box takes no keys by itself: elsewhere an "n" stays what it was)
    const home = goes === "write" ? document.querySelector<HTMLElement>(".at-home textarea") : undefined;
    if (goes === "write" && !home) return;
    e.preventDefault();
    const row = rows?.find((r) => r.thread === open);
    if (home) home.focus();
    else if (goes === "find" && frame) window.dispatchEvent(new Event("mallee-find"));
    else if (goes === "find" || goes === "keys") setOver(goes);
    else if (goes === "read") document.querySelector<HTMLElement>("[data-all-read]")?.click(); // (the inbox has it, while there is something)
    else if (goes === "inbox" || goes === "usage") go({ at: goes });
    else if (goes === "waits") {
      const next = nextWaits(rows ?? [], open);
      if (next !== undefined) go({ at: "thread", thread: next });
    } else if (open !== undefined && goes === "changes") go({ at: "changes", thread: open });
    else if (row && itemsOf(row, host).length > 0) {
      const at = dotsOf(row.thread) ?? document.querySelector(".top .title");
      if (at) setOver({ row, at });
    }
  };
  // (with the draw, as the others: what is there to see hears its key)
  useLayoutEffect(() => {
    const key = (e: KeyboardEvent): void => latest.current(e);
    // (before the page's own parts: the "n" after a "g" is not the review's)
    addEventListener("keydown", key, !frame);
    return () => removeEventListener("keydown", key, !frame);
  }, [frame]);

  /** One that was asked about is done. Another question can stand there by now. */
  const done = (row: Row, says: string): void => {
    setOver((is) => (typeof is === "object" && is.row.thread === row.thread ? undefined : is));
    setNote({ says });
  };
  const keeping: Keeping = {
    mac: mac === "mac", host, renames,
    find: () => frame ? window.dispatchEvent(new Event("mallee-find")) : setOver("find"),
    keys: () => setOver("keys"),
    tell: () => setOver("tell"),
    menu: (row, at, changes) => setOver({ row, at, changes }),
    rename: async (row, name) => {
      const told = await ask("rename", { thread: row.thread, name }, crypto.randomUUID());
      return "error" in told ? told.error : undefined;
    },
    renamed: () => setRenames(undefined),
  };
  return (
    <Here.Provider value={keeping}>
      <Halting.Provider value={{ stopped, works: rows?.filter((r) => r.state === "working").length ?? 0, stop: () => { close(); setHalts({ step: "stop" }); }, lift: (place) => { close(); setHalts({ step: "lift", place }); } }}>
      {children}
      {over === "find" && <Find rows={rows ?? []} others={rows?.some((r) => r.machine !== host) ?? false} open={open} ask={ask} up={up} onClose={close} />}
      {over === "tell" && <Tell onClose={close} />}
      {over === "keys" && <Keys mac={mac === "mac"} switches={switches} letters={letters} onLetters={(on) => { keepLetters(on); setLetters(on); }} onClose={close} />}
      {typeof over === "object" && over.asks === "delete" && (
        <Delete
          key={`delete ${over.row.thread}`}
          row={over.row}
          ask={ask}
          onArchive={() => act("archive", over.row, over.at)}
          onDone={({ kept }) => {
            done(over.row, `“${nameOf(over.row)}” is deleted. Its file is in ${kept}`);
            if (now.current === over.row.thread) go({ at: "list" });
          }}
          onLate={(says) => setNote({ says })}
          onClose={close}
        />
      )}
      {typeof over === "object" && over.asks === "end" && (
        <End
          key={`end ${over.row.thread}`}
          row={over.row}
          ask={ask}
          onDone={({ ended }, shown) => done(over.row, `${shown?.agent?.name ?? over.row.agent} has ended in “${nameOf(over.row)}”${ended === 1 ? "" : ended === 2 ? ", with its helper" : `, with its ${ended - 1} helpers`}.`)}
          onLate={(says) => setNote({ says })}
          onClose={close}
        />
      )}
      {typeof over === "object" && !over.asks && <Menu key={over.row.thread} items={[...(over.changes ? [{ act: "changes" as const, key: "c", label: over.changes.label }] : []), ...(over.at.closest("header.top") && document.getElementById("add-photo") ? [PHOTO] : []), ...itemsOf(over.row, host)]} name={nameOf(over.row)} at={over.at.getBoundingClientRect()} letters={letters} onAct={(what) => { if (what !== "changes") return act(what, over.row, over.at); close(); over.changes?.go(); }} onClose={close} />}
      </Halting.Provider>
      {halts && (
        <StopDialog
          key={halts.step}
          first={halts}
          thread={open}
          stopped={stopped}
          ask={ask}
          onEnd={(thread) => {
            const row = rows?.find((r) => r.thread === thread);
            setHalts(undefined);
            if (row) setOver({ row, at: document.body, asks: "end" });
          }}
          canEnd={(thread) => rows?.some((r) => r.thread === thread) === true}
          onNote={(says) => setNote({ says })}
          onClose={() => setHalts(undefined)}
        />
      )}
      <div class="day-note" role="status">
        {note && <><span>{note.says}</span>{note.undo && <button type="button" class="link" onClick={note.undo}>Undo</button>}<button type="button" class="tic" aria-label="Close" onClick={() => setNote(undefined)}><Icon of="close" /></button></>}
      </div>
    </Here.Provider>
  );
}

/** Under Usage, in the list. */
export function FindRow({label = "Find"}: {label?:string}) {
  const here = useContext(Here);
  return here ? <button type="button" class="row" aria-haspopup="dialog" onClick={here.find}><Icon of="find" /><span class="name">{label}</span><kbd class="count">{here.mac ? "⌘K" : "Ctrl K"}</kbd></button> : null;
}

/** At the foot of the list. */
export function KeysButton() {
  const here = useContext(Here);
  return here ? <button type="button" class="tic day-keys" aria-label="Keys" title="Keys" aria-haspopup="dialog" onClick={here.keys}><Icon of="keys" /></button> : null;
}

/** Beside it. */
export function TellButton() {
  const here = useContext(Here);
  return here ? <button type="button" class="tic" aria-label="Notifications" title="Notifications" aria-haspopup="dialog" onClick={here.tell}><Icon of="bell" /></button> : null;
}

/** The way to the changes, as the head hands it to its "…". */
export interface Changes { label: string; go(): void }

/** "…" on a thread's row, and in a narrow window at the head of its page. Nothing where nothing can be done with it. */
export function Dots({ row, changes }: { row: Row; changes?: Changes | undefined }) {
  const here = useContext(Here);
  if (!here || (itemsOf(row, here.host).length === 0 && !changes)) return null;
  const says = `What to do with “${nameOf(row)}”`;
  return <button type="button" class="tic day-dots" data-menu={row.thread} aria-label={says} title="More" aria-haspopup="menu" onClick={(e) => here.menu(row, e.currentTarget, changes)} />;
}

/** The field for a new name where this one's is being written, else what stands there always. */
export function Named({ row, where, children }: { row: Row | undefined; where: Where; children: ComponentChildren }) {
  const here = useContext(Here);
  if (!here || !row || here.renames?.thread !== row.thread || here.renames.where !== where) return <>{children}</>;
  const name = <Name name={nameOf(row)} onSave={(to) => here.rename(row, to)} onDone={here.renamed} />;
  return where === "list" ? <span class="row thread"><Logo agent={row.agent} /><span class="glyph" />{name}</span> : name;
}
