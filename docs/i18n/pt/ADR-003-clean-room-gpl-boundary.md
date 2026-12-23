# ADR-003: Fronteira Legal Clean-Room e Isolamento GPL-2+ (`xr` vs `r-source` e `libR`)

- **Status:** Aceito (Contrato v0.1, após DiDAL Rodada 1 e Rodada 2)
- **Organização:** alrobles Factory
- **Referência:** `alrobles/knowledgebase/plans/ecoSeek/adr/ADR-003-repo-boundaries.md`

---

## 1. Contexto

O compilador e a CLI do `xr` são construídos sob licença **MIT** sobre bases permissivas (`posit-dev/air`, `biomejs/biome`, `etiennebacher/jarl`, `posit-dev/ark`, `A2-ai/rv`). Em contraste, o GNU R (`wch/r-source`) e sua biblioteca em tempo de execução `libR.so` são distribuídos sob **GPL-2+**.

Nas Rodadas 1 e 2 do Fórum DiDAL demonstrou-se que:
1. Vincular ou carregar `libR.so` dentro do processo do binário principal `xr` cria ambiguidade de obra derivada GPL-2+ e risco de *Undefined Behavior* se `Rf_error`/`jump_to_top_ex` (`longjmp` em C) atravessar frames Rust com `Drop`.
2. `cargo deny check licenses` por si só é cego se um crate MIT (`libr`/`harp`) carregar `libR.so` dinamicamente via `libloading` (`dlopen`).

---

## 2. Decisão: Arquitetura de Três Artefatos Separados

Estabelecem-se três fronteiras físicas e de processo invioláveis:

| Artefato | Crates / Origem | Licença | Regra Dura de Fronteira |
|---|---|---|---|
| **1. CLI e Compilador `xr`** | `xr-cli`, `xr-syntax`, `xr-hir`, `xr-types`, `xr-diagnostic`, `xr-transpile`, `xr-pkg`, `xr-mcp` | **MIT** | **0% dependência direta ou transitiva em `libr`, `harp` ou `libloading` para `libR`.** Verificado em CI com `cargo deny check bans` e `cargo tree -e features`. |
| **2. Worker de Execução `xr-worker`** | `v0.1`: subprocesso limpo via `oak_r_process` (`Rscript --vanilla`). `v0.2`: binário auxiliar separado (com ADR de memória prévio) | MIT (código-fonte próprio) | Comunica-se com `xr` exclusivamente por processo (`stdin`/`stdout`/Unix Socket). **Proibido distribuir ou empacotar `libR.so` dentro de releases do `xr`.** |
| **3. Oráculo Diferencial `xr-oracle-harness`** | Invoca o binário externo compilado a partir de `r-source` | MIT (harness) / GPL-2+ (oráculo externo) | Comunicação estrita fora de processo (`stdin`/`stdout`/JSON). **Proibido copiar código C/headers de `r-source` para dentro de `xr-devel`.** |

---

## 3. Consequências e Portões

- **Positivo:** O binário `xr` (`check`, `fmt`, `build --cran`, `mcp`, `explain`, `add`) permanece 100% MIT limpo, auditável e livre de `longjmp` C.
- **Portões obrigatórios em CI:**
  1. `cargo deny check licenses`
  2. `cargo deny check bans` (bloqueando `libr`, `harp` e dependências GPL no grafo de `xr-cli` e todos os crates do compilador estático).
  3. Atribuição completa em `NOTICE.md` (incluindo `Biome` MIT OR Apache-2.0).
