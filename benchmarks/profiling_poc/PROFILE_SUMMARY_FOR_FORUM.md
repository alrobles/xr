# Empirical Profiling Summary (`P1`-`P4`) for 9-Seat DiDAL Forum

## P1: Static Compiler & 30-Package Census
- Working `.xr` packages: **22** (`341` files, `36137` LOC)
- Total check time across all 22 packages: **600.69 ms** (`60159.2` LOC/s)
- Phase split: Parse `6.99%`, HIR `2.57%`, Typecheck `89.24%`
- Diagnostics on 22 working packages: `{'warning': 671}`, top codes: `{'XR0301': 538, 'XR0409': 100, 'XR0406': 17, 'XR0408': 7, 'XR0405': 7, 'XR0504': 1, 'XR0407': 1}`
- 8 unported R packages error codes: `{'XR0502': 32, 'XR0101': 3, 'XR0503': 3}`

## P2: `xr run` vs `Rscript` vs Persistent Worker (`W1`)
- `xr check` single script: **5.656 ms**
- Bare `Rscript --vanilla`: **95.644 ms**
- `Rscript` + `library(ucminfrust)`: **100.444 ms** vs `library(ucminfcpp)`: **151.074 ms**
- `xr run` cold (`W1`): **212.571 ms** vs `Rscript` cold: **205.77 ms**
- `WorkerSession::eval_xr()` warm (opens Cairo `svg()` per eval): **61.647 ms** (spawn `178.696 ms`)
- Headless persistent R pipe warm (no `svg()`): **60.181 ms**

## P3: Hotspots, Pure FFI (`W2b`) & `W3a` Kernel
- `W1` 1,750 calls: `dgemv`=`465.00ms`, `ifelse(fn+gr)`=`1617.00ms`, `branchless(fn+gr)`=`736.00ms`, `crossprod`=`528.00ms`
- `W1` full solve: baseline `64.00ms` vs branchless `43.00ms` (**1.49x**)
- `W2b` pure FFI (`405` crossings): [{'stack': 'R+ucminfcpp', 'median_ms_per_solve': 0.24, 'iqr_ms_batch': 1, 'crossings': 405, 'us_per_crossing': 0.593}, {'stack': 'R+ucminfrust', 'median_ms_per_solve': 0.19, 'iqr_ms_batch': 0.5, 'crossings': 405, 'us_per_crossing': 0.469}, {'stack': 'xr+ucminfcpp-xr', 'median_ms_per_solve': 0.23, 'iqr_ms_batch': 0.5, 'crossings': 405, 'us_per_crossing': 0.568}, {'stack': 'xr+ucminfrust-xr', 'median_ms_per_solve': 0.19, 'iqr_ms_batch': 1, 'crossings': 405, 'us_per_crossing': 0.469}]
- `W3a` Rust kernel: V0=`1485.217ms`, V1=`1094.124ms` (**1.357x**), V2=`706.409ms` (**2.102x**, max_diff `1.11e-16`)
