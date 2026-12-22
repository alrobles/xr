# Extended R (`xr`) — Reporte de Validación Post-E9

- **Baseline de auditoría:** Re-auditoría Red-Team Post-E5 (`Run ID: 7d2ca9db0bc6`, `49.29 ± 5.77 / 100` F2, `14/14 major_revision`)
- **Plan de mitigación ejecutado:** Sprints E6–E9 ([XR_REDTEAM_POST_E5_MITIGATION_PLAN.md](XR_REDTEAM_POST_E5_MITIGATION_PLAN.md)) + remediación pre-release Post-E9
- **Versiones de corte:** `xr v0.3.0` (`xr-devel` → `alrobles/xr`) · `xran v0.2.0` · `xr-code-studio v0.2.0` · `ucminfrust v0.2.0` · `ucminfrust-xr v0.2.0`

---

## 1. Cierre de Bloqueantes P0 / P1 (Sprints E6–E9)

| Sprint | Repositorio | Mitigaciones Verificadas |
|---|---|---|
| **E6** | `ucminfrust(-devel)` & `ucminfrust-xr(-devel)` | Fórmula única `7*n + 2*nn`, validación `has_invh` + Cholesky NaN-safe, trampa CPU inline en `#[panic_handler]` (cero `longjmp`), `R CMD check --as-cran --no-manual` con `0 errors, 0 warnings`. |
| **E7** | `xran(-devel)` | Sandbox `S2` (`bwrap` + filtro de macros + rechazo de binarios infiltrados), cierre de `POST /api/v1/publish`, tokens por rol `S0→S5`, firmas Ed25519 persistidas y test `win.binary` compilado en CI. |
| **E8** | `xr(-devel)` | Conversor puro Rust `pdf_uncompressed_to_svg` (vector SVG real sin `pdf-fallback`), `@native` con bounds checks y `prebuilt/<target_id>/`, `ed25519-dalek` en `xr-pkg`, lattice 3-estados `XR0301`/`XR0307`, `xr lsp`, `--format agent-json` en runtime, y `release.yml` 3-OS. |
| **E9** | `xr-code-studio(-devel)` | Pins `xr-*` sincronizados, `HitlMode::WebApprovalQueue` y `ScientificAuditLedger`/sandbox *fail-closed*, `release.yml` + instalador Windows Inno Setup sin privilegios admin. |

---

## 2. Remediaciones Pre-Release Post-E9

1. **Higiene de rutas en `xr-devel`:** Eliminado `benchmarks/ucminf_4way_poc/__pycache__/run_4way_bench.cpython-312.pyc` del índice Git y añadida regla `*.pyc` en `.gitignore`.
2. **Regla `<= 800 LOC` en `xr-devel`:**
   - `crates/xr-worker/src/pdf_svg.rs` (`1,079 LOC`) dividido en `pdf_svg.rs` (`497 LOC`) + `pdf_svg_render.rs` (`550 LOC`).
   - `crates/xr-types/src/checker.rs` (`845 LOC`) dividido en `checker.rs` (`689 LOC`) + `checker_flow.rs` (`157 LOC`).
3. **Regla `<= 800 LOC` en `xran-devel`:** `src/store.rs` (`878 LOC`) dividido en `store.rs` (`574 LOC`) + `archive_inspect.rs` (`310 LOC`).
4. **CI Windows en `xr-code-studio-devel`:** Eliminado `use std::fs;` sin uso en `crates/xrcs-harness/src/cli_model.rs` (causa de fallo `clippy -D warnings` en `windows-latest` en el run `49751370401`), usando `std::fs::set_permissions` dentro del bloque `#[cfg(unix)]`.

---

## 3. Verificación Empírica Local (Post-E9)

- **Cargo `fmt`, `clippy -D warnings` y `test --workspace`:** Verde en `xr-devel` (221 passed, 0 failed), `xran-devel`, `xr-code-studio-devel`, `ucminfrust-devel` y `ucminfrust-xr-devel`.
- **Frontera GPL (`ADR-003`):** `cargo deny check` (`advisories ok, bans ok, licenses ok, sources ok`) y `nm -D target/release/xr` / `target/release/xr-worker` con **`0` símbolos `libR`**.
- **Auditoría `<= 800 LOC` e higiene de rutas:** `0` archivos `.rs` no vendorizados `> 800 LOC` y `0` coincidencias de rutas locales en los 5 repositorios `-devel`.
- **Validación sobre paquetes Factory reales (`./target/release/xr check --timings`):**
  - `xsdm`: **`0` errores** (`total = 130.3 ms`; solo advertencias `XR0307` de inicialización condicional).
  - `xnicher`: **`10` errores `XR0301`** únicamente por el pronombre tidy-eval `.data` dentro de `ggplot2::aes(...)` en `R/geom_xnicher.R` (`total = 230.4 ms`), más advertencias `XR0307`/`XR0408` (hallazgo registrado para soporte futuro de pronombres `rlang::.data` en `aes()`).
- **`R CMD check --as-cran --no-manual`:** `ucminfrust` (`Status: 2 NOTEs`, `0` errores, `0` warnings) y `ucminfrust.xr` transpilado con `xr build --cran` (`Status: 2 NOTEs`, `0` errores, `0` warnings).
