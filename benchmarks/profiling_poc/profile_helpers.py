"""Helpers for P1 static compiler & package-catalog profiling."""

from __future__ import annotations

import json
import re
import shutil
import statistics
import subprocess
import tempfile
from collections import Counter
from pathlib import Path
from typing import Any

TIMINGS_RE = re.compile(
    r"timings_us\s+parse=(\d+)\s+hir=(\d+)\s+typecheck=(\d+)\s+total=(\d+)"
)

FAILED_REPOS = [
    "rclay",
    "rprithvi",
    "xplus",
    "maxentrust",
    "xbioclim",
    "ecointeraction",
    "interseekr",
    "virtualsp",
]


def sanitize_text(text: str) -> str:
    """Strip host-specific paths, usernames, and KU hostnames from outputs."""
    out = re.sub(r"/home/[A-Za-z0-9_.-]+/GitHub", "<GITHUB>", text)
    out = re.sub(r"/home/[A-Za-z0-9_.-]+", "<HOME>", out)
    out = re.sub(r"/tmp/[A-Za-z0-9_.-]+", "<TMP>", out)
    out = re.sub(r"reumanlab(?:-[a-z]+)?", "<KU_HOST>", out)
    out = re.sub(r"EEB-[A-Z0-9]+", "<HOST_TAG>", out)
    return out


def parse_timings_and_json(
    stdout: str, stderr: str = ""
) -> tuple[dict[str, int], list[dict[str, Any]]]:
    """Parse `timings_us ...` from stderr/stdout and `agent-json` array from stdout."""
    timings: dict[str, int] = {}
    for source in (stderr, stdout):
        for line in source.splitlines():
            m = TIMINGS_RE.search(line)
            if m:
                timings = {
                    "parse_us": int(m.group(1)),
                    "hir_us": int(m.group(2)),
                    "typecheck_us": int(m.group(3)),
                    "total_us": int(m.group(4)),
                }
                break
        if timings:
            break

    lines = stdout.splitlines()
    json_start = 0
    for idx, line in enumerate(lines):
        if line.lstrip().startswith("["):
            json_start = idx
            break
    payload = "\n".join(lines[json_start:]).strip()
    diags = json.loads(payload) if payload else []
    return timings, diags


def count_xr_loc(pkg_dir: Path) -> tuple[int, int]:
    """Count `.xr` files and total lines across `R/` and package root."""
    files = sorted(pkg_dir.rglob("*.xr"))
    total_loc = 0
    for fpath in files:
        total_loc += len(fpath.read_text(encoding="utf-8", errors="replace").splitlines())
    return len(files), total_loc


def discover_working_packages(github_root: Path) -> list[tuple[str, Path]]:
    """Return all 22 seeded `.xr` packages (`xran-devel/packages-src/*.xr` + ucminf*-xr)."""
    pkgs: list[tuple[str, Path]] = []
    src_root = github_root / "xran-devel" / "packages-src"
    if src_root.is_dir():
        for entry in sorted(src_root.iterdir()):
            name_low = entry.name.lower()
            if "mdd" in name_low or "rosario" in name_low:
                continue
            if entry.is_dir() and entry.name.endswith(".xr"):
                pkgs.append((entry.name, entry))
    for extra in ("ucminfcpp-xr-devel", "ucminfrust-xr-devel"):
        epath = github_root / extra
        if epath.is_dir():
            pkgs.append((extra.removesuffix("-devel"), epath))
    return pkgs


def profile_working_packages(xr_bin: Path, github_root: Path, runs: int = 5) -> dict[str, Any]:
    """Run `xr check --timings --format agent-json` across all 22 working `.xr` packages."""
    per_pkg: list[dict[str, Any]] = []
    agg_diags: Counter[str] = Counter()
    agg_sev: Counter[str] = Counter()
    total_loc = 0
    total_files = 0
    sum_parse = 0.0
    sum_hir = 0.0
    sum_tc = 0.0
    sum_total = 0.0

    for pkg_name, pkg_dir in discover_working_packages(github_root):
        n_files, loc = count_xr_loc(pkg_dir)
        parse_l, hir_l, tc_l, tot_l = [], [], [], []
        last_diags: list[dict[str, Any]] = []
        last_rc = 0
        for _ in range(runs):
            proc = subprocess.run(
                [str(xr_bin), "check", str(pkg_dir), "--timings", "--format", "agent-json"],
                capture_output=True,
                text=True,
                check=False,
            )
            last_rc = proc.returncode
            timings, diags = parse_timings_and_json(proc.stdout, proc.stderr)
            parse_l.append(timings.get("parse_us", 0))
            hir_l.append(timings.get("hir_us", 0))
            tc_l.append(timings.get("typecheck_us", 0))
            tot_l.append(timings.get("total_us", 0))
            last_diags = diags

        med_p = statistics.median(parse_l)
        med_h = statistics.median(hir_l)
        med_tc = statistics.median(tc_l)
        med_tot = statistics.median(tot_l)
        pkg_codes: Counter[str] = Counter()
        pkg_sev: Counter[str] = Counter()
        for d in last_diags:
            code = str(d.get("code", "UNKNOWN"))
            sev = str(d.get("severity", "unknown"))
            pkg_codes[code] += 1
            pkg_sev[sev] += 1
            agg_diags[code] += 1
            agg_sev[sev] += 1

        total_loc += loc
        total_files += n_files
        sum_parse += med_p
        sum_hir += med_h
        sum_tc += med_tc
        sum_total += med_tot
        loc_per_s = (loc / (med_tot / 1e6)) if med_tot > 0 else 0.0
        per_pkg.append({
            "package": pkg_name,
            "xr_files": n_files,
            "loc": loc,
            "exit_code": last_rc,
            "parse_us": med_p,
            "hir_us": med_h,
            "typecheck_us": med_tc,
            "total_us": med_tot,
            "loc_per_sec": round(loc_per_s, 1),
            "severity_counts": dict(pkg_sev),
            "diag_codes": dict(pkg_codes),
        })

    return {
        "package_count": len(per_pkg),
        "total_xr_files": total_files,
        "total_loc": total_loc,
        "sum_median_parse_ms": round(sum_parse / 1000.0, 3),
        "sum_median_hir_ms": round(sum_hir / 1000.0, 3),
        "sum_median_typecheck_ms": round(sum_tc / 1000.0, 3),
        "sum_median_total_ms": round(sum_total / 1000.0, 3),
        "phase_share_pct": {
            "parse": round(100.0 * sum_parse / sum_total, 2) if sum_total else 0.0,
            "hir": round(100.0 * sum_hir / sum_total, 2) if sum_total else 0.0,
            "typecheck": round(100.0 * sum_tc / sum_total, 2) if sum_total else 0.0,
        },
        "aggregate_throughput_loc_per_sec": round(
            total_loc / (sum_total / 1e6), 1
        ) if sum_total else 0.0,
        "severity_totals": dict(agg_sev),
        "diagnostic_histogram": dict(agg_diags.most_common()),
        "packages": per_pkg,
    }


def _resolve_r_source_dir(pkg: str, github_root: Path, clone_root: Path) -> Path:
    """Locate local R repo or shallow-clone from GitHub into temporary scratch."""
    for cand in (github_root / pkg, github_root / f"{pkg}-devel"):
        if cand.is_dir() and (cand / "DESCRIPTION").is_file():
            return cand
    dest = clone_root / pkg
    proc = subprocess.run(
        ["gh", "repo", "clone", f"alrobles/{pkg}", str(dest), "--", "--depth", "1"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"failed to clone alrobles/{pkg}: {proc.stderr.strip()}")
    return dest


def profile_failed_packages(xr_bin: Path, github_root: Path) -> dict[str, Any]:
    """Audit the 8 unported R packages via `xr port` + `xr check --format agent-json`."""
    tmp_root = Path(tempfile.mkdtemp(prefix="xr_failed8_"))
    clone_root = tmp_root / "src"
    out_root = tmp_root / "out"
    clone_root.mkdir(parents=True, exist_ok=True)
    out_root.mkdir(parents=True, exist_ok=True)

    records: list[dict[str, Any]] = []
    error_codes: Counter[str] = Counter()
    warning_codes: Counter[str] = Counter()

    try:
        for pkg in FAILED_REPOS:
            src_dir = _resolve_r_source_dir(pkg, github_root, clone_root)
            xr_out = out_root / f"{pkg}.xr"
            port_proc = subprocess.run(
                [str(xr_bin), "port", "--out", str(xr_out), str(src_dir)],
                capture_output=True,
                text=True,
                check=False,
            )
            if port_proc.returncode != 0:
                records.append({
                    "package": pkg,
                    "port_exit_code": port_proc.returncode,
                    "port_error": sanitize_text(port_proc.stderr.strip()),
                    "errors": -1,
                    "warnings": 0,
                    "error_codes": {},
                    "sample_errors": [],
                })
                continue

            chk = subprocess.run(
                [str(xr_bin), "check", str(xr_out), "--timings", "--format", "agent-json"],
                capture_output=True,
                text=True,
                check=False,
            )
            timings, diags = parse_timings_and_json(chk.stdout, chk.stderr)
            err_c: Counter[str] = Counter()
            warn_c: Counter[str] = Counter()
            samples: list[dict[str, str]] = []
            for d in diags:
                code = str(d.get("code", "UNKNOWN"))
                sev = str(d.get("severity", "unknown"))
                if sev == "error":
                    err_c[code] += 1
                    error_codes[code] += 1
                    if len(samples) < 3:
                        span = d.get("primary_span", {})
                        samples.append({
                            "code": code,
                            "file": sanitize_text(str(span.get("file", ""))),
                            "message": sanitize_text(str(d.get("message", ""))),
                        })
                else:
                    warn_c[code] += 1
                    warning_codes[code] += 1

            records.append({
                "package": pkg,
                "port_exit_code": port_proc.returncode,
                "check_exit_code": chk.returncode,
                "total_us": timings.get("total_us", 0),
                "errors": sum(err_c.values()),
                "warnings": sum(warn_c.values()),
                "error_codes": dict(err_c),
                "warning_codes": dict(warn_c),
                "sample_errors": samples,
            })
    finally:
        shutil.rmtree(tmp_root, ignore_errors=True)

    return {
        "package_count": len(records),
        "error_code_totals": dict(error_codes.most_common()),
        "warning_code_totals": dict(warning_codes.most_common()),
        "packages": records,
    }


def run_hyperfine_median(
    cmd: str, runs: int = 15, warmup: int = 3, ignore_failure: bool = False
) -> dict[str, float]:
    """Run hyperfine 2.0.0 and return median, min, max, stddev in milliseconds."""
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as tf:
        json_path = Path(tf.name)
    try:
        hf_cmd = [
            "hyperfine",
            "--runs",
            str(runs),
            "--warmup",
            str(warmup),
            "--export-json",
            str(json_path),
        ]
        if ignore_failure:
            hf_cmd.append("--ignore-failure")
        hf_cmd.append(cmd)
        proc = subprocess.run(
            hf_cmd,
            capture_output=True,
            text=True,
            check=True,
        )
        _ = proc.stdout
        data = json.loads(json_path.read_text(encoding="utf-8"))
        res = data["results"][0]
        if "median" in res:
            return {
                "median_ms": round(res["median"] * 1000.0, 3),
                "min_ms": round(res["min"] * 1000.0, 3),
                "max_ms": round(res["max"] * 1000.0, 3),
            }
        vals = [
            float(m["time_wall_clock"]["value"]) * 1000.0
            for m in res["measurements"]
        ]
        return {
            "median_ms": round(statistics.median(vals), 3),
            "min_ms": round(min(vals), 3),
            "max_ms": round(max(vals), 3),
        }
    finally:
        json_path.unlink(missing_ok=True)
