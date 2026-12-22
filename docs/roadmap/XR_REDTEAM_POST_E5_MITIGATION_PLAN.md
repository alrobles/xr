# Extended R (`xr`) — Plan Maestro de Mitigación Post-E5 (Sprints E6–E9)

- **Auditoría detonante:** `Run ID: 7d2ca9db0bc6` (`49.29 ± 5.77 / 100` F2, `14/14 major_revision`, `0 reject`)
- **Baseline previo:** `Run ID: 53fe25fe6d14` (`37.02 ± 2.55 / 100` F2)
- **Política de CI:** Los repositorios privados `*-devel` conservan la guarda `if: ${{ !github.event.repository.private || vars.ENABLE_PRIVATE_HOSTED_CI == 'true' }}`, mientras que los espejos públicos (`alrobles/ucminfrust`, `alrobles/ucminfrust-xr`, `alrobles/xran`, `alrobles/xr`, `alrobles/xr-code-studio`) ejecutan CI completa en 3 OS (`ubuntu-latest`, `macos-latest`, `windows-latest`) en cada push/PR.

---

## Orden Topológico de Ejecución

### Sprint E6 — `ucminfrust(-devel)` & `ucminfrust-xr(-devel)` (Gate `G-E6`)
- **Alcance:** Se mantiene congelada la familia algorítmica (unconstrained BFGS) documentada en `README.md`.
- **Mitigaciones:**
  1. Unificar la fórmula de workspace en `core::required_work_len(n) = 7*n + 2*nn` (`core.rs`, `lib.rs`, `init.c`, `rev_comm.rs`).
  2. Validar `ctrl.has_invh` con `check_invh_pd` y comparación NaN-safe (`!(a[kk] > 0.0)` / `is_finite()`) en `spchol` (`blas.rs`).
  3. Eliminar `ucminfrust_c_panic` (`Rf_error` `longjmp` desde `#[panic_handler]` bajo `panic=abort`) usando trampa de CPU inline (`ud2` / `brk #0x1`) y añadiendo guards de punteros nulos / dimensiones (`UcminfXptrWrap.expected_n`) en `lib.rs` e `init.c`.
  4. Añadir `cargo fmt --check`, tests diferenciales (`invhessian_lt` PD / no-PD / `NaN`, dimension mismatch `xptr`), y `R CMD check --as-cran --no-manual` en los 3 OS para `ucminfrust-devel` y `ucminfrust-xr-devel`.

### Sprint E7 — `xran-devel` → `alrobles/xran` (Gate `G-E7`)
- **Mitigaciones:**
  1. Endurecer S2 (`native_s2.rs`, `store.rs`, `Dockerfile`): rechazar `.so`/`.dll`/`.dylib`/`.exe`/`.o`/`.a` en tarballs fuente; bloquear `include_bytes!`/`include_str!`/`include!`/`env!`/`asm!`/`std::`/`#[link` tras limpiar comentarios; ejecutar `rustc --edition=2024` con `env_clear()`, timeout de 15s, `spawn_blocking` y sandbox `bwrap` cuando esté disponible; fallar cerrado si falta `rustc` (`allow_uncompiled_s2 = false`); incluir `rustc` + `bubblewrap` en `Dockerfile`; usar rutas `prebuilt/<target_id>/libxr_native_kernels.a` por OS/ARCH/ABI.
  2. Alinear `tree_sha256` en `store.rs` con `xr-pkg/src/cas.rs` (`"{rel}\0{size}\0{digest}\n"`).
  3. Cerrar `POST /api/v1/publish` por defecto (`allow_direct_publish = false`, `403 FORBIDDEN`), separar tokens por rol (`XRAN_SUBMIT_TOKEN`, `XRAN_AUDITOR_TOKEN`, `XRAN_APPROVER_TOKEN`) con `constant_time_eq` basado en SHA-256, exigir `>= 2` familias distintas en S3 y proteger `GET /api/v1/submissions/{id}`.
  4. Persistir `signer_pubkey_hex`, `signature_hex`, `signing_payload`, `audit_sha256` en `SubmissionRecord`, `index.json`, `windows_index.json`, `PACKAGES[.gz]` y headers HTTP, validando firmas Ed25519 + PE hygiene en `/api/v1/publish/windows/{r_minor}`.
  5. Corregir `write_atomic_bytes` (sufijo único + `fsync`), lock de `submissions`, eliminación de clobber pre-lock en `ingest_*`, limpieza de `quarantine/`, reconstrucción de `seed-packages/ucminfrust.xr_0.1.0.tar.gz`, y E2E `win.binary` compilado en CI + `cargo fmt --check`.

### Sprint E8 — `xr-devel` → `alrobles/xr` (Gate `G-E8`)
- **Mitigaciones:**
  1. **SVG Vectorial Real en Windows / macOS headless (`xr-worker/src/pdf_svg.rs`, `session.rs`, `pkg_cmd.rs`):** conversor puro Rust `pdf_uncompressed_to_svg` para `grDevices::pdf(..., compress=FALSE, colormodel="rgb", useKerning=FALSE, useDingbats=FALSE)` (Tier 3 tras `svglite` y Cairo non-Windows), eliminando por completo `data-xr-device="pdf-fallback"` y endureciendo los gates CI para exigir `<path`/`<polyline`/`<circle`.
  2. **`@native` (`native_emit.rs`, `native_lower.rs`, `cran.rs`, `xr-diagnostic`):** trampa CPU inline en `#[panic_handler]`, bounds checks en slices (`return -2`), acumulación multi-archivo en `cran.rs`, rutas `prebuilt/<target_id>/`, `C_xr_native_backend_kind`, deduplicación de `XR0405`, y `x86_64-pc-windows-gnu` en `ci.yml`.
  3. **Cliente `xr-pkg` Ed25519:** `ed25519-dalek` en `XrLockfile::validate()` y `XranClient::download_into_cas` (verificando firma + `tree_sha256`).
  4. **Compilador & DX (`xr-types`, `xr-mcp`, `xr-cli`):** lattice de 3 estados (`Defined`/`MaybeUndefined`/`Undefined` con warning `XR0307`), `G-E2` con `>= 120` mutantes AST estructurales únicos (`wilson_lower_95 >= 0.95`), corpus de 28 paquetes vendorizado en CI sin skip, `#line` + `keep.source = TRUE` + `--format agent-json` en `xr run`/`lint`/`build`, y subcomando `xr lsp`.
  5. **Benchmarks & Release:** reconciliación empírica de `G-E5` (multi-kernel `N in {1e4, 1e5, 3e5}` + JSON archivado en `benchmarks/native_kernels/results_post_e8.json`) y 4-way benchmark contra `ucminfrust` E6 (`results_summary.json` + addendum en roadmap), `rust-version = "1.89"`, `cargo fmt --check`, y `.github/workflows/release.yml`.

### Sprint E9 — `xr-code-studio-devel` → `alrobles/xr-code-studio` (Gate `G-E9`)
- **Mitigaciones:**
  1. Actualizar los 8 pins `xr-*` en `Cargo.toml` al SHA público post-E8 de `alrobles/xr`, regenerar `Cargo.lock`, añadir `check-pin-parity` y `cargo fmt --check` a `ci.yml`, y test de integración `@native` + SVG vectorial real.
  2. Endurecer `xrcs-harness` & `xrcs-daemon`: `HitlMode::WebApprovalQueue` por defecto, `ScientificAuditLedger::append` & `seal_decision` fail-closed, `mutated_files_sha256` por archivo mutado, bloqueo de symlinks y `.xr-harness`/`.git` en `ensure_contained_path`, rollback atómico en `promote_sandbox`, `TempDir` `0o700` por turno en `cli_model.rs` sin `--respect-workspace-trust false`, y `daemon_auth.json` atómico `0o600` + `.xr-harness/` en `.gitignore`.
  3. Activar `.github/workflows/release.yml` para construir el instalador Inno Setup de Windows contra el pin público de `alrobles/xr` y ejecutar smoke test de instalación silenciosa sin privilegios admin en `windows-latest`; hacer `G-E4` fail-closed en CI (`node` + tokenizer `xr`).
  4. Sincronización final de los 10 repositorios en los 4 nodos KU (`reumanlab`, `reumanlab-alpha`, `reumanlab-gamma`, `reumanlab-delta`).
