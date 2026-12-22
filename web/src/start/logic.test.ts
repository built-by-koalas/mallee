import assert from "node:assert/strict";
import { test } from "node:test";
import type { Agent, Folder } from "../wire.ts";
import {
  agentMeta,
  canUseFolder,
  footerLabel,
  formatMissingNote,
  formatReadyHeading,
  installChoices,
  joinList,
  lastNameOf,
  makeStartKey,
  modelLabel,
  resolveOs,
  startErrorText,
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
  assert.equal(out.missingAgents.length, 1);

  // Unknown sign-in stays usable so we do not falsely block someone.
  const unknown = summarizeStart([agent("claude")]);
  assert.equal(unknown.kind, "ready");
  assert.equal(formatReadyHeading(unknown.readyAgents), "claude is ready");

  const mixed = summarizeStart([
    agent("claude", { signed_in: true }),
    agent("codex", { signed_in: false }),
    agent("agy", { installed: false }),
    agent("grok", { installed: false }),
  ]);
  assert.equal(mixed.kind, "ready");
  assert.deepEqual(mixed.readyAgents.map((a) => a.name), ["claude"]);
  assert.equal(formatMissingNote(mixed.missingAgents), "agy and grok work too, once they’re on this computer.");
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
  assert.equal(modelLabel(agent("claude"), "custom"), "custom");
});

test("terminalSteps tailors instructions to macOS vs Linux", () => {
  assert.equal(resolveOs("mac"), "mac");
  assert.equal(resolveOs("linux"), "linux");
  assert.match(terminalSteps("mac").detail, /⌘ and Space/);
  assert.doesNotMatch(terminalSteps("linux").detail, /⌘/);
});

test("folder helpers use opaque IDs and respect closed/refusal states", () => {
  const okEntry: Folder = { id: "f-shop", name: "shop", git: true, project: false };
  const badEntry: Folder = { id: "f-pics", name: "Pictures", git: false, project: false, closed: "Not allowed" };

  assert.equal(lastNameOf("/home/sam/Documents"), "Documents");
  assert.equal(footerLabel("Home", undefined), "Home");
  assert.equal(footerLabel("Home", okEntry), "Home / shop");
  assert.equal(targetFolderId("f-home", undefined), "f-home");
  assert.equal(targetFolderId("f-home", okEntry), "f-shop");
  assert.equal(targetFolderName("Home / Documents", undefined), "Documents");
  assert.equal(targetFolderName("Home / Documents", okEntry), "shop");

  assert.equal(canUseFolder("f-home", okEntry, undefined, false), true);
  assert.equal(canUseFolder("f-home", badEntry, undefined, false), false);
  assert.equal(canUseFolder("f-home", okEntry, "refused", false), false);
  assert.equal(canUseFolder("f-home", okEntry, undefined, true), false);
  assert.equal(canUseFolder(undefined, undefined, undefined, false), false);
});

test("startErrorText marks maybe as uncertain and keeps words on failure", () => {
  const maybe = startErrorText("claude", "timeout", "maybe");
  assert.equal(maybe.uncertain, true);
  assert.match(maybe.text, /may or may not/);

  const offline = startErrorText("claude", "down", "stream");
  assert.equal(offline.uncertain, false);
  assert.match(offline.text, /Not connected/);

  const failed = startErrorText("claude", "missing folder");
  assert.equal(failed.uncertain, false);
  assert.match(failed.text, /did not start\. Your words are kept\./);
});

test("makeStartKey matches server idempotency key rules", () => {
  const k1 = makeStartKey();
  const k2 = makeStartKey();
  assert.notEqual(k1, k2);
  assert.match(k1, /^[A-Za-z0-9-]{8,64}$/);
});
