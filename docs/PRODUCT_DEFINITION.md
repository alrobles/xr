# `xr` (Extended R) — Formal Product Definition (`v0.1`)

> **Organization:** alrobles Factory · **Compiler/CLI License:** MIT  
> **Status:** v0.1 Contract adjudicated after DiDAL Round 1 (`b1303651405f`) and Tripartite Round 2 (`f73e8265f303`), ready for Commit 0 / Sprint 1A execution.

---

## 1. Value Proposition and Target Users

`xr` is a **gradually typed superset of R** (`.xr` extension, `#' @xr` compatible mode in `.R`) and a **unified toolchain in a single Rust binary** designed for three complementary audiences:

1. **Autonomous coding agents (AI):** Static verification without booting R (`<15 ms` experimental target on medium scripts), deterministic diagnostics `--format=agent-json` / MCP (`xr.diagnostic.v1`) with search-path fallback detection (`stats::df`, `package:datasets::iris`), and auto-applicable patches safe under multibyte UTF-8, tabs, and comments.
2. **Scientists and R package developers:** Full backward compatibility (every valid `.R` script is a valid `.xr` script), preservation of R's 4 ergonomic jewels (`|>`, `df$col`, `Formula`, `Scoped` data-masking), type erasure toward CRAN (`xr build --cran`), and a deterministic package manager with textual `xr.lock` and verifiable CAS.
3. **Humans learning R:** Deterministic pedagogical channel `xr explain <CODE>` and `--explain`, **zero LLMs at runtime**, interpolating exclusively verified facts from `DiagnosticIR` into audited templates.

### Explicit `v0.1` Non-Goals (Scope Creep Control)
- **NO** reimplementation in `v0.1` of GNU R's ~700 C/Fortran statistical primitives or a custom Cranelift JIT.
- **NO** distribution, linking, or `dlopen` of `libR.so` inside the `xr` binary (`ADR-003`).
- **NO** Arrow *zero-copy* optimizations promised in `v0.1` (deferred to `v0.2` with explicit guard `null_count == 0 && min != i32::MIN` and per-`SEXPTYPE` matrix).
- **NO** `warnPartialMatchDollar = TRUE` enabled by default on legacy code, nor default pruning of formula `.Environment`.
- **NO** dependency on massive dynamic harvesting on `kuhpc` or on `reumanlab-alpha` to deliver the `v0.1` core.

---

## 2. `.xr` EBNF Grammar Specification and *Type Erasure* Contract

Following empirical verification against GNU R 4.3.3 (`parse()`) and `refs/air/crates/air_r_parser/src/lexer.rs`, the `.xr` grammar restricts annotations to verified slots and incorporates lexical guards against line breaks and separators:

```ebnf
(* 1. Formal parameters: ':' after SYMBOL is an error in gram.y:L559-565 *)
TypedParam     := Ident ":" TypeExpr [ "=" ExprOrHelp ]
                | "..." [ ":" TypeExpr ] ;

(* 2. Typed function: '{' mandatory after ': TypeExpr' as LL(1) sentinel *)
TypedFunction  := ("function" | "\\") "(" ParamList? ")"
                  ( ":" TypeExpr Block | ExprOrAssign ) ;
Block          := "{" ExprList? "}" ;

(* 3. For-loop variable: ':' after SYMBOL before 'in' is an error in gram.y:L533 *)
TypedFor       := "for" "(" Ident ":" TypeExpr "in" Expr ")" Expr ;

(* 4. Explicit local ascription: '<:' without unparenthesized '\n' in TypeExpr *)
(*    Only '=' in expr_or_assign_or_help context (never in if/while/for or f(x=1)) *)
LocalTypedBind := Ident "<:" InlineTypeExpr ("<-" | "=") ExprOrAssign ;

(* 5. Top-level nominal declaration: statement start and !has_preceding_line_break() *)
TypeDecl       := "type" Ident TypeParams? "=" TypeExpr ";"? ;

(* 6. Generic instantiation: '::<' without unparenthesized '\n' inside '<...>' *)
TurbofishCall  := Expr "::" "<" InlineTypeArgList ">" "(" ArgList? ")" ;

(* 7. Type Language (TypeExpr lexical mode: splits '>=' and '..', forbids Expr) *)
TypeExpr       := PrimaryType Nullability? ;
PrimaryType    := BaseType
                | "DataFrame" "<" "{" FieldList? RowTail? "}" ">"
                | "Formula" "<" TypeExpr "," TypeExpr "," "in" TypeExpr ">"
                | "Scoped" "<" TypeExpr "," TypeExpr ">"
                | Ident TypeArgs? ;
RowTail        := ".." Ident? ;
Nullability    := "?"     (* NILSXP / NULL; requires !has_preceding_line_break() *)
                | "!na" ; (* No element-wise NA/NaN; adjacent without '\n' *)
```

### Verifiable *Type Erasure* Contract (`xr build --cran`)
1. **Prohibition in `v0.1` of unparenthesized `\n`** inside `<: TypeExpr` and `::<TypeArgList>` (prevents erasing `f::<\n T \n>(1)` into `f\n(1)`, which R silently parses as two statements).
2. **Consumption of `;` in `TypeDecl`:** If `type X = T;` ends with `;`, erasure includes the `;` (prevents `   ; x <- 1`, which is invalid in `gram.y`).
3. **Column and byte preservation:** In R all horizontal whitespace is ASCII; erasure replaces each removed UTF-8 codepoint with 1 ASCII space `' '` and **preserves `\t` and `\n` intact** (or emits `#line` when collapsing line breaks), verifying via `Rscript -e "parse(...); getParseData()"` identical statement counts and line/column correspondence.

---

## 3. Two-Layer Compilation Architecture (`CST -> HIR Arena`)

1. **Layer 1 — Lossless CST (`xr-syntax` vendoring `air_r_syntax`/`air_r_parser`):** Extends the closed `RSyntaxKind` enum with `XR_*` nodes while maintaining a single lossless `RSyntaxNode = SyntaxNode<RLanguage>` for `xr fmt`, trivia-safe fixes, and *type erasure*.
2. **Layer 2 — Arena HIR (`xr-hir` over `bumpalo`):** Linear $O(N)$ lowering to compact `u32` indices (`NodeId`, `TypeId`, `RowVarId`) for fast inference and checking.

---

## 4. Gradual Type System and R's 4 Ergonomic Jewels

The type domain separates four independent axes: **value presence** (`T` vs `T?` union with `NULL`), **element-wise absence of `NA`/`NaN`** (`T!na` as a refinement lost on `integer.max + 1L` overflow, out-of-bounds indexing, or `0/0`), **cardinality** (including `length == 0`), and **argument omission** (`missing()`). The `v0.1` model is explicitly declared **gradual typing *sound-modulo-dynamic*** (every `dynamic` boundary loses refinements unless proven).

1. **Jewel 1 — Native pipe `|>` with `_`:** Supports the `_` placeholder in named arguments and extractor chains (`x |> _$a[[1]]`), rejecting multiple `_` or nesting (`x |> f(g(_))`), with 2-phase resolution for `lm(formula, data = _)` and without introducing temporaries that force promises.
2. **Jewel 2 — Static `df$col` with trivalent logic in `DataFrame<{ col: T, ..R }>`:** `RowSchema` distinguishes **proven presence (`Present(T)`)**, **proven absence (`Absent`)**, and **unknown presence (`UnknownInOpenRow`)**. Only closed rows emit hard error `XR0201` for a missing column; open rows preserve untouched columns (`..R`, with label exclusion) and degrade to `dynamic` on unknown S3/S4 dispatch or by-reference effects. In the `v0.1` runtime, R semantics remain intact (`warnPartialMatchDollar` only under opt-in `--strict-runtime`).
3. **Jewel 3 — `Formula<Response, Terms, in D>` *(deferred to `v0.2`)*:** In `v0.1`, `.Environment` is not pruned automatically (to avoid breaking mutable bindings, promises, or active bindings); in `v0.2`, heavy captures will be diagnosed and pruning to `slim-env` will be an explicit, documented *snapshot* operation.
4. **Jewel 4 — `Scoped<T, D>` and `PROMSXP` *(generalization deferred to `v0.2`)*:** In `v0.1`, R functions preserve `PROMSXP`, `missing()`, `...` (`DOTSXP`), and their states (`unforced`, `evaluating`, `interrupted`, `evaluated`) intact. Data-masking support in `v0.1` is limited to ~25 explicit Tier-0 stubs without transforming the runtime.

---

## 5. `DiagnosticIR` Schema (`xr.diagnostic.v1`) and Dual Channel

- **Frozen JSON Schema (`docs/schemas/xr.diagnostic.v1.json` at Commit 0):**
  - `schema_version ("xr.diagnostic.v1")`, `code`, `severity`, `phase`, `document_version`.
  - `primary_span` and `labels` with half-open ranges `[start, end)`, UTF-8 bytes, **1-based** `line/col` for CLI/srcref and **0-based UTF-16** for MCP/LSP.
  - `facts: DiagnosticFacts` (typed algebraic enum with `SymbolKind`, `ResolutionMode`, and `Certainty`: `ProvenClosedProfile | PossibleDynamicSearchPath`).
  - `fixes: Vec<CandidateFix>` with `applicability` (`MachineApplicable | MaybeIncorrect | HasPlaceholders`), requiring proof of non-overlap, comment/trivia preservation, clean re-parsing, and disappearance of the target diagnostic. `MachineApplicable` is **never** emitted when the search path is uncertain.
- **Full base manifest:** Generated in R from **attached environments + namespace exports** of the 7 base packages (~2,778 attached entries, capturing the 104 `LazyData` objects from `package:datasets` such as `iris` and `mtcars` tagged with their `SymbolKind`).
- **Human Channel (`xr explain`):** Static `&'static ExplainTemplate` templates verified with `insta`, zero LLMs at runtime.

---

## 6. Execution (`xr-worker`), Memory, and `xr.lock`

- **`v0.1` Execution (`xr-worker`):** `xr` binary with **0% dependency on `libr`/`libR`**. For `xr run` / `xr test`, `xr-worker` in `v0.1` runs a **clean `Rscript --vanilla` interpreter per invocation** via `oak_r_process` (guaranteeing full isolation of `.GlobalEnv`, `options()`, RNG, and zero `longjmp` UB). Zygote `fork()` CoW persistence + `C-unwind` barrier and the Arrow layout (`null_count == 0 && min != i32::MIN`) are reserved for `v0.2` following a memory ADR and sanitizer tests.
- **Packages (`xr.toml` + `xr.lock`):** `xr.lock` is sorted canonical TOML with mandatory **`sha256` over the source tarball** for all origins and `d_xr_sha256`; `abi_fingerprint` lives only as a local cache key (not in shared cross-OS `xr.lock`). The CAS uses atomic publishing, `0444`/`0555` permissions, `statx`/`tree_sha256` verification on `ext4` against accidental same-UID mutation, and `$TMPDIR` staging on HPC/BeeGFS.

---

## 7. Frozen MVP Scope (`v0.1`, 6 Weeks + `Go/No-Go` Gate)

- **Commit 0 / Sprint 1A (Sequential on `reumanlab`):** Root `Cargo.toml`, unified vendoring of `air_r_syntax`/`air_r_parser` (`RSyntaxKind` + `XR_*`), real `SyntaxNode` interchange test, `docs/schemas/xr.diagnostic.v1.json`, `cargo deny check bans` green, and `rustup` provisioned on `gamma` and `delta`.
- **Sprint 1 (Wk 1–2):** `xr-syntax` + `xr fmt` + `xr build --cran` (1:1 `proptest` on R 4.3.3) and `xr-diagnostic` (`agent-json` UTF-8/UTF-16 + `xr explain` with `insta`).
- **Sprint 2 (Wk 3–4):** `xr-hir` (`bumpalo`) + `xr-types` (`T?`/`T!na`/`missing` axes, trivalent `DataFrame<{..., ..R}>`, `|>`, `df$col`, full base manifest, ~25 Tier-0 stubs) + **Vertical-slice `Go/No-Go` Gate and `hyperfine` benchmark**.
- **Sprint 3 (Wk 5–6):** `xr-mcp`, `xr-pkg` (`xr.lock` + `0444` CAS), `xr-worker` `v0.1` (clean `Rscript --vanilla`), and static parse/erasure oracle on `kuhpc` over a pre-mirrored sample.
