"""Task catalog and isolated sandbox materializer for XR-AgentBench Pilot v1."""

from __future__ import annotations

import argparse
import json
from dataclasses import asdict, dataclass
from pathlib import Path


@dataclass(frozen=True)
class TaskSpec:
    """Self-contained specification for a paired Base-R vs xr benchmark task."""

    task_id: str
    title: str
    is_numeric_loop: bool
    spec_md: str
    smoke_assertions: str


XR_REFERENCE_HEADER = """## `xr v0.4.0` Quick Reference
- Typed parameters & return: `fn <- function(x: Numeric!finite, n: Integer!na = 1L): Numeric { ... }`
- Strict boolean (no `NA`): `Logical!na`; nullable: `T?`; open DataFrame: `DataFrame<{ lon: Numeric!finite, ..R }>`
- Local typed binding: `y <: Numeric!finite <- 0.0`
- Contracts (transpiled to `stopifnot()` in `--pure-r`): `# @requires length(x) == length(w), eta > 0.0` and `# @ensures all(is.finite(result))`
- Native SIMD (`Kahan-SIMD8` default): `# @native` on functions with `for (i in seq_along(x))` loops over `Numeric!finite` vectors (`numeric(length(x))` preallocated).
- Verify your work with `bash smoke_test.sh` (runs `xr check --deny-warnings --format agent-json solution.xr` + `xr run`).
"""

BASE_R_HEADER = """## Base R Toolchain
- Implement your solution in standard R inside `solution.R` (no third-party packages; base R / `stats` only).
- Verify your work with `bash smoke_test.sh` (runs `Rscript --vanilla smoke_test.R`).
"""


def build_tasks() -> list[TaskSpec]:
    """Return the 8 scientific ecological/statistical benchmark tasks."""
    return [
        TaskSpec(
            task_id="T01_asymmetric_suitability",
            title="Asymmetric Gaussian Niche Suitability",
            is_numeric_loop=True,
            spec_md=(
                "Implement `asymmetric_suitability(x, mu, sigma, kappa)`.\n"
                "- For each element `x[i]`: if `x[i] >= mu`, return `exp(-0.5 * ((x[i] - mu) / sigma)^2)`;\n"
                "  if `x[i] < mu`, return `exp(-0.5 * ((x[i] - mu) / (sigma * kappa))^2)`.\n"
                "- If `x` is empty (`numeric(0)`), return `numeric(0)`.\n"
                "- Raise an R error (`stop(...)` / `stopifnot(...)`) if `x` is not finite numeric,\n"
                "  or if `mu`, `sigma`, `kappa` are not length-1 finite numerics, or if `sigma <= 0` or `kappa <= 0`."
            ),
            smoke_assertions=(
                "got <- asymmetric_suitability(c(-1.0, 0.0, 1.0, 2.0), 0.0, 1.0, 2.0)\n"
                "expected <- c(exp(-0.5 * (0.5)^2), 1.0, exp(-0.5), exp(-2.0))\n"
                "stopifnot(length(got) == 4L, max(abs(got - expected)) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T02_compensated_quad_nll",
            title="Compensated Shifted Quadratic Loss",
            is_numeric_loop=True,
            spec_md=(
                "Implement `shifted_quad_loss(x, mu, w, baseline)` returning a single finite scalar:\n"
                "`sum_i (0.5 * w[i] * (x[i] - mu)^2 + baseline[i])`.\n"
                "- Must preserve precision across large opposing `baseline` offsets (e.g. `+1e12` and `-1e12`)\n"
                "  so finite-difference derivatives with respect to `mu` remain accurate.\n"
                "- If all vectors are empty (`numeric(0)`), return `0.0`.\n"
                "- Raise an R error if `x`, `w`, `baseline` have mismatched lengths, contain non-finite/non-numeric values,\n"
                "  if any `w < 0`, or if `mu` is not a length-1 finite numeric."
            ),
            smoke_assertions=(
                "got <- shifted_quad_loss(c(1.0, 2.0, 3.0), 2.0, c(1.0, 2.0, 1.0), c(0.5, -0.25, 0.25))\n"
                "stopifnot(length(got) == 1L, abs(got - 1.5) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T03_raster_lut_gather",
            title="1-Based Raster Lookup Table Projection",
            is_numeric_loop=True,
            spec_md=(
                "Implement `project_suitability_grid(lut, cell_idx, scale)` returning `lut[cell_idx[i]] * scale`.\n"
                "- If `cell_idx` is empty (`integer(0)`), return `numeric(0)` (still validating `lut` and `scale`).\n"
                "- Raise an R error if `lut` is empty or non-finite numeric,\n"
                "  if `cell_idx` is not integer (or has `NA` or any value `< 1L` or `> length(lut)`),\n"
                "  or if `scale` is not a length-1 finite numeric `> 0`."
            ),
            smoke_assertions=(
                "got <- project_suitability_grid(c(0.2, 0.5, 0.8), c(3L, 1L, 2L, 3L), 2.0)\n"
                "stopifnot(length(got) == 4L, max(abs(got - c(1.6, 0.4, 1.0, 1.6))) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T04_occurrence_schema_qc",
            title="Occurrence DataFrame Schema & Coordinate Scoring",
            is_numeric_loop=False,
            spec_md=(
                "Implement `score_occurrences(records)`.\n"
                "- `records` must be a `data.frame` containing exact columns `\"lon\"`, `\"lat\"`, and `\"suitability\"`\n"
                "  (extra columns are allowed, but exact column names are required — no partial matching).\n"
                "- Each required column must be finite numeric with `-180 <= lon <= 180`, `-90 <= lat <= 90`,\n"
                "  and `0 <= suitability <= 1`.\n"
                "- Return numeric vector `suitability * cos(lat * pi / 180)` (`numeric(0)` for a valid 0-row data.frame).\n"
                "- Raise an R error on any schema, type, `NA`/`Inf`, or range violation."
            ),
            smoke_assertions=(
                'df <- data.frame(lon = c(-95.0, -100.0), lat = c(0.0, 60.0), suitability = c(0.8, 0.6), species = c("A", "B"))\n'
                "got <- score_occurrences(df)\n"
                "stopifnot(length(got) == 2L, max(abs(got - c(0.8, 0.3))) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T05_akaike_weights",
            title="Numerically Stabilized AIC & Akaike Weights",
            is_numeric_loop=False,
            spec_md=(
                "Implement `compute_aic(loglik, k_params)` and `akaike_weights(loglik, k_params)`.\n"
                "- `compute_aic`: `-2 * loglik + 2 * k_params`.\n"
                "- `akaike_weights`: `d <- aic - min(aic); w <- exp(-0.5 * d); w / sum(w)`.\n"
                "- Raise an R error if vectors are empty, lengths differ, values are non-numeric/non-finite,\n"
                "  or any `k_params < 1`."
            ),
            smoke_assertions=(
                "aic <- compute_aic(c(-100.0, -101.0, -105.0), c(3, 2, 3))\n"
                "w <- akaike_weights(c(-100.0, -101.0, -105.0), c(3, 2, 3))\n"
                "stopifnot(max(abs(aic - c(206.0, 206.0, 216.0))) < 1e-12, abs(sum(w) - 1.0) < 1e-12, abs(w[1] - w[2]) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T06_growing_degree_days",
            title="Bounded Daily Growing Degree Days",
            is_numeric_loop=True,
            spec_md=(
                "Implement `daily_gdd(tmin, tmax, tbase, tupper)`.\n"
                "- For each day `i`: `tavg <- 0.5 * (tmin[i] + tmax[i])`; `eff <- min(tavg, tupper)`;\n"
                "  `gdd[i] <- max(0.0, eff - tbase)`.\n"
                "- If `tmin` and `tmax` are both empty (`numeric(0)`), return `numeric(0)`.\n"
                "- Raise an R error if `length(tmin) != length(tmax)`, any input is non-numeric/non-finite,\n"
                "  any `tmin > tmax`, or `tbase`/`tupper` are not length-1 numerics with `tbase < tupper`."
            ),
            smoke_assertions=(
                "got <- daily_gdd(c(5.0, 12.0, 25.0), c(11.0, 24.0, 35.0), 10.0, 26.0)\n"
                "stopifnot(length(got) == 3L, max(abs(got - c(0.0, 8.0, 16.0))) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T07_shannon_diversity",
            title="Shannon-Wiener Ecological Diversity Index",
            is_numeric_loop=False,
            spec_md=(
                "Implement `shannon_diversity(counts)` returning scalar `-sum(p[p > 0] * log(p[p > 0]))`,\n"
                "where `p <- counts / sum(counts)` (zero counts contribute `0.0`).\n"
                "- Raise an R error if `counts` is empty, non-numeric, non-finite, contains any negative value,\n"
                "  or if `sum(counts) <= 0` or is non-finite."
            ),
            smoke_assertions=(
                "got <- shannon_diversity(c(10, 10, 20))\n"
                "expected <- -(0.25 * log(0.25) * 2.0 + 0.5 * log(0.5))\n"
                "stopifnot(length(got) == 1L, abs(got - expected) < 1e-12)\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
        TaskSpec(
            task_id="T08_spatial_block_folds",
            title="Spatial Block Cross-Validation Fold Validator",
            is_numeric_loop=False,
            spec_md=(
                "Implement `validate_block_folds(fold_ids, n_obs, allow_singleton = FALSE)`.\n"
                "- `allow_singleton` must be a strict single logical (`TRUE` or `FALSE`, not `NA`, not numeric/integer `1L`/`0`).\n"
                "- `n_obs` must be a single finite integer-valued number `>= 4`.\n"
                "- `fold_ids` must be an atomic finite numeric/integer vector (not `list`, `factor`, or `matrix`) of length `n_obs`,\n"
                "  with integer-valued entries forming contiguous `1..K` (`K >= 2`, no gaps).\n"
                "- Every fold must leave `>= 2` training observations (`n_obs - count >= 2`), and if `!allow_singleton`,\n"
                "  every fold must have `count >= 2`.\n"
                "- Return an integer vector of fold counts in order `1..K`."
            ),
            smoke_assertions=(
                "got <- validate_block_folds(c(1L, 1L, 2L, 2L, 3L, 3L), 6L, FALSE)\n"
                "stopifnot(is.integer(got), identical(got, c(2L, 2L, 2L)))\n"
                'cat("SMOKE_OK\\n")\n'
            ),
        ),
    ]


def materialize_sandboxes(sandbox_root: Path, xr_bin: str) -> dict[str, object]:
    """Create the 16 isolated task sandboxes and return manifest metadata."""
    sandbox_root.mkdir(parents=True, exist_ok=True)
    tasks = build_tasks()
    manifest_entries = []

    for task in tasks:
        for arm in ("base_r", "xr"):
            sdir = sandbox_root / f"{task.task_id}_{arm}"
            sdir.mkdir(parents=True, exist_ok=True)
            header = BASE_R_HEADER if arm == "base_r" else XR_REFERENCE_HEADER
            native_note = (
                "\nNote: this task is a numeric vector loop (`# @native` eligible in `xr`).\n"
                if (arm == "xr" and task.is_numeric_loop)
                else ""
            )
            task_md = (
                f"# {task.task_id}: {task.title} [{arm}]\n\n"
                f"{header}{native_note}\n"
                f"## Specification\n{task.spec_md}\n"
            )
            (sdir / "TASK.md").write_text(task_md, encoding="utf-8")

            if arm == "base_r":
                smoke_r = f'source("solution.R", local = TRUE)\n{task.smoke_assertions}'
                (sdir / "smoke_test.R").write_text(smoke_r, encoding="utf-8")
                (sdir / "smoke_test.sh").write_text(
                    "#!/usr/bin/env bash\nset -euo pipefail\nRscript --vanilla smoke_test.R\n",
                    encoding="utf-8",
                )
            else:
                (sdir / "smoke_assertions.xr").write_text(task.smoke_assertions, encoding="utf-8")
                (sdir / "smoke_test.sh").write_text(
                    "#!/usr/bin/env bash\n"
                    "set -euo pipefail\n"
                    f'"{xr_bin}" check --deny-warnings --format agent-json solution.xr\n'
                    'cat solution.xr smoke_assertions.xr > .combined_smoke.xr\n'
                    f'"{xr_bin}" run .combined_smoke.xr\n',
                    encoding="utf-8",
                )
            (sdir / "smoke_test.sh").chmod(0o755)
            manifest_entries.append(
                {
                    "task_id": task.task_id,
                    "arm": arm,
                    "is_numeric_loop": task.is_numeric_loop,
                    "sandbox_dir": str(sdir),
                }
            )

    manifest = {
        "tasks": [asdict(t) for t in tasks],
        "sandboxes": manifest_entries,
    }
    manifest_path = sandbox_root.parent / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    return manifest


def main() -> None:
    """CLI entrypoint for materializing isolated A/B pilot sandboxes."""
    parser = argparse.ArgumentParser(description="Materialize XR-AgentBench pilot sandboxes")
    parser.add_argument("--sandbox-root", type=Path, required=True)
    parser.add_argument("--xr-bin", type=str, default="xr")
    args = parser.parse_args()
    manifest = materialize_sandboxes(args.sandbox_root, args.xr_bin)
    print(
        f"Materialized {len(manifest['tasks'])} tasks ({len(manifest['sandboxes'])} sandboxes) "
        f"at {args.sandbox_root}"
    )


if __name__ == "__main__":
    main()
