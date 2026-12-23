# Complete Extended R Programming Manual (`xr v0.6.1`)

**Author:** Angel Luis Robles Fernandez

This manual provides end-to-end documentation for the **`xr` (Extended R)** language, its `clean-room` static compiler (`0% libR` in the CLI), its gradual type system, design by contracts, `# @native` numeric kernels in `#![no_std]` Rust SIMD (`Kahan-SIMD8`), interprocedural `.xr_unchk_*` elision in optimizer closures, the bidirectional bridge with classic R / CRAN, and the agentic workflow with `xr mcp` and `--test-contracts`.

---

## Chapter 1. Installation, Clean-Room Architecture (`ADR-003`), and Unified CLI

### 1.1 Design Principle (`ADR-003`)
- The main `xr` binary is written entirely in MIT-licensed Rust (without linking GPL-2+ `libR`).
- When actual R code execution is required (`xr run`, `xr repl`, `--test-contracts`), `xr` delegates over IPC to a separate process (`xr-worker`) that isolates `libR` and `longjmp` / `SIGSEGV` traps.

#### 1.1.1 Why Out-of-Process IPC? Isolating `libR` Traps (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)
Linking `libR` directly inside a Rust process breaks both `ADR-003` (MIT vs GPL-2+) and Rust's memory/stack invariants. `xr-worker` isolates four C runtime traps in a sanitized `Rscript --vanilla` child process (`Command::env_clear()`), communicating over hex-framed stdio IPC (`EVAL`, `INSPECT`, `SLICE`, `PROVENANCE`, `QUIT` -> `XR_OK` / `XR_ERR`):

| Trap / Hazard | Why In-Process `libR` Fails | How `xr` Isolates It |
| :--- | :--- | :--- |
| **`longjmp` (`Rf_error`, `stop`, OOM)** | Non-local C `longjmp` across Rust frames skips `Drop` destructors and causes immediate Undefined Behavior | `xr-worker` catches errors inside R (`tryCatch` + `withCallingHandlers` + `srcref`) and emits `XR_ERR`; `# @native` CRAN kernels return `i32` (`-5`) so C99 calls `Rf_error` only after Rust returns |
| **`SIGSEGV` / `SIGBUS` / `SIGABRT`** | A segfault in a third-party C/C++/Fortran `.so` crashes the host CLI, LSP, or MCP server | Terminates only the child `Rscript`; `roundtrip_eval` detects `EOF` and respawns a clean worker (`worker_generation + 1`) |
| **`SIGINT` in tight loops** | Waiting on a session `Mutex` blocks cancellation of runaway numerical code | `WorkerControlHandle` sends `SIGINT` lock-free via `AtomicU32` PID; R's `interrupt` handler emits `XR_ERR` while keeping `.GlobalEnv` intact |
| **`PROMSXP` lazy promises & active bindings** | Naive C inspection forces `delayedAssign` / `makeActiveBinding` side effects | `INSPECT` and `SLICE` guard `bindingIsActive` and `env_binding_are_lazy` / `.xr_safe_env$evaluated` before reading values |

See the full deep-dive in [XR_WORKER_IPC_AND_LIBR_TRAPS.md](XR_WORKER_IPC_AND_LIBR_TRAPS.md).
- `.xr` source files can be compiled into:
  1. **Native CRAN package (`xr build --cran`)**: generates `.R` wrappers, a C shim (`src/xr_native_shim.c`), and `#![no_std]` Rust kernels (`src/rust/xr_native_kernels.rs`) with runtime `cpuid` dispatch (`AVX2+FMA` -> `SSE2`/`NEON` -> ISO C99 fallback), ready for `R CMD check --as-cran` with `0 NOTEs`.
  2. **Zero-residue standard R (`xr transpile --pure-r` / `xr build --pure-r`)**: strips all type annotations, transforms `# @requires` into deduplicated `stopifnot(...)` calls, and rewrites `.xr_unchk_<fn>` back to the original `<fn>` name (`codetools::checkUsage == 0`).

### 1.2 Installation (Unix & Windows PowerShell)

#### 1.2.1 Option A — Prebuilt Binaries (No Rust / `cargo` Required)
Download the release archive for your platform (`x86_64` Linux, Apple Silicon macOS, or `x86_64` Windows) from `https://github.com/alrobles/xr/releases/latest`:

- **Linux (`x86_64`) / macOS (`aarch64`):**
  ```bash
  tar -xzf xr-v*-*.tar.gz
  mkdir -p ~/.local/bin
  install -m 0755 xr-v*/bin/xr xr-v*/bin/xr-worker ~/.local/bin/
  xr --version
  ```
- **Windows (`PowerShell`, non-admin):**
  ```powershell
  Expand-Archive -Path .\xr-v*-x86_64-pc-windows-msvc.zip -DestinationPath "$env:TEMP\xr_dist" -Force
  $xrBin = "$env:USERPROFILE\.xr\bin"
  New-Item -ItemType Directory -Force -Path $xrBin | Out-Null
  Copy-Item "$env:TEMP\xr_dist\xr-v*\bin\xr.exe", "$env:TEMP\xr_dist\xr-v*\bin\xr-worker.exe" $xrBin -Force
  $env:PATH = "$xrBin;$env:PATH"
  [Environment]::SetEnvironmentVariable("PATH", "$xrBin;" + [Environment]::GetEnvironmentVariable("PATH", "User"), "User")
  xr --version
  ```

#### 1.2.2 Option B — Installing Rust & `cargo` (`rustup`, `rustc >= 1.89`) and Building from Source

- **Unix (Linux & macOS `bash` / `zsh`):**
  1. Ensure a C compiler and `git` are installed (`sudo apt install -y build-essential curl git` on Debian/Ubuntu, or `xcode-select --install` on macOS).
  2. Install `rustup` (which installs `rustc` and `cargo`):
     ```bash
     curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
     source "$HOME/.cargo/env"
     rustc --version && cargo --version
     ```
  3. Clone and build `xr` + `xr-worker`:
     ```bash
     git clone https://github.com/alrobles/xr.git && cd xr
     cargo build --release --locked -p xr-cli -p xr-worker
     mkdir -p ~/.local/bin
     cp target/release/xr target/release/xr-worker ~/.local/bin/
     xr --version
     ```

- **Windows (`PowerShell`):**
  1. Install `rustup` (`rustc` + `cargo`) using `winget` (or the official `rustup-init.exe` installer):
     ```powershell
     winget install --id Rustlang.Rustup -e --source winget
     # Fallback if winget is unavailable:
     # Invoke-WebRequest -Uri https://win.rustup.rs/x86_64 -OutFile "$env:TEMP\rustup-init.exe"
     # & "$env:TEMP\rustup-init.exe" -y
     $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
     rustc --version; cargo --version
     ```
  2. *(Optional, for `# @native` CRAN SIMD staticlibs via Rtools):*
     ```powershell
     rustup target add x86_64-pc-windows-gnu
     ```
  3. Clone and build `xr` + `xr-worker`:
     ```powershell
     git clone https://github.com/alrobles/xr.git
     Set-Location xr
     cargo build --release --locked -p xr-cli -p xr-worker
     $xrBin = "$env:USERPROFILE\.xr\bin"
     New-Item -ItemType Directory -Force -Path $xrBin | Out-Null
     Copy-Item target\release\xr.exe, target\release\xr-worker.exe $xrBin -Force
     $env:PATH = "$xrBin;$env:PATH"
     [Environment]::SetEnvironmentVariable("PATH", "$xrBin;" + [Environment]::GetEnvironmentVariable("PATH", "User"), "User")
     xr --version
     ```

### 1.3 CLI Subcommand Reference
| Command | Purpose |
| :--- | :--- |
| `xr check --fix --explain --test-contracts --deny-warnings archivo.xr` | Applies automatic fixes, formats CST, checks types/contracts, and runs boundary fuzzing (also supports `.xrmd`, `.Rmd`, `.qmd`) |
| `xr doc rd [pkg_dir]` / `xr doc render archivo.xrmd` | Generates `man/*.Rd` for CRAN or renders executable Markdown with vector SVG plots |
| `xr site build [dir] --out site` | Builds a `pkgdown`-style static website (`xr` ↔ `Pure R`, KaTeX, `search.json`, `llms.txt`) |
| `xr site init-pages [dir] --enable` | Scaffolds `.github/workflows/pages.yml` and enables GitHub Pages (`workflow` mode) |
| `xr site deploy [dir] --branch gh-pages` | Builds and pushes the static site to an orphan `gh-pages` branch via a temporary worktree |
| `xr check archivo.xr --format agent-json` | Emits structured `xr.diagnostic.v1` diagnostics + SIMD/elision telemetry |
| `xr fmt archivo.xr` / `xr lint archivo.xr --fix` | Lossless CST formatting and static style/safety rules |
| `xr run --daemon script.xr` | Statically checks and executes on the warm `xr-worker` daemon |
| `xr transpile --pure-r archivo.xr` | Donates `.xr` to standard R with zero dependencies or residue |
| `xr build --cran pkg/` / `xr build --pure-r pkg/` | Builds an installable R package for CRAN or pure-R donation |
| `xr explain XR0105` | Deterministic offline explanation of any diagnostic code |
| `xr mcp` / `xr lsp` / `xr repl` | Stdio MCP server (12 tools), LSP, and interactive REPL |

---

## Chapter 2. Gradual Type System and 3-Valued Lattice (`AnyNa`, `NoNa`, `Finite`)

### 2.1 Exact Syntax for Signatures and Local Bindings
- **Function parameters and return types** always use **`:`** (never `<:` or `->`):
  ```r
  rescale_vec <- function(x: Numeric!finite, scale: Numeric!finite = 1.0): Numeric {
    x * scale
  }
  ```
- **Local bindings** (optional) use **`<:`**:
  ```r
  n <: Integer!na <- length(x)
  ok <: Logical!na <- n > 0L
  ```
- **Type aliases**:
  ```r
  type ProbVec = Numeric!finite
  ```

### 2.2 Base Types and Containers
| `xr` Type | R Semantics and C-ABI Boundary |
| :--- | :--- |
| `Numeric` | `double` vector/scalar (`REALSXP` or promoted `INTSXP`; rejects `logical` in `@native`) |
| `Integer` | Strict integer (`is.integer(x)` at boundary; use `0L`, `1L`, `2L` literals) |
| `Logical` | Strict boolean (`is.logical(x)`); use `Logical!na` in `if (...)` conditions |
| `Character` | Character vector (`character`) |
| `Matrix<T>` | Column-major 2D matrix (`is.matrix(M)`, `nrow(M)`, `ncol(M)`, `M[i, j]`) |
| `DataFrame<{ col: T, ..R }>` | Row-polymorphic DataFrame (see Chapter 3) |
| `Function` | R closure or function (`is.function(fn)`) |
| `List` | Named R list (`list(...)`) |
| `T?` | Nullable type (`NULL` or `T`) |

### 2.3 IEEE-754 Refinement Lattice (`!na` and `!finite`)
- `!na`: guarantees absence of `NA` and `NaN` (`!anyNA(x)`).
- `!finite`: guarantees `!na` and absence of `Inf` / `-Inf` (`all(is.finite(x))`).
- **Widening in sums (`XR0105`):** in IEEE-754 arithmetic, `Finite + Finite` can overflow to `Inf`, so `xr-types` widens the result of summing `Finite` values to `Numeric` (`NoNa`). Therefore, reduction functions return `: Numeric` (not `: Numeric!finite`).
- **Flow-sensitive refinement:** an `if (all(is.finite(x))) { ... }` or `stopifnot(all(is.finite(x)))` automatically promotes the type of `x` within the branch or the remainder of the block.

---

## Chapter 3. Row-Polymorphic DataFrames and the 4 Gems of R

`xr` preserves R's idiomatic ergonomics while eliminating its silent traps:

1. **Native pipes (`|>` with `_`):** fully supported and typed end-to-end.
2. **Open DataFrames (`DataFrame<{ ..., ..R }>`):**
   - `..R` denotes row polymorphism: extra columns are accepted without breaking the contract.
   - Under `--pure-r` and `--cran`, `xr` automatically synthesizes `is.data.frame(df)` and `all(c("col1", "col2") %in% names(df))`.
   - **Anti-partial-matching rule:** inside the body, use `df[["lat", exact = TRUE]]` (and check `sum(names(df) == "lat") == 1L` when exact uniqueness is required) instead of `df$lat`, preventing a `latitude` column from silently matching `lat`.
   ```r
   # @requires sum(names(records) == "lat") == 1L, sum(names(records) == "suitability") == 1L
   # @requires all(is.finite(records[["lat", exact = TRUE]])), all(records[["lat", exact = TRUE]] >= -90.0), all(records[["lat", exact = TRUE]] <= 90.0)
   # @requires all(is.finite(records[["suitability", exact = TRUE]])), all(records[["suitability", exact = TRUE]] >= 0.0), all(records[["suitability", exact = TRUE]] <= 1.0)
   score_occurrences <- function(
     records: DataFrame<{ lat: Numeric!finite, suitability: Numeric!finite, ..R }>
   ): Numeric {
     if (nrow(records) == 0L) {
       return(0.0)
     }
     mean(records[["suitability", exact = TRUE]])
   }
   ```
3. **Typed formulas (`Formula<y ~ x1 + x2, in D>`):** validate that response and predictor variables exist in the `DataFrame` schema `D`.
4. **Data-masking expressions (`Scoped<T, D>`):** preserve runtime `PROMSXP` semantics.

---

## Chapter 4. Design by Contracts (`# @requires`, `# @ensures`, `SoftPre`)

### 4.1 Statically Recognized Contract Atoms
The contract parser (`xr-hir::lower_contracts`) recognizes both `# @requires ...` / `# @ensures ...` directives and leading `stopifnot(...)` statements (`SoftPre`):

| Expression in `# @requires` | IR Atom (`ContractAtom`) | Where Executed in `@native` |
| :--- | :--- | :--- |
| `is.numeric(x)`, `is.integer(idx)`, `!is.object(x)` | `IsNumeric`, `IsInteger`, `NotObject` | C shim (`xr_is_fast_*_sexp`) + `.xr_fallback_*` |
| `is.null(dim(x))` | `NoDim(x)` | $O(1)$ C guard (`Rf_getAttrib(s_x, R_DimSymbol)`) |
| `length(x) == length(y)` | `LenEq(x, y)` | $O(1)$ C guard (`XLENGTH`) + `DimUf` |
| `length(theta) == 3L` | `LenEqConst(theta, 3)` | $O(1)$ C guard (`XLENGTH != 3`) |
| `length(lut) >= 1L` | `LenGe(lut, 1)` | $O(1)$ C guard (`XLENGTH < 1`) |
| `nrow(Q) >= 1L`, `ncol(Q) == 16L` | `MatDimGe`, `MatDimEqConst` | $O(1)$ C guard (`Rf_nrows` / `Rf_ncols`) |
| `length(y) == nrow(Q)` | `LenEqMatDim` | $O(1)$ C guard (`XLENGTH(s_y) != Rf_nrows(s_Q)`) |
| `sigma > 0.0`, `tbase < tupper` | `ScalarCmp`, `ScalarVarCmp` | $O(1)$ C guard (`xr_as_scalar_real`) |
| `all(w >= 0.0)`, `all(tmin <= tmax)` | `ElemScalarCmp`, `ElemVecCmp` | SIMD / Rust prescan (returns `-5` -> `Rf_error`) |
| `all(idx >= 1L & idx <= length(lut))` | `ElemRange` | Bounded gather with `__xr_oob` flag (`-4`) |
| `all(is.finite(x))`, `!anyNA(x)` | `AllFinite`, `NoNa` | Fused into SIMD epilogue (`__bad` -> `-3`) |

### 4.2 Automatic Deduplicated Synthesis in `--pure-r` and `--cran`
- Every `# @requires ...` and every `!finite` / `!na` / `Integer` / `Logical` / `Matrix` / `DataFrame` / `Function` refinement is automatically synthesized into `stopifnot(...)` when transpiling to pure R or a CRAN fallback, avoiding duplicate clauses.
- Arbitrary R clauses without a native atom (for example `all(abs(diff(sort(u))) == 1L)`) are preserved as `residual_requires_clauses` and checked in R before calling into C.

---

## Chapter 5. `# @native` Scientific Kernels (`#![no_std]` Rust SIMD + C99)

### 5.1 Single-Function Pattern (Zero Boilerplate)
Starting in `xr v0.5.0`, **you do not need to split a function into `_kernel` + R wrapper** when `# @requires` expresses the preconditions. The compiler automatically generates the C shim, the `#![no_std]` Rust kernel with `AVX2+FMA`, and the vectorized R fallback:

```r
# @native
# @requires is.null(dim(x)), is.null(dim(mu)), is.null(dim(sigma)), is.null(dim(kappa))
# @requires length(mu) == 1L, length(sigma) == 1L, length(kappa) == 1L
# @requires sigma > 0.0, kappa > 0.0
asymmetric_suitability <- function(
  x: Numeric!finite,
  mu: Numeric!finite,
  sigma: Numeric!finite,
  kappa: Numeric!finite
): Numeric {
  m <- mu[1L]
  s_pos <- sigma[1L]
  s_neg <- s_pos * kappa[1L]
  out <- numeric(length(x))
  for (i in seq_along(x)) {
    s <- if (x[i] >= m) s_pos else s_neg
    z <- (x[i] - m) / s
    out[i] <- exp(-0.5 * z * z)
  }
  out
}
```
> **Empty-vector rule:** if `numeric(0L)` or `integer(0L)` are valid inputs (returning `numeric(0L)` or `0.0`), do **not** write `length(x) >= 1L` in `# @requires`. The `# @native` kernel handles `out_len == 0` cleanly while still validating the remaining parameters (such as `sigma > 0.0` or finiteness of `lut`).

### 5.2 Floating-Point Modes (`# @fp`)
- **Default (`Kahan-SIMD8`):** 8-lane independent TwoSum compensated summation (`[0..8]`) in `AVX2+FMA`, immune to catastrophic cancellation (e.g., `±1e12` offsets in log-likelihoods).
- `# @fp fast` (`FastSimd16`): 16 accumulators without TwoSum compensation when maximum speed is requested without extreme cancellation.
- `# @fp strict`: strict sequential single-accumulator reduction in exact index order.

### 5.3 Bounded 1-Based Gather (`Integer!na`)
```r
# @native
# @requires is.null(dim(lut)), is.null(dim(cell_idx)), is.null(dim(scale))
# @requires length(lut) >= 1L, length(scale) == 1L, scale > 0.0
# @requires all(cell_idx >= 1L & cell_idx <= length(lut))
project_suitability_grid <- function(
  lut: Numeric!finite,
  cell_idx: Integer!na,
  scale: Numeric!finite
): Numeric {
  sc <- scale[1L]
  out <- numeric(length(cell_idx))
  for (i in seq_along(cell_idx)) {
    out[i] <- lut[cell_idx[i]] * sc
  }
  out
}
```

### 5.4 Zero-Copy 2D Matrices, 2-Pass Reductions, and `(val, grad)` Tuples
`xr v0.5.0` supports full scientific models with `Q: Matrix<Numeric!finite>` (`Q[i, j]` column-major), 2-pass sequential loops (such as stable `logsumexp`), and stack-allocated multi-value returns `c(nll, g0, g1, g2)` (up to 64 elements) with automatic Kahan TwoSum compensation on every accumulator:

```r
# @native
# @requires is.null(dim(theta)), is.null(dim(y)), is.null(dim(weights))
# @requires length(theta) == 3L, nrow(Q) >= 1L, ncol(Q) >= 1L
# @requires length(y) == nrow(Q), length(weights) == ncol(Q)
# @requires all(y >= 0.0), all(weights > 0.0)
quadrature_niche_val_grad <- function(
  theta: Numeric!finite,
  Q: Matrix<Numeric!finite>,
  y: Numeric!finite,
  weights: Numeric!finite
): Numeric {
  beta0 <- theta[1L]
  beta1 <- theta[2L]
  beta2 <- theta[3L]
  nr <- nrow(Q)
  nc <- ncol(Q)
  nll <- 0.0
  g0 <- 0.0
  g1 <- 0.0
  g2 <- 0.0
  for (i in 1L:nr) {
    q1 <- Q[i, 1L]
    m_i <- log(weights[1L]) + beta0 + beta1 * q1 + beta2 * q1 * q1
    for (j in 1L:nc) {
      q <- Q[i, j]
      u <- log(weights[j]) + beta0 + beta1 * q + beta2 * q * q
      if (u > m_i) {
        m_i <- u
      }
    }
    s_exp <- 0.0
    s_wq <- 0.0
    s_wq2 <- 0.0
    for (j in 1L:nc) {
      q <- Q[i, j]
      q2 <- q * q
      u <- log(weights[j]) + beta0 + beta1 * q + beta2 * q2
      ej <- exp(u - m_i)
      s_exp <- s_exp + ej
      s_wq <- s_wq + ej * q
      s_wq2 <- s_wq2 + ej * q2
    }
    lam_i <- m_i + log(s_exp)
    r_i <- exp(lam_i) - y[i]
    nll <- nll + (exp(lam_i) - y[i] * lam_i)
    g0 <- g0 + r_i
    g1 <- g1 + r_i * (s_wq / s_exp)
    g2 <- g2 + r_i * (s_wq2 / s_exp)
  }
  c(nll, g0, g1, g2)
}
```
- **Available `libm` intrinsics inside `# @native`:** `exp`, `expm1`, `log`, `log1p`, `lgamma`, `sqrt`, `abs`, `sin`, `cos`, `tanh`, `atan2`, `hypot`, `max`/`pmax` (2 args), `min`/`pmin` (2 args), `is.finite`, `is.na`, `is.nan`.
- **What `XR0405` forbids inside `# @native`:** `ifelse(...)` (use `if (c) a else b`), multiple local scratch buffers (`tmp <- numeric(n); out <- numeric(n)`), reading from local arrays, random scatter (`counts[idx[i]] <- ...`), `<<-`, `eval()`, `$`, `pkg::sym`, nested closures, and `...`.

---

## Chapter 6. Interprocedural `.xr_unchk_*` Elision in Pipelines and Closures

When an outer function has already proven the data invariants (`!finite`, `all(y >= 0.0)`, `all(w > 0.0)`, lengths) and calls a `# @native` kernel —either directly in a pipeline or **inside a closure** passed to an optimizer (`Nelder-Mead`, `L-BFGS`, `ucminf`)—, `xr` automatically rewrites the inner call to `.xr_unchk_<kernel>(...)`:

```r
# @requires is.numeric(x), !is.object(x), is.null(dim(x)), length(x) >= 1L
# @requires is.numeric(y), !is.object(y), is.null(dim(y)), length(y) == length(x), all(y >= 0.0)
# @requires is.numeric(w), !is.object(w), is.null(dim(w)), length(w) == length(x), all(w > 0.0)
# @requires is.numeric(init_par), !is.object(init_par), is.null(dim(init_par)), length(init_par) == 3L
fit_asymmetric_niche <- function(
  x: Numeric!finite,
  y: Numeric!finite,
  w: Numeric!finite,
  init_par: Numeric!finite = c(0.0, 0.0, 0.0),
  maxit: Numeric!finite = 500L,
  tol: Numeric!finite = 1e-7
): List {
  nelder_mead_minimize(
    function(th) asymmetric_niche_nll(th, x, y, w),
    init_par,
    maxit = maxit,
    ftol = tol,
    xtol = tol
  )
}
```
- **Guaranteed soundness:** `closure_elision.rs` invalidates facts if any captured variable is mutated (`x[i] <- ...` or `x <- ...` inside the closure). For small constant-length parameters (`theta` with `length(theta) == 3L`), the C shim retains $O(1)$ validation even in `_unchk`, eliminating only the $O(N)$ / $O(N \cdot K)$ scans over `x`, `y`, `w`, or `Q` on every optimizer evaluation.

---

## Chapter 7. Bidirectional Bridge with Classic R and CRAN Packages (`--cran`, `--pure-r`)

1. **Gradual adoption in classic R (`D2-B`):** any existing `.R` file in a package can adopt `# @native`, `# @requires ...`, and `# @ensures ...` comments without changing its file extension or breaking standard R tooling.
2. **Zero-residue donation (`--pure-r`):**
   ```bash
   xr transpile --pure-r solution.xr --out solution.R
   xr build --pure-r mi_paquete --out mi_paquete_pure_r
   ```
   Produces clean standard R that passes `codetools::checkUsage` with 0 warnings.
3. **CRAN packaging (`--cran`):**
   ```bash
   xr build --cran mi_paquete --out mi_paquete_cran
   R CMD build mi_paquete_cran
   R CMD check --as-cran mi_paquete_0.1.0.tar.gz
   ```
   Includes `Makevars` and `Makevars.win` with automatic `rustc` detection and ISO C99 fallback.
4. **`S2_AUTO_GATED` stubs (`inst/stubs/<pkg>.d.xr`):** `xr_verify_s2_stubs` verifies SHA-256 parity between public contracts in `R/` and the `.d.xr` file shipped in `inst/stubs/`.

---

## Chapter 8. `XRAN` Package Manager and `CAS` Store

```bash
xr init mi_proyecto
xr add ucminfrust.xr
xr lock                  # Generates canonical xr.lock with SHA-256 and Ed25519 signatures
xr sync --compile-r-lib  # Materializes .xr/library/ from 0444 CAS
```
- `xr stubgen --top50 --out-dir stubs/cran50`: generates `.d.xr` stubs from installed CRAN packages (`0% libR` in the compiler).
- `xr port src_pkg --out ported_pkg`: ports existing R packages to `xr` structure.

---

## Chapter 9. 1-Command Agentic Workflow, MCP, Diagnostics, and Benchmarks

### 9.1 Recommended 1-Command Workflow (`< 5` turns)
```bash
xr check --fix --explain --test-contracts --deny-warnings solution.xr && bash smoke_test.sh
```
- `--test-contracts` automatically transpiles and runs boundary probes in `Rscript` (`NA`, `Inf`, `TRUE` for `Numeric`, fractional `double` for `Integer`, flat vector for `Matrix`, length recycling with multiples `4` vs `2`, missing columns in `DataFrame`, and scalar/elementwise bound violations), reporting any `ContractHole`.

### 9.2 The 12 `xr mcp` Tools
- **Core:** `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`, `xr_check_package`, `xr_materialize_library`.
- **Composite (v0.4.1+ / v0.5.0):**
  - `xr_verify_and_autofix` (accepts `"test_contracts": true`)
  - `xr_run_verified`
  - `xr_donate_pure_r`
  - `xr_verify_s2_stubs`

### 9.3 Primary Diagnostic Codes
| Range | Meaning |
| :--- | :--- |
| `XR0101`–`XR0105` | Type errors, refinement mismatch (`!na` / `!finite`), IEEE-754 sum widening |
| `XR0201`–`XR0204` | `DataFrame<{...}>` schema, `Formula`, missing columns |
| `XR0301` | Symbol not found in lexical scope, `globalVariables()`, or base manifest |
| `XR0405`, `XR0409`, `XR0411`–`XR0412` | `# @native` layout, `;` / style lint, Roxygen tags, and `stopifnot` truthiness |
| `XR0501`–`XR0502` | Package contracts / errors in `--cran` or `--pure-r` |
| `XR0701`–`XR0703` | `DataFrame` / schema violations with automatic fix |

### 9.4 Empirical Evidence (`XR-AgentBench v0.5.0`)
See [`docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md`](benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md):
- **`T01`–`T08`:** drop from `16.5` (`v0.4.1`) to **`4.5` median turns** (`31.50 s` TTVS, `4.30x` faster) and up to **`146x`** speedup on `Kahan-SIMD8` kernels.
- **`T09` (Nelder-Mead MLE `N = 50,000`):** **`2.824x` (`pro`)** and **`6.306x` (`flash`)** thanks to `.xr_unchk_*` closure elision.
- **`T10` (2D Quadrature `Matrix` + `(val, grad)` + L-BFGS):** **`1.55x`–`2.467x`** on `(val, grad)` (`800k`) and **`1.762x` (`pro`)** on L-BFGS MLE (`320k`), completing in `164.89 s` while `pro_base_r` exceeded the `300 s` timeout.
