# Mallee relay · findings, commits and checks

The [combined offline check](verified-stack.log) covers the four local branches. The original store was `a9b53b2` and the original client was `952b477`. The first [login handoff](login/README.md) was delivered at `38ba7ad` before the review fixes below.

## #49 and #50

The published heads remain ancestors. The new heads can be reviewed with `git diff 6246298..relay-store` and `git diff relay-store..relay-log`. Nothing was pushed.

| Finding | Commit | Regression check |
| --- | --- | --- |
| #49 digest domain, full length, log binding, null and malformed checkpoint | 8bdc082 | checkpoints_bind_the_log_and_require_exact_lowercase_hex |
| #49 schema marker and mismatch before greeting | 8bdc082 | incompatible_databases_are_refused_before_the_greeting |
| #49 WAL mode result and first-open race | 1477a5a | wal_must_actually_be_active, first_openers_agree_on_one_versioned_wal_store |
| #49 UID, unsafe parent, relative roots, links, no mutation of unknown stores | 1477a5a | private_mode_alone_cannot_authorize_another_owners_directory, refuse_relative_and_symlinked_data_roots_before_creating_a_store, refuse_a_writable_parent_and_leave_unknown_journal_modes_alone |
| #49 escaped 128-byte IDs, oversized and control characters | 1477a5a | worst_case_escaped_ids_fit_with_a_full_body_and_bad_ids_are_refused |
| #50 merge updated #49 contract | 2ecc86e | full integration suite on wire v2 |
| #50 concurrent publication to a restore | 0eed749 | a_concurrent_sync_must_recheck_the_new_prefix_before_publishing_to_a_restore |
| #50 missing interior sequence | 0eed749 | an_interior_gap_stops_sync_before_any_post_or_partial_offline_read |
| #49 suggestion for the client first introduced in #50, versioned client DB and side-effect free read | 0eed749, 6b86f87 | reading_a_missing_copy_creates_nothing_and_a_wrong_version_is_refused, missing_copy_fast_path_refuses_shared_directories_and_dangling_links |
| #50 FIFO lookup | 0eed749 | fifo_selection_uses_the_log_and_ticket_index_without_a_sort |
| #50 collision retains bytes and allows replay, including an intervening writer | 08d851a, 6b86f87 | a_peer_id_collision_preserves_the_draft_and_does_not_freeze_replay, a_retired_id_cannot_be_requeued_with_different_bytes, a_conflict_after_catch_up_fetches_the_winner_before_returning |
| #50 insert and draft retirement rollback | 08d851a | a_failed_outbox_delete_rolls_back_the_local_event_insert |
| #50 bounded batches and invalid endings | 95600fc, 6b86f87 | a_failed_replay_batch_keeps_the_last_whole_prefix_and_resumes_once, a_bad_replay_terminator_cannot_commit_the_buffered_batch |

The two SIGKILL trials were **after visible commits**. The first stopped the relay after it emitted a receipt and before the coordinator delivered it. The second stopped the client after its local replay commit and before delivery of its next append. The separate SQLite trigger in the rollback test aborts a deletion inside the transaction. It proves rollback of the insert and retention of the draft. No process was killed inside a commit.

## Login and restack

| Finding | Commit | Regression check |
| --- | --- | --- |
| Anonymous log access, expired sessions and stale credentials on an open pipe | 38ba7ad | `anonymous_log_operations_are_refused_without_disclosing_the_head`, `expired_sessions_cannot_identify_append_or_replay_even_on_an_open_pipe`, [five mutation results after restack](login/restacked/mutations.log) |
| Logout when a relay is gone, duplicate login before a password prompt and deletion racing a replacement login | 38ba7ad | `native_keychain_cli_lifecycle`, [concurrent sign-in and delayed logout](login/keychain-races.log) |
| Session bounds, offline expiry and the failed-attempt cooldown | 38ba7ad | `expired_local_identity_cannot_read_or_queue_offline`, `attempts_across_workers_are_limited_and_the_window_expires` |
| Password input from different keyboards | 38ba7ad | `password_length_and_login_use_normalized_unicode` |
| Combine the reviewed log with account tables and a single versioned store initialization | f0560a4 | [schema and protocol checks, signed-in SSH replay](login/restacked/f0560a4/verify.log) |
| Signed-out commands could create a local store | 8d706f7 | `a_signed_out_cli_does_not_create_a_local_copy_or_relay`, [before](login/restacked/missing-red.log) and [after](login/restacked/missing-green.log) |

## Devices and organizations

The [organization report](orgs/README.md) maps each finding to its test for `a0b3887` and `0e3fff1`. It covers failed enrollment and keychain saves, cross-organization isolation, group removal, owner protection, revocation during a pending device proof, CLI validation, migration and audit rollback. The [SSH transcript](orgs/live.txt) and [verification](orgs/verify.log) record the two-organization run.
