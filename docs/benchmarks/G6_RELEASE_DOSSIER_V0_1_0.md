# `xr` v0.1.0 — Gate G6 Release Dossier & Benchmarks (`alrobles Factory`)

- **Release Version:** `v0.1.0` (`MIT`, `ADR-003`: `0% libR` in static compiler & CLI)
- **Public Target:** `https://github.com/alrobles/xr`

## 1. Milestone & Gate Matrix (`M1`–`M6`)

| Milestone | Scope | Gate Status |
|---|---|---|
| `M1` | Lossless CST (`air_r_parser`), `xr.diagnostic.v1`, 1:1 CRAN transpiler, `xr explain` | `DONE (G1)` |
| `M2` | `bumpalo` HIR, gradual types (`T?`/`T!na`/`DataFrame`), `xr.lock` + `0444` CAS | `DONE (G2)` |
| `M3` | `xr mcp` (`stdio`), `xr-worker` (`PROMSXP`-safe), `xr fmt`, linter `XR0401`–`XR0408` | `DONE (G3)` |
| `M4` | `xr-stubgen` CRAN Top-50 (`0.55%` FP), `Formula<in D>`/`Scoped`, `SLICE` `< 50 ms` on 1M rows | `CERTIFIED (G4)` |
| `M5` | `xr check <pkg_dir>` (`DESCRIPTION`/`NAMESPACE` `XR0501`–`XR0504`), offline `.xr/library/`, DiDAL 9-seat audit (`09d9ae8ab423`) + P0/P1 closure | `CERTIFIED (G5)` |
| `M6` | `Enhances:`/`Suggests:` `pkg::fn`, `df[[col]]` inference, `xsdm`/`xnicher` `0`-error validation, reproducible `--release` tarball | `CERTIFIED (G6)` |

## 2. Reproducible `--release` Benchmarks (`hyperfine --warmup 3`)

Measured on `--release` binaries (`nm -D` verified `0` `libR`/`R_NilValue`/`Rf_eval` symbols; `cargo deny check licenses bans` green):

| Benchmark | Runs | Wall Time (`mean ± σ`) | Min … Max | RSS Memory | Static Errors |
|---|---:|---:|---:|---:|---:|
| `xr check bench250.xr` (250 LOC) | 599 | `5.1 ± 1.0 ms` | `3.2 … 9.0 ms` | `6.4 ± 0.1 MiB` | `0` |
| `xr check xsdm` (multi-file R pkg) | 55 | `53.3 ± 1.8 ms` | `50.0 … 57.9 ms` | `10.9 ± 0.2 MiB` | `0` |
| `xr check xnicher` (multi-file R pkg) | 27 | `110.6 ± 2.5 ms` | `107.2 … 117.5 ms` | `12.7 ± 0.2 MiB` | `0` |

## 3. Security, Licensing & Governance Verification
- **`ADR-003` (`0% libR`):** `cargo deny check licenses bans` passes with `0` violations; `nm -D` on `xr` and `xr-worker` confirms `0` `libR` symbols.
- **File Size & Hygiene:** All non-vendored `.rs` files `<= 800 LOC`; `0` hardcoded host paths or private IPs.
- **Third-Party Attributions:** Documented in `NOTICE.md` (`air` MIT, `biome_rowan` MIT/Apache-2.0).
