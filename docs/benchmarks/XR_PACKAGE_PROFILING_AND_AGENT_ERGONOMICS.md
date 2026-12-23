# Empirical Profiling of the `xr` Ecosystem (`P1`–`P4`) and Agent Ergonomics Self-Critique

## 1. Executive Summary

This report documents empirical `P1`–`P4` measurements across the **22 `.xr` packages seeded in XRAN** (`20` ported R packages + `ucminfcpp.xr` + `ucminfrust.xr`), the **8 unported R packages** from the cohort of `30`, the latency breakdown of `xr run` vs `Rscript` vs persistent worker (`xr-worker`), the per-crossing `.Call` FFI cost (`W2b`), and kernel profiling (`W1` and `W3a`), along with a quantitative audit of real friction encountered when developing `.xr` code via autonomous agents.

---

## 2. `P1`: Static Compiler Performance and 30-Package Census

- **Functional `.xr` packages (`22`):** `341` `.xr` files, **`36,137` total LOC**.
- **Total `xr check` time across the 22 packages:** **`600.69 ms`** (**`60,159.2 LOC/s`**).
- **Per-phase breakdown:** Parse `6.99%`, HIR `2.57%`, Typecheck+Lint+Contracts `89.24%` (multi-agent audit note: the `typecheck_us` timer in `pkg_check.rs` includes double-pass checking, linter, and `NAMESPACE` contract validation).
- **Diagnostics across the 22 functional packages:** `671` warnings (`0` errors):
  - `XR0301` (symbol not found in lexical scope): **`538`** (`80.2%`)
  - `XR0409` (R-style semicolon `;`): **`100`** (`14.9%`)
  - `XR0406`: `17`, `XR0408`: `7`, `XR0405`: `7`, `XR0504`: `1`, `XR0407`: `1`.

### Census of the 8 Unported R Packages (`8/28 = 28.6%` rejected)
Only **`38` total errors** blocked the `8` packages after `xr port`:
- `XR0502` (unresolved symbols/re-exports/S4/`extendr` in `NAMESPACE`): **`32` errors** (`maxentrust`, `xbioclim`, `ecointeraction`, `interseekr`, `virtualsp`).
- `XR0101` (numeric/integer truthiness `if (n)` where `xr` requires `Logical`): **`3` errors** (`rclay`: 1, `rprithvi`: 1, `xplus`: 1 — each blocked by a single `XR0101`).
- `XR0503` (optional references to `Suggests` / `requireNamespace` packages): **`3` errors**.

---

## 3. `P2`: Latency Breakdown (`xr run` vs `Rscript` vs Persistent Worker)

Median of 15 warm runs (`hyperfine` + `xr-worker` protocol harness) on `W1` (`N = 15,000`, `D = 28`):

| Phase / Execution Mode | Median (ms) | Technical Reading |
|---|---:|---|
| `xr check` (single `W1` script) | **5.66 ms** | Static checker costs `< 3%` of total CLI time. |
| Base `Rscript --vanilla` startup | **95.64 ms** | Fixed cold-process GNU R cost. |
| `Rscript` + `library(ucminfrust)` | **100.44 ms** | `#![no_std]` without `Rcpp.so`: **+4.80 ms** over base R. |
| `Rscript` + `library(ucminfcpp)` | **151.07 ms** | Loading `Rcpp.so` + C++ runtime costs **+50.63 ms** extra. |
| Cold `xr run` (`W1` + `ucminfrust.xr`) | **212.57 ms** | Tied with cold `Rscript` (**205.77 ms**). |
| Warm `xr-worker` `EVAL` (with `svg()` per eval) | **61.65 ms** | Initial boot `178.70 ms`; **3.45x** faster than cold `xr run`. |
| Headless persistent pipe (without `svg()`) | **60.18 ms** | Saves **1.47 ms** of framing/device overhead; the rest (`~60 ms`) is actual solve compute. |

---

## 4. `P3`: Why `R` and `xr` Are Tied and Where to Accelerate

### 4.1 `W1` Breakdown Inside GNU R (`1,750` evaluations = 50 solves)
- `X_feat %*% par` (BLAS `dgemv`): `465 ms`
- `ifelse(eta >= 0, ...)` (current evaluation + gradient): **`1,617 ms`** (allocates multiple temporary vectors of `15,000` doubles per evaluation)
- Branchless formulation without `ifelse` (`pmax.int` + `log1p(exp(-abs(eta)))` + `plogis`): **`736 ms`** (**`2.20x`** faster in the nonlinearity)
- `crossprod(X_feat, prob - y)`: `528 ms`
- **Full `W1` solve:** `64.0 ms` (base) -> **`43.0 ms`** (branchless, **`1.49x`** faster in pure R).

### 4.2 Pure `.Call` FFI Crossing Cost (`W2b`: `D=40`, `sum(x*x)`, `405` crossings, 100x batch)
| Stack | Median / solve (ms) | Crossings | µs / FFI crossing |
|---|---:|---:|---:|
| `R + ucminfcpp` (`Rcpp::Function`) | `0.24 ms` | `405` | **`0.593 µs`** |
| `xr + ucminfcpp-xr` (`Rcpp::Function`) | `0.23 ms` | `405` | **`0.568 µs`** |
| `R + ucminfrust` (`R_alloc` + `Rf_eval`) | **`0.19 ms`** | `405` | **`0.469 µs`** |
| `xr + ucminfrust-xr` (`R_alloc` + `Rf_eval`) | **`0.19 ms`** | `405` | **`0.469 µs`** |

`#![no_std]` reverse communication with `R_alloc` in Rust is **~21% faster per FFI crossing** than `Rcpp::Function`.

### 4.3 `W3a` Rust vs C++17 Gap (`N=25,000`, `D=28`, 25 starts)
- **V0 (`colmajor + extern "C" exp/log1p`):** `1,485.22 ms` (`72` reads with `200 KB` stride per site + opaque FFI calls).
- **V1 (`[f64; 6]` hoisted on stack + `std` `exp`/`ln_1p`):** `1,094.12 ms` (**`1.357x`**, `max_diff = 1.11e-16`).
- **V2 (`X_feat` row-major `[25000, 28]` + `-C target-cpu=native`):** **`706.41 ms`** (**`2.102x`**, `max_diff = 1.11e-16`), completely closing the gap against C++17. *(Audit note: in V2 the polynomial expansion is precomputed once during matrix construction; an end-to-end comparison requires including that preparation inside the `XPtr` constructor).*

---

## 5. `P4`: Honest Self-Critique of Agent Ergonomics in `xr`

1. **Loss of lexical scope after `if/else` (`crates/xr-types/src/checker.rs`):** Variables assigned in both branches (`con <- ...`) disappear after the block, generating **`20` false `XR0301`s** in a single `109`-line file (`R/ucminf.xr`) and contributing to the `538` `XR0301`s in the catalog.
2. **`.Call()` blind to `src/init.c`:** The checker emits false `XR0301`s on C symbols registered in `R_CallMethodDef[]` and **failed to detect** an arity mismatch (`3` vs `4` arguments missing `rho <- environment()`) that caused a runtime `segfault`.
3. **Exit code asymmetry in `xr check <script.xr>`:** Returns `exit 1` for a style warning (`XR0409` `;`), whereas `xr check <pkg_dir>` and `xr run` only fail on `Severity::Error`.
4. **Rejection of `8/28` (`28.6%`) idiomatic R packages:** `3` of them blocked by a single `XR0101` (`if (n)`) and `5` by `XR0502`/`XR0503`.
5. **Cognitive tax of `<:` vs `:`:** LLMs default to emitting `:` or `->` before correcting to `<:`, adding extra `check -> fix` turns.
6. **`0x` runtime reward for typing:** The transpiler erases all types to plain R (`1.00x` in interpreted compute), charging the annotation cost without yet delivering `@native -> XPtr` compilation or vectorized lowering.

> Raw data is in `benchmarks/profiling_poc/profile_results.json`.
