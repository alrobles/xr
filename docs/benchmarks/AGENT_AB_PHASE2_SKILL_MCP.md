# `XR-AgentBench` Phase 2: Compiler Soundness, `xr-programming` Skill, Compound Tooling & Multi-Tier Evaluation

**Author:** Angel Luis Robles Fernandez  
**Scope:** 40 audited blind agent runs (`5` configurations × `8` ecological/statistical tasks, `200` adversarial holdout evaluations, `N = 300,000` compiled runtime benchmarks)

---

## 1. Executive Summary

Phase 2 addressed all four empirical gaps uncovered by Pilot v1 (`v0.4.0`), added four compound tools to `xr mcp` plus `xr check --fix --explain`, authored the portable `xr-programming` skill (`.agents/skills/xr-programming/SKILL.md`), and ran a 24-sandbox blind trial across `flash` (`Level 2`) and `pro` (`Level 0` vs `Level 2`):

1. **Zero Silent Failures (`0.0%` SFR) in CRAN `@native` Packages:**  
   Fixing `# @requires` / `!finite` / `!na` `stopifnot(...)` synthesis in `xr build --cran` (`lower.rs`, `pure_r.rs`, `cran.rs`), custom output buffer lowering (`native_lower.rs`), ISO C99 `clamped_gather` bounds checks (`native_expr.rs`), and tightening `XR0405` (`native_check.rs`) eliminated all `3/40` silent failures from Pilot v1 (`7.5%` -> **`0.0%`** across `flash L1-fixed`, `flash L2`, and `pro L2` — `120/120` adversarial holdout checks passed).
2. **`100%` Static & Native Compilation on Frontier `pro L2`:**  
   With `.agents/skills/xr-programming/SKILL.md` + `xr check --fix --explain --deny-warnings`, **`static_clean`** rose from `5/8` (`62.5%`, Pilot v1) to **`8/8` (`100%`)** on both `flash L2` and `pro L2`, and **`native_compiled`** (full `R CMD INSTALL` Rust `#![no_std]` + C99 shim) reached **`7/8` (`87.5%`)** on `flash L2` and **`8/8` (`100%`)** on `pro L2`.
3. **Compiled Numerical Speedup & Code Conciseness (`T02`):**  
   On `T02_compensated_quad_nll` (`N = 300,000`), `pro L0` (`Base-R`) spent the full `240.08 s` budget writing `259 LOC` of manual Shewchuk summation (`437 ms` runtime). `pro L2` (`xr @native Kahan-SIMD8`) used `91 LOC` (`2.85x` less code) and ran in `8 ms` (**`54.625x` speedup**); `flash L2` used `52 LOC` (`5.0x` less code) and ran in `7 ms` (**`30.286x` speedup**).
4. **Honest Turn & TTVS Tradeoff:**  
   Writing dual-layer `# @native` kernels + verified R contracts still requires more agent turns than bare Base R (`16.5` vs `5.0` median turns for `pro`, Wilcoxon `p = 0.007812`; `20.5` vs `6.5` for `flash`, `p = 0.007812`), confirming that ergonomic gains show up primarily in **contract soundness (`0%` SFR)**, **native compilation rate (`100%` on `pro L2`)**, and **compiled `Kahan-SIMD8` execution speed (`3.21x` geomean, up to `54.6x`)**.

---

## 2. Aggregate Comparison Across All 5 Configurations

| Configuration | Model | Holdout Pass | SFR (%) | `static_clean` | `native_compiled` | Med. Turns | Med. TTVS (s) | Med. Out Tokens | Isolation Violations |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Pilot v1 `L0` (`Base-R`)** | `flash` | `40/40` | `0.0%` | — | — | `6.5` | `28.02` | `4,960` | `0` |
| **Pilot v1 `L1` (`Bare xr v0.4.0`)** | `flash` | `37/40` | `7.5%` | `5/8` | `5/8` | `17.0` | `86.21` | `17,299` | `1` |
| **Pilot v1 `L1` (Compiler-Fixed Rescore)** | `flash` | **`40/40`** | **`0.0%`** | `6/8` | `6/8` | `17.0` | `86.21` | `17,299` | `1` |
| **Phase 2 `L2` (`xr + SKILL + Tool`)** | `flash` | **`40/40`** | **`0.0%`** | **`8/8`** | **`7/8`** | `20.5` | `93.60` | `16,858` | **`0`** |
| **Phase 2 `L0` (`Base-R`)** | `pro` | `40/40` | `0.0%` | — | — | `5.0` | `49.50` | `10,530` | `0` |
| **Phase 2 `L2` (`xr + SKILL + Tool`)** | `pro` | **`40/40`** | **`0.0%`** | **`8/8`** | **`8/8`** | `16.5` | `135.59` | `27,288` | **`0`** |

*(Note: `--pure-r` donation achieved `40/40` (`0.0%` SFR) across all `xr` arms: Pilot v1 `L1`, Phase 2 `flash L2`, and Phase 2 `pro L2`.)*

---

## 3. Paired Wilcoxon Signed-Rank Tests

| Paired Comparison | Metric | Median A | Median B | Two-Sided Exact `p` |
| :--- | :--- | :---: | :---: | :---: |
| `flash L2` vs `flash L1` | LLM Turns | `20.5` | `17.0` | `0.617188` |
| `flash L2` vs `flash L1` | TTVS (s) | `93.60` | `86.21` | `0.843750` |
| `flash L2` vs `flash L1` | Output Tokens | `16,858` | `17,299` | `0.945312` |
| `flash L2` vs `flash L0` | LLM Turns | `20.5` | `6.5` | `0.007812` |
| `flash L2` vs `flash L0` | TTVS (s) | `93.60` | `28.02` | `0.023438` |
| `pro L2` vs `pro L0` | LLM Turns | `16.5` | `5.0` | `0.007812` |
| `pro L2` vs `pro L0` | TTVS (s) | `135.59` | `49.50` | `0.109375` |
| `pro L2` vs `pro L0` | Output Tokens | `27,288` | `10,530` | `0.195312` |

---

## 4. Compiled `@native` Runtime Benchmarks (`N = 300,000`, 7-Rep Median)

| Task | `eval_flash` Base-R (ms) | `eval_flash` `xr @native` (ms) | `eval_flash` Speedup | `eval_pro` Base-R (ms) | `eval_pro` `xr @native` (ms) | `eval_pro` Speedup |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `T01_asymmetric_suitability` | `—` | `—` *(Rust branch scope)* | `—` | `15` | `7` | `2.143x` |
| `T02_compensated_quad_nll` | `212` | `7` | **`30.286x`** | `437` | `8` | **`54.625x`** |
| `T03_raster_lut_gather` | `5` | `10` | `0.500x` | `7` | `9` | `0.778x` |
| `T06_growing_degree_days` | `37` | `32` | `1.156x` | `21` | `18` | `1.167x` |
| **Geometric Mean (95% Boot CI)** | — | — | **`2.597x`** `[0.500, 30.286]` | — | — | **`3.211x`** `[0.953, 20.884]` |

---

## 5. External Frontier-Model Runner (`Devin GPT-Astra` / `Claude` / `Codex`)

External coding agents can be evaluated under the exact same blind protocol using `benchmarks/agent_ab_pilot/external_bench_runner.py` and `.agents/mcp/xr-mcp.json`:

```bash
python3 benchmarks/agent_ab_pilot/external_bench_runner.py --out-dir /tmp/xr_ab_external --arm pair_skill_mcp
# After external agent completes /tmp/xr_ab_external/sandboxes/*:
python3 benchmarks/agent_ab_pilot/external_bench_runner.py --score-manifest /tmp/xr_ab_external/manifest.json
```
