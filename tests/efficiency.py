"""Replay five accounting cases or measure one explicit window of a local Codex rollout."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import tempfile
import time

from tui_terminal import environment


def measure(binary: Path, records: dict[str, list[dict]], task: str, revision: str, speed: list[str],
            seconds: int, attempts: int, outcome: str, live: bool) -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        home = root / "home"
        sessions = home / ".codex/sessions"
        sessions.mkdir(parents=True)
        for i, entries in enumerate(records.values()):
            meta = dict(type="session_meta", timestamp=entries[0]["timestamp"], payload=dict(id=str(i), cwd=str(root)))
            with (sessions / f"rollout-{i}.jsonl").open("w") as f:
                for item in [meta, *entries]:
                    print(json.dumps(item, separators=(",", ":")), file=f)
        env = environment(home)
        env["PATH"] = "/usr/bin:/bin"
        answer = json.loads(subprocess.check_output([binary, "usage", "--by", "model", "--json"], cwd=root, env=env, timeout=90))
    rows = answer["used"]
    if not rows:
        raise ValueError("No counted replies in this window")
    totals = {k: sum(r.get(k, 0) for r in rows) for k in ("input", "cache_read", "cache_write", "output")}
    tokens = sum(totals.values())
    return dict(source="live session window" if live else "fixture", task=task, revision=revision,
                models=[r.get("model") for r in rows], speed=speed, attempts=attempts, rework=attempts - 1,
                outcome=outcome, accepted=outcome == "accepted", seconds=seconds, token_delta=tokens, counters=totals,
                covered_replies=sum(r["covered_replies"] for r in rows), replies=sum(r["replies"] for r in rows),
                quota_delta=None)


def fixtures(binary: Path) -> list[dict]:
    # Each entry is a thread with one or more responses. Retry and handoff work stays charged.
    cases = [
        ("same-thread follow-up", [[100, 120]], 1, "accepted", 8, 240),
        ("fresh helper", [[100], [200]], 1, "accepted", 12, 320),
        ("failing build", [[100, 80], [140]], 2, "failed", 21, 350),
        ("independent review", [[100], [150]], 1, "accepted", 13, 270),
        ("interrupted handoff", [[100], [70]], 2, "interrupted", 9, 190),
    ]
    reports = []
    for task, threads, attempts, outcome, duration, expected in cases:
        records = {}
        for i, thread in enumerate(threads):
            records[str(i)] = [dict(type="token_usage_record", timestamp=datetime.now(timezone.utc).isoformat(),
                payload=dict(response_id=f"{i}-{j}", model="fixture", usage=dict(input_tokens=n, cached_input_tokens=n // 2,
                             output_tokens=10, total_tokens=n + 10))) for j, n in enumerate(thread)]
        result = measure(binary, records, task, "fixture-v1", ["standard"], duration, attempts, outcome, False)
        assert result["token_delta"] == expected and result["covered_replies"] == sum(map(len, threads)), result
        reports.append(result)
    return reports


def compare_briefs(minimal: list[str], stable: list[str]) -> dict:
    from os.path import commonprefix

    def describe(messages: list[str]) -> dict:
        return dict(bytes=sum(len(m.encode()) for m in messages),
                    shared_prefix_bytes=len(commonprefix(messages).encode()))

    assert len(stable) == len(minimal) >= 2
    return dict(source="offline prompt comparison", minimal=describe(minimal),
                stable=describe(stable), cache_read=None)


def live_window(args: argparse.Namespace) -> dict:
    start, end = args.window
    if not time.time() - 30 * 86400 <= start < end <= time.time() or args.attempts < 1:
        raise ValueError("Choose a completed window in the last 30 days and at least one attempt")
    speed = "unknown"
    speeds = set()
    records = []
    with args.rollout.open() as f:
        for line in f:
            if not line.endswith("\n"):
                continue
            item = json.loads(line)
            payload = item.get("payload", {})
            if item["type"] == "event_msg" and payload.get("type") == "thread_settings_applied":
                speed = payload["thread_settings"].get("service_tier") or "unknown"
            if item["type"] != "token_usage_record":
                continue
            at = datetime.fromisoformat(item["timestamp"].replace("Z", "+00:00")).timestamp()
            if start <= at < end:
                speeds.add(speed)
                records.append(dict(type=item["type"], timestamp=item["timestamp"],
                                    payload={k: payload.get(k) for k in ("response_id", "model", "usage")}))
    if not records:
        raise ValueError("No response-level Codex usage records in this window")
    report = measure(args.binary, {"session": records}, args.task, args.revision, sorted(speeds),
                   end - start, args.attempts, args.outcome, True)
    report["window"] = args.window
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=lambda p: Path(p).resolve())
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("fixtures")
    live = modes.add_parser("live")
    live.add_argument("rollout", type=Path)
    live.add_argument("--window", type=int, nargs=2, required=True)
    live.add_argument("--task", required=True)
    live.add_argument("--revision", required=True)
    live.add_argument("--attempts", type=int, required=True)
    live.add_argument("--outcome", choices=["accepted", "failed", "interrupted", "pending"], required=True)
    args = parser.parse_args()
    print(json.dumps(fixtures(args.binary) if args.mode == "fixtures" else live_window(args), indent=2))
