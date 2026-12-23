# ADR-007: `xr-doc` — Pilha de Documentação, Markdown Executável e Site `pkgdown` (v0.6.0)

**Autor:** Angel Luis Robles Fernandez  
**Status:** Aprovado (`v0.6.0`)  
**Fronteira Clean-Room (`ADR-003`):** `0% libR` em `crates/xr-doc` e `xr`; avaliação opcional de chunks via `xr-worker` fora de processo.

## Contexto
No R clássico, documentar um pacote e publicar seu site requer quatro ferramentas externas (`roxygen2` + `knitr` + `rmarkdown`/Pandoc + `pkgdown`). `crates/xr-doc` unifica as quatro camadas em um único crate MIT dentro do binário `xr`, sem novas dependências no `Cargo.toml`:

1. **Camada 1 (`roxygen` + `.Rd`):** funde comentários `#'` com tipos graduais, `# @requires` / `# @ensures` e telemetria `# @native` (`Kahan-SIMD8`, `guard_tier`) para gerar `man/*.Rd` compatíveis com `R CMD check --as-cran` e metadados `DocTopic`.
2. **Camada 2 (`literate` `.xrmd` / `.Rmd` / `.qmd`):**
   - `xr check` valida estaticamente todos os blocos ```` ```{xr} ```` encadeados preservando linha/coluna exata do Markdown (`0% libR`, `< 10 ms`).
   - `xr transpile --pure-r` doa `.xrmd` -> `.Rmd` padrão zero-resíduo.
   - `xr doc render` executa os chunks no `xr-worker`, captura `stdout` e incorpora gráficos como SVG vetorial puro (`pdf_svg`).
3. **Camada 3 (`markdown` + `highlight`):** renderizador GFM + KaTeX em Rust puro com cartões de código duais interativos (`Extended R (.xr)` ↔ `Pure R (--pure-r)`).
4. **Camada 4 (`site`):** `xr site build` gera sites estáticos estilo `pkgdown` (Home, Get Started, Manual, Reference, Articles, News, `assets/search.json`, `llms.txt`, `llms-full.txt`) tanto para pacotes `.xr`/R quanto para o site oficial do compilador `xr`.
