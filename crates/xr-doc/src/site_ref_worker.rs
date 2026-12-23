//! Localized Reference page for `xr-worker` IPC isolation and `libR` C traps (`en`, `es`, `pt`).

use crate::i18n::Locale;

pub fn build_worker_traps_ref_page(locale: Locale) -> (&'static str, &'static str, String) {
    let (title, md) = match locale {
        Locale::En => (
            "xr-worker IPC & libR Traps",
            r#"# `xr-worker` IPC Isolation & `libR` C Traps

`xr` maintains `0% libR` linkage (`ADR-003`) and delegates all real R evaluation (`xr run`, `xr repl`, `xr doc render`, `--test-contracts`) over hex-framed stdio IPC to an isolated `Rscript --vanilla` child process (`crates/xr-worker/src/session.rs`).

## Isolated `libR` Traps

| Trap / Hazard | Why In-Process `libR` Fails | How `xr` Isolates It |
| :--- | :--- | :--- |
| **`longjmp` (`Rf_error`, `stop`, OOM)** | Non-local C `longjmp` across Rust frames skips `Drop` destructors and causes UB | `xr-worker` traps inside R (`tryCatch` + `withCallingHandlers` + `srcref`) and emits `XR_ERR`; `# @native` kernels return `i32` (`-5`) so C99 calls `Rf_error` only after Rust returns |
| **`SIGSEGV` / `SIGBUS` / `SIGABRT`** | Segfaults in third-party C/C++/Fortran `.so` libraries crash the host IDE/CLI | Terminates only the child `Rscript`; `roundtrip_eval` detects `EOF` and respawns a clean worker (`worker_generation + 1`) with `Command::env_clear()` |
| **`SIGINT` in tight loops** | Waiting on a session `Mutex` blocks cancellation | `WorkerControlHandle` sends `SIGINT` lock-free via `AtomicU32` PID; R's `interrupt` handler returns `XR_ERR` keeping `.GlobalEnv` intact |
| **`PROMSXP` lazy promises & active bindings** | Naive C inspection forces `delayedAssign` / `makeActiveBinding` side effects | `INSPECT` and `SLICE` check `bindingIsActive` and `env_binding_are_lazy` / `.xr_safe_env$evaluated` before reading values |

## Hex-Framed Wire Protocol (`stdin` / `stdout`)

- `EVAL\t<id>\t<hex_r_code>` -> `XR_OK\t<id>\t<hex_stdout>\t<hex_svg_or_pdf>`
- `INSPECT\t<id>\t` -> `XR_OK\t<id>\t<hex_bindings>` (`PROMSXP`-safe)
- `SLICE\t<id>\t<hex_spec>` -> `XR_OK\t<id>\t<hex_rows>` (`<= 500` rows/page)
- `PROVENANCE\t<id>\t` -> `XR_OK\t<id>\t<hex_rver_pkgs_rng>`
- `QUIT\t0\t` -> clean worker shutdown
"#,
        ),
        Locale::Es => (
            "IPC xr-worker y Trampas libR",
            r#"# Aislamiento IPC en `xr-worker` y Trampas C de `libR`

`xr` mantiene `0% libR` enlazado (`ADR-003`) y delega toda evaluación R real (`xr run`, `xr repl`, `xr doc render`, `--test-contracts`) por IPC stdio en tramas hexadecimales a un subproceso aislado `Rscript --vanilla` (`crates/xr-worker/src/session.rs`).

## Trampas de `libR` Aisladas

| Trampa / Riesgo | Por qué falla `libR` en-proceso | Cómo lo aísla `xr` |
| :--- | :--- | :--- |
| **`longjmp` (`Rf_error`, `stop`, OOM)** | `longjmp` no local sobre frames Rust omite `Drop` y produce UB inmediato | `xr-worker` atrapa en R (`tryCatch` + `withCallingHandlers` + `srcref`) y emite `XR_ERR`; kernels `# @native` retornan `i32` (`-5`) para que C99 llame `Rf_error` tras salir de Rust |
| **`SIGSEGV` / `SIGBUS` / `SIGABRT`** | Un *segfault* en `.so` de C/C++/Fortran tumba el IDE/CLI huésped | Solo muere el hijo `Rscript`; `roundtrip_eval` detecta `EOF` y relanza worker limpio (`worker_generation + 1`) con `Command::env_clear()` |
| **`SIGINT` en bucles densos** | Esperar un `Mutex` de sesión bloquea la cancelación | `WorkerControlHandle` envía `SIGINT` *lock-free* vía `AtomicU32` PID; el handler `interrupt` de R devuelve `XR_ERR` preservando `.GlobalEnv` |
| **Promesas `PROMSXP` y bindings activos** | Inspeccionar desde C dispara efectos secundarios de `delayedAssign` / `makeActiveBinding` | `INSPECT` y `SLICE` verifican `bindingIsActive` y `env_binding_are_lazy` / `.xr_safe_env$evaluated` sin forzar *thunks* |

## Protocolo Wire Hexadecimal (`stdin` / `stdout`)

- `EVAL\t<id>\t<hex_r_code>` -> `XR_OK\t<id>\t<hex_stdout>\t<hex_svg_or_pdf>`
- `INSPECT\t<id>\t` -> `XR_OK\t<id>\t<hex_bindings>` (seguro ante `PROMSXP`)
- `SLICE\t<id>\t<hex_spec>` -> `XR_OK\t<id>\t<hex_rows>` (`<= 500` filas/página)
- `PROVENANCE\t<id>\t` -> `XR_OK\t<id>\t<hex_rver_pkgs_rng>`
- `QUIT\t0\t` -> apagado limpio del worker
"#,
        ),
        Locale::Pt => (
            "IPC xr-worker e Armadilhas libR",
            r#"# Isolamento IPC no `xr-worker` e Armadilhas C da `libR`

`xr` mantém `0% libR` linkado (`ADR-003`) e delega toda execução R real (`xr run`, `xr repl`, `xr doc render`, `--test-contracts`) por IPC stdio em quadros hexadecimais a um subprocesso isolado `Rscript --vanilla` (`crates/xr-worker/src/session.rs`).

## Armadilhas da `libR` Isoladas

| Armadilha / Risco | Por que `libR` em-processo falha | Como o `xr` isola |
| :--- | :--- | :--- |
| **`longjmp` (`Rf_error`, `stop`, OOM)** | `longjmp` não local sobre frames Rust ignora `Drop` e causa UB imediato | `xr-worker` captura no R (`tryCatch` + `withCallingHandlers` + `srcref`) e emite `XR_ERR`; kernels `# @native` retornam `i32` (`-5`) para o C99 chamar `Rf_error` após sair do Rust |
| **`SIGSEGV` / `SIGBUS` / `SIGABRT`** | Um *segfault* em `.so` de C/C++/Fortran derruba o IDE/CLI hospedeiro | Apenas o filho `Rscript` morre; `roundtrip_eval` detecta `EOF` e reinicia worker limpo (`worker_generation + 1`) com `Command::env_clear()` |
| **`SIGINT` em laços densos** | Aguardar um `Mutex` de sessão bloqueia o cancelamento | `WorkerControlHandle` envia `SIGINT` *lock-free* via `AtomicU32` PID; o handler `interrupt` do R devolve `XR_ERR` preservando `.GlobalEnv` |
| **Promessas `PROMSXP` e bindings ativos** | Inspecionar via C dispara efeitos colaterais de `delayedAssign` / `makeActiveBinding` | `INSPECT` e `SLICE` verificam `bindingIsActive` e `env_binding_are_lazy` / `.xr_safe_env$evaluated` sem forçar *thunks* |

## Protocolo Wire Hexadecimal (`stdin` / `stdout`)

- `EVAL\t<id>\t<hex_r_code>` -> `XR_OK\t<id>\t<hex_stdout>\t<hex_svg_or_pdf>`
- `INSPECT\t<id>\t` -> `XR_OK\t<id>\t<hex_bindings>` (seguro contra `PROMSXP`)
- `SLICE\t<id>\t<hex_spec>` -> `XR_OK\t<id>\t<hex_rows>` (`<= 500` linhas/página)
- `PROVENANCE\t<id>\t` -> `XR_OK\t<id>\t<hex_rver_pkgs_rng>`
- `QUIT\t0\t` -> encerramento limpo do worker
"#,
        ),
    };
    ("worker-ipc-traps", title, md.to_string())
}
