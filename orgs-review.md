# Mallee relay · device proof, organizations and groups

[Local review](review.txt) · [reading path](path.json) · [checklist](checklist.txt) · [merged note](plan.md) · [login proof](../login/restacked/README.md) · [#49 and #50 findings](../stack.md)

Run `python3 /tmp/relay-proof/orgs/verify.py` from the worktree for the [offline check](verify.log). It needs no credentials and contacts no hosts. The local stack is `relay-login` at `8d706f7`, then `relay-orgs` at `a0b3887` and `0e3fff1`. Both reviewed patches match those commits exactly. Nothing was pushed.

## What the SSH run established

[Terminal recording](live.cast) · [transcript](live.txt) · [redacted wire](live-wire.jsonl) · [scenario](live.py) · [pipe coordinator](harness.py) · [Linux build](linux.log)

On box and fedora the same SHA-256-verified Linux build ran in private temporary directories. The coordinator joined the remote clients to `mallee relay serve --stdio` on box with paired SSH pipes. It checked host keys, disabled forwarding, prompted through private terminals with echo off, and kept secrets in memory. Each exchange opened a fresh server process against the same SQLite database. No system install or SSH configuration changed.

- Ada owned lab on box. Ben administered lab from fedora. Cam on fedora was a lab member and also owned studio. Both organizations had a backend group and a weekly thread. Three independent account IDs, verifiers, device keys and session digests were checked.
- Membership by itself, an unapproved key and an admin role alone all failed to open lab/weekly. After Ben shared it with backend, Cam received event 1, queued two posts and a duplicate without a relay stream, fetched event 2 and published 3 and 4 in order. Dropping the receipt for 5 caused one replay and no repeat append.
- Ben removed Cam from backend. The next sync returned `forbidden` at read, with no append sent, no body or head returned, the original copy intact and one unsent draft. Cam still posted to studio/weekly at sequence 1 using the same event ID as in lab. A separate direct grant let Cam publish the held draft at 6. Both clients and the relay matched all six bodies exactly, with zero pending rows and clean integrity and foreign key checks.
- Withdrawing a device approval, revoking lab sessions, and removing membership each blocked access. A fresh sign-in reused the same key after revocation. Studio stayed usable. Ada and Ben saw the same 18 successful lab changes, in order, with no failed actions in the audit.
- 587 redacted frames on 86 SSH client/relay pairs, 79 per-pipe proofs and 18 refusals. Three final logouts, zero server sessions, zero revoked session rows, all three client slots cleared. Both temporary roots were removed and their absence checked. Public test keys are visible in the transcript. Passwords, session tokens, signing secrets and signatures are absent.

## Commit and finding map

| Finding or requirement | Local commit | Check |
| --- | --- | --- |
| A login or token replay must prove this device on this pipe. No resumable credential on abandoned proof. | [a0b3887](device-commit.patch) | `a_session_requires_proof_from_its_original_device_on_each_pipe`, `an_abandoned_or_failed_enrollment_never_issues_a_resumable_session` |
| Missing device keys, key-list corruption and partial saves must fail safely. Keep keys across ordinary logout. | a0b3887 | `a_missing_device_key_prevents_local_access_and_sends_nothing`, [native lifecycle](os-test.log), [corrupt entry](corrupt.log), [concurrent sign-in and logout](keychain-races.log) |
| Cross-org overlap, group removal and direct grants. No implicit read from role. | [0e3fff1](org-final.patch) | `two_orgs_and_group_removal_cut_off_an_open_pipe_and_keep_the_offline_draft`, `access_is_the_union_of_grants_and_rejoining_restores_none_of_them`, `losing_the_last_group_grant_interrupts_an_in_progress_replay` |
| Members cannot share, admins cannot control privileged accounts, and concurrent departures leave an owner. | 0e3fff1 | `members_cannot_administer_or_share_even_their_own_threads`, `an_admin_cannot_promote_a_member_or_disable_an_owner_or_peer`, `concurrent_owner_departures_leave_an_approved_owner` |
| Opus found lost co-owner keys could not be contained. A stale spare and repeated revocations could still lock someone out in the first revision. Require a different active approved key with a post-revoke login and protect a 15-minute recovery window. | 0e3fff1 | `a_coowner_can_contain_a_lost_device_without_stripping_ownership`, `coowner_revocations_allow_time_to_recover` · [before](coowners-red.log) · [after](coowners-expiry.log) |
| Gemini found bad CLI forms touched storage before syntax validation and identified missing upgrade coverage. Parse the entire management command first and exercise schemas 2 and 3. | 0e3fff1 | `malformed_org_commands_fail_before_keychain_or_local_database_access`, `management_cli_keeps_the_scope_and_target_on_the_wire`, `upgrading_a_device_store_keeps_bound_sessions_without_reassigning_the_old_log` |
| Self-review found a password login waiting for key proof could escape revocation. The login now records the revocation generation before verification. | 0e3fff1 | `a_password_login_waiting_for_device_proof_cannot_outlive_org_revocation`, `revocation_is_limited_to_one_organization_and_all_current_sessions_of_the_member` · [before](regressions-red.log) · [after](regressions-green.log) |
| Actions and audit rows must succeed together. Recheck authorization on each page. | 0e3fff1 | `an_audit_failure_rolls_back_the_change_and_successes_page_in_sequence`, [native account switching and 69-row audit](native.log) |

The device review also corrected the upgrade instructions and cleanup when a revoked local session meets a corrupt key list. The organization docs clarify that admins need an owner to step down and grants can be changed without taking away management rights. Device inspection requires an approved key. Both helpers rechecked the final changes.

- Device reviews by [Claude Opus](device-claude.txt) and [Agy Gemini](device-agy.txt), [Opus recheck](device-claude2.txt), [Gemini recheck](device-agy2.txt), [Opus final](device-claude3.txt), [Gemini final](device-agy3.txt).
- Organization reviews by [Opus](org-claude.txt) and [Gemini](org-agy.txt), [Opus recheck](org-claude2.txt), [Gemini recheck](org-agy2.txt), [Opus final](org-claude3.txt), [Gemini final](org-agy3.txt).

## Local checks and upgrades

- [Device tip](device-tip.log) passed 474 workspace tests. [Organization tip](final-ci.log) passed 490 workspace tests including 65 relay integration tests, plus both opt-in native tests and 22 Python checks across the five CI suites. [Documented FIFO example](docs.log) ran inside a private PTY. [Clippy](clippy.log) completed with existing unrelated warnings. [Focused rustfmt and whitespace checks](format-check.log) passed. The workspace as a whole differs from default rustfmt, including untouched crates. No project-wide reformat was applied.
- [Fifteen single changes](mutations.log) in an isolated git archive all failed their expected assertions. [Baseline](mutation-baseline.log) and [restored](mutation-restored.log) passed. The [script](mutate.py) records one log per change.
- [Linux migration](linux-upgrade.log) used all three checked binaries on box. Schema 2 cleared unbound sessions. Schema 3 kept the device-bound login and original key. Both preserved the account, archived old history and drafts, refused downgrade and started the new scoped log at 1. The separate third scratch root was removed and checked.
- [macOS migration](mac-upgrade.log) passed from both prior builds after signing out with the original executable. For schema 3 this trial explicitly forgot the disposable key, so the new sign-in created another. In an [earlier ad hoc signed development build trial](check-upgrades.log), the new executable timed out trying to use the old executable's Keychain session. Only the uniquely matched slot created in that test and trusted by that exact prior test executable was [deleted and checked](slot-cleanup-cli.log). Uninterrupted macOS Keychain access across differently signed development builds is unproven. Do not discard a real approved key to work around an authorization prompt.

## Limits

Synthetic data only. Credentials, server-side grants and audit do not provide end-to-end encryption. A server operator or an admin who adds themselves can see submitted bytes today. Offline copies cannot be recalled. Restoring access and syncing can publish retained drafts. Require independent verification of devices and membership changes, recovery, rotation on audience loss and encryption before a real post.
