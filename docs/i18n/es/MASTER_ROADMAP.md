# Master Roadmap — `xr` (Extended R) + `xr-code-studio` + `harness-sdk`

**Organización:** alrobles Factory · **Licencia:** MIT (`ADR-003`: 0% `libR` en compilador y daemon)  
**Repositorios:** `alrobles/xr-devel` (compilador/runtime `xr`) · `alrobles/xr-code-studio-devel` (agente co-científico e IDE sobre `alrobles/harness-sdk`)

---

## Visión Conjunta
1. **`xr` (`xr-devel`)** provee el compilador estático sin `libR` (`biome_rowan` CST, HIR en `bumpalo`, sistema de tipos graduales `T?` / `T!na` / `DataFrame<{..., ..R}>`, transpiler 1:1 a R CRAN-compatible, CAS `0444` con `xr.lock`, servidor MCP y worker R aislado `xr-worker`).
2. **`xr-code-studio` (`xr-code-studio-devel`)** es un **agente co-científico** sobre `alrobles/harness-sdk` (`strands-rs`) donde cada panel del entorno (`editor.buffer`, `data.explorer`, `plot.deck`, `env.inspector`, `repl.console`, `pkg.packager`) es una herramienta `#[strands::tools]` conectable a IA local o de pago (bajo `POLICY-no-chinese-ai.md`), controlada por texto o voz, y trazada lado a lado (Humano ↔ IA) en un ledger criptográfico SHA-256 (`.xr-harness/audit_ledger.jsonl`).

---

## Milestones y Compuertas (`M1` – `M6`)

### `M1` — Fundación Sintáctica, Transpilación 1:1 y `R CMD check --as-cran` (`DONE`)
- **Alcance:** Parser `.xr` lossless (`<:`, `::<T>`, `DataFrame<{..., ..R}>`, guardas `XR0002`–`XR0004`), borrado de tipos 1:1 preservando comentarios, `xr fmt`, `xr build --cran`, manifiesto de 2,778 símbolos base R, `xr explain` y motor de parches trivia-safe.
- **Compuerta G1 (cumplida):** `proptest` diferencial contra `Rscript --vanilla` + `R CMD check --as-cran` en verde en los 4 nodos KU.

### `M2` — Sistema de Tipos Graduales, CAS `0444`, Benchmark `hyperfine` y `xrcs-harness` (`DONE`)
- **Alcance:** `xr-hir` (`O(N)`), `xr-types` (`XR0101`–`XR0301`, narrowing `!is.null`/`!is.na`, validación de fórmulas en 2 fases con `|>`), 28 stubs Tier-0, `xr.toml` + `xr.lock` + CAS `0444` anti-envenenamiento, `xr-code-studio` Commit 0 (`xrcs-protocol`, `xrcs-core`, `xrcs-tui`, `xrcs-daemon` `127.0.0.1`, `xrcs-cli`) e integración `xrcs-harness` (`strands-rs` + `SessionManager` + `ScientificAuditLedger` SHA-256).
- **Compuerta G2 (cumplida):** `xr check` `p50 = 5.24 ms` / `p95 = 5.75 ms` (`< 15 ms`) en 250 LOC (`18.7x` más rápido que `Rscript parse()`), `cargo-deny` y `nm -D` 0-`libR` en verde.

### `M3` — Servidor MCP `stdio`, `xr-worker` Persistente (`PROMSXP`-safe) y DAG Reactivo `# %%` (`COMPLETED & CERTIFIED`)
- **Alcance `xr-devel`:**
  - `xr mcp`: servidor JSON-RPC 2.0 sobre `stdin`/`stdout` (`initialize`, `tools/list`, `tools/call`: `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`).
  - `xr-worker` (`RWorkerSession`): subproceso `Rscript --vanilla` persistente con `Command::env_clear()`, `worker_generation`, evaluación de celdas `.xr -> .R` e inspección `.GlobalEnv` sin forzar promesas (`PROMSXP`-safe).
- **Alcance `xr-code-studio-devel`:**
  - `xrcs-core::dag`: DAG conservador `def-use` sobre `# %% [id]` (`Fresh | Stale | Tainted`) acoplado a `(worker_generation, source_sha256)`.
  - Nuevas herramientas `#[strands::tool]` (`worker_run_cell`, `worker_inspect_live_env`) auditadas en `.xr-harness/audit_ledger.jsonl`, `xr-code-studio run-cell`, TUI `[r]` y Web Studio `POST /api/worker/run-cell`.
- **Compuerta G3:** Prueba de tortura con 100 inspecciones sobre `delayedAssign` y `makeActiveBinding` con `0` efectos secundarios forzados, recuperación `worker_generation` tras `restart()`, roundtrip MCP `stdio` y verificación cruzada en los 4 nodos KU.

### `M4` — Cosecha CRAN `xr-stubgen`, Contratos `Scoped`/`Formula` y Visor DataFrame/Figuras (`COMPLETED & CERTIFIED`)
- **Alcance `xr-devel`:** `xr-stubgen` en `kuhpc` (`sixhour`) generando `.d.xr` para Top-50 paquetes CRAN, contratos `Formula<Resp, Terms, in D>` / `Scoped<T, D>` y corpus diferencial `xr-oracle-harness`.
- **Alcance `xr-code-studio-devel`:** Ventanas paginadas de `DataFrame` (`<= 500` filas en R base), carrusel de figuras (`SVG`/`PNG` + fallback Sixel/Kitty/ASCII) y `.xr-provenance.json` v1 (`inputs_sha256`, `package_session_sha256`, `rng_state`).
- **Compuerta G4 (certificada):** DiDAL Ronda 3 (`Run ID: f100ac4e2543`, 9 asientos en 4 nodos KU: `79.07 ± 5.13 / 100` + hotfix P0/P1 post-Ronda 3 en `docs/forum/M4_REAUDIT_ROUND03_REPORT.md`); `0.55%` falsos positivos (`1/183`, `installed=50/50`, `fallback=false`, umbral `< 2%`) en corpus Top-50 CRAN, `< 50 ms` primera página de 100 filas sobre 1M filas (`r-slice-page`), y verificación determinista de proveniencia `set.seed` + `audit_head_sha256`.

### `M5` — Sandboxes `git worktree` Multi-Agente, Voz/STT Push-to-Talk y Compuerta CRAN Automatizada (`COMPLETED & CERTIFIED`)
- **Alcance `xr-devel`:** Chequeo multi-archivo de paquetes completos (`xr check <pkg_dir>`) validando `NAMESPACE`/`DESCRIPTION` (`XR0501`–`XR0504`) + materialización offline `.xr/library/` desde CAS `0444` (`xr cas-ingest`, `xr materialize`), con soporte `NAMESPACE` multilínea, `exportPattern`, validación estricta CRAN en `xr.lock` y purga de huérfanos.
- **Alcance `xr-code-studio-devel`:** Aislamiento por `git worktree` + `xr-worker` dedicado por agente (`AgentWorktreePool`), STT local/US endurecido (`--form-string` + `curl --config -` + allowlist) + `HumanInTheLoop` de `strands-rs` sellado en `ScientificAuditLedger` y pipeline `R CMD check --as-cran` (`00check.log` estricto) en `pkg.packager`.
- **Compuerta G5 (certificada):** DiDAL Ronda 1 (`Run ID: 09d9ae8ab423`, 9 asientos en 4 nodos KU) + remediación completa P0/P1 + `R CMD check --as-cran --no-manual` con `0` errores y `0` warnings en los 4 nodos KU (`docs/benchmarks/G5_EVIDENCE_4NODES.md`).

### `M6` — Lanzamiento Público `v0.1.0` (`xr` y `xr-code-studio`) (`COMPLETED & CERTIFIED`)
- **Alcance:** Promoción a repositorios públicos MIT (`alrobles/xr` y `alrobles/xr-code-studio`), binarios `--release` reproducibles (`scripts/package-release.sh` + `SHA256SUMS.txt`), shell Desktop `xrcs desktop` conforme a `deny.toml` (`ADR-004`) y validación real con `0` errores sobre paquetes de alrobles Factory (`xsdm` / `xnicher`).
- **Compuerta G6 (certificada):** Verificación cruzada en los 4 nodos KU (`Autor != Verificador`), `cargo deny check licenses bans` verde, `0` símbolos `libR` (`nm -D`), cero rutas locales y dossier público de benchmarks + auditoría (`docs/benchmarks/G6_RELEASE_DOSSIER_V0_1_0.md`).

---

### `Sprints E1–E9` — Elevación `v0.3.0` (`xr`) & `v0.2.0` (`XRAN` / `XRCS` / `ucminfrust`) (`COMPLETED & CERTIFIED`)
- **Alcance `xr v0.3.0` (`alrobles/xr`):** CI 3-OS (`linux`, `macos`, `windows`), lattice flow-sensitive de 3 estados (`XR0301`/`XR0307`), verificador C-ABI `.Call` vs `src/init.c` (`XR0505`), `@native` → `#![no_std]` Rust `XPtr` + fallback R sin `ifelse()`, `xr run --daemon`, conversor puro Rust PDF→SVG vectorial (`pdf_svg.rs`), cliente **Ed25519** + `PubGrub` en `xr-pkg`, `xr lsp`, `--format agent-json` en runtime, y `release.yml` 3-OS.
- **Alcance `xran v0.2.0` & `ucminfrust(-xr) v0.2.0`:** Sandbox `S2` (`bwrap` + filtro de macros + rechazo de binarios infiltrados), flujo `S0→S5` con tokens separados por rol, firmas Ed25519 persistidas, `win.binary` compilado en CI, y endurecimiento FFI/ABI (`7n+2nn`, `has_invh`/NaN, trampa CPU inline).
- **Alcance `xr-code-studio v0.2.0`:** Pins `xr-*` sincronizados a `v0.3.0`, `HitlMode::WebApprovalQueue` y `ScientificAuditLedger`/sandbox *fail-closed*, `release.yml` activo con instalador Inno Setup sin privilegios admin.
- **Evidencia:** [Release v0.3.0 Benchmark & Verification Dossier](benchmarks/RELEASE_DOSSIER_V0_3_0.md) y [4-Way Optimizer & XRAN Benchmark](benchmarks/XRAN_UCMINF_4WAY_BENCHMARK.md).

---

### `M7` — Elevación `v0.4.0`: Contratos Graduales (`ADR-005`), `Kahan-SIMD8` y Puente Bidireccional R (`COMPLETED & CERTIFIED`)
- **Alcance:** Contratos graduales (*Sound-Modulo-Dynamic*) sin SMT, retículo IEEE-754 de 4 niveles (`!finite`), `ContractEnv` + `DimUf` + `KernelProofCert` (`< 1 µs/fn`), `GuardSchedule` de 3 niveles (`Elided`, `FusedSimdEpilogue`, `ClampedGather`), `D1-C` `kahan_simd8` por defecto, `D2-B` `R/*.{R,r,xr}` CRAN, `D3-B` fast-path estructural (`SHALLOW_DUPLICATE_ATTRIB`), donación `--pure-r`, `utils::globalVariables` y `XR0701–XR0703`.
- **Especificación y Evidencia:** [ADR-005](ADR-005-gradual-contracts-and-native-simd.md), [Roadmap v0.4.0 (Issues #35–#39)](roadmap/XR_V0_4_0_GRADUAL_CONTRACTS_ROADMAP.md), [Release v0.4.0 Dossier](benchmarks/RELEASE_DOSSIER_V0_4_0.md) y `scripts/verify-v040-gates.sh`.
