# Contexto Técnico de Auditoría: Puerta Agéntica XRAN, Integración Windows y Estrategia LATAM

Este documento resume el estado técnico actual observado directamente en `xr-devel`, `xr-code-studio-devel` (`xrcs`), y `xran-devel` para las Rondas 1–3 del foro multiagente.

## 1. Estado de `XRAN` (`xran-devel`)
- `POST /api/v1/publish` acepta tarballs `.tar.gz` directamente con `Bearer` token único y los ingesta vía `RegistryStore::ingest_tarball_bytes` al índice público.
- No existe aún una zona de cuarentena (`quarantine` / `submissions`), ni compuertas automáticas de verificación previa, ni panel de revisión multiagente, ni firma criptográfica Ed25519 humana final antes de promover al índice público.
- `xran-devel/src/routes.rs` sirve actualmente `/src/contrib/PACKAGES`, `/src/contrib/PACKAGES.gz` y `/src/contrib/{filename}` (CRAN source), pero NO sirve rutas de binarios precompilados de Windows (`/bin/windows/contrib/{r_minor}/PACKAGES[.gz]` y `.zip`).

## 2. Brechas Concretas para Windows en `xr-devel` y `xr-code-studio-devel`
1. **`Rscript.exe` sin `PATH` (`crates/xr-worker/src/session.rs`):** `find_rscript_bin()` solo busca `"Rscript"` en `PATH`. En Windows, el instalador oficial de CRAN (`R-4.x.x-win.exe`) NO agrega `Rscript.exe` al `PATH` por defecto; instala en `C:\Program Files\R\R-4.x.x\bin\x64\Rscript.exe` o `%LOCALAPPDATA%\Programs\R\R-4.x.x\bin\x64\Rscript.exe` y registra `HKLM`/`HKCU\Software\R-core\R`.
2. **`Command::env_clear()` en Windows (`crates/xr-worker/src/session.rs`):** Solo preserva `PATH`, `HOME`, `TMPDIR`, `LANG`, `LC_ALL`. En Windows, limpiar `SystemRoot`, `WINDIR`, `USERPROFILE`, `LOCALAPPDATA`, `APPDATA`, `TEMP`, `TMP`, `COMSPEC`, `SYSTEMDRIVE` provoca fallos de inicialización UCRT/WinSock (`Rscript.exe` y DLLs nativas).
3. **Interrupción de worker (`crates/xr-worker/src/session.rs`):** `WorkerControlHandle` usa `kill -s INT` en Unix y retorna `Ok(false)` en `#[cfg(not(unix))]` — no hay cancelación/terminación en Windows (`taskkill` / Job Object).
4. **Rutas Windows en `xr run` y CAS (`crates/xr-cli/src/pkg_cmd.rs`, `crates/xr-pkg/src/registry.rs`):** `default_cas_dir()` depende de `HOME` (ausente por defecto en Windows, donde existe `LOCALAPPDATA`/`USERPROFILE`), y `.libPaths(...)` requiere `/` en vez de `\` sin escapes rotos.
5. **Desktop Shell `xrcs desktop` (`crates/xrcs-cli/src/desktop.rs`):** `detect_launcher()` solo busca binarios Unix (`google-chrome`, `chromium`, `firefox`, `xdg-open`), `build_launcher_command()` borra variables de entorno Windows tras `env_clear()`, y `write_desktop_entry()` solo escribe `.desktop` XDG. En Windows 10/11, `msedge.exe` viene preinstalado en el 100% de los equipos y soporta `--app=http://127.0.0.1:<port>/`.
6. **Permisos CAS (`crates/xr-pkg/src/cas.rs`):** `0444`/`0555` Unix vs atributos/ACL de Windows.
7. **Instalador y Fricción LATAM:** Sin instalador per-user (sin permisos de administrador para laboratorios universitarios), sin soporte para rutas UTF-8 con acentos/espacios (`C:\Users\María José\...`), sin binarios `.zip` en `XRAN` (obligaría a instalar `Rtools44` + `rustc` de ~3 GB), y sin modo semilla offline/USB para aulas con baja conectividad.
