# `xr` (Extended R) — KU Fleet + `kuhpc` Work Division

> **Network Policy (Strict Compliance):** All `xr-devel` execution and transfers operate **exclusively within the authorized KU mesh** (`reumanlab`, `reumanlab-alpha`, `reumanlab-gamma`, `reumanlab-delta` + `kuhpc`).  
> **`reumanlab-beta` and `reumanlab-terminal` are STRICTLY EXCLUDED** (`POLICY-ku-network-separation.md`).  
> **Authorized AI Engines:** US engines only (`agy`, `devin`, and `muse` with human `--allow-metered`). `hermes` and Chinese models are prohibited (`POLICY-no-chinese-ai.md`).

---

## 1. Real Capabilities and Operational Rules per Node

| Node | Hardware & FS | Base State | AI Model Profile | Role in `xr-devel` |
|---|---|---|---|---|
| **`reumanlab`** (`EEB-JJT3284`) | Ultra 7 165H (22t), 62 GiB RAM, NVMe 468G (`ext4`), `rustc 1.100.1`, `R 4.3.3` | `ONLINE` | `gemini-4-carbon-high`, `gpt-6-3-astra-high`, `swe-2-flash-high`, `muse` (`high`) | **Coordinator + Commit 0 + Core Compiler:** Cargo Workspace, `xr-syntax`, `xr-hir`, `xr-types`, `xr-cli`, `hyperfine` benchmarks. |
| **`reumanlab-gamma`** (`EEB-6W47243`) | i7-9700K (8c), 15 GiB RAM (`-j4`), 3.6 TB HDD (`ext4`), `R 4.3.3` *(provision `rustup` at Commit 0)* | `ONLINE` | `gemini-4-carbon-high`, `swe-2-flash-high`, `muse` (`high`) | **CAS, CRAN Mirror & `xr-pkg`:** Lightweight Top-500 CRAN mirror, `xr.lock` + CAS `0444` tests on `ext4`, local `xr-oracle-harness`, staging with `kuhpc`. *(Strict ceiling 15 GiB RAM / `-j4`).* |
| **`reumanlab-delta`** (`EEB-63T5S32`) | i7-4810MQ (8t), 31 GiB RAM (`/dev/shm` `-j6`), HDD 915G, `R` *(provision `rustup` at Commit 0)* | `ONLINE` | **Fast models mandatory:** `gemini-4-neon-medium`, `swe-2-flash-medium`, `muse --reasoning-effort low` | **Clean-Room Verifier & Diagnostics:** `xr-diagnostic`, `xr-mcp`, `cargo test`/`insta`/`R CMD check --as-cran` suite, `xr-worker` benchmarks. |
| **`reumanlab-alpha`** (`EEB-4ZKSLH2`) | i7-6920HQ (8t), **59.3 GiB free RAM**, **`32 GiB /dev/shm` RAM-disk**, 1.7 TB free (`ext4`), `R 4.3.3` *(userland `micromamba` in `$HOME/.local/opt/r-4.3`)*, `rust-lld` + `rustc 1.100.1` | `ONLINE` | `swe-2-flash-high` / `agy` / `muse` | **High-RAM Verifier on RAM-disk:** `CARGO_TARGET_DIR=/dev/shm/xr-target` (`-j8`), clean-room verification of `xr-hir`/`xr-types`, massive `proptest`, and `R CMD check --as-cran` in `/dev/shm`. |
| **`kuhpc`** (`hpc.crc.ku.edu`) | `sixhour` (~206 avail. nodes in recent snapshot / 334 total) + `kbs` (3 avail. / 4 total), BeeGFS + Scratch | `ONLINE` | N/A (Slurm batch compute) | **`v0.1` Static Oracle:** `xr-syntax` + `erasure` regression over pre-mirrored sample from `gamma`. *(Dynamic `xr-stubgen` Top-500/21k harvest deferred to `v0.2`).* |

---

## 2. Reciprocal `Author != Verifier` Matrix (100% Disjoint)

No node may verify code or artifacts it co-authored. External dependencies (e.g., `reumanlab-network` for campus dispatch) are optional and do not block manual/DiDAL execution.

| Phase | Deliverable | Author Node | Independent Verifier Node | Acceptance Criteria |
|---|---|---|---|---|
| **Commit 0 / Sprint 1A** | `Cargo.toml`/`Cargo.lock`, `xr-syntax` vendoring (`RSyntaxKind`), `xr.diagnostic.v1.json`, `deny.toml` (`bans`), `rustup` on `gamma`/`delta` | `reumanlab` | `reumanlab-delta` (after `rustup`) | `cargo metadata --locked`, `cargo tree -d` (0 `biome` duplicates), `cargo deny check bans` green, `RSyntaxNode` test. |
| **Sprint 1 (Wk 1–2)** | `xr-syntax` (EBNF + erasure without raw `\n` + `;` consumption) + `xr-transpile` (`xr build --cran`) | `reumanlab` | `reumanlab-delta` | Differential `proptest` green against `Rscript --vanilla -e parse()` (Unicode, tabs, CRLF, `;`, `?help`, `!na`). |
| **Sprint 1 (Wk 1–2)** | `xr-diagnostic` (`xr.diagnostic.v1`, UTF-8/UTF-16, trivia-safe fixes, base 7-package manifest incl. `datasets` LazyData, `xr explain` + `insta`) | `reumanlab-delta` | `reumanlab` | Valid JSON Schema; `insta` snapshots green; 0 `MachineApplicable` fixes on uncertain search path. |
| **Sprint 2 (Wk 3–4)** | `xr-hir` (`bumpalo`) + `xr-types` (`T?`/`T!na`/`missing`, trivalent `RowSchema`, `|>`, `df$col`, ~25 Tier-0 stubs) | `reumanlab` | `reumanlab-alpha` (on `/dev/shm`) + `reumanlab-gamma` | `XR0104`/`XR0105`/`XR0201` green; `hyperfine` report (`p50`/`p95` `--release`). **`Go/No-Go` Gate at close.** |
| **Sprint 2 (Wk 3–4)** | `xr-pkg` (`xr.lock` TOML + tarball `sha256` + CAS `0444` with `statx`/`tree_sha256` validation) | `reumanlab-gamma` | `reumanlab-delta` | Reproducible installation and anti-poisoning test on `ext4` (`gamma`). |
| **Sprint 3 (Wk 5–6)** | `xr-mcp` + `xr-cli` (`xr` without `libR`) + `xr-worker` `v0.1` (clean `Rscript --vanilla` per execution) | `reumanlab` (`cli`/`worker`) + `reumanlab-delta` (`mcp`) | Cross-reciprocal (`delta` verifies `cli`/`worker`; `reumanlab` verifies `mcp`) | `xr build --cran` passes `R CMD check --as-cran`; `xr-mcp` repairs errors in 1 turn; `cargo deny check bans` green. |
| **HPC Batch (`v0.1`)** | Static `xr-oracle-harness` for parse/erasure over pre-mirrored fixed CRAN sample (`$SCRATCH`/`$TMPDIR`) | `kuhpc` (`sixhour`) | `reumanlab-gamma` | `0` parse discrepancies or statement loss after type erasure. |

---

## 3. Two-Gear Operating Model (`DiDAL` + `/swarm`)

1. **Gear 1 — Consensus and Blind Verification (`DiDAL` `didal_ku_forum_v1`):**
   Used at the close of each phase/sprint to audit contracts, formal design, and empirical evidence across **3 US AI families** (`AGY` + `Devin` + `Meta Muse`) on the 3 physical stations (`reumanlab`, `reumanlab-gamma`, `reumanlab-delta`), respecting the fast-model configuration on `reumanlab-delta`.
2. **Gear 2 — Parallel Construction and Reporting (interactive `/swarm`):**
   Once the contract is frozen (after Commit 0), `/swarm` with `workspace: "share"` is used to edit crates or author technical reports in parallel:
   - **`reumanlab` (22t, 62 GiB RAM, NVMe):** Suitable for large `/swarm` (4–6 workers compiling Rust crates or assembling reports/benchmarks in parallel).
   - **`reumanlab-delta` (8t, 31 GiB RAM):** Suitable for medium `/swarm` (2–3 workers) focused on `xr-diagnostic`, `insta` fixtures, and `R CMD check` validation.
   - **`reumanlab-gamma` (8c, 15 GiB RAM):** **Do not run parallel `/swarm` compiling Rust** to avoid exhausting the 15 GiB RAM ceiling; keep tasks serial/I-O bound (`-j4`, `ext4` CAS, `kuhpc` staging).
