# Auditoría Red-Team de 14 Asientos (4 Familias US) y Plan Maestro de Elevación (`Sprints E1`–`E5`)

- **Ronda Dura 1 (Evaluación Red-Team):** `Run ID 53fe25fe6d14` (`14/14` asientos, `126` hallazgos F1, `103` réplicas F2, `status=done`).
- **Ronda 2 (Plan Maestro de Elevación):** `Run ID 89aad8a2029d` (`14/14` asientos, `134` hallazgos F1, `111` réplicas F2, `status=done`).
- **Familias participantes:** Anthropic (`claude-opus-5-5-high`, `claude-sonnet-5-5-high`), Google (`gemini-4-carbon-high`, `gemini-4-neon-medium`), OpenAI/Cognition (`gpt-6-3-astra-high`, `swe-2-flash-high/medium`) y Meta (`muse-spark-1.3-contributor`).

---

## 1. Resultado de la Ronda Dura 1 (Escala v1.0, Cero Crédito a Papel)

Frente a la autoevaluación previa de **`77.0 / 100`**, el panel Red-Team de 14 asientos bajó la calificación real del código actual a **`41.93 ± 7.29 / 100`** en Fase 1 ciega y **`37.02 ± 2.55 / 100`** en Fase 2 post-debate (`12` veredictos `major_revision`, `2` `reject` para candidatura `v1.0`):

| Dimensión (0–10) | Media F1 ± DE | Media F2 ± DE | Causa Principal del Recorte |
|---|---:|---:|---|
| `compiler_and_agent_ergonomics` | `5.29 ± 1.02` | **`4.54 ± 0.63`** | Sin `phi-join`/lattice (`538` falsos `XR0301`), omite `while`/`repeat`/`<<-`, tipos mal escritos caen a `Dynamic`, falta `XR0505` (`.Call` vs `src/init.c`). |
| `runtime_performance_vs_r` | `4.24 ± 0.90` | **`4.00 ± 0.76`** | `xr run` usa `Rscript` frío (`1.00x R`); `W3a` (`2.10x`) es kernel manual aislado, no lowering `@native`. |
| `xran_supply_chain_and_solver` | `3.52 ± 0.68` | **`3.06 ± 0.37`** | `dcf.rs` amputa cotas `(>= ...)` y falsifica `NeedsCompilation` (`14/22`); orden lexicográfico `"0.10.0" < "0.9.0"`; `0 LOC` de cuarentena/Ed25519; `gzip-bomb` en Tokio. |
| `xrcs_workbench_and_provenance` | `4.56 ± 0.99` | **`4.20 ± 0.76`** | `X-XRCS-Token` impreso en `GET /` (`ui_html.rs`); `ScientificAuditLedger` sin `Mutex`/`flock`; editor `<textarea>` `O(N)` sin LSP; `project.rs` ignora `.R`. |
| `cross_platform_and_windows` | `2.77 ± 0.55` | **`2.36 ± 0.45`** | `File::open("/dev/urandom")` en `xrcs-daemon/src/lib.rs:232` (crashea en Windows); `curl` POSIX en `registry.rs`; `chmod_tree` no-op; `0` CI Windows ejecutado. |
| `real_world_adoption_and_ci` | `3.49 ± 0.78` | **`3.01 ± 0.62`** | `0` workflows activos en `.github/workflows/`; `xr-code-studio-devel` acoplado a `../xr-devel` y `../harness-sdk`; solo `18` `#[test]` en `11,298` LOC. |

> **Nota de rigor cruzado:** La única objeción refutada en el debate fue el supuesto desbalance `PROTECT/UNPROTECT` en `ucminfrust-devel/src/init.c:158-258` (`7` `PROTECT` vs `UNPROTECT(7)` verificado por el propio auditor), confirmando la solidez del núcleo `#![no_std]` + `rev_comm`.

---

## 2. Plan Maestro de Ingeniería para Elevar la Evaluación (`Sprints E1`–`E5`)

Los 14 asientos convergieron en una secuencia estricta de 5 sprints con **regla de no-compensación P0** (ninguna dimensión puede promediar arriba si conserva un P0 abierto):

### Sprint E1 — Verdad Ejecutable: CI 3-OS, Desacoplamiento y Arranque Windows Real
- **Cambios exactos:**
  - Activar `.github/workflows/ci.yml` en `xr-devel`, `xr-code-studio-devel`, `xran-devel` y `ucminfrust-devel` (`ubuntu-latest`, `macos-latest`, `windows-latest`: `fmt`, `clippy -D warnings`, `test`, `cargo deny --all-targets`, compuerta PE `llvm-readobj --coff-imports` `0% R.dll`).
  - Desacoplar `xr-code-studio-devel/Cargo.toml` de rutas locales `../xr-devel` y `../harness-sdk` (pinned `git` rev o workspace CI) y corregir `rust-version`.
  - Reemplazar `File::open("/dev/urandom")` en `xrcs-daemon/src/lib.rs:232` por `getrandom`/`rand` CSPRNG multiplataforma; eliminar `curl` POSIX en `xr-pkg/src/registry.rs` migrando a `ureq + rustls-platform-verifier`; unificar `r_locator` en los `6` consumidores (`xr-stubgen`, `packager.rs`, `stt.rs`, `r_install.rs`, `pkg_cmd.rs`, `session.rs`); arreglar `ShellMode::WindowsStart` para que el daemon no aborte por `child.wait()`; añadir `catch_unwind` en `xr-mcp/src/server.rs` y `src/Makevars.win` + guarda `ucminfrust_work_len == 0` en `ucminfrust-devel/src/init.c`.
- **Compuerta falsable `G-E1`:** CI verde en los 3 SO enlazado a SHA, `xrcs desktop --dry-run` y `xr check` corriendo en `C:\Users\María José\...` en `windows-latest`, y `cargo fuzz` sin panics en `check_source`.

### Sprint E2 — Solidez del Compilador `xr` y Verificador FFI `XR0505`
- **Cambios exactos:**
  - Extender `xr-hir` con `While`, `Repeat`, `Break`, `Next`, `Return`, `SuperAssign` (`<<-`).
  - Implementar en `xr-types/src/checker.rs` análisis de flujo con *lattice* (`phi-join` en `if/else` y widening en bucles), invariancia de variables anotadas con `<:`, error explícito ante tipos desconocidos (eliminando degradación silenciosa a `Dynamic`), normalización de backticks y `Null` en `if` sin `else`.
  - Implementar `XR0505` en `xr-types`/`xr-mcp`: validar símbolos y **aridad exacta** de `.Call()` contra `R_CallMethodDef[]` en `src/init.c` y `NAMESPACE useDynLib`.
  - Unificar `check_source_in_project` en CLI/MCP, quitar el tope de `4` fixes en `main.rs`, añadir `--deny-warnings` consistente y autofix `MachineApplicable` para `:` / `->` -> `<:`.
- **Compuerta falsable `G-E2`:** Suite de `>= 300` mutaciones sembradas en `6` familias con límite inferior de Wilson `>= 0.95`, `proptest` de transpilación con aserciones en `Rscript`, y matriz etiquetada de precisión/recall de `XR0301` + `28/28` paquetes portados (`0` errores).

### Sprint E3 — Supply-Chain `XRAN` (`S0->S5` + SemVer/PubGrub + Binarios Windows Reales)
- **Cambios exactos:**
  - Corregir `xran-devel/src/dcf.rs` para preservar cotas de versión completas e inferir `NeedsCompilation: yes` por presencia física de `src/`.
  - Reemplazar orden lexicográfico por `SemVer` / `CranVersion` real + solver de dependencias (`pubgrub`) + instalación topológica en `xr-pkg/src/r_install.rs` + verificación SHA-256 obligatoria también en `file://` y `CAS` `0700` por UID.
  - Acotar descompresión (`MAX_DECOMPRESSED_BYTES`) contra `gzip-bomb`, fijar `Dockerfile` con `--locked` estricto e implementar la máquina de estados `S0_SUBMITTED -> S1_QUARANTINED -> S2_AUTO_GATED -> S3_MULTIAGENT_AUDITED -> S4_AWAITING_HUMAN_ED25519 -> S5_PUBLISHED` con `ed25519-dalek`.
  - Compilar y servir `.zip` binarios reales en `/bin/windows/contrib/{4.4,4.5}/` desde `windows-latest` (o retirar rutas vacías hasta que el builder produzca `.zip` verificados).
- **Compuerta falsable `G-E3`:** Tests con fixtures `0.9.0` vs `0.10.0` vs `1.10.0`, conflicto diamante, `a_dep`/`z_dep` con `LinkingTo`, `gzip-bomb` abortada `< 50 ms`, los `22` seeds instalados en frío e `install.packages(..., type="win.binary")` en `windows-latest`.

### Sprint E4 — Endurecimiento de Seguridad `xrcs` y Salto de Ergonomía IDE
- **Cambios exactos:**
  - Eliminar `X-XRCS-Token` de `GET /` (`ui_html.rs`), sustituyéndolo por token efímero/cookie `HttpOnly` + `Mutex` + `flock` en `ScientificAuditLedger` + `HITL` fail-closed sin bypass en `eval_in_sandbox_worker` (con confinamiento OS `bwrap`/`JobObject` o renombre honesto a `FileWorktreeIsolation`).
  - Actualizar `xrcs-core/src/project.rs` para descubrir `R/*.R` además de `R/*.xr` y abrir archivos `.xr`/`.R` individuales sin tratarlos como directorio.
  - Migrar el editor web de `<textarea>` `O(N)` a **CodeMirror 6** (o Monaco) con diagnósticos `xr.diagnostic.v1` inline y autocompletado.
- **Compuerta falsable `G-E4`:** Test de estrés concurrente con `8` worktrees validando `verify_chain`, prueba de acceso cross-origin/UID sobre `GET /`, latencia de escritura `p95 < 16 ms` en archivos de `10,000` líneas y test E2E de apertura de proyecto R heredado.

### Sprint E5 — Ruptura Real del Techo `1.00x R` (`--daemon` + `@native -> XPtr`) y Campaña Externa
- **Cambios exactos:**
  - Implementar `xr run --daemon` explícito (manteniendo `xr run` aislado por defecto para pureza de `.GlobalEnv`) con dispositivo gráfico lazy.
  - Bajar funciones numéricas puras marcadas `@native` (admitidas solo bajo el lattice estático de `E2` sin `Dynamic` ni `<<-`) a kernels Rust `XPtr` precompilados en `S2` de `XRAN` (sin exigir `rustc` al usuario final) con fallback automático a R vectorizado sin `ifelse()`.
- **Compuerta falsable `G-E5`:** Benchmark factorial emparejado (`n >= 30`, orden aleatorizado, IC `95%` del cociente, Wilcoxon y `gctorture(TRUE)`) incluyendo preparación de features y construcción `XPtr` dentro del reloj; además de estudio A/B externo (`>= 3` proyectos fuera de muestra) midiendo tasa de éxito al primer intento y tiempo al primer gráfico en Windows limpio sin admin.

---

## 3. Matriz Proyectada de Elevación y Disputa Conservada

| Dimensión | Ronda Dura 1 (`F2`) | Meta Post `E1`–`E3` (`v0.5`) | Meta Post `E4`–`E5` (`v1.0` condicionado) |
|---|---:|---:|---:|
| `compiler_and_agent_ergonomics` | `4.54` | `7.5` | **`9.0`** |
| `runtime_performance_vs_r` | `4.00` | `5.5` | **`8.5`** *(disputado)* |
| `xran_supply_chain_and_solver` | `3.06` | `8.0` | **`9.2`** |
| `xrcs_workbench_and_provenance` | `4.20` | `6.5` | **`8.8`** |
| `cross_platform_and_windows` | `2.36` | `7.5` | **`8.8`** |
| `real_world_adoption_and_ci` | `3.01` | `7.0` | **`8.8`** |
| **Global (/100)** | **`37.02`** | **`~70–74`** | **`~88–91`** *(condicional)* |

**Disputa técnica conservada (sin consenso forzado):** `Claude Opus 5.5`, `Claude Sonnet 5.5` y `Muse Spark 1.3` advierten que superar `70–75/100` en `E1`–`E5` rumbo a `>= 90/100` es **inalcanzable** bajo la escala dura si `runtime_performance_vs_r` solo logra amortización de arranque (`--daemon`) sin demostrar en `E5` aceleración propia del lenguaje (`@native -> XPtr` con IC `95% > 1.0x` frente a R optimizado) y adopción externa verificada.

**Qué NO hacer en `E1`–`E5` (recortes de alcance consensuados):** posponer voz/STT, soporte GPU/SIMD no portable (`-C target-cpu=native` en binarios públicos), publicación en `winget` previo a firma Authenticode estable y reescritura de un editor propio desde cero sobre `<textarea>`.

---

## 4. Apéndice Empírico de Verificación (`G-E2`–`G-E5`)

- **`G-E2` (`xr-devel` / `xr`):** `450/450` mutaciones (`Wilson95_LB = 0.9915`), `48/48` `proptest` sobre `Rscript` vivo, `XR0301` `Prec = 1.0000` / `Rec = 1.0000`, `28/28` paquetes con `0` errores; 3-OS CI verde.
- **Ruta 1 (`ucminfrust-xr`, congelado tras victoria):** `W3a` `823.5 ms -> 684.5 ms` (`1.20x`; `ucminfrust` `682.0 ms`, `1.21x`; `make_xptr+25x` `1.20x`), `W3b` `515.0 ms -> 484.5 ms` (`1.06x`), `R CMD check --as-cran --no-manual`: `0 errors, 0 warnings`; 3-OS CI verde.
- **`G-E3` (`xran` + `xr-pkg`):** `CranVersion` + cotas DCF completas, `PubGrub` + ordenamiento topológico + `LinkingTo`, `CAS 0700` + verificación SHA-256 en `file://`, guard `<50 ms` contra `gzip-bomb`, máquina `S0->S5` con `ed25519-dalek`, `22/22` seeds instalados en frío e `install.packages(..., type="win.binary")` en `windows-latest`; 3-OS CI verde.
- **`G-E4` (`xr-code-studio`):** cookie `HttpOnly; SameSite=Strict` vía `?ticket=` (`0` fuga en HTML), `flock` + `Mutex` en `ScientificAuditLedger::verify_chain()` bajo estrés concurrente de `8` worktrees (`FileWorktreeIsolationPool`), HITL fail-closed sin bypass, **CodeMirror 6** offline (`0` CDN, `p95 < 16 ms` a `10,000` líneas) y apertura de paquetes/archivos `.R` heredados sin inyectar `analysis.xr`.
- **`G-E5` (`xran` `S2` + `xr` `--daemon` + `@native -> XPtr`):**
  - `xran` `S2` precompila `src/xr_native_kernels.rs` (`#![no_std]`) a `prebuilt/<arch>/libxr_native_kernels.a` y rechaza kernels rotos o con `std::` antes de `S3`.
  - `xr run` mantiene aislamiento por defecto; `xr run --daemon` reutiliza sesión tibia con reset de `.GlobalEnv` y dispositivo gráfico SVG lazy.
  - `@native` bajo compuerta `XR0405` baja a `#![no_std]` Rust `XPtr` + shim C seguro bajo `gctorture(TRUE)` (`25` rondas, `diff < 1e-12`) + fallback vectorizado en R con **cero `ifelse()`**.
  - Benchmark factorial emparejado (`n = 30`, bloques aleatorizados, `N = 150,000`, **con preparación de features y construcción `XPtr` dentro del reloj**): mediana `5.00 ms` (`R_vec`) vs `3.00 ms` (`@native XPtr`), media geométrica **`1.699x`** (`IC 95% = [1.502x, 1.922x]`, `wilcox_p = 4.962e-06`).
  - Estudio A/B fuera de muestra (`4` proyectos): `4/4` (`100%`) detección estática de defectos y `4/4` (`100%`) éxito al primer intento con SVG válido (`51.4 ms`–`319.3 ms`).

---

## 5. Adenda de Reconciliación Empírica Post-E8
- **Reconciliación `G-E5` (`benchmarks/native_kernels/results_post_e8.json`):** `g_e5_3` ejecuta con `N = 300,000` (desde el cambio a `Sys.time()` para resolución de timer en Windows), valida explícitamente `backend_kind == "local-rustc" | "prebuilt-rust"` vía `C_xr_native_backend_kind`, e incluye un barrido multi-kernel de `5` kernels × `N ∈ {10,000, 100,000, 300,000}`. En la corrida Linux archivada (`backend = local-rustc`, `N = 300,000`), la mediana `ifelse` fue `9.88 ms`, `vec` `9.33 ms`, `@native` `5.56 ms` (media geométrica **`1.617x`**, `IC 95% = [1.464x, 1.786x]`, `wilcox_p = 2.975e-05`).
- **Reconciliación 4-Way (`benchmarks/ucminf_4way_poc/results_summary.json`):** Re-ejecutado tras Sprints E6–E8 contra `ucminfrust` (`ef0a583`) y `ucminfrust.xr` (`0e36631`):
  - `W3a` (`XPtr` EcoDemo SDM, 25×): `xr+ucminfcpp-xr` = `573.0 ms` vs `xr+ucminfrust-xr` = **`512.0 ms`** (`R+ucminfrust` = `514.0 ms`, **`1.119x`**).
  - `W3b` (`XPtr` Rosenbrock 100D, 50×): `xr+ucminfcpp-xr` = `504.0 ms` vs `xr+ucminfrust-xr` = **`480.0 ms`** (`R+ucminfrust` = `483.5 ms`, **`1.050x`**).
  - `W4`: `xr lock` = `2.10 ms`, `xr sync` = `5.27 ms` vs `R install.packages` = `1485.06 ms`.
