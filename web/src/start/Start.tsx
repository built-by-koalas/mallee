import { useEffect, useRef, useState } from "preact/hooks";
import { Go } from "../Go.tsx";
import type { Link } from "../link.ts";
import { Icon, Logo } from "../Marks.tsx";
import type { Route } from "../route.ts";
import { Top } from "../Top.tsx";
import type { Agent } from "../wire.ts";
import { FolderDialog } from "./FolderDialog.tsx";
import {
  agentMeta,
  formatReadyHeading,
  installChoices,
  resolveOs,
  summarizeStart,
  terminalSteps,
  unsureLine,
} from "./logic.ts";
import "./start.css";

export interface StartProps {
  /** Missing until the server told them. */
  agents: readonly Agent[] | undefined;
  ask: Link["ask"];
  up: boolean;
  go: (to: Route) => void;
  /** Server host OS when known; otherwise falls back gently to the browser's OS. */
  os?: "mac" | "linux";
}

// web-start's piece: the very first time. An agent, its sign-in, a folder; then `go({ at: "new", project })`.
export function Start({ agents, ask, up, go, os }: StartProps) {
  const [dialogOpen, setDialogOpen] = useState(false);
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== undefined) clearTimeout(copyTimerRef.current);
    };
  }, []);

  const summary = summarizeStart(agents);
  const isWaiting = summary.kind !== "ready";
  const signInName = summary.signInAgent?.name ?? "claude";
  const term = terminalSteps(resolveOs(os));

  useEffect(() => {
    if (copyTimerRef.current !== undefined) clearTimeout(copyTimerRef.current);
    setCopyState("idle");
  }, [signInName]);

  const copyCommand = async (): Promise<void> => {
    if (copyTimerRef.current !== undefined) clearTimeout(copyTimerRef.current);
    try {
      if (!navigator.clipboard) throw new Error("unavailable");
      await navigator.clipboard.writeText(signInName);
      setCopyState("copied");
      copyTimerRef.current = setTimeout(() => setCopyState("idle"), 2500);
    } catch {
      setCopyState("failed");
    }
  };

  const heading =
    summary.kind === "noagent"
      ? "First, an agent"
      : summary.kind === "signin"
        ? "Almost there"
        : "Let’s set up your first project";

  return (
    <>
      <Top title="Welcome" />
      <div class="ws-doc" tabIndex={-1}>
        <div class="ws-col">
          <span class="ws-koala" aria-hidden="true" />
          <h2>{heading}</h2>
          <p class="ws-lead">
            mallee lets coding agents work on your projects, on this computer. You don’t need an account with mallee.
          </p>

          <ol class="ws-do">
            {summary.kind === "loading" && (
              <li class="ws-late" role="status" aria-label="Checking agents on this computer">
                <span class="ws-no" aria-hidden="true">1</span>
                <div class="ws-grow">
                  <span class="ws-sk w2" aria-hidden="true" />
                </div>
              </li>
            )}

            {summary.kind === "ready" && (
              <li>
                <span class="ws-no ok" aria-hidden="true">✓</span>
                <div class="ws-grow">
                  <h3>{formatReadyHeading(summary.readyAgents)}</h3>
                  <p>Agents do the work, you say what you want. {unsureLine(summary.readyAgents)}</p>
                </div>
              </li>
            )}

            {summary.kind === "noagent" && (
              <>
                <li>
                  <span class="ws-no" aria-hidden="true">1</span>
                  <div class="ws-grow">
                    <h3>Get an agent</h3>
                    <p>
                      An agent is the program that does the work. None is on this computer yet. Any one of these will do, and this page notices when it’s there.
                    </p>
                  </div>
                </li>
                <li class="ws-subrow">
                  <ul class="ws-pick">
                    {installChoices(agents).map((name) => {
                      const meta = agentMeta(name);
                      return (
                        <li key={name}>
                          <Logo agent={name} />
                          <span class="ws-grow">
                            <strong>{name}</strong> <small>{meta.by}</small>
                          </span>
                          {meta.site !== undefined && (
                            <a class="ws-ext" href={meta.site} target="_blank" rel="noreferrer">
                              How to get it ↗
                            </a>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                </li>
              </>
            )}

            {summary.kind === "signin" && (
              <li>
                <span class="ws-no" aria-hidden="true">1</span>
                <div class="ws-grow">
                  <h3>Sign in to {signInName}</h3>
                  <p>
                    {signInName} is on this computer, but not signed in. That happens once, in {signInName}’s own window, not here.
                  </p>
                </div>
              </li>
            )}

            {summary.signInAgent && (
              <li class="ws-subrow">
                <ol class="ws-pick">
                  <li>
                    <span class="ws-grow">
                      {term.lead}
                      <strong>{term.app}</strong>. <small>{term.detail}</small>
                    </span>
                  </li>
                  <li>
                    <span class="ws-grow">Paste this into it and press Return.</span>
                    <code>{signInName}</code>
                    <button type="button" class="ws-b" onClick={() => void copyCommand()}>
                      {copyState === "copied" ? "Copied" : copyState === "failed" ? "Copy failed" : "Copy"}
                    </button>
                  </li>
                  <li>
                    <span class="ws-grow">
                      {summary.kind === "signin" ? <>Sign in as it tells you. <small>Then come back. This page notices by itself.</small></> : <>If it asks you to sign in, do as it tells you. <small>Then come back.</small></>}
                    </span>
                  </li>
                </ol>
              </li>
            )}

            <li class={isWaiting ? "ws-later" : undefined}>
              <span class="ws-no" aria-hidden="true">2</span>
              <div class="ws-grow">
                <h3>Choose a folder</h3>
                <p>The folder your project is in. That’s where the agents read and change files.</p>
              </div>
              <div class="ws-acts">
                {!isWaiting && (
                  <button
                    type="button"
                    class="ws-b pri"
                    aria-disabled={up ? undefined : "true"}
                    onClick={() => {
                      if (up) setDialogOpen(true);
                    }}
                  >
                    <Icon of="folder" />
                    Choose a folder…
                  </button>
                )}
              </div>
            </li>

            <li class="ws-later">
              <span class="ws-no" aria-hidden="true">3</span>
              <div class="ws-grow">
                <h3>Say what you want</h3>
                <p>In your own words. You see each step, and you can stop it at any time.</p>
              </div>
            </li>
          </ol>
          {/* (on a phone this page stands in place of the list) */}
          <Go class="link ws-usage" to={{ at: "usage" }}>Usage</Go>
        </div>

        <FolderDialog
          open={dialogOpen}
          ask={ask}
          up={up}
          onClose={() => setDialogOpen(false)}
          onAdded={(project) => {
            setDialogOpen(false);
            go({ at: "new", project });
          }}
        />
      </div>
    </>
  );
}
