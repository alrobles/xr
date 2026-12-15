# `xr` (Extended R) — Contrato de Desarrollo Spec-Driven (`alrobles Factory`)

> **Organización:** alrobles Factory · **Paradigma:** Orchestrator-Signed Agentic Factory  
> **Políticas vinculantes:** `alrobles/knowledgebase` (`working-philosophy.md`, `POLICY-ku-network-separation.md`, `POLICY-no-chinese-ai.md`) y [ADR-003-clean-room-gpl-boundary.md](ADR-003-clean-room-gpl-boundary.md).

---

## 1. Principios de Ingeniería (Spec-First)

1. **Especificar antes de generar código:** Ningún crate se implementa sin su especificación de tipos/datos y pruebas falsables aprobadas en [PRODUCT_DEFINITION.md](PRODUCT_DEFINITION.md).
2. **Commit 0 Secuencial antes de paralelizar:** No se abren ramas paralelas en la flota hasta que `ku-node-1` cierre el Commit 0 (`Cargo.toml` raíz, `Cargo.lock`, vendoring de `air_r_syntax`/`air_r_parser`, JSON Schema `xr.diagnostic.v1` y `cargo metadata --locked` verde).
3. **Revisión cruzada clean-room estricta (`Autor != Verificador`):** Todo PR/rama requiere un verificador independiente y disjunto del autor (ver matriz recíproca en [FLEET_WORK_DIVISION.md](FLEET_WORK_DIVISION.md)).
4. **Higiene cero-rutas y cero-secretos:** Prohibido versionar rutas literales de máquina/clúster o credenciales.

---

## 2. Topología del Cargo Workspace y Estrategia de Unificación CST

Tras verificar en `refs/` que `air` fija `biome_rowan` `0.7.3` (`9d3f750b`), mientras `jarl` y `ark` fijan `0.7.0` (`8c43bc0b`, con `aether_*` en `ark`), un `[patch]` declarativo aislado no basta para extender el enum cerrado `RSyntaxKind`.

**Decisión contractual:**
- `crates/xr-syntax/` **vendorea `air_r_syntax` y `air_r_parser`** (revisión base `air @ 7c001ea` + `biome_rowan @ 9d3f750b`, MIT), extendiendo `r.ungram` con variantes `XR_*` bajo un único `RSyntaxNode = SyntaxNode<RLanguage>`.
- `xr-diagnostic` se construye limpio implementando el esquema `xr.diagnostic.v1` sobre `annotate_snippets` y `xr-syntax` (sin arrastrar el `to_skip` ni dependencias Cargo conflictivas de `jarl`/`ark`), usando `oak_r_process` únicamente en `xr-worker` separado.
- **Prueba obligatoria de identidad CST:** `cargo tree -d` sin duplicados de `biome_rowan` y test de integración pasando un `RSyntaxNode` con nodos `XR_*` entre `xr-syntax`, `xr-hir` y `xr-diagnostic`.

```text
xr-devel/
├── Cargo.toml                  # Workspace raíz + Cargo.lock comprometido
├── deny.toml                   # Reglas cargo-deny (licenses + bans contra libr/harp/libloading)
├── docs/schemas/               # xr.diagnostic.v1.json (congelado en Commit 0)
├── crates/
│   ├── xr-syntax/              # MIT: air_r_syntax/air_r_parser vendoreados + XR_* + erasure
│   ├── xr-diagnostic/          # MIT: DiagnosticIR v1, UTF-8/UTF-16, fixes trivia-safe, xr explain
│   ├── xr-hir/                 # MIT: lowering O(N) RSyntaxNode -> arena bumpalo (u32 IDs)
│   ├── xr-types/               # MIT: ejes T?/T!na/missing, RowSchema trivalente, |>, df$col, stubs
│   ├── xr-transpile/           # MIT: emisor .xr -> .R y generador CRAN (xr build --cran)
│   ├── xr-pkg/                 # MIT: evolución de rv con xr.lock TOML (sha256) y CAS verificable
│   ├── xr-mcp/                 # MIT: servidor MCP + LSP incremental sobre xr-syntax / xr-types
│   ├── xr-cli/                 # MIT: binario único `xr` (0% dependencia en libr/libR)
│   ├── xr-worker/              # Binario auxiliar separado: v0.1 Rscript --vanilla vía oak_r_process
│   └── xr-oracle-harness/      # Runner diferencial fuera de proceso contra r-source
├── stubs/tier0/                # ~25 cabeceras .d.xr curadas
└── tests/                      # Fixtures UTF-8/tabs/CRLF, snapshots insta y proptest
```

---

## 3. Frontera Legal Clean-Room (`ADR-003`)

Regida íntegramente por [ADR-003-clean-room-gpl-boundary.md](ADR-003-clean-room-gpl-boundary.md): separación estricta en tres artefactos (`xr` MIT puro, `xr-worker` en proceso separado sin distribuir `libR.so`, `xr-oracle-harness` fuera de proceso contra `r-source` GPL-2+).

---

## 4. Compuertas Deterministas Obligatorias (CI y Pre-Merge)

1. **Formato y Lint Rust:** `cargo fmt --check` y `cargo clippy --workspace --all-targets -- -D warnings`.
2. **Pruebas y Snapshots:** `cargo test --workspace` (`insta` para `xr explain` y `agent-json`, `proptest` diferencial de erasure/srcref contra `Rscript --vanilla -e parse()` con Unicode, tabs, CRLF, `\n` y `;`).
3. **Auditoría Legal y de Grafo (`cargo-deny`):** `cargo deny check licenses` **y** `cargo deny check bans` (verificando 0 presencia de `libr`, `harp` o `libloading` en `xr-cli` y crates estáticos) + `cargo tree -d`.
4. **No-Regresión CRAN:** Corpus `.R` real y validación `xr build --cran` + `R CMD check --as-cran` en nodo clean-room.
5. **Benchmarks Reproducibles (`hyperfine`):** Medición `p50`/`p95` en build `--release` sobre corpus fijo (3 tamaños + esquemas anchos), reportando desglose `parse`/`lowering`/`typeck`/`diag` y `cold` vs `warm` worker.
6. **Higiene Cero-Secretos y Cero-Rutas:** Escaneo sin coincidencias de rutas locales de host/clúster ni secretos antes de sincronizar o hacer commit.
7. **Límite de Tamaño por Archivo (`<= 800 LOC`):** Todo archivo `.rs` propio del proyecto debe mantenerse `<= 800 LOC`; el código generado/vendorizado bajo `crates/xr-syntax/vendor/**` (`air_r_syntax`, `air_r_factory`, `air_r_parser` bajo licencia MIT) queda explícitamente exento de esta regla.
