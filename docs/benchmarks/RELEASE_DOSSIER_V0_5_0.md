# `xr` v0.5.0 — Release Dossier: Ergonomía Científica & Manual Completo

- **Release Version:** `v0.5.0` (`MIT`, `ADR-003`: `0% libR` in static compiler, CLI, and `xr-worker` binary linkage)
- **Author:** Angel Luis Robles Fernandez
- **Public Target:** `https://github.com/alrobles/xr`

---

## 1. Scientific Computing Ergonomics (`ADR-006`)

1. **Interprocedural Closure Invariant Elision & Zero-Boilerplate Single-Function `# @native`:**
   - Added [`crates/xr-hir/src/closure_elision.rs`](../../crates/xr-hir/src/closure_elision.rs) and updated [`crates/xr-hir/src/ensures_chain.rs`](../../crates/xr-hir/src/ensures_chain.rs) to propagate proven caller invariants across nested optimizer closures (`function(th) nll(th, x, y, w)` -> `.xr_unchk_nll(th, x, y, w)`), with mutation flow-kill soundness while keeping `O(1)` C entry guards on small fixed-length parameter vectors (`theta`).
   - Hardened single-function `# @native` C shims (`xr_is_fast_*_sexp` rejecting `LGLSXP`, validating `pre_scan_finite_check_vecs` even when `out_len == 0`, supporting `!is.object(...)`, `is.finite(...)`, `Inf`/`NaN`, early `return(...)`, `IntVec` `f64` domain casts, and `ScalarVarCmp` on `LenEqConst(1)` parameters).
2. **`Matrix<Numeric!finite>`, 2-Pass Reductions & Fused Stack `(val, grad)` Returns:**
   - Added 2D column-major zero-copy matrix indexing (`Q[i, j]`, `nrow(Q)`, `ncol(Q)`) and matrix dimension `ContractAtom`s (`LenEqMatDim`, `MatDimGe`, `MatDimEqConst`).
   - Added [`crates/xr-transpile/src/native_tuple.rs`](../../crates/xr-transpile/src/native_tuple.rs) for 2-pass sequential scalar reductions (`logsumexp`) and stack multi-output `(val, grad)` returns (`c(nll, g0, g1, g2)`, up to 64 elements with per-accumulator Kahan TwoSum compensation), plus `libm` intrinsics (`lgamma`, `expm1`, `atan2`, `hypot`).
3. **Automated Contract Boundary Fuzzer (`--test-contracts`) & `SKILL.md` v0.5.0:**
   - Added [`crates/xr-mcp/src/contract_fuzzer.rs`](../../crates/xr-mcp/src/contract_fuzzer.rs) and exposed `--test-contracts` on `xr check` and `"test_contracts": true` on `xr_verify_and_autofix`.
   - Updated [`.agents/skills/xr-programming/SKILL.md`](../../.agents/skills/xr-programming/SKILL.md) to the 1-command verification workflow.

---

## 2. Complete Code Manual (`docs/MANUAL.md`)

- Published [`docs/MANUAL.md`](../MANUAL.md): comprehensive 9-chapter Spanish reference manual covering installation, gradual 3-valued types (`AnyNa`/`NoNa`/`Finite`), row-polymorphic `DataFrame`s, `# @requires`/`# @ensures` contracts, `# @native` SIMD/Matrix/2-pass/`(val, grad)` kernels, closure `.xr_unchk_*` elision, bidirectional CRAN/`--pure-r` bridge, `XRAN`/`CAS`, and `--test-contracts` / `xr mcp`.

---

## 3. Empirical `XR-AgentBench v0.5.0` Results (`T01`–`T10`)

- Full report: [`docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md`](AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md)
- **`T01`–`T08` (`pro`):** Median LLM turns dropped from **`16.5` (`v0.4.1`) to `4.5` turns (`v0.5.0`)** (`-72.7%`, `< 5` turns) and median TTVS dropped from `135.59 s` to **`31.50 s`** (`4.30x` faster), with **`40/40` holdouts (`0.0%` SFR)** and **`8/8` `native_compiled`** (up to `146x` runtime speedup on `T02`).
- **`T09` (Nelder-Mead MLE `N = 50,000`):** Closure `.xr_unchk_*` elision (`1` call site) jumped end-to-end MLE speedup from `0.995x` (`v0.4.1`) to **`2.824x` (`pro`: `209 ms` -> `74 ms`)** and **`6.306x` (`flash`: `536 ms` -> `85 ms`)**, `10/10` holdouts (`0.0%` SFR).
- **`T10` (2D Quadrature `Matrix` + `(val, grad)` + Standalone Two-Loop L-BFGS):** `pro` `xr v0.5.0` completed cleanly in `164.89 s` (`11` turns, `pro_base_r` exceeded `300 s` budget), achieving **`1.55x`–`2.467x`** on `800k` `(val, grad)` and **`1.762x` (`pro`)** / **`1.270x` (`flash`)** on `320k` end-to-end L-BFGS MLE.
