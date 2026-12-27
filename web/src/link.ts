// The connection to `mallee web` on this computer: one stream of lines from it, requests by POST to it.
import { TerminalSocket } from "./terminalSocket.ts";
import { read, type Ask, type Calls, type FromServer, type Method, type Told, type Uploaded, type ThreadId } from "./wire.ts";

export type Status =
  | { at: "updated" }
  | { at: "connecting" }
  | { at: "up" }
  /** Since when nothing new can come, in ms. It tries again by itself. */
  | { at: "lost"; since: number; why?: string }
  /** Too many windows are open, or this one was let go for another: it waits until the person wants it. */
  | { at: "full"; why: string }
  /** mallee was started again, or never gave this window its key: only a new address helps. `why`: it was stopped, in
   *  mallee's own words. */
  | { at: "key"; why?: string };

export interface Link {
  shells?:TerminalSocket;
  pane?(hears:Hears, signal:AbortSignal):Link;
  ask<M extends Method>(method: M, params: Calls[M]["params"], key?: string): Promise<Told<M>>;
  /** Puts a picture or a file into a thread's box: see `Added` in wire.ts. Nothing is sent. */
  add(thread: ThreadId | "new", file: File): Promise<Uploaded>;
  /** A picture added before, by its id, or none. */
  picture?(id: string): Promise<Blob | undefined>;
  /** The person wants this window now. `key`: another tab was given one. */
  retry(key?: string): void;
}

export interface Hears {
  line(line: FromServer): void;
  status(status: Status): void;
}

export type Connect = (hears: Hears) => Link;

/** Without a line for so long, the connection is lost: the server says `still` every 5 s. */
const SILENT = 12_000;
const WAITS = [300, 1000, 2000, 5000];

/** A stream that ends sooner has not stood: one that says hello and fails each time is asked less and less often. */
const STOOD = 10_000;

/** What is written as the window closes still goes, but a browser allows 64 KiB for all that is on its way so, and refuses the rest. */
const ALIVE = 60_000;

/** How many half seconds a press waits for the connection to come back before it asks again. */
const AGAIN = 20;

/** `keys`: tried in turn until one is taken, which `good` hears. `tab`: its name, the same after a reload, so that what this
 *  tab had open before gives way to it; `anew`: another one. */
export function connect(keys: string[], tab: (anew: boolean) => string, good: (key: string) => void, signal?: AbortSignal): Connect {
  return (hears) => {
    let key = keys.shift() ?? "";
    let stream: string | undefined;
    const shells=new TerminalSocket(()=>stream?{key,stream}:undefined);
    let since: number | undefined;
    let tries = 0;
    let frame=false;
    let version:string|undefined;
    let wake = (): void => {};
    let full = false;
    let alive = 0;
    /** The stream on which mallee has answered an `open`: before that it knows of no open thread there. */
    let opened: string | undefined;
    let name = tab(false);
    let letGo = false;
    /** Nothing is tried again but by a press, or with another key. */
    let rests = false;
    /** A person opened this window, or wants it: another may have to make room. Until mallee heard it. */
    let opens = true;
    let ended: string | undefined;

    const lost = (why?: string): void => {
      stream = undefined;
      since ??= Date.now();
      hears.status(full ? { at: "full", why: why ?? "" } : { at: "lost", since, ...(why && { why }) });
    };

    /** One connection, from its first line to its last. `key`: this one isn't good. `stopped`: mallee was ended there, and
     *  no key that is here helps. */
    async function follow(): Promise<"again" | "key" | "stopped" | "updated" | "layout"> {
      const stop = new AbortController();
      const cancel=()=>stop.abort();
      signal?.addEventListener("abort",cancel);
      let silent = setTimeout(() => stop.abort(), SILENT);
      let why: string | undefined;
      let from: number | undefined;
      let stopped = false;
      full = false;
      try {
        const got = await fetch("/api/stream", { headers: { "x-mallee-key": key, "x-mallee-tab": name, ...(opens && { "x-mallee-opens": "1" }) }, signal: stop.signal, cache: "no-store" });
        if (got.status === 401 || got.status === 403) return "key";
        if (!got.ok || !got.body) return "again";
        opens = false;
        for await (const text of lines(got.body)) {
          clearTimeout(silent);
          silent = setTimeout(() => stop.abort(), SILENT);
          const line = readable(text);
          if (!line) continue;
          if (line.event === "hello") {
            if(frame && version!==undefined && version!==line.version)return "updated";
            version=line.version;
            frame=!!line.layout?.new_layout;
            stream = line.stream;
            if(frame)shells.connect();
            since = undefined;
            from = Date.now();
            good(key);
            hears.status({ at: "up" });
          }
          // The watch scope belongs to this stream. Reopen it without reloading the page.
          if(line.event==="layout"&&frame!==!!line.layout.new_layout)return "layout";
          if (line.event === "over") {
            why = line.error;
            letGo = line.code === "let_go";
            full = line.code === "windows" || letGo;
            stopped = line.code === "stopped";
            if (stopped) ended = why;
          }
          hears.line(line);
        }
      } catch {
        // It went away, or nothing came for too long: the same to the person, and tried again.
      } finally {
        clearTimeout(silent);
        signal?.removeEventListener("abort",cancel);
        stop.abort();
        if (from !== undefined && Date.now() - from > STOOD) tries = 0;
        shells.disconnect();
        if(!signal?.aborted)lost(why);
      }
      return stopped ? "stopped" : "again";
    }

    async function run(): Promise<void> {
      hears.status({ at: "connecting" });
      while(!signal?.aborted) {
        const how = await follow();
        if(signal?.aborted)return;
        if(how==="layout")continue;
        if(how==="updated"){
          hears.status({at:"updated"});
          return;
        }
        if (how !== "again") {
          if (how === "stopped") keys.length = 0;
          if (keys.length === 0) {
            rests = true;
            hears.status({ at: "key", ...(ended && { why: ended }) });
            await new Promise<void>((done) => (wake = done));
          }
          key = keys.shift() ?? key;
          rests = false;
          ended = undefined;
          continue;
        }
        rests = full;
        const wait = frame?Math.min(30000,1000*2**tries++):WAITS[Math.min(tries++, WAITS.length - 1)];
        await new Promise<void>((done) => {
          wake = done;
          if (!full) setTimeout(done, wait);
        });
        rests = false;
      }
    }

    // A computer that wakes, or a window looked at again, need not wait.
    signal?.addEventListener("abort",()=>wake(),{once:true});
    const lifetime=signal?{signal}:{};
    addEventListener("focus",()=>{if(frame&&!rests)wake()},lifetime);
    addEventListener("online", () => rests || wake(),lifetime);
    document.addEventListener("visibilitychange", () => document.hidden || rests || wake(),lifetime);
    void run();

    return {
      shells,
      pane:(next,until)=>connect([key],()=>crypto.randomUUID(),good,until)(next),
      async picture(id) {
        const got = await fetch(`/api/file/${id}`, { headers: { "x-mallee-key": key }, cache: "no-store" }).catch(() => undefined);
        return got?.ok ? got.blob() : undefined;
      },
      async add(thread, file) {
        if (stream === undefined) return { error: "Not connected. The file wasn’t added.", code: "stream" };
        const headers = { "content-type": "application/octet-stream", "x-mallee-key": key, "x-mallee-stream": stream, "x-mallee-thread": encodeURIComponent(thread), "x-mallee-name": encodeURIComponent(file.name) };
        try {
          return read<Uploaded>(await (await fetch("/api/file", { method: "POST", headers, body: file })).text());
        } catch {
          return { error: "The connection was lost, and nobody knows whether the file was added. It shows here if it was.", code: "maybe" };
        }
      },
      retry(given) {
        if (given !== undefined) keys.push(given);
        opens = true;
        // Let go for a copy of itself, both have one name: under it each would push out the other for ever.
        if (letGo) name = tab(true);
        letGo = false;
        if (stream === undefined) hears.status({ at: "connecting" });
        wake();
      },
      async ask<M extends Method>(method: M, params: Calls[M]["params"], once?: string): Promise<Told<M>> {
        // Let a read-only hook refresh span a brief reconnect. Never queue approval here.
        if (method === "codex_hooks") {
          for (let i = 0; i < AGAIN && stream === undefined && !rests && !signal?.aborted; i++) {
            await new Promise((done) => setTimeout(done, 500));
          }
        }
        if (stream === undefined) return { error: "Not connected. Nothing was sent.", code: "stream" };
        let on = stream;
        // (asked again on another stream, what is for the open thread waits until that is open there too: else mallee says that its agent is gone)
        const needs = opened === stream && "thread" in params && params.thread !== "new"
          && !(typeof params.thread === "string" && (params.thread.startsWith("new:/") || params.thread.startsWith("new:@")));
        const began = Date.now();
        const post = async (more: { again?: number } = {}): Promise<Told<M>> => {
          const body: Ask<M> = { stream: on, method, params: { ...params, ...more }, ...(once && { key: once }) };
          const text = JSON.stringify(body);
          const headers = { "content-type": "application/json", "x-mallee-key": key };
          const size = new TextEncoder().encode(text).length;
          const keepalive = alive + size < ALIVE;
          if (keepalive) alive += size;
          try {
            return read<Told<M>>(await (await fetch("/api/do", { method: "POST", headers, body: text, keepalive,
              ...((method === "side" || method === "find") && { signal: AbortSignal.timeout(10_000) }) })).text());
          } finally {
            if (keepalive) alive -= size;
          }
        };
        try {
          const told = await post();
          if (method === "open") opened = on;
          return told;
        } catch (error) {
          if (error instanceof DOMException && error.name === "TimeoutError") {
            return { error: method === "side" ? "Projects took too long to load." : "Search took too long.", code: "stream" };
          }
          // (it can have been saved)
          if (method === "draft" || method === "kept") return { error: "The connection was lost on the way.", code: "maybe" };
          if (once === undefined) return { error: "The connection was lost.", code: "stream" };
          // Asked again later, it would stop whatever runs by then.
          if (method === "interrupt" || method === "terminal" || (method === "terminal_tab" && "op" in params && params.op==="close")) return { error: "The connection was lost on the way.", code: "maybe" };
        }
        // Whether it arrived isn't known. Under the same key it is done once: asked again, mallee gives the answer there was.
        for (let i = 0; i < AGAIN && (stream === undefined || i === 0 || (needs && opened !== stream)); i++) await new Promise((done) => setTimeout(done, 500));
        on = stream ?? on;
        // (words that never arrived: the terminal can have sent the same ones while the line was down, see `again` in wire.ts)
        const before = "again" in params && typeof params.again === "number" ? params.again : 0;
        const told = await post(method === "say" && "text" in params ? { again: before + Date.now() - began } : {}).catch(() => undefined);
        // One that was started again since doesn't know the key, nor what was done.
        return told === undefined || ("code" in told && told.code === "key") ? { error: "The connection was lost on the way.", code: "maybe" } : told;
      },
    };
  };
}

export const terminals = new Map<string, (data: string) => void>();

function readable(text: string): FromServer | undefined {
  if (text.trim() === "") return undefined;
  try {
    const line = read<FromServer | {event:"terminal"; id:string; data:string}>(text);
    if (line.event !== "terminal") return line;
    terminals.get(line.id)?.(line.data);
  } catch {
    return undefined; // one line that can't be read must not end the others
  }
}

/** The text of a stream by its lines, however it was cut on its way. */
export async function* lines(body: ReadableStream<Uint8Array>): AsyncGenerator<string> {
  const reader = body.getReader();
  const words = new TextDecoder();
  let rest = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    const parts = (rest + words.decode(value, { stream: true })).split("\n");
    rest = parts.pop() ?? "";
    yield* parts;
  }
}
