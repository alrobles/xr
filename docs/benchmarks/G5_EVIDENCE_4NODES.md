# Gate G5 Empirical Evidence — 4 KU Nodes (`xr-devel` @ `57a8d93` & `xr-code-studio-devel` M5)

> **Code Integrity Note:** All Rust code, multi-file package checks, offline `0444` CAS materialization, isolated `git worktree` + `xr-worker` + `HumanInTheLoop` tests, and `R CMD check --as-cran --no-manual` gates were executed across all 4 KU nodes at code SHA `xr-devel @ 57a8d93`. This commit adds only `docs/benchmarks/G5_EVIDENCE_4NODES.md` (`0` lines diff in `crates/`).

## 4-Node Verification Matrix

| KU Node | Multi-File `xr check` + `0444` CAS `.xr/library/` | Gate G5 (`worktree` + `xr-worker` + `HumanInTheLoop` + STT + `R CMD check --as-cran`) | `cli_smoke` (M5 HTTP + UI) | `R CMD check --as-cran` Errors / Warnings |
|---|---|---|---|---:|
| `reumanlab` | `PASS` (`0.08 s`) | `PASS` (`9.65 s`) | `PASS` (`0.83 s`) | `0` / `0` |
| `reumanlab-alpha` | `PASS` (`0.07 s`) | `PASS` (`12.15 s`) | `PASS` (`3.01 s`) | `0` / `0` |
| `reumanlab-gamma` | `PASS` (`0.13 s`, `-j 4`) | `PASS` (`8.78 s`, `-j 4`) | `PASS` (`6.79 s`, `-j 4`) | `0` / `0` |
| `reumanlab-delta` | `PASS` (`0.09 s`) | `PASS` (`10.25 s`) | `PASS` (`7.35 s`) | `0` / `0` |

## Gate G5 Verified Properties
- **Multi-File Static Package Check (`xr check <pkg_dir>`):** Validates `DESCRIPTION` (`XR0501`), `NAMESPACE` `export`/`S3method` vs `R/*.{xr,R}` (`XR0502`), `import`/`importFrom`/`pkg::fn` vs `DESCRIPTION` (`XR0503`), duplicate top-level symbols / `xr.lock` (`XR0504`), cross-file `xr-types` resolution (`PackageSeedEnv`), and `.xr/library/<pkg>/NAMESPACE` exports (`XR0301`).
- **Offline `0444` CAS Materialization (`xr cas-ingest` + `xr materialize`):** Re-audits `CasStore` (`0444`/`0555`, `.xr-cas-meta.toml` + tree SHA-256) before hard-linking/copying into `.xr/library/<pkg>/`.
- **Multi-Agent `git worktree` + `xr-worker` Isolation:** Dedicated `StudioEngine` + out-of-process `Rscript --vanilla` worker per sandbox (`human_only` vs `agent_only` `.GlobalEnv` isolation verified on all 4 nodes).
- **`strands-rs` `HumanInTheLoop` + Push-to-Talk STT:** `AutoDenyAudited` blocks `editor_write_file` and seals denial in `audit_ledger.jsonl`; `WebApprovalQueue` awaits human decision before mutating `R/utils.xr`, `R/analysis.xr`, and `NAMESPACE`; STT enforces `POLICY-no-chinese-ai.md`.
- **Automated CRAN Gate (`R CMD check --as-cran --no-manual`):** After promoting the refactored worktree to the main workspace, `run_cran_check_gate` builds `<pkg>_<ver>.tar.gz`, generates missing `.Rd` stubs with exact default argument values, and passes `R CMD check --as-cran --no-manual` with **`0` errors and `0` warnings** across all 4 KU nodes, followed by valid `.xr-provenance.json` and SHA-256 `audit_ledger.jsonl` verification.
