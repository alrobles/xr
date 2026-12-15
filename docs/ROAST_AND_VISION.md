# `xr` (Extended R) — Consolidado del Roast Arquitectónico y Visión de Producto

> [!NOTE]
> **Documento Histórico de Origen (Superseded por Contrato v0.1):** Este documento registra el roast inicial que dio origen al proyecto. Toda decisión normativa vigente sobre gramática, aislamiento de `libR` (prohibido embeber `libR` en `xr`), `xr-worker`, `DiagnosticIR` y alcance MVP vive en [PRODUCT_DEFINITION.md](PRODUCT_DEFINITION.md), [DEVELOPMENT_CONTRACT.md](DEVELOPMENT_CONTRACT.md) y [ADR-003-clean-room-gpl-boundary.md](ADR-003-clean-room-gpl-boundary.md).

> **Organización:** alrobles Factory  
> **Naturaleza del documento:** Base técnica y tesis de diseño para deliberación en el Foro Multi-Agente DiDAL (`didal_ku_forum_v1`), previa a la congelación del Contrato de Desarrollo y la división de trabajo en la flota.

---

## 1. Tesis Estratégica: El Playbook TypeScript + Bun + Astral para R

No buscamos "matar a R" ni repetir el fracaso de proyectos aislados de 2013 (`pqR`, `Renjin`, `FastR`, `Riposte`, `TERR`), que murieron intentando traducir a mano miles de líneas de C de 1993 y rompieron la ABI de CRAN. Tampoco repetimos el error de prototipos recientes (`TypR`, `Vapour`) que inventan palabras clave ajenas (`let`, `fn`, `false`) rompiendo compatibilidad con el código `.R` existente y saboteando a los LLMs entrenados sobre R real.

**La tesis de `xr` combina tres victorias probadas:**
1. **Regla #1 de TypeScript (Superset 100% compatible):** Todo script `.R` válido hoy es un archivo `.xr` válido el Día 1. Las anotaciones de tipos viven únicamente en huecos gramaticales donde R base produce error de sintaxis (cero ambigüedad con `:`, `~`, `|>`, `$`, `@`) o en comentarios estructurados (`#' @xr ...`) para paquetes `.R` puros.
2. **Playbook Astral (`ruff` / `uv` / `ty`) + Posit (`air` / `jarl` / `ark`) + `rv`:** En lugar de pedir permiso para reemplazar el lenguaje, se entrega una cadena de herramientas nativa en **Rust** que respeta al usuario de R, acelera 10x el ciclo de desarrollo, captura errores antes de ejecutar y se vuelve indispensable para humanos y agentes.
3. **Modelo de producto Bun (Corregido):** Un solo binario cohesivo (`xr`) que elimina la fatiga de 7 herramientas desconectadas (`Rscript` + `renv`/`pak` + `testthat` + `roxygen2` + `air` + `jarl` + `R CMD check`), usando una estrategia de ejecución híbrida inmediata mientras la fábrica agéntica verifica paridad bit a bit contra el oráculo `r-source`.

---

## 2. Pilar 1: Compilador estilo `rustc` con Diagnósticos de Doble Canal (`DiagnosticIR`)

Hoy el ciclo de feedback de R para agentes de código y aprendices es deficiente: los errores explotan tarde (a menudo dentro de llamadas C después de 20 minutos de cómputo), sin spans exactos de sub-expresión y con mensajes opacos (`object of type 'closure' is not subsettable`, `NA/NaN/Inf in foreign function call`).

`xr` separa el **motor semántico formal** de su **presentación**, emitiendo un único `DiagnosticIR` determinista con dos vistas:

### 2.1 Canal Agente (`--format=agent-json` / servidor MCP, `<10 ms`, 100% determinista)
- Código estable y único (`XR0104`, `XR0201`, etc.).
- Span exacto (`archivo`, rango de bytes, `línea:col_inicio..línea:col_fin`).
- Tipo o esquema `DataFrame` esperado vs. observado en ese punto del flujo.
- Detección automática de *shadowing* contra el search path de `base`/`stats`/`utils` (p. ej. `df` resolviendo a `stats::df` o `data` a `utils::data` cuando el usuario olvidó definir la variable local).
- Parche aplicable automáticamente (*machine-applicable fix-it* con `span` + `replacement`) para que un agente corrija el error en 1 turno sin gastar contexto en prosa.

### 2.2 Canal Humano / Aprendiz (`xr explain <CODE>` y modo pedagógico en REPL/CLI)
- El lenguaje natural es para el **humano que está aprendiendo**, no para inflar prompts de agentes ni ralentizar el runtime con llamadas a LLMs en cada error.
- Debajo del bloque visual estilo `rustc` (aprovechando la arquitectura de spans y autofixes de `refs/jarl`), `xr` ofrece explicaciones pedagógicas deterministas y curadas —alimentadas exclusivamente por los símbolos, tipos y dimensiones reales del `DiagnosticIR`— que enseñan *por qué* R se comportó así (p. ej. qué es una *closure* en `stats`, qué significa `drop = TRUE` o cómo funciona el *partial matching*).

---

## 3. Pilar 2: Velocidad e Integración estilo `Bun` en Rust (Corrigiendo los 3 Errores de Bun)

De `refs/bun` adoptamos el diseño de producto y de sistemas de ultra-baja latencia, pero **corrigiendo explícitamente los tres errores históricos de Bun**:

| Lección de `Bun` | Qué adopta `xr` | Qué corrige `xr` (Roast a Bun) |
|---|---|---|
| **Single Binary (`bun run/install/test`)** | Binario único: `xr run`, `xr check`, `xr fmt`, `xr add`, `xr install`, `xr test`, `xr mcp`, `xr explain`, `xr build --cran`. | Todo integrado sobre cimientos MIT ya probados en Rust (`refs/air`, `refs/jarl`, `refs/ark`, `refs/rv`). |
| **Estrategia "JSC" (No reescribir todo el motor el Día 1)** | En v0.1–v0.5, el frontend/typechecker/transpilador en memoria (`<2 ms`) ejecuta sobre `libR` embebido vía `refs/ark` (`libr`/`harp`), interceptando errores antes del `longjmp` e inyectando I/O columnar Arrow/SIMD zero-copy (`NA_REAL = IEEE-754 NaN 0x7a2`, `NA_INTEGER = INT32_MIN`). | **Corrección #1 (Seguridad de memoria):** Bun eligió Zig y sufrió una epidemia de segfaults; `xr` usa Rust + arenas (`bumpalo` con índices `u32` tipo `oxc`) para lograr caché L1/L2 sin *segfaults*. **Corrección #2 (Typecheck por defecto):** `bun run file.ts` ignora errores de tipos; `xr run` SÍ corre `xr check` ultrarrápido por defecto (con `--no-check` explícito opcional). |
| **Gestor de paquetes por Syscalls CAS** | Evolución de `refs/rv`: caché global direccionado por contenido (CAS) + `ioctl_ficlone` (CoW reflinks) / hardlinks en Linux para crear entornos en `<200 ms` sin copiar miles de archivos `.rdb`. | **Corrección #3 (Lockfile auditable):** Bun lanzó `bun.lockb` binario y tuvo que recular en 1.2 por ser imposible de revisar en Git PRs. `xr.lock` será **texto limpio y determinista** para Git, respaldado por un índice binario `mmap` únicamente en la caché local. |

---

## 4. Pilar 3: Las 4 Joyas Ergonómicas de R (Domar `PROMSXP` y NSE sin quitarlas)

La razón por la que los científicos aman R y los compiladores tradicionales fracasan en R es la combinación de **Lazy Evaluation (`PROMSXP` = `{expr, env, value}`)** y **Non-Standard Evaluation (`substitute`, `eval`, `parent.frame`)**.

En lugar de prohibir el NSE, `xr` separa con bisturí el **99% de NSE ergonómico (Data-Masking y Fórmulas)** del **1% de NSE tóxico** (`eval(parse(text=...))`, mutación silenciosa de `parent.frame()`), preservando intactas las 4 joyas de R:

1. **Joya 1 — Pipe nativo `|>` con flujo de tipos de izquierda a derecha:**
   Al ser reescritura sintáctica pura (`df |> f(a)` $\equiv$ `f(df, a)`), el typechecker propaga el esquema exacto del `DataFrame` paso a paso, habilitando autocompletado de columnas y validación en cadena.
2. **Joya 2 — `df$col` estático (cero *partial matching*, cero `NULL` silencioso):**
   Misma sintaxis `df$lat`. Sobre un `DataFrame<{...}>` conocido (anotado o inferido desde Parquet/CSV/constructor), `xr check` verifica en `<5 ms` la existencia exacta de la columna y su nulabilidad (`!na`), sugiriendo el nombre más cercano en typos (`XR0201`).
3. **Joya 3 — Fórmulas `Formula<Response, Terms, in D>` como tipos de primera clase:**
   El compilador parsea la gramática de fórmulas Wilkinson-Rogers (`~`, `+`, `*`, `:`, `|`, `I()`) en tiempo de compilación y valida cada término contra las columnas de `D` (y el scope léxico local). Al transpilar/ejecutar, poda el `.Environment` capturado por la fórmula para evitar fugas de memoria multi-gigabyte en `saveRDS()`.
4. **Joya 4 — *Scoped Data-Masking* (`Scoped<T, D>`) para `dplyr`, `subset` y `ggplot2::aes`:**
   Los parámetros normales usan evaluación estricta predecible; los parámetros anotados con `Scoped<Ret, D>` (en código `.xr` o en cabeceras `.d.xr`) abren un scope virtual híbrido (`columnas de D` + `variables locales del caller`) durante el chequeo estático y calculan el esquema resultante en verbos como `mutate` o `select`. El 1% de NSE tóxico queda confinado tras una marca explícita `dynamic`/`unsafe` (permitida al consumir paquetes legacy, bloqueada en modo estricto para agentes).

---

## 5. Pilar 4: Frontera Clean-Room (`ADR-003`), CRAN y Oráculo `r-source`

- **Aislamiento GPL-2+ estricto:** Todo el código fuente de `xr` se construye exclusivamente sobre crates **MIT** (`refs/air`, `refs/jarl`, `refs/ark`, `refs/rv`) y código Rust original bajo licencia MIT. `refs/r-source` (GPL-2+) jamás se copia ni se enlaza dentro del compilador de `xr`.
- **Retrocompatibilidad bidireccional con CRAN:**
  - *Hacia atrás (`xr build --cran`):* El transpilador aplica *type erasure* y emite `DESCRIPTION` + `NAMESPACE` + `R/*.R` limpio que pasa `R CMD check --as-cran` en cualquier instalación estándar de GNU R.
  - *Hacia adelante (Oráculo Diferencial + Cosechador `.d.xr`):* `xr-oracle-harness` ejecuta `refs/r-source` **fuera de proceso** (comunicación por `stdin`/`stdout`/JSON) para: (a) fuzzing diferencial continuo cuando implementemos kernels propios SIMD/Cranelift, y (b) ejecutar automáticamente los ejemplos y tests de paquetes CRAN en servidores/clúster para cosechar sus firmas reales observadas (`.d.xr`) sin escribir miles de definiciones a mano.

---

## 6. Preguntas Abiertas e Hipótesis Falsables para el Foro DiDAL (Ronda 1)

1. **Gramática sin ambigüedad (`air` + `gram.y`):** ¿Dónde chocan exactamente las anotaciones `x: Tipo`, tipos de retorno `: Tipo` y `DataFrame<{...}>` con la gramática real de `refs/r-source/src/main/gram.y` y `refs/air/crates/air_r_parser` (operador secuencia `:`, fórmulas `~`, `|>`, `<-`, S4 `@`)?
2. **Casos borde de NSE y `PROMSXP` (`eval.c` + `ark`):** ¿Qué construcciones reales de R (`...`, `missing()`, evaluación perezosa condicional `if (cond) a else b`, S3/S4/S7) rompen el modelo binario "95% Strict Path / 5% Scoped Data-Masking"?
3. **Diseño exacto de `DiagnosticIR` (`jarl` + `errors.c`):** ¿Cuál es el esquema mínimo suficiente de `DiagnosticIR` para servir simultáneamente a agentes (`--format=agent-json` con *fix-its* aplicables) y a aprendices humanos (`xr explain`), y cómo interceptar errores C/R en `libr` antes de `longjmp` sin corromper la pila?
4. **Arquitectura estilo Bun (`bun` + `ark` + `rv`):** ¿Es viable alcanzar `<15 ms` de latencia en `xr check` y `<50 ms` de arranque en `xr run` embebiendo `libR`, o qué parte de `libR` domina el tiempo de arranque y cómo se mitiga (daemon/snapshot CoW)?
5. **Frontera legal y cosecha `.d.xr` (`ADR-003`):** ¿La frontera por proceso con `r-source` y el uso dinámico de `libr` (`refs/ark`) mantienen limpia la licencia MIT de `xr`, y qué precisión real alcanza la cosecha dinámica de tipos `.d.xr` sobre paquetes CRAN complejos (`terra`, `data.table`, `dplyr`)?
6. **Recorte de MVP (4–8 semanas):** ¿Cuál es el subconjunto mínimo de `xr` que entrega el mayor impacto medible para agentes de IA y comunidad R sin caer en *scope creep*?
