# Brief Base para Auditoría Red-Team de 14 Asientos (`Extended R`)

## 1. Inventario Real de Código a Auditar
- **`xr-devel` (`11` crates · `13,989` LOC Rust):** compilador gradual (`xr-syntax`, `xr-hir`, `xr-types`, `xr-diagnostic`), transpilador (`xr-transpile`), gestor `uv`-for-`xr` (`xr-pkg`), worker (`xr-worker`), `xr-mcp`, `xr-stubgen`, `xr-cli`.
- **`xr-code-studio-devel` (`6` crates · `11,298` LOC Rust):** `xrcs-core`, `xrcs-harness` (worktrees, HITL, auditoría SHA-256), `xrcs-daemon` (UI web 4 cuadrantes `EN`/`ES`), `xrcs-tui`, `xrcs-cli`, `packaging/windows/` (`.iss` + `.ps1` + `.workflow.yml`).
- **`xran-devel` (`1,388` LOC Rust + `22` tarballs semilla):** registro dual `/api/v1/*` + `/src/contrib/PACKAGES.gz` + rutas vacías `/bin/windows/contrib/{4.4,4.5}/`.
- **`ucminfrust-devel` (`1,709` LOC Rust `#![no_std]` + C `.Call`):** optimizador BFGS/Wolfe sin `Rcpp.so`.

## 2. Reglas Estrictas de Evaluación Red-Team (Cero Autocomplacencia)
La autoevaluación previa marcó **`77 / 100`**. Tu trabajo es **desafiar esa cifra inspeccionando código fuente real**:
1. **Cero crédito por documentos Markdown sin código ejecutable:** si una capacidad solo existe en `docs/*.md` o como plantilla no corrida en CI (p.ej. cuarentena XRAN `S0->S5`, Ed25519, `@native -> XPtr`, `windows-latest`), califícala como **no implementada (`0–3`)**.
2. **Escala dura v1.0:**
   - `0–3`: Ausente, roto o solo diseño en papel.
   - `4–5`: Prototipo parcial con bugs estructurales, sin verificación en el SO objetivo o con brechas graves de UX/seguridad.
   - `6–7`: MVP funcional verificado en Linux, con limitaciones claras que impiden adopción en producción.
   - `8–9`: Endurecido, verificado en CI multiplataforma, con ventaja medible y probada sobre alternativas (`R`/`RStudio`/`CRAN`).
   - `10`: Referencia de producción `v1.0`.
3. **Cita archivos y líneas exactas** (`crates/...`, `src/...`) para cada objeción o fortaleza.
