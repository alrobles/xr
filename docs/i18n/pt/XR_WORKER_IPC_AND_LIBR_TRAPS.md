# Isolamento IPC no `xr-worker` e Armadilhas C da `libR` (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)

**Autor:** Angel Luis Robles Fernandez  
**Fronteira Clean-Room (`ADR-003`):** `0% libR` em `xr`, `xr-mcp`, `xr-lsp` e `xr-doc` · Processo filho `Rscript --vanilla` isolado em `crates/xr-worker/src/session.rs`

---

## 1. Por que `xr` Nunca Linka `libR` Em-Processo

Linkar a `libR` diretamente no processo do compilador/LSP/MCP em Rust cria dois riscos inaceitáveis:
1. **Fronteira legal (`ADR-003`):** `libR` possui licença GPL-2+, enquanto `xr` é licenciado sob MIT.
2. **Fronteira ABI e segurança de memória:** `libR` é um runtime C single-thread baseado em `setjmp`/`longjmp` não locais, manipuladores globais de sinais e promessas preguiçosas `PROMSXP` que violam as invariantes de `Drop` e *aliasing* do Rust.

`xr` impõe `0% libR` em tempo de linkagem (`cargo deny check bans`) e delega toda execução R real (`xr run`, `xr repl`, `xr doc render`, `--test-contracts`) via IPC stdio para `xr-worker`, que inicia um processo filho `Rscript --vanilla` com `Command::env_clear()` (permitindo apenas variáveis seguras via `allowed_worker_env_keys()`).

---

## 2. Armadilha 1 — `setjmp` / `longjmp` em C (`Rf_error`) vs Stack Unwinding em Rust

Em C, `Rf_error()`, `stop()`, erros de memória em `R_alloc` e interrupções desenrolam a pilha C por meio de um **`longjmp`** não local até o buffer `RCNTXT` do R (`R_ToplevelContext`). Saltar sobre frames Rust com `longjmp` ignora todos os destrutores `Drop`, deixa `Mutex` bloqueados ou corrompidos e causa **Comportamento Indefinido (UB)** imediato.

`xr` elimina `longjmp` sobre Rust em **ambas** as fronteiras:

1. **Fronteira IPC da toolchain (`xr-worker`):**
   - `WORKER_BOOTSTRAP_R` avalia cada expressão dentro da própria pilha C do R usando `tryCatch(..., interrupt = ..., error = ...)` combinado com `withCallingHandlers(..., error = ...)` para capturar `srcref` de `sys.calls()` (`arquivo:linha:coluna`).
   - `longjmp` nunca cruza para o Rust: `xr-worker` captura a condição dentro do R e grava um quadro hexadecimal `XR_ERR\t<req_id>\t<payload_hex>` no `stdout`.
2. **Fronteira `# @native` compilada para CRAN (`xr_native_shim.c` + `xr_native_kernels.rs`):**
   - Os kernels `#![no_std]` em Rust SIMD (`Kahan-SIMD8` / `FastSimd16`) **nunca** chamam a `libR` (`Rf_error`, `Rf_allocVector`, etc.).
   - Em vez disso, o Rust retorna um código inteiro `i32` (`0` = OK, `-5` = falha de contrato/domínio) ao shim C99 externo (`src/xr_native_shim.c`).
   - Somente **depois** que o Rust retorna de forma limpa, o shim C executa `UNPROTECT(...)` e `Rf_error(...)`.

---

## 3. Armadilha 2 — `SIGSEGV` / `SIGBUS` / `SIGABRT` e Recuperação por `worker_generation`

Pacotes R com código nativo compilado (`.so` / `.dll` em C, C++ ou Fortran) podem desreferenciar ponteiros `NULL` ou estourar buffers. Se a `libR` rodasse no mesmo processo, um único *segfault* derrubaria o LSP do editor, o servidor MCP ou `xr site`.

Com `xr-worker` fora de processo:
- Um `SIGSEGV` encerra **apenas** o processo filho `Rscript --vanilla`.
- `roundtrip_eval` detecta `EOF` no pipe `stdout` (`n == 0`) e retorna um erro limpo em Rust: `xr-worker (gen N) exited unexpectedly`.
- O processo pai `xr` / `xr-mcp` / `xr-lsp` permanece ativo e reinicia um novo worker incrementando `worker_generation` (`gen N -> gen N + 1`) com `Command::env_clear()`.

---

## 4. Armadilha 3 — `SIGINT` em Laços Numéricos (`WorkerControlHandle`)

Interromper um laço numérico travado em R não pode aguardar a liberação de um `Mutex<RWorkerSession>`:
- `WorkerControlHandle` (`crates/xr-worker/src/session.rs`) mantém `active_pid: Arc<AtomicU32>` e `in_eval: Arc<AtomicBool>` sem bloqueios (*lock-free*).
- Um manipulador assíncrono HTTP/LSP/CLI envia `SIGINT` diretamente ao PID do worker via `WorkerControlHandle::send_sigint()`.
- Dentro do `Rscript`, `tryCatch(..., interrupt = function(c) ...)` captura o sinal de forma limpa, ressincroniza `.xr_safe_env$evaluated` preservando `.GlobalEnv` e retorna `XR_ERR` sem derrubar a sessão.

---

## 5. Armadilha 4 — Promessas Preguiçosas `PROMSXP` e Bindings Ativos

Em R, símbolos criados com `delayedAssign()` (`PROMSXP`) ou `makeActiveBinding()` executam efeitos colaterais arbitrários — ou recursão infinita — se inspecionados ingenuamente.

`xr-worker` protege os comandos `INSPECT` e `SLICE` antes de tocar qualquer símbolo:
1. `base::bindingIsActive(nm, .GlobalEnv)` detecta bindings ativos e reporta `active_binding` sem executar o *thunk*.
2. `rlang::env_binding_are_lazy(.GlobalEnv, nm)` (ou o fallback `.xr_safe_env$evaluated` quando `rlang` não está presente) detecta promessas `PROMSXP` não avaliadas e reporta `unevaluated_promise` / `unverified_lazy` sem forçá-las.
3. `SLICE` recusa forçar promessas ou bindings ativos (`stop("refusing to force ...")`) e pagina data frames em blocos de `<= 500` linhas.

---

## 6. Protocolo Wire IPC e Dispositivo Gráfico SVG Preguiçoso

`xr` e `xr-worker` trocam linhas separadas por tabulação com payload **codificado em hexadecimal** (`stdin` / `stdout`), evitando corrupção por quebras de linha ou UTF-8:

| Comando | Payload (hex) | Resposta (`XR_OK` / `XR_ERR`) |
| :--- | :--- | :--- |
| `EVAL` | Código R transpilado | `XR_OK\t<id>\t<stdout_hex>\t<svg_ou_pdf_hex>` |
| `INSPECT` | *(vazio)* | `XR_OK\t<id>\t<nome\|tipo\|forced\|typeof_hex>` |
| `SLICE` | `<binding>\t<offset>\t<limit>\t<shm>` | `XR_OK\t<id>\t<SLICE/COL/ROW_hex>` |
| `PROVENANCE` | *(vazio)* | `XR_OK\t<id>\t<RVER/PKG/RNG_hex>` |
| `QUIT` | *(vazio)* | Encerramento limpo do subprocesso |

Para gráficos, `WORKER_BOOTSTRAP_R` instala um **dispositivo gráfico preguiçoso**: código sem gráficos abre `0` dispositivos (`devs=0`), enquanto `plot()` abre `svglite`/`svg` (ou `pdf` sem compressão convertido em Rust puro por `pdf_svg::pdf_uncompressed_to_svg`) e retorna `<svg>` vetorial puro para `xr run --plot-out` e `xr doc render`.
