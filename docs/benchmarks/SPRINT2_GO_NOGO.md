# Sprint 2 Gate Go/No-Go Benchmark (`xr-devel`)

- **Host:** `ku-node-1` (`x86_64` Linux, release build `cargo build --release --locked -p xr-cli`)
- **Tool:** `hyperfine 2.0.0` (`--warmup 5 --runs 40`)
- **Gate Criterion:** `xr check` on Medium (`250 LOC`, 30-column `DataFrame<{...}>`, `|>` pipes, `df$col` lookups) must stay below `15.0 ms` (`p95`).

## 1. End-to-End CLI Wall-Clock & Peak RSS (`hyperfine --release`)

| Benchmark | p50 (ms) | p95 (ms) | Mean ± Stddev (ms) | Min..Max (ms) | Median Peak RSS |
|---|---:|---:|---:|---:|---:|
| `xr check` (Small `30 LOC`) | `3.54` | `4.61` | `3.51 ± 0.61` | `2.20..4.86` | `5.13 MiB` |
| `xr check` (Medium `250 LOC`, 30-col `DataFrame`) | `5.24` | `5.75` | `4.89 ± 0.83` | `2.77..6.22` | `5.49 MiB` |
| `xr check` (Large `1000 LOC`, 30-col `DataFrame`) | `7.46` | `9.23` | `7.56 ± 0.96` | `5.55..9.25` | `6.46 MiB` |
| `Rscript --vanilla -e "invisible(parse(...))"` (Medium `250 LOC`) | `97.93` | `103.17` | `98.15 ± 3.22` | `91.71..104.53` | `52.36 MiB` |

## 2. Internal Pipeline Phase Breakdown (`xr check --timings`)

| Workload | `parse_us` | `hir_us` | `typecheck_us` | `total_us` |
|---|---:|---:|---:|---:|
| Small (`30 LOC`) | `88 µs` | `70 µs` | `2,738 µs` | `2,899 µs` (`2.90 ms`) |
| Medium (`250 LOC`, 30-col `DataFrame`) | `372 µs` | `298 µs` | `2,582 µs` | `3,263 µs` (`3.26 ms`) |
| Large (`1000 LOC`, 30-col `DataFrame`) | `1,322 µs` | `1,196 µs` | `3,756 µs` | `6,303 µs` (`6.30 ms`) |

## 3. Verdict

**GO** — `xr check` achieves `5.24 ms` (`p50`) / `5.75 ms` (`p95`) on the Medium `250 LOC` workload (`< 15.0 ms` gate) and `7.46 ms` (`p50`) at `1000 LOC`, using `5.49 MiB` RSS vs `97.93 ms` / `52.36 MiB` for `Rscript --vanilla` parse-only (`18.7x` faster at `p50`, `9.5x` lower RSS). Ready for Sprint 3 (`xr-mcp` / LSP daemon and `xr-code-studio` integration).
