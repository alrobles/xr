# ADR-006: `xr v0.5.0` — Scientific Computing Ergonomics & Zero-Boilerplate `@native`

- **Author:** Angel Luis Robles Fernandez
- **Status:** Accepted
- **Boundary:** Clean-room MIT (`ADR-003`, `0% libR` in static compiler, CLI, and `xr-worker`)

---

## 1. Context & Empirical Motivation

Across `44` blind `XR-AgentBench` trials (`T01`–`T09`, `240` adversarial holdout checks), `xr v0.4.1` achieved `0.0%` Silent-Failure Rate, `100%` CRAN `@native` compilation on `pro`, and up to `54.625x` kernel speedups. However, two measurable bottlenecks remained:
1. **Agent Turn Overhead (`15–16.5` turns vs `5–7` in Base R):** Agents split every function into two layers (`_kernel` + R wrapper) and spent extra turns authoring ad-hoc boundary tests.
2. **Amdahl Bottleneck in Iterative Optimizers (`T09`):** Re-validating immutable `50,000`-element data vectors inside R closures (`function(th) nll(th, x, y, w)`) across `193` simplex evaluations erased the `1.4x`–`2.4x` kernel speedup (`181 ms` vs `182 ms` end-to-end).

---

## 2. Three Architectural Pillars for `v0.5.0`

1. **Pillar 1 — Interprocedural Closure Invariant Elision & Zero-Boilerplate Single-Function `# @native`:**
   - Extend `ContractAtom` (`LenEqConst`, `ScalarVarCmp`, `ElemScalarCmp`, `ElemVecCmp`, `NoDim`) and enforce all `# @requires` contracts directly in the checked `@native` C shim + `#![no_std]` Rust path (with `.xr_unchk_*` eliding all `O(N)` loop checks).
   - Add `crates/xr-hir/src/closure_elision.rs`: propagate immutable outer facts into nested closures `function(th, ...) { ... }`, rewriting inner calls on proven loop-aligned data vectors (`x, y, w`) to `.xr_unchk_<fn>` while keeping `O(1)` header checks and small non-loop vector scans (`theta`) intact.
2. **Pillar 2 — Scientific Computing `#![no_std]` Primitives:**
   - `Matrix<Numeric!finite>` zero-copy column-major indexing (`M[r, c]`, `nrow(M)`, `ncol(M)`).
   - 2-pass sequential scalar reductions (e.g., `max` + `sum(exp(x[i] - m))` for `logsumexp`/Akaike weights) without heap scratch arrays.
   - Fused stack multi-output `(val, grad)` returns (`c(e1, ..., eK)` or fixed `numeric(K)` buffers up to `K = 64`) with per-accumulator Kahan TwoSum compensation.
   - `libm` scientific intrinsics (`lgamma`, `expm1`, `atan2`, `hypot`).
3. **Pillar 3 — Automated Contract Boundary Fuzzing (`xr check --test-contracts` & `xr_verify_and_autofix`):**
   - Synthesize and run adversarial boundary probes (`NA`, `Inf`, fractional doubles for `Integer`, `1L` for `Logical!na`, length-recycling, domain bounds, `DataFrame` partial matching) in one compound verification command.

---

## 3. Measurable Acceptance Targets

- Median LLM turns for `xr v0.5.0` (`T01`–`T08`): drop from `16.5` (`v0.4.1`) to **`< 5` turns**.
- End-to-end `T09` Nelder-Mead MLE (`N = 50,000`): eliminate `O(N)` per-iteration re-validation via closure `.xr_unchk_*` elision for multi-fold end-to-end speedup.
- `T10_quadrature_lbfgs_mle` (`N = 20,000 × 16` `Matrix<Numeric!finite>` + fused `(NLL, grad)` + standalone L-BFGS): `10/10` holdouts (`0.0%` SFR) and `native_compiled = TRUE`.
