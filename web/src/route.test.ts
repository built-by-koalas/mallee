import assert from "node:assert/strict";
import { test } from "node:test";
import { href, route, type Route } from "./route.ts";

test("an address says what is open, whatever its id holds", () => {
  const all: Route[] = [{ at: "list" }, { at: "list", project: "" }, { at: "list", project: "the shop" }, { at: "thread", thread: "@box/claude:a?b#c%/ü" }];
  for (const to of all) assert.deepEqual(route(new URL(href(to), "http://127.0.0.1").pathname), to);
  for (const path of ["/", "/t/", "/t/%", "/x/y"]) assert.deepEqual(route(path), { at: "list" }, path);
});
