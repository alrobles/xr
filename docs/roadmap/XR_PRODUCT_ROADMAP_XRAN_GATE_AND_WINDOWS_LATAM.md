# Hoja de Ruta de Producto `xr` + `xrcs` + `XRAN`, Puerta Estricta Agéntica y Expansión a Windows

Síntesis ejecutiva de las **3 rondas del foro multiagente (`DiDAL`, 9 asientos US-only)** (`Run IDs`: `f44c6fc631a2`, `f83c45874aaf`, `838e34984cc5`).

---

## 1. Hoja de Ruta del Producto (`xr v0.3.0 -> v0.5.0`)

### A. `xr v0.3.0` — Ergonomía Agéntica y Precisión del Compilador (Mayor ROI inmediato)
1. **Unión de alcance `phi-join` en `if/else` y `for` (`crates/xr-types/src/checker.rs`):** Fusionar bindings definidos en ambas ramas para eliminar la mayoría de falsos positivos `XR0301`.
2. **Verificador Estático `.Call` / `src/init.c` (`XR0505`):** Parsear `R_CallMethodDef[]` y `useDynLib` en `NAMESPACE` para validar existencia y **aridad exacta** en tiempo de compilación, evitando `segfaults` en runtime.
3. **Desbloqueo del `28.6%` (`8/28`) de paquetes R:** Soportar re-exports en `NAMESPACE` (`XR0502`), `requireNamespace(ident)` (`XR0503`) y estrechamiento controlado / diagnóstico guiado para `if (n)` (`XR0101`).
4. **Unificación CLI (`--deny-warnings`):** `xr check <script.xr>` debe comportarse igual que `xr check <pkg>` y `xr run` (solo falla ante `Severity::Error` salvo `--deny-warnings`).
5. **Autofix `MachineApplicable` para `:` / `->` -> `<:`:** Permitir que agentes y editores corrijan anotaciones en 1 turno.

### B. `xr v0.4.0` — Romper el Techo `1.00x R` en Runtime
1. **`xr run --daemon`:** Reutilizar `xr-worker` persistente con dispositivo gráfico `lazy` (sin abrir Cairo `svg()` por defecto), amortizando los `~96–150 ms` de arranque frío de `Rscript`.
2. **Lowering Vectorizado Sin Asignaciones (`!na`):** Reescribir patrones de dominio (`softplus`, `plogis`, `pmax.int`) evitando triple asignación de `ifelse()` (ganancia medida `1.49x` en `W1` R puro).
3. **Bloques `@native` -> Rust `XPtr` + Layout Contiguo:** Compilar funciones numéricas tipadas de `.xr` a kernels Rust `XPtr` (siguiendo el hallazgo `W3a` de `2.10x` al combinar hoisting + `std` math + layout contiguo por sitio).

---

## 2. Puerta Estricta de Envío a `XRAN` (Agéntica + Firma Humana Final)

Para superar el rigor de CRAN evitando que código roto o inseguro entre al índice público, el foro consensuó reemplazar el envío directo por una **máquina de estados de 6 etapas (`S0 -> S5`)**:

1. **`S0_SUBMITTED -> S1_QUARANTINED` (`POST /api/v1/submissions`):**
   - El paquete entra a `quarantine/<uuid>/`, **invisible** para `index.json` y `/src/contrib/PACKAGES`.
2. **`S2_AUTO_GATED` (Compuertas Deterministas `D0` — cero intervención humana):**
   - **Cero binarios infiltrados:** Rechaza `.dll`, `.so`, `.dylib`, `.exe`, `.o`, `.a` en tarballs fuente.
   - **Compilación y tipos:** `xr check --deny-warnings` + `XR0505` (`.Call` vs `src/init.c`) + detección física de `src/` imponiendo `NeedsCompilation: yes`.
   - **Paridad de stubs:** Regenera `inst/stubs/<pkg>.d.xr` dentro de la sandbox y verifica igualdad SHA-256 exacta.
   - **ADR-003 PE/ELF (`llvm-readobj` / `nm`):** `0% libR / R.dll` en herramientas del toolchain; `panic = "abort"` y cero DLLs sueltas de Rtools44 en extensiones Rust.
   - **`R CMD check --as-cran`:** En Linux y Windows (`windows-latest`), produciendo además el `.zip` precompilado para `/bin/windows/contrib/{r_minor}/`.
3. **`S3_MULTIAGENT_AUDITED` (Panel Adversarial Cross-Engine):**
   - Dos o más agentes independientes (`Autor != Verificador`, familias distintas `agy` / `devin` / `muse`) auditan seguridad FFI (`R_alloc`, `MAYBE_REFERENCED`), estabilidad numérica (`NaN`/`Inf`), licencias y exclusión de paquetes restringidos por política, emitiendo `xran.review.v1.json` enlazado al `sha256` exacto. Cualquier veto bloquea el avance.
4. **`S4_AWAITING_HUMAN_ED25519` -> `S5_PUBLISHED`:**
   - El humano solo revisa el resumen consolidado y aplica la **firma criptográfica offline Ed25519** sobre `PromotionManifestV1` (después de cualquier firma Authenticode de Windows). Solo entonces `xran` promueve atómicamente al índice público y genera `PACKAGES.gz`.

---

## 3. Síntesis de Expansión a Windows y Comunidad Científica en Latinoamérica

- **Factibilidad técnica (~90% listo en arquitectura base):** Al mantener `ADR-003` (`0% libR / R.dll` en `xr.exe` y `xrcs.exe`) y usar un servidor local `Axum` + ventana chromeless (`msedge.exe --app`, presente por defecto en Windows 10/11), `xr-code-studio` no sufre los dolores clásicos de enlazar `R.dll` ni WebKit pesado.
- **Fase 1 ya iniciada en código:**
  - `xr-devel`: `crates/xr-worker/src/r_locator.rs` (descubrimiento automático de `Rscript.exe` en `XR_RSCRIPT`, `PATH`, Registro `HKCU/HKLM\Software\R-core\R`, `Program Files` y `LOCALAPPDATA` con orden semver y rutas UTF-8 con tildes como `María José`), whitelist Win32 UCRT/WinSock tras `env_clear()`, cancelación `taskkill /PID /T /F`, limpieza de prefijo `\\?\` en `.libPaths()`, y `LOCALAPPDATA` en `default_cas_dir()`.
  - `xr-code-studio-devel`: `crates/xrcs-cli/src/desktop.rs` (`msedge.exe` / `chrome.exe` / `cmd /C start`, perfil fuera de `project_root` en `%LOCALAPPDATA%\xrcs\profiles`), instalador Inno Setup per-user (`PrivilegesRequired=lowest`, inglés por defecto con español seleccionable, asociaciones `.xr`/`.xrproj`), script `package-windows.ps1` con chequeo `0% R.dll` y workflow `.github/workflows/windows-installer.yml`.
  - `xran-devel`: endpoints `/bin/windows/contrib/{r_minor}/PACKAGES`, `PACKAGES.gz` y `{pkg}_{ver}.zip` validados para eliminar el requisito de `Rtools44` / `rustc` en computadoras de estudiantes e investigadores en Latinoamérica.
