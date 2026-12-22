# Extended R (`xr`) — Reporte de Re-Auditoría Red-Team Post-E5 (14 Asientos, 4 Familias)

- **Run ID (Post-E5 / Ronda 3):** `7d2ca9db0bc6` (`status=done`, 95 hallazgos F1 · 95 réplicas cruzadas F2)
- **Baseline Comparativo (Ronda 1):** `53fe25fe6d14`
- **SHAs congelados verificados en los 4 nodos KU (`reumanlab`, `alpha`, `gamma`, `delta`):**
  - `xr-devel@92daf26` | `xr@1924b18` (CI 3-OS `49682062784` GREEN)
  - `xran-devel@4cf5c83` | `xran@cc9a26c` (CI 3-OS `49670268431` GREEN)
  - `xr-code-studio-devel@ed5f5dc` | `xr-code-studio@c92775a` (CI 3-OS `49671866337` GREEN)
  - `ucminfrust-devel@53b92be` | `ucminfrust@c1cfcd1` (CI 3-OS `49658210805` GREEN)
  - `ucminfrust-xr-devel@9af77ba` | `ucminfrust-xr@6a67c77` (CI 3-OS `49658171260` GREEN)

---

## 1. Resumen Ejecutivo (Before vs After)

| Métrica Global | Ronda 1 (`53fe25fe6d14`) | Post-E5 (`7d2ca9db0bc6`) | Delta |
|---|---:|---:|---:|
| **Fase 1 Ciega (media ± DE)** | `41.93 ± 7.29 / 100` | `53.14 ± 8.08 / 100` | **`+11.21`** |
| **Fase 2 Post-Debate (media ± DE)** | `37.02 ± 2.55 / 100` | `49.29 ± 5.77 / 100` | **`+12.27`** |
| **Veredictos F2 (`14` asientos)** | `12 major_revision`, `2 reject` | `14 major_revision`, `0 reject` | **Eliminados los `reject`** |

La elevación E1–E5 produjo una mejora real, verificable y estadísticamente clara (`+12.27` puntos en Fase 2 y `0` votos `reject`), pero el panel mantiene **`major_revision` unánime (`14/14`)** bajo estándar `v1.0` porque el debate cruzado entre familias descubrió defectos P0 concretos en código que las compuertas actuales no detectaban.

---

## 2. Comparativa por Dimensión (`0–10`)

| Dimensión | R1 F1 | R1 F2 | Post-E5 F1 | Post-E5 F2 | Delta F2 |
|---|---:|---:|---:|---:|---:|
| `compiler_and_agent_ergonomics` | `5.29 ± 1.02` | `4.54 ± 0.63` | `6.02 ± 0.87` | `5.60 ± 0.47` | **`+1.06`** |
| `runtime_performance_vs_r` | `4.24 ± 0.90` | `4.00 ± 0.76` | `5.30 ± 0.81` | `4.86 ± 0.46` | **`+0.86`** |
| `xran_supply_chain_and_solver` | `3.52 ± 0.68` | `3.06 ± 0.37` | `5.64 ± 1.18` | `5.09 ± 0.92` | **`+2.03`** |
| `xrcs_workbench_and_provenance` | `4.56 ± 0.99` | `4.20 ± 0.76` | `5.36 ± 1.11` | `4.99 ± 0.88` | **`+0.79`** |
| `cross_platform_and_windows` | `2.77 ± 0.55` | `2.36 ± 0.45` | `5.21 ± 1.24` | `4.72 ± 1.00` | **`+2.36`** |
| `real_world_adoption_and_ci` | `3.49 ± 0.78` | `3.01 ± 0.62` | `4.88 ± 0.77` | `4.50 ± 0.52` | **`+1.49`** |

---

## 3. Comparativa por Familia (`agy` / `devin` / `muse`)

| Familia (`agent`) | Asientos | R1 F1 → F2 | Post-E5 F1 → F2 | Delta F2 (R3 - R1) |
|---|---:|---:|---:|---:|
| `agy` (`Claude 5.5` + `Gemini 4`) | 6 | `40.58 → 35.93` | `57.25 → 50.58` | **`+14.65`** |
| `devin` (`GPT-6.3 Astra` + `SWE-2`) | 4 | `42.88 → 38.69` | `56.12 → 53.00` | **`+14.31`** |
| `muse` (`Muse Spark 1.3`) | 4 | `43.00 → 37.00` | `44.00 → 43.62` | **`+6.62`** |

---

## 4. Desglose por Asiento (Post-E5 `7d2ca9db0bc6`)

| Asiento | Host | Motor | Modelo | F1 | F2 | Veredicto F2 |
|---|---|---|---|---:|---:|---|
| `reumanlab_agy_opus_pl` | `reumanlab` | `agy` | `claude-opus-5-5-high` | `49.0` | `46.0` | `major_revision` |
| `reumanlab_agy_agentdx` | `reumanlab` | `agy` | `gemini-4-carbon-high` | `59.5` | `51.5` | `major_revision` |
| `reumanlab_devin_astra63` | `reumanlab` | `devin` | `gpt-6-3-astra-high` | `53.5` | `51.5` | `major_revision` |
| `reumanlab_muse_numerics` | `reumanlab` | `muse` | `muse-spark-1.3-contributor` | `46.0` | `44.0` | `major_revision` |
| `alpha_agy_sonnet_ide` | `reumanlab-alpha` | `agy` | `claude-sonnet-5-5-high` | `54.0` | `52.0` | `major_revision` |
| `alpha_agy_harness_sec` | `reumanlab-alpha` | `agy` | `gemini-4-carbon-high` | `63.5` | `53.0` | `major_revision` |
| `alpha_devin_win_os` | `reumanlab-alpha` | `devin` | `swe-2-flash-high` | `56.0` | `50.0` | `major_revision` |
| `alpha_muse_ffi_abi` | `reumanlab-alpha` | `muse` | `muse-spark-1.3-contributor` | `35.0` | `35.0` | `major_revision` |
| `gamma_agy_xran_sec` | `reumanlab-gamma` | `agy` | `gemini-4-carbon-high` | `63.5` | `55.5` | `major_revision` |
| `gamma_devin_pkg_solver` | `reumanlab-gamma` | `devin` | `swe-2-flash-high` | `57.5` | `52.5` | `major_revision` |
| `gamma_muse_deploy` | `reumanlab-gamma` | `muse` | `muse-spark-1.3-contributor` | `41.0` | `45.0` | `major_revision` |
| `delta_agy_adoption` | `reumanlab-delta` | `agy` | `gemini-4-neon-medium` | `54.0` | `45.5` | `major_revision` |
| `delta_devin_ci_qa` | `reumanlab-delta` | `devin` | `swe-2-flash-medium` | `57.5` | `58.0` | `major_revision` |
| `delta_muse_magistrate` | `reumanlab-delta` | `muse` | `muse-spark-1.3-contributor` | `54.0` | `50.5` | `major_revision` |

---

## 5. Avances Verificados en E1–E5 (Por qué subió `+12.27` pts)

1. **CI 3-OS real (`linux`, `macos`, `windows`) con gates binarios ADR-003 (0% `libR` en rutas puras)** y prueba E2E `win.binary` en `xran-devel`.
2. **Núcleo de solver y CAS cliente en XRAN (`xran-devel` / `xr-pkg`)**: `PubGrub` con `CranVersion`, `xr.lock` determinista y hardening de permisos `CAS 0700/0444/0555` en cliente (`cas.rs:474-637`).
3. **Endurecimiento parcial de `xr-code-studio-devel`**: autenticación por ticket/cookie, `flock` en ledger y `FileWorktreeIsolation`.
4. **Compilador y lowering `@native` + `XR0405`**: avance real en diagnóstico estático y compilación nativa.

---

## 6. Bloqueantes P0 / P1 Restantes para `v1.0` (Consenso Inter-Familias)

### P0 — Bloqueantes Críticos
1. **SVG en blanco en Windows (`pdf-fallback`)**: `pkg_cmd.rs:L307-313` y `session.rs:L76-94,L147-151` emiten un `<rect>` blanco vacío como fallback en Windows mientras la compuerta CI `G-E5` solo verifica la subcadena `'<svg'`, invalidando el claim de plotting funcional en Windows.
2. **Desincronización de pins en `xr-code-studio(-devel)`**: `Cargo.toml` sigue fijado en `xr@91dcc73c` (Sprint E3, **4 commits y 2,652 inserciones** por detrás de `xr@1924b18`), excluyendo todo E5 (`@native`, `XR0405`, fixes Windows) y manteniendo `rust-version = "1.96"` inconsistente (`1.85`/`1.89` en los otros repos).
3. **Seguridad XRAN S0→S5 y Ed25519**:
   - `native_s2.rs:L51-115` ejecuta `rustc` sobre código externo sin sandbox (exfiltración de host vía `include_bytes!` en `#![no_std]`), mientras el `Dockerfile` carece de `rustc`.
   - `routes.rs:L40-45,L203-231` expone `POST /api/v1/publish` y `/api/v1/publish/windows/{r_minor}` con el mismo bearer token, puenteando `S0→S5`.
   - Las firmas Ed25519 no se persisten ni verifican end-to-end en `index.json`, `xr.lock` y cliente `xr-pkg`.
4. **Inconsistencia empírica en benchmarks y `@native` Windows**:
   - `e5_gate_g_e5.rs:264` corre con `N=300,000` frente a `N=150,000` reportado en el manuscrito, sin registrar si enlazó Rust, prebuilt o fallback C99, y `benchmarks/ucminf_4way_poc/results_summary.json` / `BENCHMARK_4WAY.md` contradicen las ganancias `W3a`/`W3b` del apéndice.
   - `prebuilt/{ARCH}` colisiona ELF Linux con COFF Windows y `Makevars.win` (`x86_64-pc-windows-gnu`) puede caer silenciosamente a C99 bajo Rtools/MSVC.

### P1 — Deuda Estructural y de Calidad
1. **Instalador Windows huérfano y sin `release.yml`**: `packaging/windows/windows-installer.workflow.yml` está fuera de `.github/workflows/` y acoplado a checkout privado; no hay artefactos Windows firmados ni `cargo fmt --check` en los 5 `ci.yml`.
2. **Soft-gates condicionales en CI**: `e4_gate_g_e4.rs:295-348` (Node/Chrome), corpus de 28 paquetes (early-return silencioso) y benchmarks sin `Rscript`.
3. **Ergonomía agéntica en runtime & `G-E2` estadístico**: `keep.source=FALSE`, sin `--format agent-json` en `xr run` ni `xr lsp`; `G-E2` usa 450 mutaciones generadas desde ~24 plantillas (`n_eff ≈ 24`, Wilson LB `≈ 0.86 < 0.95`) y `XR0301` usa lattice `may-defined`.
4. **Harness `xrcs` fail-open**: `HitlMode::Disabled` por defecto (`hitl.rs:68`) con `worker_eval_repl` en `ALLOWED_TOOLS`, errores de `ledger.append()` ignorados con `let _ =`, y `/tmp/xrcs-cli-bridge-ws`.
5. **FFI/ABI en `ucminfrust-devel`**: `#[panic_handler]` invocando `Rf_error` (`longjmp` bajo `panic=abort`), triple fórmula `work_len` (`6n+nn`/`7n+nn`/`7n+2nn`), `ctrl.has_invh` sin cargar a `d_mat`, y ausencia de `R CMD check` en `ucminfrust-xr-devel` y Windows/macOS.
