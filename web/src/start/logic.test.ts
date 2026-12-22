import assert from "node:assert/strict";
import { test } from "node:test";
import type { Agent, Folder, Places } from "../wire.ts";
import {
  agentMeta,
  beginErrorText,
  canUseFolder,
  choiceFromStart,
  folderUseLabel,
  footerLabel,
  formatMissingNote,
  formatReadyHeading,
  INITIAL_FOLDER_STATE,
  installChoices,
  joinList,
  lastNameOf,
  modelLabel,
  reduceFolder,
  resolveOs,
  resolvePlace,
  summarizeStart,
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

const makePlaces = (agents: Agent[], projects = [{ id: "p-shop", name: "shop", worktrees: [] }]): Places => ({
  machines: [{ name: "macbook", state: "ok", projects, agents }],
});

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
  assert.equal(formatReadyHeading(unknown.readyAgents), "claude is ready");

  const mixed = summarizeStart([
    agent("claude", { signed_in: true }),
    agent("codex", { signed_in: false }),
    agent("agy", { installed: false }),
  ]);
  assert.equal(mixed.kind, "ready");
  assert.deepEqual(mixed.readyAgents.map((a) => a.name), ["claude"]);
});

test("C2: formatMissingNote handles singular and plural grammar", () => {
  assert.equal(formatMissingNote([]), "");
  assert.equal(formatMissingNote([agent("grok", { installed: false })]), "grok works too, once it’s on this computer.");
  assert.equal(
    formatMissingNote([agent("agy", { installed: false }), agent("grok", { installed: false })]),
    "agy and grok work too, once they’re on this computer.",
  );
});

test("installChoices falls back to known defaults when server sends none", () => {
  assert.deepEqual(installChoices(undefined), ["claude", "codex", "agy"]);
  assert.deepEqual(installChoices([]), ["claude", "codex", "agy"]);
  assert.deepEqual(installChoices([agent("codex", { installed: false })]), ["codex"]);
});

test("agentMeta only returns safe https links for known agents", () => {
  assert.equal(agentMeta("claude").site, "https://claude.com/claude-code");
  assert.equal(agentMeta("unknown-agent").site, undefined);
  assert.equal(modelLabel(agent("claude")), "Model A");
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

test("A5: blink while adding never leaves dialog locked, and maybe is plain", () => {
  let s = reduceFolder(INITIAL_FOLDER_STATE, { type: "load_ok", path: "Home", folders: [SHOP] });
  s = reduceFolder(s, { type: "pick", folder: SHOP });
  s = reduceFolder(s, { type: "add_start" });
  assert.equal(s.adding, true);
  assert.equal(canUseFolder(s, false), false);
  assert.equal(folderUseLabel(s), "Adding…");

  s = reduceFolder(s, { type: "add_err", error: "lost", code: "maybe" });
  assert.equal(s.adding, false);
  assert.equal(s.addUncertain, true);
  assert.match(s.addError ?? "", /may or may not have been added/);
  assert.equal(folderUseLabel(s), "Check again");
  assert.equal(canUseFolder(s, true), true);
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

test("A6: missing named project resolves to undefined instead of another folder", () => {
  const told = makePlaces([agent("claude")]);
  const missing = resolvePlace(told, "macbook", "garden", [], {});
  assert.equal(missing.project, undefined);
  assert.equal(resolvePlace(told, "macbook", "shop", [], {}).project?.id, "p-shop");
  assert.equal(resolvePlace(told, "macbook", undefined, [], {}).project?.id, "p-shop");
});

test("A4/B1: resolvePlace keeps model/effort empty by default and prefers signed-in agents", () => {
  const told = makePlaces([
    agent("codex", { signed_in: false }),
    agent("claude", { signed_in: true }),
    agent("agy", { installed: false }),
  ]);
  const at = resolvePlace(told, "macbook", "shop", [], {});
  assert.equal(at.agent?.name, "claude");
  assert.equal(at.model, "");
  assert.equal(at.effort, "");
  assert.equal(at.worktree, undefined);
  assert.deepEqual(at.missingAgents.map((a) => a.name), ["agy"]);
});

test("B7: choiceFromStart preserves exact choices after maybe", () => {
  const saved = choiceFromStart({
    machine: "macbook",
    project: "p-shop",
    worktree: "",
    agent: "codex",
    model: "model-a",
    effort: "high",
    text: "Say hello",
  });
  assert.deepEqual(saved, { project: "p-shop", agent: "codex", model: "model-a", effort: "high", own: false });

  const told = makePlaces([agent("claude", { signed_in: true }), agent("codex", { signed_in: false })]);
  const at = resolvePlace(told, "macbook", "shop", [], saved);
  assert.equal(at.agent?.name, "codex");
  assert.equal(at.model, "model-a");
  assert.equal(at.effort, "high");
  assert.equal(at.worktree, "");
});

test("B2: beginErrorText never mixes did not start with may have started", () => {
  const maybe = beginErrorText({ at: "maybe", error: "lost" });
  assert.match(maybe, /Nobody knows yet/);
  assert.doesNotMatch(maybe, /did not start/i);

  const byText = beginErrorText({ at: "failed", error: "This may have started already." });
  assert.match(byText, /Nobody knows yet/);
  assert.doesNotMatch(byText, /did not start/i);

  const failed = beginErrorText({ at: "failed", error: "missing folder" });
  assert.match(failed, /It did not start\. Your words are kept\./);
});
