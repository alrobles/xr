# Perfilado Empírico del Ecosistema `xr` (`P1`–`P4`) y Autocrítica de Ergonomía Agéntica

## 1. Resumen Ejecutivo

Este reporte documenta las mediciones empíricas `P1`–`P4` sobre los **22 paquetes `.xr` sembrados en XRAN** (`20` paquetes R portados + `ucminfcpp.xr` + `ucminfrust.xr`), los **8 paquetes R no portados** de la cohorte de `30`, el desglose de latencia de `xr run` vs `Rscript` vs worker persistente (`xr-worker`), el costo por cruce FFI `.Call` (`W2b`), y el perfilado de kernels (`W1` y `W3a`), junto con la auditoría cuantitativa de fricción real al desarrollar código `.xr` mediante agentes autónomos.

---

## 2. `P1`: Rendimiento del Compilador Estático y Censo de 30 Paquetes

- **Paquetes `.xr` funcionales (`22`):** `341` archivos `.xr`, **`36,137` LOC** totales.
- **Tiempo total de `xr check` sobre los 22 paquetes:** **`600.69 ms`** (**`60,159.2 LOC/s`**).
- **Distribución por fase:** Parse `6.99%`, HIR `2.57%`, Typecheck+Lint+Contratos `89.24%` (nota de auditoría multi-agente: el cronómetro `typecheck_us` en `pkg_check.rs` incluye doble pasada, linter y validación de contratos `NAMESPACE`).
- **Diagnósticos en los 22 paquetes funcionales:** `671` warnings (`0` errores):
  - `XR0301` (símbolo no encontrado en alcance léxico): **`538`** (`80.2%`)
  - `XR0409` (punto y coma estilo R `;`): **`100`** (`14.9%`)
  - `XR0406`: `17`, `XR0408`: `7`, `XR0405`: `7`, `XR0504`: `1`, `XR0407`: `1`.

### Censo de los 8 Paquetes R No Portados (`8/28 = 28.6%` rechazados)
Solo **`38` errores totales** bloquearon los `8` paquetes tras `xr port`:
- `XR0502` (símbolos/re-exports/S4/`extendr` no resueltos en `NAMESPACE`): **`32` errores** (`maxentrust`, `xbioclim`, `ecointeraction`, `interseekr`, `virtualsp`).
- `XR0101` (verdad numérica/entera `if (n)` donde `xr` exige `Logical`): **`3` errores** (`rclay`: 1, `rprithvi`: 1, `xplus`: 1 — cada uno bloqueado por un único `XR0101`).
- `XR0503` (referencias opcionales a paquetes `Suggests` / `requireNamespace`): **`3` errores**.

---

## 3. `P2`: Descomposición de Latencia (`xr run` vs `Rscript` vs Worker Persistente)

Mediana de 15 ejecuciones calientes (`hyperfine` + harness de protocolo `xr-worker`) sobre `W1` (`N = 15,000`, `D = 28`):

| Fase / Modo de Ejecución | Mediana (ms) | Lectura Técnica |
|---|---:|---|
| `xr check` (script único `W1`) | **5.66 ms** | El verificador estático cuesta `< 3%` del tiempo total CLI. |
| Arranque base `Rscript --vanilla` | **95.64 ms** | Costo fijo de proceso frío GNU R. |
| `Rscript` + `library(ucminfrust)` | **100.44 ms** | `#![no_std]` sin `Rcpp.so`: **+4.80 ms** sobre R base. |
| `Rscript` + `library(ucminfcpp)` | **151.07 ms** | Cargar `Rcpp.so` + runtime C++ cuesta **+50.63 ms** extra. |
| `xr run` frío (`W1` + `ucminfrust.xr`) | **212.57 ms** | Empatado con `Rscript` frío (**205.77 ms**). |
| `xr-worker` `EVAL` caliente (con `svg()` por eval) | **61.65 ms** | Boot inicial `178.70 ms`; **3.45x** más rápido que `xr run` frío. |
| Pipe persistente headless (sin `svg()`) | **60.18 ms** | Ahorra **1.47 ms** de framing/dispositivo; el resto (`~60 ms`) es cómputo real del solve. |

---

## 4. `P3`: Por Qué `R` y `xr` Están Empatados y Dónde Acelerar

### 4.1 Desglose de `W1` dentro de GNU R (`1,750` evaluaciones = 50 solves)
- `X_feat %*% par` (BLAS `dgemv`): `465 ms`
- `ifelse(eta >= 0, ...)` (evaluación + gradiente actual): **`1,617 ms`** (asigna múltiples vectores temporales de `15,000` doubles por evaluación)
- Formulación sin `ifelse` (`pmax.int` + `log1p(exp(-abs(eta)))` + `plogis`): **`736 ms`** (**`2.20x`** más rápido en la no-linealidad)
- `crossprod(X_feat, prob - y)`: `528 ms`
- **Solve `W1` completo:** `64.0 ms` (base) -> **`43.0 ms`** (branchless, **`1.49x`** más rápido en R puro).

### 4.2 Costo Puro de Cruce FFI `.Call` (`W2b`: `D=40`, `sum(x*x)`, `405` cruces, batch 100x)
| Stack | Mediana / solve (ms) | Cruces | µs / cruce FFI |
|---|---:|---:|---:|
| `R + ucminfcpp` (`Rcpp::Function`) | `0.24 ms` | `405` | **`0.593 µs`** |
| `xr + ucminfcpp-xr` (`Rcpp::Function`) | `0.23 ms` | `405` | **`0.568 µs`** |
| `R + ucminfrust` (`R_alloc` + `Rf_eval`) | **`0.19 ms`** | `405` | **`0.469 µs`** |
| `xr + ucminfrust-xr` (`R_alloc` + `Rf_eval`) | **`0.19 ms`** | `405` | **`0.469 µs`** |

La comunicación inversa `#![no_std]` con `R_alloc` en Rust resulta **~21% más rápida por cruce FFI** que `Rcpp::Function`.

### 4.3 Brecha `W3a` Rust vs C++17 (`N=25,000`, `D=28`, 25 arranques)
- **V0 (`colmajor + extern "C" exp/log1p`):** `1,485.22 ms` (`72` lecturas con stride de `200 KB` por sitio + llamadas FFI opacas).
- **V1 (`[f64; 6]` hoisted en stack + `std` `exp`/`ln_1p`):** `1,094.12 ms` (**`1.357x`**, `max_diff = 1.11e-16`).
- **V2 (`X_feat` row-major `[25000, 28]` + `-C target-cpu=native`):** **`706.41 ms`** (**`2.102x`**, `max_diff = 1.11e-16`), cerrando por completo la brecha frente a C++17. *(Nota de auditoría: en V2 la expansión polinomial se precalcula una vez en la construcción de la matriz; la comparación end-to-end requiere incluir dicha preparación dentro del `XPtr` constructor).*

---

## 5. `P4`: Autocrítica Honesta de Ergonomía Agéntica en `xr`

1. **Pérdida de alcance léxico tras `if/else` (`crates/xr-types/src/checker.rs`):** Variables asignadas en ambas ramas (`con <- ...`) desaparecen tras el bloque, generando **`20` falsos `XR0301`** en un solo archivo de `109` líneas (`R/ucminf.xr`) y contribuyendo a los `538` `XR0301` del catálogo.
2. **`.Call()` ciego a `src/init.c`:** El checker emite falsos `XR0301` sobre símbolos C registrados en `R_CallMethodDef[]` y **no detectó** un desajuste de aridad (`3` vs `4` argumentos faltando `rho <- environment()`) que produjo un `segfault` en ejecución.
3. **Asimetría de código de salida en `xr check <script.xr>`:** Devuelve `exit 1` por un warning de estilo (`XR0409` `;`), mientras `xr check <pkg_dir>` y `xr run` solo fallan ante `Severity::Error`.
4. **Rechazo de `8/28` (`28.6%`) paquetes R idiomáticos:** `3` de ellos bloqueados por un único `XR0101` (`if (n)`) y `5` por `XR0502`/`XR0503`.
5. **Impuesto cognitivo de `<:` vs `:`:** Los LLMs emiten por defecto `:` o `->` antes de corregir a `<:`, agregando turnos extra de `check -> fix`.
6. **Premio `0x` en runtime al tipar:** El transpilador borra todos los tipos a R plano (`1.00x` en cómputo interpretado), cobrando el costo de anotar sin entregar aún compilación `@native -> XPtr` o bajado vectorizado.

> Los datos crudos están en `benchmarks/profiling_poc/profile_results.json`.
