"""Validate and summarize run-fork.ps1 output; optionally archive all raw rows."""
import argparse
import itertools
import json
import statistics
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("directory", type=Path)
parser.add_argument("--archive", type=Path)
args = parser.parse_args()
environment = json.loads((args.directory / "environment.json").read_text(encoding="utf-8-sig"))
samples = ["key-state", "ascii-preedit", "han-preedit", "ten-candidates", "large-han-commit"]
strategies = ["fork-fresh", "fork-reused-scratch", "policy-utf8", "policy-utf16"]
operations = ["receive-consume", "encode-consume-cached", "encode-consume-cold"]
expected = set(itertools.product(samples, strategies, operations, [1, 2]))
expected.update((s, "extra-envelope", "encode-only", 0) for s in samples)
fields = ["sample", "strategy", "operation", "consumers"]
runs = []
for round_number in range(1, environment["repetitions"] + 1):
    data = json.loads((args.directory / f"micro-{round_number}.json").read_text(encoding="utf-8-sig"))
    keys = [tuple(row[k] for k in fields) for row in data]
    if len(keys) != len(set(keys)) or set(keys) != expected:
        raise SystemExit(f"Incomplete or duplicate matrix in round {round_number}")
    for row in data:
        if row["iterations"] != environment["iterations"] or row["ns_per_op"] <= 0:
            raise SystemExit("Invalid sample or iteration count")
    runs.append(data)
summary = []
for key in sorted(expected):
    rows = [next(r for r in run if tuple(r[k] for k in fields) == key) for run in runs]
    result = dict(zip(fields, key))
    for field in ["body_bytes", "allocations_per_op", "allocated_bytes_per_op"]:
        values = {r[field] for r in rows}
        if len(values) != 1:
            raise SystemExit(f"Unstable {field}: {key}")
        result[field] = values.pop()
    times = [r["ns_per_op"] for r in rows]
    result.update(ns_median=statistics.median(times), ns_min=min(times), ns_max=max(times))
    summary.append(result)
print(f"Validated {len(runs)} rounds, {len(expected)} configurations each")
for row in summary:
    if row["consumers"] == 1 and row["operation"] == "encode-consume-cold":
        print(f'{row["sample"]:18} {row["strategy"]:20} '
              f'{row["ns_median"]/1000:8.3f} us '
              f'{row["body_bytes"]:6} B {row["allocations_per_op"]:3g} allocations')
if args.archive:
    args.archive.parent.mkdir(parents=True, exist_ok=True)
    args.archive.write_text(json.dumps({
        "environment": environment, "runs": runs, "summary": summary,
    }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Archived {args.archive}")
