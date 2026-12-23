# `XR-AgentBench v0.5.0` — Scientific Ergonomics (`T01`–`T10`)

Author: **Angel Luis Robles Fernandez**

Reproducible blind paired evaluation of **`xr v0.5.0`** (single-function `# @native`, interprocedural closure `.xr_unchk_*` elision, `Matrix<Numeric!finite>` 2D zero-copy indexing, 2-pass sequential scalar reductions, fused stack `(val, grad)` tuple returns, and automated `--test-contracts` boundary fuzzing) against **`xr v0.4.1`** and **Base R**.

All machine-readable metrics are stored in [`benchmarks/agent_ab_pilot/results_v050_scientific.json`](../../benchmarks/agent_ab_pilot/results_v050_scientific.json).

---

## 1. Executive Summary (`v0.4.1` vs `v0.5.0`)

| Benchmark Suite | Metric | `Base R` (`pro`) | `xr v0.4.1` (`pro`) | `xr v0.5.0` (`pro`) | Delta (`v0.4.1` -> `v0.5.0`) |
| :--- | :--- | ---: | ---: | ---: | :--- |
| `T01`–`T08` | **Median LLM turns** | — | `16.5` | **`4.5`** | **`-72.7%`** (`< 5` turns) |
| `T01`–`T08` | **Median TTVS (`s`)** | — | `135.59 s` | **`31.50 s`** | **`4.30x` faster** |
| `T01`–`T08` | Holdouts passed | `40/40` | `40/40` | **`40/40` (`0.0%` SFR)** | `0.0%` SFR (`CRAN` + `pure-R`) |
| `T01`–`T08` | `@native` compiled | — | `8/8` | **`8/8` (`100%`)** | Parity restored after `T03`/`T06` 1-line fixes |
| `T09` (Nelder-Mead MLE, `50k`) | Closure elisions | — | `0` | **`1`** (`.xr_unchk_asymmetric_niche_nll`) | Interprocedural closure elision |
| `T09` (Nelder-Mead MLE, `50k`) | End-to-end MLE time | `209 ms` | `182 ms` (`0.995x`) | **`74 ms` (`2.824x`)** | **`+2.84x`** (`flash`: `0.995x/1.333x` -> **`6.306x`**) |
| `T10` (Quadrature 2D + L-BFGS) | Agent completion | `>300 s` (budget exceeded) | N/A | **`164.89 s`** (`11` turns) | Completed cleanly inside budget |
| `T10` (`800k` `(val, grad)`) | Single kernel latency | `31 ms` (`flash`: `74 ms`) | N/A | **`20 ms`** (`flash`: **`30 ms`**) | **`1.55x`** (`pro`) / **`2.467x`** (`flash`) |
| `T10` (`320k` L-BFGS MLE) | End-to-end MLE time | `606 ms` (`flash`: `663 ms`) | N/A | **`344 ms`** (`flash`: **`522 ms`**) | **`1.762x`** (`pro`) / **`1.270x`** (`flash`) |

---

## 2. `T01`–`T08` Agent Turn & Latency Reduction (`pro`)

Scored with untouched [`benchmarks/agent_ab_pilot/holdout_judge.R`](../../benchmarks/agent_ab_pilot/holdout_judge.R):

| Task | Turns | Wall (`s`) | Tokens | Holdouts (`CRAN`) | Holdouts (`--pure-r`) | `@native` Compiled | Native Kernel(s) |
| :--- | ---: | ---: | ---: | ---: | ---: | :---: | :--- |
| `T01_asymmetric_suitability` | `4` | `21.67` | `98,962` | `5/5` | `5/5` | Yes | `asymmetric_suitability[fused_simd_epilogue,kahan_simd8]` |
| `T02_compensated_quad_nll` | `6` | `65.25` | `155,311` | `5/5` | `5/5` | Yes | `shifted_quad_loss[fused_simd_epilogue,kahan_simd8]` |
| `T03_raster_lut_gather` | `4` | `24.76` | `100,311` | `5/5` | `5/5` | Yes | `project_suitability_grid[hoisted_pre_scan,kahan_simd8]` |
| `T04_occurrence_schema_qc` | `5` | `44.94` | `133,009` | `5/5` | `5/5` | Yes (pure R) | `—` |
| `T05_akaike_weights` | `6` | `35.67` | `134,800` | `5/5` | `5/5` | Yes | `compute_aic`, `akaike_weights` (`kahan_simd8`) |
| `T06_growing_degree_days` | `4` | `27.33` | `101,504` | `5/5` | `5/5` | Yes | `daily_gdd[fused_simd_epilogue,kahan_simd8]` |
| `T07_shannon_diversity` | `4` | `24.55` | `98,289` | `5/5` | `5/5` | Yes | `shannon_diversity[fused_simd_epilogue,kahan_simd8]` |
| `T08_spatial_block_folds` | `5` | `54.78` | `173,824` | `5/5` | `5/5` | Yes (pure R) | `—` |

Runtime speedups (`N = 300,000` paired against `pro_base_r`):
- `T01_asymmetric_suitability`: `8 ms` -> `7 ms` (**`1.143x`**)
- `T02_compensated_quad_nll`: `133 ms` -> `1 ms` (**`133.0x`**)
- `T03_raster_lut_gather`: `2 ms` -> `1 ms` (**`2.00x`**)
- `T06_growing_degree_days`: `6 ms` -> `1 ms` (**`6.00x`**)

### Transparent Note on Two 1-Line Compiler Fixes Surfaced by the Blind Run
The initial blind `T01`–`T08` evaluation surfaced two single-line compiler edge cases on untouched agent solutions:
- `T03`: `render_domain_elem_prescan` emitted `1.0_f64` against `&[i32]` for `IntVec` `all(cell_idx >= 1L)`. Casting `(__v as f64)` resolved `E0308` cleanly (`8/8` `native_compiled`).
- `T06`: `render_hoisted_c_guards` skipped `ScalarVarCmp` (`tbase < tupper`) when scalar parameters were declared with `length(tbase) == 1L` and indexed as `tbase[1L]`. Adding `is_scalar_or_len1` restored `5/5` holdouts (`40/40`, `0.0%` SFR) without modifying any blind agent solution.

---

## 3. `T09` Nelder-Mead Simplex & Asymmetric Niche MLE (`N = 50,000`)

Scored with untouched [`benchmarks/agent_ab_pilot/nelder_mead_judge.R`](../../benchmarks/agent_ab_pilot/nelder_mead_judge.R):

| Config | Turns | Holdouts (`CRAN` / `pure-R`) | Elided Calls | `NLL 300k` (`Base-R` -> `xr`) | `MLE 50k` (`Base-R` -> `xr`) | `MLE 50k` Speedup |
| :--- | ---: | :---: | ---: | ---: | ---: | ---: |
| `flash_xr_skill_mcp` | `13` | `10/10` / `10/10` | `1` | `21 ms` -> `5 ms` (**`4.20x`**) | `536 ms` -> `85 ms` | **`6.306x`** (vs `1.333x` in `v0.4.1`) |
| `pro_xr_skill_mcp` | `17` | `10/10` / `10/10` | `1` | `9 ms` -> `3 ms` (**`3.00x`**) | `209 ms` -> `74 ms` | **`2.824x`** (vs `0.995x` in `v0.4.1`) |

Interprocedural closure invariant elision (`closure_elision.rs`) rewrote `function(th) asymmetric_niche_nll(th, x, y, w)` inside `fit_asymmetric_niche` to `.xr_unchk_asymmetric_niche_nll(th, x, y, w)`, eliminating `O(N)` per-iteration finiteness and positivity scans across all `193` simplex evaluations while preserving `O(1)` C guards on `th` (`max_err = 4.58e-7`).

---

## 4. `T10` Out-of-Sample 2D Quadrature + Fused `(val, grad)` + Two-Loop L-BFGS

Scored with [`benchmarks/agent_ab_pilot/t10_lbfgs_judge.R`](../../benchmarks/agent_ab_pilot/t10_lbfgs_judge.R) (written strictly after all 4 blind runs completed):

| Config | Turns | Wall (`s`) | Holdouts | `@native` Backend | `800k` `(val, grad)` | `320k` L-BFGS MLE | `MLE` Evals / Err |
| :--- | ---: | ---: | :---: | :--- | ---: | ---: | :--- |
| `flash_base_r` | `8` | `86.52` | `9/10` | `—` | `74 ms` | `663 ms` | `43` / `4.98e-11` |
| `flash_xr_skill_mcp` | `14` | `198.34` | `9/10` | `local-rustc` | **`30 ms` (`2.467x`)** | **`522 ms` (`1.270x`)** | `43` / `4.98e-11` |
| `pro_base_r` | `6` | `300.03` (timeout) | `9/10` | `—` | `31 ms` | `606 ms` | `43` / `4.98e-11` |
| `pro_xr_skill_mcp` | `11` | **`164.89`** | `9/10` | `local-rustc` | **`20 ms` (`1.550x`)** | **`344 ms` (`1.762x`)** | `43` / `4.98e-11` |

- Both `flash` and `pro` `xr v0.5.0` solutions compiled `quadrature_niche_val_grad` (2D `Matrix<Numeric>` column-major indexing `Q[i, j]`, 2-pass log-sum-exp, and fused stack 4-tuple `c(nll, g0, g1, g2)` with per-accumulator Kahan TwoSum) to native `x86_64` `local-rustc` machine code on the first run.
- All 4 arms (`Base-R` and `xr`) passed `9/10` holdouts identically (`H02`–`H10`, `0` discrepancies, `H01` Rosenbrock hitting `maxit = 300L` under Armijo-only backtracking without Wolfe curvature zoom).
