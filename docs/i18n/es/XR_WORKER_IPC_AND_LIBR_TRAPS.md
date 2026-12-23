# Aislamiento IPC en `xr-worker` y Trampas C de `libR` (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)

**Autor:** Angel Luis Robles Fernandez  
**Frontera Clean-Room (`ADR-003`):** `0% libR` en `xr`, `xr-mcp`, `xr-lsp` y `xr-doc` · Proceso hijo `Rscript --vanilla` aislado en `crates/xr-worker/src/session.rs`

---

## 1. Por qué `xr` Nunca Enlaza `libR` En-Proceso

Enlazar `libR` directamente dentro del compilador/LSP/MCP en Rust introduce dos riesgos inaceptables:
1. **Frontera legal (`ADR-003`):** `libR` tiene licencia GPL-2+, mientras que `xr` es MIT.
2. **Frontera ABI y seguridad de memoria:** `libR` es un runtime C monotarea basado en `setjmp`/`longjmp` no locales, manejadores globales de señales y promesas perezosas `PROMSXP` que rompen las invariantes de `Drop` y *aliasing* de Rust.

`xr` impone `0% libR` en tiempo de enlazado (`cargo deny check bans`) y delega cualquier ejecución R real (`xr run`, `xr repl`, `xr doc render`, `--test-contracts`) por IPC stdio a `xr-worker`, que lanza un subproceso `Rscript --vanilla` con `Command::env_clear()` (filtrando solo variables seguras vía `allowed_worker_env_keys()`).

---

## 2. Trampa 1 — `setjmp` / `longjmp` en C (`Rf_error`) vs Stack Unwinding en Rust

En C, `Rf_error()`, `stop()`, errores de memoria en `R_alloc` e interrupciones desenrollan la pila C mediante un **`longjmp`** no local hacia el buffer `RCNTXT` de R (`R_ToplevelContext`). Saltar por encima de frames de Rust con `longjmp` omite los destructores `Drop`, deja `Mutex` bloqueados o envenenados y produce **Comportamiento Indefinido (UB)** inmediato.

`xr` elimina `longjmp` sobre Rust en **ambas** fronteras:

1. **Frontera IPC del toolchain (`xr-worker`):**
   - `WORKER_BOOTSTRAP_R` evalúa cada expresión dentro de la propia pila C de R usando `tryCatch(..., interrupt = ..., error = ...)` junto con `withCallingHandlers(..., error = ...)` para capturar `srcref` de `sys.calls()` (`archivo:línea:columna`).
   - `longjmp` nunca cruza hacia Rust: `xr-worker` captura la condición dentro de R y emite una trama hexadecimal `XR_ERR\t<req_id>\t<payload_hex>` por `stdout`.
2. **Frontera `# @native` compilada para CRAN (`xr_native_shim.c` + `xr_native_kernels.rs`):**
   - Los kernels `#![no_std]` en Rust SIMD (`Kahan-SIMD8` / `FastSimd16`) **jamás** llaman a `libR` (`Rf_error`, `Rf_allocVector`, etc.).
   - En su lugar, Rust devuelve un código entero `i32` (`0` = OK, `-5` = fallo de contrato/dominio) al shim C99 externo (`src/xr_native_shim.c`).
   - Solo **después** de que Rust ha retornado limpiamente, el shim C ejecuta `UNPROTECT(...)` y `Rf_error(...)`.

---

## 3. Trampa 2 — `SIGSEGV` / `SIGBUS` / `SIGABRT` y Recuperación por `worker_generation`

Paquetes R con código compilado (`.so` / `.dll` en C, C++ o Fortran) pueden desreferenciar punteros `NULL` o desbordar buffers. Si `libR` viviera en el mismo proceso, un *segfault* en un paquete de terceros tumbaría el LSP del editor, el servidor MCP o `xr site`.

Con `xr-worker` fuera de proceso:
- Un `SIGSEGV` mata **únicamente** al hijo `Rscript --vanilla`.
- `roundtrip_eval` detecta `EOF` en `stdout` (`n == 0`) y devuelve un error controlado en Rust: `xr-worker (gen N) exited unexpectedly`.
- El proceso padre `xr` / `xr-mcp` / `xr-lsp` permanece intacto y relanza un worker limpio incrementando `worker_generation` (`gen N -> gen N + 1`) con `Command::env_clear()`.

---

## 4. Trampa 3 — `SIGINT` en Bucles Numéricos (`WorkerControlHandle`)

Interrumpir un bucle numérico infinito en R no puede esperar a que se libere un `Mutex<RWorkerSession>`:
- `WorkerControlHandle` (`crates/xr-worker/src/session.rs`) mantiene `active_pid: Arc<AtomicU32>` e `in_eval: Arc<AtomicBool>` *lock-free*.
- Un manejador asíncrono HTTP/LSP/CLI envía `SIGINT` directo al PID del worker mediante `WorkerControlHandle::send_sigint()`.
- Dentro de `Rscript`, el bloque `tryCatch(..., interrupt = function(c) ...)` atrapa la señal limpiamente, resincroniza `.xr_safe_env$evaluated` preservando `.GlobalEnv` y devuelve `XR_ERR` sin cerrar la sesión.

---

## 5. Trampa 4 — Promesas Perezosas `PROMSXP` y Bindings Activos

En R, los símbolos creados con `delayedAssign()` (`PROMSXP`) o `makeActiveBinding()` disparan efectos secundarios o recursión infinita si un inspector los evalúa ingenuamente.

`xr-worker` protege tanto `INSPECT` como `SLICE` antes de tocar cualquier símbolo:
1. `base::bindingIsActive(nm, .GlobalEnv)` detecta bindings activos y reporta `active_binding` sin invocar el *thunk*.
2. `rlang::env_binding_are_lazy(.GlobalEnv, nm)` (o el respaldo `.xr_safe_env$evaluated` si falta `rlang`) detecta promesas `PROMSXP` no evaluadas y reporta `unevaluated_promise` / `unverified_lazy` sin forzarlas.
3. `SLICE` rechaza forzar promesas o bindings activos (`stop("refusing to force ...")`) y pagina data frames en bloques de `<= 500` filas.

---

## 6. Protocolo Wire IPC y Dispositivo Gráfico SVG Perezoso

`xr` y `xr-worker` intercambian líneas delimitadas por tabulador con payload **codificado en hexadecimal** (`stdin` / `stdout`), evitando corrupción por saltos de línea o UTF-8:

| Comando | Payload (hex) | Respuesta (`XR_OK` / `XR_ERR`) |
| :--- | :--- | :--- |
| `EVAL` | Código R transpilado | `XR_OK\t<id>\t<stdout_hex>\t<svg_o_pdf_hex>` |
| `INSPECT` | *(vacío)* | `XR_OK\t<id>\t<nombre\|tipo\|forced\|typeof_hex>` |
| `SLICE` | `<binding>\t<offset>\t<limit>\t<shm>` | `XR_OK\t<id>\t<SLICE/COL/ROW_hex>` |
| `PROVENANCE` | *(vacío)* | `XR_OK\t<id>\t<RVER/PKG/RNG_hex>` |
| `QUIT` | *(vacío)* | Apagado limpio del subproceso |

Para gráficas, `WORKER_BOOTSTRAP_R` instala un **dispositivo gráfico perezoso**: el código sin gráficas abre `0` dispositivos (`devs=0`), mientras que `plot()` abre `svglite`/`svg` (o `pdf` sin compresión convertido en Rust puro por `pdf_svg::pdf_uncompressed_to_svg`) y devuelve `<svg>` vectorial puro hacia `xr run --plot-out` y `xr doc render`.
