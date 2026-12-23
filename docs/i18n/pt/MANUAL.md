# Manual Completo de Programação em Extended R (`xr v0.6.1`)

**Autor:** Angel Luis Robles Fernandez

Este manual documenta de ponta a ponta a linguagem **`xr` (Extended R)**, seu compilador estático `clean-room` (`0% libR` na CLI), seu sistema de tipos graduais, o design por contratos, os kernels numéricos `# @native` em `#![no_std]` Rust SIMD (`Kahan-SIMD8`), a elisão interprocedural `.xr_unchk_*` em closures de otimizadores, a ponte bidirecional com R clássico / CRAN e o fluxo agêntico com `xr mcp` e `--test-contracts`.

---

## Capítulo 1. Instalação, Arquitetura Clean-Room (`ADR-003`) e CLI Unificado

### 1.1 Princípio de design (`ADR-003`)
- O binário principal `xr` é escrito integralmente em Rust sob licença MIT (sem vincular `libR` GPL-2+).
- Quando é necessário executar código R real (`xr run`, `xr repl`, `--test-contracts`), o `xr` delega via IPC para um processo separado (`xr-worker`) que isola a `libR` e as armadilhas `longjmp` / `SIGSEGV`.

#### 1.1.1 Por que IPC fora de processo? Isolando armadilhas `libR` (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)
Linkar a `libR` diretamente em um processo Rust viola tanto `ADR-003` (MIT vs GPL-2+) quanto as invariantes de pilha e memória do Rust. O `xr-worker` isola quatro armadilhas do runtime C em um subprocesso higienizado `Rscript --vanilla` (`Command::env_clear()`), comunicando-se via IPC stdio em quadros hexadecimais (`EVAL`, `INSPECT`, `SLICE`, `PROVENANCE`, `QUIT` -> `XR_OK` / `XR_ERR`):

| Armadilha / Risco | Por que a `libR` em-processo falha | Como o `xr` isola |
| :--- | :--- | :--- |
| **`longjmp` (`Rf_error`, `stop`, OOM)** | Um `longjmp` em C sobre frames Rust ignora destrutores `Drop` e causa Comportamento Indefinido (UB) | `xr-worker` captura erros dentro do R (`tryCatch` + `withCallingHandlers` + `srcref`) e emite `XR_ERR`; kernels `# @native` retornam `i32` (`-5`) para o C99 chamar `Rf_error` só após sair do Rust |
| **`SIGSEGV` / `SIGBUS` / `SIGABRT`** | Um *segfault* em `.so` de C/C++/Fortran derruba o CLI, LSP ou servidor MCP hospedeiro | Apenas o filho `Rscript` termina; `roundtrip_eval` detecta `EOF` e reinicia um worker limpo (`worker_generation + 1`) |
| **`SIGINT` em laços densos** | Aguardar um `Mutex` de sessão bloqueia o cancelamento de computação numérica | `WorkerControlHandle` envia `SIGINT` *lock-free* via `AtomicU32` PID; o handler `interrupt` do R emite `XR_ERR` preservando `.GlobalEnv` |
| **Promessas `PROMSXP` e bindings ativos** | Inspecionar via C dispara efeitos colaterais de `delayedAssign` / `makeActiveBinding` | `INSPECT` e `SLICE` verificam `bindingIsActive` e `env_binding_are_lazy` / `.xr_safe_env$evaluated` antes de ler valores |

Veja o artigo técnico completo em [XR_WORKER_IPC_AND_LIBR_TRAPS.md](XR_WORKER_IPC_AND_LIBR_TRAPS.md).
- Os arquivos-fonte `.xr` podem ser compilados para:
  1. **Pacote CRAN nativo (`xr build --cran`)**: gera wrappers `.R`, um shim C (`src/xr_native_shim.c`) e kernels `#![no_std]` Rust (`src/rust/xr_native_kernels.rs`) com detecção `cpuid` em tempo de execução (`AVX2+FMA` -> `SSE2`/`NEON` -> fallback ISO C99), pronto para `R CMD check --as-cran` com `0 NOTEs`.
  2. **R padrão zero-resíduo (`xr transpile --pure-r` / `xr build --pure-r`)**: remove todas as anotações de tipo, transforma `# @requires` em `stopifnot(...)` deduplicados e reescreve `.xr_unchk_<fn>` para o nome original `<fn>` (`codetools::checkUsage == 0`).

### 1.2 Instalação (Unix e PowerShell do Windows)

#### 1.2.1 Opção A — Binários Pré-compilados (Sem Rust / `cargo`)
Baixe o arquivo para a sua plataforma (`x86_64` Linux, Apple Silicon macOS ou `x86_64` Windows) em `https://github.com/alrobles/xr/releases/latest`:

- **Linux (`x86_64`) / macOS (`aarch64`):**
  ```bash
  tar -xzf xr-v*-*.tar.gz
  mkdir -p ~/.local/bin
  install -m 0755 xr-v*/bin/xr xr-v*/bin/xr-worker ~/.local/bin/
  xr --version
  ```
- **Windows (`PowerShell`, sem privilégios de administrador):**
  ```powershell
  Expand-Archive -Path .\xr-v*-x86_64-pc-windows-msvc.zip -DestinationPath "$env:TEMP\xr_dist" -Force
  $xrBin = "$env:USERPROFILE\.xr\bin"
  New-Item -ItemType Directory -Force -Path $xrBin | Out-Null
  Copy-Item "$env:TEMP\xr_dist\xr-v*\bin\xr.exe", "$env:TEMP\xr_dist\xr-v*\bin\xr-worker.exe" $xrBin -Force
  $env:PATH = "$xrBin;$env:PATH"
  [Environment]::SetEnvironmentVariable("PATH", "$xrBin;" + [Environment]::GetEnvironmentVariable("PATH", "User"), "User")
  xr --version
  ```

#### 1.2.2 Opção B — Instalar Rust e `cargo` (`rustup`, `rustc >= 1.89`) e Compilar do Código-Fonte

- **Unix (Linux e macOS `bash` / `zsh`):**
  1. Garanta que um compilador C e `git` estejam instalados (`sudo apt install -y build-essential curl git` no Debian/Ubuntu, ou `xcode-select --install` no macOS).
  2. Instale o `rustup` (inclui `rustc` e `cargo`):
     ```bash
     curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
     source "$HOME/.cargo/env"
     rustc --version && cargo --version
     ```
  3. Clone e compile `xr` + `xr-worker`:
     ```bash
     git clone https://github.com/alrobles/xr.git && cd xr
     cargo build --release --locked -p xr-cli -p xr-worker
     mkdir -p ~/.local/bin
     cp target/release/xr target/release/xr-worker ~/.local/bin/
     xr --version
     ```

- **Windows (`PowerShell`):**
  1. Instale o `rustup` (`rustc` + `cargo`) via `winget` (ou pelo instalador oficial `rustup-init.exe`):
     ```powershell
     winget install --id Rustlang.Rustup -e --source winget
     # Alternativa caso winget não esteja disponível:
     # Invoke-WebRequest -Uri https://win.rustup.rs/x86_64 -OutFile "$env:TEMP\rustup-init.exe"
     # & "$env:TEMP\rustup-init.exe" -y
     $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
     rustc --version; cargo --version
     ```
  2. *(Opcional, para compilar staticlibs `# @native` CRAN com Rtools no Windows):*
     ```powershell
     rustup target add x86_64-pc-windows-gnu
     ```
  3. Clone e compile `xr` + `xr-worker`:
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

### 1.3 Referência de subcomandos CLI
| Comando | Propósito |
| :--- | :--- |
| `xr check --fix --explain --test-contracts --deny-warnings archivo.xr` | Aplica correções automáticas, formata CST, verifica tipos/contratos e executa fuzzing de fronteira (também suporta `.xrmd`, `.Rmd`, `.qmd`) |
| `xr doc rd [pkg_dir]` / `xr doc render archivo.xrmd` | Gera `man/*.Rd` para CRAN ou renderiza Markdown executável com gráficos SVG vetoriais |
| `xr site build [dir] --out site` | Constrói o site estático estilo `pkgdown` (`xr` ↔ `Pure R`, KaTeX, `search.json`, `llms.txt`) |
| `xr site init-pages [dir] --enable` | Gera `.github/workflows/pages.yml` e ativa o GitHub Pages (`workflow` mode) |
| `xr site deploy [dir] --branch gh-pages` | Constrói e publica o site em uma branch órfã `gh-pages` via `git worktree` temporário |
| `xr check archivo.xr --format agent-json` | Emite diagnósticos estruturados `xr.diagnostic.v1` + telemetria SIMD/elisão |
| `xr fmt archivo.xr` / `xr lint archivo.xr --fix` | Formatação lossless CST e regras estáticas de estilo/segurança |
| `xr run --daemon script.xr` | Verifica estaticamente e executa no daemon quente `xr-worker` |
| `xr transpile --pure-r archivo.xr` | Doa `.xr` para R padrão sem dependências nem resíduos |
| `xr build --cran pkg/` / `xr build --pure-r pkg/` | Constrói pacote R instalável para CRAN ou doação pure-R |
| `xr explain XR0105` | Explicação offline determinística de qualquer código diagnóstico |
| `xr mcp` / `xr lsp` / `xr repl` | Servidores stdio MCP (12 ferramentas), LSP e REPL interativo |

---

## Capítulo 2. Sistema de Tipos Graduais e Reticulado 3-Valorado (`AnyNa`, `NoNa`, `Finite`)

### 2.1 Sintaxe exata de assinaturas e bindings locais
- **Parâmetros e retorno de função** usam sempre **`:`** (nunca `<:` nem `->`):
  ```r
  rescale_vec <- function(x: Numeric!finite, scale: Numeric!finite = 1.0): Numeric {
    x * scale
  }
  ```
- **Bindings locais** (opcionais) usam **`<:`**:
  ```r
  n <: Integer!na <- length(x)
  ok <: Logical!na <- n > 0L
  ```
- **Alias de tipo**:
  ```r
  type ProbVec = Numeric!finite
  ```

### 2.2 Tipos base e contêineres
| Tipo `xr` | Semântica em R e fronteira C-ABI |
| :--- | :--- |
| `Numeric` | Vetor/escalar `double` (`REALSXP` ou `INTSXP` promovido; rejeita `logical` em `@native`) |
| `Integer` | Inteiro estrito (`is.integer(x)` na fronteira; usar literais `0L`, `1L`, `2L`) |
| `Logical` | Booleano estrito (`is.logical(x)`); usar `Logical!na` em condições `if (...)` |
| `Character` | Vetor de strings (`character`) |
| `Matrix<T>` | Matriz 2D column-major (`is.matrix(M)`, `nrow(M)`, `ncol(M)`, `M[i, j]`) |
| `DataFrame<{ col: T, ..R }>` | DataFrame polimórfico por linhas (ver Capítulo 3) |
| `Function` | Closure ou função R (`is.function(fn)`) |
| `List` | Lista nomeada R (`list(...)`) |
| `T?` | Tipo anulável (`NULL` ou `T`) |

### 2.3 Reticulado de refinamentos IEEE-754 (`!na` e `!finite`)
- `!na`: garante ausência de `NA` e `NaN` (`!anyNA(x)`).
- `!finite`: garante `!na` e ausência de `Inf` / `-Inf` (`all(is.finite(x))`).
- **Alargamento em somas (`XR0105`):** na aritmética IEEE-754, `Finite + Finite` pode transbordar para `Inf`, portanto o `xr-types` alarga o resultado de uma soma de `Finite` para `Numeric` (`NoNa`). Por isso as funções de redução retornam `: Numeric` (não `: Numeric!finite`).
- **Refinamento por fluxo:** um `if (all(is.finite(x))) { ... }` ou `stopifnot(all(is.finite(x)))` promove automaticamente o tipo de `x` dentro do ramo ou do restante do bloco.

---

## Capítulo 3. DataFrames Polimórficos por Linhas e as 4 Joias do R

O `xr` preserva a ergonomia idiomática do R enquanto elimina suas armadilhas silenciosas:

1. **Pipes nativos (`|>` com `_`):** totalmente suportados e tipados de ponta a ponta.
2. **DataFrames abertos (`DataFrame<{ ..., ..R }>`):**
   - `..R` indica polimorfismo por linhas: aceita colunas adicionais sem quebrar o contrato.
   - Em `--pure-r` e `--cran`, o `xr` sintetiza automaticamente `is.data.frame(df)` e `all(c("col1", "col2") %in% names(df))`.
   - **Regra anti-partial-matching:** dentro do corpo, use `df[["lat", exact = TRUE]]` (e verifique `sum(names(df) == "lat") == 1L` quando precisar de unicidade exata) em vez de `df$lat`, evitando que uma coluna `latitude` satisfaça silenciosamente a `lat`.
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
3. **Fórmulas tipadas (`Formula<y ~ x1 + x2, in D>`):** validam que as variáveis de resposta e os preditores existam no esquema `D` do `DataFrame`.
4. **Expressões com data-masking (`Scoped<T, D>`):** preservam a semântica `PROMSXP` em tempo de execução.

---

## Capítulo 4. Design por Contratos (`# @requires`, `# @ensures`, `SoftPre`)

### 4.1 Átomos de contrato reconhecidos estaticamente
O parser de contratos (`xr-hir::lower_contracts`) reconhece tanto diretivas `# @requires ...` / `# @ensures ...` quanto `stopifnot(...)` no início da função (`SoftPre`):

| Expressão em `# @requires` | Átomo IR (`ContractAtom`) | Onde é executado em `@native` |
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
| `all(idx >= 1L & idx <= length(lut))` | `ElemRange` | Gather limitado com flag `__xr_oob` (`-4`) |
| `all(is.finite(x))`, `!anyNA(x)` | `AllFinite`, `NoNa` | Fundido no epílogo SIMD (`__bad` -> `-3`) |

### 4.2 Síntese automática e deduplicada em `--pure-r` e `--cran`
- Todo `# @requires ...` e todo refinamento `!finite` / `!na` / `Integer` / `Logical` / `Matrix` / `DataFrame` / `Function` é sintetizado automaticamente em `stopifnot(...)` ao transpilar para R puro ou para fallback CRAN, evitando cláusulas duplicadas.
- Cláusulas R arbitrárias que não possuam um átomo nativo (por exemplo `all(abs(diff(sort(u))) == 1L)`) são preservadas como `residual_requires_clauses` e verificadas em R antes de chamar C.

---

## Capítulo 5. Kernels Científicos `# @native` (`#![no_std]` Rust SIMD + C99)

### 5.1 Padrão de função única (zero boilerplate)
Desde o `xr v0.5.0`, **você não precisa dividir uma função em `_kernel` + wrapper R** se `# @requires` expressar as pré-condições. O compilador gera o shim C, o kernel Rust `#![no_std]` com `AVX2+FMA` e o fallback vetorizado em R automaticamente:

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
> **Regra de vetores vazios:** se `numeric(0L)` ou `integer(0L)` são entradas válidas (retornando `numeric(0L)` ou `0.0`), **não** escreva `length(x) >= 1L` em `# @requires`. O kernel `# @native` processa `out_len == 0` de forma limpa enquanto continua validando os demais parâmetros (como `sigma > 0.0` ou a finitude de `lut`).

### 5.2 Modos de ponto flutuante (`# @fp`)
- **Por padrão (`Kahan-SIMD8`):** soma compensada TwoSum de 8 pistas independentes (`[0..8]`) em `AVX2+FMA`, imune a cancelamento catastrófico (p. ex. offsets `±1e12` em verossimilhanças).
- `# @fp fast` (`FastSimd16`): 16 acumuladores sem compensação TwoSum quando o usuário pede velocidade máxima sem cancelamento extremo.
- `# @fp strict`: redução sequencial estrita de 1 único acumulador na ordem exata de índice.

### 5.3 Gather 1-based limitado (`Integer!na`)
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

### 5.4 Matrizes 2D zero-copy, reduções de 2 passadas e tuplas `(val, grad)`
O `xr v0.5.0` permite escrever modelos científicos completos com matrizes `Q: Matrix<Numeric!finite>` (`Q[i, j]` column-major), laços sequenciais de 2 passadas (como `logsumexp` estável) e retorno múltiplo na stack `c(nll, g0, g1, g2)` (até 64 elementos) com compensação Kahan TwoSum automática em cada acumulador:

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
- **Intrínsecos `libm` disponíveis em `# @native`:** `exp`, `expm1`, `log`, `log1p`, `lgamma`, `sqrt`, `abs`, `sin`, `cos`, `tanh`, `atan2`, `hypot`, `max`/`pmax` (2 args), `min`/`pmin` (2 args), `is.finite`, `is.na`, `is.nan`.
- **O que `XR0405` proíbe dentro de `# @native`:** `ifelse(...)` (use `if (c) a else b`), múltiplos buffers locais scratch (`tmp <- numeric(n); out <- numeric(n)`), leitura de arrays locais, scatter aleatório (`counts[idx[i]] <- ...`), `<<-`, `eval()`, `$`, `pkg::sym`, closures aninhadas e `...`.

---

## Capítulo 6. Elisão Interprocedural `.xr_unchk_*` em Pipelines e Closures

Quando uma função externa já demonstrou os invariantes dos dados (`!finite`, `all(y >= 0.0)`, `all(w > 0.0)`, comprimentos) e chama um kernel `# @native` — seja diretamente em um pipeline ou **dentro de uma closure** passada a um otimizador (`Nelder-Mead`, `L-BFGS`, `ucminf`) —, o `xr` reescreve automaticamente a chamada interna para `.xr_unchk_<kernel>(...)`:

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
- **Segurança garantida:** `closure_elision.rs` invalida os fatos se qualquer variável capturada for mutada (`x[i] <- ...` ou `x <- ...` dentro da closure). Para parâmetros pequenos de comprimento constante (`theta` com `length(theta) == 3L`), o shim C preserva a validação $O(1)$ mesmo em `_unchk`, eliminando apenas as varreduras $O(N)$ / $O(N \cdot K)$ sobre `x`, `y`, `w` ou `Q` em cada avaliação do otimizador.

---

## Capítulo 7. Ponte Bidirecional com R Clássico e Pacotes CRAN (`--cran`, `--pure-r`)

1. **Adoção gradual em R clássico (`D2-B`):** qualquer arquivo `.R` existente em um pacote pode incorporar comentários `# @native`, `# @requires ...` e `# @ensures ...` sem mudar a extensão nem quebrar ferramentas R padrão.
2. **Doação zero-resíduo (`--pure-r`):**
   ```bash
   xr transpile --pure-r solution.xr --out solution.R
   xr build --pure-r mi_paquete --out mi_paquete_pure_r
   ```
   Produz R padrão limpo que passa em `codetools::checkUsage` com 0 avisos.
3. **Empacotamento CRAN (`--cran`):**
   ```bash
   xr build --cran mi_paquete --out mi_paquete_cran
   R CMD build mi_paquete_cran
   R CMD check --as-cran mi_paquete_0.1.0.tar.gz
   ```
   Inclui `Makevars` e `Makevars.win` com detecção automática de `rustc` e fallback ISO C99.
4. **Stubs `S2_AUTO_GATED` (`inst/stubs/<pkg>.d.xr`):** `xr_verify_s2_stubs` verifica paridade SHA-256 entre os contratos públicos de `R/` e o arquivo `.d.xr` distribuído em `inst/stubs/`.

---

## Capítulo 8. Gerenciador de Pacotes `XRAN` e Armazenamento `CAS`

```bash
xr init mi_proyecto
xr add ucminfrust.xr
xr lock                  # Gera xr.lock canônico com SHA-256 e assinaturas Ed25519
xr sync --compile-r-lib  # Materializa .xr/library/ a partir de CAS 0444
```
- `xr stubgen --top50 --out-dir stubs/cran50`: gera stubs `.d.xr` a partir de pacotes CRAN instalados (`0% libR` no compilador).
- `xr port src_pkg --out ported_pkg`: porta pacotes R existentes para a estrutura `xr`.

---

## Capítulo 9. Fluxo Agêntico de 1 Comando, MCP, Diagnósticos e Benchmarks

### 9.1 Fluxo recomendado de 1 comando (`< 5` turnos)
```bash
xr check --fix --explain --test-contracts --deny-warnings solution.xr && bash smoke_test.sh
```
- `--test-contracts` transpila e executa automaticamente no `Rscript` sondas de fronteira (`NA`, `Inf`, `TRUE` para `Numeric`, `double` fracionário para `Integer`, vetor plano para `Matrix`, reciclagem de comprimentos múltiplos `4` vs `2`, colunas ausentes em `DataFrame` e violação de limites escalares/elementares), reportando qualquer `ContractHole`.

### 9.2 As 12 ferramentas do `xr mcp`
- **Básicas:** `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`, `xr_check_package`, `xr_materialize_library`.
- **Compostas (v0.4.1+ / v0.5.0):**
  - `xr_verify_and_autofix` (aceita `"test_contracts": true`)
  - `xr_run_verified`
  - `xr_donate_pure_r`
  - `xr_verify_s2_stubs`

### 9.3 Códigos de diagnóstico principais
| Faixa | Significado |
| :--- | :--- |
| `XR0101`–`XR0105` | Erros de tipo, incompatibilidade de refinamento (`!na` / `!finite`), soma IEEE-754 |
| `XR0201`–`XR0204` | Esquema `DataFrame<{...}>`, `Formula`, colunas ausentes |
| `XR0301` | Símbolo não encontrado no escopo léxico nem em `globalVariables()` / manifesto base |
| `XR0405`, `XR0409`, `XR0411`–`XR0412` | Layout `# @native`, lint de `;` / estilo, tags Roxygen e truthiness `stopifnot` |
| `XR0501`–`XR0502` | Contratos de pacote / erros em `--cran` ou `--pure-r` |
| `XR0701`–`XR0703` | Violações de `DataFrame` / esquema com correção automática |

### 9.4 Evidência empírica (`XR-AgentBench v0.5.0`)
Consulte [`docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md`](benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md):
- **`T01`–`T08`:** queda de `16.5` (`v0.4.1`) para **`4.5` turnos** medianos (`31.50 s` TTVS, `4.30x` mais rápido) e até **`146x`** de speedup em kernels `Kahan-SIMD8`.
- **`T09` (Nelder-Mead MLE `N = 50,000`):** **`2.824x` (`pro`)** e **`6.306x` (`flash`)** graças à elisão de closure `.xr_unchk_*`.
- **`T10` (Quadratura 2D `Matrix` + `(val, grad)` + L-BFGS):** **`1.55x`–`2.467x`** em `(val, grad)` (`800k`) e **`1.762x` (`pro`)** em MLE L-BFGS (`320k`), concluindo em `164.89 s` enquanto `pro_base_r` excedeu o limite de `300 s`.
