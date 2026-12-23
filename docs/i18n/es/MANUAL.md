# Manual Completo de Programación en Extended R (`xr v0.6.1`)

**Autor:** Angel Luis Robles Fernandez

Este manual documenta de extremo a extremo el lenguaje **`xr` (Extended R)**, su compilador estático `clean-room` (`0% libR` en el CLI), su sistema de tipos graduales, el diseño por contratos, los kernels numéricos `# @native` en `#![no_std]` Rust SIMD (`Kahan-SIMD8`), la elisión interprocedural `.xr_unchk_*` en clausuras de optimizadores, el puente bidireccional con R clásico / CRAN y el flujo agéntico con `xr mcp` y `--test-contracts`.

---

## Capítulo 1. Instalación, Arquitectura Clean-Room (`ADR-003`) y CLI Unificado

### 1.1 Principio de diseño (`ADR-003`)
- El binario principal `xr` está escrito íntegramente en Rust con licencia MIT (sin enlazar `libR` GPL-2+).
- Cuando se requiere ejecutar código R real (`xr run`, `xr repl`, `--test-contracts`), `xr` delega por IPC a un proceso separado (`xr-worker`) que aísla `libR` y las trampas `longjmp` / `SIGSEGV`.

#### 1.1.1 ¿Por qué IPC fuera de proceso? Aislamiento de trampas `libR` (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)
Enlazar `libR` dentro de un proceso Rust rompe tanto `ADR-003` (MIT vs GPL-2+) como las invariantes de pila y memoria de Rust. `xr-worker` aísla cuatro trampas del runtime C en un subproceso sanitizado `Rscript --vanilla` (`Command::env_clear()`), comunicándose por IPC stdio en tramas hexadecimales (`EVAL`, `INSPECT`, `SLICE`, `PROVENANCE`, `QUIT` -> `XR_OK` / `XR_ERR`):

| Trampa / Riesgo | Por qué falla `libR` en-proceso | Cómo lo aísla `xr` |
| :--- | :--- | :--- |
| **`longjmp` (`Rf_error`, `stop`, OOM)** | Un `longjmp` en C sobre frames Rust omite `Drop` y produce Comportamiento Indefinido (UB) inmediato | `xr-worker` captura errores dentro de R (`tryCatch` + `withCallingHandlers` + `srcref`) y emite `XR_ERR`; los kernels `# @native` retornan `i32` (`-5`) para que C99 llame `Rf_error` solo tras salir de Rust |
| **`SIGSEGV` / `SIGBUS` / `SIGABRT`** | Un *segfault* en un `.so` de C/C++/Fortran tumba el CLI, LSP o servidor MCP huésped | Solo termina el hijo `Rscript`; `roundtrip_eval` detecta `EOF` y relanza un worker limpio (`worker_generation + 1`) |
| **`SIGINT` en bucles densos** | Esperar un `Mutex` de sesión bloquea la cancelación de cómputo numérico | `WorkerControlHandle` envía `SIGINT` *lock-free* vía `AtomicU32` PID; el manejador `interrupt` de R emite `XR_ERR` preservando `.GlobalEnv` |
| **Promesas `PROMSXP` y bindings activos** | Inspeccionar desde C dispara efectos secundarios de `delayedAssign` / `makeActiveBinding` | `INSPECT` y `SLICE` verifican `bindingIsActive` y `env_binding_are_lazy` / `.xr_safe_env$evaluated` antes de leer valores |

Consulta el análisis completo en [XR_WORKER_IPC_AND_LIBR_TRAPS.md](XR_WORKER_IPC_AND_LIBR_TRAPS.md).
- Los archivos fuente `.xr` pueden compilarse a:
  1. **Paquete CRAN nativo (`xr build --cran`)**: genera wrappers `.R`, un shim C (`src/xr_native_shim.c`) y kernels `#![no_std]` Rust (`src/rust/xr_native_kernels.rs`) con detección `cpuid` en tiempo de ejecución (`AVX2+FMA` -> `SSE2`/`NEON` -> fallback ISO C99), listo para `R CMD check --as-cran` con `0 NOTEs`.
  2. **R estándar cero-residuo (`xr transpile --pure-r` / `xr build --pure-r`)**: borra todas las anotaciones de tipo, transforma `# @requires` en `stopifnot(...)` deduplicados y reescribe `.xr_unchk_<fn>` al nombre original `<fn>` (`codetools::checkUsage == 0`).

### 1.2 Instalación (Unix y PowerShell de Windows)

#### 1.2.1 Opción A — Binarios Precompilados (Sin Rust / `cargo`)
Descarga el archivo para tu plataforma (`x86_64` Linux, Apple Silicon macOS o `x86_64` Windows) desde `https://github.com/alrobles/xr/releases/latest`:

- **Linux (`x86_64`) / macOS (`aarch64`):**
  ```bash
  tar -xzf xr-v*-*.tar.gz
  mkdir -p ~/.local/bin
  install -m 0755 xr-v*/bin/xr xr-v*/bin/xr-worker ~/.local/bin/
  xr --version
  ```
- **Windows (`PowerShell`, sin privilegios de administrador):**
  ```powershell
  Expand-Archive -Path .\xr-v*-x86_64-pc-windows-msvc.zip -DestinationPath "$env:TEMP\xr_dist" -Force
  $xrBin = "$env:USERPROFILE\.xr\bin"
  New-Item -ItemType Directory -Force -Path $xrBin | Out-Null
  Copy-Item "$env:TEMP\xr_dist\xr-v*\bin\xr.exe", "$env:TEMP\xr_dist\xr-v*\bin\xr-worker.exe" $xrBin -Force
  $env:PATH = "$xrBin;$env:PATH"
  [Environment]::SetEnvironmentVariable("PATH", "$xrBin;" + [Environment]::GetEnvironmentVariable("PATH", "User"), "User")
  xr --version
  ```

#### 1.2.2 Opción B — Instalar Rust y `cargo` (`rustup`, `rustc >= 1.89`) y Compilar desde Fuente

- **Unix (Linux y macOS `bash` / `zsh`):**
  1. Asegúrate de tener compilador C y `git` (`sudo apt install -y build-essential curl git` en Debian/Ubuntu, o `xcode-select --install` en macOS).
  2. Instala `rustup` (incluye `rustc` y `cargo`):
     ```bash
     curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
     source "$HOME/.cargo/env"
     rustc --version && cargo --version
     ```
  3. Clona y compila `xr` + `xr-worker`:
     ```bash
     git clone https://github.com/alrobles/xr.git && cd xr
     cargo build --release --locked -p xr-cli -p xr-worker
     mkdir -p ~/.local/bin
     cp target/release/xr target/release/xr-worker ~/.local/bin/
     xr --version
     ```

- **Windows (`PowerShell`):**
  1. Instala `rustup` (`rustc` + `cargo`) con `winget` (o el instalador oficial `rustup-init.exe`):
     ```powershell
     winget install --id Rustlang.Rustup -e --source winget
     # Respaldo si winget no está disponible:
     # Invoke-WebRequest -Uri https://win.rustup.rs/x86_64 -OutFile "$env:TEMP\rustup-init.exe"
     # & "$env:TEMP\rustup-init.exe" -y
     $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
     rustc --version; cargo --version
     ```
  2. *(Opcional, para compilar staticlibs `# @native` CRAN con Rtools en Windows):*
     ```powershell
     rustup target add x86_64-pc-windows-gnu
     ```
  3. Clona y compila `xr` + `xr-worker`:
     ```powershell
     git clone https://github.com/alrobles/xr.git
     Set-Location xr
     cargo build --release --locked -p xr-cli -p xr-worker
     $xrBin = "$env:USERPROFILE\.xr\bin"
     New-Item -ItemType Directory -Force -Path $xrBin | Out-Null
     Copy-Item target\release\xr.exe, target\release\xr-worker.exe $xrBin -Force
     $env:PATH = "$xrBin;$env:PATH"
     [Environment]::SetEnvironmentVariable("PATH", "$xrBin;" + [Environment]::GetEnvironmentVariable("PATH", "User"), "User")
     xr --version
     ```

### 1.3 Referencia de subcomandos CLI
| Comando | Propósito |
| :--- | :--- |
| `xr check --fix --explain --test-contracts --deny-warnings archivo.xr` | Aplica fixes automáticos, formatea CST, verifica tipos/contratos y ejecuta fuzzing de fronteras (también soporta `.xrmd`, `.Rmd`, `.qmd`) |
| `xr doc rd [pkg_dir]` / `xr doc render archivo.xrmd` | Genera `man/*.Rd` para CRAN o renderiza Markdown ejecutable con gráficas SVG vectoriales |
| `xr site build [dir] --out site` | Construye el sitio web estático estilo `pkgdown` (`xr` ↔ `Pure R`, KaTeX, `search.json`, `llms.txt`) |
| `xr site init-pages [dir] --enable` | Genera `.github/workflows/pages.yml` y activa GitHub Pages (`workflow` mode) |
| `xr site deploy [dir] --branch gh-pages` | Construye y publica el sitio en una rama huérfana `gh-pages` vía `git worktree` temporal |
| `xr check archivo.xr --format agent-json` | Emite diagnósticos estructurados `xr.diagnostic.v1` + telemetría SIMD/elisión |
| `xr fmt archivo.xr` / `xr lint archivo.xr --fix` | Formateo lossless CST y reglas estáticas de estilo/seguridad |
| `xr run --daemon script.xr` | Verifica estáticamente y ejecuta en el daemon caliente `xr-worker` |
| `xr transpile --pure-r archivo.xr` | Dona `.xr` a R estándar sin dependencias ni residuos |
| `xr build --cran pkg/` / `xr build --pure-r pkg/` | Construye paquete R instalable para CRAN o donación pure-R |
| `xr explain XR0105` | Explicación offline determinista de cualquier código diagnóstico |
| `xr mcp` / `xr lsp` / `xr repl` | Servidores stdio MCP (12 herramientas), LSP y REPL interactivo |

---

## Capítulo 2. Sistema de Tipos Graduales y Retícula 3-Valuada (`AnyNa`, `NoNa`, `Finite`)

### 2.1 Sintaxis exacta de firmas y bindings locales
- **Parámetros y retorno de función** usan siempre **`:`** (nunca `<:` ni `->`):
  ```r
  rescale_vec <- function(x: Numeric!finite, scale: Numeric!finite = 1.0): Numeric {
    x * scale
  }
  ```
- **Bindings locales** (opcionales) usan **`<:`**:
  ```r
  n <: Integer!na <- length(x)
  ok <: Logical!na <- n > 0L
  ```
- **Alias de tipo**:
  ```r
  type ProbVec = Numeric!finite
  ```

### 2.2 Tipos base y contenedores
| Tipo `xr` | Semántica en R y frontera C-ABI |
| :--- | :--- |
| `Numeric` | Vector/escalar `double` (`REALSXP` o `INTSXP` promocionado; rechaza `logical` en `@native`) |
| `Integer` | Entero estricto (`is.integer(x)` en frontera; usar literales `0L`, `1L`, `2L`) |
| `Logical` | Booleano estricto (`is.logical(x)`); usar `Logical!na` en condiciones `if (...)` |
| `Character` | Vector de cadenas (`character`) |
| `Matrix<T>` | Matriz 2D column-major (`is.matrix(M)`, `nrow(M)`, `ncol(M)`, `M[i, j]`) |
| `DataFrame<{ col: T, ..R }>` | DataFrame polimórfico por filas (ver Capítulo 3) |
| `Function` | Clausura o función R (`is.function(fn)`) |
| `List` | Lista nombrada R (`list(...)`) |
| `T?` | Tipo anulable (`NULL` o `T`) |

### 2.3 Retícula de refinamientos IEEE-754 (`!na` y `!finite`)
- `!na`: garantiza ausencia de `NA` y `NaN` (`!anyNA(x)`).
- `!finite`: garantiza `!na` y ausencia de `Inf` / `-Inf` (`all(is.finite(x))`).
- **Ensanchamiento en sumas (`XR0105`):** en aritmética IEEE-754, `Finite + Finite` puede desbordar a `Inf`, por lo que `xr-types` ensancha el resultado de una suma de `Finite` a `Numeric` (`NoNa`). Por eso las funciones de reducción devuelven `: Numeric` (no `: Numeric!finite`).
- **Refinamiento por flujo:** un `if (all(is.finite(x))) { ... }` o `stopifnot(all(is.finite(x)))` promueve automáticamente el tipo de `x` dentro de la rama o del resto del bloque.

---

## Capítulo 3. DataFrames Polimórficos por Filas y las 4 Joyas de R

`xr` preserva la ergonomía idiomática de R mientras elimina sus trampas silenciosas:

1. **Pipes nativos (`|>` con `_`):** totalmente soportados y tipados de extremo a extremo.
2. **DataFrames abiertos (`DataFrame<{ ..., ..R }>`):**
   - `..R` indica polimorfismo por filas: acepta columnas adicionales sin romper el contrato.
   - En `--pure-r` y `--cran`, `xr` sintetiza automáticamente `is.data.frame(df)` y `all(c("col1", "col2") %in% names(df))`.
   - **Regla anti-partial-matching:** dentro del cuerpo, usa `df[["lat", exact = TRUE]]` (y verifica `sum(names(df) == "lat") == 1L` cuando requieras unicidad exacta) en lugar de `df$lat`, evitando que una columna `latitude` satisfaga silenciosamente a `lat`.
   ```r
   # @requires sum(names(records) == "lat") == 1L, sum(names(records) == "suitability") == 1L
   # @requires all(is.finite(records[["lat", exact = TRUE]])), all(records[["lat", exact = TRUE]] >= -90.0), all(records[["lat", exact = TRUE]] <= 90.0)
   # @requires all(is.finite(records[["suitability", exact = TRUE]])), all(records[["suitability", exact = TRUE]] >= 0.0), all(records[["suitability", exact = TRUE]] <= 1.0)
   score_occurrences <- function(
     records: DataFrame<{ lat: Numeric!finite, suitability: Numeric!finite, ..R }>
   ): Numeric {
     if (nrow(records) == 0L) {
       return(0.0)
     }
     mean(records[["suitability", exact = TRUE]])
   }
   ```
3. **Fórmulas tipadas (`Formula<y ~ x1 + x2, in D>`):** validan que las variables de respuesta y predictores existan en el esquema `D` del `DataFrame`.
4. **Expresiones con data-masking (`Scoped<T, D>`):** preservan la semántica `PROMSXP` en tiempo de ejecución.

---

## Capítulo 4. Diseño por Contratos (`# @requires`, `# @ensures`, `SoftPre`)

### 4.1 Átomos de contrato reconocidos estáticamente
El parser de contratos (`xr-hir::lower_contracts`) reconoce tanto directivas `# @requires ...` / `# @ensures ...` como `stopifnot(...)` al inicio de la función (`SoftPre`):

| Expresión en `# @requires` | Átomo IR (`ContractAtom`) | Dónde se ejecuta en `@native` |
| :--- | :--- | :--- |
| `is.numeric(x)`, `is.integer(idx)`, `!is.object(x)` | `IsNumeric`, `IsInteger`, `NotObject` | Shim C (`xr_is_fast_*_sexp`) + `.xr_fallback_*` |
| `is.null(dim(x))` | `NoDim(x)` | Guarda C $O(1)$ (`Rf_getAttrib(s_x, R_DimSymbol)`) |
| `length(x) == length(y)` | `LenEq(x, y)` | Guarda C $O(1)$ (`XLENGTH`) + `DimUf` |
| `length(theta) == 3L` | `LenEqConst(theta, 3)` | Guarda C $O(1)$ (`XLENGTH != 3`) |
| `length(lut) >= 1L` | `LenGe(lut, 1)` | Guarda C $O(1)$ (`XLENGTH < 1`) |
| `nrow(Q) >= 1L`, `ncol(Q) == 16L` | `MatDimGe`, `MatDimEqConst` | Guarda C $O(1)$ (`Rf_nrows` / `Rf_ncols`) |
| `length(y) == nrow(Q)` | `LenEqMatDim` | Guarda C $O(1)$ (`XLENGTH(s_y) != Rf_nrows(s_Q)`) |
| `sigma > 0.0`, `tbase < tupper` | `ScalarCmp`, `ScalarVarCmp` | Guarda C $O(1)$ (`xr_as_scalar_real`) |
| `all(w >= 0.0)`, `all(tmin <= tmax)` | `ElemScalarCmp`, `ElemVecCmp` | Prescan SIMD / Rust (retorna `-5` -> `Rf_error`) |
| `all(idx >= 1L & idx <= length(lut))` | `ElemRange` | Gather acotado con bandera `__xr_oob` (`-4`) |
| `all(is.finite(x))`, `!anyNA(x)` | `AllFinite`, `NoNa` | Fusionado en epílogo SIMD (`__bad` -> `-3`) |

### 4.2 Síntesis automática y deduplicada en `--pure-r` y `--cran`
- Todo `# @requires ...` y todo refinamiento `!finite` / `!na` / `Integer` / `Logical` / `Matrix` / `DataFrame` / `Function` se sintetiza automáticamente en `stopifnot(...)` al transpilar a R puro o a fallback CRAN, evitando cláusulas duplicadas.
- Cláusulas R arbitrarias que no tengan un átomo nativo (por ejemplo `all(abs(diff(sort(u))) == 1L)`) se conservan como `residual_requires_clauses` y se verifican en R antes de llamar a C.

---

## Capítulo 5. Kernels Científicos `# @native` (`#![no_std]` Rust SIMD + C99)

### 5.1 Patrón de una sola función (cero boilerplate)
Desde `xr v0.5.0`, **no necesitas dividir una función en `_kernel` + wrapper R** si `# @requires` expresa las precondiciones. El compilador genera el shim C, el kernel Rust `#![no_std]` con `AVX2+FMA` y el fallback vectorizado en R automáticamente:

```r
# @native
# @requires is.null(dim(x)), is.null(dim(mu)), is.null(dim(sigma)), is.null(dim(kappa))
# @requires length(mu) == 1L, length(sigma) == 1L, length(kappa) == 1L
# @requires sigma > 0.0, kappa > 0.0
asymmetric_suitability <- function(
  x: Numeric!finite,
  mu: Numeric!finite,
  sigma: Numeric!finite,
  kappa: Numeric!finite
): Numeric {
  m <- mu[1L]
  s_pos <- sigma[1L]
  s_neg <- s_pos * kappa[1L]
  out <- numeric(length(x))
  for (i in seq_along(x)) {
    s <- if (x[i] >= m) s_pos else s_neg
    z <- (x[i] - m) / s
    out[i] <- exp(-0.5 * z * z)
  }
  out
}
```
> **Regla de vectores vacíos:** si `numeric(0L)` o `integer(0L)` son entradas válidas (devolviendo `numeric(0L)` o `0.0`), **no** escribas `length(x) >= 1L` en `# @requires`. El kernel `# @native` procesa `out_len == 0` limpiamente mientras sigue validando los demás parámetros (como `sigma > 0.0` o la finitud de `lut`).

### 5.2 Modos de punto flotante (`# @fp`)
- **Por defecto (`Kahan-SIMD8`):** suma compensada TwoSum de 8 carriles independientes (`[0..8]`) en `AVX2+FMA`, inmune a cancelación catastrófica (p. ej. offsets `±1e12` en verosimilitudes).
- `# @fp fast` (`FastSimd16`): 16 acumuladores sin compensación TwoSum cuando el usuario pide máxima velocidad sin cancelación extrema.
- `# @fp strict`: reducción secuencial estricta de 1 solo acumulador en orden exacto de índice.

### 5.3 Gather 1-based acotado (`Integer!na`)
```r
# @native
# @requires is.null(dim(lut)), is.null(dim(cell_idx)), is.null(dim(scale))
# @requires length(lut) >= 1L, length(scale) == 1L, scale > 0.0
# @requires all(cell_idx >= 1L & cell_idx <= length(lut))
project_suitability_grid <- function(
  lut: Numeric!finite,
  cell_idx: Integer!na,
  scale: Numeric!finite
): Numeric {
  sc <- scale[1L]
  out <- numeric(length(cell_idx))
  for (i in seq_along(cell_idx)) {
    out[i] <- lut[cell_idx[i]] * sc
  }
  out
}
```

### 5.4 Matrices 2D zero-copy, reducciones de 2 pasadas y tuplas `(val, grad)`
`xr v0.5.0` permite escribir modelos científicos completos con matrices `Q: Matrix<Numeric!finite>` (`Q[i, j]` column-major), bucles secuenciales de 2 pasadas (como `logsumexp` estable) y retorno múltiple en stack `c(nll, g0, g1, g2)` (hasta 64 elementos) con compensación Kahan TwoSum automática en cada acumulador:

```r
# @native
# @requires is.null(dim(theta)), is.null(dim(y)), is.null(dim(weights))
# @requires length(theta) == 3L, nrow(Q) >= 1L, ncol(Q) >= 1L
# @requires length(y) == nrow(Q), length(weights) == ncol(Q)
# @requires all(y >= 0.0), all(weights > 0.0)
quadrature_niche_val_grad <- function(
  theta: Numeric!finite,
  Q: Matrix<Numeric!finite>,
  y: Numeric!finite,
  weights: Numeric!finite
): Numeric {
  beta0 <- theta[1L]
  beta1 <- theta[2L]
  beta2 <- theta[3L]
  nr <- nrow(Q)
  nc <- ncol(Q)
  nll <- 0.0
  g0 <- 0.0
  g1 <- 0.0
  g2 <- 0.0
  for (i in 1L:nr) {
    q1 <- Q[i, 1L]
    m_i <- log(weights[1L]) + beta0 + beta1 * q1 + beta2 * q1 * q1
    for (j in 1L:nc) {
      q <- Q[i, j]
      u <- log(weights[j]) + beta0 + beta1 * q + beta2 * q * q
      if (u > m_i) {
        m_i <- u
      }
    }
    s_exp <- 0.0
    s_wq <- 0.0
    s_wq2 <- 0.0
    for (j in 1L:nc) {
      q <- Q[i, j]
      q2 <- q * q
      u <- log(weights[j]) + beta0 + beta1 * q + beta2 * q2
      ej <- exp(u - m_i)
      s_exp <- s_exp + ej
      s_wq <- s_wq + ej * q
      s_wq2 <- s_wq2 + ej * q2
    }
    lam_i <- m_i + log(s_exp)
    r_i <- exp(lam_i) - y[i]
    nll <- nll + (exp(lam_i) - y[i] * lam_i)
    g0 <- g0 + r_i
    g1 <- g1 + r_i * (s_wq / s_exp)
    g2 <- g2 + r_i * (s_wq2 / s_exp)
  }
  c(nll, g0, g1, g2)
}
```
- **Intrínsecos `libm` disponibles en `# @native`:** `exp`, `expm1`, `log`, `log1p`, `lgamma`, `sqrt`, `abs`, `sin`, `cos`, `tanh`, `atan2`, `hypot`, `max`/`pmax` (2 args), `min`/`pmin` (2 args), `is.finite`, `is.na`, `is.nan`.
- **Qué prohíbe `XR0405` dentro de `# @native`:** `ifelse(...)` (usa `if (c) a else b`), múltiples buffers locales scratch (`tmp <- numeric(n); out <- numeric(n)`), lectura de arreglos locales, scatter aleatorio (`counts[idx[i]] <- ...`), `<<-`, `eval()`, `$`, `pkg::sym`, clausuras anidadas y `...`.

---

## Capítulo 6. Elisión Interprocedural `.xr_unchk_*` en Tuberías y Clausuras

Cuando una función externa ya demostró los invariantes de los datos (`!finite`, `all(y >= 0.0)`, `all(w > 0.0)`, longitudes) y llama a un kernel `# @native` —ya sea directamente en una tubería o **dentro de una clausura** pasada a un optimizador (`Nelder-Mead`, `L-BFGS`, `ucminf`)—, `xr` reescribe automáticamente la llamada interna a `.xr_unchk_<kernel>(...)`:

```r
# @requires is.numeric(x), !is.object(x), is.null(dim(x)), length(x) >= 1L
# @requires is.numeric(y), !is.object(y), is.null(dim(y)), length(y) == length(x), all(y >= 0.0)
# @requires is.numeric(w), !is.object(w), is.null(dim(w)), length(w) == length(x), all(w > 0.0)
# @requires is.numeric(init_par), !is.object(init_par), is.null(dim(init_par)), length(init_par) == 3L
fit_asymmetric_niche <- function(
  x: Numeric!finite,
  y: Numeric!finite,
  w: Numeric!finite,
  init_par: Numeric!finite = c(0.0, 0.0, 0.0),
  maxit: Numeric!finite = 500L,
  tol: Numeric!finite = 1e-7
): List {
  nelder_mead_minimize(
    function(th) asymmetric_niche_nll(th, x, y, w),
    init_par,
    maxit = maxit,
    ftol = tol,
    xtol = tol
  )
}
```
- **Seguridad garantizada:** `closure_elision.rs` invalida los hechos si cualquier variable capturada es mutada (`x[i] <- ...` o `x <- ...` dentro de la clausura). Para parámetros pequeños de longitud constante (`theta` con `length(theta) == 3L`), el shim C conserva la validación $O(1)$ incluso en `_unchk`, eliminando únicamente los recorridos $O(N)$ / $O(N \cdot K)$ sobre `x`, `y`, `w` o `Q` en cada evaluación del optimizador.

---

## Capítulo 7. Puente Bidireccional con R Clásico y Paquetes CRAN (`--cran`, `--pure-r`)

1. **Adopción gradual en R clásico (`D2-B`):** cualquier archivo `.R` existente en un paquete puede incorporar comentarios `# @native`, `# @requires ...` y `# @ensures ...` sin cambiar la extensión ni romper herramientas R estándar.
2. **Donación cero-residuo (`--pure-r`):**
   ```bash
   xr transpile --pure-r solution.xr --out solution.R
   xr build --pure-r mi_paquete --out mi_paquete_pure_r
   ```
   Produce R estándar limpio que pasa `codetools::checkUsage` con 0 advertencias.
3. **Empaquetado CRAN (`--cran`):**
   ```bash
   xr build --cran mi_paquete --out mi_paquete_cran
   R CMD build mi_paquete_cran
   R CMD check --as-cran mi_paquete_0.1.0.tar.gz
   ```
   Incluye `Makevars` y `Makevars.win` con detección automática de `rustc` y fallback ISO C99.
4. **Stubs `S2_AUTO_GATED` (`inst/stubs/<pkg>.d.xr`):** `xr_verify_s2_stubs` verifica paridad SHA-256 entre los contratos públicos de `R/` y el archivo `.d.xr` distribuido en `inst/stubs/`.

---

## Capítulo 8. Gestor de Paquetes `XRAN` y Almacén `CAS`

```bash
xr init mi_proyecto
xr add ucminfrust.xr
xr lock                  # Genera xr.lock canónico con SHA-256 y firmas Ed25519
xr sync --compile-r-lib  # Materializa .xr/library/ desde CAS 0444
```
- `xr stubgen --top50 --out-dir stubs/cran50`: genera stubs `.d.xr` desde paquetes CRAN instalados (`0% libR` en el compilador).
- `xr port src_pkg --out ported_pkg`: porta paquetes R existentes a estructura `xr`.

---

## Capítulo 9. Flujo Agéntico de 1 Comando, MCP, Diagnósticos y Benchmarks

### 9.1 Flujo recomendado de 1 comando (`< 5` turnos)
```bash
xr check --fix --explain --test-contracts --deny-warnings solution.xr && bash smoke_test.sh
```
- `--test-contracts` transpila y ejecuta automáticamente en `Rscript` sondas de frontera (`NA`, `Inf`, `TRUE` para `Numeric`, `double` fraccionario para `Integer`, vector plano para `Matrix`, reciclaje de longitudes múltiples `4` vs `2`, columnas faltantes en `DataFrame` y violación de cotas escalares/elementales) reportando cualquier `ContractHole`.

### 9.2 Las 12 herramientas de `xr mcp`
- **Básicas:** `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`, `xr_check_package`, `xr_materialize_library`.
- **Compuestas (v0.4.1+ / v0.5.0):**
  - `xr_verify_and_autofix` (acepta `"test_contracts": true`)
  - `xr_run_verified`
  - `xr_donate_pure_r`
  - `xr_verify_s2_stubs`

### 9.3 Códigos de diagnóstico principales
| Rango | Significado |
| :--- | :--- |
| `XR0101`–`XR0105` | Errores de tipo, incompatibilidad de refinamiento (`!na` / `!finite`), suma IEEE-754 |
| `XR0201`–`XR0204` | Esquema `DataFrame<{...}>`, `Formula`, columnas faltantes |
| `XR0301` | Símbolo no encontrado en ámbito léxico ni en `globalVariables()` / manifiesto base |
| `XR0405`, `XR0409`, `XR0411`–`XR0412` | Layout `# @native`, lint de `;` / estilo, tags Roxygen y truthiness `stopifnot` |
| `XR0501`–`XR0502` | Contratos de paquete / errores en `--cran` o `--pure-r` |
| `XR0701`–`XR0703` | Violaciones de `DataFrame` / esquema con fix automático |

### 9.4 Evidencia empírica (`XR-AgentBench v0.5.0`)
Ver [`docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md`](benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md):
- **`T01`–`T08`:** caída de `16.5` (`v0.4.1`) a **`4.5` turnos** medianos (`31.50 s` TTVS, `4.30x` más rápido) y hasta **`146x`** de speedup en kernels `Kahan-SIMD8`.
- **`T09` (Nelder-Mead MLE `N = 50,000`):** **`2.824x` (`pro`)** y **`6.306x` (`flash`)** gracias a la elisión de clausura `.xr_unchk_*`.
- **`T10` (Cuadratura 2D `Matrix` + `(val, grad)` + L-BFGS):** **`1.55x`–`2.467x`** en `(val, grad)` (`800k`) y **`1.762x` (`pro`)** en MLE L-BFGS (`320k`), completando en `164.89 s` mientras `pro_base_r` excedió el límite de `300 s`.
