# xr (Extended R) — Agent Instructions

- Author signature for public docs, `README.md`, `LICENSE`, and package metadata: **Angel Luis Robles Fernandez** (do not put `An alrobles Factory project.` in `README.md`; internal org label: **alrobles Factory**).
- Clean-room GPL boundary (`ADR-003`): `refs/r-source` (GPL-2+) is an external differential oracle and specification reference only. Never copy C code from `r-source` into `xr-devel` or link `libR` GPL internals directly into non-compatible deliverables without preserving the process/FFI boundary.
- Rust codebase derives solely from MIT-licensed foundations (`air`, `jarl`, `ark`, `rv`) and original Rust code.
- Never hardcode host-specific paths, cluster mount points, or secrets in tracked files.
- Keep `AGENTS.md` concise and static (no dates, status logs, or changelogs).
- Required quality gates before commit: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.
