# `xr` v0.3.0 — Release Dossier & Verification Benchmarks (`alrobles Factory`)

- **Release Version:** `v0.3.0` (`MIT`, `ADR-003`: `0% libR` in static compiler, CLI, and `xr-worker` binary linkage)
- **Public Target:** `https://github.com/alrobles/xr`
- **Ecosystem Companions (`v0.2.0`):** `alrobles/xran`, `alrobles/xr-code-studio`, `alrobles/ucminfrust`, `alrobles/ucminfrust-xr`

---

## 1. Key Capabilities in `v0.3.0`

1. **Static Compiler & Agent DX (`xr check`, `xr lint`, `xr lsp`, `xr mcp`):**
   - Lossless CST (`biome_rowan` + `air` MIT) with `bumpalo` HIR arena (`~5–12 ms` static check).
   - 3-state flow-sensitive lattice (`Defined` / `MaybeUndefined` / `Undefined`, `XR0301` + `XR0307`).
   - Static C-ABI `.Call` / `src/init.c` arity verification (`XR0505`).
   - Content-Length-framed LSP server (`xr lsp`), stdio MCP server (`xr mcp`), and `--format agent-json` across `check`, `lint`, `build`, and `run`.
2. **`@native` -> `#![no_std]` Rust `XPtr` & Pure-Rust Vector SVG (`xr run --daemon`):**
   - `@native` kernels (`XR0405`) compile to `#![no_std]` Rust `XPtr` with bounds checks, CPU-trap `#[panic_handler]`, `prebuilt/<target_id>/` caching, and `ifelse`-free vectorized R fallback.
   - Pure-Rust uncompressed Base-R PDF → vector `<svg data-xr-device="r-pdf-vector">` converter (`pdf_svg.rs` + `pdf_svg_render.rs`) for headless macOS and Windows without Cairo/`svglite`.
3. **`uv`-for-`xr` Package Manager (`xr init`, `xr add`, `xr lock`, `xr sync`, `xr publish`):**
   - `PubGrub` SAT solver with `CranVersion`, topological `LinkingTo` installation, `0700/0444` CAS, gzip-bomb protection, and end-to-end **Ed25519** signature + `tree_sha256` verification in `xr.lock` and `xr-pkg`.

---

## 2. Reproducible Verification & Benchmarks

- **Test & Quality Gates:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (`221 passed, 0 failed`, including 141 structural AST mutants `G-E2`, vendored 28-package corpus, Ed25519 verification, LSP stdio, and `G-E5`), and `cargo deny check` (`advisories ok, bans ok, licenses ok, sources ok`).
- **Clean-Room Binary Verification (`ADR-003`):** `nm -D` / `ldd` (Linux), `otool -L` (macOS), and `llvm-objdump` (Windows) confirm **`0` `libR` / `R.dll` symbols** in `xr` and `xr-worker`.
- **File-Size & Hygiene:** All non-vendored `.rs` files `<= 800 LOC`; `0` hardcoded host paths.
- **CRAN Transpilation Gate:** `xr build --cran` + `R CMD check --as-cran --no-manual` on `ucminfrust.xr` passes with **`0` errors, `0` warnings**.
- **`@native` Paired Benchmark (`benchmarks/native_kernels/results_post_e8.json`, `N = 300,000`):**
  - `ifelse` median `9.88 ms` · vectorized R median `9.33 ms` · `@native XPtr` median `5.56 ms` (geometric mean speedup **`1.617x`**, 95% CI `[1.464x, 1.786x]`, `wilcox_p = 2.97e-05`).
  - Dense kernels: up to **`6.15x`** (`habitat_suitability`, `N = 100,000`) and **`9.45x`** (`gaussian_kernel`, `N = 10,000`).
- **4-Way Optimizer & Package Manager Benchmark (`docs/benchmarks/XRAN_UCMINF_4WAY_BENCHMARK.md`):**
  - `xr + ucminfrust-xr` vs `xr + ucminfcpp-xr`: `W3a` `512.0 ms` vs `573.0 ms` (`1.12x`), `W3b` `480.0 ms` vs `504.0 ms` (`1.05x`), exact 10-decimal parity.
  - `xr lock`: `2.10 ms` · `xr sync` (warm CAS): `5.27 ms` (`6.6 MiB` RSS) vs `install.packages()`: `1,485.06 ms` (`117.0 MiB` RSS).
