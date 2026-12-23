# Release Dossier — `xr v0.7.0` (Zero-Friction Distribution, S3/`List<{...}>` Contracts & Tier-1 Stubs)

**Author:** Angel Luis Robles Fernandez  
**License:** MIT (`ADR-003`: `0% libR` in `xr`, `xr-worker`, `xr-doc`, and `r-pkg/xr`)

---

## Executive Summary

`xr v0.7.0` executes **Option A (`P1 + P4`)** from the 6-seat post-`v0.6.1` strategic review:

1. **`P1` — Zero-Friction 60-Second Distribution:**
   - 1-line SHA-256 verified installers: `scripts/install.sh` (`curl -fsSL https://alrobles.github.io/xr/install.sh | sh`) and `scripts/install.ps1` (`irm https://alrobles.github.io/xr/install.ps1 | iex`).
   - Automatic multi-OS GitHub Release asset publishing (`publish-release` in `.github/workflows/release.yml`).
   - Reusable GitHub Action (`action.yml`, `uses: alrobles/xr@v0.7.0`) for `< 5 s` CRAN/R CI checks.
   - Thin MIT pure-R wrapper package (`r-pkg/xr/` + `r-pkg/packages.json` for `r-universe`, `0` compiled code, `0% libR` FFI, `R CMD check --as-cran` clean).
2. **`P4` — Scientific Type Precision, Tier-1 Stubs & `xr-doc` Polish:**
   - Structural `List<{ field: Type, ..R }>` and class-tagged `S3<"cls", { field: Type, ..R }>` / `S3<"cls">` records across parser, HIR, gradual type lattice, `list(...)` / `structure(...)` inference, `$` / `[[` lookup with `XR0201` fix-its, `--pure-r`/`--cran` erasure, and `.d.xr` stub round-tripping.
   - Curated Tier-1 scientific stubs (`stubs/tier1/{stats,Matrix,terra,sf,data.table}.d.xr`) with `stats.d.xr` merged into `tier0_env()` and `xr-stubgen` default-type preservation.
   - `_xrsite.yml` `ThemeConfig` (custom accent, neutral third-party `DESCRIPTION` author fallback, `github_url`, `default_code_mode`) and CST-based `.xr` dual-tab detection in `xr-doc`.
   - 16-package third-party CRAN / R corpus validation gate (`0` panics, `0%` false-positive errors) and `v0.7.0 -> v1.0.0` Stability Matrix in `docs/MASTER_ROADMAP.md`.
