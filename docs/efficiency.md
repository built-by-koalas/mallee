# Measuring subscription efficiency

Run the accounting baseline from the checkout with a built Mallee binary.

```sh
python3 tests/efficiency.py target/debug/mallee fixtures
```

The five cases replay synthetic response records through the real Usage reader in a temporary home. They cover a follow-up, a fresh helper, a failed build with a retry, an independent review and an interrupted handoff. Token totals and coverage are checked against hand sums. The outcomes, durations and speeds here are fixture inputs. These cases test accounting only.

## Measure ordinary work

Choose a single Codex rollout containing response-level usage records. Record the starting and ending Unix seconds, revision and outcome from your checks. Use a task label that contains no private material. Keep the output local.

```sh
python3 tests/efficiency.py target/debug/mallee live "$rollout" \
  --window "$start" "$end" --task "$task" --revision "$(git rev-parse HEAD)" \
  --attempts 1 --outcome pending
```

The window includes the start and excludes the end. Use a completed interval in the last 30 days. The reader copies only measurement fields into disposable files. No model is invoked. The report labels this as a live session window. If multiple tasks shared it, retain it as a session measure. Use `mallee usage --tasks` to reconcile known assignments.

Mark a result accepted only after the required checks pass. Use failed, interrupted or pending otherwise. Count the first attempt plus every retry. Rework counts attempts beyond the first. The outcome and number of attempts are supplied by the operator. Speed is the recorded service tier, or unknown. Coverage counts replies with enough information for the cache ratio, among the records actually observed.

Compare like tasks at the same revision, model and speed with the same verification requirements. Keep all retries. Report acceptance, rework and elapsed seconds alongside token deltas. Cache reads are included in the total. A smaller prompt or higher cache share alone cannot establish subscription savings. The report leaves quota delta unknown because account activity can include other sessions.
