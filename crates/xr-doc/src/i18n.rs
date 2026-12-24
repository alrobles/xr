//! Trilingual internationalization (`en`, `es`, `pt`) for `xr-doc` and `xr site`.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    #[default]
    En,
    Es,
    Pt,
}

impl Locale {
    pub const ALL: [Locale; 3] = [Locale::En, Locale::Es, Locale::Pt];

    pub fn code(&self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Es => "es",
            Locale::Pt => "pt",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Locale::En => "EN",
            Locale::Es => "ES",
            Locale::Pt => "PT",
        }
    }

    pub fn dir_prefix(&self) -> &'static str {
        match self {
            Locale::En => "",
            Locale::Es => "es/",
            Locale::Pt => "pt/",
        }
    }

    pub fn strings(&self) -> &'static UiStrings {
        match self {
            Locale::En => &EN_STRINGS,
            Locale::Es => &ES_STRINGS,
            Locale::Pt => &PT_STRINGS,
        }
    }
}

pub struct UiStrings {
    pub nav_home: &'static str,
    pub nav_manual: &'static str,
    pub nav_reference: &'static str,
    pub nav_articles: &'static str,
    pub nav_news: &'static str,
    pub nav_playground: &'static str,
    pub mode_xr: &'static str,
    pub mode_pure_r: &'static str,
    pub mode_title: &'static str,
    pub search_btn: &'static str,
    pub search_placeholder: &'static str,
    pub theme_aria: &'static str,
    pub copy_btn: &'static str,
    pub copied_btn: &'static str,
    pub toc_title: &'static str,
    pub alert_note: &'static str,
    pub alert_tip: &'static str,
    pub alert_important: &'static str,
    pub alert_warning: &'static str,
    pub alert_caution: &'static str,
    pub footer_authored_by: &'static str,
    pub footer_built_with: &'static str,
    pub topic_sig_heading: &'static str,
    pub topic_args_heading: &'static str,
    pub topic_args_table_hdr: &'static str,
    pub topic_contracts_heading: &'static str,
    pub topic_precondition: &'static str,
    pub topic_postcondition: &'static str,
    pub topic_value_heading: &'static str,
    pub topic_type_label: &'static str,
    pub topic_returned_default: &'static str,
    pub topic_examples_heading: &'static str,
    pub topic_contracts_badge: &'static str,
    pub site_summary: &'static str,
    pub kpi_turns_val: &'static str,
    pub kpi_turns_lbl: &'static str,
    pub kpi_simd_lbl: &'static str,
    pub kpi_mle_lbl: &'static str,
    pub kpi_cleanroom_lbl: &'static str,
    pub side_author: &'static str,
    pub side_license: &'static str,
    pub side_targets: &'static str,
    pub side_manual: &'static str,
    pub side_getting_started: &'static str,
    pub manual_title: &'static str,
    pub manual_single_page: &'static str,
    pub manual_complete_title: &'static str,
    pub manual_index_back: &'static str,
    pub chapter_word: &'static str,
    pub ref_title: &'static str,
    pub articles_title: &'static str,
    pub news_title: &'static str,
    pub pkg_box_prefix: &'static str,
    pub pkg_version: &'static str,
    pub pkg_topics: &'static str,
    pub pkg_native: &'static str,
    pub pkg_api_ref: &'static str,
    pub pkg_ref_table_hdr: &'static str,
    pub pkg_default_readme_desc: &'static str,
    pub diag_heading: &'static str,
    pub diag_table_hdr: &'static str,
}

static EN_STRINGS: UiStrings = UiStrings {
    nav_home: "Home",
    nav_manual: "Manual",
    nav_reference: "Reference",
    nav_articles: "Articles",
    nav_news: "News",
    nav_playground: "Playground",
    mode_xr: "Mode: .xr",
    mode_pure_r: "Mode: Pure R",
    mode_title: "Toggle xr / Pure R code blocks",
    search_btn: "Search",
    search_placeholder: "Search functions, contracts, chapters, diagnostics...",
    theme_aria: "Toggle theme",
    copy_btn: "Copy",
    copied_btn: "Copied",
    toc_title: "On this page",
    alert_note: "Note",
    alert_tip: "Tip",
    alert_important: "Important",
    alert_warning: "Warning",
    alert_caution: "Caution",
    footer_authored_by: "Authored by",
    footer_built_with: "Built with",
    topic_sig_heading: "Signature & Source (`xr` ↔ `Pure R`)",
    topic_args_heading: "Arguments",
    topic_args_table_hdr: "| Parameter | `xr` Type | Default | Description |\n| :--- | :--- | :--- | :--- |\n",
    topic_contracts_heading: "Verified Contracts",
    topic_precondition: "Precondition (`# @requires`)",
    topic_postcondition: "Postcondition (`# @ensures`)",
    topic_value_heading: "Value",
    topic_type_label: "Type",
    topic_returned_default: "Returned value.",
    topic_examples_heading: "Examples",
    topic_contracts_badge: "contract(s)",
    site_summary: "Typed superset of R with gradual contracts, #![no_std] Rust SIMD kernels, executable Markdown (.xrmd), and zero-residue donation to CRAN / Pure R.",
    kpi_turns_val: "4.5 turns",
    kpi_turns_lbl: "Median agentic turns (vs 16.5 in v0.4.1)",
    kpi_simd_lbl: "Kahan-SIMD8 AVX2+FMA speedup",
    kpi_mle_lbl: "End-to-end MLE with closure elision",
    kpi_cleanroom_lbl: "Clean-room MIT compiler (ADR-003)",
    side_author: "Author",
    side_license: "License",
    side_targets: "Targets",
    side_manual: "Complete Manual (EN)",
    side_getting_started: "Getting Started (.xrmd)",
    manual_title: "Complete `xr` Programming Manual",
    manual_single_page: "View complete manual on a single page",
    manual_complete_title: "Complete Manual",
    manual_index_back: "Manual Index",
    chapter_word: "Chapter",
    ref_title: "`xr` Technical Reference",
    articles_title: "Articles, Vignettes & Benchmarks",
    news_title: "News & Releases",
    pkg_box_prefix: "Package",
    pkg_version: "Version",
    pkg_topics: "Topics",
    pkg_native: "@native kernels",
    pkg_api_ref: "API Reference",
    pkg_ref_table_hdr: "| Function | Description | Mode |\n| :--- | :--- | :--- |\n",
    pkg_default_readme_desc: "Documentation generated by `xr site`.",
    diag_heading: "# Diagnostics Catalog (`xr.diagnostic.v1`)\n\n",
    diag_table_hdr: "| Code | Title | Remediation |\n| :--- | :--- | :--- |\n",
};

static ES_STRINGS: UiStrings = UiStrings {
    nav_home: "Inicio",
    nav_manual: "Manual",
    nav_reference: "Referencia",
    nav_articles: "Artículos",
    nav_news: "Novedades",
    nav_playground: "Playground",
    mode_xr: "Modo: .xr",
    mode_pure_r: "Modo: Pure R",
    mode_title: "Alternar bloques xr / Pure R",
    search_btn: "Buscar",
    search_placeholder: "Buscar funciones, contratos, capítulos, diagnósticos...",
    theme_aria: "Tema",
    copy_btn: "Copiar",
    copied_btn: "Copiado",
    toc_title: "En esta página",
    alert_note: "Nota",
    alert_tip: "Consejo",
    alert_important: "Importante",
    alert_warning: "Advertencia",
    alert_caution: "Precaución",
    footer_authored_by: "Desarrollado por",
    footer_built_with: "Compilado con",
    topic_sig_heading: "Firma y Código (`xr` ↔ `Pure R`)",
    topic_args_heading: "Argumentos",
    topic_args_table_hdr: "| Parámetro | Tipo `xr` | Default | Descripción |\n| :--- | :--- | :--- | :--- |\n",
    topic_contracts_heading: "Contratos Verificados",
    topic_precondition: "Precondición (`# @requires`)",
    topic_postcondition: "Postcondición (`# @ensures`)",
    topic_value_heading: "Retorno",
    topic_type_label: "Tipo",
    topic_returned_default: "Valor retornado.",
    topic_examples_heading: "Ejemplos",
    topic_contracts_badge: "contrato(s)",
    site_summary: "Superset tipado de R con contratos graduales, kernels #![no_std] Rust SIMD, Markdown ejecutable (.xrmd) y donación cero-residuo a CRAN / Pure R.",
    kpi_turns_val: "4.5 turnos",
    kpi_turns_lbl: "Mediana agéntica (vs 16.5 en v0.4.1)",
    kpi_simd_lbl: "Speedup Kahan-SIMD8 AVX2+FMA",
    kpi_mle_lbl: "MLE end-to-end con elisión en clausura",
    kpi_cleanroom_lbl: "Compilador MIT clean-room (ADR-003)",
    side_author: "Autor",
    side_license: "Licencia",
    side_targets: "Salidas",
    side_manual: "Manual Completo (ES)",
    side_getting_started: "Primeros Pasos (.xrmd)",
    manual_title: "Manual Completo de Programación en `xr`",
    manual_single_page: "Ver manual completo en una sola página",
    manual_complete_title: "Manual Completo",
    manual_index_back: "Índice del Manual",
    chapter_word: "Capítulo",
    ref_title: "Referencia Técnica de `xr`",
    articles_title: "Artículos, Viñetas y Benchmarks",
    news_title: "Novedades y Releases de `xr`",
    pkg_box_prefix: "Paquete",
    pkg_version: "Versión",
    pkg_topics: "Tópicos",
    pkg_native: "Kernels @native",
    pkg_api_ref: "Referencia API",
    pkg_ref_table_hdr: "| Función | Descripción | Modo |\n| :--- | :--- | :--- |\n",
    pkg_default_readme_desc: "Documentación generada por `xr site`.",
    diag_heading: "# Catálogo de Diagnósticos (`xr.diagnostic.v1`)\n\n",
    diag_table_hdr: "| Código | Título | Remediación |\n| :--- | :--- | :--- |\n",
};

static PT_STRINGS: UiStrings = UiStrings {
    nav_home: "Início",
    nav_manual: "Manual",
    nav_reference: "Referência",
    nav_articles: "Artigos",
    nav_news: "Novidades",
    nav_playground: "Playground",
    mode_xr: "Modo: .xr",
    mode_pure_r: "Modo: Pure R",
    mode_title: "Alternar blocos xr / Pure R",
    search_btn: "Buscar",
    search_placeholder: "Buscar funções, contratos, capítulos, diagnósticos...",
    theme_aria: "Tema",
    copy_btn: "Copiar",
    copied_btn: "Copiado",
    toc_title: "Nesta página",
    alert_note: "Nota",
    alert_tip: "Dica",
    alert_important: "Importante",
    alert_warning: "Aviso",
    alert_caution: "Cuidado",
    footer_authored_by: "Desenvolvido por",
    footer_built_with: "Compilado com",
    topic_sig_heading: "Assinatura e Código (`xr` ↔ `Pure R`)",
    topic_args_heading: "Argumentos",
    topic_args_table_hdr: "| Parâmetro | Tipo `xr` | Padrão | Descrição |\n| :--- | :--- | :--- | :--- |\n",
    topic_contracts_heading: "Contratos Verificados",
    topic_precondition: "Pré-condição (`# @requires`)",
    topic_postcondition: "Pós-condição (`# @ensures`)",
    topic_value_heading: "Retorno",
    topic_type_label: "Tipo",
    topic_returned_default: "Valor retornado.",
    topic_examples_heading: "Exemplos",
    topic_contracts_badge: "contrato(s)",
    site_summary: "Superset tipado de R com contratos graduais, kernels #![no_std] Rust SIMD, Markdown executável (.xrmd) e doação zero-resíduo para CRAN / Pure R.",
    kpi_turns_val: "4.5 turnos",
    kpi_turns_lbl: "Mediana agêntica (vs 16.5 na v0.4.1)",
    kpi_simd_lbl: "Speedup Kahan-SIMD8 AVX2+FMA",
    kpi_mle_lbl: "MLE ponta a ponta com elisão em clausura",
    kpi_cleanroom_lbl: "Compilador MIT clean-room (ADR-003)",
    side_author: "Autor",
    side_license: "Licença",
    side_targets: "Saídas",
    side_manual: "Manual Completo (PT)",
    side_getting_started: "Primeiros Passos (.xrmd)",
    manual_title: "Manual Completo de Programação em `xr`",
    manual_single_page: "Ver manual completo em uma única página",
    manual_complete_title: "Manual Completo",
    manual_index_back: "Índice do Manual",
    chapter_word: "Capítulo",
    ref_title: "Referência Técnica de `xr`",
    articles_title: "Artigos, Vinhetas e Benchmarks",
    news_title: "Novidades e Releases de `xr`",
    pkg_box_prefix: "Pacote",
    pkg_version: "Versão",
    pkg_topics: "Tópicos",
    pkg_native: "Kernels @native",
    pkg_api_ref: "Referência API",
    pkg_ref_table_hdr: "| Função | Descrição | Modo |\n| :--- | :--- | :--- |\n",
    pkg_default_readme_desc: "Documentação gerada por `xr site`.",
    diag_heading: "# Catálogo de Diagnósticos (`xr.diagnostic.v1`)\n\n",
    diag_table_hdr: "| Código | Título | Remediação |\n| :--- | :--- | :--- |\n",
};

/// Resolves a canonical project-relative document path to its localized override if present.
/// Returns `(resolved_path, is_localized_hit)`.
pub fn resolve_localized_path(root: &Path, canonical_rel: &str, locale: Locale) -> (PathBuf, bool) {
    let clean = canonical_rel.trim_start_matches("./");
    if locale == Locale::En {
        return (root.join(clean), true);
    }
    let lang = locale.code();
    let mut candidates = Vec::new();
    if let Some(rest) = clean.strip_prefix("docs/") {
        candidates.push(root.join(format!("docs/i18n/{lang}/{rest}")));
    } else if let Some(rest) = clean.strip_prefix("vignettes/") {
        candidates.push(root.join(format!("vignettes/i18n/{lang}/{rest}")));
    } else {
        candidates.push(root.join(format!("docs/i18n/{lang}/{clean}")));
        candidates.push(root.join(format!("i18n/{lang}/{clean}")));
        if let Some((stem, ext)) = clean.rsplit_once('.') {
            candidates.push(root.join(format!("{stem}.{lang}.{ext}")));
        }
    }
    for cand in candidates {
        if cand.is_file() {
            return (cand, true);
        }
    }
    (root.join(clean), false)
}
