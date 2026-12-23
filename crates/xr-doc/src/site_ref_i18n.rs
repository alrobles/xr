//! Localized official `xr` technical reference pages (`en`, `es`, `pt`).

use xr_diagnostic::explain_code;

use crate::i18n::Locale;

pub fn build_xr_reference_pages(locale: Locale) -> Vec<(&'static str, &'static str, String)> {
    let ui = locale.strings();
    let (cli_title, cli_md) = match locale {
        Locale::En => (
            "CLI Reference",
            r#"# CLI Reference (`xr v0.6.1`)

**Prerequisites (if building from source):** install Rust & `cargo` (`rustc >= 1.89`) via `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` (Unix) or `winget install --id Rustlang.Rustup -e --source winget` (Windows PowerShell), or download prebuilt binaries from GitHub Releases.

| Command | Description |
| :--- | :--- |
| `xr check --fix --explain --test-contracts --deny-warnings <file>` | Checks `.xr`, `.R`, `.xrmd`, `.Rmd`, or `.qmd` with CST fixes and contract fuzzing |
| `xr doc rd [pkg_dir] [--out man]` | Generates CRAN `man/*.Rd` files combining Roxygen `#'` + types + `# @requires` |
| `xr doc render <file.xrmd> [--out out.html] [--no-eval]` | Renders executable Markdown with outputs and vector SVG plots |
| `xr site build [dir] [--out site] [--no-eval]` | Builds a static `pkgdown`-style site with `EN`/`ES`/`PT` toggle + `llms.txt` |
| `xr site init-pages [dir] [--enable]` | Generates `.github/workflows/pages.yml` and enables GitHub Pages (`workflow` mode) |
| `xr site deploy [dir] [--branch gh-pages]` | Builds and pushes the site to an orphan `gh-pages` branch via a temporary `git worktree` |
| `xr transpile --pure-r <file.xr|.xrmd> [--out dst]` | Donates `.xr` -> `.R` or `.xrmd` -> `.Rmd` with zero residue |
| `xr build --cran <pkg> [--out dir]` | Builds an installable R package with `#![no_std]` Rust SIMD + C99 kernels |
| `xr build --pure-r <pkg> [--out dir]` | Donates a complete package to classic R (`codetools::checkUsage == 0`) |
| `xr run --daemon <script.xr>` | Runs verified scripts in the warm `xr-worker` daemon |
| `xr mcp` / `xr lsp` / `xr repl` | MCP server (12 tools), LSP server, and interactive REPL |
"#,
        ),
        Locale::Es => (
            "Referencia del CLI",
            r#"# Referencia del CLI (`xr v0.6.1`)

**Prerrequisitos (si compilas desde fuente):** instala Rust y `cargo` (`rustc >= 1.89`) con `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` (Unix) o `winget install --id Rustlang.Rustup -e --source winget` (PowerShell de Windows), o descarga binarios precompilados desde GitHub Releases.

| Comando | Descripción |
| :--- | :--- |
| `xr check --fix --explain --test-contracts --deny-warnings <file>` | Verifica `.xr`, `.R`, `.xrmd`, `.Rmd` o `.qmd` con fixes CST y fuzzing de contratos |
| `xr doc rd [pkg_dir] [--out man]` | Genera archivos CRAN `man/*.Rd` combinando Roxygen `#'` + tipos + `# @requires` |
| `xr doc render <file.xrmd> [--out out.html] [--no-eval]` | Renderiza Markdown ejecutable con salidas y gráficas vectoriales SVG |
| `xr site build [dir] [--out site] [--no-eval]` | Construye un sitio estático estilo `pkgdown` con selector `EN`/`ES`/`PT` + `llms.txt` |
| `xr site init-pages [dir] [--enable]` | Genera `.github/workflows/pages.yml` y activa GitHub Pages (`workflow` mode) |
| `xr site deploy [dir] [--branch gh-pages]` | Construye y publica el sitio en una rama huérfana `gh-pages` vía `git worktree` temporal |
| `xr transpile --pure-r <file.xr|.xrmd> [--out dst]` | Dona `.xr` -> `.R` o `.xrmd` -> `.Rmd` cero-residuo |
| `xr build --cran <pkg> [--out dir]` | Construye paquete R instalable con kernels `#![no_std]` Rust SIMD + C99 |
| `xr build --pure-r <pkg> [--out dir]` | Dona paquete completo a R clásico (`codetools::checkUsage == 0`) |
| `xr run --daemon <script.xr>` | Ejecuta scripts verificados en el worker caliente `xr-worker` |
| `xr mcp` / `xr lsp` / `xr repl` | Servidores MCP (12 herramientas), LSP y REPL interactivo |
"#,
        ),
        Locale::Pt => (
            "Referência do CLI",
            r#"# Referência do CLI (`xr v0.6.1`)

**Pré-requisitos (se compilar do código-fonte):** instale Rust e `cargo` (`rustc >= 1.89`) com `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` (Unix) ou `winget install --id Rustlang.Rustup -e --source winget` (PowerShell do Windows), ou baixe binários pré-compilados no GitHub Releases.

| Comando | Descrição |
| :--- | :--- |
| `xr check --fix --explain --test-contracts --deny-warnings <file>` | Verifica `.xr`, `.R`, `.xrmd`, `.Rmd` ou `.qmd` com correções CST e fuzzing de contratos |
| `xr doc rd [pkg_dir] [--out man]` | Gera arquivos CRAN `man/*.Rd` combinando Roxygen `#'` + tipos + `# @requires` |
| `xr doc render <file.xrmd> [--out out.html] [--no-eval]` | Renderiza Markdown executável com saídas e gráficos vetoriais SVG |
| `xr site build [dir] [--out site] [--no-eval]` | Constrói site estático estilo `pkgdown` com seletor `EN`/`ES`/`PT` + `llms.txt` |
| `xr site init-pages [dir] [--enable]` | Gera `.github/workflows/pages.yml` e ativa o GitHub Pages (`workflow` mode) |
| `xr site deploy [dir] [--branch gh-pages]` | Constrói e publica o site em uma branch órfã `gh-pages` via `git worktree` temporário |
| `xr transpile --pure-r <file.xr|.xrmd> [--out dst]` | Doa `.xr` -> `.R` ou `.xrmd` -> `.Rmd` sem resíduos |
| `xr build --cran <pkg> [--out dir]` | Constrói pacote R instalável com kernels `#![no_std]` Rust SIMD + C99 |
| `xr build --pure-r <pkg> [--out dir]` | Doa pacote completo para R clássico (`codetools::checkUsage == 0`) |
| `xr run --daemon <script.xr>` | Executa scripts verificados no worker quente `xr-worker` |
| `xr mcp` / `xr lsp` / `xr repl` | Servidores MCP (12 ferramentas), LSP e REPL interativo |
"#,
        ),
    };

    let (types_title, types_md) = match locale {
        Locale::En => (
            "Types & Contracts",
            r#"# Type System & Contracts

## Type Lattice & Refinements
- `Numeric`, `Integer`, `Logical`, `Character`, `Matrix<T>`, `DataFrame<{ col: T, ..R }>`, `Function`, `List`, `T?`.
- `!na`: free of `NA` / `NaN`. `!finite`: `!na` and free of `Inf` / `-Inf`.
- **Function signatures** use `:` (`fn <- function(x: Numeric!finite): Numeric`). **Local bindings** use `<:` (`n <: Integer!na <- length(x)`).

## Contract Atoms (`# @requires` / `SoftPre`)
| Clause | Static & C/Rust Verification |
| :--- | :--- |
| `length(x) == length(y)` | $O(1)$ C guard (`XLENGTH`) + `DimUf` union |
| `length(theta) == 3L` / `length(x) >= 1L` | $O(1)$ C guards |
| `is.null(dim(x))`, `!is.object(x)` | Flat-vector structural check in C |
| `nrow(Q) >= 1L`, `ncol(Q) >= 1L`, `length(y) == nrow(Q)` | $O(1)$ matrix guards (`Rf_nrows` / `Rf_ncols`) |
| `sigma > 0.0`, `tbase < tupper` | $O(1)$ scalar guards in C |
| `all(w >= 0.0)`, `all(tmin <= tmax)` | SIMD / Rust pre-scan (`return -5`) |
| `all(idx >= 1L & idx <= length(lut))` | Bounded gather with `Integer!na` index |
"#,
        ),
        Locale::Es => (
            "Tipos y Contratos",
            r#"# Sistema de Tipos y Contratos

## Retícula de Tipos y Refinamientos
- `Numeric`, `Integer`, `Logical`, `Character`, `Matrix<T>`, `DataFrame<{ col: T, ..R }>`, `Function`, `List`, `T?`.
- `!na`: sin `NA` / `NaN`. `!finite`: `!na` y sin `Inf` / `-Inf`.
- **Firmas de función** usan `:` (`fn <- function(x: Numeric!finite): Numeric`). **Bindings locales** usan `<:` (`n <: Integer!na <- length(x)`).

## Átomos de Contrato (`# @requires` / `SoftPre`)
| Cláusula | Validación Estática y C/Rust |
| :--- | :--- |
| `length(x) == length(y)` | Guarda $O(1)$ en C (`XLENGTH`) + unión en `DimUf` |
| `length(theta) == 3L` / `length(x) >= 1L` | Guardas $O(1)$ en C |
| `is.null(dim(x))`, `!is.object(x)` | Verificación estructural de vector plano en C |
| `nrow(Q) >= 1L`, `ncol(Q) >= 1L`, `length(y) == nrow(Q)` | Guardas matriciales $O(1)$ (`Rf_nrows` / `Rf_ncols`) |
| `sigma > 0.0`, `tbase < tupper` | Guardas escalares $O(1)$ en C |
| `all(w >= 0.0)`, `all(tmin <= tmax)` | Prescan SIMD / Rust (`return -5`) |
| `all(idx >= 1L & idx <= length(lut))` | Gather acotado con índice `Integer!na` |
"#,
        ),
        Locale::Pt => (
            "Tipos e Contratos",
            r#"# Sistema de Tipos e Contratos

## Reticulado de Tipos e Refinamentos
- `Numeric`, `Integer`, `Logical`, `Character`, `Matrix<T>`, `DataFrame<{ col: T, ..R }>`, `Function`, `List`, `T?`.
- `!na`: sem `NA` / `NaN`. `!finite`: `!na` e sem `Inf` / `-Inf`.
- **Assinaturas de função** usam `:` (`fn <- function(x: Numeric!finite): Numeric`). **Bindings locais** usam `<:` (`n <: Integer!na <- length(x)`).

## Átomos de Contrato (`# @requires` / `SoftPre`)
| Cláusula | Verificação Estática e C/Rust |
| :--- | :--- |
| `length(x) == length(y)` | Guarda $O(1)$ em C (`XLENGTH`) + união em `DimUf` |
| `length(theta) == 3L` / `length(x) >= 1L` | Guardas $O(1)$ em C |
| `is.null(dim(x))`, `!is.object(x)` | Verificação estrutural de vetor plano em C |
| `nrow(Q) >= 1L`, `ncol(Q) >= 1L`, `length(y) == nrow(Q)` | Guardas matriciais $O(1)$ (`Rf_nrows` / `Rf_ncols`) |
| `sigma > 0.0`, `tbase < tupper` | Guardas escalares $O(1)$ em C |
| `all(w >= 0.0)`, `all(tmin <= tmax)` | Pré-varredura SIMD / Rust (`return -5`) |
| `all(idx >= 1L & idx <= length(lut))` | Gather limitado com índice `Integer!na` |
"#,
        ),
    };

    let (native_title, native_md) = match locale {
        Locale::En => (
            "@native & SIMD Kernels",
            r#"# `# @native` Kernels, SIMD & Closure Elision

## Single-Function Pattern (`v0.5.0+`)
```xr
# @native
# @requires is.null(dim(x)), length(theta) == 3L, length(x) == length(y), all(y >= 0.0)
niche_nll <- function(theta: Numeric!finite, x: Numeric!finite, y: Numeric!finite): Numeric {
  mu <- theta[1L]
  sigma <- exp(theta[2L])
  acc <- 0.0
  for (i in seq_along(x)) {
    eta <- -0.5 * ((x[i] - mu) / sigma)^2
    acc <- acc + (exp(eta) - y[i] * eta)
  }
  acc
}
```
- **Floating-point modes:** `Kahan-SIMD8` (default, 8-lane `AVX2+FMA` TwoSum), `# @fp fast` (`FastSimd16`), `# @fp strict`.
- **2D Matrices, 2-pass reductions & `(val, grad)` tuples:** use `Q[i, j]`, `nrow(Q)`, `ncol(Q)`, two sequential loops (`logsumexp`), and return `c(nll, g0, g1, g2)` on the stack (up to 64 elements with TwoSum compensation).
- **Closure elision `.xr_unchk_*`:** when an outer wrapper validates `x, y` and passes `function(th) niche_nll(th, x, y)` to an optimizer, `xr` rewrites the call to `.xr_unchk_niche_nll(th, x, y)`, keeping the $O(1)$ guard on `th` while eliding $O(N)$ re-scans.
"#,
        ),
        Locale::Es => (
            "Kernels @native y SIMD",
            r#"# Kernels `# @native`, SIMD y Elisión en Clausuras

## Patrón de 1 Sola Función (`v0.5.0+`)
```xr
# @native
# @requires is.null(dim(x)), length(theta) == 3L, length(x) == length(y), all(y >= 0.0)
niche_nll <- function(theta: Numeric!finite, x: Numeric!finite, y: Numeric!finite): Numeric {
  mu <- theta[1L]
  sigma <- exp(theta[2L])
  acc <- 0.0
  for (i in seq_along(x)) {
    eta <- -0.5 * ((x[i] - mu) / sigma)^2
    acc <- acc + (exp(eta) - y[i] * eta)
  }
  acc
}
```
- **Modos de punto flotante:** `Kahan-SIMD8` (defecto, TwoSum de 8 carriles `AVX2+FMA`), `# @fp fast` (`FastSimd16`), `# @fp strict`.
- **Matrices 2D, 2 pasadas y tuplas `(val, grad)`:** usa `Q[i, j]`, `nrow(Q)`, `ncol(Q)`, dos bucles secuenciales (`logsumexp`) y retorna `c(nll, g0, g1, g2)` en stack (hasta 64 elementos con compensación TwoSum).
- **Elisión `.xr_unchk_*`:** cuando una función externa valida `x, y` y pasa `function(th) niche_nll(th, x, y)` a un optimizador, `xr` reescribe la llamada a `.xr_unchk_niche_nll(th, x, y)`, manteniendo la guarda $O(1)$ sobre `th` y elidiendo los escaneos $O(N)$.
"#,
        ),
        Locale::Pt => (
            "Kernels @native e SIMD",
            r#"# Kernels `# @native`, SIMD e Elisão em Clausuras

## Padrão de 1 Única Função (`v0.5.0+`)
```xr
# @native
# @requires is.null(dim(x)), length(theta) == 3L, length(x) == length(y), all(y >= 0.0)
niche_nll <- function(theta: Numeric!finite, x: Numeric!finite, y: Numeric!finite): Numeric {
  mu <- theta[1L]
  sigma <- exp(theta[2L])
  acc <- 0.0
  for (i in seq_along(x)) {
    eta <- -0.5 * ((x[i] - mu) / sigma)^2
    acc <- acc + (exp(eta) - y[i] * eta)
  }
  acc
}
```
- **Modos de ponto flutuante:** `Kahan-SIMD8` (padrão, TwoSum de 8 pistas `AVX2+FMA`), `# @fp fast` (`FastSimd16`), `# @fp strict`.
- **Matrizes 2D, 2 passadas e tuplas `(val, grad)`:** use `Q[i, j]`, `nrow(Q)`, `ncol(Q)`, dois laços sequenciais (`logsumexp`) e retorne `c(nll, g0, g1, g2)` na stack (até 64 elementos com compensação TwoSum).
- **Elisão `.xr_unchk_*`:** quando uma função externa valida `x, y` e passa `function(th) niche_nll(th, x, y)` para um otimizador, `xr` reescreve a chamada para `.xr_unchk_niche_nll(th, x, y)`, mantendo a guarda $O(1)$ sobre `th` e elidindo as varreduras $O(N)$.
"#,
        ),
    };

    let (mcp_title, mcp_md) = match locale {
        Locale::En => (
            "MCP Tools",
            r#"# `xr mcp` Tools (12 Tools)

1. `xr_verify_and_autofix`: applies `MachineApplicable` fixes, formats CST, checks with `--deny-warnings`, returns SIMD/elision telemetry, and runs `--test-contracts` when `test_contracts = true`.
2. `xr_run_verified`: statically verifies and runs in `xr-worker --daemon`.
3. `xr_donate_pure_r`: transpiles `.xr` / full package to `--pure-r`.
4. `xr_verify_s2_stubs`: checks/writes SHA-256 parity in `inst/stubs/<pkg>.d.xr`.
5. Core tools: `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`, `xr_check_package`, `xr_materialize_library`.
"#,
        ),
        Locale::Es => (
            "Herramientas MCP",
            r#"# Herramientas `xr mcp` (12 Tools)

1. `xr_verify_and_autofix`: aplica fixes `MachineApplicable`, formatea CST, verifica `--deny-warnings`, devuelve telemetría SIMD/elisión y ejecuta `--test-contracts` si `test_contracts = true`.
2. `xr_run_verified`: verifica estáticamente y ejecuta en `xr-worker --daemon`.
3. `xr_donate_pure_r`: transpila `.xr` / paquete completo a `--pure-r`.
4. `xr_verify_s2_stubs`: verifica/escribe paridad SHA-256 en `inst/stubs/<pkg>.d.xr`.
5. Básicas: `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`, `xr_check_package`, `xr_materialize_library`.
"#,
        ),
        Locale::Pt => (
            "Ferramentas MCP",
            r#"# Ferramentas `xr mcp` (12 Tools)

1. `xr_verify_and_autofix`: aplica correções `MachineApplicable`, formata CST, verifica `--deny-warnings`, retorna telemetria SIMD/elisão e executa `--test-contracts` quando `test_contracts = true`.
2. `xr_run_verified`: verifica estaticamente e executa no `xr-worker --daemon`.
3. `xr_donate_pure_r`: transpila `.xr` / pacote completo para `--pure-r`.
4. `xr_verify_s2_stubs`: verifica/escreve paridade SHA-256 em `inst/stubs/<pkg>.d.xr`.
5. Básicas: `xr_check`, `xr_explain`, `xr_format`, `xr_apply_fixes`, `xr_transpile_cran`, `xr_lock_verify`, `xr_check_package`, `xr_materialize_library`.
"#,
        ),
    };

    let mut diag_md = String::from(ui.diag_heading);
    diag_md.push_str(ui.diag_table_hdr);
    for prefix in ["XR01", "XR02", "XR03", "XR04", "XR05", "XR06", "XR07"] {
        for num in 1..=25 {
            let code = format!("{prefix}{num:02}");
            if let Some(tpl) = explain_code(&code) {
                diag_md.push_str(&format!(
                    "| `{}` | {} | {} |\n",
                    tpl.code,
                    tpl.title.replace('|', "\\|"),
                    tpl.remediation.replace('|', "\\|")
                ));
            }
        }
    }

    let diag_title = match locale {
        Locale::En => "Diagnostics Catalog",
        Locale::Es => "Catálogo de Diagnósticos",
        Locale::Pt => "Catálogo de Diagnósticos",
    };

    vec![
        ("cli", cli_title, cli_md.to_string()),
        ("types-and-contracts", types_title, types_md.to_string()),
        ("native-simd", native_title, native_md.to_string()),
        crate::site_ref_worker::build_worker_traps_ref_page(locale),
        ("mcp-tools", mcp_title, mcp_md.to_string()),
        ("diagnostics", diag_title, diag_md),
    ]
}
