# `xr` v0.4.0 — Release Dossier & Verification Benchmarks

- **Release Version:** `v0.4.0` (`MIT`, `ADR-003`: `0% libR` in static compiler, CLI, and `xr-worker` binary linkage)
- **Author:** Angel Luis Robles Fernandez
- **Public Target:** `https://github.com/alrobles/xr`
- **Specification & Roadmap:** [ADR-005](docs/ADR-005-gradual-contracts-and-native-simd.md) · [Roadmap v0.4.0 (`M7`, Issues `#35`–`#39`)](docs/roadmap/XR_V0_4_0_GRADUAL_CONTRACTS_ROADMAP.md)

---

## 1. Key Capabilities in `v0.4.0`

1. **Sound-Modulo-Dynamic Gradual Contracts (`ADR-005`):**
   - 4-tier IEEE-754 refinement lattice (`Numeric!finite < Numeric!na < Numeric < Numeric?`) preserving soundness across `Inf - Inf`, `0 * Inf`, floating-point overflow (`Finite + Finite -> NoNa`), and unguarded division.
   - Asymmetric `# @requires` (`HardPre`, enforced on typed call sites) vs. `stopifnot()` (`SoftPre`, body-only narrowing with `0` false positives on dynamic R callers), `# @ensures` interprocedural Edge (i) `.xr_unchk_<fn>` elision, flow-sensitive `AssignSubset` / `AssignColumn` invalidation (including ascribed bindings), and cross-file CRAN `utils::globalVariables(...)` support.
2. **Non-SMT `ContractEnv` + `DimUf` + `KernelProofCert` & `D1-C` `kahan_simd8`:**
   - Sub-microsecond linear-time contract solver (`< 1 µs/fn` release) certifying `0..n` `usize` `get_unchecked` SIMD loops and 3-tier `GuardSchedule` (`Elided`, `FusedSimdEpilogue`, `ClampedGather`).
   - Default `D1-C` `kahan_simd8` (`xr_twosum_add` with `core::hint::black_box` preventing FMA contraction + separate `__tot_c` compensation) eliminating catastrophic cancellation under `±1e12` background offsets while preserving finite-difference gradient accuracy.
   - `D3-B` `PROTECT`-before-`SHALLOW_DUPLICATE_ATTRIB` structural fast-path, `numeric(0)` early-return guards, and `#![no_std]` runtime `cpuid` + `OSXSAVE`/`_xgetbv(0)` AVX2+FMA / SSE2 multi-versioning isolated in CRAN-safe `src/rust/` with POSIX `Makevars`.
3. **Bidirectional R Bridge (`D2-B` `--pure-r`, `XRAN S2_AUTO_GATED`, Diagnostics & Provenance):**
   - `xr transpile --pure-r` & `xr build --pure-r`: zero-residue R donation translating `# @requires` + `!finite`/`!na` into deduplicated `stopifnot()`, rewriting `.xr_unchk_*` back to public names, and passing `codetools::checkUsage == 0`.
   - `XRAN S2_AUTO_GATED` canonical `inst/stubs/<pkg>.d.xr` SHA-256 tarball verification.
   - `XR0701–XR0703` diagnostics conforming to frozen `xr.diagnostic.v1.json` + `xr explain`, MCP `guard_tier`/`fp_mode`/`elided_call_sites` telemetry, and atomic `.xr-provenance.json` (`xr.provenance.v1`).

---

## 2. Phase Gates (`G-C0`–`G-C4`) & Multi-Agent Audit

- **Automated Gate Script (`scripts/verify-v040-gates.sh --phase 4`):**
  - **Phase 0 (`G-C0`, `#35`):** `phase0_ieee_and_flow_kill`, `phase0_native_soundness` (`R CMD check --as-cran`).
  - **Phase 1 (`G-C1`, `#36`):** `phase1_contracts_and_lints`, `phase1_simd_and_kahan_gate` (`0..n` `get_unchecked`, `kahan_simd8`, `ClampedGather`).
  - **Phase 2 (`G-C2`, `#37`):** `phase2_pure_r_and_cpuid_cran`, `phase2_cli_pure_r_and_s2_parity` (`--pure-r`, `cpuid` AVX2/SSE2 CRAN `0` ERRORs/`0` WARNINGs, `.d.xr` parity).
  - **Phase 3 (`G-C3`, `#38`):** `phase3_diagnostics_and_ensures`, `phase3_ensures_elision_and_provenance` (`XR0701–XR0703`, MCP telemetry, `# @ensures` elision, `.xr-provenance.json`).
  - **Phase 4 (`G-C4`, `#39`):** `phase4_ecological_factory_validation`:
    - Ecological Factory workloads (`ellipsoid_quad_form`, `weighted_nll_reduce`, `xsdm_nll_pipeline`, `raster_suitability_lookup`): `R CMD check --as-cran --no-manual --no-vignettes` (`0` ERRORs, `0` WARNINGs), central finite-difference gradient error `< 1e-7`, `BFGS` centroid recovery `< 1e-6` under `±1e12` cancellation, and clean R error on out-of-bounds gather.
    - Sibling Factory repository static validation: **`0` errors** across `xsdm`, `xnicher`, `xnicherrust`, `xnicherrust-xr`, `ucminfrust`, and `ucminfrust-xr`, plus clean `xr build --pure-r` donation on `xnicherrust-xr` and `ucminfrust-xr`.
- **3-Seat Independent Multi-Agent Audit:**
  - *Seat 1 (Clean-Room & Hygiene):* Verified `cargo deny check bans licenses` (`ADR-003`), `<= 800 LOC` across all non-vendor `.rs` files, `0` hardcoded host paths, unmodified `xr.diagnostic.v1.json`, and `Angel Luis Robles Fernandez` author signature (remediated `NOTICE.md`).
  - *Seat 2 (Contracts & IEEE-754 Soundness):* Verified `!finite` lattice, `SoftPre`/`HardPre`, `XR0701–XR0703` schema conformance, and `utils::globalVariables` scoping (remediated `AssignSubset` flow-kill on ascribed variables and positional-after-named `globalVariables` extraction).
  - *Seat 3 (Native SIMD & CRAN):* Verified `D1-C` non-FMA `TwoSum`, `D3-B` `PROTECT`-before-`SHALLOW_DUPLICATE_ATTRIB`, `numeric(0)` guards, `cpuid` + `OSXSAVE`/`_xgetbv(0)`, `src/rust/` CRAN isolation, and `--pure-r` erasure.
- **Clean-Room Binary Verification (`ADR-003`):** `ldd` and `nm -D` confirm **`0% libR`** in both `target/release/xr` and `target/release/xr-worker`; `scripts/package-release.sh` produces reproducible `xr-v0.4.0-x86_64-unknown-linux-gnu.tar.gz` + `SHA256SUMS.txt`.
