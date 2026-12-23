# `xr` (Extended R) — Spec-Driven Development Contract (`alrobles Factory`)

> **Organization:** alrobles Factory · **Paradigm:** Orchestrator-Signed Agentic Factory  
> **Binding Policies:** `alrobles/knowledgebase` (`working-philosophy.md`, `POLICY-ku-network-separation.md`, `POLICY-no-chinese-ai.md`) and [ADR-003-clean-room-gpl-boundary.md](ADR-003-clean-room-gpl-boundary.md).

---

## 1. Engineering Principles (Spec-First)

1. **Specify before generating code:** No crate is implemented without its data/type specification and falsifiable tests approved in [PRODUCT_DEFINITION.md](PRODUCT_DEFINITION.md).
2. **Sequential Commit 0 before parallelizing:** No parallel branches are opened across the fleet until `reumanlab` closes Commit 0 (root `Cargo.toml`, `Cargo.lock`, vendoring of `air_r_syntax`/`air_r_parser`, JSON Schema `xr.diagnostic.v1`, and passing `cargo metadata --locked`).
3. **Strict clean-room cross-review (`Author != Verifier`):** Every PR/branch requires an independent verifier disjoint from the author (see reciprocal matrix in [FLEET_WORK_DIVISION.md](FLEET_WORK_DIVISION.md)).
4. **Zero-path and zero-secret hygiene:** Committing literal machine/cluster paths or credentials is strictly prohibited.

---

## 2. Cargo Workspace Topology and CST Unification Strategy

After verifying in `refs/` that `air` pins `biome_rowan` `0.7.3` (`9d3f750b`), while `jarl` and `ark` pin `0.7.0` (`8c43bc0b`, with `aether_*` in `ark`), an isolated declarative `[patch]` is insufficient to extend the closed `RSyntaxKind` enum.

**Contractual decision:**
- `crates/xr-syntax/` **vendors `air_r_syntax` and `air_r_parser`** (base revision `air @ 7c001ea` + `biome_rowan @ 9d3f750b`, MIT), extending `r.ungram` with `XR_*` variants under a single `RSyntaxNode = SyntaxNode<RLanguage>`.
- `xr-diagnostic` is built cleanly implementing the `xr.diagnostic.v1` schema on top of `annotate_snippets` and `xr-syntax` (without pulling in `to_skip` or conflicting Cargo dependencies from `jarl`/`ark`), using `oak_r_process` only in the separate `xr-worker`.
- **Mandatory CST identity test:** `cargo tree -d` with zero `biome_rowan` duplicates and an integration test passing an `RSyntaxNode` with `XR_*` nodes across `xr-syntax`, `xr-hir`, and `xr-diagnostic`.

```text
xr-devel/
├── Cargo.toml                  # Root workspace + committed Cargo.lock
├── deny.toml                   # cargo-deny rules (licenses + bans against libr/harp/libloading)
├── docs/schemas/               # xr.diagnostic.v1.json (frozen at Commit 0)
├── crates/
│   ├── xr-syntax/              # MIT: vendored air_r_syntax/air_r_parser + XR_* + erasure
│   ├── xr-diagnostic/          # MIT: DiagnosticIR v1, UTF-8/UTF-16, trivia-safe fixes, xr explain
│   ├── xr-hir/                 # MIT: O(N) lowering RSyntaxNode -> bumpalo arena (u32 IDs)
│   ├── xr-types/               # MIT: T?/T!na/missing axes, trivalent RowSchema, |>, df$col, stubs
│   ├── xr-transpile/           # MIT: .xr -> .R emitter and CRAN generator (xr build --cran)
│   ├── xr-pkg/                 # MIT: evolution of rv with TOML xr.lock (sha256) and verifiable CAS
│   ├── xr-mcp/                 # MIT: MCP server + incremental LSP over xr-syntax / xr-types
│   ├── xr-cli/                 # MIT: single `xr` binary (0% dependency on libr/libR)
│   ├── xr-worker/              # Separate helper binary: v0.1 Rscript --vanilla via oak_r_process
│   └── xr-oracle-harness/      # Out-of-process differential runner against r-source
├── stubs/tier0/                # ~25 curated .d.xr headers
└── tests/                      # UTF-8/tabs/CRLF fixtures, insta snapshots, and proptest
```

---

## 3. Clean-Room Legal Boundary (`ADR-003`)

Governed entirely by [ADR-003-clean-room-gpl-boundary.md](ADR-003-clean-room-gpl-boundary.md): strict separation into three artifacts (`xr` pure MIT, `xr-worker` in a separate process without distributing `libR.so`, `xr-oracle-harness` out-of-process against GPL-2+ `r-source`).

---

## 4. Mandatory Deterministic Gates (CI and Pre-Merge)

1. **Rust Formatting and Lint:** `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
2. **Tests and Snapshots:** `cargo test --workspace` (`insta` for `xr explain` and `agent-json`, differential `proptest` of erasure/srcref against `Rscript --vanilla -e parse()` with Unicode, tabs, CRLF, `\n`, and `;`).
3. **Legal and Graph Audit (`cargo-deny`):** `cargo deny check licenses` **and** `cargo deny check bans` (verifying 0 presence of `libr`, `harp`, or `libloading` in `xr-cli` and static crates) + `cargo tree -d`.
4. **CRAN Non-Regression:** Real `.R` corpus and `xr build --cran` + `R CMD check --as-cran` validation on a clean-room node.
5. **Reproducible Benchmarks (`hyperfine`):** `p50`/`p95` measurement in `--release` build over a fixed corpus (3 sizes + wide schemas), reporting `parse`/`lowering`/`typecheck`/`diag` breakdown and `cold` vs `warm` worker.
6. **Zero-Secret and Zero-Path Hygiene:** Scan with zero matches for local host/cluster paths or secrets before syncing or committing.
7. **Per-File Size Limit (`<= 800 LOC`):** Every first-party `.rs` file must remain `<= 800 LOC`; generated/vendored code under `crates/xr-syntax/vendor/**` (`air_r_syntax`, `air_r_factory`, `air_r_parser` under MIT license) is explicitly exempt from this rule.
