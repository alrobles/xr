# `xr` (Extended R) — Definición Formal del Producto (`v0.1`)

> **Organización:** alrobles Factory · **Licencia del compilador/CLI:** MIT  
> **Estado:** Contrato v0.1 adjudicado tras DiDAL Ronda 1 (`b1303651405f`) y Ronda 2 Tripartita (`f73e8265f303`), listo para ejecución de Commit 0 / Sprint 1A.

---

## 1. Propuesta de Valor y Usuarios Objetivo

`xr` es un **superset tipado gradual de R** (extensión `.xr`, modo compatible `#' @xr` en `.R`) y una **cadena de herramientas unificada en un solo binario Rust** diseñada para tres audiencias complementarias:

1. **Agentes de código autónomos (IA):** Verificación estática sin arrancar R (`<15 ms` como objetivo experimental en scripts medianos), diagnósticos deterministas `--format=agent-json` / MCP (`xr.diagnostic.v1`) con detección de fallback al search path (`stats::df`, `package:datasets::iris`) y parches aplicables automáticamente seguros ante UTF-8 multibyte, tabuladores y comentarios.
2. **Científicos y desarrolladores de paquetes R:** Retrocompatibilidad total (todo script `.R` válido es `.xr` válido), preservación de las 4 joyas ergonómicas de R (`|>`, `df$col`, `Formula`, `Scoped` data-masking), borrado de tipos hacia CRAN (`xr build --cran`), y gestor de paquetes determinista con `xr.lock` textual y CAS verificable.
3. **Humanos que aprenden R:** Canal pedagógico `xr explain <CODE>` y `--explain` determinista, **cero LLMs en runtime**, que interpola exclusivamente hechos verificados del `DiagnosticIR` sobre plantillas auditadas.

### No-Objetivos Explícitos de `v0.1` (Control de *Scope Creep*)
- **NO** se reimplementan en `v0.1` las ~700 primitivas estadísticas C/Fortran de GNU R ni un JIT propio en Cranelift.
- **NO** se distribuye, enlaza ni hace `dlopen` de `libR.so` dentro del binario `xr` (`ADR-003`).
- **NO** se prometen optimizaciones *zero-copy* Arrow en `v0.1` (diferidas a `v0.2` con guardia explícita `null_count == 0 && min != i32::MIN` y matriz por `SEXPTYPE`).
- **NO** se activa `warnPartialMatchDollar = TRUE` por defecto en código legacy ni se podan `.Environment` de fórmulas por defecto.
- **NO** se depende de cosecha dinámica masiva en `kuhpc` ni de `reumanlab-alpha` para entregar el núcleo `v0.1`.

---

## 2. Especificación Gramatical EBNF `.xr` y Contrato de *Type Erasure*

Tras la verificación empírica contra GNU R 4.3.3 (`parse()`) y `refs/air/crates/air_r_parser/src/lexer.rs`, la gramática `.xr` restringe sus anotaciones a huecos verificados e incorpora guardas léxicas contra saltos de línea y separadores:

```ebnf
(* 1. Parámetros formales: ':' tras SYMBOL es error en gram.y:L559-565 *)
TypedParam     := Ident ":" TypeExpr [ "=" ExprOrHelp ]
                | "..." [ ":" TypeExpr ] ;

(* 2. Función tipada: '{' obligatorio tras ': TypeExpr' como centinela LL(1) *)
TypedFunction  := ("function" | "\\") "(" ParamList? ")"
                  ( ":" TypeExpr Block | ExprOrAssign ) ;
Block          := "{" ExprList? "}" ;

(* 3. Variable de bucle for: ':' tras SYMBOL antes de 'in' es error en gram.y:L533 *)
TypedFor       := "for" "(" Ident ":" TypeExpr "in" Expr ")" Expr ;

(* 4. Adscripción local explícita: '<:' sin '\n' no parentizados en TypeExpr *)
(*    Solo '=' en contexto expr_or_assign_or_help (nunca en if/while/for o f(x=1)) *)
LocalTypedBind := Ident "<:" InlineTypeExpr ("<-" | "=") ExprOrAssign ;

(* 5. Declaración nominal top-level: inicio de sentencia y !has_preceding_line_break() *)
TypeDecl       := "type" Ident TypeParams? "=" TypeExpr ";"? ;

(* 6. Instanciación genérica: '::<' sin '\n' no parentizados dentro de '<...>' *)
TurbofishCall  := Expr "::" "<" InlineTypeArgList ">" "(" ArgList? ")" ;

(* 7. Lenguaje de Tipos (modo léxico TypeExpr: divide '>=' y '..', prohíbe Expr) *)
TypeExpr       := PrimaryType Nullability? ;
PrimaryType    := BaseType
                | "DataFrame" "<" "{" FieldList? RowTail? "}" ">"
                | "Formula" "<" TypeExpr "," TypeExpr "," "in" TypeExpr ">"
                | "Scoped" "<" TypeExpr "," TypeExpr ">"
                | Ident TypeArgs? ;
RowTail        := ".." Ident? ;
Nullability    := "?"     (* NILSXP / NULL; exige !has_preceding_line_break() *)
                | "!na" ; (* Sin NA/NaN por elemento; adyacente sin '\n' *)
```

### Contrato Verificable de *Type Erasure* (`xr build --cran`)
1. **Prohibición en `v0.1` de `\n` no parentizados** dentro de `<: TypeExpr` y `::<TypeArgList>` (evita que borrar `f::<\n T \n>(1)` produzca `f\n(1)` que R parsea en silencio como dos sentencias).
2. **Consumo de `;` en `TypeDecl`:** Si `type X = T;` termina en `;`, el borrado incluye el `;` (evita `   ; x <- 1` inválido en `gram.y`).
3. **Preservación de columnas y bytes:** En R todo whitespace horizontal es ASCII; el borrado sustituye cada codepoint UTF-8 eliminado por 1 espacio ASCII `' '` y **preserva `\t` y `\n` intactos** (o emite `#line` cuando colapse saltos), verificando con `Rscript -e "parse(...); getParseData()"` igualdad de conteo de sentencias y correspondencia de líneas/columnas.

---

## 3. Arquitectura de Compilación en Dos Capas (`CST -> HIR Arena`)

1. **Capa 1 — Lossless CST (`xr-syntax` vendoreando `air_r_syntax`/`air_r_parser`):** Extiende el enum cerrado `RSyntaxKind` con nodos `XR_*` manteniendo un único `RSyntaxNode = SyntaxNode<RLanguage>` lossless para `xr fmt`, fixes trivia-safe y *type erasure*.
2. **Capa 2 — Arena HIR (`xr-hir` sobre `bumpalo`):** Lowering lineal $O(N)$ a índices compactos `u32` (`NodeId`, `TypeId`, `RowVarId`) para inferencia y chequeo rápido.

---

## 4. Sistema de Tipos Graduales y las 4 Joyas Ergonómicas de R

El dominio de tipos separa cuatro ejes independientes: **presencia de valor** (`T` vs `T?` unión con `NULL`), **ausencia de `NA`/`NaN` por elemento** (`T!na` como refinamiento perdido ante overflow `integer.max + 1L`, indexación fuera de rango o `0/0`), **cardinalidad** (incluyendo `length == 0`) y **omisión de argumento** (`missing()`). El modelo de `v0.1` se declara explícitamente **tipado gradual *sound-modulo-dynamic*** (toda frontera `dynamic` pierde refinamientos salvo prueba).

1. **Joya 1 — Pipe nativo `|>` con `_`:** Soporta placeholder `_` en argumentos nombrados y cadenas de extractores (`x |> _$a[[1]]`), rechazando múltiples `_` o anidamiento (`x |> f(g(_))`), con resolución en 2 fases para `lm(formula, data = _)` y sin introducir temporales que fuercen promesas.
2. **Joya 2 — `df$col` estático con lógica trivalente en `DataFrame<{ col: T, ..R }>`:** `RowSchema` distingue **presencia demostrada (`Present(T)`)**, **ausencia demostrada (`Absent`)** y **presencia desconocida (`UnknownInOpenRow`)**. Solo las filas cerradas emiten error duro `XR0201` por columna ausente; las filas abiertas preservan columnas no tocadas (`..R`, con exclusión de etiquetas) y degradan a `dynamic` ante despacho S3/S4 desconocido o efectos por referencia. En runtime `v0.1` se conserva la semántica de R intacta (`warnPartialMatchDollar` solo bajo flag opt-in `--strict-runtime`).
3. **Joya 3 — `Formula<Response, Terms, in D>` *(diferida a `v0.2`)*:** En `v0.1` no se poda `.Environment` automáticamente (para no romper bindings mutables, promesas ni active bindings); en `v0.2` se diagnosticarán capturas pesadas y la poda hacia `slim-env` será una operación explícita de *snapshot* documentada.
4. **Joya 4 — `Scoped<T, D>` y `PROMSXP` *(generalización diferida a `v0.2`)*:** En `v0.1` las funciones de R conservan intactos `PROMSXP`, `missing()`, `...` (`DOTSXP`) y sus estados (`no forzada`, `en evaluación`, `interrumpida`, `evaluada`). El soporte de data-masking en `v0.1` se limita a ~25 stubs explícitos Tier-0 sin transformar el runtime.

---

## 5. Esquema `DiagnosticIR` (`xr.diagnostic.v1`) y Canal Dual

- **JSON Schema congelado (`docs/schemas/xr.diagnostic.v1.json` en Commit 0):**
  - `schema_version ("xr.diagnostic.v1")`, `code`, `severity`, `phase`, `document_version`.
  - `primary_span` y `labels` con rangos semiabiertos `[start, end)`, bytes UTF-8, `line/col` **1-based** para CLI/srcref y **0-based UTF-16** para MCP/LSP.
  - `facts: DiagnosticFacts` (enum algebraico tipado con `SymbolKind`, `ResolutionMode` y `Certainty`: `ProvenClosedProfile | PossibleDynamicSearchPath`).
  - `fixes: Vec<CandidateFix>` con `applicability` (`MachineApplicable | MaybeIncorrect | HasPlaceholders`), exigiendo prueba de no-solapamiento, preservación de comentarios/trivia, re-parseo limpio y desaparición del diagnóstico objetivo. **Nunca** se emite `MachineApplicable` cuando el search path es incierto.
- **Manifiesto base completo:** Generado en R desde **entornos adjuntos + namespace exports** de los 7 paquetes base (~2,778 entradas adjuntas, capturando los 104 objetos `LazyData` de `package:datasets` como `iris` y `mtcars` etiquetados con su `SymbolKind`).
- **Canal Humano (`xr explain`):** Plantillas estáticas `&'static ExplainTemplate` verificadas con `insta`, cero LLMs en runtime.

---

## 6. Ejecución (`xr-worker`), Memoria y `xr.lock`

- **Ejecución `v0.1` (`xr-worker`):** Binario `xr` con **0% dependencia en `libr`/`libR`**. Para `xr run` / `xr test`, `xr-worker` en `v0.1` ejecuta un **intérprete `Rscript --vanilla` limpio por invocación** vía `oak_r_process` (garantizando aislamiento total de `.GlobalEnv`, `options()`, RNG y cero `longjmp` UB). La persistencia Zygote `fork()` CoW + barrera `C-unwind` y el layout Arrow (`null_count == 0 && min != i32::MIN`) quedan reservados para `v0.2` tras ADR de memoria y pruebas de sanitizers.
- **Paquetes (`xr.toml` + `xr.lock`):** `xr.lock` es TOML canónico ordenado con **`sha256` obligatorio sobre el tarball fuente** para todos los orígenes y `d_xr_sha256`; el `abi_fingerprint` vive únicamente como llave del caché local (no en `xr.lock` compartido multi-OS). El CAS usa publicación atómica, permisos `0444`/`0555`, verificación `statx`/`tree_sha256` en `ext4` contra mutación accidental del mismo UID, y staging en `$TMPDIR` en HPC/BeeGFS.

---

## 7. Alcance Congelado del MVP (`v0.1`, 6 Semanas + Gate `Go/No-Go`)

- **Commit 0 / Sprint 1A (Secuencial en `reumanlab`):** `Cargo.toml` raíz, vendoring unificado de `air_r_syntax`/`air_r_parser` (`RSyntaxKind` + `XR_*`), prueba de intercambio real de `SyntaxNode`, `docs/schemas/xr.diagnostic.v1.json`, `cargo deny check bans` verde y `rustup` aprovisionado en `gamma` y `delta`.
- **Sprint 1 (Sem 1–2):** `xr-syntax` + `xr fmt` + `xr build --cran` (proptest 1:1 en R 4.3.3) y `xr-diagnostic` (`agent-json` UTF-8/UTF-16 + `xr explain` con `insta`).
- **Sprint 2 (Sem 3–4):** `xr-hir` (`bumpalo`) + `xr-types` (ejes `T?`/`T!na`/`missing`, `DataFrame<{..., ..R}>` trivalente, `|>`, `df$col`, manifiesto base completo, ~25 stubs Tier-0) + **Gate `Go/No-Go` de corte vertical y benchmark `hyperfine`**.
- **Sprint 3 (Sem 5–6):** `xr-mcp`, `xr-pkg` (`xr.lock` + CAS `0444`), `xr-worker` `v0.1` (`Rscript --vanilla` limpio) y oráculo estático de parseo/erasure en `kuhpc` sobre muestra pre-espejada.
