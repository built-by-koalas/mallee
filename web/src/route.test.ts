import assert from "node:assert/strict";
import { test } from "node:test";
import { href, route, type Route } from "./route.ts";

test("an address says what is open, whatever its id holds", () => {
  const id = "@box/claude:a?b#c%/ü";
  const all: Route[] = [{at:"list",project:"/tmp/a b",design:"buttons/ü"},{ at:"machines" }, { at: "apps" }, { at: "apps", app: "notebook", page: "reports" }, { at: "inbox" }, { at: "inbox", thread: id }, { at: "start" }, { at: "new" }, { at: "new", project: "the/shop" }, {at:"new", project:"/srv/shop", machine:"box/west"}, { at: "changes", thread: id }, { at: "changes", thread: id, file: "src/till.ts" }, { at: "changes", thread: id, file: "a b/c?d#e.ts" }, { at: "list" }, { at: "list", project: "" }, { at: "list", project: "the shop" }, { at: "thread", thread: "@box/claude:a?b#c%/ü" }];
  for (const to of all) assert.deepEqual(route(new URL(href(to), "http://127.0.0.1").pathname), to);
  for (const path of ["/", "/t/", "/t/%", "/x/y"]) assert.deepEqual(route(path), { at: "list" }, path);
});
