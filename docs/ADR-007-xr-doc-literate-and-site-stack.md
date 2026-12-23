# ADR-007: `xr-doc` — 4-Layer Documentation, Executable Markdown & `pkgdown` Site Stack (v0.6.0)

**Author:** Angel Luis Robles Fernandez  
**Status:** Accepted (`v0.6.0`)  
**Clean-Room Boundary (`ADR-003`):** `0% libR` in `crates/xr-doc` and `xr`; optional chunk evaluation via out-of-process `xr-worker`.

## Context
In classic R, documenting a package and publishing its website requires four external tools (`roxygen2` + `knitr` + `rmarkdown`/Pandoc + `pkgdown`). `crates/xr-doc` unifies all four layers into a single MIT-licensed crate inside the `xr` binary with zero new dependencies in `Cargo.toml`:

1. **Layer 1 (`roxygen` + `.Rd`):** merges `#'` comments with gradual types, `# @requires` / `# @ensures` contracts, and `# @native` telemetry (`Kahan-SIMD8`, `guard_tier`) to generate `R CMD check --as-cran` compliant `man/*.Rd` files and `DocTopic` metadata.
2. **Layer 2 (`literate` `.xrmd` / `.Rmd` / `.qmd`):**
   - `xr check` statically validates all chained ```` ```{xr} ```` blocks while preserving exact Markdown line/column offsets (`0% libR`, `< 10 ms`).
   - `xr transpile --pure-r` donates `.xrmd` -> standard zero-residue `.Rmd`.
   - `xr doc render` executes chunks in `xr-worker`, captures `stdout`, and embeds plots as pure vector SVG (`pdf_svg`).
3. **Layer 3 (`markdown` + `highlight`):** pure-Rust GFM + KaTeX renderer with interactive dual-tab code cards (`Extended R (.xr)` ↔ `Pure R (--pure-r)`).
4. **Layer 4 (`site`):** `xr site build` generates trilingual (`EN` | `ES` | `PT`) `pkgdown`-style static websites (Home, Manual, Reference, Articles, News, per-locale `assets/search.json`, `llms.txt`, `llms-full.txt`) for both `.xr`/R packages and the official `xr` compiler site.
