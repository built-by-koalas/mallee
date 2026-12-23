// Dev only (?sample=parts): every part of the page at a glance. The components are the page's own; the whole-screen
// states are the page itself on made-up data, in frames. Light or dark follows the computer.
import { render, type ComponentChildren } from "preact";
import { Answered } from "./cards/Answered.tsx";
import { Copy, Unsaid } from "./Unsaid.tsx";
import { Markdown } from "./Markdown.tsx";
import { Glyph, Koala, Logo } from "./Marks.tsx";
import { Empty, Rows } from "./pieces/Empty.tsx";
import { Diff, Terminal } from "./pieces/Cards.tsx";
import type { RowState, Turn } from "./wire.ts";

const turn = (more: Partial<Turn>): Turn => ({ n: 1, kind: "tool", text: "", at: "", status: "ok", options: [], from: "", to: "", note: "", output: "", lines: 0, took: 0, ...more });
const PATCH = "@@ -12 +12,2 @@\n-  return rows.reduce((sum, r) => sum + round(r.price), 0);\n+  // rounded once\n+  return round(rows.reduce((sum, r) => sum + r.price, 0));";
const edit = turn({ text: "Edited till.ts +2 −1", file: "/shop/src/till.ts", patch: PATCH });
const ran = (status: string, output: string) => turn({ text: "Ran npm test", note: "npm test", status, output, lines: 2 });

/** Each a screen of the page on made-up data: what it shows, its address. */
const SCREENS: [string, [string, string][]][] = [
  ["Sidebar rows", [["the list", "/?sample=shop"], ["many", "/?sample=many"], ["empty", "/?sample=empty"], ["stopped", "/?sample=stops"]]],
  ["Thread: head, messages, message box", [["working, with Stop", "/t/till?sample=shop"], ["at rest, empty box", "/t/shed?sample=shop"], ["code with Copy", "/t/window?sample=shop"], ["plan mode", "/t/window?sample=planRests"], ["modes", "/t/till?sample=modes"], ["long", "/t/shed?sample=long"], ["a new thread", "/new?sample=shop"]]],
  ["Question cards and plans", [["one of two", "/t/ask-one?sample=cards"], ["many", "/t/ask-many?sample=cards"], ["a set", "/t/ask-parts?sample=cards"], ["yes or no", "/t/ask-permission?sample=cards"], ["a plan", "/t/ask-plan?sample=cards"], ["still drawn", "/t/ask-wait?sample=cards"]]],
  ["Changes", [["changes", "/t/till/changes?sample=changes"], ["failed", "/t/till/changes?sample=changesFail"]]],
  ["Inbox", [["waiting", "/inbox?sample=cards"], ["shop", "/inbox?sample=shop"]]],
  ["Usage", [["usage", "/usage?sample=usage"], ["near", "/usage?sample=usageNear"], ["reached", "/usage?sample=usageReached"], ["refused", "/usage?sample=usageRefused"]]],
  ["Errors and empty", [["no connection", "/?sample=off"], ["no key", "/?sample=key"], ["thread gone", "/t/till?sample=gone"], ["taken elsewhere", "/t/till?sample=taken"], ["two agents, one cut off", "/t/paths?sample=cutOff"], ["start", "/start?sample=empty"]]],
];

const Group = ({ title, children }: { title: string; children: ComponentChildren }) => (
  <section style="margin:28px 0"><h2 style="font-size:13px;color:var(--t2);border-bottom:1px solid var(--line2)">{title}</h2>{children}</section>
);
const Line = ({ children }: { children: ComponentChildren }) => <div style="display:flex;flex-wrap:wrap;gap:12px;align-items:center;margin:8px 0">{children}</div>;

function Parts({ wide }: { wide: number }) {
  return (
    <main style="padding:16px;height:100dvh;overflow:auto;box-sizing:border-box">
      <p>Parts of the page. Frames <a href="?sample=parts&w=390">390</a> · <a href="?sample=parts&w=1280">1280</a></p>
      <Group title="Colours">
        <Line>{["bg", "side", "pop", "sel", "line2", "t1", "t2", "t3", "tint", "tint-t", "pri", "wait", "fail", "addt", "delt", "add", "del", "code"].map((c) => (
          <span style="font:11px var(--mono);text-align:center"><i style={`display:block;width:56px;height:32px;border:1px solid var(--line2);border-radius:6px;background:var(--${c})`} />{c}</span>
        ))}</Line>
      </Group>
      <Group title="Type">
        <h1>Heading one</h1><h2>Heading two</h2><p>Body words in the page’s type.</p><p style="color:var(--t2)">Second words</p><p style="color:var(--t3)">Third words</p><p style="font-family:var(--mono)">mono 0.335</p>
      </Group>
      <Group title="Signs">
        <Line>{(["idle", "working", "unread", "asks", "failed"] as RowState[]).map((s) => <span><Glyph state={s} /> {s}</span>)}<span><Glyph state="idle" held /> stopped</span></Line>
        <Line>{["claude", "codex", "agy", "grok", "opencode", "pi"].map((a) => <span><Logo agent={a} /> {a}</span>)}<Koala thinks={false} /><Koala thinks /></Line>
      </Group>
      <Group title="Buttons">
        <Line>
          <button type="button" class="b">Second</button><button type="button" class="b pri">Send</button><button type="button" class="b pri" disabled>Send off</button>
          <button type="button" class="b risk">Delete</button><button type="button" class="b" disabled>Off</button><button type="button" class="plain">Plain</button><button type="button" class="quiet">Quiet</button>
          <Copy text="npm test" says="Copy" />
        </Line>
      </Group>
      <Group title="Reply, code with Copy">
        <Markdown text={"Each row is rounded **before** it is added:\n\n- `total` in `till.ts`\n\n```sh\nmkdir beds\n```\n\n| Packet | Bed |\n|---|---|\n| Radish | long |"} />
      </Group>
      <Group title="Tool calls and changes (press to open)">
        <Diff turn={edit} file="src/till.ts" />
        <Terminal turn={ran("ok", "till: ok\n2 passed")} command="npm test" running={false} />
        <Terminal turn={ran("running", "till: three at 0.335 ... ok")} command="npm test" running />
        <Terminal turn={ran("error", "ls: beds: no such folder")} command="ls beds" running={false} />
      </Group>
      <Group title="Answered, unsaid, empty, loading">
        <Answered turn={turn({ kind: "question", text: "Which bed comes first?", options: ["The long bed", "The round bed"] })} agent="claude" />
        <Unsaid of={{ text: "Water the beds", sure: true }} />
        <Unsaid of={{ text: "Water the beds", sure: false }} />
        <Empty title="Nothing here yet">What is empty says so.</Empty>
        <Rows count={3} label="Loading" />
      </Group>
      {SCREENS.map(([title, shown]) => (
        <Group title={title}>
          <Line>{shown.map(([name, to]) => (
            <figure style="margin:0"><figcaption style="font-size:12px;color:var(--t3)">{name}</figcaption><iframe title={name} src={to} style={`width:${wide}px;height:${wide > 720 ? 720 : 700}px;border:1px solid var(--line2);border-radius:8px`} /></figure>
          ))}</Line>
        </Group>
      ))}
      <Group title="Not on this page yet"><p>Menus “/” and “…”, the model picker, Find, the dialogs Stop all and delete, file chips, comments on a plan: each opens only after a press.</p></Group>
    </main>
  );
}

export function parts(root: HTMLElement): void {
  render(<Parts wide={new URLSearchParams(location.search).get("w") === "1280" ? 1280 : 390} />, root);
}
