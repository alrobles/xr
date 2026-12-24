# `xr` — Extended R

> **El Superset Tipado de R y Toolchain Unificado en Rust para Agentes y Cómputo Científico**
>
> **[Prueba `xr` en Vivo en tu Navegador (Playground WebAssembly, Mini-Terminal `memfs` y Worker `WebR` Aislado — 0% libR en `xr`)](https://alrobles.github.io/xr/es/playground/)**

`xr` es un superset tipado de R (`.xr`) y una herramienta única en Rust (`xr check`, `xr fmt`, `xr run`, `xr add`, `xr install`, `xr test`, `xr doc`, `xr site`, `xr mcp`, `xr explain`, `xr build --cran`) diseñada para:

1. **Hacer R sobrehumano para agentes de código y científicos:** diagnósticos deterministas estilo `rustc` (`xr.diagnostic.v1`) con spans duales UTF-8/UTF-16, detección de rutas de búsqueda base (`XR0104` / `XR0105` incluyendo lazy-data de `package:datasets`), fixes aplicables por máquina (`--format=agent-json` / `xr mcp`) y un tutor determinista (`xr explain`).
2. **Velocidad nativa con frontera clean-room estricta (`ADR-003`):** CLI único en Rust bajo licencia MIT (`air` CST -> `bumpalo` HIR) con `0%` de dependencia en `libR`, worker fuera de proceso `xr-worker` para aislar `libR` GPL-2+ y `longjmp`, y `xr.lock` canónico con `sha256` obligatorio + almacén `CAS`.
3. **Preservar el alma ergonómica de R (las 4 Joyas del NSE):** pipes nativos (`|>` con `_`), `df$col` trivaluado con polimorfismo de filas (`DataFrame<{..., ..R}>`), `Formula<in D>` de primera clase y `Scoped<T, D>`—manteniendo semántica `PROMSXP` en tiempo de ejecución y borrado verificable de tipos para CRAN (`xr build --cran`) o R clásico (`xr build --pure-r`).

## Documentos de Arquitectura y Gobernanza

- **[Manual Completo de Programación en `xr` (v0.6.0)](docs/MANUAL.md)**
- [Definición Formal del Producto v0.1](docs/PRODUCT_DEFINITION.md)
- [Contrato de Desarrollo — Spec-Driven y Commit 0](docs/DEVELOPMENT_CONTRACT.md)
- [ADR-003: Frontera Legal Clean-Room GPL](docs/ADR-003-clean-room-gpl-boundary.md)
- [Aislamiento IPC en `xr-worker` y Trampas C de `libR` (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)](docs/XR_WORKER_IPC_AND_LIBR_TRAPS.md)
- [División de Trabajo en la Flota KU + `kuhpc`](docs/FLEET_WORK_DIVISION.md)
- [Foro DiDAL Ronda 1: Reporte](docs/forum/ROUND_01_REPORT.md) y [Diálogo](docs/forum/ROUND_01_DIALOGUE.md)
- [Foro DiDAL Ronda 2 Tripartito: Reporte](docs/forum/ROUND_02_REPORT.md) y [Diálogo](docs/forum/ROUND_02_DIALOGUE.md)
- [Roast Histórico y Visión (Superseded)](docs/ROAST_AND_VISION.md)
- [Avisos de Terceros y Frontera Clean-Room](NOTICE.md)
- [Release v0.1.0 Gate G6: Dossier y Benchmarks](docs/benchmarks/G6_RELEASE_DOSSIER_V0_1_0.md)
- [Release v0.3.0: Dossier y Verificación](docs/benchmarks/RELEASE_DOSSIER_V0_3_0.md)
- [Release v0.4.0: Dossier y Verificación](docs/benchmarks/RELEASE_DOSSIER_V0_4_0.md)
- [Release v0.4.1: Dossier y Verificación](docs/benchmarks/RELEASE_DOSSIER_V0_4_1.md)
- [Release v0.5.0: Dossier y Verificación](docs/benchmarks/RELEASE_DOSSIER_V0_5_0.md)
- [Release v0.6.0: Dossier y Verificación](docs/benchmarks/RELEASE_DOSSIER_V0_6_0.md)
- [Release v0.7.0: Dossier y Verificación](docs/benchmarks/RELEASE_DOSSIER_V0_7_0.md)
- [XR-AgentBench Fase 2: Skill, MCP y Evaluación Multi-Tier](docs/benchmarks/AGENT_AB_PHASE2_SKILL_MCP.md)
- [XR-AgentBench Caso de Estudio (T09): Nelder-Mead y MLE de Nicho](docs/benchmarks/AGENT_AB_CASE_STUDY_NELDER_MEAD.md)
- [XR-AgentBench v0.5.0: Ergonomía Científica (`T01`–`T10`)](docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md)
- [ADR-005: Contratos Graduales, Kahan-SIMD8 y Puente Bidireccional R](docs/ADR-005-gradual-contracts-and-native-simd.md)
- [ADR-006: Ergonomía Científica v0.5.0](docs/ADR-006-scientific-ergonomics-v050.md)
- [ADR-007: `xr-doc` — Pila de Documentación de 4 Capas, `.xrmd` y Sitio `pkgdown`](docs/ADR-007-xr-doc-literate-and-site-stack.md)

## Instalación (60 Segundos, Paquete R, GitHub Action o Fuente)

```bash
# Unix (Linux x86_64 / macOS arm64) — instalador verificado por SHA-256
curl -fsSL https://alrobles.github.io/xr/install.sh | sh
```

```powershell
# Windows (PowerShell, sin administrador) — instalador verificado por SHA-256
irm https://alrobles.github.io/xr/install.ps1 | iex
```

```r
# Wrapper puro en R (0% libR FFI, compatible con r-universe / CRAN)
install.packages("xr", repos = "https://alrobles.r-universe.dev")
xr::install_xr()
xr::xr_check("ruta/al/paquete")
```

```yaml
# GitHub Actions CI para cualquier paquete R / CRAN (< 5 s)
- uses: alrobles/xr@v0.7.0
  with:
    path: "."
```

O instala Rust (`cargo >= 1.89`) y compila desde fuente:

```bash
# Unix (Linux / macOS bash o zsh)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y && source "$HOME/.cargo/env"
cargo build --release --locked -p xr-cli -p xr-worker
```

```powershell
# Windows (PowerShell)
winget install --id Rustlang.Rustup -e --source winget
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release --locked -p xr-cli -p xr-worker
```

## Inicio Rápido (`v0.7.0`)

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
