"""Summarize completed run.ps1 output; Python standard library only."""
import argparse
import json
import statistics
from collections import defaultdict
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("results", type=Path)
parser.add_argument("--archive", type=Path, help="Save a compact, reviewable copy of raw data")
args = parser.parse_args()
root = args.results
environment = json.loads((root / "environment.json").read_text(encoding="utf-8-sig"))
micro = []
pipe = []
for path in sorted(root.glob("*.json")):
    if path.name == "environment.json":
        continue
    data = json.loads(path.read_text(encoding="utf-8-sig"))
    if path.name.startswith("micro-"):
        micro.append({"file": path.name, "rows": data})
    else:
        pipe.append({"file": path.name, **data})
expected = environment["repetitions"]
shared_experiment = environment.get("experiment") == "prost-shared"
case_count = 20 if shared_experiment else 40
if len(micro) != expected or len(pipe) != case_count * expected:
    raise SystemExit(f"Incomplete run: {len(micro)} micro and {len(pipe)} pipe results")
if args.archive:
    args.archive.parent.mkdir(parents=True, exist_ok=True)
    args.archive.write_text(
        json.dumps({"environment": environment, "micro": micro, "pipe": pipe},
                   ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
print("Per-configuration median of run percentiles, not pooled percentiles (us):")
print("| Codec | Text | Clients | Mixed | Direct | Shared | p50 | p99 median | p99 range |")
print("|---|---|---:|---|---|---|---:|---:|---:|")
groups = defaultdict(list)
for row in pipe:
    groups[(row["codec"], row["text_mode"], row["clients"], row["mixed"],row["direct_receive"],row.get("shared_receive",False))].append(row)
for key, rows in sorted(groups.items()):
    p99 = [row["p99_us"] for row in rows]
    p50 = statistics.median(row["p50_us"] for row in rows)
    print(f"| {' | '.join(map(str, key))} | {p50:.1f} | {statistics.median(p99):.1f} "
          f"| {min(p99):.1f}–{max(p99):.1f} |")
print("\nMicro: median ns/op, frame bytes and allocations/op:")
groups = defaultdict(list)
for run in micro:
    for row in run["rows"]:
        if row["sample"] in ("key", "candidates-10", "suggest-units-6144") and (shared_experiment or row["operation"] in (
            "encode-cached", "decode-consume", "decode-consume-aligned", "end-to-end-prepare"
        )):
            groups[(row["sample"], row["codec"], row["text_mode"], row["operation"])].append(row)
print("| Sample | Codec | Text | Operation | ns/op | Bytes | Alloc/op |")
print("|---|---|---|---|---:|---:|---:|")
for key, rows in sorted(groups.items()):
    ns = statistics.median(row["ns_per_op"] for row in rows)
    alloc = statistics.median(row["allocations_per_op"] for row in rows)
    print(f"| {' | '.join(key)} | {ns:.0f} | {rows[0]['frame_bytes']} | {alloc:.0f} |")
