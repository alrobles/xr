# ADR-006: `xr v0.5.0` — Ergonomia de Computação Científica e `@native` Sem Boilerplate

- **Autor:** Angel Luis Robles Fernandez
- **Status:** Aceito
- **Fronteira:** Clean-room MIT (`ADR-003`, `0% libR` no compilador estático, CLI e `xr-worker`)

---

## 1. Contexto e Motivação Empírica

Ao longo de `44` testes cegos do `XR-AgentBench` (`T01`–`T09`, `240` verificações adversárias de holdout), o `xr v0.4.1` alcançou `0.0%` de Taxa de Falha Silenciosa (SFR), `100%` de compilação `@native` no CRAN em `pro` e acelerações de kernel de até `54.625x`. No entanto, dois gargalos mensuráveis permaneceram:
1. **Sobrecarga de Turnos do Agente (`15–16.5` turnos vs `5–7` em R Base):** Os agentes dividiam cada função em duas camadas (`_kernel` + wrapper em R) e gastavam turnos extras escrevendo testes de fronteira ad-hoc.
2. **Gargalo de Amdahl em Otimizadores Iterativos (`T09`):** Revalidar vetores de dados imutáveis de `50,000` elementos dentro de clausuras R (`function(th) nll(th, x, y, w)`) ao longo de `193` avaliações simplex anulou a aceleração do kernel de `1.4x`–`2.4x` (`181 ms` vs `182 ms` de ponta a ponta).

---

## 2. Três Pilares Arquiteturais para `v0.5.0`

1. **Pilar 1 — Elisão Interprocedural de Invariantes em Clausuras e `# @native` de Função Única Sem Boilerplate:**
   - Estender `ContractAtom` (`LenEqConst`, `ScalarVarCmp`, `ElemScalarCmp`, `ElemVecCmp`, `NoDim`) e aplicar todos os contratos `# @requires` diretamente no shim C verificado de `@native` + caminho Rust `#![no_std]` (com `.xr_unchk_*` elidindo todas as verificações de laço `O(N)`).
   - Adicionar `crates/xr-hir/src/closure_elision.rs`: propagar fatos externos imutáveis para clausuras aninhadas `function(th, ...) { ... }`, reescrevendo chamadas internas em vetores de dados alinhados em laço comprovados (`x, y, w`) para `.xr_unchk_<fn>` enquanto mantém intactas as verificações de cabeçalho `O(1)` e pequenas varreduras de vetores fora de laço (`theta`).
2. **Pilar 2 — Primitivas `#![no_std]` de Computação Científica:**
   - Indexação column-major zero-copy `Matrix<Numeric!finite>` (`M[r, c]`, `nrow(M)`, `ncol(M)`).
   - Reduções escalares sequenciais em 2 passagens (ex.: `max` + `sum(exp(x[i] - m))` para `logsumexp`/pesos de Akaike) sem arrays temporários no heap.
   - Retornos multi-saída fundidos na stack `(val, grad)` (`c(e1, ..., eK)` ou buffers fixos `numeric(K)` até `K = 64`) com compensação Kahan TwoSum por acumulador.
   - Intrínsecas científicas de `libm` (`lgamma`, `expm1`, `atan2`, `hypot`).
3. **Pilar 3 — Fuzzing Automatizado de Fronteiras de Contrato (`xr check --test-contracts` e `xr_verify_and_autofix`):**
   - Sintetizar e executar sondas adversárias de fronteira (`NA`, `Inf`, doubles fracionários para `Integer`, `1L` para `Logical!na`, reciclagem de comprimento, limites de domínio, correspondência parcial em `DataFrame`) em um único comando composto de verificação.

---

## 3. Metas de Aceitação Mensuráveis

- Mediana de turnos LLM para `xr v0.5.0` (`T01`–`T08`): cair de `16.5` (`v0.4.1`) para **`< 5` turnos**.
- `T09` Nelder-Mead MLE de ponta a ponta (`N = 50,000`): eliminar a revalidação `O(N)` por iteração via elisão `.xr_unchk_*` em clausuras para aceleração múltipla de ponta a ponta.
- `T10_quadrature_lbfgs_mle` (`N = 20,000 × 16` `Matrix<Numeric!finite>` + `(NLL, grad)` fundido + L-BFGS autônomo): `10/10` holdouts (`0.0%` SFR) e `native_compiled = TRUE`.
