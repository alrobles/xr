# Gate G4 Empirical Evidence — 4 KU Nodes (`code_tree_sha: b965fa5` & `xrcs_sha: 765dfa0`)

> **SHA Integrity Note:** All Rust code and regression suites on all 4 KU nodes were executed at exact code SHAs `xr-devel @ b965fa5` and `xr-code-studio-devel @ 765dfa0`. The subsequent documentation commit updates only `docs/benchmarks/G4_EVIDENCE_4NODES.md` (`0` lines diff in `crates/`).

## 3+1 KU Node Replication Table

### A. Installed-CRAN Replication Nodes (3 Nodes, `fallback=false`)
| KU Node | Tier | CRAN-50 Installed | Fallback | Rd Examples | FP Rate (`< 2.00%`) | 1M-Row Slice (`query_us` / `wall_ms`, `< 50 ms`) | Workspace Suites |
|---|---|---:|---|---:|---:|---:|---|
| `reumanlab` | Full CRAN (`50/50`) | `50/50` | `false` | `183` | `0.55%` (`1/183`) | `2960 µs` / `3.10 ms` | `PASS` |
| `reumanlab-gamma` | Partial CRAN (`41/50`) | `41/50` | `false` | `149` | `0.67%` (`1/149`) | `2382 µs` / `2.49 ms` | `PASS` (`-j 4`) |
| `reumanlab-delta` | Partial CRAN (`41/50`) | `41/50` | `false` | `149` | `0.67%` (`1/149`) | `5026 µs` / `5.21 ms` | `PASS` |

### B. Base-R Graceful-Degradation Fallback Node (1 Node, `fallback=true`)
| KU Node | Tier | CRAN-50 Installed | Fallback | Rd Examples | FP Rate (`< 2.00%`) | 1M-Row Slice (`query_us` / `wall_ms`, `< 50 ms`) | Workspace Suites |
|---|---|---:|---|---:|---:|---:|---|
| `reumanlab-alpha` | Base-R Fallback (`0/50`) | `0/50` | `true` | `280` | `1.79%` (`5/280`) | `3721 µs` / `3.83 ms` | `PASS` |

## Scope & Integrity Notes
- **CRAN-50 Differential Corpus (`cargo test -p xr-oracle-harness --test m4_cran50_corpus -- --nocapture`):** `0` parse errors and `0` transpile mismatches on all 4 KU nodes. 2/50 packages carry explicit `Formula`/`Scoped` contracts in `crates/xr-types/src/cran_stubs.rs`; 48/50 use harvested signatures with gradual `Dynamic` parameters.
- **1,000,000-Row Paginated DataFrame Slice & SLICE SIGINT (`cargo test -p xr-worker --test m4_dataframe_1m_bench -- --nocapture`):** `total_rows = 1,000,000`, `page_rows = 100`, `total_cols = 3`, `transport = "r-slice-page"` (honest TSV+hex IPC, `PROMSXP`-safe), plus verified `SIGINT` interruption during `SLICE` returning `XR_ERR` with clean `.GlobalEnv`.
- **Contravariance & Scoped Contracts (`cargo test -p xr-types --test m4_contracts`):** Verified contravariant `Formula<Resp, Terms, in D>` variable calls and single `XR0101` emission on `Scoped<T, D>`.
- **Deterministic Provenance, Multi-Buffer DAG & Concurrent Stop (`cargo test -p xrcs-harness --test m3_dag_worker_e2e` & `cargo test -p xrcs-cli --test cli_smoke`):**
  - `POST /api/provenance {"verify":false}` -> immediate `POST /api/provenance {"verify":true}`: `valid = true`, `audit_head_matches = true`; tampered `audit_ledger.jsonl` returns `valid = false`.
  - Concurrent `POST /api/worker/stop` (`SIGINT` via `WorkerControlHandle` gated by `AtomicBool is_evaluating`) returns `HTTP 400` containing `SIGINT` while preserving `.GlobalEnv` (`keep_var == 456`).
  - Conditional `may_defined` multi-producer DAG, `FormulaLit` walk, cross-buffer `(buffer_id, cell_id)` invalidation, and REPL mutation invalidation all verified green on all 4 KU nodes.
