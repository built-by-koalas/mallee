import { render } from "preact";
import { keepsDrops, pictureOf, picturesFrom } from "./Added.tsx";
import { App, titleOf, type Does, type Shown } from "./App.tsx";
import { Desk, NEW, type Memory, type Start } from "./desk.ts";
import { withAdded } from "./places.ts";
import { comes, list, nothing } from "./list.ts";
import { Laid, LIES } from "./find/find.ts";
import { connect, type Connect, type Link, type Status } from "./link.ts";
import { hasEdits } from "./editing.ts";
import { laid } from "./talk/Mode.tsx";
import { href, route, threadOf, type Route } from "./route.ts";
import { read, type Enter, type Entered, type FromServer, type ThreadId } from "./wire.ts";
import { apply, ask, close, endedEarly, find, refuse, type World } from "./world.ts";
import { groupInbox, opensHere } from "./inbox/inbox.ts";
import { dresses } from "./looks.ts";
import { drawn } from "./motion.ts";
import { local, session } from "./store.ts";
import { tells } from "./tells/browser.ts";
import "./theme.css";
import "./page.css";

const KEY = "mallee-key";
keepsDrops();

/** The key for the code in the address, which leaves it at once, then the one that was good before: any page can open
 *  this address with a code of its own making, so that one stays until a new one was given. */
async function keys(): Promise<string[]> {
  const code = /^#c=([\w-]+)$/.exec(location.hash)?.[1];
  let given: string | undefined;
  if (code !== undefined) {
    history.replaceState(undefined, "", location.pathname + location.search);
    const headers = { "content-type": "application/json" };
    const told = await fetch("/api/enter", { method: "POST", headers, body: JSON.stringify({ code } satisfies Enter) })
      .then(async (got) => read<Entered>(await got.text()))
      .catch(() => undefined);
    if (told && "key" in told) {
      given = told.key;
      // (at once: the code is used up and out of the address, so a reload before mallee says hello would have neither)
      local.set(KEY, given);
      if (told.thread !== undefined) history.replaceState(undefined, "", href({ at: "thread", thread: told.thread }));
    }
  }
  return [...new Set([given, local.get(KEY)])].filter((k) => k !== undefined);
}

/** This tab's name for itself. */
function tab(anew: boolean): string {
  const name = (anew ? undefined : session.get("mallee-tab")) ?? crypto.randomUUID();
  session.set("mallee-tab", name);
  return name;
}

/** What was just added, over a reload of this window. */
const ADDED: Memory = { read: () => session.get("mallee-added"), write: (text) => session.set("mallee-added", text) };

/** What may have been sent, over a reload of this window. */
const SENT: Memory = { read: () => session.get("mallee-sent"), write: (text) => session.set("mallee-sent", text) };

class Page implements Does {
  private world: World = {};
  private switchTimer=0;
  private status: Status = { at: "connecting" };
  private route: Route = route(location.pathname);
  private readonly link: Link;
  /** "Go on" was pressed for it in the inbox: it goes as the thread is open and what was asked last is known. */
  private goesOn = false;
  readonly desk = new Desk((method, params, key) => this.link.ask(method, params, key), (now) => (now ? this.shows() : this.draw()), SENT, async (thread, file) => {
    const told = await this.link.add(thread, file);
    if ("result" in told) await pictureOf(told.result.id, file);
    return told;
  });
  /** ponytail: only the made-up mallee has one, until the server's `switch` is there (P2). Then it is made here. */
  switcher?: NonNullable<Does["switcher"]>;
  private readonly root: Element;
  private projects: readonly string[] = [];
  /** The list waits a moment for the folders without a thread: what can be pressed must not move as they come. */
  private listed: "waits" | "soon" | "now" = "waits";
  private readonly came = nothing();
  private readonly laid = new Laid();
  private readonly tells = tells(() => this.world.open?.thread, (thread) => this.go({ at: "thread", thread }));
  private drawing = false;
  private went = false;
  private looked = "";
  /** The open thread was asked for as one of the inbox, where its question alone is shown. */
  private glanced = false;
  /** The thread the start page looks into for its question. */
  private peeks: ThreadId | undefined;
  /** The inbox was just come to: the first question it can show opens there. */
  private arrives = false;
  /** Where a link was just followed from. */
  private left: string | undefined;

  constructor(root: Element, connect: Connect, switches?: Made["switches"]) {
    this.root = root;
    if (switches) this.switcher = switches(() => this.draw(), (thread) => this.go({ at: "thread", thread }));
    addEventListener("popstate", () => {
      // In a narrow window Back takes away the page that had the keyboard, as a link does.
      if (matchMedia("(max-width: 720px)").matches) this.left = href(this.route);
      this.show(route(location.pathname));
    });
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) this.desk.flush();
      else this.look();
      if (this.status.at === "up") this.visible();
    });
    // Another tab was given a new key: it is good for this one too.
    addEventListener("storage", (e) => e.key === KEY && e.newValue !== null && this.status.at === "key" && this.link.retry(e.newValue));
    // (two windows side by side: this one stays in sight as the person goes to the other)
    addEventListener("blur", () => this.desk.flush());
    addEventListener("pagehide", () => this.desk.closes());
    // (kept by the browser and shown again, it has no stream, and its last word was that it closes)
    addEventListener("pageshow", (e) => e.persisted && location.reload());
    setInterval(() => this.draw(), 30_000); // "4 min" goes on
    this.arrives = this.route.at === "inbox" && this.route.thread === undefined;
    this.link = connect({ line: (line) => this.hear(line), status: (status) => this.stands(status) });
    picturesFrom(async (id) => this.link.picture?.(id));
    this.draw();
  }

  go = (to: Route, instead = false): void => {
    if (href(to) !== location.pathname) history[instead ? "replaceState" : "pushState"](undefined, "", href(to));
    this.left = href(this.route);
    this.show(to);
  };

  /** From the inbox: its thread opens, where the person sees what becomes of it. */
  goOn = (thread: ThreadId): void => {
    this.go({ at: "thread", thread });
    this.goesOn = this.status.at === "up";
  };

  /** Not before it is known what was sent to it already: then the same is offered here as in the thread itself. */
  private async goes(thread: ThreadId): Promise<void> {
    const known = await this.desk.reached(thread);
    const { open } = this.world;
    if (!this.goesOn || open?.thread !== thread || open.asked) return;
    this.goesOn = false;
    if (known && !open.refused && endedEarly(open, find(this.world.threads, thread))) this.desk.goOn(open);
  }

  get shells(){return this.link.shells}
  pane = (hears: Parameters<Connect>[0], signal:AbortSignal) => this.link.pane?.(hears,signal);
  retry = (): void => this.link.retry();

  ask = withAdded(async (method, params, key) => {
    const told = await this.link.ask(method, params, key);
    if (!("error" in told) && this.laid.lays(method, params, Date.now())) {
      this.draw();
      setTimeout(() => this.draw(), LIES + 100);
    }
    return told;
  }, () => this.world.host, ADDED);

  open = (thread: ThreadId, take: boolean): void => {
    const glance = this.route.at === "inbox" || this.peeks === thread;
    this.glanced = glance;
    this.world = ask(this.world, thread);
    const { asks } = this.world;
    this.draw();
    if (this.status.at !== "up") return; // asked for once it is
    void this.link.ask("open", { thread, ...(take && { take: true }), ...(glance && { glance: true }) }).then((told) => {
      // A stream that is over opens the thread again when it is back.
      if (!("error" in told) || told.code === "stream") {
        // Two that were asked for right after one another can arrive the other way round, and one can be lost.
        setTimeout(() => this.world.asks === asks && this.world.open?.asked && this.open(thread, take), 3000);
        return;
      }
      this.goesOn = false; // (it isn't sent as somebody opens it later)
      this.world = refuse(this.world, asks, { ...told, ...(take && told.code === "occupied" && { taken: true as const }) });
      this.draw();
    });
  };

  glance = (thread: ThreadId | undefined): void => {
    if (this.route.at !== "list" || thread === this.peeks) return;
    this.peeks = thread;
    if (thread !== undefined) this.open(thread, false);
    else if (this.world.open) {
      this.world = close(this.world);
      void this.link.ask("home", {});
      this.draw();
    }
  };

  start = (params: Start, began?: (thread:string)=>void): void => {
    const route = this.route;
    void this.desk.starts(params).then((thread) => {
      if(thread!==undefined)began?.(thread);
      // Somebody who went elsewhere meanwhile stays there: it stands in the list.
      if (thread !== undefined && this.route === route && route.at === "new") this.go({ at: "thread", thread });
    });
  };

  /** The window that is hidden for longest is the one that makes room for another. */
  private visible(): void {
    void this.link.ask("visible", { visible: !document.hidden });
  }

  private places(): void {
    const { route } = this;
    void this.ask("places", {}).then((told) => {
      if ("error" in told) return;
      const its = told.result.machines.find((m) => m.name === this.world.host)?.projects ?? [];
      this.projects = its.map((p) => p.name);
      // One that the person just added is no latecomer (its address has its id): it goes where they look for it.
      const added = route.at === "new" && its.find((p) => p.id === route.project);
      if (added) this.came.projects.set(added.name, 0);
      this.listed = "now";
      this.draw();
    });
  }

  private show(to: Route): void {
    this.goesOn = false;
    // The same list again: its card stands as it was, so the thread it looks into stays open (nothing would ask for it anew).
    if (to.at === "list" && href(to) === href(this.route)) return this.draw();
    this.peeks = undefined;
    // Another project only changes the list.
    if (href(to) !== href(this.route) && (to.at !== "list" || this.route.at !== "list")) this.went = true;
    this.route = to;
    // (one that was just added is come to like this)
    if (to.at === "new") {
      void this.desk.load(NEW);
      this.places();
    }
    this.arrives = to.at === "inbox" && to.thread === undefined;
    const id = threadOf(to);
    if (id !== undefined) {
      const thread = find(this.world.threads, id)?.thread ?? id;
      if (this.world.open?.thread !== thread || this.glanced !== (to.at === "inbox")) this.open(thread, false);
    } else if (this.world.open && (!this.world.newLayout || to.at === "new")) {
      this.world = close(this.world);
      void this.link.ask("home", {});
    }
    this.first();
    this.draw();
  }

  /** The inbox shows the first question at once, where there is one as it is come to. One that comes later waits to be opened. */
  private first(): void {
    const { threads, host } = this.world;
    if (this.world.newLayout || !this.arrives || !threads) return;
    this.arrives = false;
    const row = groupInbox(threads).waiting.find((r) => opensHere(r, host));
    if (row) this.go({ at: "inbox", thread: row.thread }, true);
  }

  private stands(status: Status): void {
    this.status = status;
    // (it isn't sent long after the press)
    if (status.at !== "up") this.goesOn = false;
    if (status.at === "up") {
      this.visible();
      this.places();
    }
    const thread = this.world.open?.thread ?? threadOf(this.route);
    if (status.at === "up" && thread !== undefined) this.open(thread, false);
    if (status.at === "up" && this.route.at === "new") void this.desk.load(NEW);
    this.draw();
  }

  private hear(line: FromServer): void {
    if(line.event==="layout"&&this.switchTimer)return;
    if(line.event==="hello"){
      clearTimeout(this.switchTimer);
      this.switchTimer=0;
      if(!!line.layout?.new_layout!==!!this.world.newLayout&&hasEdits()){
        this.switchTimer=window.setTimeout(()=>this.hear(line),150);
        return;
      }
    }
    if (line.event === "layout") { laid(line.layout); this.world=apply(this.world,line); this.draw(); return; }
    const was = this.world.open?.thread;
    const had = was !== undefined && find(this.world.threads, was) !== undefined;
    this.world = apply(this.world, line);
    if (line.event === "hello") { this.desk.newLayout = !!line.layout?.new_layout; laid(line.layout); }
    if (line.event === "home" && !this.world.newLayout) this.tells.hears(this.world.threads ?? [], this.world.host);
    if (this.listed === "waits" && this.world.threads) {
      this.listed = "soon";
      setTimeout(() => {
        this.listed = "now";
        this.draw();
      }, 300);
    }
    const open = this.world.open;
    // One that was just started, or came back: it wasn't there a moment ago, and now it is.
    if (open?.refused?.code === "gone" && !had && find(this.world.threads, open.thread)) this.open(open.thread, false);
    if (open && was !== undefined && open.thread !== was) this.desk.rename(was, open.thread);
    this.desk.follow(this.world.threads ?? []);
    if (open && line.event === "opened" && !open.asked && !this.glanced) {
      const older = find(this.world.threads, open.thread)?.was;
      if (older !== undefined) this.desk.wasCalled(older, open.thread);
      void this.desk.load(open.thread);
    }
    if (line.event === "send_failed") {
      const thread = line.thread === undefined ? open?.thread : (find(this.world.threads, line.thread)?.thread ?? line.thread);
      if (thread !== undefined) this.desk.failed(thread, line.error, line.key, line.typed);
    }
    // (what waits goes out where the person sees the thread)
    if (open && !this.glanced) {
      const row = find(this.world.threads, open.thread);
      this.desk.look(open, endedEarly(open, row));
      if (this.goesOn && !open.asked && open.entries && !open.coming && open.state) void this.goes(open.thread);
    }
    // Its agent named the conversation: the address follows, without a step of its own for Back.
    if (open && (this.route.at === "thread" || this.route.at === "changes" || this.route.at === "inbox") && line.event === "state" && line.thread === open.thread && this.route.thread !== open.thread) {
      this.route = { ...this.route, thread: open.thread };
      history.replaceState(undefined, "", href(this.route));
    }
    this.first();
    this.look();
    this.draw();
  }

  /** What is on the screen of a window someone looks at was read. */
  private look(): void {
    const open = this.world.open;
    if (document.hidden || this.glanced || !open?.entries || open.asked || open.refused) return;
    const row = find(this.world.threads, open.thread);
    const mark = row && `${row.thread} ${row.active}`;
    if (row?.state !== "unread" || !mark || mark === this.looked) return;
    this.looked = mark;
    void this.link.ask("read", { thread: row.thread }).then((told) => {
      if ("error" in told && this.looked === mark) this.looked = ""; // (told again at the next change, or look)
    });
  }

  /** In a narrow window the link that was followed goes with its list: the keyboard goes on in what stands there now. */
  private focus(): void {
    const { left } = this;
    this.left = undefined;
    if (left === undefined || (document.activeElement !== document.body && document.activeElement?.checkVisibility())) return;
    const to = this.route.at !== "list" ? ".main h1" : `.side a[href="${CSS.escape(left)}"]`;
    document.querySelector<HTMLElement>(to)?.focus();
  }

  /** Once for all that came in the same moment. A timer, for a window behind another has its title kept too. */
  private draw(): void {
    if (this.drawing) return;
    this.drawing = true;
    setTimeout(() => {
      this.drawing = false;
      const { went } = this;
      this.went = false;
      this.shows(went);
    }, 16);
  }

  /** At once. `went`: to another page. It can be in the middle of a send, which goes on whatever goes wrong here. */
  private shows(went = false): void {
    try {
      const threads = this.world.threads && this.laid.over(this.world.threads, Date.now());
      const world = threads ? { ...this.world, threads } : this.world;
      const listed = this.listed === "now" ? threads : undefined;
      if (listed) comes(this.came, list(listed, new Date(), this.projects));
      const shown: Shown = { world, status: this.status, route: this.route, projects: this.projects, listed, came: this.came, now: Date.now() };
      document.title = titleOf(shown);
      drawn(() => render(<App {...shown} does={this} />, this.root), went);
      this.focus();
    } catch (e) {
      reportError(e);
    }
  }
}

// The same tab given a new address changes only what is behind its "#".
addEventListener("hashchange", () => location.hash.startsWith("#c=") && location.reload());

interface Made { link: Connect; switches?: (draw: () => void, go: (thread: ThreadId) => void) => NonNullable<Does["switcher"]> }
async function made(): Promise<Made | undefined> {
  if (!import.meta.env.DEV) return undefined;
  const { KINDS, sample } = await import("./sample.ts");
  const asked = new URLSearchParams(location.search).get("sample") ?? sessionStorage.getItem("sample");
  const kind = KINDS.find((k) => k === asked);
  if (!kind) return undefined;
  sessionStorage.setItem("sample", kind);
  // (the panel only here: all others are as the page is without it)
  return { link: sample(kind), ...(kind === "shop" && { switches: (await import("./switch/made-up.ts")).switches }) };
}

dresses();
const root = document.getElementById("page");
// (not remembered for the tab: the frames on it are samples of their own)
if (root && import.meta.env.DEV && new URLSearchParams(location.search).get("sample") === "parts") {
  void import("./parts.tsx").then((its) => its.parts(root));
} else if (root) {
  const start = (link: Connect, switches?: Made["switches"]): void => {
    root.replaceChildren();
    new Page(root, link, switches);
  };
  void made().then(async (its) => (its ? start(its.link, its.switches) : start(connect(await keys(), tab, (good) => local.set(KEY, good)))));
}
