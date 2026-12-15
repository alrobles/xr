#!/usr/bin/env python3
"""Execute the 4-way UCMINF + XRAN PoC benchmark (W1-W4) cleanly."""
import csv
import json
import math
import os
import shutil
import statistics
import subprocess
import time
import urllib.request

HOME = os.path.expanduser("~")
XR_BIN = os.path.join(HOME, ".local/bin/xr")
XRAN_BIN = os.path.join(HOME, ".local/bin/xran")
SEED_DIR = os.path.join(HOME, "GitHub/xran-devel/seed-packages")
BENCH_DIR = os.path.dirname(os.path.abspath(__file__))

REG_URL = "http://127.0.0.1:18788"
XRAN_DATA = "/tmp/xran-bench-18788"
CONSUMER_DIR = "/tmp/xr-4way-consumer"
R_BENCH_CSV = "/tmp/bench_r_results.csv"
XR_BENCH_CSV = "/tmp/bench_xr_results.csv"
SUMMARY_JSON = os.path.join(BENCH_DIR, "results_summary.json")


def summarize(rows: list[dict]) -> dict:
    grouped: dict[tuple[str, str], list[dict]] = {}
    for row in rows:
        grouped.setdefault((row["workload"], row["stack"]), []).append(row)

    summary = {}
    for (workload, stack), items in sorted(grouped.items()):
        vals = sorted(float(x["elapsed_ms"]) for x in items)
        n = len(vals)
        q1 = vals[n // 4]
        q3 = vals[(3 * n) // 4]
        med = statistics.median(vals)
        mean = statistics.mean(vals)
        sd = statistics.stdev(vals) if n > 1 else 0.0
        summary.setdefault(workload, {})[stack] = {
            "n": n,
            "median_ms": round(med, 3),
            "iqr_ms": round(q3 - q1, 3),
            "mean_ms": round(mean, 3),
            "sd_ms": round(sd, 3),
            "value": float(items[0]["value"]),
            "convergence": int(float(items[0]["convergence"])),
            "neval": int(float(items[0]["neval"])),
            "maxgradient": float(items[0]["maxgradient"]),
        }
    return summary


def run_hyperfine(name: str, cmd: str, warmup: int = 2, runs: int = 10) -> dict:
    out_json = f"/tmp/hf_{name}.json"
    subprocess.run(
        [
            os.path.join(HOME, ".cargo/bin/hyperfine"),
            "--warmup", str(warmup),
            "--runs", str(runs),
            "--export-json", out_json,
            cmd,
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    with open(out_json, encoding="utf-8") as f:
        res0 = json.load(f)["results"][0]
    if "measurements" in res0:
        times = [m["time_wall_clock"]["value"] * 1000.0 for m in res0["measurements"]]
        rss = [m["memory_peak_resident"]["value"] / (1024.0 * 1024.0) for m in res0["measurements"] if "memory_peak_resident" in m]
        return {
            "median_ms": round(statistics.median(times), 2),
            "mean_ms": round(statistics.mean(times), 2),
            "stddev_ms": round(statistics.stdev(times) if len(times) > 1 else 0.0, 2),
            "min_ms": round(min(times), 2),
            "rss_mib": round(statistics.median(rss), 2) if rss else None,
        }
    return {
        "median_ms": round(res0["median"] * 1000.0, 2),
        "mean_ms": round(res0["mean"] * 1000.0, 2),
        "stddev_ms": round((res0.get("stddev") or 0.0) * 1000.0, 2),
        "min_ms": round(res0["min"] * 1000.0, 2),
    }


def main() -> int:
    shutil.rmtree(XRAN_DATA, ignore_errors=True)
    shutil.rmtree(CONSUMER_DIR, ignore_errors=True)
    os.makedirs(CONSUMER_DIR, exist_ok=True)

    srv = subprocess.Popen(
        [XRAN_BIN, "serve", "--bind", "127.0.0.1:18788", "--data-dir", XRAN_DATA, "--seed-dir", SEED_DIR],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    try:
        for _ in range(40):
            if srv.poll() is not None:
                raise RuntimeError(f"xran exited early: {srv.stderr.read().decode()}")
            try:
                with urllib.request.urlopen(f"{REG_URL}/healthz", timeout=1) as r:
                    if r.status == 200:
                        break
            except OSError:
                time.sleep(0.1)

        # Install ucminfcpp.xr and ucminfrust.xr from live XRAN into clean xr consumer project
        subprocess.run([XR_BIN, "init", CONSUMER_DIR, "--registry", REG_URL], check=True)
        subprocess.run([XR_BIN, "add", "ucminfcpp-xr", "--project", CONSUMER_DIR, "--registry", REG_URL], check=True)
        subprocess.run([XR_BIN, "add", "ucminfrust-xr", "--project", CONSUMER_DIR, "--registry", REG_URL], check=True)
        subprocess.run([XR_BIN, "sync", "--project", CONSUMER_DIR, "--registry", REG_URL, "--compile-r-lib"], check=True)

        shutil.copy2(os.path.join(BENCH_DIR, "bench_xr.xr"), os.path.join(CONSUMER_DIR, "bench_xr.xr"))
        chk = subprocess.run(
            [XR_BIN, "check", os.path.join(CONSUMER_DIR, "bench_xr.xr"), "--timings"],
            capture_output=True, text=True, check=True,
        )
        print("bench_xr.xr check:", chk.stderr.strip())

        # Run R+ucminfcpp & R+ucminfrust (30 paired blocks)
        env_r = os.environ.copy()
        env_r["R_LIBS_USER"] = "/tmp/r-bench-lib"
        subprocess.run(["Rscript", "--vanilla", os.path.join(BENCH_DIR, "bench_r.R"), R_BENCH_CSV], env=env_r, check=True)

        # Run xr+ucminfcpp-xr & xr+ucminfrust-xr (30 paired blocks)
        subprocess.run([XR_BIN, "run", os.path.join(CONSUMER_DIR, "bench_xr.xr"), XR_BENCH_CSV], check=True)

        with open(R_BENCH_CSV, encoding="utf-8") as f:
            r_rows = list(csv.DictReader(f))
        with open(XR_BENCH_CSV, encoding="utf-8") as f:
            xr_rows = list(csv.DictReader(f))
        compute_summary = summarize(r_rows + xr_rows)

        # W4: Package manager benchmarks against live XRAN
        r_tmp_lib = "/tmp/r-install-pkg-bench"
        shutil.rmtree(r_tmp_lib, ignore_errors=True)
        os.makedirs(r_tmp_lib, exist_ok=True)
        w4 = {
            "xr_lock_ms": run_hyperfine("w4_lock", f"{XR_BIN} lock --project {CONSUMER_DIR} --registry {REG_URL}", warmup=2, runs=10),
            "xr_sync_warm_cas_ms": run_hyperfine("w4_sync_cas", f"{XR_BIN} sync --project {CONSUMER_DIR} --registry {REG_URL}", warmup=2, runs=10),
            "xr_sync_warm_rlib_ms": run_hyperfine("w4_sync_rlib", f"{XR_BIN} sync --project {CONSUMER_DIR} --registry {REG_URL} --compile-r-lib", warmup=2, runs=10),
        "r_install_packages_cold_ms": run_hyperfine(
            "w4_r_install",
            f"/usr/bin/env no_proxy=127.0.0.1,localhost NO_PROXY=127.0.0.1,localhost Rscript --vanilla -e 'install.packages(\"ucminfrust.xr\", repos=\"{REG_URL}\", lib=\"{r_tmp_lib}\", type=\"source\", quiet=TRUE)'",
            warmup=1,
            runs=3,
        ),
        }

        out = {"compute": compute_summary, "w4_pkg_manager": w4, "xr_check_timings": chk.stderr.strip()}
        with open(SUMMARY_JSON, "w", encoding="utf-8") as f:
            json.dump(out, f, indent=2)
        print(json.dumps(out, indent=2))
    finally:
        srv.terminate()
        srv.wait(timeout=5)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
