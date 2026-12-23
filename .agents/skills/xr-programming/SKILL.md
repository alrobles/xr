---
name: xr-programming
description: Authoritative guide for writing zero-overhead, contract-verified Extended R (.xr) numeric kernels, R wrappers, and dual CRAN/pure-R packages using xr v0.5.0+.
---

# Extended R (`xr`) Programming Skill (`v0.5.0`)

Author: Angel Luis Robles Fernandez (alrobles Factory)

Use this skill whenever writing, checking, compiling, or donating `.xr` code or annotated `.R` (`D2-B`) code.

## 1. Type Syntax & Lattice Rules (Exact)

- **Function signatures ALWAYS use `:` (never `<:` or `->`):**
  ```r
  normalize_signal <- function(x: Numeric!finite, scale: Numeric!finite = 1.0): Numeric {
    ...
  }
  ```
- **Local bindings use `<:` (optional):**
  ```r
  n <: Integer!na <- length(x)
  flag <: Logical!na <- n > 0L
  ```
- **Types & Refinements:**
  - `Numeric` (double/numeric), `Integer` (strictly `is.integer` at C-ABI/R boundaries), `Logical` (boolean; use `Logical!na` for conditions in `if (...)` / `stopifnot(...)`), `Character`, `Matrix<Numeric!finite>`, `DataFrame<{ col: Numeric!finite, ..R }>`.
  - Higher-order & container types: `Function` (callback/closure parameter, e.g. `fn: Function`) and `List` (named R `list(...)` return values, e.g. `: List`).
  - `!na`: guaranteed free of `NA` / `NaN`; `!finite`: guaranteed finite (`!na` + no `Inf`/`-Inf`).
  - **Integer literals:** Use `0L`, `1L`, `2L` for `Integer` constants (`0`, `1`, `2` are `Numeric`/double in R).
  - **Sum widening:** `Finite + Finite` widens to `Numeric` (`NoNa`) because floating-point sums can overflow to `Inf`. Return `: Numeric` from reduction kernels.

## 2. Single-Function `# @native` & Scientific Kernels (`v0.5.0`)

In `xr v0.5.0`, `# @native` directly enforces `# @requires` and parameter type contracts in `#![no_std]` Rust + C (`is.numeric`, `is.integer`, `is.matrix`, `is.null(dim(...))`, lengths, scalar bounds, and fused element-wise finiteness/domain checks). **No 2-layer `_kernel` + R wrapper split is needed** when `# @requires` expresses the contract!

- **Empty-input rule:** If empty vectors (`numeric(0L)` / `integer(0L)`) are valid inputs (returning `numeric(0L)` or `0.0`), do **NOT** write `length(x) >= 1L` in `# @requires` — `# @native` already handles length-0 loops cleanly while still validating the other arguments.
- **Single-function `# @native` NLL / reduction (`Kahan-SIMD8` auto-detected):**
  ```r
  # @native
  # @requires is.null(dim(x)), is.null(dim(y)), is.null(dim(w)), length(theta) == 3L
  # @requires length(x) == length(y), length(x) == length(w), all(y >= 0.0), all(w > 0.0)
  niche_nll <- function(theta: Numeric!finite, x: Numeric!finite, y: Numeric!finite, w: Numeric!finite): Numeric {
    mu <- theta[1L]
    sigma <- exp(theta[2L])
    kappa <- exp(theta[3L])
    acc <- 0.0
    for (i in seq_along(x)) {
      s <- if (x[i] >= mu) sigma else sigma * kappa
      eta <- -0.5 * ((x[i] - mu) / s)^2
      acc <- acc + w[i] * (exp(eta) - y[i] * eta)
    }
    acc
  }
  ```
- **2D `Matrix<Numeric!finite>`, 2-pass reductions & fused `(val, grad)` stack tuple returns:**
  - Use `Q[i, j]`, `nrow(Q)`, `ncol(Q)` for zero-copy column-major 2D matrix indexing.
  - Sequential 2-pass loops (e.g. pass 1 max `m_i`, pass 2 `sum(exp(u - m_i))` for `logsumexp`, or pass 1+2 for `(val, grad)`) lower directly inside one `# @native` kernel.
  - Return `c(nll, g0, g1, g2)` (up to 64 elements) on the stack with automatic Kahan TwoSum compensation on every loop-accumulated scalar!
  - Supported `libm` intrinsics: `exp`, `expm1`, `log`, `log1p`, `lgamma`, `sqrt`, `abs`, `sin`, `cos`, `tanh`, `atan2`, `hypot`.
- **Interprocedural closure invariant elision:**
  - When an outer function validates `x, y, w` (or `Q, y, weights`) via `# @requires` / `!finite` and passes `function(th) niche_nll(th, x, y, w)` to an optimizer, `xr` automatically rewrites the closure call to `.xr_unchk_niche_nll(...)`, eliding `O(N)`/`O(N*K)` checks per optimizer iteration while preserving `O(1)` checks on `th`.
- **Non-`@native` R functions (e.g. optimizers, DataFrames, S3):**
  - `Integer!na`, `Logical!na`, `Matrix<...>`, `DataFrame<{...}>`, and `Function` automatically synthesize `is.integer`, `is.logical`, `is.matrix`, `is.data.frame` + column checks, and `is.function` in `stopifnot(...)`.
  - For plain 1D `Numeric!finite` parameters in non-`@native` functions, include `is.numeric(x), !is.object(x), is.null(dim(x))` (and `length(s) == 1L` for scalars) in `# @requires`.
- **What `XR0405` still forbids inside `# @native`:** `ifelse(...)` (use `if (c) a else b`), reading/writing multiple local scratch arrays, random-access scatter (`counts[idx[i]] <- ...`), `<<-`, `eval()`, `$`, `pkg::sym`, nested closures, `...`.

## 3. One-Command Verification Workflow (`< 5` Turns)

1. Write `solution.xr` once cleanly with complete types and `# @requires` contracts.
2. Run **ONE** compound verification command (or `xr_verify_and_autofix` with `test_contracts = true`):
   ```bash
   xr check --fix --explain --test-contracts --deny-warnings solution.xr && bash smoke_test.sh
   ```
   `--test-contracts` automatically fuzzes `NA`, `Inf`, `TRUE`-for-numeric, fractional-double-for-int, matrix-for-1D, multiple-length recycling, missing DataFrame columns, and domain bounds in `< 0.2s`.
3. Once that command exits `0` and prints `SMOKE_OK`, call `finish` immediately — do **not** spend extra turns writing manual shell boundary tests.
