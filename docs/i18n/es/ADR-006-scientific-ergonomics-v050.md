# ADR-006: `xr v0.5.0` — Ergonomía de Computación Científica y `@native` Sin Boilerplate

- **Autor:** Angel Luis Robles Fernandez
- **Estado:** Aceptado
- **Frontera:** Clean-room MIT (`ADR-003`, `0% libR` en el compilador estático, CLI y `xr-worker`)

---

## 1. Contexto y Motivación Empírica

A lo largo de `44` pruebas ciegas de `XR-AgentBench` (`T01`–`T09`, `240` verificaciones adversarias de holdout), `xr v0.4.1` alcanzó una Tasa de Fallo Silencioso (SFR) de `0.0%`, `100%` de compilación `@native` en CRAN sobre `pro` y aceleraciones de kernel de hasta `54.625x`. Sin embargo, persistían dos cuellos de botella medibles:
1. **Sobrecarga de Turnos del Agente (`15–16.5` turnos frente a `5–7` en R Base):** Los agentes dividían cada función en dos capas (`_kernel` + wrapper en R) y gastaban turnos adicionales redactando pruebas de frontera ad-hoc.
2. **Cuello de Botella de Amdahl en Optimizadores Iterativos (`T09`):** Revalidar vectores de datos inmutables de `50,000` elementos dentro de clausuras R (`function(th) nll(th, x, y, w)`) a lo largo de `193` evaluaciones simplex anulaba la aceleración del kernel de `1.4x`–`2.4x` (`181 ms` frente a `182 ms` de extremo a extremo).

---

## 2. Tres Pilares Arquitectónicos para `v0.5.0`

1. **Pilar 1 — Elisión Interprocedural de Invariantes en Clausuras y `# @native` de Función Única Sin Boilerplate:**
   - Extender `ContractAtom` (`LenEqConst`, `ScalarVarCmp`, `ElemScalarCmp`, `ElemVecCmp`, `NoDim`) y hacer cumplir todos los contratos `# @requires` directamente en el shim C verificado de `@native` + ruta Rust `#![no_std]` (con `.xr_unchk_*` elidiendo todas las comprobaciones de bucle `O(N)`).
   - Añadir `crates/xr-hir/src/closure_elision.rs`: propagar hechos externos inmutables hacia clausuras anidadas `function(th, ...) { ... }`, reescribiendo las llamadas internas sobre vectores de datos alineados en bucle demostrados (`x, y, w`) a `.xr_unchk_<fn>` mientras se mantienen intactas las comprobaciones de cabecera `O(1)` y los escaneos pequeños de vectores fuera de bucle (`theta`).
2. **Pilar 2 — Primitivas `#![no_std]` de Computación Científica:**
   - Indexación column-major sin copia `Matrix<Numeric!finite>` (`M[r, c]`, `nrow(M)`, `ncol(M)`).
   - Reducciones escalares secuenciales en 2 pasadas (p. ej., `max` + `sum(exp(x[i] - m))` para `logsumexp`/pesos de Akaike) sin arreglos temporales en heap.
   - Retornos multi-salida fusionados en stack `(val, grad)` (`c(e1, ..., eK)` o búferes fijos `numeric(K)` hasta `K = 64`) con compensación Kahan TwoSum por acumulador.
   - Intrínsecas científicas de `libm` (`lgamma`, `expm1`, `atan2`, `hypot`).
3. **Pilar 3 — Fuzzing Automatizado de Fronteras de Contrato (`xr check --test-contracts` y `xr_verify_and_autofix`):**
   - Sintetizar y ejecutar sondas de frontera adversarias (`NA`, `Inf`, doubles fraccionarios para `Integer`, `1L` para `Logical!na`, reciclaje de longitud, cotas de dominio, coincidencia parcial en `DataFrame`) en un único comando compuesto de verificación.

---

## 3. Objetivos de Aceptación Medibles

- Mediana de turnos LLM para `xr v0.5.0` (`T01`–`T08`): reducir de `16.5` (`v0.4.1`) a **`< 5` turnos**.
- `T09` Nelder-Mead MLE de extremo a extremo (`N = 50,000`): eliminar la revalidación `O(N)` por iteración mediante elisión `.xr_unchk_*` en clausuras para lograr una aceleración múltiple de extremo a extremo.
- `T10_quadrature_lbfgs_mle` (`N = 20,000 × 16` `Matrix<Numeric!finite>` + `(NLL, grad)` fusionado + L-BFGS autónomo): `10/10` holdouts (`0.0%` SFR) y `native_compiled = TRUE`.
