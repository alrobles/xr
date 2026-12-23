# `xr` (Extended R) — Architectural Roast Consolidation and Product Vision

> [!NOTE]
> **Historical Origin Document (Superseded by v0.1 Contract):** This document records the initial roast that originated the project. All current normative decisions regarding grammar, `libR` isolation (embedding `libR` in `xr` is prohibited), `xr-worker`, `DiagnosticIR`, and MVP scope live in [PRODUCT_DEFINITION.md](PRODUCT_DEFINITION.md), [DEVELOPMENT_CONTRACT.md](DEVELOPMENT_CONTRACT.md), and [ADR-003-clean-room-gpl-boundary.md](ADR-003-clean-room-gpl-boundary.md).

> **Organization:** alrobles Factory  
> **Document nature:** Technical foundation and design thesis for deliberation in the DiDAL Multi-Agent Forum (`didal_ku_forum_v1`), prior to freezing the Development Contract and fleet work division.

---

## 1. Strategic Thesis: The TypeScript + Bun + Astral Playbook for R

We do not seek to "kill R" or repeat the failure of isolated 2013 projects (`pqR`, `Renjin`, `FastR`, `Riposte`, `TERR`), which died trying to hand-translate thousands of lines of 1993 C code and broke the CRAN ABI. Nor do we repeat the mistake of recent prototypes (`TypR`, `Vapour`) that invent foreign keywords (`let`, `fn`, `false`), breaking compatibility with existing `.R` code and sabotaging LLMs trained on real R.

**The `xr` thesis combines three proven wins:**
1. **TypeScript Rule #1 (100% compatible superset):** Every valid `.R` script today is a valid `.xr` file on Day 1. Type annotations live solely in grammatical slots where base R produces a syntax error (zero ambiguity with `:`, `~`, `|>`, `$`, `@`) or in structured comments (`#' @xr ...`) for pure `.R` packages.
2. **Astral (`ruff` / `uv` / `ty`) + Posit (`air` / `jarl` / `ark`) + `rv` Playbook:** Instead of asking permission to replace the language, deliver a native **Rust** toolchain that respects the R user, accelerates the development cycle 10x, catches errors before execution, and becomes indispensable for humans and agents.
3. **Bun Product Model (Corrected):** A single cohesive binary (`xr`) that eliminates the fatigue of 7 disconnected tools (`Rscript` + `renv`/`pak` + `testthat` + `roxygen2` + `air` + `jarl` + `R CMD check`), using an immediate hybrid execution strategy while the agentic factory verifies bit-for-bit parity against the `r-source` oracle.

---

## 2. Pillar 1: `rustc`-Style Compiler with Dual-Channel Diagnostics (`DiagnosticIR`)

Today, R's feedback loop for coding agents and learners is poor: errors explode late (often inside C calls after 20 minutes of compute), without exact sub-expression spans and with opaque messages (`object of type 'closure' is not subsettable`, `NA/NaN/Inf in foreign function call`).

`xr` separates the **formal semantic engine** from its **presentation**, emitting a single deterministic `DiagnosticIR` with two views:

### 2.1 Agent Channel (`--format=agent-json` / MCP server, `<10 ms`, 100% deterministic)
- Stable, unique code (`XR0104`, `XR0201`, etc.).
- Exact span (`file`, byte range, `start_line:start_col..end_line:end_col`).
- Expected vs. observed type or `DataFrame` schema at that point in the flow.
- Automatic detection of *shadowing* against the `base`/`stats`/`utils` search path (e.g., `df` resolving to `stats::df` or `data` to `utils::data` when the user forgot to define the local variable).
- Auto-applicable patch (*machine-applicable fix-it* with `span` + `replacement`) so an agent can fix the error in 1 turn without wasting context on prose.

### 2.2 Human / Learner Channel (`xr explain <CODE>` and pedagogical mode in REPL/CLI)
- Natural language is for the **human who is learning**, not for inflating agent prompts or slowing down the runtime with LLM calls on every error.
- Below the `rustc`-style visual block (leveraging the span and autofix architecture from `refs/jarl`), `xr` provides deterministic, curated pedagogical explanations — fed exclusively by the real symbols, types, and dimensions in `DiagnosticIR` — teaching *why* R behaved that way (e.g., what a *closure* in `stats` is, what `drop = TRUE` means, or how *partial matching* works).

---

## 3. Pillar 2: `Bun`-Style Speed and Integration in Rust (Fixing Bun's 3 Mistakes)

From `refs/bun` we adopt the product and ultra-low-latency systems design, while **explicitly correcting Bun's three historical mistakes**:

| Lesson from `Bun` | What `xr` adopts | What `xr` fixes (Roast of Bun) |
|---|---|---|
| **Single Binary (`bun run/install/test`)** | Single binary: `xr run`, `xr check`, `xr fmt`, `xr add`, `xr install`, `xr test`, `xr mcp`, `xr explain`, `xr build --cran`. | Everything integrated on already-proven MIT foundations in Rust (`refs/air`, `refs/jarl`, `refs/ark`, `refs/rv`). |
| **"JSC" Strategy (Don't rewrite the entire engine on Day 1)** | In v0.1–v0.5, the in-memory frontend/typechecker/transpiler (`<2 ms`) runs over embedded `libR` via `refs/ark` (`libr`/`harp`), intercepting errors before `longjmp` and injecting zero-copy Arrow/SIMD columnar I/O (`NA_REAL = IEEE-754 NaN 0x7a2`, `NA_INTEGER = INT32_MIN`). | **Fix #1 (Memory safety):** Bun chose Zig and suffered an epidemic of segfaults; `xr` uses Rust + arenas (`bumpalo` with `u32` indices like `oxc`) to achieve L1/L2 cache locality without *segfaults*. **Fix #2 (Typecheck by default):** `bun run file.ts` ignores type errors; `xr run` DOES run ultra-fast `xr check` by default (with optional explicit `--no-check`). |
| **Syscall CAS Package Manager** | Evolution of `refs/rv`: global content-addressed store (CAS) + `ioctl_ficlone` (CoW reflinks) / hardlinks on Linux to create environments in `<200 ms` without copying thousands of `.rdb` files. | **Fix #3 (Auditable lockfile):** Bun launched binary `bun.lockb` and had to backtrack in 1.2 because it was impossible to review in Git PRs. `xr.lock` will be **clean, deterministic text** for Git, backed by a binary `mmap` index only in the local cache. |

---

## 4. Pillar 3: R's 4 Ergonomic Jewels (Taming `PROMSXP` and NSE Without Removing Them)

The reason scientists love R and traditional compilers fail on R is the combination of **Lazy Evaluation (`PROMSXP` = `{expr, env, value}`)** and **Non-Standard Evaluation (`substitute`, `eval`, `parent.frame`)**.

Instead of banning NSE, `xr` surgically separates the **99% of ergonomic NSE (Data-Masking and Formulas)** from the **1% of toxic NSE** (`eval(parse(text=...))`, silent mutation of `parent.frame()`), preserving R's 4 jewels intact:

1. **Jewel 1 — Native pipe `|>` with left-to-right type flow:**
   Being pure syntactic rewriting (`df |> f(a)` $\equiv$ `f(df, a)`), the typechecker propagates the exact `DataFrame` schema step by step, enabling column autocompletion and chained validation.
2. **Jewel 2 — Static `df$col` (zero *partial matching*, zero silent `NULL`):**
   Same `df$lat` syntax. On a known `DataFrame<{...}>` (annotated or inferred from Parquet/CSV/constructor), `xr check` verifies in `<5 ms` exact column existence and nullability (`!na`), suggesting the closest name on typos (`XR0201`).
3. **Jewel 3 — `Formula<Response, Terms, in D>` as first-class types:**
   The compiler parses the Wilkinson-Rogers formula grammar (`~`, `+`, `*`, `:`, `|`, `I()`) at compile time and validates every term against `D`'s columns (and the local lexical scope). When transpiling/executing, it prunes the `.Environment` captured by the formula to prevent multi-gigabyte memory leaks in `saveRDS()`.
4. **Jewel 4 — *Scoped Data-Masking* (`Scoped<T, D>`) for `dplyr`, `subset`, and `ggplot2::aes`:**
   Normal parameters use predictable strict evaluation; parameters annotated with `Scoped<Ret, D>` (in `.xr` code or `.d.xr` headers) open a hybrid virtual scope (`columns of D` + `caller local variables`) during static checking and compute the resulting schema in verbs such as `mutate` or `select`. The 1% of toxic NSE is confined behind an explicit `dynamic`/`unsafe` mark (allowed when consuming legacy packages, blocked in strict mode for agents).

---

## 5. Pillar 4: Clean-Room Boundary (`ADR-003`), CRAN, and `r-source` Oracle

- **Strict GPL-2+ isolation:** All `xr` source code is built exclusively on **MIT** crates (`refs/air`, `refs/jarl`, `refs/ark`, `refs/rv`) and original Rust code under the MIT license. `refs/r-source` (GPL-2+) is never copied into or linked inside the `xr` compiler.
- **Bidirectional backward compatibility with CRAN:**
  - *Backward (`xr build --cran`):* The transpiler applies *type erasure* and emits clean `DESCRIPTION` + `NAMESPACE` + `R/*.R` that passes `R CMD check --as-cran` on any standard GNU R installation.
  - *Forward (Differential Oracle + `.d.xr` Harvester):* `xr-oracle-harness` runs `refs/r-source` **out-of-process** (`stdin`/`stdout`/JSON communication) to: (a) perform continuous differential fuzzing when we implement our own SIMD/Cranelift kernels, and (b) automatically execute CRAN package examples and tests on servers/clusters to harvest their observed real signatures (`.d.xr`) without hand-writing thousands of definitions.

---

## 6. Open Questions and Falsifiable Hypotheses for the DiDAL Forum (Round 1)

1. **Unambiguous grammar (`air` + `gram.y`):** Where exactly do `x: Type` annotations, `: Type` return types, and `DataFrame<{...}>` collide with the real grammar of `refs/r-source/src/main/gram.y` and `refs/air/crates/air_r_parser` (sequence operator `:`, formulas `~`, `|>`, `<-`, S4 `@`)?
2. **NSE and `PROMSXP` edge cases (`eval.c` + `ark`):** Which real R constructs (`...`, `missing()`, conditional lazy evaluation `if (cond) a else b`, S3/S4/S7) break the binary "95% Strict Path / 5% Scoped Data-Masking" model?
3. **Exact `DiagnosticIR` design (`jarl` + `errors.c`):** What is the minimal sufficient `DiagnosticIR` schema to simultaneously serve agents (`--format=agent-json` with applicable *fix-its*) and human learners (`xr explain`), and how to intercept C/R errors in `libr` before `longjmp` without corrupting the stack?
4. **Bun-style architecture (`bun` + `ark` + `rv`):** Is it viable to achieve `<15 ms` latency in `xr check` and `<50 ms` startup in `xr run` by embedding `libR`, or which part of `libR` dominates startup time and how is it mitigated (daemon/CoW snapshot)?
5. **Legal boundary and `.d.xr` harvesting (`ADR-003`):** Do the per-process boundary with `r-source` and dynamic use of `libr` (`refs/ark`) keep `xr`'s MIT license clean, and what real precision does dynamic `.d.xr` type harvesting achieve on complex CRAN packages (`terra`, `data.table`, `dplyr`)?
6. **MVP scoping (4–8 weeks):** What is the minimal subset of `xr` that delivers the highest measurable impact for AI agents and the R community without falling into *scope creep*?
