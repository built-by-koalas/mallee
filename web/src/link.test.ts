import assert from "node:assert/strict";
import { test } from "node:test";
import { lines } from "./link.ts";

test("lines come whole, however the stream was cut", async () => {
  const bytes = new TextEncoder().encode(`{"a":"ü"}\n\n{"b":1}\nhalf`);
  for (const size of [1, 2, 7, 100]) {
    const body = new ReadableStream<Uint8Array>({
      start(to) {
        for (let i = 0; i < bytes.length; i += size) to.enqueue(bytes.slice(i, i + size));
        to.close();
      },
    });
    const got: string[] = [];
    for await (const line of lines(body)) got.push(line);
    assert.deepEqual(got, [`{"a":"ü"}`, "", `{"b":1}`], `${size} at a time`);
  }
});
