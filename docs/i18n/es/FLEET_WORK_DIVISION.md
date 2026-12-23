# `xr` (Extended R) — División de Trabajo en la Flota KU + `kuhpc`

> **Política de Red (Cumplimiento Estricto):** Toda ejecución y transferencia de `xr-devel` opera **exclusivamente dentro de la malla KU autorizada** (`reumanlab`, `reumanlab-alpha`, `reumanlab-gamma`, `reumanlab-delta` + `kuhpc`).  
> **`reumanlab-beta` y `reumanlab-terminal` quedan ESTRICTAMENTE EXCLUIDAS** (`POLICY-ku-network-separation.md`).  
> **Motores de IA autorizados:** Únicamente motores estadounidenses (`agy`, `devin`, y `muse` con `--allow-metered` humano). Prohibido `hermes` y modelos chinos (`POLICY-no-chinese-ai.md`).

---

## 1. Capacidades Reales y Reglas Operativas por Nodo

| Nodo | Hardware y FS | Estado Base | Perfil de Modelos IA | Rol en `xr-devel` |
|---|---|---|---|---|
| **`reumanlab`** (`EEB-JJT3284`) | Ultra 7 165H (22t), 62 GiB RAM, NVMe 468G (`ext4`), `rustc 1.100.1`, `R 4.3.3` | `ONLINE` | `gemini-4-carbon-high`, `gpt-6-3-astra-high`, `swe-2-flash-high`, `muse` (`high`) | **Coordinador + Commit 0 + Core Compiler:** Workspace Cargo, `xr-syntax`, `xr-hir`, `xr-types`, `xr-cli`, benchmarks `hyperfine`. |
| **`reumanlab-gamma`** (`EEB-6W47243`) | i7-9700K (8c), 15 GiB RAM (`-j4`), 3.6 TB HDD (`ext4`), `R 4.3.3` *(aprovisionar `rustup` en Commit 0)* | `ONLINE` | `gemini-4-carbon-high`, `swe-2-flash-high`, `muse` (`high`) | **CAS, CRAN Mirror & `xr-pkg`:** Espejo ligero Top-500 CRAN, pruebas `xr.lock` + CAS `0444` en `ext4`, `xr-oracle-harness` local, staging con `kuhpc`. *(Techo estricto 15 GiB RAM / `-j4`).* |
| **`reumanlab-delta`** (`EEB-63T5S32`) | i7-4810MQ (8t), 31 GiB RAM (`/dev/shm` `-j6`), HDD 915G, `R` *(aprovisionar `rustup` en Commit 0)* | `ONLINE` | **Modelos rápidos obligatorios:** `gemini-4-neon-medium`, `swe-2-flash-medium`, `muse --reasoning-effort low` | **Verificador Clean-Room & Diagnósticos:** `xr-diagnostic`, `xr-mcp`, suite `cargo test`/`insta`/`R CMD check --as-cran`, benchmarks `xr-worker`. |
| **`reumanlab-alpha`** (`EEB-4ZKSLH2`) | i7-6920HQ (8t), **59.3 GiB RAM libres**, **`32 GiB /dev/shm` RAM-disk**, 1.7 TB libres (`ext4`), `R 4.3.3` *(userland `micromamba` en `$HOME/.local/opt/r-4.3`)*, `rust-lld` + `rustc 1.100.1` | `ONLINE` | `swe-2-flash-high` / `agy` / `muse` | **Verificador Alto-RAM en RAM-disk:** `CARGO_TARGET_DIR=/dev/shm/xr-target` (`-j8`), verificación clean-room de `xr-hir`/`xr-types`, `proptest` masivos y `R CMD check --as-cran` en `/dev/shm`. |
| **`kuhpc`** (`hpc.crc.ku.edu`) | `sixhour` (~206 nodos disp. en snapshot reciente / 334 totales) + `kbs` (3 disp. / 4 totales), BeeGFS + Scratch | `ONLINE` | N/A (cómputo batch Slurm) | **Oráculo Estático `v0.1`:** Regresión de `xr-syntax` + `erasure` sobre muestra pre-espejada desde `gamma`. *(Cosecha dinámica `xr-stubgen` Top-500/21k diferida a `v0.2`).* |

---

## 2. Matriz Recíproca `Autor != Verificador` (100% Disjunta)

Ningún nodo puede verificar el código o artefacto que co-escribió. Las dependencias externas (p. ej. `reumanlab-network` para despacho en campus) son opcionales y no bloquean la ejecución manual/DiDAL.

| Fase | Entregable | Nodo Autor | Nodo Verificador Independiente | Criterio de Aceptación |
|---|---|---|---|---|
| **Commit 0 / Sprint 1A** | `Cargo.toml`/`Cargo.lock`, vendoring `xr-syntax` (`RSyntaxKind`), `xr.diagnostic.v1.json`, `deny.toml` (`bans`), `rustup` en `gamma`/`delta` | `reumanlab` | `reumanlab-delta` (tras `rustup`) | `cargo metadata --locked`, `cargo tree -d` (0 duplicados `biome`), `cargo deny check bans` verde, test de `RSyntaxNode`. |
| **Sprint 1 (Sem 1–2)** | `xr-syntax` (EBNF + erasure sin `\n` crudos + consumo `;`) + `xr-transpile` (`xr build --cran`) | `reumanlab` | `reumanlab-delta` | `proptest` diferencial verde contra `Rscript --vanilla -e parse()` (Unicode, tabs, CRLF, `;`, `?help`, `!na`). |
| **Sprint 1 (Sem 1–2)** | `xr-diagnostic` (`xr.diagnostic.v1`, UTF-8/UTF-16, fixes trivia-safe, manifiesto base 7 paquetes incl. `datasets` LazyData, `xr explain` + `insta`) | `reumanlab-delta` | `reumanlab` | JSON Schema válido; snapshots `insta` verdes; 0 fixes `MachineApplicable` sobre search path incierto. |
| **Sprint 2 (Sem 3–4)** | `xr-hir` (`bumpalo`) + `xr-types` (`T?`/`T!na`/`missing`, `RowSchema` trivalente, `|>`, `df$col`, ~25 stubs Tier-0) | `reumanlab` | `reumanlab-alpha` (en `/dev/shm`) + `reumanlab-gamma` | `XR0104`/`XR0105`/`XR0201` verdes; reporte `hyperfine` (`p50`/`p95` `--release`). **Gate `Go/No-Go` al cierre.** |
| **Sprint 2 (Sem 3–4)** | `xr-pkg` (`xr.lock` TOML + `sha256` tarball + CAS `0444` con validación `statx`/`tree_sha256`) | `reumanlab-gamma` | `reumanlab-delta` | Instalación reproducible y prueba anti-envenenamiento en `ext4` (`gamma`). |
| **Sprint 3 (Sem 5–6)** | `xr-mcp` + `xr-cli` (`xr` sin `libR`) + `xr-worker` `v0.1` (`Rscript --vanilla` limpio por ejecución) | `reumanlab` (`cli`/`worker`) + `reumanlab-delta` (`mcp`) | Recíproco cruzado (`delta` verifica `cli`/`worker`; `reumanlab` verifica `mcp`) | `xr build --cran` pasa `R CMD check --as-cran`; `xr-mcp` repara errores en 1 turno; `cargo deny check bans` verde. |
| **Batch HPC (`v0.1`)** | `xr-oracle-harness` estático de parseo/erasure sobre muestra fija CRAN pre-espejada (`$SCRATCH`/`$TMPDIR`) | `kuhpc` (`sixhour`) | `reumanlab-gamma` | `0` discrepancias de parseo ni pérdida de sentencias tras borrado de tipos. |

---

## 3. Modelo Operativo de Dos Marchas (`DiDAL` + `/swarm`)

1. **Marcha 1 — Consenso y Verificación Ciega (`DiDAL` `didal_ku_forum_v1`):**
   Se usa al cierre de cada fase/sprint para auditar contratos, diseño formal y evidencia empírica cruzando **3 familias de IA US** (`AGY` + `Devin` + `Meta Muse`) en las 3 estaciones físicas (`reumanlab`, `reumanlab-gamma`, `reumanlab-delta`), respetando los modelos rápidos configurados en `reumanlab-delta`.
2. **Marcha 2 — Construcción Paralela y Reportes (`/swarm` interactivo):**
   Una vez congelado el contrato (tras Commit 0), se usa `/swarm` con `workspace: "share"` para editar crates o redactar reportes técnicos en paralelo:
   - **`reumanlab` (22t, 62 GiB RAM, NVMe):** Apto para `/swarm` grande (4–6 workers compilando crates Rust o ensamblando reportes/benchmarks en paralelo).
   - **`reumanlab-delta` (8t, 31 GiB RAM):** Apto para `/swarm` mediano (2–3 workers) enfocado en `xr-diagnostic`, fixtures `insta` y validación `R CMD check`.
   - **`reumanlab-gamma` (8c, 15 GiB RAM):** **No correr `/swarm` paralelo compilando Rust** para no agotar los 15 GiB RAM; mantener tareas seriales/I-O (`-j4`, CAS `ext4`, staging `kuhpc`).
