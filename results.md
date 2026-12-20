# Mallee naming rebase

Local branch agent-names · 5897dc98fea7f8484cabae4692088ae66f022ee7
Base origin/main · b290c182d1b23feca38c3bdbe473139c728e00c3
The 19 commits from acb0a4f were replayed in order. The worktree is clean. No push or PR.

## Integration

The pane data carries both the live name and the host’s machine and start time. The project still owns its SSH pane even when its checkout path is remote. A replacement launched by koala keeps the selected project, active board assignments and child relationships. Phone answers continue to use the exact pane and current prompt.

All 34 files unique to #51 match upstream. All 12 files unique to the naming stack match acb0a4f. Inspected the nine shared files. No iOS or design files changed in the stack.

## Results

- [437 Rust tests passed](workspace-5897dc9.log) with cargo test --workspace --locked.
- [8 layout groups passed](layout-5897dc9.log) with target/debug/mallee layout test using current and sample settings.
- 30 naming probes passed across [claims and upgrade](claims-5897dc9.log), [delivery](delivery-5897dc9.log) and [switches](switch-5897dc9.log).
- [26 phone hooks and koala checks](phone-5897dc9.log) passed including discovery, exclusive ownership, reconnects and stale prompts.
- 8 additional host checks passed across [rename and answer routing](phone-names-5897dc9.log) and [coordinator handoff](koala-switch-5897dc9.log).
- [13 standalone terminal](standalone-5897dc9.log) and [47 project terminal](projects-5897dc9.log) checks passed.
- [Threads, context, agent and serve](integration-5897dc9.log) passed.
- [Wording and scope audit](audit-5897dc9.log) passed. No restricted wording was introduced. Four substring matches are unchanged parts of SwiftNIO callback identifiers in #51.
- git diff --check origin/main..HEAD passed. [Commits](commits.txt) and [range comparison](range-diff.txt).

[Sidebar](after-sidebar.png) · [Inbox](after-inbox.png) · [46 columns](after-narrow.png) · [Nested board](after-nested.png)

Checked the host and its local protocol with isolated terminals, scripted agents and simulated remote labels. No real SSH device or iPhone was used. [Swift display and lookup note](phone-handoff.txt) [sent to s120](phone-handoff-sent.txt) for phone-live-koala.
