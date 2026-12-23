# ADR-007: `xr-doc` — Pila de Documentación, Markdown Ejecutable y Sitio `pkgdown` (v0.6.0)

**Autor:** Angel Luis Robles Fernandez  
**Estado:** Aprobado (`v0.6.0`)  
**Frontera Clean-Room (`ADR-003`):** `0% libR` en `crates/xr-doc` y `xr`; evaluación opcional de chunks vía `xr-worker` fuera de proceso.

## Contexto
En R clásico, documentar un paquete y publicar su sitio web requiere cuatro herramientas externas (`roxygen2` + `knitr` + `rmarkdown`/Pandoc + `pkgdown`). `crates/xr-doc` unifica las cuatro capas en un único crate MIT dentro del binario `xr`, sin dependencias nuevas en `Cargo.toml`:

1. **Capa 1 (`roxygen` + `.Rd`):** fusiona comentarios `#'` con tipos graduales, `# @requires` / `# @ensures` y telemetría `# @native` (`Kahan-SIMD8`, `guard_tier`) para generar `man/*.Rd` compatibles con `R CMD check --as-cran` y metadatos `DocTopic`.
2. **Capa 2 (`literate` `.xrmd` / `.Rmd` / `.qmd`):**
   - `xr check` valida estáticamente todos los bloques ```` ```{xr} ```` encadenados preservando línea/columna exacta del Markdown (`0% libR`, `< 10 ms`).
   - `xr transpile --pure-r` dona `.xrmd` -> `.Rmd` estándar cero-residuo.
   - `xr doc render` ejecuta los chunks en `xr-worker`, captura `stdout` y embebe gráficas como SVG vectorial puro (`pdf_svg`).
3. **Capa 3 (`markdown` + `highlight`):** renderizador GFM + KaTeX en Rust puro con tarjetas de código duales interactivas (`Extended R (.xr)` ↔ `Pure R (--pure-r)`).
4. **Capa 4 (`site`):** `xr site build` genera sitios estáticos estilo `pkgdown` (Home, Get Started, Manual, Reference, Articles, News, `assets/search.json`, `llms.txt`, `llms-full.txt`) tanto para paquetes `.xr`/R como para el sitio oficial del compilador `xr`.
