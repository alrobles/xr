# `XR-AgentBench` Out-of-Sample Case Study (`T09`): Standalone Nelder-Mead Simplex & Asymmetric Niche MLE

**Author:** Angel Luis Robles Fernandez  
**Scope:** 4 blind agent runs (`flash` and `pro` × `Base-R` vs `xr v0.4.0` + `SKILL.md` + `xr check --fix --explain`), `10` adversarial holdouts per arm (`40/40`), and end-to-end 3D MLE runtime benchmarks (`N = 50,000` and `N = 300,000`).

---

## 1. Task & Compiler Improvements Triggered Before Execution

`T09_nelder_mead_niche_mle` asks the agent to implement **from scratch** (with `optim`, `nlm`, `nlminb`, `optimize`, and `constrOptim` forbidden and dynamically poisoned during holdout grading):
1. `nelder_mead_minimize(...)`: full 4-case Nelder-Mead simplex (`reflection`, `expansion`, `outside/inside contraction`, `shrink`) with domain barrier (`NA`/`NaN`/`+Inf -> +Inf`), 1D safety, and strict parameter validation.
2. `asymmetric_niche_nll(theta, x, y, w)` and `fit_asymmetric_niche(x, y, w, ...)`: 3-parameter asymmetric ecological niche MLE calibrating $(\mu, \log\sigma, \log\kappa)$.

While auditing `xr-transpile` ahead of `T09`, two general `@native` codegen capabilities were added (`crates/xr-transpile/src/native_stmt.rs`, `crates/xr-transpile/src/native_lower.rs`):
- **Function-scope hoisting of local scalars** assigned inside `if/else` branches (fixing Rust/C99 block-scoping vs R).
- **Multi-statement `@native` scalar-return lowering** with automatic `Kahan` TwoSum compensation (`xr_twosum_add`) for kernels that compute intermediate locals inside loops before `acc <- acc + term`.

---

## 2. Blind Agent Results (`T09_nelder_mead_niche_mle`)

| Configuration | Model | Holdout Pass | SFR (%) | `static_clean` | `native_compiled` | `--pure-r` Pass | Turns | TTVS (s) | Output Tokens | LOC |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `flash_base_r` | `flash` | `10/10` | `0.0%` | — | — | — | `7` | `81.92` | `20,843` | `271` |
| `flash_xr_skill_mcp` | `flash` | **`10/10`** | **`0.0%`** | **`TRUE`** | **`TRUE`** | **`10/10`** | `15` | `148.71` | `38,040` | `318` |
| `pro_base_r` | `pro` | `10/10` | `0.0%` | — | — | — | `7` | `115.87` | `28,388` | `239` |
| `pro_xr_skill_mcp` | `pro` | **`10/10`** | **`0.0%`** | **`TRUE`** | **`TRUE`** | **`10/10`** | `15` | `180.33` | `45,713` | `319` |

*(Isolation & purity violations: `0` across all 4 runs.)*

---

## 3. Runtime Benchmarks (`N = 300,000` NLL & `N = 50,000` End-to-End 3D MLE)

| Model Tier | Single NLL `300k` Base-R (ms) | Single NLL `300k` `xr @native` (ms) | NLL Speedup | End-to-End MLE `50k` Base-R (ms) | End-to-End MLE `50k` `xr @native` (ms) | MLE Speedup | Evals | Max Param Error |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `flash` | `12` | **`5`** | **`2.400x`** | `312` | **`234`** | **`1.333x`** | `193` vs `193` | `4.58e-7` |
| `pro` | `7` | **`5`** | **`1.400x`** | `181` | `182` | `0.995x` | `193` vs `193` | `4.58e-7` |

### Key Diagnostic Insight (Amdahl's Law in Iterative Loops)
1. **Both `flash` and `pro` compiled `@native` CRAN packages cleanly on the first pass** (`static_clean = TRUE`, `native_compiled = TRUE`, `10/10` holdouts, `10/10` `--pure-r`).
2. **Why end-to-end MLE speedup (`1.33x` / `1.00x`) is smaller than single-kernel speedup (`2.40x` / `1.40x`):**  
   In `fit_asymmetric_niche`, the outer R wrapper re-checked `all(is.finite(x))`, `all(is.finite(y))`, `all(is.finite(w))`, `all(y >= 0)`, and `all(w > 0)` in R on all `50,000` elements during **every one of the 193 objective evaluations**. Those repeated $O(N)$ R-level scans dominate the `~180 ms` runtime, masking the faster `xr @native` kernel. Hoisting immutable data validation once outside the optimizer loop (and calling the `# @native` kernel directly inside the closure) is the natural optimization pattern for iterative solvers.
