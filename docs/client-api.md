# Local client API v1

Start `mallee api` in the workspace directory. Give each client its own child process. Write one UTF-8 JSON object per line, flush, and read one response line. The process exits on EOF. Rust clients can also use `mallee::api::{Backend, Request, Command, Response}` directly. Run blocking calls on a worker thread. Use the CLI process when embedding a separate Rust application that cannot locate the Mallee executable.

This interface has the local user's full privileges, including program execution. Give control of stdin only to a trusted local client. Never expose it directly over a network or pass untrusted content as commands. A browser needs an authenticated local host adapter. No listener is opened.

## First connection

```json
{"version":1,"id":1,"command":{"op":"hello"}}
{"version":1,"id":2,"command":{"op":"sync"}}
```

Responses echo the numeric id and version. Success has a `result` with `kind` and, when applicable, `data`. Failure has an `error` with a code and human-readable message. Invalid requests have a null id if it could not be recovered. Codes are `invalid_request`, `unsupported_version`, and `rejected`. A line over 12 MiB ends the connection. Correlation IDs do not deduplicate writes.

The initial changes result contains the workspace, installed apps, removals and a cursor. Replace each returned app by manifest ID, delete removed IDs and replace the workspace only when non-null. Store the returned cursor **after** applying the whole response. Poll sync with that cursor as `command.cursor` to receive replacements since the last applied state. Reconnect with the same cursor only if the client still has that state. Omit it for a full refresh. This is state synchronization, not a replay of every transient event. App records come from one SQLite read transaction. Transcripts, terminals and repository files are sampled separately. Streams contain partial text keyed by run ID, and the final artifact is authoritative.

## Standalone agents and terminals

```json
{"version":1,"id":3,"command":{"op":"agent","provider":"claude"}}
{"version":1,"id":4,"command":{"op":"terminal","action":{"op":"attach","tab":"TAB_ID","cols":120,"rows":36}}}
{"version":1,"id":5,"command":{"op":"terminal","action":{"op":"read","connection":"CONNECTION_ID","wait_ms":100}}}
{"version":1,"id":6,"command":{"op":"terminal","action":{"op":"detach","connection":"CONNECTION_ID"}}}
```

Use the returned terminal's `id` for TAB_ID. The attachment's `connection` belongs only to that API process. Read returns base64 terminal bytes, possibly split within an escape sequence or UTF-8 character. Empty data with closed false means timeout. The maximum wait is one second. Keep draining output. For text-only display use terminal action `screen` with the tab ID.

Send input bytes with action `write`, base64 `data`, connection and `seq`. Use `resize` with cols, rows, connection and seq. Start at zero per attachment and increment after each accepted write or resize. Detach or exit the API process to leave the program running. Reattach using the tab ID from sync. Explicit `interrupt` sends Ctrl+C and `terminate` ends the whole tab. Neither checks an editor's dirty state.

Agent providers are claude, codex and pi. Optional model selects a CLI model. Optional resume names an existing local transcript in the same directory. Resume launches a provider process and should only be used for a stopped conversation. Reattach to an existing live tab instead. A separate terminal action `create` opens a shell. Use `launch` with argv such as ["nvim","README.md"] to execute a program directly.

The thread command reads a discovered transcript by agent, id and cwd. To address an existing managed pane, copy a complete target from workspace.recipients into a message command with text. Refresh on rejection. A transcript alone does not grant access to an unrelated terminal.

## Workflows

Use draft, edit and simulate with the current draft revision. Edit takes an Edit object, including save with TOML source or install. Simulation returns a disposable snapshot. Inspect permissions and obtain user approval before installation. For record workflows use preview with app, record and factory, then act with app and an SDK action. Start requires the returned stamp and a unique request string. Reuse the same request on transport retry. Decide with app, the entire pending key, pick and reason. Save approved copy separately using save_approved with record id, key and field. No external delivery is implied.

Use repository actions list, preview, start and stop for a Git workflow. Pass the complete preview back unchanged to start only after approval. Omit app on repository decisions. On conflicts, resync and ask the user about the current evidence.

The serializable enums in src/api.rs and src/apps/sdk.rs define the wire fields. See tests/client_api.rs for a runnable two-client example. Run cargo test --test client_api --test session_api --test apps in an isolated test environment.
