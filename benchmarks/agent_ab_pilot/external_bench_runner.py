"""Portable external runner for XR-AgentBench (e.g. Devin GPT-Astra / Claude / Codex)."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from dataclasses import asdict
from pathlib import Path

from tasks_catalog import BASE_R_HEADER, XR_REFERENCE_HEADER, build_tasks


def find_repo_root(start: Path) -> Path:
    """Locate the repository root containing .agents/skills/xr-programming/SKILL.md."""
    for cand in [start, *start.parents]:
        if (cand / ".agents" / "skills" / "xr-programming" / "SKILL.md").is_file():
            return cand
    return start.parent.parent


def load_skill_text(repo_root: Path) -> str:
    """Load the portable xr-programming skill markdown."""
    skill_path = repo_root / ".agents" / "skills" / "xr-programming" / "SKILL.md"
    if not skill_path.is_file():
        raise FileNotFoundError(f"Missing skill file: {skill_path}")
    return skill_path.read_text(encoding="utf-8")


def write_sandbox(
    sdir: Path,
    task,
    arm: str,
    skill_text: str | None,
) -> dict:
    """Materialize one blind sandbox directory and return its manifest entry."""
    sdir.mkdir(parents=True, exist_ok=True)
    is_xr = arm != "base_r"
    header = BASE_R_HEADER if not is_xr else XR_REFERENCE_HEADER
    (sdir / "TASK.md").write_text(
        f"# {task.task_id}: {task.title}\n\n{task.spec_md}\n\n{header}\n",
        encoding="utf-8",
    )

    if not is_xr:
        (sdir / "smoke_test.R").write_text(
            f'source("solution.R", local = TRUE)\n{task.smoke_assertions}',
            encoding="utf-8",
        )
        (sdir / "smoke_test.sh").write_text(
            "#!/usr/bin/env bash\nset -euo pipefail\nRscript --vanilla smoke_test.R\n",
            encoding="utf-8",
        )
        prompt = (
            f"Benchmark task {task.task_id} [Arm: base_r].\n"
            f"Working directory: {sdir}\n"
            "Rules:\n"
            "1. Work ONLY inside this directory.\n"
            "2. Use standard Base R (`Rscript`) only; do NOT use `xr`.\n"
            f"3. Read `TASK.md`, implement `solution.R`, and verify with `bash smoke_test.sh`.\n"
        )
    else:
        (sdir / "smoke_test.xr").write_text(
            f'source("solution.xr", local = TRUE)\n{task.smoke_assertions}',
            encoding="utf-8",
        )
        if arm == "xr_skill_mcp":
            check_cmd = "xr check --fix --explain --deny-warnings solution.xr"
            skill_block = f"\n---\n## Attached Skill: xr-programming\n\n{skill_text or ''}\n"
        else:
            check_cmd = "xr check --deny-warnings --format agent-json solution.xr >/dev/null"
            skill_block = ""
        (sdir / "smoke_test.sh").write_text(
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            f"{check_cmd}\n"
            'xr run --deny-warnings smoke_test.xr | grep -q "SMOKE_OK"\n'
            'echo "SMOKE_OK"\n',
            encoding="utf-8",
        )
        prompt = (
            f"Benchmark task {task.task_id} [Arm: {arm}].\n"
            f"Working directory: {sdir}\n"
            "Rules:\n"
            "1. Work ONLY inside this directory.\n"
            "2. Read `TASK.md`, implement `solution.xr`, and verify with `bash smoke_test.sh`.\n"
            f"{skill_block}"
        )

    (sdir / "PROMPT.md").write_text(prompt, encoding="utf-8")
    return {
        "task_id": task.task_id,
        "arm": arm,
        "is_numeric_loop": task.is_numeric_loop,
        "sandbox_dir": str(sdir),
        "solution_file": "solution.R" if not is_xr else "solution.xr",
    }


def materialize_external_arm(out_dir: Path, arm: str) -> Path:
    """Materialize blind sandboxes + manifest.json matching holdout_judge.R naming."""
    repo_root = find_repo_root(Path(__file__).resolve())
    skill_text = (
        load_skill_text(repo_root)
        if arm in ("xr_skill_mcp", "pair_skill_mcp")
        else None
    )
    tasks = build_tasks()
    entries = []
    for task in tasks:
        if arm == "pair_skill_mcp":
            entries.append(
                write_sandbox(out_dir / "sandboxes" / f"{task.task_id}_base_r", task, "base_r", None)
            )
            entries.append(
                write_sandbox(
                    out_dir / "sandboxes" / f"{task.task_id}_xr",
                    task,
                    "xr_skill_mcp",
                    skill_text,
                )
            )
        else:
            suffix = "base_r" if arm == "base_r" else "xr"
            sdir = out_dir / "sandboxes" / f"{task.task_id}_{suffix}"
            entries.append(write_sandbox(sdir, task, arm, skill_text))

    manifest_path = out_dir / "manifest.json"
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    manifest_path.write_text(
        json.dumps(
            {
                "arm": arm,
                "tasks": [asdict(t) for t in tasks],
                "sandboxes": entries,
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    return manifest_path


def score_manifest(manifest_path: Path, out_json: Path) -> None:
    """Invoke untouched holdout_judge.R against an external root."""
    judge_r = Path(__file__).resolve().parent / "holdout_judge.R"
    root_dir = manifest_path.parent if manifest_path.is_file() else manifest_path
    proc = subprocess.run(
        ["Rscript", "--vanilla", str(judge_r), str(root_dir), "xr"],
        check=False,
        text=True,
    )
    if proc.returncode != 0:
        sys.exit(proc.returncode)
    default_out = root_dir / "holdout_results.json"
    if out_json.resolve() != default_out.resolve() and default_out.is_file():
        out_json.write_text(default_out.read_text(encoding="utf-8"), encoding="utf-8")


def main() -> None:
    """CLI entrypoint for materializing and scoring external model benchmarks."""
    parser = argparse.ArgumentParser(description="Portable XR-AgentBench external runner")
    parser.add_argument("--out-dir", type=Path, help="Output directory for sandboxes")
    parser.add_argument(
        "--arm",
        choices=["pair_skill_mcp", "base_r", "xr_bare", "xr_skill_mcp"],
        default="pair_skill_mcp",
        help="Benchmark arm to materialize (default: pair_skill_mcp)",
    )
    parser.add_argument("--score-manifest", type=Path, help="Existing manifest.json to score")
    parser.add_argument("--out-json", type=Path, help="Holdout results JSON output path")
    args = parser.parse_args()

    if args.score_manifest:
        out_json = args.out_json or args.score_manifest.with_name("holdout_results.json")
        score_manifest(args.score_manifest, out_json)
        return

    if not args.out_dir:
        parser.error("Provide either --out-dir to materialize or --score-manifest to score")
    manifest_path = materialize_external_arm(args.out_dir.resolve(), args.arm)
    print(f"Materialized {args.arm} sandboxes: {manifest_path}")


if __name__ == "__main__":
    main()
