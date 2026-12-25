# Local apps

From a checkout, try the two-page Notebook.

```sh
mallee apps inspect examples/apps/notebook
mallee apps install examples/apps/notebook --grant
mallee apps list
```

Open Apps in the sidebar. In the terminal, use left and right to switch apps and Tab to switch pages. The browser address for Reports is /apps/notebook/reports.

An app folder contains a regular mallee.toml. Version 1 uses lowercase letters, digits, underscores and hyphens in IDs. The entry names a page. Inspect the permissions before granting them. Installation snapshots the definition without running it. Changes take effect with `mallee apps update <folder> --grant`. A missing folder does not break the installed snapshot.

`mallee apps remove notebook` hides the app. The registry and private state live in apps.sqlite under the Mallee configuration directory. Reinstall from the original path to reconnect. Give a copy its own ID and folder for a fresh installation. Share only the definition.

## Record workflows

The public Rust SDK lives in `mallee::apps`. Open a Registry and call read(app) for a Snapshot, or act(app, Action) for a mutation returning the updated snapshot. Each record has an id, title, named text fields, version and independent runs. A run keeps its own input, factory, events, artifact revisions and decisions. The host resolves the installed app and permissions on every call. Only the host Inbox can answer a question.

Try this without a repository. The following commands use jq to carry the preview stamp and run ID between calls.

```sh
mallee apps install examples/apps/brief --grant
mallee apps act brief '{"op":"create","id":"topic","title":"Launch","fields":{"notes":"The team met Monday."}}'
stamp=$(mallee apps preview brief topic summarize | jq -r .stamp)
run=$(mallee apps act brief "{\"op\":\"start\",\"id\":\"topic\",\"factory\":\"summarize\",\"request\":\"first\",\"stamp\":\"$stamp\"}" | jq -r '.records[0].runs[0].run.id')
mallee apps act brief "{\"op\":\"submit\",\"id\":\"topic\",\"run\":\"$run\",\"revision\":1,\"output\":\"The team met Monday. Source: minutes\"}"
mallee apps read brief
```

Open Inbox to approve, send back with a reason or stop. Use `mallee apps events brief` to follow snapshots. Reconnect by reading the latest snapshot and following revisions. Reuse a start request ID only when retrying that exact start. Refresh a rejected preview, record version or worker revision before deciding whether to retry. Update takes the full record fields, title, id and current version. Stop takes the record id and run ID.

A compose step produces a text artifact using {title}, {source}, {previous} and {feedback}. A require step checks for literal text in the latest artifact and can return to a previous step at most twice automatically. A worker step persists a pending task for an external worker to read and submit by revision. It never runs a shell command from the manifest. A review step pauses for a person. Immediate steps commit together, so closing the client between requests leaves no partial work. A worker can continue independently of the page. The SDK does not automatically launch a model for a role name.

## Running an agent

Use a signed-in Claude Code CLI with support for safe mode. To have Claude design an app, open Apps → Build an app and run this from another terminal on the same host.

```sh
mallee apps design 'Create a reading desk with a Claude summarizer and a human review step.'
```

This sends the current draft source and request to Claude. Mallee validates the returned TOML and saves it only if the draft revision still matches. Inspect the updated preview before installing. Undo restores the previous source.

Choose an agent for each worker step in the browser builder, or press **a** in the terminal builder, select a step with ↑/↓ and press **1** Claude, **2** Codex, **3** Pi or **4** External. The role and instructions stay the same. Checks and human approvals stay fixed. Review the permissions and install the draft to apply changes to new runs. Existing runs keep their assignments. If an old run needs a permission you removed, restore it before resuming.

In TOML use `claude`, `codex` or `pi` as the action and include each chosen provider in permissions alongside `records` and `factories`. Each provider needs its signed-in CLI on the host. Use `worker` for external submissions.

```toml
{ id = "draft", title = "Draft copy", owner = "Writer", action = "claude", text = "Draft an invitation using only the supplied facts." }
```

Each automatic agent step runs a fresh CLI turn in a temporary directory. Starting a run authorizes sending the step instructions, record title and fields, previous artifact, recent events and latest reviewer feedback to the agent assigned to that step. Calls and revisions consume your account allowance. Installation and simulation make no calls. Use the repository factory for tasks requiring a checkout or test commands.

### Following a workflow

The graph in the builder preview and on each run shows the steps in execution order. Return arrows point to the step that gets another attempt. In Gatherly a failed prefix check returns to the editor within the retry budget. Sending the announcement back from review returns to the writer with your feedback. Each run keeps its own definition.

Click a node in the browser to read its instructions. On narrow screens scroll the graph horizontally or drag its background. In the terminal open a record and use `[` and `]` to inspect steps in its latest run. Press Esc to close the instructions. A check mark means passed, a triangle marks the current step and a diamond marks a decision. The terminal draws up to four return paths and labels every return with its destination number.

During a Claude or Codex step, open the same record in Apps in either client. The live draft shows assistant text as it arrives, grouping partial tokens into words and catching up on bursts. Codex uses an ephemeral read-only app-server turn over stdio. Claude uses streaming JSON with partial messages. Only a successful final response becomes a version or goes to the next step. Stop clears the preview. A crashed driver can leave an unlocked preview file in the local Mallee config directory, which clients ignore.

The host saves the run before launching a background process. Results advance the run only while the step revision and permissions still match. Stop cancels the active turn. On failure or interruption, inspect `mallee apps read APP` and use `mallee apps resume APP RUN` to retry the current step. A second driver cannot run the same revision concurrently. A retry after a process crash can repeat a provider call. Each turn times out after five minutes.

## Shared pages

Declare a page once in mallee.toml or construct the corresponding typed `mallee::apps::Page`. The host builds a View from the installed manifest and the current Snapshot. The two native renderers keep their own search text, selected record ID and unsaved form.

```toml
[[pages]]
id = "topics"
title = "Topics"
text = "Select a topic to prepare a brief."
fields = ["notes"]
actions = ["summarize"]
layout = "board"
```

Fields bind form inputs to record fields. Actions name factories declared in this app. The default list includes record details, run history and artifacts. A board groups by status in the browser and stays a list in the terminal. Timeline hides artifacts and evidence hides the event list. All pages use the same underlying records.

In the terminal use / to filter, arrows to select, Enter to open, n to add, e to edit, Tab to move between fields, Enter to save and Esc to cancel. A numbered action opens a preview. Enter confirms it. Use i for Inbox and s to stop the newest active run. The browser offers these actions as buttons. The two views refresh every two seconds. Wide terminals show records beside their details. Press v in a record to compare previous outputs and see the activity log. In the browser, expand Previous versions or Activity log. The workflow shows the current step and the number of attempts. Outputs saved before author tracking keep their version numbers without an author label.

## Build with an agent

Open Apps and press b, or open /build in the browser. Both use one host-local draft. Choose a blank definition, the Briefs starter, or an installed app. In the terminal, 1 and 2 load the templates and e opens the app selected before entering the builder. Press F2 for the conversation, type the change and press Enter to send it to the current agent. Ctrl+U clears the builder message. F2 returns to the interactive sample. Press w for the browser editor.

In the browser choose a thread under Build with an agent. Select a page, add its context to the message, then describe your change. The selected agent must have access to the same host and CLI. Agent edits use the same revision check as the source editor.

```sh
mallee apps draft
mallee apps save 3 < edited.toml
```

Use the revision returned by draft in place of 3. The save response includes validation errors. Invalid source stays editable alongside the last valid preview. Undo switches to the previous edit. Save before switching pages or leaving the browser editor. The builder never writes over the source folder.

Use p or f to simulate success or failure with sample inputs. In a narrow terminal F2 switches between the conversation and preview. In the browser, type into the sample fields and simulate to see those values in the output. Saving source resets sample inputs. Synthetic worker responses and approvals exist only in memory. Literal checks still evaluate the sample output. A failed check can exhaust its retry budget and show a pending decision. Real runs happen in the installed app after a separate preview.

Review permissions before installing. In the terminal press Shift+I then Enter. Change the ID and name to install a separate copy with fresh records. Export its current source with `mallee apps export <id>`. Export includes no private records or worker output.

## Engineering and Research

Install either folder from examples/apps after reviewing its manifest.

```sh
mallee apps install examples/apps/engineering --grant
mallee apps install examples/apps/research --grant
```

### Engineering

Create an issue such as “Disconnect loses the last message”. Fill in reproduction and expected behavior. Preview Repair, confirm, and review the plan in Inbox. A builder and a reviewer can submit artifacts using the worker protocol above. Try submitting “Tests: failed” before a successful report. The failure returns to the builder. After two automatic returns the Inbox asks for a decision. The three pages show the same records, timeline and evidence.

A report containing “Tests: passed” satisfies the example’s text check only. It is not proof that Mallee ran a test. To see commands, exit statuses, commits and review findings from an actual checkout, use an existing repository factory. Preview and start the project's reviewed bug_fix workflow with the usual confirmation stamp. From that repository, link the run to the app record.

```sh
mallee apps read engineering
mallee factory show
mallee apps attach engineering <record-id> <run-id>
mallee apps view engineering
```

This is a host operation. A manifest cannot pick a checkout. The link follows the repository run from then on and stays in local app data. In the TUI a opens the latest available agent, t its live terminal, and d the named review when available. In the browser, follow the agent and Diff links for recorded conversations. Repository decisions stay with the repository's Inbox. No automatic push, merge or PR.

### Research

No checkout is needed. Create “When did the trial begin?” with “Source A, minutes, 7 May. The pilot opened 5 May.” as the document. Collect sources and review them. On the same topic, start Draft report and submit “The pilot opened 5 May. Source: minutes”. Send it back asking for a date in the citation. Submit the revision with the new run revision number. Approve it and open Report history to compare both versions.

### Remix

In the builder, open either starter. Change its ID, name, a step's instructions and add a page to the pages array. Save, simulate and install. The new ID gets its own empty records. Inspect and export the source with the CLI to move it to another host.

The browser tests in tests/web_apps.py use the same CLI as an external worker, a private tmux session for the TUI and Chromium for decisions. The engineering_app_follows_a_real_local_repair test in tests/factory.rs exercises a real temporary repository with scripted agents.

### Gatherly

Mallee generated this standalone community announcement app with `mallee apps design`. The checked-in definition can be installed directly.

```sh
mallee apps inspect examples/apps/gatherly
mallee apps install examples/apps/gatherly --grant
```

Open Apps → Gatherly. Create “Seed Swap” with “May 17 at Fern Hall” in facts and “Gardeners” in audience. Preview Announce, then start. A writer and an editor make separate Claude calls. The check looks for the literal text “Event:” anywhere in the copy. Read the actual result in Inbox. Send it back asking for “Join us” and inspect both versions in Copy history. Approval keeps the result locally. Nothing is published.

The cross-client test uses a deterministic provider by default. It starts one event in the TUI and handles revision and approval in Chromium, then starts another event in Chromium and approves it in the TUI. With Python Playwright, Chromium and tmux available, run from the checkout.

```sh
env -u TMUX -u TMUX_PANE TMUX_TMPDIR="$(mktemp -d)" python3 -B tests/web_gatherly.py target/debug/mallee --browser=chromium
```

The pairing scene changes the editor in the terminal and then in Chromium, runs Lantern Walk and stops at human review. To exercise the signed-in Claude writer and Codex editor, set `MALLEE_LIVE_PAIRING=1` in the command above and append `pairing` after `--browser=chromium`. To exercise the Claude-only scene live, add `MALLEE_LIVE_CLAUDE=1` after the TMUX_TMPDIR assignment. This uses real model calls with synthetic event data. The test uses temporary app storage and private tmux sockets.

### Drafts in New layout

Use Add from a folder to copy an app’s mallee.toml into a draft. Only the manifest is copied. The original folder stays untouched. Review commands, agents and new permissions before choosing Install.

Opening another app saves your draft, including invalid text. Open the app again to continue. Undo restores the exact earlier text for up to 50 edits. Installing clears undo for that draft. Review the permissions and providers in the installation preview. Installation never starts a run. Existing jobs keep their own definition.

Graph edits keep the existing TOML text outside the fields being changed. Moving a step beside another gives it the same dependencies and makes later steps wait for both. The entry step must run alone. A suggestion sends the draft and your request to a single Claude turn with tools disabled. Only a list of step edits can be previewed. Apply saves them as a single undoable change.

Command steps require version 2 and the `commands` permission. They run with your local account's access to the selected project and machine. Review the program, arguments and project before starting. A command may change files or contact external services. Quoting groups literal arguments. Mallee does not expand shell variables or insert record fields, previous output or agent text into the command. Exit zero passes. Other exits follow the configured return or ask you. Commands time out after 60 seconds. Trying a draft simulates both success and failure without starting a program.
