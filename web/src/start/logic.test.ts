import assert from "node:assert/strict";
import { test } from "node:test";
import type { Agent, Folder } from "../wire.ts";
import {
  agentMeta,
  canUseFolder,
  folderUseLabel,
  footerLabel,
  formatReadyHeading,
  INITIAL_FOLDER_STATE,
  installChoices,
  joinList,
  lastNameOf,
  reduceFolder,
  resolveOs,
  summarizeStart,
  unsureLine,
  targetFolderId,
  targetFolderName,
  terminalSteps,
} from "./logic.ts";

const agent = (name: string, more: Partial<Agent> = {}): Agent => ({
  name,
  installed: true,
  model: "model-a",
  models: [{ id: "model-a", label: "Model A" }],
  efforts: ["high"],
  ...more,
});

const SHOP: Folder = { id: "f-shop", name: "shop", git: true, project: false };
const PICS: Folder = { id: "f-pics", name: "Pictures", git: false, project: false, closed: "Not allowed" };

test("joinList formats one, two, and more names in plain English", () => {
  assert.equal(joinList([]), "");
  assert.equal(joinList(["claude"]), "claude");
  assert.equal(joinList(["claude", "codex"]), "claude and codex");
  assert.equal(joinList(["claude", "codex", "agy"]), "claude, codex and agy");
});

test("summarizeStart picks loading, noagent, signin, and ready accurately", () => {
  assert.equal(summarizeStart(undefined).kind, "loading");

  const none = summarizeStart([agent("claude", { installed: false }), agent("codex", { installed: false })]);
  assert.equal(none.kind, "noagent");
  assert.equal(none.readyAgents.length, 0);

  const out = summarizeStart([
    agent("codex", { signed_in: false }),
    agent("claude", { signed_in: false }),
    agent("agy", { installed: false }),
  ]);
  assert.equal(out.kind, "signin");
  assert.equal(out.signInAgent?.name, "claude");

  // Unknown sign-in stays usable so we do not falsely block someone (e.g. claude on Mac).
  const unknown = summarizeStart([agent("claude")]);
  assert.equal(unknown.kind, "ready");
  assert.equal(formatReadyHeading(unknown.readyAgents), "claude is on this computer", "a folder can be chosen, but nobody says that it is ready");
  assert.equal(unsureLine(unknown.readyAgents), "If it asks you to sign in, do that in its own terminal:");
  assert.equal(unknown.signInAgent?.name, "claude", "with the steps");

  const mixed = summarizeStart([
    agent("claude", { signed_in: true }),
    agent("codex", { signed_in: false }),
    agent("agy", { installed: false }),
  ]);
  assert.equal(mixed.kind, "ready");
  assert.deepEqual(mixed.readyAgents.map((a) => a.name), ["claude"]);
});

test("installChoices falls back to known defaults when server sends none", () => {
  assert.deepEqual(installChoices(undefined), ["claude", "codex", "agy"]);
  assert.deepEqual(installChoices([]), ["claude", "codex", "agy"]);
  assert.deepEqual(installChoices([agent("codex", { installed: false })]), ["codex"]);
});

test("agentMeta only returns safe https links for known agents", () => {
  assert.equal(agentMeta("claude").site, "https://claude.com/claude-code");
  assert.equal(agentMeta("unknown-agent").site, undefined);
});

test("terminalSteps tailors instructions to macOS vs Linux", () => {
  assert.equal(resolveOs("mac"), "mac");
  assert.equal(resolveOs("linux"), "linux");
  assert.match(terminalSteps("mac").detail, /⌘ and Space/);
  assert.doesNotMatch(terminalSteps("linux").detail, /⌘/);
});

test("folder helpers use opaque IDs and keep path readable only", () => {
  assert.equal(lastNameOf("/home/sam/Documents"), "Documents");
  assert.equal(lastNameOf("Home / Documents"), "Documents");
  assert.equal(footerLabel("Home", undefined), "Home");
  assert.equal(footerLabel("Home", SHOP), "Home / shop");

  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", folderId: "f-home", path: "Home", folders: [SHOP, PICS] });
  assert.equal(targetFolderId(s), "f-home");
  assert.equal(targetFolderName(s), "Home");
  assert.equal(canUseFolder(s, true), true);

  s = reduceFolder(s, { type: "pick", folder: SHOP });
  assert.equal(targetFolderId(s), "f-shop");
  assert.equal(targetFolderName(s), "shop");
  assert.equal(canUseFolder(s, true), true);

  s = reduceFolder(s, { type: "pick", folder: PICS });
  assert.equal(canUseFolder(s, true), false);
});

test("A5/b-review: blink or stream drop while adding is uncertain, never claims nothing changed", () => {
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", path: "Home", folders: [SHOP] });
  s = reduceFolder(s, { type: "pick", folder: SHOP });
  s = reduceFolder(s, { type: "add_start" });
  assert.equal(s.adding, true);
  assert.equal(canUseFolder(s, false), false);
  assert.equal(folderUseLabel(s), "Adding…");

  for (const code of ["maybe", "stream"] as const) {
    const after = reduceFolder(s, { type: "add_err", error: "lost", code });
    assert.equal(after.adding, false);
    assert.equal(after.addUncertain, true);
    assert.match(after.addError ?? "", /may or may not have been added/);
    assert.doesNotMatch(after.addError ?? "", /Nothing was changed/);
    assert.equal(folderUseLabel(after), "Check again");
    assert.equal(canUseFolder(after, true), true);
  }
});

test("b-review/A10: button names the project only when known, and compares lastNameOf(path) while keeping full id", () => {
  const src: Folder = { id: "f-src", name: "src", git: false, project: false };
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", folderId: "f-shop", path: "Home / shop", folders: [src, SHOP] });
  assert.equal(folderUseLabel(s), "Use this folder");

  s = reduceFolder(s, { type: "pick", folder: SHOP });
  assert.equal(folderUseLabel(s), "Use “shop”");
  // Same folder returned as a full path matches lastNameOf("/home/me/src/shop") === "shop".
  assert.equal(lastNameOf("/home/me/src/shop"), SHOP.name);

  s = reduceFolder(s, { type: "pick", folder: src });
  assert.equal(folderUseLabel(s), "Use this folder");

  // Enclosing repo returned as full path shows the readable name, keeps full id for onAdded.
  const addedId = "/home/me/src/shop";
  s = reduceFolder(s, { type: "add_other", picked: "src", id: addedId, name: lastNameOf(addedId) });
  assert.equal(folderUseLabel(s), "Open “shop”");
  assert.equal(s.addedProject?.id, addedId);
  assert.equal(s.addedProject?.name, "shop");
  assert.equal(canUseFolder(s, true), true);
});

test("A7: closing mid-read and reopening resets cleanly to INITIAL_FOLDER_STATE", () => {
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_start" });
  assert.equal(s.loading, true);

  // Dialog closed while loading, then reopened.
  s = reduceFolder(s, { type: "reset" });
  assert.deepEqual(s, INITIAL_FOLDER_STATE);
  assert.equal(s.loading, false);
  assert.equal(s.loaded, false);
  assert.deepEqual(s.folders, []);

  // Also clears stale folders, selection, and errors so reopening reads fresh.
  s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", folderId: "f-docs", path: "Home / Documents", folders: [SHOP] });
  s = reduceFolder(s, { type: "pick", folder: SHOP });
  s = reduceFolder(s, { type: "add_err", error: "Permission denied." });
  s = reduceFolder(s, { type: "reset" });
  assert.deepEqual(s, INITIAL_FOLDER_STATE);
});

test("B3: blink keeps current folder and selection until another folder loads", () => {
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", folderId: "f-docs", path: "Home / Documents", up: "f-home", folders: [SHOP] });
  s = reduceFolder(s, { type: "pick", folder: SHOP });
  assert.equal(s.currentId, "f-docs");
  assert.equal(s.selected?.id, "f-shop");
  assert.equal(canUseFolder(s, false), false);
  assert.equal(canUseFolder(s, true), true);
});

test("B4: failed folder list sets listError and disables Use", () => {
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_start" });
  s = reduceFolder(s, { type: "load_err", error: "Can’t be read." });
  assert.equal(s.listError, "Can’t be read.");
  assert.equal(s.loading, false);
  assert.equal(canUseFolder(s, true), false);
});

test("B5: after add fails once, Use stays enabled as Try again until another folder is picked", () => {
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", path: "Home", folders: [SHOP, PICS] });
  s = reduceFolder(s, { type: "pick", folder: SHOP });
  s = reduceFolder(s, { type: "add_start" });
  s = reduceFolder(s, { type: "add_err", error: "Permission denied." });
  assert.equal(s.adding, false);
  assert.equal(s.addError, "Permission denied.");
  assert.equal(canUseFolder(s, true), true);
  assert.equal(folderUseLabel(s), "Try again");

  assert.equal(reduceFolder(s, { type: "pick", folder: SHOP }).addError, "Permission denied.");
  assert.equal(reduceFolder(s, { type: "pick", folder: PICS }).addError, undefined);
});

test("only one that is surely signed in is called ready, and the others are named", () => {
  const says = (...agents: Agent[]): unknown[] => { const { kind, readyAgents } = summarizeStart(agents); return [kind, formatReadyHeading(readyAgents), unsureLine(readyAgents)]; };
  const [claude, codex, pi] = [agent("claude", { signed_in: true }), agent("codex"), agent("pi")];
  assert.deepEqual(says(claude), ["ready", "claude is ready", undefined]);
  assert.deepEqual(says(claude, codex), ["ready", "claude is ready", "codex is on this computer too. If it asks you to sign in, do that in its own terminal."]);
  assert.deepEqual(says(codex, pi), ["ready", "codex and pi are on this computer", "If one of them asks you to sign in, do that in its own terminal:"]);
  const out = agent("claude", { signed_in: false });
  assert.deepEqual(says(out, pi), ["ready", "claude and pi are on this computer", "If one of them asks you to sign in, do that in its own terminal:"]);
  assert.deepEqual([summarizeStart([out, pi]).signInAgent?.name, summarizeStart([claude, pi]).signInAgent], ["claude", undefined]);
});
