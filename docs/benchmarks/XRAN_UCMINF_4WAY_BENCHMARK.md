# Benchmark Cuádruple PoC: `R` vs `xr` × `ucminfcpp` vs `ucminfrust` + `XRAN` (`uv`-for-`xr`)

## 1. Diseño Experimental (Factorial 2×2 + Gestor de Paquetes `W4`)

- **Pilas evaluadas:**
  1. `R + ucminfcpp` (GNU R 4.3.3 + `ucminfcpp` C++17/Rcpp)
  2. `R + ucminfrust` (GNU R 4.3.3 + `ucminfrust` `#![no_std]` Rust zero-deps + `.Call` `R_alloc` reverse-communication)
  3. `xr + ucminfcpp-xr` (`xr run` con chequeo estático `.d.xr` + `ucminfcpp.xr` instalado desde `XRAN`)
  4. `xr + ucminfrust-xr` (`xr run` con chequeo estático `.d.xr` + `ucminfrust.xr` instalado desde `XRAN`)
- **Controles:** proceso limpio (`Rscript --vanilla` / `xr run`), `compiler::enableJIT(3)`, `5` corridas de warmup descartadas, `30` bloques pareados con orden alternado (`gc(FALSE)` previo, reloj monotónico `proc.time()[["elapsed"]]`), y `hyperfine 2.0.0` (`2` warmups, `10` corridas) para CLI end-to-end y `W4`.
- **Compuerta de paridad numérica:** todas las combinaciones alcanzaron exactamente el mismo `convergence`, mismo `neval` y `|f*_rust - f*_cpp| == 0` a 10 decimales.

## 2. Resultados de Cómputo (`W1`–`W3`, 30 Réplicas Pareadas)

| Carga | Pila | Mediana (ms) | IQR (ms) | Media ± DE (ms) | `f*` | `neval` | `conv` |
|---|---|---:|---:|---:|---:|---:|---:|
| **W1** EcoDemo NLL (`N=15,000, D=28`, analítico) | `R + ucminfcpp` | `60.0` | `1.0` | `60.57 ± 1.33` | `0.5527886343` | `35` | `1` |
| **W1** EcoDemo NLL (`N=15,000, D=28`, analítico) | `R + ucminfrust` | `60.5` | `1.0` | `60.53 ± 0.97` | `0.5527886343` | `35` | `1` |
| **W1** EcoDemo NLL (`N=15,000, D=28`, analítico) | `xr + ucminfcpp-xr` | `60.0` | `1.0` | `60.13 ± 1.04` | `0.5527886343` | `35` | `1` |
| **W1** EcoDemo NLL (`N=15,000, D=28`, analítico) | `xr + ucminfrust-xr` | `60.0` | `1.0` | `60.77 ± 3.23` | `0.5527886343` | `35` | `1` |
| **W2** Rosenbrock-Trig 40D (`M=2,000`, `gr=NULL` FD) | `R + ucminfcpp` | `90.0` | `2.0` | `90.50 ± 2.86` | `33.3814220414` | `120` | `3` |
| **W2** Rosenbrock-Trig 40D (`M=2,000`, `gr=NULL` FD) | `R + ucminfrust` | `89.0` | `1.0` | `89.43 ± 0.94` | `33.3814220414` | `120` | `3` |
| **W2** Rosenbrock-Trig 40D (`M=2,000`, `gr=NULL` FD) | `xr + ucminfcpp-xr` | `90.0` | `2.0` | `90.13 ± 1.11` | `33.3814220414` | `120` | `3` |
| **W2** Rosenbrock-Trig 40D (`M=2,000`, `gr=NULL` FD) | `xr + ucminfrust-xr` | `89.0` | `2.0` | `89.23 ± 1.07` | `33.3814220414` | `120` | `3` |
| **W3a** `XPtr` EcoDemo SDM (`N=25,000, D=28, 25x`) | `R + ucminfrust` | `514.0` | `4.0` | `513.97 ± 2.82` | `0.6863087708` | `23` | `1` |
| **W3a** `XPtr` EcoDemo SDM (`N=25,000, D=28, 25x`) | `xr + ucminfcpp-xr` | `573.0` | `4.0` | `572.47 ± 3.96` | `0.6863087708` | `23` | `1` |
| **W3a** `XPtr` EcoDemo SDM (`N=25,000, D=28, 25x`) | `xr + ucminfrust-xr` | **`512.0`** | `5.0` | `510.50 ± 3.31` | `0.6863087708` | `23` | `1` |
| **W3b** `XPtr` Rosenbrock 100D (`50x`, algebraico) | `R + ucminfrust` | `483.5` | `5.0` | `483.90 ± 3.49` | `7.45e-17` | `642` | `1` |
| **W3b** `XPtr` Rosenbrock 100D (`50x`, algebraico) | `xr + ucminfcpp-xr` | `504.0` | `5.0` | `504.37 ± 3.81` | `7.45e-17` | `642` | `1` |
| **W3b** `XPtr` Rosenbrock 100D (`50x`, algebraico) | `xr + ucminfrust-xr` | **`480.0`** | `5.0` | `480.43 ± 4.20` | `7.45e-17` | `642` | `1` |

*Nota técnica sobre `W3a` vs `W3b` (post-E2/E6):* Con `math_no_std.rs` (`ieee_exp`/`ieee_log1p`/`softplus_sigmoid_branchless`), transposición row-major en `init.c` y `ecodemo_p6_row_major` desenrollado, `ucminfrust(-xr)` supera a `ucminfcpp-xr` tanto en `W3a` (`512.0 ms` vs `573.0 ms`, `1.119x`) como en `W3b` (`480.0 ms` vs `504.0 ms`, `1.050x`), manteniendo paridad exacta a 10+ decimales.

## 3. Análisis Estático `xr` (`--timings`)

- `bench_xr.xr check`: `timings_us parse=481 hir=391 typecheck=10818 total=11705` (`11.7 ms` con lattice 3-estados `XR0301`/`XR0307`).

## 4. `W4`: Gestor `uv`-for-`xr` + `XRAN` vs `install.packages`

| Operación (`http://127.0.0.1:18788`, `XRAN` en frío) | Mediana (ms) | Media ± DE (ms) | RSS Pico (MiB) |
|---|---:|---:|---:|
| `xr lock` (resolución HTTP `/api/v1/index.json` + `xr.lock`) | **`2.10`** | `2.06 ± 0.22` | `6.52` |
| `xr sync` (materialización CAS `0444` por hardlinks + `.d.xr`) | **`5.27`** | `5.16 ± 0.34` | `6.64` |
| `xr sync --compile-r-lib` (warm ABI hit) | **`5.27`** | `5.15 ± 0.46` | `6.79` |
| `R install.packages("ucminfrust.xr", type = "source")` (en frío) | `1485.06` | `1488.81 ± 6.60` | `116.99` |
