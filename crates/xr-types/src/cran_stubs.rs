//! Lazy per-package CRAN stub registry (`xr.stubgen.v1`) for `library()` and `pkg::fn`.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};

use crate::checker::check_program_with_bindings;
use crate::types::XrType;

const EMBEDDED_TIER1: &[(&str, &str)] = &[
    ("stats", include_str!("../../../stubs/tier1/stats.d.xr")),
    ("Matrix", include_str!("../../../stubs/tier1/Matrix.d.xr")),
    ("terra", include_str!("../../../stubs/tier1/terra.d.xr")),
    ("sf", include_str!("../../../stubs/tier1/sf.d.xr")),
    (
        "data.table",
        include_str!("../../../stubs/tier1/data.table.d.xr"),
    ),
];

const EMBEDDED_CRAN50: &[(&str, &str)] = &[
    ("dplyr", include_str!("../../../stubs/cran50/dplyr.d.xr")),
    (
        "ggplot2",
        include_str!("../../../stubs/cran50/ggplot2.d.xr"),
    ),
    ("tidyr", include_str!("../../../stubs/cran50/tidyr.d.xr")),
    ("purrr", include_str!("../../../stubs/cran50/purrr.d.xr")),
    ("readr", include_str!("../../../stubs/cran50/readr.d.xr")),
    (
        "stringr",
        include_str!("../../../stubs/cran50/stringr.d.xr"),
    ),
    ("tibble", include_str!("../../../stubs/cran50/tibble.d.xr")),
    (
        "forcats",
        include_str!("../../../stubs/cran50/forcats.d.xr"),
    ),
    (
        "lubridate",
        include_str!("../../../stubs/cran50/lubridate.d.xr"),
    ),
    (
        "jsonlite",
        include_str!("../../../stubs/cran50/jsonlite.d.xr"),
    ),
    ("httr", include_str!("../../../stubs/cran50/httr.d.xr")),
    ("httr2", include_str!("../../../stubs/cran50/httr2.d.xr")),
    ("curl", include_str!("../../../stubs/cran50/curl.d.xr")),
    ("xml2", include_str!("../../../stubs/cran50/xml2.d.xr")),
    (
        "data.table",
        include_str!("../../../stubs/cran50/data.table.d.xr"),
    ),
    ("Matrix", include_str!("../../../stubs/cran50/Matrix.d.xr")),
    ("MASS", include_str!("../../../stubs/cran50/MASS.d.xr")),
    (
        "survival",
        include_str!("../../../stubs/cran50/survival.d.xr"),
    ),
    ("nlme", include_str!("../../../stubs/cran50/nlme.d.xr")),
    ("mgcv", include_str!("../../../stubs/cran50/mgcv.d.xr")),
    (
        "lattice",
        include_str!("../../../stubs/cran50/lattice.d.xr"),
    ),
    ("boot", include_str!("../../../stubs/cran50/boot.d.xr")),
    (
        "cluster",
        include_str!("../../../stubs/cran50/cluster.d.xr"),
    ),
    ("rpart", include_str!("../../../stubs/cran50/rpart.d.xr")),
    ("nnet", include_str!("../../../stubs/cran50/nnet.d.xr")),
    (
        "foreign",
        include_str!("../../../stubs/cran50/foreign.d.xr"),
    ),
    (
        "KernSmooth",
        include_str!("../../../stubs/cran50/KernSmooth.d.xr"),
    ),
    (
        "spatial",
        include_str!("../../../stubs/cran50/spatial.d.xr"),
    ),
    ("cli", include_str!("../../../stubs/cran50/cli.d.xr")),
    ("rlang", include_str!("../../../stubs/cran50/rlang.d.xr")),
    ("vctrs", include_str!("../../../stubs/cran50/vctrs.d.xr")),
    (
        "lifecycle",
        include_str!("../../../stubs/cran50/lifecycle.d.xr"),
    ),
    ("glue", include_str!("../../../stubs/cran50/glue.d.xr")),
    (
        "magrittr",
        include_str!("../../../stubs/cran50/magrittr.d.xr"),
    ),
    ("pillar", include_str!("../../../stubs/cran50/pillar.d.xr")),
    (
        "pkgconfig",
        include_str!("../../../stubs/cran50/pkgconfig.d.xr"),
    ),
    ("R6", include_str!("../../../stubs/cran50/R6.d.xr")),
    ("withr", include_str!("../../../stubs/cran50/withr.d.xr")),
    ("digest", include_str!("../../../stubs/cran50/digest.d.xr")),
    ("scales", include_str!("../../../stubs/cran50/scales.d.xr")),
    ("gtable", include_str!("../../../stubs/cran50/gtable.d.xr")),
    (
        "isoband",
        include_str!("../../../stubs/cran50/isoband.d.xr"),
    ),
    ("farver", include_str!("../../../stubs/cran50/farver.d.xr")),
    (
        "labeling",
        include_str!("../../../stubs/cran50/labeling.d.xr"),
    ),
    (
        "munsell",
        include_str!("../../../stubs/cran50/munsell.d.xr"),
    ),
    (
        "RColorBrewer",
        include_str!("../../../stubs/cran50/RColorBrewer.d.xr"),
    ),
    (
        "viridisLite",
        include_str!("../../../stubs/cran50/viridisLite.d.xr"),
    ),
    (
        "generics",
        include_str!("../../../stubs/cran50/generics.d.xr"),
    ),
    (
        "tidyselect",
        include_str!("../../../stubs/cran50/tidyselect.d.xr"),
    ),
    ("hms", include_str!("../../../stubs/cran50/hms.d.xr")),
];

type PkgStubSlot = (
    &'static str,
    &'static str,
    Option<&'static str>,
    OnceLock<FxHashMap<String, XrType>>,
);

static PER_PKG_CACHE: OnceLock<Vec<PkgStubSlot>> = OnceLock::new();

fn slots() -> &'static [PkgStubSlot] {
    PER_PKG_CACHE.get_or_init(|| {
        let mut out: Vec<PkgStubSlot> = EMBEDDED_CRAN50
            .iter()
            .map(|&(pkg, src)| {
                let tier1 = EMBEDDED_TIER1
                    .iter()
                    .find(|&&(t_pkg, _)| t_pkg == pkg)
                    .map(|&(_, t_src)| t_src);
                (pkg, src, tier1, OnceLock::new())
            })
            .collect();
        for &(pkg, t_src) in EMBEDDED_TIER1 {
            if !out.iter().any(|(name, _, _, _)| *name == pkg) {
                out.push((pkg, t_src, None, OnceLock::new()));
            }
        }
        out
    })
}

/// Parses a `.d.xr` stub file into a symbol -> `XrType` map.
#[must_use]
pub fn parse_stub_source(src: &str) -> FxHashMap<String, XrType> {
    let parsed = parse(src, RParserOptions::default());
    let prog = lower_program(&parsed.syntax());
    let checked = check_program_with_bindings("<stub>", src, 0, &prog);
    checked.bindings.into_iter().collect()
}

/// Returns all exported symbol types for a curated CRAN package if available (parsed lazily on first access).
#[must_use]
pub fn lookup_package_stubs(pkg: &str) -> Option<&'static FxHashMap<String, XrType>> {
    let (_, src, tier1_opt, lock) = slots().iter().find(|(name, _, _, _)| *name == pkg)?;
    Some(lock.get_or_init(|| {
        let mut map = parse_stub_source(src);
        if let Some(t1) = tier1_opt {
            map.extend(parse_stub_source(t1));
        }
        map
    }))
}

/// Returns the list of all embedded Tier-1 and CRAN-50 stub package names and sources.
#[must_use]
pub fn all_embedded_stub_sources() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::with_capacity(EMBEDDED_TIER1.len() + EMBEDDED_CRAN50.len());
    out.extend_from_slice(EMBEDDED_TIER1);
    out.extend_from_slice(EMBEDDED_CRAN50);
    out
}

/// Looks up a single `pkg::symbol` binding in the embedded CRAN stub registry.
#[must_use]
pub fn lookup_package_symbol(pkg: &str, symbol: &str) -> Option<XrType> {
    lookup_package_stubs(pkg)?.get(symbol).cloned()
}
