import assert from "node:assert/strict";
import { test } from "node:test";
import type { Link } from "./link.ts";
import { bothIn, inProject, places, repeats, lost, withAdded } from "./places.ts";
import type { Method, Places, Row, Told } from "./wire.ts";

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

test("two agents in the same files are said while the thread before works or asks there, and nowhere else", () => {
  const beside = { thread: "a", project: "shop", worktree: "", agent: "claude", model: "opus", effort: "high" };
  const [shop, garden] = told(["shop", "garden"]).machines[0]!.projects;
  const rows = (state: Row["state"]) => [row("claude", 1, { thread: "a", state })];
  const says = (where: string | undefined, its = beside, project = shop!, state: Row["state"] = "working") => bothIn(its, { project, ...(where !== undefined && { where }) }, rows(state));
  assert.equal(says(""), "claude isn’t done in shop yet. Both would change the same files.");
  assert.equal(says("", beside, shop!, "asks"), says(""), "it goes on in the same files after the answer");
  assert.equal(says("till", { ...beside, worktree: "till" }), "claude isn’t done in till yet. Both would change the same files.");
  assert.deepEqual([says(undefined), says("till"), says("", beside, garden!), says("", beside, shop!, "idle"), says("", beside, shop!, "unread"), says("", beside, shop!, "failed"), bothIn(undefined, { project: shop!, where: "" }, rows("working"))], Array(7).fill(undefined));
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
  const copies = told(["shop", "garden"]);
  copies.machines[0]!.projects[0]!.worktrees = [{ name: "", branch: "main" }, { name: "till", branch: "till" }];
  const where = (project: string, more: object) => places(copies, "macbook", project, [], more).where;
  assert.equal(places(copies, "macbook", "shop", [], { worktree: "gone" }).missingWorktree, "gone");
  assert.equal(places(copies, "macbook", "shop", [], { worktree: "till" }).missingWorktree, undefined);
  copies.machines[0]!.projects[1]!.worktrees = [{ name: "till", branch: "till" }];
  assert.equal(where("garden", inProject({ own: true, worktree: "till" }, "id-garden")), undefined, "a copy of the same name there is another one");
  copies.machines[0]!.projects[1]!.worktrees = [];
  assert.deepEqual([where("shop", { own: true, worktree: "till" }), where("garden", { own: true, worktree: "till" }), where("shop", { own: true, worktree: "gone" }), where("shop", { own: false, worktree: "" })], ["till", undefined, undefined, ""], "a copy that is there, and never another project's");
});

test("one that is signed in comes before one that isn't, and those that aren't there are named", () => {
  const all = told(["shop"]);
  for (const a of all.machines[0]?.agents ?? []) if (a.name === "claude") a.signed_in = false;
  const at = places(all, "macbook", "shop", [row("claude", 1)], {});
  assert.deepEqual([at.agent?.name, at.missing], ["codex", ["pi"]]);
});

test("what was picked or used last comes first, then one surely signed in, one not known, one surely not", () => {
  const first = (claude: boolean | undefined, codex: boolean | undefined, rows: Row[] = [], picked = {}): string | undefined => {
    const all = told(["shop"]);
    for (const a of all.machines[0]?.agents ?? []) {
      const yes = a.name === "claude" ? claude : a.name === "codex" ? codex : undefined;
      if (yes !== undefined) a.signed_in = yes;
    }
    return places(all, "macbook", "shop", rows, picked).agent?.name;
  };
  assert.deepEqual([first(undefined, true), first(undefined, undefined), first(false, undefined), first(false, false)], ["codex", "claude", "codex", "claude"]);
  assert.deepEqual([first(undefined, true, [row("claude", 1)]), first(false, true, [], { agent: "claude" })], ["claude", "claude"]);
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

test("the first project counts from the moment it was added, though places doesn't have it yet, also after a reload", async () => {
  const id = "/home/jo/src/shop";
  let listed: string[] = [];
  let kept: string | undefined;
  const memory = { read: () => kept, write: (text: string) => void (kept = text) };
  const server: Link["ask"] = async <M extends Method>(method: M) => {
    const all = told([]);
    all.machines[0]?.projects.push(...listed.map((id) => ({ id, name: "shop", worktrees: [{ name: "", branch: "main" }] })));
    return { result: method === "add" ? { project: id } : all } as Told<M>;
  };
  const window = (): Link["ask"] => withAdded(server, () => "macbook", memory);
  const chosen = async (ask: Link["ask"]) => {
    const got = await ask("places", {});
    assert.ok("result" in got);
    return places(got.result, "macbook", id, [], {});
  };

  const ask = window();
  assert.equal((await chosen(ask)).project, undefined, "none was added");
  await ask("add", { folder: "f1" });
  for (const at of [await chosen(ask), await chosen(ask), await chosen(window())]) {
    assert.deepEqual([at.project?.id, at.project?.name, at.projects.length, at.agent?.name], [id, "shop", 1, "claude"]);
  }
  listed = [id];
  assert.deepEqual((await chosen(ask)).projects.map((p) => p.worktrees.length), [1], "mallee's own now, and once");
  listed = [];
  assert.equal((await chosen(ask)).project, undefined, "taken out of the list later, it is gone");
});

test("what was shown holds in its project, and one that is gone is said and not swapped", () => {
  const two = told(["shop", "garden"]);
  const rows = [row("claude", 2)];
  assert.equal(places(two, "macbook", "shop", rows, {}, { project: "id-shop", agent: "codex" }).agent?.name, "codex");
  assert.equal(places(two, "macbook", "shop", rows, {}, { project: "id-garden", agent: "codex" }).agent?.name, "claude", "another project");
  const gone = places(two, "macbook", "shop", rows, {}, { project: "id-shop", agent: "pi" });
  assert.deepEqual([gone.agent, gone.gone], [undefined, "pi"]);
});

test("models and efforts are those of the list that stays current, and none that it doesn't have", () => {
  const of = (picked: Partial<{ agent: string; model: string }>, now?: Parameters<typeof places>[6]) => {
    const at = places(told(["shop"]), "macbook", undefined, [], picked, undefined, now);
    return [at.model, at.agent?.model, at.agent?.models.map((m) => m.id), at.agent?.efforts];
  };
  const list = [{ name: "claude", installed: true, model: "new", models: [{ id: "new", label: "New" }], efforts: ["high"] }];
  assert.deepEqual(of({ agent: "claude" }, list), ["", "new", ["new"], ["high"]]);
  assert.deepEqual(of({ agent: "claude", model: "big" }, list)[0], "", "gone from the list: not choosable");
  assert.deepEqual(of({ agent: "codex" }, list), ["", "", [], []], "not in the list at all");
  assert.deepEqual(of({ agent: "claude", model: "big" })[0], "big", "a mallee that tells no list");
});

test("a picked model that can't be chosen any more isn't sent: the agent's own takes its place", () => {
  const list = (usable: boolean) => [{ name: "claude", installed: true, model: "", models: [{ id: "big", label: "Big", usable, why: "limit reached" }], efforts: [] }];
  const picked = (usable: boolean) => places(told(["shop"]), "macbook", undefined, [], { agent: "claude", model: "big" }, undefined, list(usable)).model;
  assert.deepEqual([picked(true), picked(false)], ["big", ""]);
});

test("a picked model that is let go is said, with why", () => {
  const list = (models: { id: string; label: string; usable?: boolean; why?: string }[]) => [{ name: "claude", installed: true, model: "", models, efforts: [] }];
  const says = (models: Parameters<typeof list>[0], picked: string | undefined) => lost(picked, places(told(["shop"]), "macbook", undefined, [], { agent: "claude", ...(picked !== undefined && { model: picked }) }, undefined, list(models)), new Date());
  assert.equal(says([{ id: "big", label: "Big", usable: false, why: "limit reached" }], "big"), "Big can’t be chosen now: limit reached. It starts with claude’s own model.");
  assert.equal(says([{ id: "new", label: "New" }], "big"), "big can’t be chosen now: it isn’t offered any more. It starts with claude’s own model.");
  assert.deepEqual([says([{ id: "big", label: "Big" }], "big"), says([{ id: "big", label: "Big" }], undefined)], [undefined, undefined]);
});

test("an agy model's efforts are its own, and a full id from before is that model with that effort", () => {
  const list = [{ name: "agy", installed: true, model: "", efforts: ["low", "medium", "high", "xhigh", "max"], models: [{ id: "neon", label: "Neon", efforts: ["low", "high"], effort: "high" }, { id: "carbon", label: "Carbon", efforts: ["low"] }] }];
  const here: Places = { machines: [{ name: "macbook", state: "ok", projects: [{ id: "p", name: "shop", worktrees: [] }], agents: [agent("agy")] }] };
  const of = (model: string, effort = "") => {
    const at = places(here, "macbook", undefined, [], { agent: "agy", model, effort }, undefined, list);
    return [at.model, at.effort, at.agent?.efforts.length];
  };
  assert.deepEqual([of("neon-low"), of("neon"), of("neon", "low"), of("carbon", "high"), of("")], [["neon", "low", 2], ["neon", "high", 2], ["neon", "low", 2], ["carbon", "low", 1], ["", "", 5]]);
});

test("beside a thread on gemini-4-neon-high the new one is Neon, high; with no usual effort one is still named", () => {
  const list = [{ name: "agy", installed: true, model: "", efforts: ["low", "medium", "high"], models: [{ id: "gemini-4-neon", label: "Neon", efforts: ["low", "medium", "high"], effort: "medium" }, { id: "gemini-4-carbon", label: "Carbon", efforts: ["low", "high"] }] }];
  const here: Places = { machines: [{ name: "macbook", state: "ok", projects: [{ id: "p", name: "shop", worktrees: [] }], agents: [agent("agy")] }] };
  const of = (model: string, effort = "") => {
    const at = places(here, "macbook", undefined, [], { agent: "agy", model, effort }, undefined, list);
    return [at.model, at.effort];
  };
  assert.deepEqual([of("gemini-4-neon-high"), of("gemini-4-neon"), of("gemini-4-carbon")], [["gemini-4-neon", "high"], ["gemini-4-neon", "medium"], ["gemini-4-carbon", "low"]]);
});

test("the effort the person picks wins over the one in a full id", () => {
  const list = [{ name: "agy", installed: true, model: "", efforts: ["low", "high"], models: [{ id: "neon", label: "Neon", efforts: ["low", "high"] }] }];
  const here: Places = { machines: [{ name: "macbook", state: "ok", projects: [{ id: "p", name: "shop", worktrees: [] }], agents: [agent("agy")] }] };
  const at = places(here, "macbook", undefined, [], { agent: "agy", model: "neon-high", effort: "low" }, undefined, list);
  assert.deepEqual([at.model, at.effort], ["neon", "low"]);
});
