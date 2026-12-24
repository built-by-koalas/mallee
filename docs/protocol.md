# Threads without a terminal pane

**Off by default for every agent, including Claude.** Ordinary threads start in terminal panes. Claude’s existing stream is available by explicit opt-in for local helpers. The new ACP and codex connections remain gated even when listed in `tui.toml`. The following describes development tests.

The experimental connection uses JSON-RPC over stdio for ACP v1 (grok, opencode and agy) and the codex app server. Claude uses stream-json. A local thread has its own process group and stream directory. Remote threads and pi use panes.

## Stand-in measurements

Measured on 8-CPU Linux containers against tmux panes using a made-up **stand-in agent** (Python, release build of `062-acp`, one run per setup; real agents' own startup and thinking time come on top):

| One thread (median, stand-in agent) | Pane | Protocol (watched home) | Protocol (polled home) |
| --- | --- | --- | --- |
| Start → first words readable | 1651 ms | 64 ms | 226 ms |
| Message sent → agent has it | 121 ms | 12 ms | 95 ms |
| Agent replied → readable | 9 ms | 8 ms | 6 ms |
| Answer pressed → agent has it | not measured | 14 ms | 77 ms |

| 100 threads (stand-in agent) | Pane | Protocol (watched home) | Protocol (polled home) |
| --- | --- | --- | --- |
| `mallee sub list --all` (at rest / 8 at work) | 853 / 899 ms | 155 / 170 ms | 168 / 182 ms |
| CPU at rest, nothing looking | 0.0% | 0.0% | 1.3% |
| CPU, 8 at work, nothing looking | 2.4% | 0.5% | 1.9% |
| CPU at rest, Mallee's screen open | 9.4% | 9.5% | 14.0% |
| CPU, 8 at work, Mallee's screen open | 10.3% | 10.1% | 14.8% |
| Processes (100 are the agents) | 101 | 300 | 300 |
| Memory without the agents (PSS) | 5 MB | 23 MB | 23 MB |

A watched home uses filesystem notifications. On a polled home the holder checks for changes periodically. The faster starts came with more processes and higher memory use in these tests.

## Reviewing a request

The experimental cards use the agent’s structured request. Check the command, working folder, reason when supplied, and any file changes. Choose an answer explicitly. A request that changes needs a fresh review.

Incomplete requests, unsupported actions and some mode changes can only be refused. A generic request with all fields visible may allow a single use. Secret questions from codex offer Skip. A card can only cover actions the agent actually asks about. In development trials, Grok sometimes ran commands and wrote files without asking.

## Moving a test thread

When an experimental thread is idle, `mallee sub terminal <name>` requests an interactive terminal. Where supported, `mallee sub back <name>` requests a return to the protocol. The gate still applies. Use `mallee sub read` for a thread with no terminal screen.

Support varies by agent. In particular, agy cannot resume a held mode over ACP, and the local bridge socket can prevent opening a codex terminal. A successful test with a stand-in does not establish how a real agent handles permissions.
