# ADR-005: Gradual Contracts (`Sound-Modulo-Dynamic`), `@native` SIMD Acceleration, and `v0.4.0` Quantitative Verdict

- **Status:** Accepted (`v0.4.0` Contract, following 3 design rounds + 2 quantitative evaluation rounds with 7 seats)
- **Organization:** alrobles Factory
- **References:** `docs/PRODUCT_DEFINITION.md`, `docs/MASTER_ROADMAP.md`, `docs/DEVELOPMENT_CONTRACT.md`, `docs/ADR-003-clean-room-gpl-boundary.md`, `docs/roadmap/XR_PRODUCT_ROADMAP_XRAN_GATE_AND_WINDOWS_LATAM.md`

---

## 1. Context and Motivation

In `xr v0.3.0`, `@native` lowering (`crates/xr-transpile/src/native_lower.rs` and `native_emit.rs`) loses SIMD vectorization and exhibits semantic soundness gaps compared to GNU R:
1. **LLVM vectorization killers:** the `usize -> f64 -> usize` cast (`1usize..=n` $\to$ `i as f64` $\to$ `(i as usize).saturating_sub(1)`) breaks `ScalarEvolution` (53-bit significand); internal `return -2` branches block `LoopVectorize`; `Rf_coerceVector(..., REALSXP)` doubles DRAM traffic on `INTSXP` indices; `abs`/`max`/`min` emit C FFI calls or invalid `? :` ternaries in Rust; and `xr run` compiles without `-C target-cpu=native`.
2. **IEEE-754 and R `.Call` soundness gaps:** `crates/xr-types/src/builtins.rs` propagates `NoNa ± NoNa -> NoNa` even though `Inf - Inf = NaN` and `0 * Inf = NaN`; `native_emit.rs` crashes with `-1` on `numeric(0)`; `OBJECT(s) == 1` (S3/S4 such as `Date`, `units`) is ignored; `ATTRIB` (`dim`, `names`) is silently stripped; and `R/*.R` containing `# @native` is not an input to `xr build --cran` (`crates/xr-transpile/src/cran.rs`).

Inspired by how **Rattle** (Anthropic) outperforms Safe Rust by hoisting contract invariants out of the inner loop, `xr` adopts **Gradual Contracts** without requiring strict typing or external SMT solvers (preserving **0% `libR`** under `ADR-003` and **Gate G2 `< 15 ms`**, `p50 ~ 5.24 ms`).

---

## 2. Gradual Contracts Architecture (`Sound-Modulo-Dynamic`)

1. **4-level IEEE-754 numeric lattice:**
   $$\text{MayContainNa}\ (\top) \;\sqsupset\; \text{NoNa} \;\sqsupset\; \text{Finite} \;\sqsupset\; \text{Interval}(\text{lo}, \text{hi}) \;\sqsupset\; \bot$$
   - `Numeric!finite` excludes `NA`, `NaN`, and $\pm\infty$.
   - `NoNa ± NoNa -> MayContainNa` (`Inf - Inf = NaN`); `Finite ±* Finite -> NoNa` (finite overflow produces $\pm\infty$, never `NaN`).
2. **`SoftPre` vs `HardPre`:** Standard `stopifnot(...)` guards at the start of an R function export a `SoftPre` (`0` false positives on dynamic R code; fails statically only on $\bot$ contradiction); `# @requires` and `: Numeric!finite` enforce `HardPre`.
3. **Roxygen-safe directives:** Single-`#` comments (`# @native`, `# @requires`, `# @ensures`) are standardized, invisible to `roxygen2` and `Rscript`, and preserved in the `xr-syntax` CST.
4. **`ContractEnv` + `DimUf` + `KernelProofCert` solver and 3-tier `GuardSchedule`:**
   - `Elided`: verified internal calls (Edge i / `# @ensures`).
   - `FusedSimdEpilogue`: reductions and fresh `Rf_allocVector` outputs in **1 single DRAM pass** with register bitmasks.
   - `HoistedPreScan`: prior validation for `@out` mutations or aliased *scatter* operations.
5. **CRAN portability (`ADR-003` + 3-OS):** `-C target-cpu=native` is used **exclusively** in the local `xr run` cache (`XR_NATIVE_CACHE_DIR`); it is **prohibited** in `src/Makevars` for `xr build --cran`, which uses portable compilation (and `cpuid` dispatch in later phases).

---

## 3. Multi-Agent Quantitative Verdict (2 Rounds × 7 Seats)

Evaluated against the Master Design rubric (`0–100`):
$$\text{Global} = 10 \times (0.25\,D_{\text{sem}} + 0.25\,D_{\text{perf}} + 0.20\,D_{\text{cran}} + 0.15\,D_{\text{agent}} + 0.15\,D_{\text{gov}})$$

| Decision | Winning Option | Mean R1 ± SD | Mean R2 ± SD | R2 Votes | Non-Negotiable Guardrails |
|---|---|---:|---:|---:|---|
| **D1 — SIMD Reductions** | **`D1-C`: Kahan-Neumaier SIMD8** by default (`fp="strict"` / `fp="fast"` opt) | `90.34 ± 1.59` | **`89.15 ± 1.85`** | **7/7** | Forbid FMA contraction in `TwoSum` (`black_box` / `-ffp-contract=off`); `rel_err == 0.0` under `+fma`; record `fp_mode` in `.xr-provenance.json`. *(BFGS calibration: `144` vs `1,963` seq evals, `13.6×` fewer).* |
| **D2 — CRAN Authoring** | **`D2-B`: `R/*.{R,r,xr}`** in `R/` via byte pre-filter + CST | `91.31 ± 0.75` | **`90.76 ± 0.92`** | **7/7** | Line-start anchored pre-filter `^\s*#\s*@(native\|requires\|ensures)\b` + CST confirmation; `0` diff on plain `.R` files; SHA-256 parity of `inst/stubs/<pkg>.d.xr` in `XRAN S2_AUTO_GATED`. |
| **D3 — R Attributes** | **`D3-B`: Structural fast-path** (`!OBJECT && !IS_S4_OBJECT` + `SHALLOW_DUPLICATE_ATTRIB`) | `91.51 ± 0.75` | **`90.64 ± 0.73`** | **7/7** | `PROTECT(out)` before `SHALLOW_DUPLICATE_ATTRIB` under `gctorture(TRUE)`; whitelist `{R_DimSymbol, R_DimNamesSymbol, R_NamesSymbol}`; precedence `dim > lhs names` (`2.25×` on named vectors, `1.58×` on `1000×1000`). |

---

## 4. `xr v0.4.0` Roadmap

- **Phase 0 (Soundness and ABI):** `!finite` in `xr-syntax`/`xr-hir`/`xr-types`, `builtins.rs` fix (`NoNa`), `HirExprKind::AssignSubset` (`flow-kill`), `__xr_m -> .xr_m` fix, valid Rust `abs`/`min`/`max`, `numeric(0)` + `XLENGTH` + `NA_INTEGER` + `D3-B` in `native_emit.rs`, `D2-B` + `R_init_<pkg>` + clean formatting without `#line`/`.xptr` in `cran.rs`, and `target-cpu=native` only in local `xr run`.
- **Phase 1 (Contract Engine and SIMD):** `ContractEnv` + `DimUf` + `KernelProofCert`, `0..n` `usize` loops, `GuardSchedule` (`FusedSimdEpilogue`, gather clamp, `Elided`), `kahan_simd8`, lints `XR0411`–`XR0412`.
- **Phase 2 (Bidirectional Donation and Portability):** `xr transpile --pure-r`, multi-version `cpuid` dispatch in CRAN, `.xr_unchk_*`.
- **Phase 3 (Agentic UX):** `XR0701`–`XR0703` diagnostics, `guard_tier` in MCP `xr_check`, and `# @ensures` chaining.
