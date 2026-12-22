import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { Link } from "../link.ts";
import type { Folder, FolderId } from "../wire.ts";
import { ChevIcon, FolderIcon } from "./Icons.tsx";
import { canUseFolder, footerLabel, targetFolderId, targetFolderName } from "./logic.ts";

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
  const reqRef = useRef(0);
  const loadedRef = useRef(false);

  const [currentId, setCurrentId] = useState<FolderId | undefined>(undefined);
  const [path, setPath] = useState("");
  const [parentId, setParentId] = useState<FolderId | undefined>(undefined);
  const [folders, setFolders] = useState<Folder[]>([]);
  const [selected, setSelected] = useState<Folder | undefined>(undefined);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | undefined>(undefined);
  const [adding, setAdding] = useState(false);
  const [loadedCount, setLoadedCount] = useState(0);

  const loadFolder = async (folderId?: FolderId): Promise<void> => {
    const seq = ++reqRef.current;
    setLoading(true);
    setError(undefined);
    setSelected(undefined);
    const told = await ask("folders", folderId === undefined ? {} : { folder: folderId });
    if (seq !== reqRef.current) return;
    setLoading(false);
    if ("error" in told) {
      setError(told.error);
      return;
    }
    loadedRef.current = true;
    setCurrentId(folderId);
    setPath(told.result.path);
    setParentId(told.result.up);
    setFolders(told.result.folders);
    setLoadedCount((n) => n + 1);
  };

  useEffect(() => {
    const dlg = dlgRef.current;
    if (!open || !dlg) return;
    if (!dlg.open) dlg.showModal();
    loadedRef.current = false;
    setLoadedCount(0);
    setCurrentId(undefined);
    setPath("");
    setParentId(undefined);
    setFolders([]);
    setSelected(undefined);
    setError(undefined);
    return () => {
      reqRef.current++;
      if (dlg.open) dlg.close();
    };
  }, [open]);

  // Load home on open (and once connection returns if it opened offline) without losing current folder on reconnect.
  useEffect(() => {
    if (!open) return;
    if (up && !loadedRef.current && !loading) {
      void loadFolder(undefined);
    }
  }, [open, up]);

  useEffect(() => {
    if (open && loadedCount > 1 && !loading && !selected) {
      firstRowRef.current?.focus();
    }
  }, [open, loadedCount, loading, selected]);

  if (!open) return undefined;

  const offlineError = !up ? "Not connected. Try again once mallee is back." : undefined;
  const shownError = selected?.closed ?? offlineError ?? error;
  const targetId = targetFolderId(currentId, selected);
  const targetName = targetFolderName(path, selected);
  const usable = canUseFolder(currentId, selected, error, !up || loading || adding);

  const handlePick = (entry: Folder): void => {
    if (adding) return;
    const changed = entry.id !== selected?.id;
    setSelected(entry);
    // Clear an error from a prior add attempt only when picking a different folder.
    if (changed && entry.closed === undefined && error !== undefined) setError(undefined);
  };

  const handleInto = (entry: Folder): void => {
    if (adding || !up) return;
    if (entry.closed !== undefined) {
      setSelected(entry);
      return;
    }
    void loadFolder(entry.id);
  };

  const handleUp = (): void => {
    if (adding || !up || parentId === undefined) return;
    void loadFolder(parentId);
  };

  const handleUse = async (): Promise<void> => {
    if (!usable || targetId === undefined) return;
    const seq = ++reqRef.current;
    setAdding(true);
    setError(undefined);
    const told = await ask("add", { folder: targetId });
    if (seq !== reqRef.current) return;
    setAdding(false);
    if ("error" in told) {
      setError(told.error);
      return;
    }
    onAdded(told.result.project);
  };

  return (
    <dialog
      ref={dlgRef}
      class="ws-dlg"
      aria-labelledby="ws-dlg-title"
      onCancel={(e) => {
        e.preventDefault();
        if (!adding) onClose();
      }}
    >
      <h2 id="ws-dlg-title">Choose a folder</h2>

      <div class="ws-path">
        {parentId !== undefined && (
          <button
            type="button"
            class="ws-up"
            aria-label="Go up one folder"
            aria-disabled={!up || adding ? "true" : undefined}
            onClick={handleUp}
          >
            <ChevIcon small flip />
            <span>Back</span>
          </button>
        )}
        <span class="ws-cut">{path || "Home"}</span>
      </div>

      {loading ? (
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
          {folders.length === 0 ? (
            <li class="ws-empty-row">
              {up ? "No folders in here. You can use this one." : "Not connected yet."}
            </li>
          ) : (
            folders.map((entry, i) => {
              const isSelected = selected?.id === entry.id;
              return (
                <li key={entry.id}>
                  <button
                    {...(i === 0 && { ref: firstRowRef })}
                    type="button"
                    autoFocus={i === 0 && !selected}
                    aria-pressed={isSelected}
                    onClick={() => handlePick(entry)}
                    onDblClick={() => handleInto(entry)}
                  >
                    <FolderIcon />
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
                      <ChevIcon />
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

      <footer>
        <span class="ws-grow ws-cut">{footerLabel(path, selected)}</span>
        <button
          type="button"
          class="ws-b quiet"
          aria-disabled={adding ? "true" : undefined}
          onClick={() => {
            if (!adding) onClose();
          }}
        >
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
          {adding ? "Adding…" : targetName ? `Use “${targetName}”` : "Use this folder"}
        </button>
      </footer>
    </dialog>
  );
}
