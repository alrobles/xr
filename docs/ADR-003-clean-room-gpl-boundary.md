# ADR-003: Clean-Room Legal Boundary and GPL-2+ Isolation (`xr` vs `r-source` and `libR`)

- **Status:** Accepted (v0.1 Contract, following DiDAL Round 1 and Round 2)
- **Organization:** alrobles Factory
- **Reference:** `alrobles/knowledgebase/plans/ecoSeek/adr/ADR-003-repo-boundaries.md`

---

## 1. Context

The `xr` compiler and CLI are built under the **MIT** license on permissive foundations (`posit-dev/air`, `biomejs/biome`, `etiennebacher/jarl`, `posit-dev/ark`, `A2-ai/rv`). In contrast, GNU R (`wch/r-source`) and its runtime library `libR.so` are distributed under **GPL-2+**.

Rounds 1 and 2 of the DiDAL Forum demonstrated that:
1. Linking or loading `libR.so` inside the main `xr` binary process creates GPL-2+ derivative-work ambiguity and *Undefined Behavior* risk if `Rf_error`/`jump_to_top_ex` (C `longjmp`) unwinds across Rust frames with `Drop`.
2. `cargo deny check licenses` alone is blind if an MIT crate (`libr`/`harp`) loads `libR.so` dynamically via `libloading` (`dlopen`).

---

## 2. Decision: Three-Artifact Separated Architecture

Three inviolable physical and process boundaries are established:

| Artifact | Crates / Origin | License | Hard Boundary Rule |
|---|---|---|---|
| **1. `xr` CLI and Compiler** | `xr-cli`, `xr-syntax`, `xr-hir`, `xr-types`, `xr-diagnostic`, `xr-transpile`, `xr-pkg`, `xr-mcp` | **MIT** | **0% direct or transitive dependency on `libr`, `harp`, or `libloading` toward `libR`.** Verified in CI via `cargo deny check bans` and `cargo tree -e features`. |
| **2. `xr-worker` Execution Worker** | `v0.1`: clean subprocess via `oak_r_process` (`Rscript --vanilla`). `v0.2`: separate helper binary (with prior memory ADR) | MIT (first-party source code) | Communicates with `xr` exclusively out-of-process (`stdin`/`stdout`/Unix Socket). **Forbidden to distribute or bundle `libR.so` inside `xr` releases.** |
| **3. `xr-oracle-harness` Differential Oracle** | Invokes the external binary compiled from `r-source` | MIT (harness) / GPL-2+ (external oracle) | Strict out-of-process communication (`stdin`/`stdout`/JSON). **Forbidden to copy C code/headers from `r-source` into `xr-devel`.** |

---

## 3. Consequences and Gates

- **Positive:** The `xr` binary (`check`, `fmt`, `build --cran`, `mcp`, `explain`, `add`) remains 100% clean MIT, auditable, and free of C `longjmp`.
- **Mandatory CI gates:**
  1. `cargo deny check licenses`
  2. `cargo deny check bans` (blocking `libr`, `harp`, and GPL dependencies in the dependency graph of `xr-cli` and all static compiler crates).
  3. Full attribution in `NOTICE.md` (including `Biome` MIT OR Apache-2.0).
