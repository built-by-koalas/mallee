import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { Logo } from "../Marks.tsx";
import { Top } from "../Top.tsx";
import type { Agent, AgentName, Code, ThreadId } from "../wire.ts";
import { BranchIcon, FolderIcon, KoalaLarge, UpDownIcon } from "./Icons.tsx";
import {
  agentMeta,
  defaultEffort,
  defaultModel,
  formatMissingNote,
  makeStartKey,
  modelLabel,
  STARTER_IDEAS,
  startErrorText,
} from "./logic.ts";
import "./start.css";

export type WorkPlace = "own" | "in";

export interface StartRequest {
  machine: string;
  project?: string;
  where: WorkPlace;
  agent: AgentName;
  model: string;
  effort: string;
  text: string;
  /** Fresh idempotency key per press; reused when retrying the exact same request. */
  key: string;
}

export type StartResult =
  | { ok: true; thread: ThreadId }
  | { ok: false; error: string; code?: Code };

export interface NewThreadProps {
  machine: string;
  project: string;
  projectId?: string;
  agents: readonly Agent[];
  connected: boolean;
  /** Draft kept by the parent/server so switching pages doesn't lose words. */
  draft: string;
  onDraft(text: string): void;
  onStart(req: StartRequest): Promise<StartResult>;
  onStarted(thread: ThreadId): void;
}

type MenuKind = "agents" | "where" | undefined;

/** First-words screen (`start-write`, `start-agents`, `start-where`, `start-starting`, `start-failed`). */
export function NewThread({
  machine,
  project,
  projectId,
  agents,
  connected,
  draft,
  onDraft,
  onStart,
  onStarted,
}: NewThreadProps): JSX.Element {
  const installed = agents.filter((a) => a.installed);
  const missing = agents.filter((a) => !a.installed);

  const [pickedAgent, setPickedAgent] = useState<AgentName>(() => installed[0]?.name ?? agents[0]?.name ?? "claude");
  const [where, setWhere] = useState<WorkPlace>("own");
  const [menu, setMenu] = useState<MenuKind>(undefined);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<{ text: string; uncertain: boolean; code?: Code } | undefined>(undefined);

  const wordsRef = useRef<HTMLTextAreaElement>(null);
  const pickersRef = useRef<HTMLDivElement>(null);
  const agentBtnRef = useRef<HTMLButtonElement>(null);
  const whereBtnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const keyRef = useRef<{ fingerprint: string; key: string } | undefined>(undefined);

  const activeAgent = installed.find((a) => a.name === pickedAgent) ?? installed[0] ?? agents[0];
  const agentName = activeAgent?.name ?? pickedAgent;
  const model = activeAgent ? defaultModel(activeAgent) : "";
  const effort = activeAgent ? defaultEffort(activeAgent) : "";
  const label = activeAgent ? modelLabel(activeAgent, model) : "";

  useEffect(() => {
    if (installed.length > 0 && !installed.some((a) => a.name === pickedAgent)) {
      const first = installed[0];
      if (first) setPickedAgent(first.name);
    }
  }, [installed, pickedAgent]);

  useEffect(() => {
    if (!menu) return;
    const target =
      menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitemradio"][aria-checked="true"]') ??
      menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitemradio"]');
    target?.focus();
    const onPointerDown = (e: MouseEvent): void => {
      if (pickersRef.current && !pickersRef.current.contains(e.target as Node)) {
        setMenu(undefined);
      }
    };
    const onKeyDown = (e: KeyboardEvent): void => {
      if (e.key === "Escape") {
        e.preventDefault();
        const was = menu;
        setMenu(undefined);
        (was === "agents" ? agentBtnRef : whereBtnRef).current?.focus();
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [menu]);

  const trimmed = draft.trim();
  const canStart = trimmed !== "" && !starting && connected && activeAgent !== undefined && activeAgent.installed;

  const submit = async (): Promise<void> => {
    if (!canStart) return;
    const fingerprint = JSON.stringify({ machine, projectId, where, agentName, model, effort, text: trimmed });
    const key = keyRef.current?.fingerprint === fingerprint ? keyRef.current.key : makeStartKey();
    keyRef.current = { fingerprint, key };

    setMenu(undefined);
    setStarting(true);
    setError(undefined);

    const res = await onStart({
      machine,
      ...(projectId !== undefined && { project: projectId }),
      where,
      agent: agentName,
      model,
      effort,
      text: trimmed,
      key,
    });

    setStarting(false);
    if (res.ok) {
      keyRef.current = undefined;
      onDraft("");
      onStarted(res.thread);
      return;
    }

    const formatted = startErrorText(agentName, res.error, res.code);
    setError({
      text: formatted.text,
      uncertain: formatted.uncertain,
      ...(res.code !== undefined && { code: res.code }),
    });
  };

  const handleMenuKey = (e: KeyboardEvent): void => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const container = e.currentTarget as HTMLElement;
    const items = [...container.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')];
    if (items.length === 0) return;
    e.preventDefault();
    const current = items.indexOf(document.activeElement as HTMLButtonElement);
    const delta = e.key === "ArrowDown" ? 1 : -1;
    const next = current < 0 ? 0 : (current + delta + items.length) % items.length;
    items[next]?.focus();
  };

  const chooseAgent = (name: AgentName): void => {
    setPickedAgent(name);
    setMenu(undefined);
    setError(undefined);
    agentBtnRef.current?.focus();
  };

  const chooseWhere = (next: WorkPlace): void => {
    setWhere(next);
    setMenu(undefined);
    setError(undefined);
    whereBtnRef.current?.focus();
  };

  const pickIdea = (idea: string): void => {
    onDraft(idea);
    setError(undefined);
    wordsRef.current?.focus();
  };

  const hint = !connected
    ? "Not connected. Your words are kept."
    : trimmed !== "" && !starting
      ? "Enter sends, Shift+Enter starts a new line"
      : "";

  const missingNote = formatMissingNote(missing);

  return (
    <>
      <Top title="New thread" who={project} back={{ at: "list", project }} />
      <div class="ws-doc" tabIndex={-1}>
        <div class="ws-col">
          <KoalaLarge thinks={starting} />
          <h1>What should we do in {project}?</h1>
          <p class="ws-lead">
            Say it as you would to a colleague. You’ll see each step, and you can stop it at any time.
          </p>

          <div class="ws-box">
            <textarea
              ref={wordsRef}
              id="ws-words"
              rows={2}
              aria-label="What should be done"
              placeholder="For example: show how many are left on each product"
              value={draft}
              readOnly={starting}
              onInput={(e) => {
                onDraft((e.currentTarget as HTMLTextAreaElement).value);
                if (error !== undefined) setError(undefined);
              }}
              onKeyDown={(e) => {
                if (e.isComposing) return;
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void submit();
                }
              }}
            />
            <div class="ws-un">
              <span class={!connected ? "ws-hint must" : "ws-hint"}>{hint}</span>
              <button
                type="button"
                class="ws-b pri"
                aria-disabled={canStart ? undefined : "true"}
                onClick={() => void submit()}
              >
                {starting ? "Starting…" : "Start"}
              </button>
            </div>
          </div>

          {error !== undefined && !starting && (
            <p class="ws-st bad" role="alert">
              <span>{error.text}</span>
              {connected && (
                <button type="button" onClick={() => void submit()}>
                  {error.uncertain ? "Check again" : "Try again"}
                </button>
              )}
            </p>
          )}

          <div class="ws-pickers" ref={pickersRef}>
            <button
              ref={agentBtnRef}
              type="button"
              class="ws-sel"
              aria-haspopup="menu"
              aria-expanded={menu === "agents"}
              onClick={() => setMenu(menu === "agents" ? undefined : "agents")}
            >
              <Logo agent={agentName} />
              <span>{label ? `${agentName} · ${label}` : agentName}</span>
              <UpDownIcon />
            </button>

            <button
              ref={whereBtnRef}
              type="button"
              class="ws-sel"
              aria-haspopup="menu"
              aria-expanded={menu === "where"}
              onClick={() => setMenu(menu === "where" ? undefined : "where")}
            >
              {where === "own" ? <BranchIcon /> : <FolderIcon />}
              <span>{where === "own" ? "In its own copy" : "In the folder itself"}</span>
              <UpDownIcon />
            </button>

            {menu === "agents" && (
              <div ref={menuRef} class="ws-menu" role="menu" aria-label="Choose an agent" onKeyDown={handleMenuKey}>
                {installed.map((agent) => {
                  const selected = agent.name === agentName;
                  const meta = agentMeta(agent.name);
                  const sub = modelLabel(agent);
                  return (
                    <button
                      key={agent.name}
                      type="button"
                      role="menuitemradio"
                      aria-checked={selected}
                      onClick={() => chooseAgent(agent.name)}
                    >
                      <Logo agent={agent.name} />
                      <span>
                        {agent.name}
                        <small>{sub ? `${meta.by} · ${sub}` : meta.by}</small>
                      </span>
                      {selected && <span class="ws-ck" aria-hidden="true">✓</span>}
                    </button>
                  );
                })}
                {missingNote !== "" && (
                  <>
                    <hr />
                    <p>{missingNote}</p>
                  </>
                )}
              </div>
            )}

            {menu === "where" && (
              <div ref={menuRef} class="ws-menu" role="menu" aria-label="Where it works" onKeyDown={handleMenuKey}>
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={where === "own"}
                  onClick={() => chooseWhere("own")}
                >
                  <BranchIcon />
                  <span>
                    In its own copy
                    <small>Your files stay as they are until you take the changes over. Several threads can work at once.</small>
                  </span>
                  {where === "own" && <span class="ws-ck" aria-hidden="true">✓</span>}
                </button>
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={where === "in"}
                  onClick={() => chooseWhere("in")}
                >
                  <FolderIcon />
                  <span>
                    In the folder itself
                    <small>Changes show up in {project} right away.</small>
                  </span>
                  {where === "in" && <span class="ws-ck" aria-hidden="true">✓</span>}
                </button>
              </div>
            )}
          </div>

          {trimmed === "" && !starting && (
            <div class="ws-starts">
              <p>Not sure how to begin?</p>
              {STARTER_IDEAS.map((idea) => (
                <button key={idea} type="button" onClick={() => pickIdea(idea)}>
                  {idea}
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </>
  );
}
