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

Each workspace terminal reports its current folder (`cwd`), foreground program (`running`, null at the shell prompt), exit status (`ended`, null while live), and ownership (`ours`). New layout keeps the last screen when the program exits. Send `{"op":"terminal","action":{"op":"close","tab":"TAB_ID","sure":false}}` when removing a tab. On a running program show the refusal and use `sure:true` only on a second close within five seconds. A non-owned program is left running. Detach the local connection when removing it. Browser clients use `terminal_tab` with `thread`, `op:"close"`, `tab` and `sure`.

For an owned terminal with a non-null exit status, send `{"op":"terminal","action":{"op":"restart","tab":"TAB_ID"}}`. A restart never replaces a live process.

With New layout enabled, a local browser can use `checkout` instead of `thread` for terminal list, create, close and restart. Open one same-origin WebSocket at `/api/terminals` per window. Send the window's `{key,stream}` as the first text frame. Wait for `{"ready":true}`, then send `{"id":"UUID","op":"watch_terminal","checkout":"CHECKOUT","tab":"TAB_ID","cols":120,"rows":36}`. Use a fresh UUID per attachment. After `{id,attached:true}`, accept `{id,data,closed}` with base64 bytes. Send `write` with base64 `data` or `resize` with `cols,rows`, both with that id and one shared sequence `seq` starting at zero per attachment. Send `unwatch_terminal` with the id to detach. An `{id,error}` ends that attachment. On disconnect keep the last screen, discard input and reattach for a fresh redraw.

Agent providers are claude, codex and pi. Optional model selects a CLI model. Optional resume names an existing local transcript in the same directory. Resume launches a provider process and should only be used for a stopped conversation. Reattach to an existing live tab instead. A separate terminal action `create` opens a shell. Use `launch` with argv such as ["nvim","README.md"] to execute a program directly.

The thread command reads a discovered transcript by agent, id and cwd. To address an existing managed pane, copy a complete target from workspace.recipients into a message command with text. Refresh on rejection. A transcript alone does not grant access to an unrelated terminal.

## Workflows

Use draft, edit and simulate with the current draft revision. Edit takes an Edit object, including save with TOML source or install. Simulation returns a disposable snapshot. Inspect permissions and obtain user approval before installation. For record workflows use preview with app, record and factory, then act with app and an SDK action. Start requires the returned stamp and a unique request string. Reuse the same request on transport retry. Decide with app, the entire pending key, pick and reason. Save approved copy separately using save_approved with record id, key and field. No external delivery is implied.

Use repository actions list, preview, start and stop for a Git workflow. Pass the complete preview back unchanged to start only after approval. Omit app on repository decisions. On conflicts, resync and ask the user about the current evidence.

The serializable enums in src/api.rs and src/apps/sdk.rs define the wire fields. See tests/client_api.rs for a runnable two-client example. Run cargo test --test client_api --test session_api --test apps in an isolated test environment.

## Streaming clients

Use `mallee api --rpc` for newline-delimited JSON-RPC 2.0 over stdio. Use `mallee api --ws` to keep one shared host for multiple trusted clients. Run it in the workspace, keep its stdin open and read one JSON line from a **private** stdout pipe. The launcher gets a loopback URL and a random token. Send the token alone as the first text frame within five seconds. Wait for the `ready` notification before sending requests. Keep the token out of URLs, logs and storage. The bearer can execute programs as the local user. Only hand it to trusted code. Browser origins must be local HTTP or HTTPS on localhost or 127.0.0.1. Closing launcher stdin ends the host. Each launch has a fresh secret and replay epoch.

Each message is a single JSON object, up to 12 MiB inbound. Use a unique id for every operation and consume notifications even while awaiting replies. Batches are unsupported. The `call` method takes a v1 command directly. The result has the same kind and data fields as v1. A rejected command returns error code -32000. Do not blindly retry writes after transport failure.

```json
{"jsonrpc":"2.0","id":1,"method":"subscribe","params":{"topics":["workspace","workflows","notifications","git","files"]}}
{"jsonrpc":"2.0","id":2,"method":"call","params":{"op":"agent","provider":"claude"}}
{"jsonrpc":"2.0","id":3,"method":"call","params":{"op":"terminal","action":{"op":"attach","tab":"TAB_ID","cols":120,"rows":36}}}
{"jsonrpc":"2.0","id":4,"method":"watch_terminal","params":{"connection":"CONNECTION_ID"}}
```

### State and recovery

One subscription per connection. Omit topics to receive all. A new subscribe replaces the filter. Use unsubscribe to stop workspace changes. The first `changes` notification has `params.reset` true. Clear subscribed state, apply each entry in `params.updates`, then save `params.position` alongside that state. Each topic replaces its previous value. On reconnect send the saved position as `params.after` in subscribe with the same topics. A current position waits for the next event. Gaps between sequence numbers are normal with filters.

- `workspace` includes tasks, threads, worktrees, tabs, repository runs, recipients and links.
- `workflows` holds the complete installed app list. Use the run ID to look up a streaming preview in streams. Committed outputs supersede previews.
- `notifications` contains pending decisions and agent questions. Use the decision key with decide. Open the indicated pane or terminal for an agent prompt and review the current screen before answering.
- `git` lists dirty paths with branch and head. Null means no Git repository.
- `files` invalidates relative paths. Request the current listing with `call` and `{"op":"files"}` on rescan. If watching is false, refresh manually. Filesystem events can be coalesced.
- `unavailable` reports a failed sample. Retain existing data until recovery. `recovered` clears the error.

The host keeps up to 256 updates and 8 MiB of serialized history in memory. A client outside this window, on another epoch or changing filters gets a reset. State is sampled, so intermediate provider tokens and rapid transitions may coalesce. Only emitted state changes are replayable. No client polling is required.

### Terminal and transcript streams

A watched attachment emits `output` with connection, zero-based seq, base64 data and closed. Send writes and resizes via call using their separate input sequence. Detach to stop. Reattach by tab after reconnect and start the emulator with the fresh redraw. Raw PTY bytes and keystrokes are excluded from shared history.

Use `watch_thread` with agent, id and cwd from workspace. Its reply contains thread and turns. For each `turns` notification truncate the array to length from and append turns. This captures edits, tool requests, results and summaries recorded by the provider. A new watch replaces the previous thread. On `thread_unavailable` or reconnect, obtain a new snapshot with watch_thread. Stop with unwatch_thread. For immediate interactive CLI output use watch_terminal.

### Rust and verification

Create one `mallee::api::stream::Feed::open` per workspace. Clone it for each consumer and call subscribe with a topic set and optional position. Receive typed batches with recv on a worker thread. Use Backend for commands. The JSON-RPC Session uses the same feed and its own attachment handles.

Run `cargo test --offline --test stream_api` in an isolated tmux environment. The explicit `live_gatherly_reconnect` ignored test uses signed-in Claude and Codex accounts for two billable turns on a synthetic Book Exchange record. It stops at approval.

### Frame sidebar (#273)

Enable **New layout** in Window settings or with
`mallee layout set new-layout true`. Both sidebar commands require it.
Use `Backend::everywhere()` and `api::stream::Feed::everywhere()` for the
registered projects. Run reads on a worker thread. A folder without Git
has thread rows directly under its project.

| Command | Browser method and params | Result |
| --- | --- | --- |
| `{"op":"side","group":"project"}` | `side` with `{"group":"project"}` | Ordered rows |
| `{"op":"side_set","group":"state"}` | `side_set` with `{"group":"state"}` | Accepted |
| `{"op":"side_set","fold":["more:/work/shop",false]}` | `side_set` with the same fold | Accepted |
| `{"op":"side_set","forget_missing":"/work/shop"}` | `side_set` with the same absolute path | Removes only a missing folder from recent projects. Local New layout web sessions report the saved absolute path as `missing_project` alongside `folder_gone` when available. The display value `cwd` may be shortened. Existing folders, threads, drafts and files are kept. Cannot be combined with group or fold. |

Omit the group in a read to use the saved preference. A read alone never
changes that preference. Use the returned row ID for folds. Rows include
folded descendants so selection can survive a collapse. A folded row hides
the following deeper rows up to the next row of equal or lesser depth.
The `more` row starts folded. Empty state groups are absent.

Subscribe to `workspace`. Compare `side_revisions` keyed by project path
against the last applied snapshot, including keys that disappeared.
Refresh `side` after a change or reset. Thread identity is
`{"agent":"claude","id":"example","cwd":"/work/shop"}`.
The old `running` flag remains. With the layout enabled, use `state`
(`asks`, `working`, `failed`, `stopped`, `done`, `idle`), `asks`, `parent`
and `project` for display. Done means finished and unread.

A start action under `act` or `repository` accepts `origin_thread` with that
identity. An open decision takes precedence over its parent's other states.
An older run or a start without an origin stays independent. Answer using
the existing decision key, then refresh on the next workspace update.

### Checkout tabs (#281)

With New layout enabled, send `{"op":"panes","checkout":"/work/shop"}`
or use the matching browser method. The special checkout `koala` addresses
Koala. Both reads and saves return `{panes, stale}` inside the normal reply.
A fresh checkout starts with the newest conversation on the left, or an
empty side if no thread exists. The right starts empty and closed.

A save for a checkout with no conversations can look like this.

```json
{"op":"save_panes","checkout":"/work/shop","expect":0,"panes":{
  "revision":0,
  "left":{"panes":[],"split":"beside","front":0},
  "right":{"panes":[{"tabs":[{"kind":"page","page":"changes"}],"current":0}],"split":"below","front":0},
  "right_open":true
}}
```

A side has up to two panes. Indices start at zero, with front zero for an
empty side. Each pane has at least one tab. Left accepts thread, begin,
step and setup. Right accepts run, design, note, terminal, file and page.
A thread tab holds agent, id and cwd alongside kind. IDs, paths, split
direction and current tabs survive restart. Zoom, focus, drafts and scroll
positions stay out of this file. Closed terminals and missing files disappear
from replies, along with panes left empty by their removal.

Use the returned revision for the next expect. A stale save changes nothing.
Reapply the user's one change to the returned panes and retry once. Save
structural changes immediately. Coalesce selection-only saves to one a second.

With New layout enabled, each sidebar row also carries `hidden` (an ancestor
is folded) and `address` (the existing web thread ID when available). Keep
hidden rows for tab titles and Inbox counts. Both clients can apply a single
tab change using `pane_action`. The backend checks the revision and retries
one conflict using the tab identity. The reply has the same shape as `panes`.

```json
{"op":"pane_action","checkout":"/work/shop","action":{"action":"open","tab":{"kind":"page","page":"usage"}}}
{"op":"pane_action","checkout":"/work/shop","action":{"action":"right","open":false}}
{"op":"pane_action","checkout":"/work/shop","action":{"action":"split","split":"below","tab":{"kind":"page","page":"usage"},"room":{"unit":"cells","width":152,"height":50}}}
{"op":"pane_action","checkout":"/work/shop","action":{"action":"close","tab":{"kind":"page","page":"usage"}}}
```

For a split, send the exact tab and the room left after the sidebar. Use
`pixels` for the browser and `cells` for the terminal. A successful split puts
the named tab in the second pane and selects it. If it was the only tool,
the new pane shows the New tab list. Opening a page there replaces that list.
An empty checkout has no left tab. Splitting a lone conversation adds a
left-side `{"kind":"chooser"}` in the second pane. It creates no conversation.
Opening a different thread there replaces the chooser and keeps the first
conversation in place. Closing the last tab removes the pane. A missing tab, a third pane or
insufficient space leaves the arrangement unchanged.

Include the same `room` in `at` to get the split commands and their current
availability in `actions`. Send the returned `target` with `do`. The backend
checks the named tab and space again when retrying a concurrent save.

### Keyboard actions with New layout

Ask for the ordered list when focus, checkout, tab or available space changes,
and when the workspace's `action_revision` changes. Pass one or two for
`sides`. Supply a complete thread key and the tab under focus when present.

```json
{"op":"actions","at":{"checkout":"/work/shop","sides":2,"thread":{"agent":"claude","id":"story","cwd":"/work/shop"},"tab":{"kind":"page","page":"usage"}}}
{"op":"do","id":"workspace.inbox","at":{"checkout":"/work/shop","sides":2}}
```

The browser uses `actions` and `do` with the same fields except `op`. Each
action has an ID, name, group, menu (`space`, `q` or `none`), key, aliases,
an optional blocked reason and a screen flag. Display the reason for a
blocked action. Handle screen actions in the client. The backend rejects
those if sent to `do`. For other actions use the returned ID, the original
context and the exact target when supplied. Closing a tab without its target
is refused. A grouping change returns sidebar rows. A tab change returns
panes and the stale flag. Showing a menu never starts a program.

### Two terminal attachments in a desk window

On a local thread, a desk `terminal` start request may include `second: true` for the second tool pane when New layout is enabled. Omitting it keeps the original attachment slot. Use a fresh attachment ID for each start. Writes, resizes and closes use that ID, with an independent sequence per attachment. Replacing one attachment leaves the other connected. Changing the thread or checkout detaches both clients. The underlying terminal tabs keep running.

### Conversation pages and live changes (New layout)

Send a story command to read the latest page. The browser call is `story` with the same fields except `op`. The following example uses the local RPC transport.

```json
{"jsonrpc":"2.0","id":1,"method":"call","params":{"op":"story","of":{"kind":"thread","agent":"claude","id":"example","cwd":"/work/shop"},"limit":60}}
{"jsonrpc":"2.0","id":2,"method":"watch_story","params":{"of":{"kind":"thread","agent":"claude","id":"example","cwd":"/work/shop"},"limit":60}}
{"jsonrpc":"2.0","id":3,"method":"unwatch_story","params":{}}
```

For a step use `{"kind":"step","run":"run-id","step":"fix","attempt":1}` as `of`. The attempt starts at one. It must have a recorded conversation. A page contains `items` in order and `more`. To read earlier items, pass the oldest item's ID as `before` in the next story command. The cursor is exclusive. Scope IDs to the selected source. Treat timestamps as Unix seconds.

A watch returns the latest page and its source, then sends `story` notifications. Merge changed items by ID and use `order` for the current watched window, including removals. Keep older pages separate. A changing reply replaces the prior item under the same ID. On `story_unavailable`, show the message and start a new watch when the source is available. A connection can watch one story and one raw `watch_thread` independently. Reconnect by starting a fresh watch.

A page and watch also carry `usage`, either null or the highest known `{name, used_percent}` for the thread's agent, account and model. Reading it uses the local usage cache and skips expired windows. It never contacts the provider.

### Starting and writing (New layout)

Connect the desk and wait for its home event. Use a fresh client key per press, 8–64 ASCII letters, digits or hyphens. Keep it through reconnects. For a browser request, pass the key on the request and in the parameters. The local commands below return desk replies with an inner `result` or `error`. Read `code` before deciding whether to retry.

```json
{"op":"places","project":"/work/shop"}
{"op":"begin","key":"start-1234","project":"/work/shop","place":"own","agent":"claude","model":"","text":"Check the empty search","pictures":[]}
```

Places lists a name, explanation and optional blocking reason for each choice. Use `"own"` for a fresh worktree, `"folder"` for the project itself or `{"worktree":"search"}` for an existing checkout. A successful Begin returns a thread to open and remembers the project's last place, agent and model. A warning about saving that preference does not mean the send failed. A definite startup failure rolls back its new checkout and branch if still clean. Changes, including ignored files, are preserved. On uncertain delivery, inspect the thread before taking any further action. The older `start` call retains its original retry behavior.

### Comments waiting for a message

Use `checkout_diff` with `checkout` to read a whole Changes tab, also before opening a thread. A folder without Git returns `git: false`. Each file includes its rows, zero-based half-open fold ranges, and `folded` for an initially closed file. If `cut` is true, some content was omitted. Use `resolve_finding` with `checkout` and `id` to apply the review resolve action to an open finding and read the updated list.

Use `findings` with `checkout` to read the current review. Resolve through the existing review action. With New layout on, workspace `edits` includes the open finding count per file.

Use `remarks` with the full thread key to read waiting comments. Send `remark` with the same thread and one action. Each reply lists the comments in file and line order. For example, send the following to add a comment.

```json
{"op":"remark","thread":{"agent":"claude","id":"c1","cwd":"/projects/shop"},"action":{"op":"add","key":"press-7","file":"src/search.js","line":4,"text":"Keep the capital letters?"}}
```

Use a fresh key for each add and reuse it on retry. The backend captures the original line in `was` and checks `outdated` whenever you read. Use `edit` with `id` and `text`, `remove` with `id`, or `clear`. Use `fix` with a `finding` ID to copy an open finding into the list. This leaves the review open.

Pass the selected IDs in the `remarks` array on `say`. Acceptance removes just those IDs. Failure or a workflow preview keeps them waiting. Retry the identical request with the same key. Use a new key if you change the message or target.

For Say, open the thread on the desk and wait for the matching state event. Use the full thread key including checkout. Upload pictures first on that thread (on `new` for Begin), at most 20 MB each. Send the returned IDs. A comment or picture is enough even without words.

```json
{"op":"say","key":"message-1234","thread":{"agent":"claude","id":"example","cwd":"/work/shop"},"how":"now","text":"","comments":[{"file":"search.js","line":4,"was":"return matches(query)","text":"Handle spaces too"}],"pictures":[]}
```

Use `now` for immediate delivery. Use `steer` or `after_turn` with the live state event's `target` for steering or queuing. A queued result includes its `id`. A message contains words, optional `about` and comments, then pictures. Existing draft, retry, model switch and confirmation fields retain their desk semantics. A slash command naming an app returns `before` with the proposed app, project, words, title and steps. Display it for confirmation. It has neither started a run nor messaged the agent.

For an installed app step use `how: "now"` with `step: {app, record, target}`. Use the run's thread ID in the thread key and copy `{thread, run, step, attempt, revision}` into the target. The app checks the active attempt and revision before accepting the instruction. A stale target is refused.

For Canvas and Chat, use the `workspace.mode` action. Its target is the other mode. Send the target unchanged with `do`. On success, apply that mode to all visible threads without replacing the composer. Refresh actions on a stale target. Both clients read the same saved layout on reconnect.

After Begin returns a thread that appears in the same checkout's sidebar, send `pane_action` with `{"action":"began","id":"draft-tab-id","thread":{"agent":"claude","id":"example","cwd":"/work/shop"}}`. This replaces only the submitted Begin tab, even if another tab has focus. A repeat never duplicates the thread. For a different checkout close the draft in the original checkout and open the returned conversation in its own checkout.

### Approvals on configured machines

In New layout, use `{"op":"desk","action":{"op":"connect","remote":true}}` to include configured machines. Omit `remote` for a local connection. The browser already connects to these machines. Open the exact thread address from the home event, including its `@machine/` prefix. Use that address for the answer. Display the machine, directory, agent, full operation and options from the same live state.

The owning Mallee instance rechecks the target and pending request. A disconnected or stale card must be reopened. If delivery is uncertain, wait for the new state before offering another choice. Never replay an approval against a different host or a second question. This route only permits an answer, with no general permission to send commands or start agents on the other machine.

Use `state.asks` for requests including commands, edits, access grants, folder trust and questions. Show the scope of each choice. For a clipped file edit with a complete `change`, show its full path and contents before offering `once`. Return the entire unchanged question including `change`. For other incomplete permissions offer only `deny` when supplied. Plan approval requires its reviewed version. Codex startup hooks use their own local review flow. See [the two-host test](../tests/remote_approval.py).

When Claude delays the transcript, a new managed Claude session in New layout can also identify a visible edit or a single question from its permission hook. The server matches the session, working directory, request and tool-specific details. The observer never answers. Custom launch settings or missing hooks can leave only the terminal able to approve.

Codex can send a single-choice async question in the final message of a completed turn. Both the completed item event and the turn summary can carry that message. Answer through `answer` using a listed choice. The server sends the label as the next user turn and waits for Codex to acknowledge it. Follow the updated state for the reply. Blocking input requests use their own provider RPC and may offer write-in fields.

### Claude folder trust

A managed local Claude session can ask for trust before it has a transcript. Connect the desk, wait for `home`, open the returned thread with `desk.request` method `open`, and read `desk.next` until the matching `state` has `asks`. Show the exact folder, warning and options. Require a complete question with a request ID and an explicit choice and confirmation.

Send a desk request with method `answer`, a fresh action key and parameters `{thread, target: state.target, question: state.asks, n: [choice]}`. Copy the full question unchanged. Choices start at 1 in display order. Never hardcode the trust option. For `changed`, show the current question again and discard the old choice. For `unsupported`, direct the user to the agent terminal.

A successful answer confirms the selection only. Follow the live thread as its permanent ID appears. Keep the draft until delivery is confirmed and avoid automatically resending it. See [the standalone client test](../tests/claude_folder.py) with `TEST_API=1`.

### New tab and editor position

With New layout enabled, list offers for a registered checkout. Supply the current ThreadKey to include linked runs, documents and edited files. Omit it for a folder without conversations.

```json
{"version":1,"id":10,"command":{"op":"offers","checkout":"/work/shop","side":"right","words":"dev"}}
{"version":1,"id":11,"command":{"op":"open_offer","checkout":"/work/shop","opens":{"kind":"run","argv":["npm","run","dev"]}}}
{"version":1,"id":12,"command":{"op":"editor","checkout":"/work/shop","tab":"TAB_ID"}}
```

Draw each row's group, icon, name and note. Use `side:"left"` for the list with agents first. Only after selection, pass the row's `opens` value unchanged to `open_offer`. The returned tab can be opened with `pane_action`. An agent gives a draft with the chosen provider. A terminal has an empty argument vector. Scripts and editors use separate arguments. Never turn a script name into a shell command. A `shell` offer is a command the person typed, passed as one argument to their interactive shell in this checkout. An interactive prompt follows it.

A right-side offer with `kind:"remote"` names a configured SSH machine and a tool (`shell`, `editor` or `workspace`). Return the route stamp unchanged. The backend checks the mapping and shared Git history. The peer needs a matching Mallee installation with New layout enabled. Its editor comes from its own VISUAL or EDITOR setting. The workspace runs the peer's terminal UI in the tab.

Display the terminal's optional `machine` even after disconnect. Input is sent only to that terminal. Closing the local SSH tab leaves the peer process running. To stop a process, exit it on the peer. Restarting a disconnected tab reattaches to the same peer session if it still exists. A changed mapping requires a fresh selection.

The browser methods have the same names and fields. Use one press key for `open_offer`, including retries. A native client should avoid resubmitting an uncertain start and check the workspace first. The `editor` result is null unless a Mallee-launched Neovim can report its buffer over its private socket. Otherwise the fields are `file`, `line` (one-based) and `unsaved`. The checkout defaults to the native client's root.

### Focus

Read the four ordered choices from the `choices` field of the `pane.focus` or `workspace.focus` action. Each has a stable `mode`, a display `name` and a `note`. Keep the selected mode in this window only. Switching back to Everything preserves terminal sessions.

For Review, request `offers` with `side:"review"` and empty `words`. Each row represents a changed file still present in the checkout. Pass its `opens` unchanged to `open_offer` to start nvim with a read-only comparison against HEAD. Use the `editor` reply to populate the message's `about` line. Never derive a line number from the terminal screen.

New layout includes the optional `origin_thread` in browser `factory_runs` results. Match all three fields of the thread key before showing a run's question beside a conversation. Submit only a listed option and the exact question key via `factory_answer` after an explicit Send answer press. Keep the reason separate from the conversation draft.

### Notes and designs in New layout

`documents` takes `checkout` and an optional `thread` (a ThreadKey in that checkout). It returns summaries with kind, name, title, version, author (`by`), time (`at`) and `here`. Documents linked to this thread come first. Unlinked documents remain available. A plain folder keeps its own history.

For a local API connection opened in that folder use `note` and `design` with an `action`. Both accept `{"op":"revert","slug":"search","version":1,"base":3}` to copy revision 1 forward while revision 3 is current. A stale base fails. Read again and let the writer decide which content to keep.

The web desk also requires `checkout` on these calls. It returns the selected revision with history on read. A design preview requested with `preview: true` gets a separate one-use address per frame, valid for 60 seconds. Load each in a same-origin iframe sandboxed with only `allow-same-origin`. Request fresh addresses for a new view. The address does not grant access to other versions or to the API.

### Reading an app run with New layout

The client command and the browser method are both called `graph`. The browser sends just the parameters after removing `op`. Each request below reads state. Opening a graph does not start, resume or approve anything.

```json
{"op":"graph","of":{"draft":{"app":"repair","factory":"work"}}}
{"op":"graph","of":{"before":{"app":"repair","factory":"work","project":"/path/to/project","record":"a","words":"Fix"}}}
{"op":"graph","of":{"run":"app-0123456789abcdef"}}
```

- `draft` reads the current shared draft and checks its app ID. Supply `factory` when the manifest has several workflows.
- `before` accepts a registered project or checkout. An installed app can use an existing record by ID. With a record, leave `words` empty or pass its title. Without a record the card describes a new task. A repository workflow uses its workflow ID as `app`. Check `gaps` before offering Start.
- `run` reads the saved definition and attempts. Draw each group in `rows` together. Use each step's `id` for selection and its `can` list for controls. The attempt's `thread` is a ThreadKey only when a conversation exists. A retry adds history to the same step. `back` describes the return paths.
- `waits` is null or a question. Keep its `key` and `seen` together. A selection is local until the person sends the answer. `ends` is the saved outcome when the run is over.
- When New layout is enabled, subscribing to `workflows` also supplies `graph_revisions`, a map of run ID to revision. Replace that map on receipt. Reread open runs whose revision changed. After a stream reset, the installed-app list and the revision map are both present.

Start only after confirmation. Send the same `of` as the card, its `revision`, a fresh `request` and optionally the conversation in that checkout as `origin_thread`. The browser also requires its outer action key. The result is a graph. A changed card requires another preview. Installed apps use the existing Start action and deduplicate by request ID. Omitting `record` creates a task with the full text in its goal in the same transaction. A repository workflow accepts `branch` and `choice` on the card and checks its preview again at Start. Reconcile an uncertain repository start from the run list before retrying.

```json
{"op":"graph_start","of":{"before":{"app":"repair","project":"/path/to/project","words":"Fix empty search"}},"revision":"<card revision>","request":"repair-001"}
```

Use `graph_answer` only on the separate Send answer action. Send `run`, the displayed question's `key` and `seen`, the choice ID as `pick`, and `reason` when required. For the browser, the outer request also needs a unique action key. The nested question key belongs to the question and is distinct from that outer request key. The reply is the updated graph.

A mismatched change returns “The change is newer than this question. Look again.” An old attempt or an already answered question is also refused. Read the graph again and show its current `waits` or the decision in `answers`. Each answer records its source when known. Never replay an old choice on a new question.

For new installed graphs with New layout enabled, independent agent steps run concurrently. Pausing, continuing, restarting or messaging one step keeps its siblings running. Always use the latest graph revision, even when a different step finished.

For an individual step send `graph_control` with the run ID, displayed revision and the exact step and attempt. Offer only actions in `can`. A step's `stop` pauses it. Use `go_on` to continue, `start_over` for a fresh attempt, or `{"message":{"text":"Check spaces too"}}` for an agent. If the target changed, refresh and ask before sending again. A confirmed whole-run stop uses `{"op":"stop_run"}` as the action instead. The response is the new graph.

```json
{"op":"graph_control","run":"app-0123456789abcdef","revision":"3","action":{"op":"step","step":"review","attempt":1,"command":"stop"}}
```

Read one attempt with `story` and `of: {"kind":"step","run":"app-0123456789abcdef","step":"fix","attempt":1}`. Installed agent steps can show their task, targeted messages, live text and saved output without a provider transcript. Refresh while working. Historical runs without an output index may only have the saved result line. A live terminal is available only when the backend advertises it.

### Reviewing an app draft in New layout

Read `draft` (`app_draft` on the web). `problems` lists step, field and words for each issue. An empty step identifies the source as a whole. Use the current revision for each `edit` (`app_edit` on the web). Opening another app saves the current work and its undo history. Reopening it returns a fresh revision. On conflict, reload before sending any more edits.

To import a local app, send `{"op":"import","source":"…"}` as the edit. Read only the selected mallee.toml as UTF-8, up to 1 MiB. Import validates a new draft and rejects duplicate IDs. It never installs or runs the app.

Send `{"op":"installing","revision":3}` before offering Install. Both transports return added, removed, changed and reordered step titles, may_run, may_use, new_permissions and a count of running jobs. This starts nothing. To confirm, send `{"op":"edit","revision":3,"edit":{"op":"install"}}` with the same revision. An invalid draft or a changed revision prevents installation.

Use `edit` with a factory ID and one of these operations. The first addition in a blank app makes the factory and links its page.

- `{"op":"add_step","factory":"work","kind":"agent","at":"end"}`
- `{"op":"move_step","factory":"work","step":"worker-2","at":{"beside":"worker-3"}}`
- `{"op":"set_step","factory":"work","step":"worker-1","field":"name","value":"Plan"}`
- `{"op":"remove_step","factory":"work","step":"worker-2"}`

A position can also be `{"before":"id"}` or `{"after":"id"}`. Set name, owner, text or back. Use assign for agents. A decision is kind `decision`. Show notes about removed references. Read graph with `of: {draft: {app, factory}}` to draw the rows.

Send `suggest` with revision and words to get id, words, edits, rows and back. Only the current process holds the last 16 suggestions. Discard by leaving it unapplied. Send `apply` with that id to save one edit and receive the updated draft. Both calls are also available under those names on the web. Applying never installs. Ask again if the draft changed.

For a command step, add kind `command`, then set its `text` to a program and arguments. Until the command is filled in, the draft has a problem and cannot install. `installing.may_run` lists the command lines. Show them and the selected checkout from the start card before calling `graph_start` with the matching revision. The older record start action cannot run commands. Simulation and installation never launch them.

### Inbox and tasks in New layout

`{"op":"inbox"}` lists outstanding questions across registered projects, oldest first. Use the opaque id to identify an entry. A run decision uses its AskKey. Open the step by run and step when present, otherwise open the thread. Answer there using the current question, then read the list again. The title may contain private text. Keep it inside Mallee.

`{"op":"tasks","checkout":"/path/to/project"}` returns ordered board rows with group, thread and run. Send `{"op":"task","checkout":"/path/to/project","action":{"op":"add_task","what":"Check the result"}}` to add one. The other actions are `take_task` with n and a current pane target, `done` with n and result, and `reopen_task` with n. Read tasks after a change. The same action names work under workspace for the current checkout. Web methods inbox, tasks and task use the same fields without the outer op. Use a fresh key per task change.

### Usage in New layout

Read `{"op":"usage","days":7,"by":["agent"]}` for the available count while the local index updates. Group by agent, project, model, day or thread. The totals use the CLI's prices. `used` takes a ThreadKey in thread and returns that conversation's input (including cached tokens) and output. Unknown counts are null.

`{"op":"limits","agent":"grok","ask":false}` reads saved limits. Only after a person presses Ask, send ask true for agy, grok or opencode. It runs only the selected provider. The browser requires a live session and a key per limits request. A missing percentage is unknown. The agent remains available.

### Persistent popups in New layout

`popups` takes checkout and returns the name, hint, origin (from), trusted flag and open tab ID for each popup. Send `popup` with checkout, name and agent. A reply of kind confirm includes question and sha256. Cancel sends nothing. Only after user confirmation, repeat the request with that exact sha256 as trust and a new request key. Changed bytes return another confirmation.

A reply of kind terminal contains a tab. Attach to its ID as for a normal terminal. Detaching leaves the process running. Opening the same name returns it again. Only one popup can run per checkout and it is omitted from the ordinary terminal list. Closing the popup ends the session. A browser must use a live local stream and a separate action key for each press.

### News and focus in New layout

Send `{"op":"looks","thread":"<id>"}` on focus and when the visible conversation changes. Use the ID from the thread tab, or the run ID for a run or a step. An empty string means a focused page without a thread. Omit thread on blur. A late blur never steals focus. Keep one API session per window.

Subscribe to `notifications` for live changes. Its `notifications` update still lists pending prompts. A `news` update contains new events only, never a reset or reconnect backlog. Each event carries id, what (asks, failed or done), who, title, project, opens (a tab) and at (Unix seconds). Use id for deduplication. Open the tab to read the current prompt before answering. The first observation is quiet. For a request/reply session or browser stream, call `news` periodically on the same session instead. The first call establishes the baseline.

Only the last active window gets the event. A displayed thread, a muted thread or a helper finishing stays quiet. A helper asking still counts. A run question has the Inbox ID and opens its step. Keep title inside Mallee. For an outside notification use only who and the event kind, and only if notices.out is on.

With New layout on, usage includes the askable provider names and a reason for each missing limit, even before the first count. Render Ask only for those names.

### Settings, machines and Find

Use `{"op":"settings","words":"sidebar"}` for matching rows, or omit words for all five pages. Present the label of each choice but send its value as a string, for example `{"op":"set","id":"canvas.tools","value":"expanded"}`. Each edit uses the latest file under a writer lock. `undo_setting` restores the previous file only while the saved version still matches. Each reply carries pages, problem and can_undo. Keep displaying the last working values when problem is set. Read again when settings_revision changes on the workspace topic.

A workspace lists machines with name, answers, since (Unix seconds when the machine stopped answering), projects and thread keys. The first machine is local. While a probe is pending a new machine has no since time. Keep cached rows readable when it goes away. The workspace remote_worktrees action returns the current snapshot without waiting for SSH in New layout.

Send `find` with words, place (the same context as actions) and limit. Each row opens a tab or names an action. Show blocked instead of running a disabled action. While pending is true, repeat the same request on the same connection for additional rows. The previous rows stay in order. A different search replaces this one. Start with an empty string for the current context.

A rejected command may include kind (offline, signed_out, gone, limit, conflict, not_allowed, full or broken) and undo, a sentence describing a confirmed outcome. Missing undo does not guarantee a write was rolled back. Keep unsent text and check the state before retrying.
