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

In the terminal use / to filter, arrows to select, Enter to open, n to add, e to edit, Tab to move between fields, Enter to save and Esc to cancel. A numbered action opens a preview. Enter confirms it. Use i for Inbox and s to stop the newest active run. The browser offers these actions as buttons. The two views refresh every two seconds.
