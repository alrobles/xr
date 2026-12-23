# `xr-worker` IPC Isolation & `libR` C Traps (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)

**Author:** Angel Luis Robles Fernandez  
**Clean-Room Boundary (`ADR-003`):** `0% libR` in `xr`, `xr-mcp`, `xr-lsp`, and `xr-doc` · Isolated out-of-process `Rscript --vanilla` child in `crates/xr-worker/src/session.rs`

---

## 1. Why `xr` Never Links `libR` In-Process

Linking `libR` directly into the Rust compiler/LSP/MCP process creates two unacceptable hazards:
1. **Legal boundary (`ADR-003`):** `libR` is GPL-2+, whereas `xr` is MIT-licensed.
2. **ABI & memory safety boundary:** `libR` is a single-threaded C runtime built around non-local `setjmp`/`longjmp`, global signal handlers, and lazy `PROMSXP` thunks that violate Rust's stack-unwinding and aliasing invariants.

`xr` enforces `0% libR` at link time (`cargo deny check bans`) and delegates real R evaluation (`xr run`, `xr repl`, `xr doc render`, `--test-contracts`) over stdio IPC to `xr-worker`, which spawns an isolated `Rscript --vanilla` child process via `Command::env_clear()` (whitelisting only safe locale/path variables via `allowed_worker_env_keys()`).

---

## 2. Trap 1 — C `setjmp` / `longjmp` (`Rf_error`) vs Rust Stack Unwinding

In C, `Rf_error()`, `stop()`, `R_alloc` out-of-memory errors, and user interrupts unwind the C stack via a non-local **`longjmp`** back to R's `RCNTXT` jump buffer (`R_ToplevelContext`). Jumping across Rust stack frames with `longjmp` skips all `Drop` destructors, leaves `Mutex` guards poisoned or locked forever, and triggers immediate **Undefined Behavior**.

`xr` eliminates `longjmp`-across-Rust at **both** boundaries:

1. **Toolchain IPC boundary (`xr-worker`):**
   - `WORKER_BOOTSTRAP_R` executes every expression inside R's own C stack using `tryCatch(..., interrupt = ..., error = ...)` paired with `withCallingHandlers(..., error = ...)` to capture `sys.calls()` `srcref` (`file:line:col` and call snippet).
   - `longjmp` never crosses into Rust: `xr-worker` catches the error inside R and writes a framed `XR_ERR\t<req_id>\t<hex_payload>` line back over `stdout`.
2. **Compiled `# @native` CRAN boundary (`xr_native_shim.c` + `xr_native_kernels.rs`):**
   - `#![no_std]` Rust SIMD kernels (`Kahan-SIMD8` / `FastSimd16`) **never** call `libR` (`Rf_error`, `Rf_allocVector`, etc.).
   - Instead, Rust returns a plain `i32` status code (`0` = OK, `-5` = contract/domain failure) to the outer C99 shim (`src/xr_native_shim.c`).
   - Only **after** the Rust function has cleanly returned and popped its stack frame does the C shim call `UNPROTECT(...)` and `Rf_error(...)`.

---

## 3. Trap 2 — `SIGSEGV` / `SIGBUS` / `SIGABRT` & `worker_generation` Recovery

Compiled R packages (`.so` / `.dll` in C, C++, or Fortran) can dereference `NULL`, overflow buffers, or abort on invalid pointers. If `libR` ran in-process, a single segfault in a third-party package would crash the user's editor LSP, MCP server, or `xr site` build.

With `xr-worker` out-of-process:
- A `SIGSEGV` terminates **only** the `Rscript --vanilla` child process.
- `roundtrip_eval` detects `EOF` on the child's `stdout` pipe (`n == 0`) and returns a clean Rust error: `xr-worker (gen N) exited unexpectedly`.
- The parent `xr` / `xr-mcp` / `xr-lsp` process stays alive and respawns a fresh worker with `worker_generation` incremented (`gen N -> gen N + 1`) and `Command::env_clear()`.

---

## 4. Trap 3 — `SIGINT` in Tight Numerical Loops (`WorkerControlHandle`)

Interrupting a runaway numerical loop in R cannot wait on a locked `Mutex<RWorkerSession>`:
- `WorkerControlHandle` (`crates/xr-worker/src/session.rs`) stores `active_pid: Arc<AtomicU32>` and `in_eval: Arc<AtomicBool>` lock-free.
- An async HTTP/LSP/CLI handler sends `SIGINT` directly to the worker PID via `WorkerControlHandle::send_sigint()`.
- Inside `Rscript`, the `tryCatch(..., interrupt = function(c) ...)` handler catches the interrupt cleanly, preserves `.GlobalEnv` consistency (re-syncing `.xr_safe_env$evaluated`), and emits `XR_ERR` without killing the session.

---

## 5. Trap 4 — `PROMSXP` Lazy Promises & Active Bindings

In R, bindings created by `delayedAssign()` (`PROMSXP`) or `makeActiveBinding()` execute arbitrary side effects—or infinite recursion—when naively inspected from C or R.

`xr-worker` guards both `INSPECT` and `SLICE` commands before touching any value:
1. `base::bindingIsActive(nm, .GlobalEnv)` detects active bindings and reports `active_binding` without invoking the thunk.
2. `rlang::env_binding_are_lazy(.GlobalEnv, nm)` (or `.xr_safe_env$evaluated` fallback when `rlang` is absent) detects unevaluated `PROMSXP` promises and reports `unevaluated_promise` / `unverified_lazy` without forcing them.
3. `SLICE` refuses to force active bindings or unevaluated promises (`stop("refusing to force ...")`) and pages data frames at `<= 500` rows per slice.

---

## 6. Wire Protocol & Lazy Vector SVG Device

`xr` and `xr-worker` communicate over line-delimited, tab-separated **hex-encoded** frames (`stdin` / `stdout`), preventing newline/UTF-8 framing corruption:

| Command | Payload (hex-encoded) | Response (`XR_OK` / `XR_ERR`) |
| :--- | :--- | :--- |
| `EVAL` | Transpiled R source code | `XR_OK\t<id>\t<stdout_hex>\t<svg_or_pdf_hex>` |
| `INSPECT` | *(empty)* | `XR_OK\t<id>\t<name\|kind\|forced\|typeof_hex>` |
| `SLICE` | `<binding>\t<offset>\t<limit>\t<shm>` | `XR_OK\t<id>\t<SLICE/COL/ROW_hex>` |
| `PROVENANCE` | *(empty)* | `XR_OK\t<id>\t<RVER/PKG/RNG_hex>` |
| `QUIT` | *(empty)* | Clean child shutdown |

For graphics, `WORKER_BOOTSTRAP_R` installs a **lazy graphics device**: non-plotting code opens `0` devices (`devs=0`), while `plot()` opens `svglite`/`svg` (or uncompressed `pdf` converted in pure Rust by `pdf_svg::pdf_uncompressed_to_svg`) and returns pure vector `<svg>` back to `xr run --plot-out` and `xr doc render`.
