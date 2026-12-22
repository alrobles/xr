# Third-Party Notices (`xr`)

- **Author:** Angel Luis Robles Fernandez
- **Repository:** `https://github.com/alrobles/xr` (`MIT` License)

This project includes vendored/adapted MIT-licensed components:

1. **air (`air_r_syntax`, `air_r_factory`, `air_r_parser`)** — Copyright (c) Posit Software, PBC (MIT License), `crates/xr-syntax/vendor/`.
2. **Biome (`biome_rowan`, `biome_parser`, `biome_diagnostics`)** — Copyright (c) Biome Contributors (MIT OR Apache-2.0).

In accordance with `ADR-003` (`docs/ADR-003-clean-room-gpl-boundary.md`), `xr` contains **0% `libR` bindings** (`deny.toml` enforced); GNU R execution occurs strictly out-of-process via `xr-worker`.
