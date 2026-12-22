import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { NEW, type Start } from "../desk.ts";
import type { Link } from "../link.ts";
import { Icon, Logo } from "../Marks.tsx";
import { Top } from "../Top.tsx";
import type { Places, Row } from "../wire.ts";
import {
  agentMeta,
  beginErrorText,
  choiceFromStart,
  formatMissingNote,
  modelLabel,
  resolvePlace,
  STARTER_IDEAS,
  type NewChoice,
} from "./logic.ts";
import "./start.css";

/** Structural subset of `Desk` so NewThread works cleanly with both web-all and b-factory's updated Desk. */
export type BeginState = { at: "idle" | "starting" } | { at: "failed" | "maybe"; error: string };

export interface NewDesk {
  readonly begin: BeginState;
  readonly undecided: Start | undefined;
  box(thread: string): { readonly text: string };
  type(thread: string, text: string): void;
}

export interface NewThreadProps {
  project: string | undefined;
  rows: readonly Row[];
  host: string | undefined;
  ask: Link["ask"];
  up: boolean;
  desk: NewDesk;
  onStart: (params: Start) => void;
}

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

type MenuKind = "project" | "agents" | "where" | undefined;

/** First-words screen (`start-write`, `start-agents`, `start-where`, `start-starting`, `start-failed`).
 *  Uses `desk` for draft, start status, and idempotency key (`desk.undecided` / `onStart` -> `desk.starts`). */
export function NewThread(props: NewThreadProps): JSX.Element {
  const { ask, up, desk, host } = props;
  const [told, setTold] = useState<Places | string | undefined>(undefined);
  const [chosen, setChosen] = useState<Partial<NewChoice>>(() =>
    desk.undecided !== undefined ? choiceFromStart(desk.undecided) : {},
  );
  const [looks, setLooks] = useState(0);
  const [menu, setMenu] = useState<MenuKind>(undefined);

  const pickersRef = useRef<HTMLDivElement>(null);
  const projectBtnRef = useRef<HTMLButtonElement>(null);
  const agentBtnRef = useRef<HTMLButtonElement>(null);
  const whereBtnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const wordsRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    let active = true;
    if (up) {
      void ask("places", {}).then((res) => {
        if (active) setTold("error" in res ? res.error : res.result);
      });
    }
    return () => {
      active = false;
    };
  }, [up, looks]);

  useEffect(() => {
    if (!menu) return;
    const focusTarget =
      menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitemradio"][aria-checked="true"]') ??
      menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitemradio"]');
    focusTarget?.focus();
    const onPointerDown = (e: MouseEvent): void => {
      if (pickersRef.current && !pickersRef.current.contains(e.target as Node)) {
        setMenu(undefined);
      }
    };
    const onKeyDown = (e: KeyboardEvent): void => {
      if (e.key === "Escape") {
        e.preventDefault();
        const ref = menu === "project" ? projectBtnRef : menu === "agents" ? agentBtnRef : whereBtnRef;
        setMenu(undefined);
        ref.current?.focus();
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [menu]);

  const box = desk.box(NEW);
  const { begin } = desk;
  const starting = begin.at === "starting";
  const at = typeof told === "object" ? resolvePlace(told, host, props.project, props.rows, chosen) : undefined;
  const ready = up && !starting && box.text.trim() !== "" && at?.project !== undefined && at.agent !== undefined;

  const submit = (): void => {
    // Read straight from desk at press time so a quick Enter before the next render still sends.
    const { text } = desk.box(NEW);
    if (!up || desk.begin.at === "starting" || text.trim() === "" || !at?.project || !at.agent) return;
    const params: Start = {
      machine: at.machine,
      project: at.project.id,
      ...(at.worktree !== undefined && { worktree: at.worktree }),
      agent: at.agent.name,
      model: at.model,
      effort: at.effort,
      text,
    };
    // Lock exact choices so a repeat after "maybe" sends the same request and key (B7).
    setChosen(choiceFromStart(params));
    setMenu(undefined);
    props.onStart(params);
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

  const pickProject = (id: string): void => {
    setChosen({ ...chosen, project: id });
    setMenu(undefined);
    projectBtnRef.current?.focus();
  };

  const pickAgent = (name: string): void => {
    setChosen({
      ...(chosen.project !== undefined && { project: chosen.project }),
      ...(chosen.own !== undefined && { own: chosen.own }),
      agent: name,
    });
    setMenu(undefined);
    agentBtnRef.current?.focus();
  };

  const pickWhere = (own: boolean): void => {
    setChosen({ ...chosen, own });
    setMenu(undefined);
    whereBtnRef.current?.focus();
  };

  const pickIdea = (idea: string): void => {
    desk.type(NEW, idea);
    wordsRef.current?.focus();
  };

  const name = at?.project?.name ?? props.project;
  const none =
    typeof told === "string"
      ? told
      : at !== undefined && at.projects.length === 0
        ? "There is no project on this computer yet."
        : at !== undefined && at.agents.length === 0
          ? "There is no agent on this computer yet."
          : at !== undefined && at.project === undefined
            ? `${props.project ?? "This project"} is not in mallee’s list of projects.`
            : undefined;

  const missingNote = at !== undefined ? formatMissingNote(at.missingAgents) : "";
  const agentLabel = at?.agent !== undefined ? modelLabel(at.agent) : "";
  const hint = !up
    ? "Not connected. Your words are kept."
    : box.text.trim() !== "" && !starting
      ? "Enter sends, Shift+Enter starts a new line"
      : "";

  return (
    <>
      <Top
        title="New thread"
        {...(name !== undefined && { who: name })}
        back={{ at: "list", ...(props.project !== undefined && { project: props.project }) }}
      />
      <div class="ws-doc" tabIndex={-1}>
        <div class="ws-col">
          <span class={starting ? "ws-koala thinks" : "ws-koala"} aria-hidden="true" />
          <h2>{name ? `What should we do in ${name}?` : "What should we do?"}</h2>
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
              value={box.text}
              readOnly={starting}
              onInput={(e) => desk.type(NEW, (e.currentTarget as HTMLTextAreaElement).value)}
              onKeyDown={(e) => {
                if (e.isComposing) return;
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  submit();
                }
              }}
            />
            <div class="ws-un">
              <span class={!up ? "ws-hint must" : "ws-hint"}>{hint}</span>
              <button
                type="button"
                class="ws-b pri"
                aria-disabled={ready ? undefined : "true"}
                onClick={submit}
              >
                {starting ? "Starting…" : "Start"}
              </button>
            </div>
          </div>

          {(begin.at === "failed" || begin.at === "maybe") && (
            <p class="ws-st bad" role="alert">
              <span>{beginErrorText(begin)}</span>
              {begin.at === "failed" && ready && (
                <button type="button" onClick={submit}>
                  Try again
                </button>
              )}
            </p>
          )}

          {none !== undefined && (
            <p class="ws-st bad" role="alert">
              <span>{none}</span>
              {typeof told === "object" && (
                <button type="button" onClick={() => setLooks(looks + 1)}>
                  Look again
                </button>
              )}
            </p>
          )}

          <div class="ws-pickers" ref={pickersRef} aria-busy={at === undefined}>
            {at !== undefined && (at.projects.length > 1 || at.project === undefined) && (
              <button
                ref={projectBtnRef}
                type="button"
                class="ws-sel"
                aria-haspopup="menu"
                aria-expanded={menu === "project"}
                aria-disabled={starting ? "true" : undefined}
                onClick={() => {
                  if (!starting) setMenu(menu === "project" ? undefined : "project");
                }}
              >
                <Icon of="folder" />
                <span>{at.project?.name ?? "Choose a project"}</span>
                <UpDownIcon />
              </button>
            )}

            {at?.agent !== undefined && (
              <button
                ref={agentBtnRef}
                type="button"
                class="ws-sel"
                aria-haspopup="menu"
                aria-expanded={menu === "agents"}
                aria-disabled={starting ? "true" : undefined}
                onClick={() => {
                  if (!starting) setMenu(menu === "agents" ? undefined : "agents");
                }}
              >
                <Logo agent={at.agent.name} />
                <span>{agentLabel ? `${at.agent.name} · ${agentLabel}` : at.agent.name}</span>
                <UpDownIcon />
              </button>
            )}

            {at !== undefined && (
              <button
                ref={whereBtnRef}
                type="button"
                class="ws-sel"
                aria-haspopup="menu"
                aria-expanded={menu === "where"}
                aria-disabled={starting ? "true" : undefined}
                onClick={() => {
                  if (!starting) setMenu(menu === "where" ? undefined : "where");
                }}
              >
                {at.worktree === undefined ? <BranchIcon /> : <Icon of="folder" />}
                <span>{at.worktree === undefined ? "In its own copy" : "In the folder itself"}</span>
                <UpDownIcon />
              </button>
            )}

            {menu === "project" && at !== undefined && (
              <div ref={menuRef} class="ws-menu" role="menu" aria-label="Choose a project" onKeyDown={handleMenuKey}>
                {at.projects.map((p) => {
                  const selected = p.id === at.project?.id;
                  return (
                    <button
                      key={p.id}
                      type="button"
                      role="menuitemradio"
                      aria-checked={selected}
                      onClick={() => pickProject(p.id)}
                    >
                      <Icon of="folder" />
                      <span>{p.name}</span>
                      {selected && <span class="ws-ck" aria-hidden="true">✓</span>}
                    </button>
                  );
                })}
              </div>
            )}

            {menu === "agents" && at !== undefined && (
              <div ref={menuRef} class="ws-menu" role="menu" aria-label="Choose an agent" onKeyDown={handleMenuKey}>
                {at.agents.map((agent) => {
                  const selected = agent.name === at.agent?.name;
                  const meta = agentMeta(agent.name);
                  const sub = modelLabel(agent);
                  return (
                    <button
                      key={agent.name}
                      type="button"
                      role="menuitemradio"
                      aria-checked={selected}
                      onClick={() => pickAgent(agent.name)}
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

            {menu === "where" && at !== undefined && (
              <div ref={menuRef} class="ws-menu" role="menu" aria-label="Where it works" onKeyDown={handleMenuKey}>
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={at.worktree === undefined}
                  onClick={() => pickWhere(true)}
                >
                  <BranchIcon />
                  <span>
                    In its own copy
                    <small>Your files stay as they are until you take the changes over. Several threads can work at once.</small>
                  </span>
                  {at.worktree === undefined && <span class="ws-ck" aria-hidden="true">✓</span>}
                </button>
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={at.worktree !== undefined}
                  onClick={() => pickWhere(false)}
                >
                  <Icon of="folder" />
                  <span>
                    In the folder itself
                    <small>{name ? `Changes show up in ${name} right away.` : "Changes show up in this folder right away."}</small>
                  </span>
                  {at.worktree !== undefined && <span class="ws-ck" aria-hidden="true">✓</span>}
                </button>
              </div>
            )}
          </div>

          {box.text === "" && !starting && (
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
