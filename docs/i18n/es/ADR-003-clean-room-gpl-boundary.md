# ADR-003: Frontera Legal Clean-Room y Aislamiento GPL-2+ (`xr` vs `r-source` y `libR`)

- **Estado:** Aceptado (Contrato v0.1, tras DiDAL Ronda 1 y Ronda 2)
- **Organización:** alrobles Factory
- **Referencia:** `alrobles/knowledgebase/plans/ecoSeek/adr/ADR-003-repo-boundaries.md`

---

## 1. Contexto

El compilador y CLI de `xr` se construyen bajo licencia **MIT** sobre cimientos permisivos (`posit-dev/air`, `biomejs/biome`, `etiennebacher/jarl`, `posit-dev/ark`, `A2-ai/rv`). En contraste, GNU R (`wch/r-source`) y su biblioteca en tiempo de ejecución `libR.so` se distribuyen bajo **GPL-2+**.

En las Rondas 1 y 2 del Foro DiDAL se demostró que:
1. Enlazar o cargar `libR.so` dentro del proceso del binario principal `xr` crea ambigüedad de obra derivada GPL-2+ y riesgo de *Undefined Behavior* si `Rf_error`/`jump_to_top_ex` (`longjmp` en C) atraviesa frames Rust con `Drop`.
2. `cargo deny check licenses` por sí solo es ciego si un crate MIT (`libr`/`harp`) carga `libR.so` dinámicamente vía `libloading` (`dlopen`).

---

## 2. Decisión: Arquitectura de Tres Artefactos Separados

Se establecen tres fronteras físicas y de proceso inviolables:

| Artefacto | Crates / Origen | Licencia | Regla Dura de Frontera |
|---|---|---|---|
| **1. CLI y Compilador `xr`** | `xr-cli`, `xr-syntax`, `xr-hir`, `xr-types`, `xr-diagnostic`, `xr-transpile`, `xr-pkg`, `xr-mcp` | **MIT** | **0% dependencia directa o transitiva en `libr`, `harp` o `libloading` hacia `libR`.** Verificado en CI con `cargo deny check bans` y `cargo tree -e features`. |
| **2. Worker de Ejecución `xr-worker`** | `v0.1`: subproceso limpio vía `oak_r_process` (`Rscript --vanilla`). `v0.2`: binario auxiliar separado (con ADR de memoria previo) | MIT (código fuente propio) | Se comunica con `xr` exclusivamente por proceso (`stdin`/`stdout`/Unix Socket). **Prohibido distribuir o empaquetar `libR.so` dentro de releases de `xr`.** |
| **3. Oráculo Diferencial `xr-oracle-harness`** | Invoca el binario externo compilado desde `r-source` | MIT (harness) / GPL-2+ (oráculo externo) | Comunicación estricta fuera de proceso (`stdin`/`stdout`/JSON). **Prohibido copiar código C/headers de `r-source` dentro de `xr-devel`.** |

---

## 3. Consecuencias y Compuertas

- **Positivo:** El binario `xr` (`check`, `fmt`, `build --cran`, `mcp`, `explain`, `add`) permanece 100% MIT limpio, auditable y libre de `longjmp` C.
- **Compuertas obligatorias en CI:**
  1. `cargo deny check licenses`
  2. `cargo deny check bans` (bloqueando `libr`, `harp` y dependencias GPL en el grafo de `xr-cli` y todos los crates del compilador estático).
  3. Atribución completa en `NOTICE.md` (incluyendo `Biome` MIT OR Apache-2.0).
