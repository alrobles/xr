# `xr` v0.4.1 — Release Dossier: Compiler Soundness, Compound `xr-mcp` Tools, `xr-programming` Skill & `XR-AgentBench`

- **Release Version:** `v0.4.1` (`MIT`, `ADR-003`: `0% libR` in static compiler, CLI, and `xr-worker` binary linkage)
- **Author:** Angel Luis Robles Fernandez
- **Public Target:** `https://github.com/alrobles/xr`

---

## 1. Compiler Soundness & CRAN Parity Improvements

1. **Full `# @requires` & Refinement Synthesis in `--cran`, `xr run`, and `@native` Fallbacks:**
   - Preserved `raw_requires_clauses` on non-`@native` functions in `crates/xr-hir/src/lower.rs`.
   - Extracted shared `collect_fn_synthesized_stopifnot_clauses` and `inject_contract_stopifnot_non_native` in `crates/xr-transpile/src/pure_r.rs` and wired into `xr build --cran` (`crates/xr-transpile/src/cran.rs`, `native_lower.rs`) and `@native` `.xr_fallback_*` wrappers (including `is.integer(...)` enforcement for `ParamKind::IntVec` in `crates/xr-transpile/src/native_expr.rs`).
2. **Expanded `#![no_std]` `@native` Codegen & Static Soundness (`XR0405`):**
   - Custom preallocated output buffer names (`gdd`, `aic`, etc.) lowered cleanly to `out_out` in Rust and C99; added ISO C99 bounds checks on `clamped_gather` and general `Subset`.
   - Extracted statement lowering to `crates/xr-transpile/src/native_stmt.rs`: pre-hoists local scalar bindings from `if/else` branches to function scope and lowers multi-statement scalar-return reduction kernels with `Kahan` TwoSum compensation (`xr_twosum_add`).
   - Added `crates/xr-types/src/native_layout.rs` (`XR0405`) rejecting multi-buffer scratch arrays, local-array reads, non-parameter loop bounds, and random-access scatter at static `xr check` time.

---

## 2. Agentic Ergonomics (`xr-mcp`, CLI & Portable Skill)

- **4 Compound `xr-mcp` Tools (`crates/xr-mcp/src/compound_tools.rs`, `server.rs` — 12 tools total):**
  `xr_verify_and_autofix`, `xr_donate_pure_r`, `xr_verify_s2_stubs`, and `xr_run_verified`.
- **1-Shot CLI Verification:** Added `--fix` and `--explain` flags to `xr check` (`crates/xr-cli/src/main.rs`).
- **Portable Skill & MCP Manifest:** `.agents/skills/xr-programming/SKILL.md` and `.agents/mcp/xr-mcp.json`, plus portable external model harness `benchmarks/agent_ab_pilot/external_bench_runner.py`.

---

## 3. Empirical `XR-AgentBench` Validation (`44` Blind Runs, `240` Adversarial Checks)

- [Pilot v1 (`Base-R` vs Bare `xr v0.4.0`)](AGENT_AB_PILOT_V0_4_0.md)
- [Phase 2 (`xr-programming` Skill, Compound Tooling & Multi-Tier `flash`/`pro`)](AGENT_AB_PHASE2_SKILL_MCP.md):
  `0.0%` Silent-Failure Rate across all fixed `xr` arms (`40/40` on `flash L1-fixed`, `flash L2`, and `pro L2` for both `--cran` and `--pure-r`), `8/8` `static_clean`, `8/8` `native_compiled` (`100%`) on `pro L2`, and up to **`54.625x`** runtime speedup (`8 ms` vs `437 ms` at `N = 300,000`, `2.8x`–`5.5x` fewer LOC on numerically sensitive workloads).
- [Case Study `T09` (Standalone Nelder-Mead Simplex & Niche MLE)](AGENT_AB_CASE_STUDY_NELDER_MEAD.md):
  `10/10` (`0.0%` SFR), `static_clean = TRUE`, `native_compiled = TRUE`, and `10/10` `--pure-r` across both `flash` and `pro` (`2.40x` single-NLL speedup).
