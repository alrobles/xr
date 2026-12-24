# `xr` — Extended R

> **The Agent-First, Bun-Fast Typed Superset & Unified Toolchain for R**
>
> **[Try `xr` Live in Browser (WebAssembly Playground, `memfs` Mini-Terminal & Isolated `WebR` Worker — 0% libR in `xr`)](https://alrobles.github.io/xr/playground/)**

`xr` is a typed superset of R (`.xr`) and unified single-binary Rust toolchain (`xr check`, `xr fmt`, `xr run`, `xr add`, `xr install`, `xr test`, `xr mcp`, `xr explain`, `xr build --cran`) designed to:

1. **Make R superhuman for coding agents and learners alike:** `rustc`-grade deterministic diagnostics (`xr.diagnostic.v1`) with dual UTF-8/UTF-16 spans, base search-path fallback detection (`XR0104` / `XR0105` including `package:datasets` lazy-data), trivia-safe machine-applicable fix-its (`--format=agent-json` / `xr mcp`), and a non-hallucinating natural-language tutor (`xr explain`).
2. **Deliver Bun-grade speed with strict clean-room boundaries (`ADR-003`):** Single MIT-licensed Rust CLI (`air` CST vendored -> `bumpalo` HIR arena) with 0% `libR` dependency (`cargo deny check bans`), out-of-process `xr-worker` isolating `libR` GPL-2+ and `longjmp`, and canonical `xr.lock` with mandatory `sha256` + verifiable CAS.
3. **Preserve R's ergonomic soul (the 4 Jewels of NSE):** Native pipes (`|>` with `_`), three-valued row-polymorphic `df$col` (`DataFrame<{..., ..R}>`), first-class `Formula<in D>` (`v0.2`), and `Scoped<T, D>` data-masking—preserving `PROMSXP` runtime semantics and verifiable type erasure for CRAN (`xr build --cran`).

## Architecture & Governance Documents

- **[Complete Extended R Programming Manual (`xr v0.6.0`)](docs/MANUAL.md)**
- [Product Definition v0.1 — Adjudicated](docs/PRODUCT_DEFINITION.md)
- [Development Contract — Spec-Driven & Commit 0](docs/DEVELOPMENT_CONTRACT.md)
- [ADR-003: Clean-Room GPL Boundary](docs/ADR-003-clean-room-gpl-boundary.md)
- [`xr-worker` IPC Isolation & `libR` C Traps (`longjmp`, `SIGSEGV`, `SIGINT`, `PROMSXP`)](docs/XR_WORKER_IPC_AND_LIBR_TRAPS.md)
- [KU Fleet & HPC Work Division — Two-Gear DiDAL + /swarm](docs/FLEET_WORK_DIVISION.md)
- [DiDAL Forum Round 1 Report](docs/forum/ROUND_01_REPORT.md) & [Dialogue](docs/forum/ROUND_01_DIALOGUE.md)
- [DiDAL Forum Round 2 Tripartite Report](docs/forum/ROUND_02_REPORT.md) & [Dialogue](docs/forum/ROUND_02_DIALOGUE.md)
- [Historical Roast & Vision (Superseded)](docs/ROAST_AND_VISION.md)
- [Third-Party Notices & Clean-Room Boundary](NOTICE.md)
- [Release v0.1.0 Gate G6 Benchmark & Audit Dossier](docs/benchmarks/G6_RELEASE_DOSSIER_V0_1_0.md)
- [Release v0.3.0 Benchmark & Verification Dossier](docs/benchmarks/RELEASE_DOSSIER_V0_3_0.md)
- [Release v0.4.0 Benchmark & Verification Dossier](docs/benchmarks/RELEASE_DOSSIER_V0_4_0.md)
- [Release v0.4.1 Benchmark & Verification Dossier](docs/benchmarks/RELEASE_DOSSIER_V0_4_1.md)
- [Release v0.5.0 Benchmark & Verification Dossier](docs/benchmarks/RELEASE_DOSSIER_V0_5_0.md)
- [Release v0.6.0 Benchmark & Verification Dossier](docs/benchmarks/RELEASE_DOSSIER_V0_6_0.md)
- [Release v0.7.0 Benchmark & Verification Dossier](docs/benchmarks/RELEASE_DOSSIER_V0_7_0.md)
- [XR-AgentBench Phase 2: Skill, MCP & Multi-Tier Evaluation](docs/benchmarks/AGENT_AB_PHASE2_SKILL_MCP.md)
- [XR-AgentBench Case Study (T09): Standalone Nelder-Mead & Niche MLE](docs/benchmarks/AGENT_AB_CASE_STUDY_NELDER_MEAD.md)
- [XR-AgentBench v0.5.0: Scientific Ergonomics (`T01`–`T10`)](docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md)
- [ADR-005: Gradual Contracts, Kahan-SIMD8 & Bidirectional R Bridge](docs/ADR-005-gradual-contracts-and-native-simd.md)
- [ADR-006: Scientific Computing Ergonomics v0.5.0](docs/ADR-006-scientific-ergonomics-v050.md)
- [ADR-007: `xr-doc` 4-Layer Documentation, `.xrmd` & `pkgdown` Site Stack](docs/ADR-007-xr-doc-literate-and-site-stack.md)
- [Roadmap v0.4.0 (Issues #35–#39)](docs/roadmap/XR_V0_4_0_GRADUAL_CONTRACTS_ROADMAP.md)
- [4-Way Optimizer & XRAN Package Manager Benchmark](docs/benchmarks/XRAN_UCMINF_4WAY_BENCHMARK.md)

## Installation (60-Second Prebuilt, R Wrapper, GitHub Action, or Source)

```bash
# Unix (Linux x86_64 / macOS arm64) — 1-line SHA-256 verified install
curl -fsSL https://alrobles.github.io/xr/install.sh | sh
```

```powershell
# Windows (PowerShell, non-admin) — 1-line SHA-256 verified install
irm https://alrobles.github.io/xr/install.ps1 | iex
```

```r
# Pure-R wrapper package (0% libR FFI, r-universe / CRAN compatible)
install.packages("xr", repos = "https://alrobles.r-universe.dev")
xr::install_xr()
xr::xr_check("path/to/pkg")
```

```yaml
# GitHub Actions CI for any R / CRAN package (< 5 s)
- uses: alrobles/xr@v0.7.0
  with:
    path: "."
```

Or install Rust (`cargo >= 1.89`) and build from source:

```bash
# Unix (Linux / macOS bash or zsh)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y && source "$HOME/.cargo/env"
cargo build --release --locked -p xr-cli -p xr-worker
```

```powershell
# Windows (PowerShell)
winget install --id Rustlang.Rustup -e --source winget
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release --locked -p xr-cli -p xr-worker
```

## Quickstart (`v0.7.0`)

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

## Author

**Angel Luis Robles Fernandez**
