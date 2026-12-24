# `xr` — Extended R

> **O Superset Tipado de R e Toolchain Unificado em Rust para Agentes e Computação Científica**
>
> **[Experimente `xr` ao Vivo no Navegador (Playground WebAssembly, Mini-Terminal `memfs` e Worker `WebR` Isolado — 0% libR no `xr`)](https://alrobles.github.io/xr/pt/playground/)**

`xr` é um superset tipado de R (`.xr`) e uma ferramenta única em Rust (`xr check`, `xr fmt`, `xr run`, `xr add`, `xr install`, `xr test`, `xr doc`, `xr site`, `xr mcp`, `xr explain`, `xr build --cran`) projetada para:

1. **Tornar R sobre-humano para agentes de código e cientistas:** diagnósticos determinísticos estilo `rustc` (`xr.diagnostic.v1`) com spans duplos UTF-8/UTF-16, detecção de search path base (`XR0104` / `XR0105` incluindo lazy-data de `package:datasets`), correções aplicáveis por máquina (`--format=agent-json` / `xr mcp`) e tutor determinístico (`xr explain`).
2. **Velocidade nativa com fronteira clean-room estrita (`ADR-003`):** CLI único em Rust sob licença MIT (`air` CST -> `bumpalo` HIR) com `0%` de dependência em `libR`, worker fora de processo `xr-worker` para isolar `libR` GPL-2+ e `longjmp`, e `xr.lock` canônico com `sha256` obrigatório + armazenamento `CAS`.
3. **Preservar a alma ergonômica do R (as 4 Joias do NSE):** pipes nativos (`|>` com `_`), `df$col` trivaluado com polimorfismo de linhas (`DataFrame<{..., ..R}>`), `Formula<in D>` de primeira classe e `Scoped<T, D>`—mantendo semântica `PROMSXP` em tempo de execução e apagamento verificável de tipos para CRAN (`xr build --cran`) ou R clássico (`xr build --pure-r`).

## Documentos de Arquitetura e Governança

- **[Manual Completo de Programação em `xr` (v0.6.0)](docs/MANUAL.md)**
- [Definição Formal do Produto v0.1](docs/PRODUCT_DEFINITION.md)
- [Contrato de Desenvolvimento — Spec-Driven e Commit 0](docs/DEVELOPMENT_CONTRACT.md)
- [ADR-003: Fronteira Legal Clean-Room GPL](docs/ADR-003-clean-room-gpl-boundary.md)
- [Isolamento IPC no `xr-worker` e Armadilhas C da `libR` (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)](docs/XR_WORKER_IPC_AND_LIBR_TRAPS.md)
- [Divisão de Trabalho na Frota KU + `kuhpc`](docs/FLEET_WORK_DIVISION.md)
- [Fórum DiDAL Rodada 1: Relatório](docs/forum/ROUND_01_REPORT.md) e [Diálogo](docs/forum/ROUND_01_DIALOGUE.md)
- [Fórum DiDAL Rodada 2 Tripartite: Relatório](docs/forum/ROUND_02_REPORT.md) e [Diálogo](docs/forum/ROUND_02_DIALOGUE.md)
- [Roast Histórico e Visão (Superseded)](docs/ROAST_AND_VISION.md)
- [Avisos de Terceiros e Fronteira Clean-Room](NOTICE.md)
- [Release v0.1.0 Gate G6: Dossiê e Benchmarks](docs/benchmarks/G6_RELEASE_DOSSIER_V0_1_0.md)
- [Release v0.3.0: Dossiê e Verificação](docs/benchmarks/RELEASE_DOSSIER_V0_3_0.md)
- [Release v0.4.0: Dossiê e Verificação](docs/benchmarks/RELEASE_DOSSIER_V0_4_0.md)
- [Release v0.4.1: Dossiê e Verificação](docs/benchmarks/RELEASE_DOSSIER_V0_4_1.md)
- [Release v0.5.0: Dossiê e Verificação](docs/benchmarks/RELEASE_DOSSIER_V0_5_0.md)
- [Release v0.6.0: Dossiê e Verificação](docs/benchmarks/RELEASE_DOSSIER_V0_6_0.md)
- [Release v0.7.0: Dossiê e Verificação](docs/benchmarks/RELEASE_DOSSIER_V0_7_0.md)
- [XR-AgentBench Fase 2: Skill, MCP e Avaliação Multi-Tier](docs/benchmarks/AGENT_AB_PHASE2_SKILL_MCP.md)
- [XR-AgentBench Estudo de Caso (T09): Nelder-Mead e MLE de Nicho](docs/benchmarks/AGENT_AB_CASE_STUDY_NELDER_MEAD.md)
- [XR-AgentBench v0.5.0: Ergonomia Científica (`T01`–`T10`)](docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md)
- [ADR-005: Contratos Graduais, Kahan-SIMD8 e Ponte Bidirecional R](docs/ADR-005-gradual-contracts-and-native-simd.md)
- [ADR-006: Ergonomia Científica v0.5.0](docs/ADR-006-scientific-ergonomics-v050.md)
- [ADR-007: `xr-doc` — Pilha de Documentação de 4 Camadas, `.xrmd` e Site `pkgdown`](docs/ADR-007-xr-doc-literate-and-site-stack.md)

## Instalação (60 Segundos, Pacote R, GitHub Action ou Código-Fonte)

```bash
# Unix (Linux x86_64 / macOS arm64) — instalador verificado por SHA-256
curl -fsSL https://alrobles.github.io/xr/install.sh | sh
```

```powershell
# Windows (PowerShell, sem administrador) — instalador verificado por SHA-256
irm https://alrobles.github.io/xr/install.ps1 | iex
```

```r
# Wrapper puro em R (0% libR FFI, compatível com r-universe / CRAN)
install.packages("xr", repos = "https://alrobles.r-universe.dev")
xr::install_xr()
xr::xr_check("caminho/do/pacote")
```

```yaml
# GitHub Actions CI para qualquer pacote R / CRAN (< 5 s)
- uses: alrobles/xr@v0.7.0
  with:
    path: "."
```

Ou instale Rust (`cargo >= 1.89`) e compile do código-fonte:

```bash
# Unix (Linux / macOS bash ou zsh)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y && source "$HOME/.cargo/env"
cargo build --release --locked -p xr-cli -p xr-worker
```

```powershell
# Windows (PowerShell)
winget install --id Rustlang.Rustup -e --source winget
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release --locked -p xr-cli -p xr-worker
```

## Início Rápido (`v0.7.0`)

```bash
xr check --fix --explain --test-contracts --deny-warnings path/to/file.xr
xr check --deny-warnings vignettes/getting-started.xrmd
xr doc rd path/to/pkg_dir
xr site build . --out site
xr site init-pages . --enable
xr site deploy . --branch gh-pages
xr check path/to/file.xr --format agent-json
xr run --daemon --plot-out plot.svg path/to/script.xr
xr init && xr add ucminfrust.xr && xr lock && xr sync
xr lsp
xr mcp
xr transpile --pure-r path/to/file.xr
xr build --pure-r path/to/pkg_dir --out path/to/pure_r_pkg
xr build --cran path/to/r_package_dir
```

## Autor

**Angel Luis Robles Fernandez**
