---
name: xr-programming
description: Authoritative guide for writing zero-overhead, contract-verified Extended R (.xr) numeric kernels, R wrappers, and dual CRAN/pure-R packages using xr v0.4.0+.
---

# Extended R (`xr`) Programming Skill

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
  - `Numeric` (double/numeric), `Integer` (strictly `is.integer` at C-ABI/R boundaries), `Logical` (boolean; use `Logical!na` for conditions in `if (...)` / `stopifnot(...)`), `Character`, `DataFrame<{ col: Numeric!finite, ..R }>`.
  - Higher-order & container types: `Function` (for callback/closure parameters, e.g. `fn: Function`) and `List` (for named R `list(...)` return values, e.g. `: List`).
  - `!na`: guaranteed free of `NA` / `NaN`.
  - `!finite`: guaranteed finite (`!na` + no `Inf`/`-Inf`).
  - **Integer literals:** Use `0L`, `1L`, `2L` for `Integer` constants (`0`, `1`, `2` are `Numeric`/double in R).
  - **Sum widening:** `Finite + Finite` widens to `Numeric` (`NoNa`) in `xr-types` because floating-point sums can overflow to `Inf`. Return `: Numeric` (not `: Numeric!finite`) from reduction kernels or check `is.finite(acc)` in the outer R wrapper.

## 2. Two-Layer `# @native` `#![no_std]` Architecture

Split every performance-critical function into **two layers**:

1. **Inner `# @native` kernel** (compiles to `#![no_std]` Rust `AVX2+FMA`/`SSE2`/`NEON` + C99 fallback):
   - **Map kernel pattern** (at most ONE preallocated output vector, returned directly):
     ```r
     # @native
     # @requires length(x) == length(w), length(scale) == 1L
     # @ensures length(result) == length(x)
     weighted_shift_kernel <- function(
       x: Numeric!finite,
       w: Numeric!finite,
       scale: Numeric!finite
     ): Numeric {
       out <- numeric(length(x))
       for (i in seq_along(x)) {
         out[i] <- (x[i] * w[i]) * scale
       }
       out
     }
     ```
   - **Scalar reduction pattern** (`Kahan-SIMD8` auto-detected on `acc <- acc + ...`):
     ```r
     # @native
     # @requires length(x) == length(y)
     dot_energy_kernel <- function(x: Numeric!finite, y: Numeric!finite): Numeric {
       acc <- 0.0
       for (i in seq_along(x)) {
         acc <- acc + x[i] * y[i]
       }
       acc
     }
     ```
   - **1-based clamped table gather** (`Integer!na` index vector):
     ```r
     # @native
     # @requires length(tbl) >= 1L
     # @requires all(idx >= 1L), all(idx <= length(tbl))
     table_lookup_kernel <- function(tbl: Numeric!finite, idx: Integer!na): Numeric {
       out <- numeric(length(idx))
       for (i in seq_along(idx)) {
         out[i] <- tbl[idx[i]]
       }
       out
     }
     ```
   - **What `XR0405` FORBIDS inside `# @native`:**
     - `ifelse(...)` — use `if (cond) a else b` inside the `for` loop.
     - Multiple local scratch arrays (e.g. `tmp <- numeric(n); out <- numeric(n)`). Split multi-pass algorithms into separate `@native` kernels or compute reductions/orchestration in R.
     - Reading from local arrays (`tmp[i]`) inside `@native` — index only formal vector parameters.
     - `for` bounds not derived from a formal vector parameter (`for (i in seq_along(x))`, `1L:length(x)`).
     - Random-access scatter (`counts[idx[i]] <- counts[idx[i]] + 1.0`) — use `tabulate(idx, nbins)` in the R wrapper instead.
     - `<<-`, `eval()`, `substitute()`, `$`, `pkg::sym`, nested closures, `...`.

2. **Outer R wrapper** (enforces full R/S3/dimension contracts & empty-input fast paths):
   - Always validate public R inputs explicitly before calling the `@native` kernel:
     - Type & attribute guards: `is.numeric(x)`, `is.integer(idx)` (when strict integer is required), `is.null(dim(x))`, `!is.object(x)`, `!is.list(x)`.
     - Finiteness & domain guards: `all(is.finite(x))`, `!anyNA(idx)`, range/length invariants.
     - Empty-vector handling (`if (length(x) == 0L) return(numeric(0L))`) before `@native` indexing.
   - Annotate the wrapper with `# @requires ...` and `# @ensures ...`; `xr build --cran` and `xr build --pure-r` automatically synthesize deduplicated `stopifnot(...)` checks from `# @requires` and `!finite`/`!na` parameter types.

## 3. Fast 2-Turn Verification Workflow

- **If `xr` MCP tools are available (`xr mcp`):**
  1. `xr_verify_and_autofix`: auto-applies `MachineApplicable` fixes, formats CST, checks types/contracts (`deny_warnings = true`), and returns SIMD `guard_tier` + `fp_mode` + inline `explain` remediation.
  2. `xr_run_verified`: verifies `--deny-warnings` and runs your test script inside the warm `xr-worker` daemon.
  3. For packages: `xr_verify_s2_stubs` (checks `inst/stubs/<pkg>.d.xr` `S2_AUTO_GATED` SHA-256 parity) and `xr_donate_pure_r` (exports zero-residue standard R).

- **If using the CLI directly:**
  ```bash
  xr check --fix --explain --deny-warnings solution.xr
  xr run --deny-warnings --daemon test_solution.xr
  ```
  For CRAN / pure-R package builds:
  ```bash
  xr build --cran . --out dist-cran
  xr build --pure-r . --out dist-pure-r
  ```
