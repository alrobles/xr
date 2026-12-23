# ADR-005: Contratos Graduales (`Sound-Modulo-Dynamic`), Aceleración `@native` SIMD y Veredicto Cuantitativo `v0.4.0`

- **Estado:** Aceptado (Contrato `v0.4.0`, tras 3 rondas de diseño + 2 rondas de evaluación cuantitativa con 7 asientos)
- **Organización:** alrobles Factory
- **Referencias:** `docs/PRODUCT_DEFINITION.md`, `docs/MASTER_ROADMAP.md`, `docs/DEVELOPMENT_CONTRACT.md`, `docs/ADR-003-clean-room-gpl-boundary.md`, `docs/roadmap/XR_PRODUCT_ROADMAP_XRAN_GATE_AND_WINDOWS_LATAM.md`

---

## 1. Contexto y Motivación

En `xr v0.3.0`, el lowering de `@native` (`crates/xr-transpile/src/native_lower.rs` y `native_emit.rs`) pierde vectorización SIMD y presenta brechas de solidez semántica frente a GNU R:
1. **Asesinos de vectorización LLVM:** el cast `usize -> f64 -> usize` (`1usize..=n` $\to$ `i as f64` $\to$ `(i as usize).saturating_sub(1)`) rompe `ScalarEvolution` (53 bits de significando); los `return -2` internos bloquean `LoopVectorize`; `Rf_coerceVector(..., REALSXP)` duplica tráfico DRAM en índices `INTSXP`; `abs`/`max`/`min` emiten FFI C o ternarios `? :` inválidos en Rust; y `xr run` compila sin `-C target-cpu=native`.
2. **Brechas de solidez IEEE-754 y R `.Call`:** `crates/xr-types/src/builtins.rs` propaga `NoNa ± NoNa -> NoNa` aunque `Inf - Inf = NaN` y `0 * Inf = NaN`; `native_emit.rs` crashea con `-1` en `numeric(0)`; `OBJECT(s) == 1` (S3/S4 como `Date`, `units`) se ignora; `ATTRIB` (`dim`, `names`) se recorta silenciosamente; y `R/*.R` con `# @native` no es entrada de `xr build --cran` (`crates/xr-transpile/src/cran.rs`).

Inspirado en cómo **Rattle** (Anthropic) supera a Safe Rust elevando invariantes de contrato fuera del bucle interno, `xr` adopta **Contratos Graduales** sin exigir tipado estricto ni solucionadores SMT externos (preservando **0% `libR`** bajo `ADR-003` y **Gate G2 `< 15 ms`**, `p50 ~ 5.24 ms`).

---

## 2. Arquitectura de Contratos Graduales (`Sound-Modulo-Dynamic`)

1. **Retículo numérico IEEE-754 de 4 niveles:**
   $$\text{MayContainNa}\ (\top) \;\sqsupset\; \text{NoNa} \;\sqsupset\; \text{Finite} \;\sqsupset\; \text{Interval}(\text{lo}, \text{hi}) \;\sqsupset\; \bot$$
   - `Numeric!finite` excluye `NA`, `NaN` y $\pm\infty$.
   - `NoNa ± NoNa -> MayContainNa` (`Inf - Inf = NaN`); `Finite ±* Finite -> NoNa` (overflow finito produce $\pm\infty$, nunca `NaN`).
2. **`SoftPre` vs `HardPre`:** Las guardas estándar `stopifnot(...)` al inicio de una función R exportan un `SoftPre` (`0` falsos positivos en código R dinámico; solo falla estáticamente ante contradicción $\bot$); `# @requires` y `: Numeric!finite` imponen `HardPre`.
3. **Directivas Roxygen-safe:** Se estandarizan comentarios de un solo `#` (`# @native`, `# @requires`, `# @ensures`), invisibles para `roxygen2` y `Rscript`, preservados en la CST de `xr-syntax`.
4. **Solver `ContractEnv` + `DimUf` + `KernelProofCert` y `GuardSchedule` de 3 niveles:**
   - `Elided`: llamadas internas verificadas (Edge i / `# @ensures`).
   - `FusedSimdEpilogue`: reducciones y salidas `Rf_allocVector` frescas en **1 sola pasada DRAM** con máscara de bits en registros.
   - `HoistedPreScan`: validación previa para mutaciones `@out` o *scatter* con alias.
5. **Portabilidad CRAN (`ADR-003` + 3-OS):** `-C target-cpu=native` se usa **únicamente** en la caché local de `xr run` (`XR_NATIVE_CACHE_DIR`); queda **prohibido** en `src/Makevars` de `xr build --cran`, que usa compilación portable (y dispatch `cpuid` en fases posteriores).

---

## 3. Veredicto Cuantitativo Multi-Agente (2 Rondas × 7 Asientos)

Evaluado contra la rúbrica del Diseño Maestro (`0–100`):
$$\text{Global} = 10 \times (0.25\,D_{\text{sem}} + 0.25\,D_{\text{perf}} + 0.20\,D_{\text{cran}} + 0.15\,D_{\text{agent}} + 0.15\,D_{\text{gov}})$$

| Decisión | Opción Ganadora | Media F1 ± DE | Media F2 ± DE | Votos F2 | Guardarraíles No Negociables |
|---|---|---:|---:|---:|---|
| **D1 — Reducciones SIMD** | **`D1-C`: Kahan-Neumaier SIMD8** por defecto (`fp="strict"` / `fp="fast"` opt) | `90.34 ± 1.59` | **`89.15 ± 1.85`** | **7/7** | Prohibir contracción FMA en `TwoSum` (`black_box` / `-ffp-contract=off`); `rel_err == 0.0` bajo `+fma`; registrar `fp_mode` en `.xr-provenance.json`. *(Calibración BFGS: `144` vs `1,963` evals seq, `13.6×` menos).* |
| **D2 — Autoría CRAN** | **`D2-B`: `R/*.{R,r,xr}`** en `R/` vía pre-filtro de bytes + CST | `91.31 ± 0.75` | **`90.76 ± 0.92`** | **7/7** | Pre-filtro anclado a inicio de línea `^\s*#\s*@(native\|requires\|ensures)\b` + confirmación CST; `0` diff en `.R` planos; paridad SHA-256 de `inst/stubs/<pkg>.d.xr` en `XRAN S2_AUTO_GATED`. |
| **D3 — Atributos R** | **`D3-B`: Fast-path estructural** (`!OBJECT && !IS_S4_OBJECT` + `SHALLOW_DUPLICATE_ATTRIB`) | `91.51 ± 0.75` | **`90.64 ± 0.73`** | **7/7** | `PROTECT(out)` antes de `SHALLOW_DUPLICATE_ATTRIB` bajo `gctorture(TRUE)`; whitelist `{R_DimSymbol, R_DimNamesSymbol, R_NamesSymbol}`; precedencia `dim > lhs names` (`2.25×` en nombrados, `1.58×` en `1000×1000`). |

---

## 4. Hoja de Ruta `xr v0.4.0`

- **Fase 0 (Solidez y ABI):** `!finite` en `xr-syntax`/`xr-hir`/`xr-types`, arreglo `builtins.rs` (`NoNa`), `HirExprKind::AssignSubset` (`flow-kill`), arreglo `__xr_m -> .xr_m`, `abs`/`min`/`max` válidos en Rust, `numeric(0)` + `XLENGTH` + `NA_INTEGER` + `D3-B` en `native_emit.rs`, `D2-B` + `R_init_<pkg>` + formato limpio sin `#line`/`.xptr` en `cran.rs`, y `target-cpu=native` solo en `xr run` local.
- **Fase 1 (Motor de Contratos y SIMD):** `ContractEnv` + `DimUf` + `KernelProofCert`, bucles `0..n` `usize`, `GuardSchedule` (`FusedSimdEpilogue`, gather clamp, `Elided`), `kahan_simd8`, lints `XR0411`–`XR0412`.
- **Fase 2 (Donación Bidireccional y Portabilidad):** `xr transpile --pure-r`, dispatch `cpuid` multi-versión en CRAN, `.xr_unchk_*`.
- **Fase 3 (UX Agéntica):** Diagnósticos `XR0701`–`XR0703`, `guard_tier` en MCP `xr_check` y encadenamiento `# @ensures`.
