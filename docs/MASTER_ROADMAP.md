# Master Roadmap — `xr` (Extended R) + `xr-code-studio` + `harness-sdk`

**Organization:** alrobles Factory · **License:** MIT (`ADR-003`: 0% `libR` in compiler and daemon)  
**Repositories:** `alrobles/xr-devel` (`xr` compiler/runtime) · `alrobles/xr-code-studio-devel` (co-scientist agent and IDE on `alrobles/harness-sdk`)

---

## Joint Vision
1. **`xr` (`xr-devel`)** provides the `libR`-free static compiler (`biome_rowan` CST, `bumpalo` HIR, gradual type system `T?` / `T!na` / `DataFrame<{..., ..R}>`, 1:1 transpiler to CRAN-compatible R, `0444` CAS with `xr.lock`, MCP server, and isolated R worker `xr-worker`).
2. **`xr-code-studio` (`xr-code-studio-devel`)** is a **co-scientist agent** built on `alrobles/harness-sdk` (`strands-rs`) where every workspace panel (`editor.buffer`, `data.explorer`, `plot.deck`, `env.inspector`, `repl.console`, `pkg.packager`) is a `#[strands::tools]` tool connectable to local or paid AI (under `POLICY-no-chinese-ai.md`), controlled by text or voice, and traced side-by-side (Human ↔ AI) in a SHA-256 cryptographic ledger (`.xr-harness/audit_ledger.jsonl`).

---

## Milestones and Gates (`M1` – `M6`)

### `M1` — Syntactic Foundation, 1:1 Transpilation, and `R CMD check --as-cran` (`DONE`)
- **Scope:** Lossless `.xr` parser (`<:`, `::<T>`, `DataFrame<{..., ..R}>`, guards `XR0002`–`XR0004`), 1:1 comment-preserving type erasure, `xr fmt`, `xr build --cran`, 2,778-symbol base R manifest, `xr explain`, and trivia-safe patch engine.
- **Gate G1 (met):** Differential `proptest` against `Rscript --vanilla` + `R CMD check --as-cran` green across all 4 KU nodes.

### `M2` — Gradual Type System, `0444` CAS, `hyperfine` Benchmark, and `xrcs-harness` (`DONE`)
- **Scope:** `xr-hir` (`O(N)`), `xr-types` (`XR0101`–`XR0301`, `!is.null`/`!is.na` narrowing, 2-phase formula validation with `|>`), 28 Tier-0 stubs, `xr.toml` + `xr.lock` + anti-poisoning `0444` CAS, `xr-code-studio` Commit 0 (`xrcs-protocol`, `xrcs-core`, `xrcs-tui`, `xrcs-daemon` `127.0.0.1`, `xrcs-cli`), and `xrcs-harness` integration (`strands-rs` + `SessionManager` + SHA-256 `ScientificAuditLedger`).
- **Gate G2 (met):** `xr check` `p50 = 5.24 ms` / `p95 = 5.75 ms` (`< 15 ms`) on 250 LOC (`18.7x` faster than `Rscript parse()`), `cargo-deny` and `nm -D` 0-`libR` green.

### `M3` — `stdio` MCP Server, Persistent `xr-worker` (`PROMSXP`-safe), and Reactive `# %%` DAG (`COMPLETED & CERTIFIED`)
- **`xr-devel` scope:**
  - `xr mcp`: JSON-RPC 2.0 server over `stdin`/`stdout` (`initialize`, `tools/list`, `tools/call`: `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`).
  - `xr-worker` (`RWorkerSession`): persistent `Rscript --vanilla` subprocess with `Command::env_clear()`, `worker_generation`, `.xr -> .R` cell evaluation, and `.GlobalEnv` inspection without forcing promises (`PROMSXP`-safe).
- **`xr-code-studio-devel` scope:**
  - `xrcs-core::dag`: conservative `def-use` DAG over `# %% [id]` (`Fresh | Stale | Tainted`) coupled to `(worker_generation, source_sha256)`.
  - New `#[strands::tool]` tools (`worker_run_cell`, `worker_inspect_live_env`) audited in `.xr-harness/audit_ledger.jsonl`, `xr-code-studio run-cell`, TUI `[r]`, and Web Studio `POST /api/worker/run-cell`.
- **Gate G3:** Torture test with 100 inspections on `delayedAssign` and `makeActiveBinding` with `0` forced side effects, `worker_generation` recovery after `restart()`, `stdio` MCP roundtrip, and cross-verification across all 4 KU nodes.

### `M4` — `xr-stubgen` CRAN Harvest, `Scoped`/`Formula` Contracts, and DataFrame/Figure Viewer (`COMPLETED & CERTIFIED`)
- **`xr-devel` scope:** `xr-stubgen` on `kuhpc` (`sixhour`) generating `.d.xr` for Top-50 CRAN packages, `Formula<Resp, Terms, in D>` / `Scoped<T, D>` contracts, and `xr-oracle-harness` differential corpus.
- **`xr-code-studio-devel` scope:** Paginated `DataFrame` windows (`<= 500` rows in base R), figure carousel (`SVG`/`PNG` + Sixel/Kitty/ASCII fallback), and `.xr-provenance.json` v1 (`inputs_sha256`, `package_session_sha256`, `rng_state`).
- **Gate G4 (certified):** DiDAL Round 3 (`Run ID: f100ac4e2543`, 9 seats across 4 KU nodes: `79.07 ± 5.13 / 100` + post-Round 3 P0/P1 hotfix in `docs/forum/M4_REAUDIT_ROUND03_REPORT.md`); `0.55%` false positives (`1/183`, `installed=50/50`, `fallback=false`, `< 2%` threshold) on Top-50 CRAN corpus, `< 50 ms` first page of 100 rows over 1M rows (`r-slice-page`), and deterministic `set.seed` + `audit_head_sha256` provenance verification.

### `M5` — Multi-Agent `git worktree` Sandboxes, Push-to-Talk Voice/STT, and Automated CRAN Gate (`COMPLETED & CERTIFIED`)
- **`xr-devel` scope:** Multi-file package checking (`xr check <pkg_dir>`) validating `NAMESPACE`/`DESCRIPTION` (`XR0501`–`XR0504`) + offline `.xr/library/` materialization from `0444` CAS (`xr cas-ingest`, `xr materialize`), supporting multiline `NAMESPACE`, `exportPattern`, strict CRAN validation in `xr.lock`, and orphan purging.
- **`xr-code-studio-devel` scope:** Per-agent isolation via `git worktree` + dedicated `xr-worker` (`AgentWorktreePool`), hardened local/US STT (`--form-string` + `curl --config -` + allowlist) + `strands-rs` `HumanInTheLoop` sealed in `ScientificAuditLedger`, and `R CMD check --as-cran` pipeline (strict `00check.log`) in `pkg.packager`.
- **Gate G5 (certified):** DiDAL Round 1 (`Run ID: 09d9ae8ab423`, 9 seats across 4 KU nodes) + complete P0/P1 remediation + `R CMD check --as-cran --no-manual` with `0` errors and `0` warnings across all 4 KU nodes (`docs/benchmarks/G5_EVIDENCE_4NODES.md`).

### `M6` — Public Release `v0.1.0` (`xr` and `xr-code-studio`) (`COMPLETED & CERTIFIED`)
- **Scope:** Promotion to public MIT repositories (`alrobles/xr` and `alrobles/xr-code-studio`), reproducible `--release` binaries (`scripts/package-release.sh` + `SHA256SUMS.txt`), `xrcs desktop` shell compliant with `deny.toml` (`ADR-004`), and real-world validation with `0` errors on alrobles Factory packages (`xsdm` / `xnicher`).
- **Gate G6 (certified):** Cross-verification across all 4 KU nodes (`Author != Verifier`), `cargo deny check licenses bans` green, `0` `libR` symbols (`nm -D`), zero local paths, and public benchmark + audit dossier (`docs/benchmarks/G6_RELEASE_DOSSIER_V0_1_0.md`).

---

### `Sprints E1–E9` — `v0.3.0` (`xr`) & `v0.2.0` (`XRAN` / `XRCS` / `ucminfrust`) Elevation (`COMPLETED & CERTIFIED`)
- **`xr v0.3.0` (`alrobles/xr`) scope:** 3-OS CI (`linux`, `macos`, `windows`), 3-state flow-sensitive lattice (`XR0301`/`XR0307`), `.Call` vs `src/init.c` C-ABI verifier (`XR0505`), `@native` → `#![no_std]` Rust `XPtr` + R fallback without `ifelse()`, `xr run --daemon`, pure-Rust vectorial PDF→SVG converter (`pdf_svg.rs`), **Ed25519** client + `PubGrub` in `xr-pkg`, `xr lsp`, `--format agent-json` at runtime, and 3-OS `release.yml`.
- **`xran v0.2.0` & `ucminfrust(-xr) v0.2.0` scope:** `S2` sandbox (`bwrap` + macro filter + infiltrated binary rejection), `S0→S5` workflow with role-separated tokens, persisted Ed25519 signatures, CI-built `win.binary`, and FFI/ABI hardening (`7n+2nn`, `has_invh`/NaN, inline CPU trap).
- **`xr-code-studio v0.2.0` scope:** `xr-*` pins synchronized to `v0.3.0`, *fail-closed* `HitlMode::WebApprovalQueue` and `ScientificAuditLedger`/sandbox, active `release.yml` with non-admin Inno Setup installer.
- **Evidence:** [Release v0.3.0 Benchmark & Verification Dossier](benchmarks/RELEASE_DOSSIER_V0_3_0.md) and [4-Way Optimizer & XRAN Benchmark](benchmarks/XRAN_UCMINF_4WAY_BENCHMARK.md).

---

### `M7` — `v0.4.0` Elevation: Gradual Contracts (`ADR-005`), `Kahan-SIMD8`, and Bidirectional R Bridge (`COMPLETED & CERTIFIED`)
- **Scope:** SMT-free gradual contracts (*Sound-Modulo-Dynamic*), 4-level IEEE-754 lattice (`!finite`), `ContractEnv` + `DimUf` + `KernelProofCert` (`< 1 µs/fn`), 3-level `GuardSchedule` (`Elided`, `FusedSimdEpilogue`, `ClampedGather`), `D1-C` `kahan_simd8` by default, `D2-B` `R/*.{R,r,xr}` CRAN, `D3-B` structural fast-path (`SHALLOW_DUPLICATE_ATTRIB`), `--pure-r` donation, `utils::globalVariables`, and `XR0701–XR0703`.
- **Specification and Evidence:** [ADR-005](ADR-005-gradual-contracts-and-native-simd.md), [Roadmap v0.4.0 (Issues #35–#39)](roadmap/XR_V0_4_0_GRADUAL_CONTRACTS_ROADMAP.md), [Release v0.4.0 Dossier](benchmarks/RELEASE_DOSSIER_V0_4_0.md), and `scripts/verify-v040-gates.sh`.

---

### `M8` — `v0.5.0` Scientific Computing Ergonomics (`COMPLETED & CERTIFIED`)
- **Scope:** Interprocedural closure elision + single-fn `@native`, `Matrix<Numeric!finite>` two-pass reductions + stack `(val, grad)`, and `xr_verify_and_autofix` automated contract fuzzing (`T01`–`T10`).
- **Evidence:** [ADR-006](ADR-006-scientific-ergonomics-v050.md), [Release v0.5.0 Dossier](benchmarks/RELEASE_DOSSIER_V0_5_0.md).

---

### `M9` — `v0.6.0` / `v0.6.1` `xr-doc` 4-Layer Stack & 3-OS R 4.5+ CRAN Compatibility (`COMPLETED & CERTIFIED`)
- **Scope:** Pure-Rust `xr doc rd`, `xr doc render`, `xr site build/init-pages/deploy`, `EN`/`ES`/`PT` trilingual site + `llms.txt`, `xr-worker` IPC traps guide, and R 4.5+ CRAN C API compatibility (`Rf_isObject`, `Rf_isS4`, `ANY_ATTRIB` + `R_mapAttrib`).
- **Evidence:** [ADR-007](ADR-007-xr-doc-literate-and-site-stack.md), [Release v0.6.0 Dossier](benchmarks/RELEASE_DOSSIER_V0_6_0.md).

---

### `M10` — `v0.7.0` Zero-Friction Distribution, S3/`List<{...}>` Contracts, & Tier-1 Scientific Stubs (`COMPLETED & CERTIFIED`)
- **Scope (`Option A = P1 + P4`):**
  - **`P1` (60-Second Distribution):** 1-line Unix (`install.sh`) & Windows PowerShell (`install.ps1`) SHA-256 verified installers hosted on `xr-site` & GitHub Releases (`publish-release`), reusable GitHub Action (`alrobles/xr@v0.7.0`), and thin MIT pure-R wrapper package (`r-pkg/xr/`, `0% libR` FFI, `R CMD check --as-cran` clean, `r-universe` `packages.json`).
  - **`P4` (Scientific Precision):** Structural `List<{ field: Type, ..R }>` and S3-tagged `S3<"class", { ... }>` records with `$` / `[[` / `list()` / `structure()` inference & `.d.xr` stub round-trip; curated Tier-1 `.d.xr` stubs (`stats` merged into `tier0_env()`, `Matrix`, `terra`, `sf`, `data.table`) + `xr-stubgen` default-type preservation; `_xrsite.yml` `ThemeConfig` + CST-based `.xr` dual-tab detection; and 16-package third-party CRAN corpus gate (`0` panics, `0%` false positives).
- **Evidence:** [Release v0.7.0 Dossier](benchmarks/RELEASE_DOSSIER_V0_7_0.md).

---

### `M10.1` — `v0.7.1` Browser WebAssembly Playground (`COMPLETED & CERTIFIED`)
- **Scope:** Zero-`libR` `crates/xr-wasm` (`wasm32-unknown-unknown` `cdylib`), trilingual `/playground/` (`EN`/`ES`/`PT`) with 5 scientific presets, `#code=<base64url>` shareable URLs, `Auto-Fix` / `Format` / `xr explain` drawer, and `✎ Live` inline editable code cards across all documentation pages.

### `M10.2` — `v0.7.2` Browser WASM `memfs` Mini-Terminal & Isolated `WebR` Worker (`COMPLETED & CERTIFIED`)
- **Scope:** Client-side virtual package `memfs` (`ecoxr`: `xr check .`, `--fix`, `xr build --cran`, `xr doc rd`, `xr type`, `xr explain`, `download`) inside `xr_wasm.wasm` (`0% libR`), paired with a lazy-loaded `WebR` `Web Worker` (`ChannelType.PostMessage`, `Shelter.captureR`, `<canvas>` plot rendering, `xr repl`, and `▶ Run R` editor button) preserving `ADR-003` clean-room isolation.

---

## Stability Matrix (`v0.7.0` -> `v1.0.0`)

| Surface | Status (`v0.7.0`) | Compatibility Promise |
|---|---|---|
| Core CLI (`check`, `fmt`, `transpile`, `build`, `doc`, `site`, `mcp`, `lsp`) | **FROZEN** | `0` breaking flag/subcommand changes across `v0.7.x`–`v1.x` |
| Diagnostic Schema (`xr.diagnostic.v1`) & Type Erasure (`--pure-r` / `--cran`) | **FROZEN** | Deterministic JSON schema & comment-preserving 1:1 erasure |
| `xr-worker` IPC Isolation (`0% libR` in `xr`) | **FROZEN** | `ADR-003` clean-room boundary |
| `@native` Kernel Coverage & `S3`/`List` Type Inference | **EVOLVING** | Additive precision improvements only (`< 1%` CRAN FP gate) |
