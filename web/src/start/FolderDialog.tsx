import type { JSX } from "preact";
import { useEffect, useReducer, useRef } from "preact/hooks";
import type { Link } from "../link.ts";
import { Icon } from "../Marks.tsx";
import type { Folder, FolderId } from "../wire.ts";
import {
  canUseFolder,
  folderUseLabel,
  footerLabel,
  INITIAL_FOLDER_STATE,
  lastNameOf,
  reduceFolder,
  targetFolderId,
  targetFolderName,
} from "./logic.ts";

export interface FolderDialogProps {
  open: boolean;
  ask: Link["ask"];
  up: boolean;
  onClose(): void;
  onAdded(project: string): void;
}

/** Modal folder chooser backed by `folders` and `add` in wire.ts. Uses only opaque server folder IDs. */
export function FolderDialog({ open, ask, up, onClose, onAdded }: FolderDialogProps): JSX.Element | undefined {
  const dlgRef = useRef<HTMLDialogElement>(null);
  const firstRowRef = useRef<HTMLButtonElement>(null);
  const backBtnRef = useRef<HTMLButtonElement>(null);
  const openerRef = useRef<HTMLElement | undefined>(undefined);
  const listSeqRef = useRef(0);
  const addSeqRef = useRef(0);
  const openRef = useRef(open);
  const loadedRef = useRef(false);

  const [state, dispatch] = useReducer(reduceFolder, INITIAL_FOLDER_STATE);
  openRef.current = open;
  loadedRef.current = state.loaded;

  const loadFolder = async (folderId?: FolderId): Promise<void> => {
    const seq = ++listSeqRef.current;
    dispatch(folderId === undefined ? { type: "load_start" } : { type: "load_start", folderId });
    const told = await ask("folders", folderId === undefined ? {} : { folder: folderId });
    if (seq !== listSeqRef.current || !openRef.current) return;
    if ("error" in told) {
      dispatch({ type: "load_err", error: told.error });
      return;
    }
    dispatch({
      type: "load_ok",
      ...(folderId !== undefined && { folderId }),
      ...(told.result.up !== undefined && { up: told.result.up }),
      path: told.result.path,
      folders: told.result.folders,
    });
  };

  // A7: start cleanly from INITIAL_FOLDER_STATE at each opening (and reset on close) so a dialog
  // closed mid-read never gets stuck loading forever, and newly created folders always appear.
  useEffect(() => {
    const dlg = dlgRef.current;
    if (!open || !dlg) return;
    const active = document.activeElement;
    openerRef.current = active instanceof HTMLElement && active !== document.body ? active : undefined;
    if (!dlg.open) dlg.showModal();
    loadedRef.current = false;
    dispatch({ type: "reset" });
    return () => {
      listSeqRef.current++;
      addSeqRef.current++;
      loadedRef.current = false;
      dispatch({ type: "reset" });
      if (dlg.open) dlg.close();
      const opener = openerRef.current;
      openerRef.current = undefined;
      if (opener?.isConnected) opener.focus();
    };
  }, [open]);

  // Load home when opened (or after coming back online if it never loaded once).
  // A blink after loading keeps the current folder and selection (B3) and never cancels an in-flight add (A5).
  useEffect(() => {
    if (!open || !up || loadedRef.current || state.loading || state.listError !== undefined) return;
    void loadFolder(undefined);
  }, [open, up, state.loading, state.listError]);

  // Move focus to the first row when Home loads and after navigating into a subfolder, or Back if empty (C1).
  useEffect(() => {
    if (!open || state.loads < 1 || state.loading || state.selected !== undefined) return;
    (firstRowRef.current ?? backBtnRef.current ?? dlgRef.current)?.focus();
  }, [open, state.loads, state.loading, state.selected]);

  if (!open) return undefined;

  const offlineError = !up ? "Not connected. Try again once mallee is back." : undefined;
  const shownError = state.selected?.closed ?? offlineError ?? state.listError ?? state.addError;
  const targetId = targetFolderId(state);
  const usable = canUseFolder(state, up);

  const handleClose = (): void => {
    // Never lock the user inside the dialog (A5): closing stops waiting on any in-flight read or add.
    listSeqRef.current++;
    addSeqRef.current++;
    loadedRef.current = false;
    dispatch({ type: "reset" });
    onClose();
  };

  const handleInto = (entry: Folder): void => {
    if (state.adding || !up) return;
    if (entry.closed !== undefined) {
      dispatch({ type: "pick", folder: entry });
      return;
    }
    void loadFolder(entry.id);
  };

  const handleUse = async (): Promise<void> => {
    if (state.addedProject !== undefined) {
      onAdded(state.addedProject.id);
      return;
    }
    if (!usable || targetId === undefined) return;
    const pickedName = targetFolderName(state);
    const seq = ++addSeqRef.current;
    dispatch({ type: "add_start" });
    const told = await ask("add", { folder: targetId });
    if (seq !== addSeqRef.current || !openRef.current) return;
    if ("error" in told) {
      dispatch({
        type: "add_err",
        error: told.error,
        ...(told.code !== undefined && { code: told.code }),
      });
      return;
    }
    // `add` returns the project's full path/id (A10): compare its readable name, pass the whole id to onAdded.
    const addedId = told.result.project;
    const addedName = lastNameOf(addedId);
    if (addedName !== pickedName && pickedName !== "") {
      dispatch({ type: "add_other", picked: pickedName, id: addedId, name: addedName });
      return;
    }
    dispatch({ type: "add_reset" });
    onAdded(addedId);
  };

  return (
    <dialog
      ref={dlgRef}
      class="ws-dlg"
      aria-labelledby="ws-dlg-title"
      onCancel={(e) => {
        e.preventDefault();
        handleClose();
      }}
    >
      <h2 id="ws-dlg-title">Choose a folder</h2>

      <div class="ws-path">
        {state.parentId !== undefined && (
          <button
            ref={backBtnRef}
            type="button"
            class="ws-up"
            aria-label="Go up one folder"
            aria-disabled={!up || state.adding ? "true" : undefined}
            onClick={() => {
              if (!state.adding && up && state.parentId !== undefined) void loadFolder(state.parentId);
            }}
          >
            <Icon of="back" />
            <span>Back</span>
          </button>
        )}
        <span class="ws-cut">{state.path || "Home"}</span>
      </div>

      {state.loading ? (
        <ul aria-busy="true" aria-label="Folders">
          <li class="ws-sk-wrap" role="status" aria-label="Reading folders">
            <span class="ws-sk w1" aria-hidden="true" />
            <span class="ws-sk w2" aria-hidden="true" />
            <span class="ws-sk w3" aria-hidden="true" />
            <span class="ws-sk w4" aria-hidden="true" />
          </li>
        </ul>
      ) : (
        <ul aria-label="Folders">
          {state.listError !== undefined ? (
            <li class="ws-empty-row ws-fail-row">
              <span>This folder couldn’t be read.</span>
              {up && (
                <button
                  type="button"
                  class="ws-link"
                  onClick={() => void loadFolder(state.requestedId ?? state.currentId)}
                >
                  Try again
                </button>
              )}
            </li>
          ) : state.folders.length === 0 ? (
            <li class="ws-empty-row">
              {state.loaded ? "No folders in here. You can use this one." : "Not connected yet."}
            </li>
          ) : (
            state.folders.map((entry, i) => {
              const isSelected = state.selected?.id === entry.id;
              return (
                <li key={entry.id}>
                  <button
                    {...(i === 0 && { ref: firstRowRef })}
                    type="button"
                    autoFocus={i === 0 && state.selected === undefined}
                    aria-pressed={isSelected}
                    onClick={() => {
                      if (!state.adding) dispatch({ type: "pick", folder: entry });
                    }}
                    onDblClick={() => handleInto(entry)}
                  >
                    <Icon of="folder" />
                    <span class="ws-grow ws-cut">{entry.name}</span>
                    {entry.project && <span class="ws-tag">Added</span>}
                  </button>
                  {entry.closed === undefined && (
                    <button
                      type="button"
                      class="ws-in"
                      aria-label={`Look inside ${entry.name}`}
                      title="Look inside"
                      onClick={() => handleInto(entry)}
                    >
                      <Icon of="right" />
                    </button>
                  )}
                </li>
              );
            })
          )}
        </ul>
      )}

      {shownError !== undefined && (
        <p class="ws-err" role="alert">
          {shownError}
        </p>
      )}
      {state.addedProject !== undefined && shownError === undefined && (
        <p class="ws-note" role="status">
          “{state.addedProject.picked}” is inside the project <strong>{state.addedProject.name}</strong>, so mallee added <strong>{state.addedProject.name}</strong>.
        </p>
      )}
      {state.adding && shownError === undefined && (
        <p class="ws-note" role="status">
          Adding this folder. Closing this window won’t stop it.
        </p>
      )}
      {!state.adding && state.addedProject === undefined && state.selected !== undefined && !state.selected.git && shownError === undefined && (
        <p class="ws-note">
          If this folder is inside a project, mallee adds that project.
        </p>
      )}

      <footer>
        <span class="ws-grow ws-cut">{state.selected && footerLabel(state.path, state.selected)}</span>
        <button type="button" class="ws-b quiet" onClick={handleClose}>
          Cancel
        </button>
        <button
          type="button"
          class="ws-b pri"
          aria-disabled={usable ? undefined : "true"}
          onClick={() => {
            if (usable) void handleUse();
          }}
        >
          {folderUseLabel(state)}
        </button>
      </footer>
    </dialog>
  );
}
