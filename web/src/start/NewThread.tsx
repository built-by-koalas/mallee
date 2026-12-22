import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { Icon, Logo } from "../Marks.tsx";
import { Top } from "../Top.tsx";
import type { Agent, AgentName, ThreadId } from "../wire.ts";
import {
  agentMeta,
  formatMissingNote,
  makeStartKey,
  modelLabel,
  pickDefaultAgent,
  requestForSubmit,
  shouldClearDraft,
  STARTER_IDEAS,
  startErrorText,
  startPlaceKey,
  type PendingStart,
  type StartRequest,
  type StartResult,
  type WorkPlace,
} from "./logic.ts";
import "./start.css";

/** Module-level store so leaving `/new` and coming back keeps the exact key, request and warning (A1, A2). */
const pendingByPlace = new Map<string, PendingStart>();

function BranchIcon(): JSX.Element {
  return (
    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="6.5" cy="5.5" r="2" />
      <circle cx="6.5" cy="18.5" r="2" />
      <circle cx="17.5" cy="7.5" r="2" />
      <path d="M6.5 7.5v9M17.5 9.5c0 4-4 4.5-9 6.5" />
    </svg>
  );
}

function UpDownIcon(): JSX.Element {
  return (
    <svg class="icon ws-sm" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M8 9.5l4-4 4 4M8 14.5l4 4 4-4" />
    </svg>
  );
}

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
  const place = startPlaceKey(machine, projectId, project);
  const installed = agents.filter((a) => a.installed);
  const missing = agents.filter((a) => !a.installed);

  const [pending, setPending] = useState<PendingStart | undefined>(() => pendingByPlace.get(place));
  const [pickedAgent, setPickedAgent] = useState<AgentName>(() => {
    const saved = pendingByPlace.get(place);
    return saved?.req.agent ?? pickDefaultAgent(agents)?.name ?? "claude";
  });
  const [where, setWhere] = useState<WorkPlace>(() => pendingByPlace.get(place)?.req.where ?? "own");
  const [menu, setMenu] = useState<MenuKind>(undefined);

  const wordsRef = useRef<HTMLTextAreaElement>(null);
  const pickersRef = useRef<HTMLDivElement>(null);
  const agentBtnRef = useRef<HTMLButtonElement>(null);
  const whereBtnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const aliveRef = useRef(true);
  const placeRef = useRef(place);
  const draftRef = useRef(draft);

  placeRef.current = place;
  draftRef.current = draft;

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
    };
  }, []);

  // Sync state when switching between projects without unmounting.
  useEffect(() => {
    const saved = pendingByPlace.get(place);
    setPending(saved);
    if (saved !== undefined) {
      setPickedAgent(saved.req.agent);
      setWhere(saved.req.where);
    } else {
      const def = pickDefaultAgent(agents);
      if (def !== undefined) setPickedAgent(def.name);
      setWhere("own");
    }
  }, [place]);

  // If the chosen agent disappears (and nothing is pending), fall back to the best available one (B1).
  useEffect(() => {
    if (pending !== undefined || installed.length === 0) return;
    if (!installed.some((a) => a.name === pickedAgent)) {
      const def = pickDefaultAgent(agents);
      if (def !== undefined) setPickedAgent(def.name);
    }
  }, [installed, pickedAgent, pending, agents]);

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

  const activeAgent = installed.find((a) => a.name === pickedAgent) ?? pickDefaultAgent(agents);
  const agentName = activeAgent?.name ?? pickedAgent;
  const label = activeAgent ? modelLabel(activeAgent) : "";
  const trimmed = draft.trim();
  const starting = pending?.inFlight === true;
  const showError = pending?.error !== undefined && !starting;
  const canStart = trimmed !== "" && !starting && connected && activeAgent !== undefined && activeAgent.installed;

  const updatePending = (key: string, next: PendingStart | undefined): void => {
    if (next === undefined) pendingByPlace.delete(key);
    else pendingByPlace.set(key, next);
    if (aliveRef.current && placeRef.current === key) setPending(next);
  };

  const runRequest = async (req: StartRequest, reqPlace: string): Promise<void> => {
    setMenu(undefined);
    updatePending(reqPlace, { req, inFlight: true, uncertain: false });

    const res = await onStart(req);
    if (res.ok) {
      updatePending(reqPlace, undefined);
      // A3: only clear the draft if it still holds the exact words that were started.
      if (aliveRef.current && placeRef.current === reqPlace) {
        if (shouldClearDraft(draftRef.current, req.text)) onDraft("");
        onStarted(res.thread);
      }
      return;
    }

    const formatted = startErrorText(req.agent, res.error, res.code);
    updatePending(reqPlace, {
      req,
      inFlight: false,
      error: formatted.text,
      uncertain: formatted.uncertain,
      ...(res.code !== undefined && { code: res.code }),
    });
  };

  const submit = (): void => {
    if (!canStart) return;
    const req = requestForSubmit(pending, draft, agentName, where, machine, projectId, makeStartKey);
    void runRequest(req, place);
  };

  // A2: retrying/checking sends the exact stored StartRequest verbatim, never rebuilt from changed agent defaults.
  const retryExact = (): void => {
    if (pending === undefined || starting || !connected) return;
    void runRequest(pending.req, place);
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
    if (pending !== undefined && !pending.uncertain) updatePending(place, undefined);
    agentBtnRef.current?.focus();
  };

  const chooseWhere = (next: WorkPlace): void => {
    setWhere(next);
    setMenu(undefined);
    if (pending !== undefined && !pending.uncertain) updatePending(place, undefined);
    whereBtnRef.current?.focus();
  };

  const pickIdea = (idea: string): void => {
    onDraft(idea);
    if (pending !== undefined && !pending.uncertain) updatePending(place, undefined);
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
          <span class={starting ? "ws-koala thinks" : "ws-koala"} aria-hidden="true" />
          <h2>What should we do in {project}?</h2>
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
                if (pending !== undefined && !pending.uncertain) updatePending(place, undefined);
              }}
              onKeyDown={(e) => {
                if (e.isComposing) return;
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  submit();
                }
              }}
            />
            <div class="ws-un">
              <span class={!connected ? "ws-hint must" : "ws-hint"}>{hint}</span>
              <button
                type="button"
                class="ws-b pri"
                aria-disabled={canStart ? undefined : "true"}
                onClick={submit}
              >
                {starting ? "Starting…" : "Start"}
              </button>
            </div>
          </div>

          {showError && pending !== undefined && (
            <p class="ws-st bad" role="alert">
              <span>{pending.error}</span>
              {connected && (
                <button type="button" onClick={retryExact}>
                  {pending.uncertain ? "Check again" : "Try again"}
                </button>
              )}
              {pending.uncertain && (
                <button type="button" onClick={() => updatePending(place, undefined)}>
                  Dismiss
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
              {where === "own" ? <BranchIcon /> : <Icon of="folder" />}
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
                  <Icon of="folder" />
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
