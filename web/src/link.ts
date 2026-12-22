// The connection to `mallee web` on this computer: one stream of lines from it, requests by POST to it.
import { read, type Ask, type Calls, type FromServer, type Method, type Told } from "./wire.ts";

export type Status =
  | { at: "connecting" }
  | { at: "up" }
  /** Since when nothing new can come, in ms. It tries again by itself. */
  | { at: "lost"; since: number; why?: string }
  /** As many windows as mallee follows are open: this one waits until it is asked to try. */
  | { at: "full"; why: string }
  /** mallee was started again, or never gave this window its key: only a new address helps. `why`: it was stopped, in
   *  mallee's own words. */
  | { at: "key"; why?: string };

export interface Link {
  ask<M extends Method>(method: M, params: Calls[M]["params"], key?: string): Promise<Told<M>>;
  /** Tries to connect at once, not when the wait is over. */
  retry(): void;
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

/** How many half seconds a press waits for the connection to come back before it asks again. */
const AGAIN = 20;

/** `keys`: tried in turn until one is taken, which `good` hears. */
export function connect(keys: string[], good: (key: string) => void): Connect {
  return (hears) => {
    let key = keys.shift() ?? "";
    let stream: string | undefined;
    let since: number | undefined;
    let tries = 0;
    let wake = (): void => {};
    let full = false;
    let ended: string | undefined;

    const lost = (why?: string): void => {
      stream = undefined;
      since ??= Date.now();
      hears.status(full ? { at: "full", why: why ?? "" } : { at: "lost", since, ...(why && { why }) });
    };

    /** One connection, from its first line to its last. `key`: this one isn't good. `stopped`: mallee was ended there, and
     *  no key that is here helps. */
    async function follow(): Promise<"again" | "key" | "stopped"> {
      const stop = new AbortController();
      let silent = setTimeout(() => stop.abort(), SILENT);
      let why: string | undefined;
      let from: number | undefined;
      let stopped = false;
      full = false;
      try {
        const got = await fetch("/api/stream", { headers: { "x-mallee-key": key }, signal: stop.signal, cache: "no-store" });
        if (got.status === 401 || got.status === 403) return "key";
        if (!got.ok || !got.body) return "again";
        for await (const text of lines(got.body)) {
          clearTimeout(silent);
          silent = setTimeout(() => stop.abort(), SILENT);
          const line = readable(text);
          if (!line) continue;
          if (line.event === "hello") {
            stream = line.stream;
            since = undefined;
            from = Date.now();
            good(key);
            hears.status({ at: "up" });
          }
          if (line.event === "over") {
            why = line.error;
            full = line.code === "windows";
            stopped = line.code === "stopped";
            if (stopped) ended = why;
          }
          hears.line(line);
        }
      } catch {
        // It went away, or nothing came for too long: the same to the person, and tried again.
      } finally {
        clearTimeout(silent);
        stop.abort();
        if (from !== undefined && Date.now() - from > STOOD) tries = 0;
        lost(why);
      }
      return stopped ? "stopped" : "again";
    }

    async function run(): Promise<void> {
      hears.status({ at: "connecting" });
      for (;;) {
        const how = await follow();
        if (how === "stopped") break;
        if (how === "key") {
          const other = keys.shift();
          if (other === undefined) break;
          key = other;
          continue;
        }
        const wait = WAITS[Math.min(tries++, WAITS.length - 1)];
        await new Promise<void>((done) => {
          wake = done;
          if (!full) setTimeout(done, wait);
        });
      }
      hears.status({ at: "key", ...(ended && { why: ended }) });
    }

    // A computer that wakes, or a window looked at again, need not wait.
    addEventListener("online", () => full || wake());
    document.addEventListener("visibilitychange", () => document.hidden || full || wake());
    void run();

    return {
      retry: () => wake(),
      async ask<M extends Method>(method: M, params: Calls[M]["params"], once?: string): Promise<Told<M>> {
        if (stream === undefined) return { error: "Not connected. Nothing was sent.", code: "stream" };
        let on = stream;
        const post = async (): Promise<Told<M>> => {
          const body: Ask<M> = { stream: on, method, params, ...(once && { key: once }) };
          const text = JSON.stringify(body);
          const headers = { "content-type": "application/json", "x-mallee-key": key };
          // (what is written as the window closes still goes: a browser allows that up to 64 KiB)
          return read<Told<M>>(await (await fetch("/api/do", { method: "POST", headers, body: text, keepalive: text.length < 20_000 })).text());
        };
        try {
          return await post();
        } catch {
          if (once === undefined) return { error: "The connection was lost.", code: "stream" };
          // Asked again later, it would stop whatever runs by then.
          if (method === "interrupt") return { error: "The connection was lost on the way.", code: "maybe" };
        }
        // Whether it arrived isn't known. Under the same key it is done once: asked again, mallee gives the answer there was.
        for (let i = 0; i < AGAIN && (stream === undefined || i === 0); i++) await new Promise((done) => setTimeout(done, 500));
        on = stream ?? on;
        const told = await post().catch(() => undefined);
        // One that was started again since doesn't know the key, nor what was done.
        return told === undefined || ("code" in told && told.code === "key") ? { error: "The connection was lost on the way.", code: "maybe" } : told;
      },
    };
  };
}

function readable(text: string): FromServer | undefined {
  if (text.trim() === "") return undefined;
  try {
    return read<FromServer>(text);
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
