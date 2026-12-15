# Foro Técnico Tripartito de 9 Asientos: PoC `XRAN` (`uv`-for-`xr` + CRAN), `ucminfrust` y Benchmark Cuádruple

- **Run ID:** `da8612745f0b` (`status=done`, 4 nodos de cómputo `Node-A..D`)
- **Commit evaluado:** `xr-devel @ ed25f55` + `ucminfcpp`
- **Participación:** 9 asientos (`3 agy`, `3 devin`, `3 muse`) · `69` hallazgos Fase 1 · `68` réplicas cruzadas Fase 2

## Evaluación Cuantitativa (Fase 1 Ciega vs Fase 2 Post-Debate)

| Dimensión Evaluada (0–10) | Media F1 ± DE | Media F2 ± DE |
|---|---:|---:|
| `xran_uv_dual_protocol` | `4.29 ± 1.80` | `4.26 ± 0.95` |
| `ucminfrust_ffi_soundness` | `3.84 ± 2.00` | `3.52 ± 1.48` |
| `benchmark_rigor_w1_w4` | `3.89 ± 1.82` | `3.53 ± 1.25` |
| `governance_and_hygiene` | `7.07 ± 1.15` | `6.98 ± 0.73` |

## Remediaciones Arquitectónicas Incorporadas Antes de Etapas 2–6

1. **Preservación de stubs `.d.xr` en `cran.rs` (`delta_agy_coscientist:F1`):** `build_cran_target` ahora excluye `*.d.xr` de la transpilación `.xr -> .R`, preservando `inst/stubs/<pkg>.d.xr` intacto en tarballs duales CRAN+`xr`.
2. **Inmutabilidad y conformidad CRAN en `XRAN` (`reumanlab_devin_astra63:F3,F4`):** `POST /api/v1/publish` es idempotente si el SHA-256 coincide y responde `409 Conflict` si una misma `(name, version)` se intenta republicar con distinto digest; `src/contrib/PACKAGES[.gz]` sigue gramática CRAN estándar.
3. **Empaquetado determinista sin metadatos de host (`gamma_agy_governance:F3`):** `build_dual_xran_tarball` fija `uid=0`, `gid=0`, `mtime=0` y omite artefactos de compilación.
4. **FFI `#![no_std]` + comunicación inversa en `ucminfrust` (`reumanlab_agy_compiler:F5`, `reumanlab_devin_astra63:F9,F10`):** el kernel Rust compila sin `libstd` (`--features no_std_static`, `-C panic=abort`), usa `R_alloc` + máquina de estados de comunicación inversa para que ningún `longjmp` de `Rf_eval` cruce frames de Rust, verifica `MAYBE_REFERENCED` antes de escribir en `SEXP`, y evita FMA (`mul_add`) y empates distintos en `idamax` para lograr paridad `0.00e+00` contra `ucminfcpp`.
5. **Frontera legal y denylist fail-closed (`gamma_agy_governance:F4`, `reumanlab_agy_compiler:F8`):** `xr` y `xran` permanecen 100% MIT (`0% libR`), `ucminfrust`/`ucminfcpp.xr`/`ucminfrust.xr` declaran `License: GPL (>= 3)`, `xran/NOTICE.md` explicita la frontera de agregación, y `mdd*`/`rosario` están bloqueados por código en `xr port`, `xr add`, `xr publish` y `xran`.
6. **Rigor del benchmark cuádruple W1–W4 (`reumanlab_muse_epistem:F5`, `reumanlab_devin_astra63:F13-F15`):** diseño factorial 2×2 en proceso limpio `Rscript --vanilla` / `xr run`, `compiler::enableJIT(3)`, 5 corridas de warmup, 30 bloques pareados aleatorizados con reloj monotónico, aserción dura de paridad numérica (`|Δf| <= 1e-10`, igualdad de `neval`/`convergence`) y separación entre latencia de `xr check` y tiempo del optimizador.
