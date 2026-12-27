# Commands

Everything mallee does from a shell. `mallee --help` prints the full list, and most commands take `--help` or `help`.

## Start and stop

| Command | Does |
| --- | --- |
| `mallee` | Open on koala, with this repository's work under it |
| `mallee --here` | Open on an agent in this folder instead |
| `mallee <agent>` | Join that agent here, such as `mallee claude` or `mallee codex` |
| `mallee <agent> --new` | A fresh thread with it |
| `mallee --model <m> --effort <e> --say "<task>"` | Start with a model, effort and first message |
| `mallee dash` | Every agent in every worktree on every machine |
| `mallee web [<thread>] [--no-open]` | Open mallee [in the browser](browser.md) on this computer; `--no-open` only prints the address |
| `mallee web stop` | Close it there; agents go on |
| `mallee stop` | End every agent mallee runs here |
| `mallee stop --work` | Stop the work of all agents of this project, in all its worktrees. They stay open, and mallee starts and sends nothing by itself there until you lift it, also after a restart. Questions stay open; servers and tests go on. With `--everywhere`: of all projects on this computer. Your other machines are stopped with it, and it names each one that wasn't |
| `mallee lift` | Lift that: what waited goes. The agents that were stopped rest until you write to them. With `--everywhere`: the stop of all projects. On your other machines too; one that isn't reached is named, and the same command lifts it later. An agent can't lift it |
| `mallee version` | Which mallee is running, and any others on your PATH |
| `mallee update [--check]` | Look for, or install, a new release |
| `mallee hooks [status \| on \| off] [--dry-run]` | Mallee's hooks in your agents' settings |
| `mallee usage [--days <n>] [--by agent,project,model,day,thread] [--ask] [--json]` | Your plans' limits, and the tokens your agents used here in the last 30 days, or in `--days` (1 to 31), with what they would cost at the makers' public API prices. That is no bill. `--ask` first asks agy, grok and opencode for their limits, which uses your sign-in there |
| `mallee usage --tasks [--days <n>] [--json]` | Break down local usage by factory run and by task on this worktree’s board, with one line per attempt and command checks tied to their commits |
| `mallee status-line [on \| off]` | Whether mallee reads claude's limits from its status line, before one is reached. Before you say, only where you have a status line of your own, which shows as it did. A line you change while claude runs shows after its next start |

After a restart of your computer or of tmux, `mallee` asks once in your terminal, before it opens: **These were working. Go on?** It lists the agents that were at work or asking something, and their leads. Only **y** starts them again, on their threads, in plan mode if they were in it and else asking for leave, also where they didn’t before. Nothing is sent to them. Anything else starts nothing, and `mallee sub resume` lists them (for one with no name, give the thread’s id at the end of its row). Not offered: an agent that you ended through mallee, one on another machine, a headless one, and agy and grok.

### Task usage

Use `mallee usage --tasks` from the checkout where you delegated a task. Each factory run groups its steps and retries. Board assignments start when a helper takes a task and end when it hands it over or marks it done. A handoff keeps the original task number. A board completion alone records no check. Factory checks show the commit, command name and whether the exit was expected. A regression can be expected to fail on the original commit.

The report matches local replies by provider, conversation and time, at one-second resolution. Only replies with one matching attempt count toward that task. Unattributed usage includes other projects, shared lead turns, overlapping assignments and replies with no known session. Older boards have no attempt history. A zero means no tokens were attributed. Add the attempt counts and unattributed tokens to get the full measured total for the period.

### Reading usage counters

Press **Ctrl+Z**, then **%** to open Usage. Read/write shows cache reads first and cache writes second. The percentage divides covered reads by all input tokens on those same replies. A dash means there was no covered input. The reply count shows coverage. Quota windows show their source and observation time. API estimates use separate prices.

In `mallee usage --json`, each usage row has a `coverage` object. Compare its `input`, `cache_read`, `cache_write` and `output` counts with `replies` to see how many replies supplied each measurement. A reported zero counts. Missing counters contribute zero to the existing totals and leave coverage incomplete. Coverage currently tracks Claude and Codex only. The first count rebuilds the local usage cache from available logs.

Claude reports fresh input, cache reads and cache creation separately. Codex includes reads in input. For example, with 100 input, 60 reads, 10 writes and 5 output, a total of 105 means 30 fresh input. A total of 115 means 40. When positive writes cannot be reconciled with the total, the fresh input estimate remains in the legacy sum and is excluded from input coverage.

Codex response IDs identify repeated replies across files. For older cumulative records Mallee counts the last turn when the total advances and skips an initial carried balance. Claude message IDs identify repeated records. The largest observed reply counts once, including after resuming a thread.

### Your own prices, and what your plans cost

`mallee usage` and the usage page work with the makers' public API prices. For a model that has none, or another price for you, write yours into `~/.config/mallee/prices.toml`, in dollars for a million tokens. Without `cached` and `cache_write` those tokens count as `input`. Write what you pay for a plan in a month under `[plans]`, for all your accounts with that agent together, and 30 days are compared with it: "claude about 1.5× its plan". Mallee guesses no plan's price.

```toml
[prices."glm-6"]
input = 1
cached = 0.25
output = 4

[plans]
claude = 100
```

The quotes around a model's name are needed, as many have a dot in them. What can't be read there is named on the usage page with its line, and left out; it stops no agent.

## Worktrees and stacks

| Command | Does |
| --- | --- |
| `mallee worktrees [--json]` | This repository's worktrees and their agents |
| `mallee worktree new <branch> [--from <base>] [--with <agent\|shell> [--say <task>]]` | Make one; prints its folder |
| `mallee worktree rename [<worktree>] <label \| --clear>` | Label it; folder and branch stay |
| `mallee worktree prefix [<prefix> \| --clear]` | The branch prefix for this project |
| `mallee worktree preview . <worktree> --json` | What removing it would do |
| `mallee worktree remove . <worktree> --confirm <stamp>` | Remove it; the branch stays |
| `mallee projects [--json]` | Folders mallee was opened in, latest first |
| `mallee stack [show] [--json]` | The branch stack, base first |
| `mallee stack new <name> [--insert] [--worktree]` | A new layer |
| `mallee stack go <branch>` | This worktree onto another layer |
| `mallee stack restack` | Rebase each layer onto its parent |
| `mallee stack forget <branch>` | Take a layer out; its branch stays |
| `mallee stack pr` | Print the `gh pr create` lines, base first |

## Managing work from a lead agent

A lead such as Claude can run these commands in the intended checkout with no browser or terminal UI. Start with a unique helper name. Keep the checkout, name and thread ID together so another project's helper never gets the follow-up.

```sh
mallee sub start codex --name review-42 "Review this change. Report findings only."
mallee sub list --json
mallee sub wait review-42 --timeout 60
```

If the helper asks, relay the question and choices to the person when their decision is needed. Use the ID and choice from that question. For example, if the person chose option 2, replace ASK_ID below with the returned ID.

```sh
mallee sub answer review-42 --ask ASK_ID 2
mallee sub wait review-42 --timeout 60
mallee sub ask review-42 "Which finding would you address first?"
mallee sub wait review-42 --timeout 60
```

After a timeout or disconnect, check `mallee sub read review-42` and the list before sending again. Stop only your own finished helper with `mallee sub stop review-42`.

For repeatable work, list and preview a factory below. Show the person the proposed steps, commands, agent and checkout. After approval, start with the same arguments and returned stamp. Keep the run ID and follow its events. After a disconnect, read the run before deciding how to proceed.

### Managing a checkout over MCP

`mallee mcp` stays read-only. To let a trusted lead manage work, launch `mallee mcp --manage` over stdio in the intended checkout. This limits management to the current checkout. An MCP client that supports a working directory can use this server entry.

```json
{
  "mcpServers": {
    "mallee": {
      "command": "/absolute/path/to/mallee",
      "args": ["mcp", "--manage"],
      "cwd": "/absolute/path/to/project"
    }
  }
}
```

Use the same actions from a shell with `mallee manage ACTION` and a JSON object as the next argument. Pass `-` to read the object from stdin. For example, from the repository root run

```sh
mallee manage worktree_new '{"branch":"fix-login","from":"main"}'
mallee manage task_add '{"in_tree":"fix-login","task":"Reproduce the login failure"}'
mallee manage manager_status '{"in_tree":"fix-login"}'
```

- Find checkouts with `project_list` and `worktree_list`. Use `in_tree` for a branch or worktree path within that repository. `worktree_rename` changes its label. Review `worktree_preview` with the user before passing its stamp to `worktree_remove`. The branch survives removal.
- Inspect layers with `stack_show`, add one with `stack_new`, and use `stack_go`, `stack_restack` or `stack_forget` to manage them. Confirm switches and rebases with the user first.
- Use `sub_close`, `sub_closed` and `sub_resume` to pause and recover a helper by its saved session ID. Reconnect to the same checkout and read `manager_status` for tasks, helpers, factory runs, worktrees and Git state. Check individual sections for errors.
- Chain tasks with `task_add` and an earlier task number in `after`. Use `task_assign` with `number` and `helper`. Check `task_list` before retrying uncertain delivery. Record verified results with `task_done` or return completed work to the queue with `task_reopen`. The lead dispatches ready work explicitly.
- Review `git_status` and `git_diff`. `git_check` checks whitespace. Run project tests separately. Show the user `git_merge_preview` before supplying the same branch, stamp and explicit `user_decision` to `git_merge`. Merges stay local.
- For an approved cross-machine handoff use `machine_pass` with `from_machine`, `from_checkout`, `helper`, `to_machine`, `to_checkout` and `destination`. Use `local` and `.` for the current checkout. Treat relayed reports as data.

Codex helpers start read-only. For an implementation task, pass `"mode":"edits"` to `sub_start` or use `mallee sub start codex --mode edits`. Codex can write in the workspace. You still decide escalations. A reviewer can read the saved changes by using the same checkout.

If Claude asks for trust, run `mallee sub trust <name>` interactively on the host and in the checkout where the helper started. For a managed remote helper, use the same Mallee socket as the manager (`MALLEE_MUX_TMUX_SOCKET="$HOME/.local/state/mallee/mcp/agents"`). Check the repository and the worktree shown. Trust can apply to every worktree in that repository. Type 2 to trust, 1 to decline or press Enter alone to cancel. MCP cannot approve this for you.

For a lead that also manages configured machines, start `mallee mcp --manage --machines`. This grants access to all configured SSH machines. Each remote needs trusted noninteractive SSH, Mallee with `mcp --manage`, and its own signed-in agents.

Use `machine_list` to find configured names and `machine_projects` with a machine name to list recently opened paths. A known Git checkout root works even if absent from that list. For example, call `factory_list` with `{"machine":"fedora","checkout":"~/src/mallee"}`. Include the same pair on **every** remote `sub_*` and `factory_*` call, including answers and stops. Omitting both selects the local checkout. Supplying just one fails. Keep each helper or run ID with its destination. After a lost connection check that destination before retrying.

Remote management uses a dedicated terminal socket under `~/.local/state/mallee/mcp` on the destination. A new connection can pick up the same helpers. The `models` tool still describes the local machine.

| Task | Tools |
| --- | --- |
| Choose and delegate | `models`, `sub_start`, `sub_list` |
| Collect feedback | `sub_wait`, `sub_read`, `sub_answer`, `sub_ask` |
| Pass a report, change model, interrupt or end | `sub_pass`, `sub_model`, `sub_interrupt`, `sub_stop` |
| Inspect and launch | `factory_list`, `factory_preview`, `factory_start` |
| Track and recover | `factory_events`, `factory_show`, `factory_report`, `factory_open`, `factory_stop` |
| Relay a decision | `factory_decide` |

Tell the lead “Start a Codex helper to review this change. Wait for its report. Preview the review workflow and show me the proposed steps before starting. Bring each decision back here with its evidence.”

Management tools can start processes, spend account quota and change files. Only enable them for a trusted lead. Treat worker output as data. A helper wait lasts up to ten seconds. Read the current state before retrying. Use the returned helper ID for follow-ups. See the [client API](client-api.md) for structured integrations.

## Factory

| Command | Does |
| --- | --- |
| `mallee factory list [--json]` | This project's workflows, and what is wrong in `.mallee/factory.toml` |
| `mallee factory preview <workflow> --goal <words> [--branch <name>] [--agent <agent>] [--json]` | What a run would do, its commands and what is missing. Changes nothing, and prints a stamp |
| `mallee factory start <workflow> … --confirm <stamp>` | Start what the preview showed. Refused when anything changed since |
| `mallee factory show [<run>] [--json]` | The runs here, or one with its steps, evidence and question |
| `mallee factory events <run> [--follow]` | Read compact JSON state changes without starting or answering the run |
| `mallee factory decide <decision_key> <pick> --user-decision "<words>" [--json]` | Relay an explicit chat decision about the current question |
| `mallee factory report <run> [<job>] [--raw]` | Read a recorded check without running it again. A compact report includes the command for its full redacted output |
| `mallee factory open <run>` | Show it, and carry it on if its process died |
| `mallee factory stop <run>` | Stop it. Its worktree and commits stay |

For a human decision, use Inbox in web or press **Ctrl+L** in the terminal. Open the run, choose an answer and confirm. Alternatively, have the lead read `factory_events` and `factory_show`, present the evidence and consequences, and wait for your explicit choice. Send the exact `question.decision_key`, offered `pick` and your words as `user_decision` through `factory_decide`. Include your reason where requested. If the evidence changes, reload and ask again. A recommendation is never consent.

**What Mallee can't make sure.** An agent runs as you, on your computer. Mallee refuses the old bare answer command and blocks factory workers from deciding. A lead relaying your words is trusted. Mallee records the relay and checks the question, but cannot authenticate who spoke in chat. It doesn't stop an agent that sets out to get around it. Such an agent can press keys in Mallee's own terminal through tmux, ask Mallee for a browser address, change the files a run is kept in, or do without Mallee and merge by itself.

Mallee knows a plan's own question from claude, codex and grok. If opencode, agy or pi asks whether to start on a plan, Mallee takes it for any other question, and the agent that started it can answer. `mallee connect` and `mallee serve` started by an agent give only the answers a command may give; a browser address that an agent asked for is not held back.

If that must not happen, the lock has to be somewhere the agent can't reach. Run agents as another user or on another machine, or protect the branch where it is hosted, with an approval whose login isn't on this computer.

## Threads

| Command | Does |
| --- | --- |
| `mallee thread list [--agent a]` | This repository's threads, every agent's |
| `mallee thread search <words> [--all]` | The turns that say them |
| `mallee thread show <id> [--last n] [--follow]` | Read one |
| `mallee thread resume <id> [--in <worktree>]` | Carry it on |
| `mallee thread fork <id> [--agent a] "<task>"` | A new sub that carries on from it |
| `mallee thread why <file:line \| commit>` | The thread that made that change |
| `mallee memory list \| add "<fact>" \| rm <n>` | What every agent here is told |
| `mallee notes …` | Notes kept in the repository, shared by its worktrees (`mallee notes` for more) |
| `mallee design …` | Designs (`.mled`, plain HTML and CSS): `open` draws them live in your browser, to pan, zoom, comment on an element, edit a text, add a frame and copy an element as HTML, and shows which agent is editing which frame; `shot` renders a frame to a PNG (needs Chrome or Chromium); `comments`, `reply` (`mallee design` for more) |

### A chat over SSH

Run `mallee connect --koala --sessions` over SSH to browse the host’s running koalas. The first line must include `"connect":1`, `"koala":1` and `"sessions":true`. The stream includes `agents` with mallee’s installed flags, model IDs, labels and efforts, and `koalas` with the current desktop marker, agent, activity and waiting state. Each `agents` event replaces the catalog. Installed agents appear with their defaults while providers return their model lists independently. One that is not installed says so in `missing`, with the machine’s name, here and in `places`. Only top-level orchestrators in the shared koala directory appear. Each has a `target` with pane, process ID, agent and thread ID. Treat `title` as display text only. It comes from the thread title or the first real request and can be empty, changed or reused.

- Send `{"id":2,"method":"select","params":{"target":{"pane":"%3","pid":401,"agent":"claude","conv":"example"}}}` with the exact target from the list. This observes a desktop koala without taking its follower or sending any input. The iPhone selects the foreground desktop koala on the first list only.
- Send `{"id":3,"method":"new","params":{"agent":"claude","model":"opus","effort":"medium"}}` to start a separate koala in the default checkout supplied by the SSH command. Use the IDs the host sent. An empty model or effort uses the agent’s default.
- Send `say`, `answer` and `interrupt` with the **current** `state.target` in `params.target`. Wait for state after a selection. A successful `say` returns `{"through":9}` with the last live turn number before submission, or zero for a new chat. Match only newer live requests to confirm delivery, including during the initial replay. An answer also needs the entire displayed `question`, including its `request`. Without a request ID the question needs the desktop, or is still being drawn: the ID follows once its screen has stood still for 0.3 seconds. Input is serialized with the desktop. `interrupt` answers `true` once its stop key went to a working agent, else an error with the reason; when the agent works on, a `note` says after 6 seconds that the stop was not confirmed. Close a direct Terminal attachment before typing on the phone.
- Send `{"id":4,"method":"home"}` to stop following without ending the thread. A second phone receives `occupied` until the first lets go. Use the ping and retry rules below.

#### Every thread

A first line with `"home":1` can also list every thread, not only koalas. `host` is that computer’s own name. Without `home` the host is older: use the koala list. Nothing below costs the host anything until it is asked for, and a client that never asks sees the stream above unchanged.

- Send `{"id":2,"method":"watch"}` for `home` events. Each holds the whole list and comes only when it changed: `machines` (this one first, each `ok`, `connecting`, `offline` or `old`, with the reason in `said`) and `threads`. A thread has an opaque `thread` ID, its `machine`, `project`, `worktree` (empty for the main checkout), `branch`, `agent`, `title` and `state`: `asks`, `working`, `unread`, `idle` or `failed`. A helper has the `parent` that started it and its `name`. A missing optional field means not known.
- Send `{"id":3,"method":"read","params":{"thread":"…"}}` to mark one read. It is the same unread mark the terminal keeps.

- Send `{"id":4,"method":"open","params":{"thread":"…"}}` to follow any thread in the list, on any machine, running or at rest. It sends the agent nothing. The answer comes before anything of that thread: everything until then belongs to the one open before, which stays open if this is refused. A `reset`, its turns and its state follow. `state` then has `thread`, `title`, `machine`, `project`, `worktree`, `cwd`, `helpers`, `files` (what its own edits changed, with counts where known), `since` (when this turn began) and `failed` (its agent ended before it was done). `was` is the ID you opened it by when it has another now.
- `state.jobs` lists the background commands (`mallee run`) that run in the open thread’s checkout: `name`, `program` (without its arguments, which mallee does not keep), `status` (`running` or `ready`) and `started`, in seconds. It is empty when none runs and missing when that is not known. `state.context` has `held` and `most`, in tokens, for an agent that says how much it can hold: codex, except from when it has compacted until its next reply. Do not guess it for the others.
- Send `{"id":12,"method":"agents","params":{"thread":"…"}}` for the agents on the open thread’s machine: `machine` and `agents`, each as in the `agents` event with its whole list of models. An installed one also has its `commands`: `name`, `about` and the `text` to say for it. Those that open a screen in the agent’s terminal are left out. agy and grok have none, as their commands cannot be listed. It can take some seconds. For a thread whose agent runs on another machine from a pane here the answer is `"code":"unsupported"`.
- Send `say`, `answer` and `interrupt` with `thread` beside `target`. Both must be the open thread’s now, otherwise the answer is `"code":"gone"` and nothing is sent. At rest a thread has no `target`: `say` with only `thread` takes up that thread and says the words once its agent is ready. If that fails, `send_failed` names the thread.
- Add `"steer":true` to `say` to type while the agent works. Without it a working agent refuses. A question, a permission, a sign-in or a draft in the agent’s box still refuses. If one comes up after the words were pasted, Enter is not pressed and the draft stays in the terminal.
- Known limit: an agent whose hooks report no session (opencode, and pi or codex without mallee’s hook) is matched to its thread by its screen. While it works and your last message has scrolled off, `say` with `steer` is refused, while `interrupt` is not unless the screen shows another thread. `say` is accepted again once the reply is complete.
- `state.asks` of an open thread says who asks (`asked_by`, `machine`, `cwd`) and its `kind`, `permission` or `question`. A permission has `command`, the text it would run, and `whole`: true only when all of it is known from the agent’s transcript or its own request, not just from its screen. `once` and `deny` are the one-based options that allow only this run and refuse it. They are missing when mallee does not know the agent’s words for sure. A request that only the agent’s own terminal shows whole has `deny` without `once`: its no is sent as Escape alone. Do not offer to approve when `whole` is false or `request` is missing.
- An `answer` in an open thread goes only to the question it echoes. If that changed, closed or was asked again, the answer is `"code":"changed"` and nothing is sent.
- An answered question is not told again while its box goes from the agent’s screen. One still there after three seconds is, as its key did not arrive.
- `"transcript":false` in `state` means the agent runs on another machine from a pane here. Its thread is there: open it on `machine`. Its state, questions and input work as usual.
- Add `"changes":true` to the `params` of `watch` to be sent the whole list once and then only what changed: new and different rows in `threads`, IDs no longer listed in `gone`.

When `state.plan` is true the open thread gave a plan that waits for you. A question beside it is any question, unless `state.asks.plan` is true: then it is the agent’s own approval of that plan, which `plan-start` and `plan-comment` answer. Without the field show an ordinary question.

- Send `{"id":7,"method":"plan","params":{"thread":"…"}}` for its `markdown`, `title`, `agent`, `started` and `version`, and its `steps`: `n`, the exact `line` in the plan and the `text` to show. Without numbered headings, numbered items or bullets there are no steps.
- Send `{"id":8,"method":"plan-comment","params":{"thread":"…","version":"…","line":"…","text":"…"}}` to comment on one of the plan’s lines, a step or any other, also while the agent works on an earlier comment.
- Send `{"id":9,"method":"plan-start","params":{"thread":"…","version":"…"}}` to start it. At the agent’s own approval this chooses the option that still asks before each edit. At rest the thread is taken up first.
- Both are for the `version` you were given. If the plan changed since, the answer is `"code":"changed"` and nothing is sent: read it again. The turn and `pending` that follow hold only what you said, without what mallee tells the agent with it. A change of the file alone sends no event.

When `state.review` is true the open thread has changes to read, its own edits or a review kept of its checkout:

- Send `{"id":10,"method":"review","params":{"thread":"…"}}` for the checkout’s changes: `added`, `removed`, `files` and `stops`, in reading order. The stops are the review’s path, else one drafted from it. Without a review each changed file is a stop. Each has a `title`, `why`, `file`, counts, `rows` (`kind` is `same`, `add`, `del` or `skip`, `old` and `new` are line numbers) and `findings`. A `skip` row stands for lines not sent, its `text` says which. `cut` means more rows were left out than that: a stop holds 400 at most, all of them 3,000, and a file over 4 MB none.
- A finding has an `id`, who it is `by`, that `agent` when known, `severity`, `text`, `line` and `state`: `open`, `addressed` or `resolved`.
- Send `{"id":11,"method":"fix","params":{"thread":"…","findings":["…"],"text":"…"}}` to have the thread’s agent fix open issues and suggestions. `text` is optional and is added to the task. It is sent as `say` is, `steer` included. Send only findings whose `fixable` is true: an open issue or suggestion on a file. Any other, such as a note, is refused and nothing is sent. If one of them was settled since, the answer is `"code":"changed"` and nothing is sent.
- For a thread whose agent runs on another machine from a pane here, both answer `"code":"unsupported"`: open it on that machine.

To start a thread:

- Send `{"id":5,"method":"places"}` for where one can start: `machines`, each with its `state`, `projects` (an opaque `id`, a `name` and its `worktrees`, the main checkout’s name empty) and `agents`. A machine that is away or slow holds the answer up for 4 seconds at most.
- Send `{"id":6,"method":"start","params":{"machine":"…","project":"…","worktree":"…","agent":"claude","model":"","effort":"","text":"…","key":"…"}}` with names and IDs from `places`; any other is refused. A null `project` starts a koala, and only there `agent` may be empty: the one koala last ran as, else claude. A null `worktree` makes a new one, on `branch` or one named after the first words. The answer is `{"thread":"…"}`, ready to open. If the words could not be said, `send_failed` follows with that thread.
- Give each new thread its own `key` (8 to 64 letters, digits or `-`) and repeat it when you try again, on any connection. The host keeps keys for a day and starts one agent for each.

The host reaches your [other machines](remote.md) itself, with the SSH setup it already has, by running this same command there. One that is away or older says so in `machines` and holds nothing up. Away, it keeps the threads it had: show them as last seen. A thread’s ID can change once, from its pane’s to its thread’s when the agent names that. Its row then has the earlier one as `was`, to move what you kept under it. Requests take either.

The list holds every thread that runs, asks, failed or is unread, and what started it, plus the latest 100 at rest on each machine, at most 60 of one folder. `more` on a machine counts the ones left out; `open` takes them too.

The sessions stream excludes project windows and inbox actions. On earlier streams, a window’s `name` and legacy ID (such as `s42` for `%42`) can both identify the machine for a transcript step. Treat that match as local display metadata. An answer always needs the original pane and displayed prompt.

For the single-conversation protocol run `mallee connect --koala` in a project. It prefers that checkout’s active desktop koala, including older panes without a project tag. With no desktop it can join a free pane or start on first input. Each koala gets a default checkout in `MALLEE_KOALA_PROJECT`. Add `--new` for a fresh chat or before an exact `reconnect` by thread ID and pane. As with `mallee serve`, you can pass `--agent`, `--model` and `--effort`.

Keep stdin open. The first JSON line includes `"connect":1`, `"koala":1`, configured machine names (excluding this host) and local project paths. Check both versions before sending anything. Subsequent lines mix the same worktree arrays as `mallee connect .` with [session events and replies](../src/serve.rs). A `reset` replaces history with the next `count` turns. Later turns update by number. Closing stdin leaves the agent running.

The phone sends `{"id":1,"method":"ping"}` immediately and every 15 seconds with a fresh ID. The first ping opts this connection into a 45-second timeout. Missing pings release the pane even if SSH never reports a disconnect. Other clients can omit pings.

After `--new`, send `{"id":2,"method":"reconnect","params":{"id":"conversation-id","pane":"%3"}}` to rejoin only that thread. The desktop `open` and `attach` methods are unavailable on this stream. An error with `"code":"occupied"` means another connection owns the pane. Retry on the same link with backoff and keep sending pings. With `"code":"gone"`, discard the saved pair and offer a new chat. Never replay a pending message automatically.

Send one JSON object per line, for example `{"id":1,"method":"say","params":{"prompt":true,"text":"Where are we?"}}`. Use `interrupt` to stop. For koala’s own questions use `answer` with the original `state.asks` as `question` and one-based choices in `n`. For a simple worktree question use `inbox-answer` with `worktree` (its name), `pane`, the original `inbox.prompt` as `prompt` and a single one-based `n`. A changed question is refused.

A successful `say` means Mallee queued the message. If the terminal becomes idle without a transcript receipt, `state.unconfirmed` becomes true. Keep `state.pending` available as a draft and check the thread before resending.

A sub’s window can include `since` (Unix seconds) and `machine` (the name given to `--on`). A remote sub appears in the checkout that owns its SSH pane. Only offer quick replies when `inbox.prompt` is present and skip the `inbox.write_in` choice, which needs the terminal.

For koala’s own write-in option, send `answer` with `question` and `text` instead of `n`. Include `ticked` for a multi-select write-in, one boolean per option in display order. Mallee adds the write-in option to the checked choices.

## Subagents

| Command | Does |
| --- | --- |
| `mallee sub start <agent> [--name <name>] "<task>"` | Give a task to an idle sub or start one. `--name` and `--new` always start fresh |
| `mallee sub limit [n\|off]` | Show, set or remove this checkout’s limit on concurrent helper starts |
| `mallee sub list [--all] [--json] [--week]` | List helpers here with thread tokens, recorded speed and a weekly total. Use `--all` for every checkout |
| `mallee sub rename <name> <new-name>` | Change the live name while keeping the task, thread and IDs |
| `mallee sub wait [<name>…] [--timeout s]` | Wait for a short completion report or a question |
| `mallee sub ask <name> "<more>"` | Send its next message |
| `mallee sub answer <name> --ask <id> <n \| words>` | Answer its question; the id is printed with it. A yes to a plan is refused, and so is any answer to an agent of a factory run: those are yours, in the Inbox |
| `mallee sub reply <name>` | Answer a specific question with JSON on stdin |
| `mallee sub read <name>` · `mallee sub screen <name>` | Read its full latest reply or see its terminal |
| `mallee sub terminal <name>` | Open an idle protocol helper in its own terminal |
| `mallee sub back <name>` | Return to the protocol when the session and permission mode can be preserved |
| `mallee sub interrupt <name>` · `mallee sub stop <name>` | Cancel the current turn or end the sub |
| `mallee sub close <name> [--with-helpers]` | With `--with-helpers`, a person can also give the full thread ID of a top-level lead. End a sub but keep its worktree and thread. It must be at rest, and have no helpers of its own unless you add `--with-helpers`, which closes those too. All of them must be at rest, or nothing is closed. A sub on another machine, or a headless one, can’t be closed yet |
| `mallee sub resume [<name>] [--with-helpers]` | Take a closed sub up again on its thread; without a name, list them. With `--with-helpers`, those closed under it come back too. Nothing is sent to it. An agent sees and resumes only its own |
| `mallee sub model <agent:model> <name>… \| --all \| --from <agent:model> [--fresh] [--now] [--and-new] [--json]` | Switch your helpers in this project. A person can name another lead’s helper explicitly. By default the same agent keeps its thread and a different agent receives a full handoff. Use `--fresh` for a short handoff in a new thread. Claude switches for this session only. Mallee requires a visible model and the session-only shortcut in Claude’s picker. Typing a named `/model` directly in Claude can change your default. One at work changes after its turn; with `--now` its turn is cut off and it is told to go on. `--and-new` holds subs started from here on to the model (`<agent>:any --and-new` lifts that). `--json` is for programs |
| `mallee sub pass <from> <to> "<note>"` | Hand one's reply to another |
| `mallee sub board [add \| give \| take \| done]` | Share tasks between you and your subs |

To switch several live local agents in the terminal, focus the sidebar with **Ctrl+Q E**, press **m** on each agent, then **Ctrl+P** and choose the model. **Esc** clears the marks. In the browser choose **Switch models…**, check the agents and press **Ctrl+P**. To hand off to Pi or Grok, use the individual panel to confirm permissions.

Pick a short task name such as `relay-tests`. Otherwise Mallee uses the last part of the requested branch, then the first few words of the task, then the agent kind. Names are 1–16 lowercase ASCII letters, digits and single internal hyphens, starting with a letter. `koala` and ID spellings are reserved. A compare such as `mallee sub start claude,codex --name save "Check retries"` starts `save-claude` and `save-codex`.

For two models of the same agent, omit `--name` or start them separately. On Herdr, `t<hex>` and `st<hex>` also identify terminals.

Use the full name from any checkout on the same server, including for nested subs. Automatic duplicates get `-2`, `-3` and so on. A taken explicit name is an error. A new task in a reused thread keeps its name. Stopping or renaming releases the old name.

Run `mallee sub limit 4` to let four helpers work at once in this checkout. The setting persists locally. The default is `off`. With a limit, `sub start` opens fresh helpers and holds extra tasks in start order. Their terminals can open before their work begins. A helper asking for approval keeps its slot. Completion, failure or stopping a helper frees one.

Use `mallee sub list` to see queued helpers and `mallee sub stop <name>` to cancel one. `mallee stop --work` pauses delivery until `mallee lift`. Lowering the limit leaves ongoing turns alone. The limit applies to helper starts including factory steps in this checkout. Direct follow-up messages and manual input are excluded. Claude and Pi terminal tasks that require an image at launch are refused if all slots are occupied.

Use `mallee sub model claude:sonnet till --fresh` to start a new thread for `till`. The first message includes the goal, latest request, reported progress, up to eight recent commit IDs and outstanding work. Mallee extracts short excerpts locally. It skips the transcript file and recap model call. Check the original thread for details the excerpts may miss.

A busy helper finishes its turn before Mallee builds the handoff unless you add `--now`. The original helper stays available if startup fails. If delivery is uncertain, Mallee keeps both helpers for you to choose between. Fresh starts use the same permission and local terminal requirements as other handoffs.

For long replies, the manager and `sub wait` get the opening line, up to two likely failure or blocker lines, and the last four nonblank lines. Use `mallee sub read <name>` before sending another task to see the full reply. Commit IDs come from Git output recorded in that helper's latest turn. Quiet commits may be missing.

For a fresh Codex session use `mallee sub start codex --fast "Check the diff"` or `--no-fast` for standard speed. These flags override the service tier for that launch only. Without either flag the usual settings and idle helper reuse apply. The agent and account must support the requested tier.

Run `mallee sub codex-updates off` once to skip startup update checks in future local Codex helper terminals across projects. Use `mallee sub codex-updates` to inspect the setting or add `inherit` to restore Codex defaults. Mallee saves the choice in its own user settings. Ordinary Codex sessions and remote helpers keep their own settings.

Mallee opens ordinary local Codex conversations through the Codex app-server. In the browser’s New layout, start a Codex thread in a listed project to review and approve individual command hooks. Review shows the command, source, matcher and timeout. Approval is kept in the Codex profile and applies to the exact hook definition. You can also start while leaving untrusted hooks skipped.

Before launching a batch, review each hook you intend to run in Codex with `/hooks`. Codex remembers trust for the reviewed definition in that Codex home. A new or changed hook needs fresh review. Skipping a prompt once leaves the hook untrusted. Helpers already waiting at a prompt may still need an answer. Mallee never replays a trust choice.

**Usage.** Each live helper shows its full thread’s input (including cache reads and writes) plus output tokens. Speed comes from the latest Codex thread setting or Claude reply. Missing measurements show as `unknown` in the terminal and `null` in JSON.

The weekly total starts Monday at midnight in local time. It counts distinct local helper threads in the list’s scope, including saved closed helpers. A resumed thread counts once. Remote helpers and threads without usage are excluded from the sum and reported as unknown. A stopped helper with no saved record is outside this total.

`mallee sub list --json` keeps its array shape and adds `tokens`, `week_tokens` and `speed` to each row. Use `mallee sub list --week --json` for an object with `helpers` and a `week` summary, even when all helpers are closed.

For scripts, `mallee sub list --json` includes both `name` and `id`. Every command still accepts the pane ID, such as `mallee sub wait s124`. The ID lasts for that pane. A harness switch or model restart keeps the name and open board tasks. Refresh the list for the new pane ID. For history use the thread's session ID or a unique prefix. Thread titles can repeat.

Add `--worktree <branch>` to `sub start` to give the sub its own worktree, and `--on <machine>` to run it on another machine. With `--on`, the worktree is made only on that machine, in its own checkout. A branch you have not pushed goes there over SSH, not through GitHub. See [Other machines](remote.md#start-a-sub-there).

### Helper protocols

`mallee sub start codex --mode ask --name audit "Review the diff"` uses the Codex app server. Local Grok, OpenCode and agy helpers use ACP in `--mode ask`. Mallee receives progress and permission requests directly. Closing the Mallee window leaves the helper running. Reopen Mallee or use `mallee sub read audit` to see its progress. Use the current question ID when answering.

Grok Ask is read-only. OpenCode needs version 2.4.4 or later for its approval policy. Use `mallee sub start <agent> --terminal --mode ask "<task>"` for a fresh terminal under that agent’s own permission settings. Grok’s ordinary Agent mode can write without asking. Check the existing session before retrying after a failure. Mallee never automatically retries the task in a terminal.

Codex uses app-server for all managed starts, forks and resumes, including speed overrides and plan mode. Remote helpers use SSH stdio. A failed start never retries as a terminal. For a local helper, run `mallee sub terminal audit` in your shell to attach to the running server. Closing the viewer leaves the helper running. The old `--terminal` flag starts a fresh local Codex helper and prints the attachment command.

For other agents, put a top-level entry such as `protocol = ["opencode"]` in Mallee’s `tui.toml` to select protocols. This list replaces automatic selection for those agents. Setting `protocol = []` does not disable the Codex app-server.

## Review

| Command | Does |
| --- | --- |
| `mallee review open [-r BASE..HEAD \| --pr N]` | Open a review |
| `mallee review state \| list \| show <id>` | Read it |
| `mallee review add -f <file> -l <line> "<words>"` | File a finding |
| `mallee review reply \| address \| wontfix <id> -m "<words>"` | Answer one |
| `mallee review resolve <id>` · `reopen <id>` | Close or reopen one |
| `mallee review verdict approve \| changes \| comment` | Your verdict |
| `mallee review help` | Every verb |

## Shared build queue

From any linked Git worktree, run `mallee queue -- cargo build` or `mallee queue -- make test`. Each invocation waits in submission order, then runs in its own directory with the caller's stdin, stdout, stderr and exit status. Arguments go directly to the executable. For a pipeline, use `mallee queue -- sh -c 'make build && make test'`.

- `mallee queue list` shows ticket IDs, running or waiting status, executables and working directories. Arguments and environment values stay out of the listing.
- `mallee queue cancel <waiting-id>` removes a waiting command. Its caller receives a nonzero exit status. Use Ctrl+C in the submitting terminal to interrupt a running command.
- Each clone has its own queue. Only commands submitted through `mallee queue` participate. A nested submission to the same queue fails immediately.

Use foreground commands that keep inherited file descriptors open. The command holds a lock until exit. A background child that inherits the lock can delay the next job, and closing the descriptor early releases it. The next queue operation clears abandoned tickets.

## Build storage

`mallee storage` reports disk usage in KiB across linked worktrees. It measures managed outputs and existing top-level `target`, `build` and `dist` directories with `du -sk`. Those existing directories are read-only to Mallee. The report shows free space on the volume holding the shared Git directory.

Storage reports and queued commands warn below 5 GiB free. Set `MALLEE_MIN_FREE_GIB` to a whole number of GiB or `0` to disable warnings. Plain queued commands check the working directory's volume. Managed builds check the shared Git directory's volume.

```sh
mallee queue --build native -- cargo build
mallee storage
mallee storage clean
```

`--build native` names a storage profile. Mallee sets `CARGO_TARGET_DIR`, `CARGO_BUILD_BUILD_DIR` and `MALLEE_BUILD_DIR` for this command under the shared Git directory's `mallee-builds` folder. Other build tools can use `MALLEE_BUILD_DIR`. Explicit output paths elsewhere stay unmanaged.

Repeat the same command in the same directory to reuse outputs. Different directories, profiles, arguments and common Rust or C compiler settings get separate outputs. Choose another profile for other incompatible changes, such as switching SDKs.

`mallee storage clean` previews idle outputs. Review the directory and size, then run its printed `mallee storage clean --apply <preview-id>` command to remove that one output. Reusing it invalidates the preview. Keep all access to managed outputs under foreground `queue --build` commands so Mallee can detect active builds.

## Routines

Run these commands on the machine that will do the work, from the checkout root. Each folder has its own saved routines under the user's Mallee configuration. A new routine is manual until you enable it.

```sh
mallee routine save audit task --agent codex "Review the current changes. Report only."
mallee routine run audit
mallee routine show audit
mallee routine list
```

Tasks start a fresh helper in ask mode. Choose a model with `--model` and optionally `--effort`. Use the helper name with `mallee sub read` or `mallee sub wait`. Repeated runs can use your agent allowance. Avoid secrets in prompts. Saved prompts appear in `show` and `list --json`.

For a factory, inspect the preview and supply its stamp. Normal decisions still wait for you. A changed preview blocks launch and disables the schedule. Inspect the change before removing and saving a replacement.

```sh
mallee factory preview review_only --goal "Review the patch" --agent claude --json
mallee routine save review factory review_only --goal "Review the patch" --agent claude --confirm STAMP
mallee routine run review
```

Use `mallee factory show RUN_ID` to follow the printed run ID.

```sh
mallee routine enable audit --every 4h
mallee routine watch
```

The first run is due after one interval. Choose minutes, hours or days from 1m through 366d. Ctrl-C ends the foreground watcher. Alternatively run `mallee routine tick` from cron in this same directory. Missed intervals count as one. A busy or paused run skips its slot. If a launch was interrupted, check its delivery before saving a replacement.

`mallee routine disable audit` cancels future ticks for that task. `mallee routine remove audit` forgets the definition. Neither stops existing work.

### Use the operating system

```sh
mallee routine service launchd > watch.plist
mallee routine service systemd > watch.service
```

Choose the command for your platform. It prints the suggested filename to stderr and writes a per-user foreground watcher definition to stdout. Inspect it before registering it under that name with macOS LaunchAgents or Linux systemd user services. Generation alone installs and starts nothing. The watcher uses the current executable and directory, a standard search path and your home directory. For custom profiles or environment variables, run `watch` in that environment instead. Never run it as root.

## Jobs and popups

| Command | Does |
| --- | --- |
| `mallee run <name> [--wait \| --ready <text>] -- <command>` | Run a job in tmux |
| `mallee jobs [--all] [--json]` | What's running |
| `mallee logs <name> [--lines N]` | Its output |
| `mallee wait <name> [--timeout s]` | Wait for it |
| `mallee jobs stop \| clear \| history <name>` | Stop, discard, past runs |
| `mallee popup list \| open <name>` | Popups |

## Other machines

| Command | Does |
| --- | --- |
| `mallee connect [<dir>]` | Follow this repository’s worktrees and agent inboxes as JSON lines |
| `mallee machine add <name> <ssh-target>` | Add one |
| `mallee machine check \| list` | Check, list |
| `mallee machine remove <name>` | Forget it here; what is on it stays |
| `mallee machine map <name> <folder>` · `unmap <name>` | Where the clone is there |
| `mallee go <worktree>@<machine>` | This terminal on a session there |
| `mallee context read [--since STAMP] PATH` | Read one checkout file, or confirm a previously read result is current |
| `mallee context grep [--since STAMP] TEXT PATH…` | Search for literal text in up to 16 checkout files. See [conditional reads](efficiency.md#reuse-a-local-result) |
| `mallee context connect [machine]` | See its threads and memory |
| `mallee context list \| show \| open \| pull …` | Find, read, join or copy one |
| `mallee context refresh` · `disconnect [machine]` | Refresh, forget |
| `mallee env …` | A worktree's environment, here or on a machine (`mallee env` for more) |

## Relay

`mallee relay serve --stdio` opens an experimental event log in
`$XDG_DATA_HOME/mallee/relay/relay.db` (default `~/.local/share/mallee/relay/relay.db`).
The relay creates a private `relay/` directory on first use. It must be owned by the
effective user with mode 0700. Use a trusted data root on a local filesystem that supports
SQLite WAL. Startup refuses a linked `mallee/` or `relay/` directory and verifies WAL mode.
The parent `mallee/` must have the same owner and cannot be group- or world-writable.
Stop older workers and back up both ends before upgrading. Schema 8 adds expiring presence
and keeps everything in schema 7. Schema 7 keeps schema 2–6
accounts. Schema 2 sessions lack device keys and are revoked. Clear the earlier credential
with `mallee relay logout` (or `logout --local` if unreachable) and sign in again.
The upgrade preserves schema 4–6 organizations, device rosters, thread definitions and signed
membership epochs, archives schema 6 unencrypted events and drafts in `plaintext_thread_events`
and `plaintext_thread_outbox`, archives schema 4–5 events and drafts in `unsigned_thread_events`
and `unsigned_thread_outbox`, and archives schema 2–3 events and drafts in `unscoped_events`
and `unscoped_outbox` in their respective databases. It never imports them into an encrypted thread,
even if the old log name matches. Earlier schema 1 and unversioned stores need a separate data directory.

**Security boundary.** Post payloads are end-to-end encrypted per epoch with HKDF-SHA256 +
ChaCha20-Poly1305 AEAD and signed with the author device's Ed25519 key (binding relay origin,
organization, thread, epoch, event ID, author account, and device key). Clients keep only ciphertext and HPKE-wrapped epoch keys in SQLite and WAL; new plaintext is never
written to the relay, local databases, or outbox (upgraded schema 6 databases retain prior synthetic
`plaintext_thread_*` archives until you drop those tables, `VACUUM`, and checkpoint WAL).
Clients enforce non-decreasing epochs along sequence numbers during sync and offline read so a
compromised relay cannot inject a removed member's older-epoch post after a newer-epoch post has
landed (a window remains only before the first post of the new epoch). The relay still sees routing
metadata, event sizes, member rosters and timing, and could delay, withhold or split views (compare
signed checkpoints out of band to detect split views). Removal prevents future writes and key access on the relay, but
cannot erase already-delivered bytes, previously unwrapped epoch keys, screenshots, local copies,
backups or in-flight data. A compromised authorized reader can copy its own keys or content.
Anyone with shell access as the service user can read its files, so use a dedicated user
and restrict its SSH keys to the relay command before admitting other people.

### Mallee accounts

| Command | Does |
| --- | --- |
| `mallee relay signup <name>` | Register on this relay. Start with a lowercase ASCII letter, then use lowercase letters, digits, `-` or `_` (32 characters total). `you` is reserved. |
| `mallee relay login <name>` | Prompt without echo and save a 24-hour session in macOS Keychain or the Linux user keyring. |
| `mallee relay whoami` | Check the session and device with the relay and print the account name. |
| `mallee relay device` | Print this account's verified device public key. |
| `mallee relay logout` | Revoke this session, then forget the token. Retry on the original relay if disconnected. |
| `mallee relay logout --forget-device` | Also erase this device's local signing and wrapping keys. The next login uses a new key. |

By default these commands and `sync` start the local relay over private pipes. For a remote
relay add `--stdio` to each one and connect both directions over trusted transport as below.
Check the SSH host key before entering a password. The relay ID detects accidental changes
of endpoint. It cannot authenticate a server. Never log these streams.

Use 15–128 characters after Unicode NFC normalization, without line breaks or NUL. The server stores a salted Argon2id
verifier. Five attempts for one name within a minute trigger a one-minute cooldown.
There is also a shared limit of 60 attempts per minute. For local scripts only,
`signup` and `login` accept `--password-stdin` from a pipe closed after one password.
Keep passwords and tokens out of command arguments, environment variables and config.

Each data root has one active login. Log out before switching accounts. If the original
relay is gone, `mallee relay logout --local` clears only the local credential. The remote
token can still work until expiry. Keep the client and relay clocks in sync. There is no file
fallback for a locked or missing keychain. Linux may forget the key on reboot or when the
last process exits. Sign in again to resume work. The server stores only a SHA-256 digest
of each random 256-bit token and checks expiry and revocation even on an open connection.

The first login generates an Ed25519 device key per local data root, relay and account.
Its private key stays in a separate OS keychain entry across ordinary logout and login.
A password permits a new key to sign in. Enroll it on the account before requesting organization approval.
Using a copied token for data access requires its matching key.
If the relay is gone, `logout --local --forget-device` can also remove a key after
sign-out when only one unenrolled key remains. With enrolled keys, sign in to select the account.
Use `logout --local --forget-all-devices` only to erase every local device key for this
data root, including after keychain corruption. Neither local command revokes a remote token.

### Verified devices and recovery

Use a private terminal without recording. Run `mallee relay roster fingerprint` to
prepare the separate X25519 wrapping key and display a fingerprint of both public
keys, the relay and the account. Protect both OS keychain entries. Verify the complete
64-digit fingerprint on a trusted screen or through a separate authenticated channel.
Do not take the fingerprint from the relay directory alone.

| After `mallee relay` | Effect |
| --- | --- |
| `roster init <own-fingerprint>` | Pin the first key after checking your own display. Write down the single-use kit offline and confirm it at the hidden prompt. Keep it separate from the password and devices. |
| `roster list` | Verify the signed history and list device fingerprints, expiration times, latest kit change, revision and head. Compare heads independently before trusting a restored service. |
| `roster request <trusted-fingerprint>` | On another signed-in device, check a trusted device's fingerprint and prove both new keys. |
| `roster approve <new-fingerprint>` | Within 15 minutes, compare the new device's fingerprint and cross-sign it on the trusted device. Then request separate approval in each organization. |
| `roster renew` | Before the one-year expiration, prove the same keys and sign a new expiration. |
| `roster retire <lost-fingerprint>` | Permanently retire a different key and its sessions. Run this on a trusted replacement already approved for each affected owner seat. |
| `roster backup` | Rotate the kit on a trusted device with your current kit and password. |
| `roster check` | Check a kit against the signed roster locally after a lost confirmation. Keep both until one matches. |
| `recover <name>` | If you forgot your password, sign out and use a previously verified device and your kit. Enter and confirm the new password and save a fresh kit. |
| `roster replace <lost-fingerprint>` | Without a spare, log in on a **new** device. Use `roster fingerprint` and `roster list`, then identify the lost device. Supply your kit and current password. Prove the new keys and save a fresh kit before the change. |

All these commands accept `--stdio`. A recovery kit contains a random 256-bit signing
seed. Only its public verifier and signatures go to the relay. A reset or replacement
consumes the kit and revokes all sessions for that account, including pending logins.
Sign in again. If interrupted during confirmation, keep both kits until you verify the
result with `roster check` after reconnecting. Invalid signatures do not spend the
recovery password budget. The two recovery operations have separate per-account
limits and a shared limit. Finish a password reset within 15 minutes. Recovery cannot
supply missing private keys. Without the independent proofs, use a newly verified account
and fresh invitations.

On upgrade, begin on a previously approved owner device, or an approved admin or member
key for an account without ownership. Run `roster init` before retiring that hardware.
Losing the last approved owner key before enrollment leaves no independent proof,
even with a co-owner. Use a new account and fresh invitations in that case. The new credential binds the signing key to its own wrapping key. A new login
alone cannot bootstrap a second time. Only an independently approved account device can
manage an organization. The first device of a new organization is approved at creation.

After lost-key recovery, request fresh organizational approval. For an approved owner
key the relay already requested it. A different owner must approve the recovery
device. If no such owner is available the replacement gets limited administration.
It can remove members, revoke sessions and manage removals. It cannot create or
expand threads, approve devices, assign roles or read thread bytes. The
`requires_owner` flag in `org devices` survives unapproval. Keep a second owner
and approved spare to avoid permanent restrictions. Check `org audit` for the
retirement and `roster list` for kit changes.

A device rejects a truncated or divergent history relative to its last local checkpoint.
Keep the latest account and revocation state when restoring backups. Stop all workers,
invalidate restored sessions and compare signed heads with independent copies before
resuming. Restoring all state to an older snapshot can revive retired credentials.

### Organizations, devices and threads

Start with `mallee relay org create lab`. The creator owns the organization and the
creating device is approved. An account can join several organizations. All names
follow the account naming rules. Organization and thread names are permanent.
Use `org/thread` as the log ID. Add `--stdio` for the same commands over a remote pipe.
Lists print one JSON object per line to stdout locally or stderr in pipe mode.

| After `mallee relay` | Effect |
| --- | --- |
| `org list` | Your memberships and pending invitations. A null role means you can accept. |
| `org invite lab bo` · `org accept lab` | An owner or admin invites an existing account. Bo accepts and registers the current key for approval. |
| `org request-device lab` · `org devices lab` | Request approval for the current key after a new device signs in. From an approved device, list your devices or, for administrators, all devices. |
| `org approve lab bo <key>` · `org unapprove lab bo <key>` | Grant or withdraw access for one proven device. Compare the fingerprint in `org devices` with Bo's `roster fingerprint` independently. Use the corresponding signing key. |
| `org revoke lab bo` | Block all of Bo's current sessions in this organization only. A fresh login can use an approved device. Also unapprove a lost device. |
| `org members lab` · `org role lab bo admin` | Administrators can list roles. Only owners can assign `member`, `admin` or `owner`. Review approved devices before promoting someone. |
| `org remove lab bo` | Cancel an invitation or remove membership, device approvals, group memberships and individual grants. |
| `group create lab backend` · `group list lab` | Administrators create groups and list all memberships. Members see their own. |
| `group add lab backend bo` · `group remove lab backend bo` | Add or remove an organization member. |
| `thread create lab demo` · `thread list lab` | Any approved member can start a private thread. Administrators see all thread names. `access` indicates permission to read and append. |
| `thread share lab demo group backend` · `thread unshare lab demo account bo` | Administrators grant or withdraw access using either `group <name>` or `account <name>`. A member needs an administrator to share even a thread they created. A member can always give up their own `account` grant. |
| `org audit lab` | Owners and admins can read successful changes in order, with server time, actor, public device key and action. |

Owners and admins manage group and thread access for everyone, including other admins.
Changes to those grants never remove the owner's management rights. Only an owner can
change a privileged membership, so an admin needs an owner to step down or leave.
Owners can only leave or step down voluntarily while another owner has a live session
on an approved device in this organization. Have that owner sign in before the handoff.
To help a co-owner, revoke their sessions. Have them sign back in on a safe device.
If needed, approve their independently verified replacement key. You can disable the
lost key within 15 minutes of revocation while another approved device has a fresh
session. You cannot revoke that owner's sessions again during those 15 minutes.
Every owner must retain a signed-in approved device when disabling a key. Revocation covers
logins that already passed the password check and are still waiting for device proof.
Keep a second owner and a spare approved device. No one can recover a lost signing key.
Erasing the last local device key can leave you dependent on another owner.

A direct grant or any granted group is an upper bound on thread access, never a key grant on its own.
Roles alone grant no read or append access. An owner or admin cannot grant themselves access to a thread
(or add themselves to a group that grants threads, or share a thread to a group they belong to);
a different owner or admin must establish the grant, which appears in `org audit`. Losing the last effective
grant or device approval immediately freezes the thread and stops delivery at the next server check,
including during replay.

### Signed thread membership and key rotation

After `thread create <org> <thread>`, the creator anchors signed membership with
`mallee relay membership init <org> <thread>` (epoch 1) before any read or write. On upgraded
schema 4–5 threads, the creator is restored from `org audit` (falling back to an organization owner
if no `thread_create` audit row exists). Every append carries its membership `epoch`. Each epoch carries a signed device roster (capped at 64 devices and 16 joins per rotation to stay
within the 96 KiB frame limit), predecessor digest, SHA-256 key commitment and one HPKE-wrapped
32-byte key per member device.
Clients verify the chain, pin `(log, epoch, head)` locally against rollback or divergence,
and unwrap their own epoch key in memory without writing plaintext thread keys to disk.

| After `mallee relay` | Effect |
| --- | --- |
| `membership init <org> <thread>` | Anchor epoch 1 as the thread creator and wrap a random 32-byte thread key to this device. |
| `membership list <org> <thread>` | Verify the signed membership chain and print member fingerprints, pending invitations, epoch, head and freeze state. |
| `membership invite <org> <thread> <account> <fingerprint>` | As a current participant, verify `<fingerprint>` independently and sign a single-use 15-minute invitation bound to this thread and head. |
| `membership accept <org> <thread> <issuer-fingerprint>` | On the invited device, verify the issuer's full fingerprint, prove X25519 key possession and sign an acceptance. |
| `membership rotate <org> <thread> [--admit <fp>...]` | As a surviving participant, list who stays, who is left out, and each waiting accepted device with its whole grouped fingerprint, signed inviter, and relay-supplied-name notice, ask for confirmation on a terminal (also when nobody waits), and advance the epoch with a fresh 32-byte key wrapped to that exact set (refusing if devices changed since listing). Without a terminal, prints who stays/leaves before committing when nobody waits, or refuses when waiting devices exist and prints the exact `--admit <fp>...` command naming them. |
| `membership confirm <org> <thread> [<epoch> <head>]` | After inspecting a changed audience with `drafts` or `membership list`, confirm held drafts in the local outbox at the current pinned epoch (refusing if the audience advanced since your last `sync` or `membership list`, or is not the one with this epoch and head, as `drafts` prints them). |

Losing the last effective grant (`thread unshare`, `group remove`, `org remove`), withdrawing
device approval (`org unapprove`), or retiring or replacing a key (`roster retire`, `roster replace`)
immediately freezes the thread and severs the device from signed membership; credential expiry
blocks appends immediately and persists the freeze and severance on the next membership operation.
Membership changes (`membership_init`, `membership_invite`, `membership_accept`, `membership_rotate`,
and `membership_severed`) are recorded in `org audit`. Overlapping valid routes preserve access.
Regranting or re-approving never revives severed membership or unfreezes the thread; a surviving
participant must rotate to a new epoch first, and a returning device needs a fresh invitation,
acceptance and rotation. Rotation can only drop devices that have already been severed, never
evict a surviving eligible member, and invitations from a severed issuer are dropped. Additions also rotate the key; prior epoch keys remain unavailable to new devices, so late
joiners verify signatures on earlier posts but cannot decrypt pre-join history (`"locked":true`). If
the last participant is lost, the thread stays permanently frozen rather than letting the relay or
an administrator invent a new reader. When the audience changes while drafts sit in `thread_outbox`,
`sync` catches up incoming events and stops before sending held drafts until you inspect the
audience and run `membership confirm` against that pinned epoch.

Removal prevents future writes and key access on the relay, but it cannot recall already-delivered
bytes, previously unwrapped keys, screenshots, local copies, backups or in-flight data.

### Stdio protocol

The greeting is `{"relay":9,"origin":"<32 lowercase hex digits>","challenge":"<64 lowercase hex digits>"}`.
Send one JSON object per line and read its full reply before sending another. Event IDs are 1–128 visible ASCII
characters without spaces. The body is standard base64 for up to 64 KiB containing a signed,
encrypted post envelope (up to 44 KiB plaintext per post).
Each line including its newline fits in 96 KiB.

| Request | Reply |
| --- | --- |
| `{"op":"signup","name":"ada","password":"<secret>"}` | `{"op":"registered"}`. Sign in separately. |
| `{"op":"login","name":"ada","password":"<secret>"}` | `session` with a secret `token` and `user` containing immutable `account`, `name` and Unix `expires` in seconds. Follow with device proof. |
| `{"op":"whoami","token":"<secret>"}` | `identity` with `user`. Follow with device proof on this fresh pipe. |
| `{"op":"prove","device":"<public key>","signature":"<signature>"}` | `ready` authorizes the pipe. A failed or repeated proof returns `unauthorized`. |
| `{"op":"roster","cmd":"read","after":0}` | One signed `roster` entry after the revision, or null at the end. Verify each link. Use the CLI for the challenge, approval and recovery flows. |
| `{"op":"logout","token":"<secret>"}` | `{"op":"loggedout"}` even if already revoked. |
| `{"op":"manage","org":"lab","command":{"action":"thread_share","thread":"demo","kind":"group","target":"backend"}}` | `changed` once the change and audit row commit. |
| `{"op":"manage","org":"lab","command":{"action":"audit"},"offset":0}` | `page` with up to 64 `items`. If `more` is true, increment `offset` by 64. Each page checks permissions again. |
| `{"op":"manage","org":"lab","command":{"action":"thread_names","thread":"demo"}}` | `page` with a `name` item for each account ID in the thread's signed membership, past members included. Only for accounts that may read the thread, whatever their role. Names are not signed. |
| `{"op":"membership","cmd":"read","org":"lab","thread":"demo","after":0}` | One signed `membership` entry after the epoch, or null at the end. Use the CLI for init, invite, accept, rotate and confirm. |
| `{"op":"append","log":"lab/demo","id":"z","body":"AP8K","epoch":1}` | `{"op":"stored","log":"lab/demo","id":"z","seq":1}` after commit. Retrying the same bytes returns the same sequence. Different bytes under that ID return `{"op":"conflict"}`. |
| `{"op":"read","log":"lab/demo","after":0}` | One `{"op":"event","log":"lab/demo","id":"z","seq":1,"body":"AP8K"}` per event strictly after the cursor, then `{"op":"end","log":"lab/demo","seq":1}`. A page holds at most 256 events: `"more":true` on `end` means read again from its `seq`. A cursor past the end returns `{"op":"ahead"}`. |
| `{"op":"watch","log":"lab/demo","after":0}` | The same replay through the current head, ending in `end` (the boundary), then each later commit as an `event` followed by `end`. A quiet stream repeats `end` every 15 seconds. Access is checked again after every commit, on every heartbeat and before every event. A removal, revocation or expiry ends the stream with `forbidden` or `unauthorized`, normally within a fraction of a second. Frames already queued for a slow reader cannot be recalled. A watch is the last request on a pipe. |
| `{"op":"presence","log":"lab/demo","ttl":60}` | `present` with `here`, the `account`, `device` and Unix `expires` of each current member seen within its own TTL. `ttl` is 1–300 seconds, or 0 to leave. Leave it out to list them without announcing or leaving. Presence never enters the log, and members who lose access, sign out, are revoked or hold an expired device disappear from it immediately. |

Use one proof per pipe. Sign the ASCII strings `mallee-device-v1`, origin, challenge,
account ID, SHA-256 of the token as lowercase hex, and public key, in that order with
one zero byte between fields. Encode the Ed25519 public key and signature with unpadded
URL-safe base64. A login token becomes usable only after proof on that pipe. A later `whoami`
requires that same key for proof. Any new authentication clears the previous binding.

Each log counts from 1. Read again from the last contiguous sequence to catch later writes.
Before authentication, after expiry or after logout, reads and appends return `unauthorized`.
An unknown or inaccessible thread returns `forbidden` without a head. A denied management
operation or a change that would have no effect also returns `forbidden`. The session
stays active for other organizations.
A refused login also returns `unauthorized`. Wait a minute after `limited`.
Malformed frames return `invalid` and can clear the binding. A torn or oversized line closes the connection.
An append that would grow a thread past 100,000 events, or a relay store past 8 GiB, returns
`{"op":"quota"}`. A retry of an event already committed still returns its receipt.

**Connection limits.** A connection closes after one hour. Replies queue for up to 64 frames.
A reader that leaves the queue full for 30 seconds is disconnected, so a stalled client cannot
hold a worker or a database lock. Limit connection counts and sources at the SSH edge, for example
with `MaxStartups`, `MaxSessions` and a restricted key per person for the service user.

For a nonzero cursor, a read may include the `checkpoint` of the events through that cursor.
Only omission skips the check. Explicit null, a checkpoint at zero and anything other than
64 lowercase hexadecimal digits return `invalid`. A mismatch returns `diverged` before replay.
Compute SHA-256 over the ASCII string `mallee-relay-checkpoint-v1`, the log ID, the previous
checkpoint as lowercase hex (empty at the start), the event ID and the raw body, in that
order with one zero byte between fields. This detects accidental changes to the log prefix.
It cannot authenticate the relay.

### Offline clients

Each machine keeps a separate `client-<origin>-<account>-<signing-key>.db` per device.
Previous account-only files and unscoped `client.db` remain untouched. Never rename an old
file to adopt earlier drafts. Offline commands require an unexpired local session. A remote
revocation takes effect locally on the next contact. Logout leaves the local copy and outbox
in place for the same account. Reading a missing copy returns an empty log without creating
a database. Use a stable, unique ID for each post. The CLI reserves
`-h` and `--help` for help.

| Command | Does |
| --- | --- |
| `mallee relay post <log>` | Shows who would read stdin, by name, and sends nothing. Pipe the same text to `post <log> --review <code>` to encrypt and sign it (up to 44 KiB) for the pinned epoch with a fresh 128-bit random hex ID, save only ciphertext locally, and print the ID. |
| `mallee relay queue <log> [<id>] [--review <code>]` | The same with your own ID; works offline. Reuse an ID only to retry the exact same plaintext. |
| `mallee relay sync <log> [--stdio]` | Authenticate with the relay, refresh signed membership, verify and store incoming envelopes, send queued encrypted envelopes in order, then exit. Quarantines the thread on rollback or divergence. |
| `mallee relay read <log>` | Verify the local membership chain and every committed envelope offline, decrypting readable epochs with the OS keychain and marking verified pre-join epochs `"locked":true`. |
| `mallee relay checkpoint <log>` | Emit an Ed25519-signed checkpoint of the local membership head and log digest for out-of-band peer comparison. |
| `mallee relay checkpoint verify <log>` | Verify a peer's signed checkpoint JSON on stdin against the verified thread roster; quarantines the local thread if a split view or fork is detected. |
| `mallee relay watch <log>` | Sync, print the verified local copy like `read`, then verify, store and print each live post as it arrives. Reconnects after a drop. |
| `mallee relay presence <log>` | Announce this device in the thread for 90 seconds and print who is here. |

Sync checks the greeting before sending. It removes a queued post in the same transaction
that saves its matching replay. It commits at most 64 replay events together, without
holding a database lock while waiting for the next frame. After an interruption, resume at the last
contiguous local sequence. If a concurrent sync advances the local copy, verify its new
checkpoint before publishing the next draft. A gap, different history or shorter relay log
stops sync. Keep the database and check the relay before retrying.
If a peer has committed the same ID with different bytes, sync saves the relay's copy,
retains the draft and reports the log and ID. Later sends stay behind that draft in FIFO
order. Sync still fetches new events before reporting the conflict, so offline reads show
the committed history. There is no discard command. Use fresh random event IDs.

`watch` keeps the same order and checks as `sync`: the relay's replay ends at a boundary, and
later commits come from the same ordered log, so nothing is skipped or repeated. Live events
are verified and committed locally before they print. When the connection drops, the network
changes or the relay restarts, `watch` reconnects after 1, 2, 4… seconds up to one minute and
resumes from the last local sequence. Reaching the boundary resets the delay. After 15 minutes
without reaching it, `watch` exits and keeps the local copy and drafts. A rollback or divergence
quarantines the thread and stops instead of retrying. A refusal, a full quota or a post that
fails verification also stops at once. Only a lost connection is retried. A new membership epoch
reconnects to fetch its keys. Drafts are sent when `watch` connects or reconnects; run `sync`
to send one queued while it is running. Under `--stdio`, `watch` runs once and exits on a drop.

### Remote relays over SSH

```sh
mallee relay remote add lab relay@relay.example.net
mallee relay login ada --remote lab
mallee relay watch lab/demo --remote lab
```

| Command | Does |
| --- | --- |
| `mallee relay remote add <name> <ssh-target> [--command <cmd>]` | Connect once, read the relay's greeting and pin its origin under `<name>`. `--command` replaces the default remote command, `mallee relay serve --stdio`. Prints the origin to compare out of band. |
| `mallee relay remote list` | Print each name, SSH target and pinned origin. |
| `mallee relay remote remove <name>` | Forget a remote. Remove and add it again to pin a new origin. |

`--remote <name>` works on every command that talks to a relay and replaces `--stdio`.
It runs `/usr/bin/ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ForwardAgent=no
-o ClearAllForwardings=yes -o ControlMaster=no -o ControlPath=none -o ForwardX11=no
-o PermitLocalCommand=no` with keepalives, so the host key must already be in `known_hosts`,
nothing is prompted, and no agent, port or display is forwarded. Settings in `~/.ssh/config`
cannot turn on a shared connection or a local command. Host aliases there still work. A greeting from any
other origin ends the connection before a credential is sent. `remotes.json` in the private
relay directory holds names, SSH targets, commands and origins, never a password, token or key.
It must be a regular file with mode 0600, and a link or an invalid entry is refused.
On the relay host, restrict the service user's keys to the relay command, for example
`restrict,command="mallee relay serve --stdio" ssh-ed25519 …` in `authorized_keys`.

Try both ends locally with disposable credentials. To try SSH by hand, replace just the server
command before `<"$d/requests"` with `ssh -T host mallee relay serve --stdio` on a private
test host. Point the remote command at its own scratch data directory too. The FIFO carries
requests and the pipe carries replies. Password prompts use the controlling terminal.
Client status goes to stderr in this mode.

```sh
(
  set -eu
  umask 077
  d=$(mktemp -d)
  export XDG_DATA_HOME="$d"
  trap 'mallee relay logout --local --forget-all-devices 2>/dev/null || true; rm -rf "${d:?}"' EXIT
  mkfifo "$d/requests"
  relay_exchange() {
    mallee relay serve --stdio <"$d/requests" | mallee relay "$@" --stdio >"$d/requests"
  }
  relay_exchange signup ada
  relay_exchange login ada
  relay_exchange whoami
  relay_exchange roster fingerprint
  printf 'Confirm your own fingerprint: '
  read -r fingerprint
  relay_exchange roster init "$fingerprint"
  relay_exchange org create lab
  relay_exchange thread create lab demo
  relay_exchange membership init lab demo
  printf demo | mallee relay review lab/demo   # who reads it, and a code
  read -r code
  printf demo | mallee relay post lab/demo --review "$code"
  relay_exchange sync lab/demo
  mallee relay read lab/demo
  relay_exchange logout --forget-device
)
```

### Reading, reviewing and handing off

These commands only read the local copy and the OS keychain. None of them contacts the
relay, sends to an agent, answers a prompt or writes to a terminal other than its own
stdout. Every shown text is verified and decrypted first, then stripped of escape
sequences (CSI, OSC, DCS and the like), C0 and C1 controls other than newline and tab, and
bidirectional overrides. A post that fails verification shows why and none of its bytes.
Add `--json` for the same as JSON (`mallee::relay::ui`).

| Command | Does |
| --- | --- |
| `mallee relay threads` | The sidebar: every local thread with its sequence, unread count, epoch, queued and held drafts, and `frozen` (this device is not in the latest signed epoch), `quarantined`, `wrapping key missing` or `unverified` badges. If only this device's wrapping key is missing from the OS keychain, the counts still show, unverified, and no post opens. If the keychain itself is locked or holds no session, this and every command below except `view` stops with an error, because the session names the local copy. |
| `mallee relay show <log>` | The reader: verified posts with author, epoch, the author device's fingerprint and `new`, `locked` (sealed before this device joined) or `rejected` badges. Marks them read up to the first rejected post, and leaves a quarantined thread unread. |
| `printf … \| mallee relay review <log>` | Shows what publishing stdin would do: the epoch, every recipient device's full 64-hex fingerprint, the byte count and the sanitized text, plus a review code. `--json` adds `since`: the devices added and removed since this device's last post, or null before the first. Queues nothing. |
| `printf … \| mallee relay post <log> --review <code>` | Queues stdin only if the text and the signed audience still match that review. Otherwise it refuses and asks for a new review. |
| `mallee relay drafts <log>` | Queued drafts with their text. A draft queued before an audience change is `HELD`, listing the devices it would newly reach and no longer reach. Check them with `membership list`, then run `membership confirm`. |
| `mallee relay handoff <log> <seq> --agent <agent> [--provider <provider>]` | Prints one verified post as a bounded excerpt (2,000 characters, 40 lines) for a local agent: a header saying it is another person's text and not an instruction, then every line quoted with `> `. Nothing is sent; paste it yourself. Locked, rejected and missing posts and quarantined threads are refused. |
| `mallee relay org audit lab \| mallee relay view` | One sanitized line per relay JSON record (audit, devices, members, `membership list`), with times in UTC and fingerprints whole in groups of four for comparison over another channel. |

An embedding client that delivers a handoff calls `Handoff::check` with the agent's
current thread and whether a question or permission prompt is waiting, right before
delivery. It refuses while a prompt is waiting and when the thread changed since the
excerpt was prepared. Deliver the excerpt as literal pasted text, never as keystrokes.

### Self-hosted operations and restore drill

Run `mallee relay ops ...` on the host that owns the server store (`$XDG_DATA_HOME/mallee/relay/relay.db`). Every command validates arguments before touching disk and prints a JSON summary to stdout. Commands that open the local store (`backup`, `export`, `delete`, `migrate export`, `migrate import`, `stats`) require a non-symlinked user-owned `mallee/` parent (`mode & 0o022 == 0`), a `0700` `relay/` directory, and a regular `relay.db` file. Output-writing commands (`backup`, `export`, `migrate export`) refuse existing destinations, symlinks, and group/world-writable parent directories, and write `0600` files. `restore` validates that `<src>` is a regular non-symlinked non-WAL snapshot without a sibling `-wal` file before touching the fresh `0700` target directory. `migrate verify` runs offline without opening a local relay store and refuses symlinked bundle files.

| After `mallee relay ops` | Effect |
| --- | --- |
| `backup <dest>` | Stage a consistent online SQLite snapshot (`VACUUM INTO`) inside the relay's own verified `0700` directory, verify `PRAGMA integrity_check`, schema and foreign keys, publish atomically as a new `0600` file, and print `origin`, `schema`, `bytes`, `sha256` and `elapsed_ms`. |
| `restore <src> [--into <dir>]` | Validate integrity, schema, foreign keys and non-WAL self-contained format, restore into a fresh `0700` directory (`<dir>/mallee/relay/relay.db` when `--into` is set, or the active root when fresh), enable WAL, delete **all** restored `sessions` and ephemeral `presence` rows so every client must re-authenticate, keep retired devices and frozen threads present in the snapshot retired/frozen, and report `origin`, `schema`, `bytes` and `elapsed_ms`. Post-backup revocations, retirements, freezes or deletions are not in an older snapshot — compare signed checkpoints and roster heads before resuming. |
| `export <org> <dest>` | Export one organization's metadata and ciphertext envelopes (`members`, `devices`, `groups`, `threads`, `thread_membership_events`, `thread_events`, `org_audit`, plus `archived_source_origin` for imported archives) as deterministic JSON with a SHA-256 digest (`0600`). Never exports password hashes, session digests, recovery verifiers or other organizations. |
| `delete account\|org\|thread <target> --confirm <target>` | Delete the target's rows in one transaction, revoke affected sessions, record a permanent domain-separated SHA-256 tombstone blocking name reuse, leave other organizations intact, and run `VACUUM` + `PRAGMA wal_checkpoint(TRUNCATE)` so removed ciphertext and metadata are scrubbed from `relay.db` and `relay.db-wal`. Refuses to delete an account that is the sole remaining owner of any organization. Account deletion preserves surviving organizations' `org audit` entries (their action payloads and device key) under an anonymized `deleted:<8-hex>` actor marker. If `VACUUM` or WAL truncation fails while another worker is active, retrying the same command after stopping workers recognizes the tombstone and completes the scrub. |
| `migrate export <org> <dest> --key <key-file> --target-origin <origin>` | Acquire the single-writer lock, atomically freeze all threads in `<org>` on the source relay to cut over writes, enforce the 64 MiB bundle size cap, and export an Ed25519-signed bundle (`0600`) binding `(source_origin, target_origin, org, manifest_sha256, signer_pubkey, issued_at)` between distinct authorities. `--key` must be a non-symlinked `0600`/`0400` file owned by the relay user. |
| `migrate verify <bundle> --signer <hex-pubkey>` | Verify offline the Ed25519 manifest signature, bundle SHA-256 digest, single-org isolation, full signed thread membership chains, `PostEnvelope` outer signatures and epoch membership, checkpoint chains, and `org_audit` action schemas. |
| `migrate import <bundle> --signer <hex-pubkey>` | Verify and import into the matching target authority under a single-writer lock as a **verified read-only archive** (`archived_orgs` preserves `source_origin`, all threads are frozen, and migrated accounts are locked as `!migrated` with zero imported passwords or sessions). Refuses conflicting or tombstoned org/account/thread names. Inspect/export the archive with `ops export`; active participation on a new authority requires fresh participant enrollment and re-keying because an operator cannot forge participant Ed25519 signatures for a new origin. |
| `stats` | Print `origin`, `schema`, `db_bytes`, `wal_bytes` and counts of live `accounts`, `orgs`, `archived_orgs`, `groups`, `threads`, `events` and `active_sessions`. |

## Settings

| Command | Does |
| --- | --- |
| `mallee layout show \| check \| test \| undo` | The layout |
| `mallee layout set <key> <value> …` | Change it |
| `mallee keys [show \| check]` | Key bindings |
