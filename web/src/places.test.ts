import assert from "node:assert/strict";
import { test } from "node:test";
import { places, repeats } from "./places.ts";
import type { Places, Row } from "./wire.ts";

const agent = (name: string, installed = true) => ({ name, installed, model: "", models: [{ id: "big", label: "Big" }], efforts: ["low"] });
const told = (projects: string[]): Places => ({
  machines: [{ name: "macbook", state: "ok", projects: projects.map((name) => ({ id: `id-${name}`, name, worktrees: [] })), agents: [agent("pi", false), agent("claude"), agent("codex")] }],
});
const row = (agent: string, active: number, more: Partial<Row> = {}): Row => ({ project: "shop", agent, active, koala: false, ...more }) as Row;

test("a project asked for that isn't there is none, never another one", () => {
  assert.equal(places(told(["shop"]), "macbook", "garden", [], {}).project, undefined);
  assert.equal(places(told(["shop", "garden"]), "macbook", "garden", [], {}).project?.id, "id-garden");
  assert.equal(places(told(["shop"]), "macbook", undefined, [], {}).project?.id, "id-shop");
  assert.equal(places(told(["shop"]), "macbook", "garden", [], { project: "id-shop" }).project?.id, "id-shop", "picked by hand");
});

test("the agent is the picked one, else the person's last one there, else one that is installed", () => {
  const rows = [row("claude", 1), row("codex", 2), row("claude", 3, { parent: "x" })];
  assert.equal(places(told(["shop"]), "macbook", "shop", rows, {}).agent?.name, "codex");
  assert.equal(places(told(["shop"]), "macbook", "shop", [], {}).agent?.name, "claude");
  assert.equal(places(told(["shop"]), "macbook", "shop", rows, { agent: "claude" }).agent?.name, "claude");
});

test("a model the agent hasn't is its own, and the work is in a copy unless picked otherwise", () => {
  const at = places(told(["shop"]), "macbook", "shop", [], { model: "other", effort: "low" });
  assert.deepEqual([at.model, at.effort, at.where], ["", "low", undefined]);
  assert.equal(places(told(["shop"]), "macbook", "shop", [], { own: false }).where, "");
});

test("one that is signed in comes before one that isn't, and those that aren't there are named", () => {
  const all = told(["shop"]);
  for (const a of all.machines[0]?.agents ?? []) if (a.name === "claude") a.signed_in = false;
  const at = places(all, "macbook", "shop", [row("claude", 1)], {});
  assert.deepEqual([at.agent?.name, at.missing], ["codex", ["pi"]]);
});

test("A9: an address names a project by its id, as one just added, or by its name", () => {
  const two = told(["shop", "shop"]);
  for (const [i, p] of (two.machines[0]?.projects ?? []).entries()) p.id = `/home/${i}/shop`;
  assert.equal(places(two, "macbook", "/home/1/shop", [], {}).project?.id, "/home/1/shop");
  assert.equal(places(two, "macbook", "/home/2/shop", [], {}).project, undefined);
});

test("A9: a start nobody knows of is that project's, by id and by name, and no other's", () => {
  const all = told(["shop", "garden"]);
  const by = (name: string | undefined): boolean => repeats(all, "macbook", name, "id-shop");
  assert.deepEqual([by("shop"), by("id-shop"), by(undefined), by("garden"), by("id-garden"), by("nowhere")], [true, true, true, false, false, false]);
  assert.equal(repeats(all, "macbook", undefined, "id-gone"), false);
});
