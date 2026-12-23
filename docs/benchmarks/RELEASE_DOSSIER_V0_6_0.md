# `xr` v0.6.0 — Release Dossier: 4-Layer `xr-doc` Stack, Trilingual `pkgdown` Site & `xr-worker` IPC Docs

- **Release Version:** `v0.6.0` (`MIT`, `ADR-003`: `0% libR` in static compiler, CLI, `xr-doc`, and `xr-worker` binary linkage)
- **Author:** Angel Luis Robles Fernandez
- **Public Target:** `https://github.com/alrobles/xr` · **GitHub Pages:** `https://alrobles.github.io/xr/`

---

## 1. Unified 4-Layer Documentation Stack (`crates/xr-doc`, `ADR-007`)

Zero external R/Pandoc dependencies (`roxygen2`, `knitr`, `rmarkdown`, `pkgdown` replaced by pure-Rust MIT modules):

1. **Layer 1 (`roxygen` -> CRAN `man/*.Rd`):** `xr doc rd` merges `#'` Roxygen blocks with `.xr` gradual types, `# @requires`/`# @ensures` contracts, `# @native` SIMD telemetry (`Kahan-SIMD8`, `guard_tier`), and `--pure-r` examples, passing `tools::checkRd`.
2. **Layer 2 (Executable `.xrmd` / `.Rmd` / `.qmd`):**
   - `xr check` validates `.xrmd` chunks statically with byte-preserving masking (`0% libR`).
   - `xr transpile --pure-r file.xrmd` donates `.xrmd` -> zero-residue `.Rmd`.
   - `xr doc render` evaluates chunks in `xr-worker`, supports `error = TRUE`, and embeds pure-vector `<svg>` plots (`pdf_svg`).
3. **Layer 3 (`markdown` + `highlight`):** pure-Rust GFM renderer with KaTeX math, GitHub alerts, TOC anchors, and interactive dual-tab `Extended R (.xr)` ↔ `Pure R (--pure-r)` code cards.
4. **Layer 4 (`site` + `site_deploy`):**
   - `xr site build` generates trilingual (`EN` | `ES` | `PT`) `pkgdown`-style websites, per-locale `assets/search.json`, `llms.txt`, `llms-full.txt`, and `.nojekyll`.
   - `xr site init-pages [--enable]` scaffolds `.github/workflows/pages.yml` and enables GitHub Pages (`build_type=workflow`, equivalent to `usethis::use_pkgdown_github_pages()`).
   - `xr site deploy [--branch gh-pages]` builds and pushes to an orphan `gh-pages` branch via an isolated temporary `git worktree` (equivalent to `pkgdown::deploy_to_branch()`).

---

## 2. Canonical English Docs, Trilingual `EN | ES | PT` Toggle & `libR` Traps Deep-Dive

- Converted canonical `README.md`, `docs/MANUAL.md` (9 chapters), ADRs, benchmarks, and `.xrmd` vignettes to English, with localized Spanish (`docs/i18n/es/`, `vignettes/i18n/es/`) and Portuguese (`docs/i18n/pt/`, `vignettes/i18n/pt/`) overrides wired to the navbar `EN | ES | PT` switcher.
- Published [`docs/XR_WORKER_IPC_AND_LIBR_TRAPS.md`](../XR_WORKER_IPC_AND_LIBR_TRAPS.md) (and `reference/worker-ipc-traps.html` in EN/ES/PT) documenting how `xr-worker` isolates `longjmp`/`Rf_error`, `SIGSEGV`, lock-free `SIGINT`, and `PROMSXP` lazy promises over hex-framed stdio IPC.
- Hardened `air_r_parser` (`crates/xr-syntax/vendor/air_r_parser/src/syntax/xr_types.rs`) progress guards on malformed turbofish/generic/DataFrame type argument lists (`0::<\0`, `Vec<1>`, `DataFrame<{1}>`).
- **v0.6.1 Patch:** Replaced legacy `ATTRIB`/`OBJECT`/`IS_S4_OBJECT` macros in `xr_native_shim.c` with R 4.5+ CRAN-compliant `Rf_isObject`, `Rf_isS4`, `ANY_ATTRIB`, and `R_mapAttrib` (guarded by `<Rversion.h>`), and added complete Unix (`bash`/`zsh`) + Windows (`PowerShell`) `rustup`/`cargo` and prebuilt installation guides.
