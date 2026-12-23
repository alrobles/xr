# ADR-005: Contratos Graduais (`Sound-Modulo-Dynamic`), Aceleração `@native` SIMD e Veredito Quantitativo `v0.4.0`

- **Status:** Aceito (Contrato `v0.4.0`, após 3 rodadas de design + 2 rodadas de avaliação quantitativa com 7 assentos)
- **Organização:** alrobles Factory
- **Referências:** `docs/PRODUCT_DEFINITION.md`, `docs/MASTER_ROADMAP.md`, `docs/DEVELOPMENT_CONTRACT.md`, `docs/ADR-003-clean-room-gpl-boundary.md`, `docs/roadmap/XR_PRODUCT_ROADMAP_XRAN_GATE_AND_WINDOWS_LATAM.md`

---

## 1. Contexto e Motivação

No `xr v0.3.0`, o lowering de `@native` (`crates/xr-transpile/src/native_lower.rs` e `native_emit.rs`) perde vetorização SIMD e apresenta lacunas de solidez semântica em relação ao GNU R:
1. **Assassinos de vetorização LLVM:** o cast `usize -> f64 -> usize` (`1usize..=n` $\to$ `i as f64` $\to$ `(i as usize).saturating_sub(1)`) quebra `ScalarEvolution` (53 bits de significando); os `return -2` internos bloqueiam `LoopVectorize`; `Rf_coerceVector(..., REALSXP)` duplica o tráfego de DRAM em índices `INTSXP`; `abs`/`max`/`min` emitem FFI C ou ternários `? :` inválidos em Rust; e `xr run` compila sem `-C target-cpu=native`.
2. **Lacunas de solidez IEEE-754 e R `.Call`:** `crates/xr-types/src/builtins.rs` propaga `NoNa ± NoNa -> NoNa` embora `Inf - Inf = NaN` e `0 * Inf = NaN`; `native_emit.rs` trava com `-1` em `numeric(0)`; `OBJECT(s) == 1` (S3/S4 como `Date`, `units`) é ignorado; `ATTRIB` (`dim`, `names`) é truncado silenciosamente; e `R/*.R` com `# @native` não é entrada de `xr build --cran` (`crates/xr-transpile/src/cran.rs`).

Inspirado em como o **Rattle** (Anthropic) supera o Safe Rust elevando invariantes de contrato para fora do laço interno, o `xr` adota **Contratos Graduais** sem exigir tipagem estrita nem solucionadores SMT externos (preservando **0% `libR`** sob o `ADR-003` e **Gate G2 `< 15 ms`**, `p50 ~ 5.24 ms`).

---

## 2. Arquitetura de Contratos Graduais (`Sound-Modulo-Dynamic`)

1. **Reticulado numérico IEEE-754 de 4 níveis:**
   $$\text{MayContainNa}\ (\top) \;\sqsupset\; \text{NoNa} \;\sqsupset\; \text{Finite} \;\sqsupset\; \text{Interval}(\text{lo}, \text{hi}) \;\sqsupset\; \bot$$
   - `Numeric!finite` exclui `NA`, `NaN` e $\pm\infty$.
   - `NoNa ± NoNa -> MayContainNa` (`Inf - Inf = NaN`); `Finite ±* Finite -> NoNa` (overflow finito produz $\pm\infty$, nunca `NaN`).
2. **`SoftPre` vs `HardPre`:** As guardas padrão `stopifnot(...)` no início de uma função R exportam um `SoftPre` (`0` falsos positivos em código R dinâmico; só falha estaticamente diante de contradição $\bot$); `# @requires` e `: Numeric!finite` impõem `HardPre`.
3. **Diretivas Roxygen-safe:** Padronizam-se comentários de um único `#` (`# @native`, `# @requires`, `# @ensures`), invisíveis para `roxygen2` e `Rscript`, preservados na CST de `xr-syntax`.
4. **Solver `ContractEnv` + `DimUf` + `KernelProofCert` e `GuardSchedule` de 3 níveis:**
   - `Elided`: chamadas internas verificadas (Edge i / `# @ensures`).
   - `FusedSimdEpilogue`: reduções e saídas `Rf_allocVector` novas em **1 única passagem DRAM** com máscara de bits em registradores.
   - `HoistedPreScan`: validação prévia para mutações `@out` ou *scatter* com alias.
5. **Portabilidade CRAN (`ADR-003` + 3-OS):** `-C target-cpu=native` é usado **unicamente** no cache local de `xr run` (`XR_NATIVE_CACHE_DIR`); fica **proibido** em `src/Makevars` de `xr build --cran`, que usa compilação portátil (e dispatch `cpuid` em fases posteriores).

---

## 3. Veredito Quantitativo Multi-Agente (2 Rodadas × 7 Assentos)

Avaliado contra a rubrica do Design Mestre (`0–100`):
$$\text{Global} = 10 \times (0.25\,D_{\text{sem}} + 0.25\,D_{\text{perf}} + 0.20\,D_{\text{cran}} + 0.15\,D_{\text{agent}} + 0.15\,D_{\text{gov}})$$

| Decisão | Opção Vencedora | Média F1 ± DP | Média F2 ± DP | Votos F2 | Guardrails Não Negociáveis |
|---|---|---:|---:|---:|---|
| **D1 — Reduções SIMD** | **`D1-C`: Kahan-Neumaier SIMD8** por padrão (`fp="strict"` / `fp="fast"` opt) | `90.34 ± 1.59` | **`89.15 ± 1.85`** | **7/7** | Proibir contração FMA em `TwoSum` (`black_box` / `-ffp-contract=off`); `rel_err == 0.0` sob `+fma`; registrar `fp_mode` em `.xr-provenance.json`. *(Calibração BFGS: `144` vs `1,963` evals seq, `13.6×` menos).* |
| **D2 — Autoria CRAN** | **`D2-B`: `R/*.{R,r,xr}`** em `R/` via pré-filtro de bytes + CST | `91.31 ± 0.75` | **`90.76 ± 0.92`** | **7/7** | Pré-filtro ancorado ao início de linha `^\s*#\s*@(native\|requires\|ensures)\b` + confirmação CST; `0` diff em `.R` planos; paridade SHA-256 de `inst/stubs/<pkg>.d.xr` em `XRAN S2_AUTO_GATED`. |
| **D3 — Atributos R** | **`D3-B`: Fast-path estrutural** (`!OBJECT && !IS_S4_OBJECT` + `SHALLOW_DUPLICATE_ATTRIB`) | `91.51 ± 0.75` | **`90.64 ± 0.73`** | **7/7** | `PROTECT(out)` antes de `SHALLOW_DUPLICATE_ATTRIB` sob `gctorture(TRUE)`; whitelist `{R_DimSymbol, R_DimNamesSymbol, R_NamesSymbol}`; precedência `dim > lhs names` (`2.25×` em nomeados, `1.58×` em `1000×1000`). |

---

## 4. Roteiro `xr v0.4.0`

- **Fase 0 (Solidez e ABI):** `!finite` em `xr-syntax`/`xr-hir`/`xr-types`, correção `builtins.rs` (`NoNa`), `HirExprKind::AssignSubset` (`flow-kill`), correção `__xr_m -> .xr_m`, `abs`/`min`/`max` válidos em Rust, `numeric(0)` + `XLENGTH` + `NA_INTEGER` + `D3-B` em `native_emit.rs`, `D2-B` + `R_init_<pkg>` + formatação limpa sem `#line`/`.xptr` em `cran.rs`, e `target-cpu=native` apenas em `xr run` local.
- **Fase 1 (Motor de Contratos e SIMD):** `ContractEnv` + `DimUf` + `KernelProofCert`, laços `0..n` `usize`, `GuardSchedule` (`FusedSimdEpilogue`, gather clamp, `Elided`), `kahan_simd8`, lints `XR0411`–`XR0412`.
- **Fase 2 (Doação Bidirecional e Portabilidade):** `xr transpile --pure-r`, dispatch `cpuid` multi-versão no CRAN, `.xr_unchk_*`.
- **Fase 3 (UX Agêntica):** Diagnósticos `XR0701`–`XR0703`, `guard_tier` no MCP `xr_check` e encadeamento `# @ensures`.
