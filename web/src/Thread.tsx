import type { ComponentChildren } from "preact";
import { memo } from "preact/compat";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { Koala, Logo } from "./Marks.tsx";
import { Markdown, Words } from "./Markdown.tsx";
import { inline } from "./markdown.ts";
import { Diff, Terminal } from "./pieces/Cards.tsx";
import { Empty, Rows } from "./pieces/Empty.tsx";
import type { Desk, Sent } from "./desk.ts";
import { mayWrite } from "./desk.ts";
import { QuestionCard } from "./cards/Question.tsx";
import type { Link } from "./link.ts";
import type { AgentName, Turn } from "./wire.ts";
import { blocks, command, fileOf, label, marker, sameBlock, summary, type Block } from "./words.ts";
import type { Open } from "./world.ts";

/** How many blocks are drawn at first, and how many more each time the top comes near. */
const PAGE = 60;

export function Thread({ open, koala, now, ask, up, desk }: { open: Open; koala: boolean; now: number; ask: Link["ask"]; up: boolean; desk: Desk }) {
  const { entries, state } = open;
  const told = useMemo(() => blocks(entries ?? []), [entries]);
  const { sent } = desk.box(open.thread);
  // What is asked now stands in its card, not twice.
  const all = state?.asks && told.at(-1)?.kind === "question" && !told.at(-1)?.turns[0]?.answer ? told.slice(0, -1) : told;
  const going = sent.map((s) => <Going key={s.key} sent={s} open={open} up={up} desk={desk} />);
  if (!entries) {
    // Its state without a conversation: nothing was said in it yet. A moment is left for the conversation to come.
    if (!open.asked && !open.coming && state && sent.length === 0) return <div class="scroll late"><Nothing kept={state.transcript !== false} /></div>;
    return <div class="scroll"><div class="column">{sent.length > 0 && !open.coming ? going : <><Rows count={7} label="Reading the thread" /><p class="now late">Still opening. Words sent just before may still be on their way there.</p></>}</div></div>;
  }
  const last = all.at(-1);
  const folder = state?.cwd ?? "";
  return (
    <Log all={all} draw={(b) => <BlockView key={b.id} block={b} folder={folder} live={b === last && state?.busy === true} agent={state?.agent ?? ""} />}>
      {all.length === 0 && sent.length === 0 && state?.pending === undefined && <Nothing kept={state?.transcript !== false} />}
      {going}
      {sent.length === 0 && state?.pending !== undefined && <Person text={state.pending} note={state.unconfirmed ? "Sent, but no sign of it yet" : "Sending…"} />}
      {state?.writing && <Markdown text={state.writing} />}
      {state && !open.asked && !open.refused && <QuestionCard thread={open.thread} state={state} question={state.asks} ask={ask} up={up} />}
      {state && <Now open={open} koala={koala} now={now} />}
    </Log>
  );
}

const Nothing = ({ kept }: { kept: boolean }) =>
  kept ? <Empty title="Nothing said yet" /> : <Empty title="This conversation is on another machine">Open it there to read it. This window shows only what its agent does.</Empty>;

/** What the agent does now, under the conversation. */
function Now({ open, koala, now }: { open: Open; koala: boolean; now: number }) {
  const s = open.state;
  if (!s) return null;
  if (s.sign_in) return <p class="now wait">◆ {s.agent} asks you to sign in. Do that in its own terminal.</p>;
  if (s.asks) return null;
  if (!s.busy && !s.starting) {
    const says = open.note || (s.interrupted ? `You stopped ${s.agent}. What it changed so far is kept.` : "");
    return says ? <p class="now">{says}</p> : null;
  }
  const minutes = s.since ? Math.floor((now / 1000 - s.since) / 60) : 0;
  const parts = [minutes > 0 && `${minutes} min`, s.doing].filter(Boolean);
  return (
    <p class="now">
      {koala ? <Koala thinks={true} /> : <Logo agent={s.agent} />}
      <span role="status">{s.stopping ? "Stopping" : s.starting ? "Starting" : "Working"}</span>
      {parts.length > 0 && <span class="doing">· {parts.join(" · ")}</span>}
    </p>
  );
}

/** The conversation, at its end as long as nobody scrolls away from it. The earlier part is drawn as it is come to. */
function Log({ all, draw, children }: { all: Block[]; draw: (block: Block) => ComponentChildren; children: ComponentChildren }) {
  const box = useRef<HTMLDivElement>(null);
  const column = useRef<HTMLDivElement>(null);
  const follows = useRef(true);
  const was = useRef(0);
  /** How far the end was before more was drawn above. */
  const fromEnd = useRef<number | undefined>(undefined);
  const [away, setAway] = useState(false);
  const [first, setFirst] = useState(() => Math.max(0, all.length - PAGE));

  // A conversation told anew can be shorter than it was.
  const from = Math.min(first, Math.max(0, all.length - PAGE));

  const earlier = (): void => {
    if (!box.current || from === 0) return;
    fromEnd.current = box.current.scrollHeight - box.current.scrollTop;
    setFirst(Math.max(0, from - PAGE));
  };
  const toEnd = (): void => {
    follows.current = true;
    setAway(false);
    box.current?.scrollTo({ top: box.current.scrollHeight });
  };

  const gap = (): number => (box.current ? box.current.scrollHeight - box.current.scrollTop - box.current.clientHeight : 0);
  /** Something was pressed: it stays where it is, and what it opens is below it. */
  const pressed = (e: MouseEvent): void => {
    if (!(e.target instanceof Element) || !e.target.closest("button")) return;
    follows.current = false;
    requestAnimationFrame(() => {
      follows.current ||= gap() <= 1;
      setAway(!follows.current);
    });
  };

  useLayoutEffect(() => {
    if (!box.current) return;
    if (fromEnd.current !== undefined) box.current.scrollTop = box.current.scrollHeight - fromEnd.current;
    else if (follows.current) box.current.scrollTop = box.current.scrollHeight;
    fromEnd.current = undefined;
  });
  useEffect(() => {
    // The window's size changes, or a card opens: the end stays the end.
    const watch = new ResizeObserver(() => {
      if (follows.current && box.current) box.current.scrollTop = box.current.scrollHeight;
    });
    if (box.current) watch.observe(box.current);
    if (column.current) watch.observe(column.current);
    return () => watch.disconnect();
  }, []);

  return (
    <div class="log">
      <div
        class="scroll"
        ref={box}
        tabIndex={0}
        role="region"
        aria-label="Conversation"
        onScroll={(e) => {
          const { scrollTop, clientHeight } = e.currentTarget;
          // Up is always somebody's wish, however little; down to near the end is one to follow it again.
          follows.current = gap() <= 1 || (gap() < 40 && scrollTop > was.current);
          was.current = scrollTop;
          setAway(!follows.current);
          if (scrollTop < clientHeight) earlier();
        }}
      >
        <div class="column" ref={column} onClick={pressed}>
          {from > 0 && <button class="more" onClick={earlier}>Show earlier messages</button>}
          {all.slice(from).map(draw)}
          {children}
        </div>
      </div>
      {away && <button class="end" onClick={toEnd}>↓ To the latest</button>}
    </div>
  );
}

interface BlockProps {
  block: Block;
  folder: string;
  live: boolean;
  agent: AgentName;
}

const BlockView = memo(
  function BlockView({ block, folder, live, agent }: BlockProps) {
    const t = block.turns[0];
    if (!t) return null;
    switch (block.kind) {
      case "person":
        return <Person text={t.text} />;
      case "prose":
        return <Markdown text={t.text} />;
      case "edit":
        return <><Steps block={block} folder={folder} /><Diff turn={t} file={fileOf(t, folder)} /></>;
      case "command":
        return <Terminal turn={t} command={command(t) ?? t.text} running={t.status === "running" || (live && t.status === "")} />;
      case "thought":
        return <Fold says={summary(block.turns, folder)}><Markdown text={t.text} /></Fold>;
      case "news":
        return <Fold says={{ parts: [{ text: "News from a helper", name: false }], failed: 0 }}><Markdown text={t.text.split("\n").slice(1).join("\n") || t.text} /></Fold>;
      case "helpers":
        return <ul class="helpers">{block.turns.map((h) => <Helper key={h.n} turn={h} live={live} />)}</ul>;
      case "question":
        return <Asked turn={t} agent={agent} />;
      case "tools":
        return <Steps block={block} folder={folder} />;
      case "marker":
        return <p class="marker">{marker(t)}</p>;
    }
  },
  (a, b) => sameBlock(a.block, b.block) && a.folder === b.folder && a.live === b.live && a.agent === b.agent,
);

/** Words of this window that no turn has yet, and what became of them. */
function Going({ sent, open, up, desk }: { sent: Sent; open: Open; up: boolean; desk: Desk }) {
  const agent = open.state?.agent ?? "The agent";
  const again = (says: string) => <button disabled={!up || !mayWrite(open)} onClick={() => desk.again(open, sent.key)}>{says}</button>;
  const back = (says: string) => <button onClick={() => desk.back(open.thread, sent.key)}>{says}</button>;
  return (
    <Person
      text={sent.text}
      bad={sent.at === "failed" || sent.at === "maybe"}
      note={
        sent.at === "failed" ? <>Not sent. {sent.error} {again("Try again")} {back("Change it")}</>
        : sent.at === "maybe" ? <>This may or may not have arrived. Look above before you send it again. {again("Send it again")} {back("Put it back in the box")}</>
        : sent.at === "sending" || !sent.late ? "Sending…"
        : open.state?.busy ? `Sent. ${agent} takes it up when it can.`
        : <>Sent, but {agent} hasn’t taken it up yet. Look above before you send it again. {back("Put it back in the box")}</>
      }
    />
  );
}

function Person({ text, note, bad = false }: { text: string; note?: ComponentChildren; bad?: boolean }) {
  return (
    <div class="person">
      <span class="avatar" aria-hidden="true">Y</span>
      <span class="hidden">You:</span>
      <Markdown text={text} />
      {note && <p class={bad ? "note bad" : "note"} role={bad ? "alert" : "status"}>{note}</p>}
    </div>
  );
}

function Fold({ says, children }: { says: ReturnType<typeof summary>; children: ComponentChildren }) {
  const [open, setOpen] = useState(false);
  return (
    <div class="steps">
      <button aria-expanded={open} onClick={() => setOpen(!open)}>
        <span class="says">{says.parts.map((p, i) => (p.name ? <b key={i}>{p.text}</b> : p.text))}</span>
        {says.failed > 0 && <span class="failed">· {says.failed} failed</span>}
        <span class="arrow" aria-hidden="true">{open ? "⌄" : "›"}</span>
      </button>
      {open && <div class="inside">{children}</div>}
    </div>
  );
}

const FAILED = new Set(["error", "rejected", "interrupted"]);

function Steps({ block, folder }: { block: Block; folder: string }) {
  return (
    <Fold says={summary(block.turns, folder)}>
      {block.turns.map((t) => (
        <div key={t.n}>
          <p class={FAILED.has(t.status) ? "failed" : undefined}>{FAILED.has(t.status) ? `${label(t)} · ${t.status}` : label(t)}</p>
          {t.output && <pre tabIndex={0}>{t.output}</pre>}
        </div>
      ))}
    </Fold>
  );
}

function helperState(t: Turn, live: boolean): [sign: string, kind: string, says: string] {
  if (t.status === "error") return ["✕", "failed", "ended"];
  if (t.status === "rejected" || t.status === "interrupted") return ["○", "idle", "stopped"];
  if (t.status === "running" || (live && t.status === "")) return ["●", "working", "working"];
  return ["✓", "idle", "done"];
}

function Helper({ turn, live }: { turn: Turn; live: boolean }) {
  const [sign, kind, says] = helperState(turn, live);
  const agent = turn.from;
  return (
    <li>
      <Logo agent={agent} />
      <span class="name">{turn.name || agent || "helper"}</span>
      <span class="task" title={turn.text}>{turn.text}</span>
      <span class={`glyph ${kind}`} aria-hidden="true">{sign}</span>
      <span class="count">{says}</span>
    </li>
  );
}

/** A question as it stands in the conversation: read, not answered here. */
function Asked({ turn, agent }: { turn: Turn; agent: AgentName }) {
  const picked = new Set(turn.asking?.picked?.map((n) => turn.options[n - 1]) ?? turn.options.filter((o) => o === turn.answer));
  return (
    <div class="asked">
      <p class={turn.answer ? "by" : "by wait"}>{turn.answer ? "✓" : "◆"} {agent} asked{!turn.answer && <span class="count"> · no answer yet</span>}</p>
      <p class="text"><Words of={inline(turn.text)} /></p>
      <ol>
        {turn.options.map((o, i) => (
          <li key={i} class={picked.has(o) ? "picked" : undefined}>
            <span class="count">{i + 1}</span> <Words of={inline(o)} />{picked.has(o) && <span class="tick" role="img" aria-label="chosen">✓</span>}
          </li>
        ))}
      </ol>
      {turn.answer && picked.size === 0 && <p class="tick">✓ {turn.answer}</p>}
    </div>
  );
}
