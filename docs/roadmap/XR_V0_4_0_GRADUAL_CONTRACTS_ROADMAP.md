# Roadmap `xr v0.4.0` — Contratos Graduales (`ADR-005`), Kahan-SIMD8 y Puente Bidireccional R

- **Milestone GitHub:** `M7: v0.4.0 — Gradual Contracts, Kahan-SIMD8 & Bidirectional R Bridge`
- **ADR Vinculante:** `docs/ADR-005-gradual-contracts-and-native-simd.md`
- **Script de Compuertas Automatizadas:** `scripts/verify-v040-gates.sh --phase <0|1|2|3|4|ci>`

---

## 1. Flujo Automatizado por Fase (Issue $\to$ Branch $\to$ Gate Script $\to$ PR $\to$ Merge)

Cada fase se ejecuta en su propia rama (`feat/v040-phase<N>-*`), vinculada a su Issue y Pull Request. Antes de abrir y fusionar cada PR, `scripts/verify-v040-gates.sh --phase <N>` evalúa las compuertas universales y específicas de la fase, emitiendo `target/v040_gate_report.{md,json}` para publicación automática en el PR.

| Fase | Issue | Compuerta | Alcance Técnico | Pruebas de Compuerta |
|---|---|---|---|---|
| **Fase 0** | `#35` | `G-C0` (**CERTIFIED**) | `ADR-005`, `!finite`, `builtins.rs` (`Inf - Inf` / `0 * Inf`), `AssignSubset` flow-kill, `.xr_m`, Rust `abs`/`min`/`max`/`If`, `numeric(0)` + `D3-B` `SHALLOW_DUPLICATE_ATTRIB`, `D2-B` `R/*.{R,r,xr}` + `R_init_<pkg>` | `phase0_ieee_and_flow_kill`, `phase0_native_soundness` (`R CMD check --as-cran`) |
| **Fase 1** | `#36` | `G-C1` (**CERTIFIED**) | `ContractEnv` + `DimUf` + `KernelProofCert` (`< 1 µs/fn`), `SoftPre` `stopifnot()`, bucles `0..n` `usize`, `GuardSchedule` (`FusedSimdEpilogue`, `ClampedGather`), `D1-C` `kahan_simd8` (non-FMA `TwoSum`), `XR0411`–`XR0412` | `phase1_contracts_and_lints`, `phase1_simd_and_kahan_gate` |
| **Fase 2** | `#37` | `G-C2` (**CERTIFIED**) | `xr transpile --pure-r` (`0` residuo, `# @requires -> stopifnot()`), dispatch `cpuid` AVX2/SSE2 portable en CRAN, `.xr_unchk_*` sin `NOTEs`, paridad `.d.xr` en `XRAN S2_AUTO_GATED` | `phase2_pure_r_and_cpuid_cran`, `phase2_cli_pure_r_and_s2_parity` |
| **Fase 3** | `#38` | `G-C3` (**CERTIFIED**) | Diagnósticos `XR0701–XR0703` (`xr.diagnostic.v1.json` + `xr explain`), telemetría `guard_tier` en MCP `xr_check`, `fp_mode` en `.xr-provenance.json`, encadenamiento `# @ensures` (`Elided`) | `phase3_diagnostics_and_ensures`, `phase3_ensures_elision_and_provenance` |
| **Fase 4** | `#39` | `G-C4` (**CERTIFIED**) | Validación ecológica Factory (`xsdm`, `xnicher`, `xnicherrust`, `ucminfrust`), `utils::globalVariables`, auditoría multi-agente y release 3-OS `v0.4.0` | `phase4_ecological_factory_validation` + CI 3-OS + `0% libR` + `docs/benchmarks/RELEASE_DOSSIER_V0_4_0.md` |

---

## 2. Compuertas Deterministas Universales (`verify-v040-gates.sh`)

1. **`G-LOC`:** Todo `.rs` fuera de `crates/xr-syntax/vendor/**` debe tener `<= 800 LOC`.
2. **`G-HYGIENE`:** Cero rutas locales de host o puntos de montaje de clúster, y cero archivos `.pyc` en `docs/`, `crates/`, `scripts/` y `.github/`.
3. **`G-FMT` & `G-CLIPPY`:** `cargo fmt --all -- --check` y `cargo clippy --workspace --all-targets -- -D warnings`.
4. **`G-ADR003`:** `cargo deny check` (si está instalado) + verificación binaria (`ldd`/`otool`) con `0% libR` en `xr`.
5. **`G-TEST`:** `cargo test --workspace` en verde al `100%`.
