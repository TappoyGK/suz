#!/usr/bin/env python3
"""Compare identical fact-analysis workloads with a Git revision, without CI timing gates."""
import argparse
import hashlib
import io
import json
import platform
from pathlib import Path
import shutil
import statistics
import subprocess
import tarfile
import tempfile


def command(args, cwd):
    result = subprocess.run(args, cwd=cwd, text=True, capture_output=True)
    if result.returncode:
        raise RuntimeError(f"{args!r}\n{result.stdout}{result.stderr}")
    return result.stdout.strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, help="Git revision to compare")
    parser.add_argument("--output", type=Path, help="write the complete JSON measurement")
    parser.add_argument("--samples", type=int, default=7, help="timed checks per process (default: 7)")
    parser.add_argument("--suite", choices=["standard", "branch-exclusions"], default="standard",
                        help="workload family (default: standard)")
    args = parser.parse_args()
    if args.samples < 1:
        parser.error("--samples must be positive")
    root = Path(__file__).resolve().parent.parent
    revision = command(["git", "rev-parse", "--verify", f"{args.baseline}^{{commit}}"], root)
    baseline = Path(tempfile.gettempdir()) / "suz-facts-benchmark" / revision
    if not (baseline / "Cargo.toml").exists():
        archive = subprocess.run(["git", "archive", revision], cwd=root, capture_output=True, check=True)
        baseline.mkdir(parents=True, exist_ok=True)
        with tarfile.open(fileobj=io.BytesIO(archive.stdout)) as files:
            files.extractall(baseline, filter="data")
    for relative in ["compiler/examples/facts_bench.rs", "compiler/tests/support/facts_workload.rs"]:
        target = baseline / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root / relative, target)
    for label, directory in [("baseline", baseline), ("current", root)]:
        print(f"Building {label} benchmark", flush=True)
        command(["cargo", "build", "--release", "--locked", "--example", "facts_bench"], directory)
    digest = hashlib.sha256()
    for path in sorted((root / "compiler/src").rglob("*.rs")):
        digest.update(str(path.relative_to(root)).encode())
        digest.update(path.read_bytes())
    report = {
        "baseline": revision,
        "current_head": command(["git", "rev-parse", "HEAD"], root),
        "compiler_source_sha256": digest.hexdigest(),
        "platform": platform.platform(),
        "rustc": command(["rustc", "--version", "--verbose"], root),
        "method": f"release; check_source; warmup at least 3 checks and 100ms then median of {args.samples}; ABBA order; mean of two medians; source generation, startup and C compilation excluded",
        "suite": args.suite,
        "results": [],
    }
    workloads = [(kind, size) for kind in ["same", "chain", "len", "len_if", "assign_if",
                  "store_if", "match", "match_different", "nested_if", "closure"] for size in [2000, 4000]]
    workloads += [("dense", n) for n in [30, 60]] + [("nested_join", n) for n in [16, 32]]
    if args.suite == "branch-exclusions":
        workloads = [(kind, n) for kind in ["exclusions_branches", "exclusions_joins"]
                     for n in [500, 1000, 2000]]
    for kind, count in workloads:
        timings = {"before": [], "after": []}
        for label, directory in [("before", baseline), ("after", root), ("after", root), ("before", baseline)]:
            binary = directory / "target/release/examples/facts_bench"
            timings[label].append(float(command([str(binary), kind, str(count), str(args.samples)], directory)))
        before, after = (statistics.mean(timings[label]) for label in ["before", "after"])
        row = {"kind": kind, "count": count, "before_seconds": before, "after_seconds": after,
               "ratio": after / before, "medians": timings}
        report["results"].append(row)
        print(f"{kind:16} {count:4}: {before*1000:8.3f} -> {after*1000:8.3f} ms ({after/before:.3f}x)", flush=True)
    if args.output:
        args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    else:
        print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
