//! `xr.diagnostic.v1` IR, dual UTF-8/UTF-16 span indexing, certainty-guarded fixes,
//! and zero-LLM deterministic `xr explain` templates.

use annotate_snippets::{Level, Renderer, Snippet};
use serde::{Deserialize, Serialize};
use xr_syntax::{RSyntaxNode, TextRange};

pub mod fix_engine;
pub mod manifest;

pub use fix_engine::{FixValidationError, validate_and_apply_fix};
pub use manifest::{BaseManifest, BaseSymbolEntry, base_manifest};

pub const SCHEMA_VERSION: &str = "xr.diagnostic.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompilerPhase {
    Lex,
    Parse,
    Hir,
    Typecheck,
    Transpile,
    Pkg,
    Runtime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Utf8Span1Based {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Utf16Span0Based {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DualSpan {
    pub file: String,
    pub byte_start: u32,
    pub byte_end: u32,
    pub utf8_1based: Utf8Span1Based,
    pub utf16_0based: Utf16Span0Based,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelRole {
    Primary,
    Secondary,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticLabel {
    pub role: LabelRole,
    pub message: String,
    pub span: DualSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SymbolKind {
    Closure,
    Builtin,
    Special,
    LazyData,
    Promise,
    ActiveBinding,
    Local,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionMode {
    Lexical,
    NamespaceExport,
    AttachedPackage,
    DataMask,
    DynamicFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Certainty {
    ProvenClosedProfile,
    PossibleDynamicSearchPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FactType {
    TypeMismatch,
    MissingColumn,
    NullablePropagation,
    NaRefinementLost,
    SearchPathFallback,
    SyntaxGuardViolation,
    PackageContractViolation,
    RuntimeExecutionError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticFacts {
    pub fact_type: FactType,
    pub symbol_kind: SymbolKind,
    pub resolution_mode: ResolutionMode,
    pub certainty: Certainty,
    pub expected: Option<String>,
    pub found: Option<String>,
    pub column: Option<String>,
    pub symbol: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FixApplicability {
    MachineApplicable,
    MaybeIncorrect,
    HasPlaceholders,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    pub span: DualSpan,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateFix {
    pub title: String,
    pub applicability: FixApplicability,
    pub preserves_comments: bool,
    pub edits: Vec<TextEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticIr {
    pub schema_version: String,
    pub code: String,
    pub severity: Severity,
    pub phase: CompilerPhase,
    pub document_version: u64,
    pub message: String,
    pub primary_span: DualSpan,
    pub labels: Vec<DiagnosticLabel>,
    pub facts: DiagnosticFacts,
    pub fixes: Vec<CandidateFix>,
}

impl DiagnosticIr {
    /// Builds a `DiagnosticIr` while enforcing the safety invariant that no fix
    /// may stay `MachineApplicable` when `facts.certainty == PossibleDynamicSearchPath`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn with_fixes(
        code: impl Into<String>,
        severity: Severity,
        phase: CompilerPhase,
        document_version: u64,
        message: impl Into<String>,
        primary_span: DualSpan,
        labels: Vec<DiagnosticLabel>,
        facts: DiagnosticFacts,
        mut fixes: Vec<CandidateFix>,
    ) -> Self {
        if facts.certainty == Certainty::PossibleDynamicSearchPath {
            for fix in &mut fixes {
                if fix.applicability == FixApplicability::MachineApplicable {
                    fix.applicability = FixApplicability::MaybeIncorrect;
                }
            }
        }
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            code: code.into(),
            severity,
            phase,
            document_version,
            message: message.into(),
            primary_span,
            labels,
            facts,
            fixes,
        }
    }
}

/// Line index supporting exact UTF-8 1-based and UTF-16 0-based dual spans.
pub struct SourceLineIndex<'a> {
    source: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> SourceLineIndex<'a> {
    #[must_use]
    pub fn new(source: &'a str) -> Self {
        let mut line_starts = vec![0];
        for (idx, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            source,
            line_starts,
        }
    }

    #[must_use]
    pub fn line_offset_1based(&self, line_1based: usize) -> u32 {
        let idx = line_1based
            .saturating_sub(1)
            .min(self.line_starts.len().saturating_sub(1));
        u32::try_from(self.line_starts.get(idx).copied().unwrap_or(0)).unwrap_or(0)
    }

    #[must_use]
    pub fn span_for_node(&self, file: &str, node: &RSyntaxNode) -> DualSpan {
        self.span_for_range(file, node.text_range_with_trivia())
    }

    #[must_use]
    pub fn span_for_range(&self, file: &str, range: TextRange) -> DualSpan {
        let byte_start = u32::from(range.start());
        let byte_end = u32::from(range.end());
        let (sl8, sc8, sl16, sc16) = self.offset_to_coords(byte_start as usize);
        let (el8, ec8, el16, ec16) = self.offset_to_coords(byte_end as usize);

        DualSpan {
            file: file.to_string(),
            byte_start,
            byte_end,
            utf8_1based: Utf8Span1Based {
                start_line: sl8,
                start_col: sc8,
                end_line: el8,
                end_col: ec8,
            },
            utf16_0based: Utf16Span0Based {
                start_line: sl16,
                start_col: sc16,
                end_line: el16,
                end_col: ec16,
            },
        }
    }

    fn offset_to_coords(&self, byte_offset: usize) -> (usize, usize, usize, usize) {
        let clamped = byte_offset.min(self.source.len());
        let line_idx = self
            .line_starts
            .partition_point(|&start| start <= clamped)
            .saturating_sub(1);
        let line_start = self.line_starts[line_idx];
        let slice = &self.source[line_start..clamped];
        let utf8_col_0 = slice.chars().count();
        let utf16_col_0: usize = slice.chars().map(char::len_utf16).sum();
        (line_idx + 1, utf8_col_0 + 1, line_idx, utf16_col_0)
    }
}

/// Static audited explanation template (zero LLMs at runtime).
pub struct ExplainTemplate {
    pub code: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub remediation: &'static str,
}

const EXPLAIN_TEMPLATES: &[ExplainTemplate] = &[
    ExplainTemplate {
        code: "XR0001",
        title: "Syntax error in R/xr source",
        summary: "The lossless CST parser could not form a valid expression or xr annotation at this span.",
        remediation: "Check matching delimiters, operator placement, or v0.1 newline guards in '<:' and '::<...>'.",
    },
    ExplainTemplate {
        code: "XR0002",
        title: "Lexical error in source text",
        summary: "The lexer could not tokenize the input at this span (e.g., an unterminated string or invalid character).",
        remediation: "Inspect the raw bytes around the span; ensure the file is valid UTF-8 and strings are terminated.",
    },
    ExplainTemplate {
        code: "XR0003",
        title: "Invalid xr annotation placement",
        summary: "An xr extension construct ('<:', '::<...>', or a type binding) appears where plain R grammar does not allow it.",
        remediation: "Move the annotation to a supported position or remove it; check the v0.1 newline guards.",
    },
    ExplainTemplate {
        code: "XR0004",
        title: "Source encoding violation",
        summary: "The source violates the xr encoding contract (expected UTF-8 without a byte-order mark).",
        remediation: "Re-encode the file as UTF-8 and strip any BOM or non-UTF-8 byte sequences.",
    },
    ExplainTemplate {
        code: "XR0005",
        title: "Wrong type annotation operator",
        summary: "Use '<:' for local typed bindings ('x <: Numeric <- 1') and ':' for function parameters and return types ('function(x: Numeric): Numeric').",
        remediation: "Replace ':' with '<:' on local bindings, or replace '<:' / '->' with ':' in function signatures.",
    },
    ExplainTemplate {
        code: "XR0101",
        title: "Primitive type mismatch",
        summary: "The expression has type '{found}' where '{expected}' was required.",
        remediation: "Coerce explicitly (e.g., 'as.numeric', 'as.character') or adjust the annotation to the inferred type.",
    },
    ExplainTemplate {
        code: "XR0102",
        title: "Invalid pipe placeholder usage",
        summary: "The base R pipe '|>' requires a function call on the right-hand side and allows '_' at most once as a top-level named argument.",
        remediation: "Pass '_' once as a top-level named argument (e.g., 'df |> lm(y ~ x, data = _)') or rewrite as an anonymous function.",
    },
    ExplainTemplate {
        code: "XR0104",
        title: "Unbound symbol fell back to a package closure",
        summary: "'{symbol}' is not bound locally, so findVar fell back to the search path and found a package closure instead of a data value.",
        remediation: "Define '{symbol}' locally or qualify the intended package object (e.g., 'stats::df'); certainty: {certainty}.",
    },
    ExplainTemplate {
        code: "XR0105",
        title: "Ambiguous search-path shadowing",
        summary: "'{symbol}' resolves to different bindings depending on library() order on the dynamic search path.",
        remediation: "Qualify the symbol with 'pkg::symbol' or pin the intended package order; certainty: {certainty}.",
    },
    ExplainTemplate {
        code: "XR0106",
        title: "Unknown type name in xr annotation",
        summary: "Type '{found}' is not a known built-in xr type or declared type alias.",
        remediation: "Use a valid xr type (Numeric, Integer, Logical, Character, DataFrame, Matrix, Formula, Scoped, Dynamic) or declare a 'type' alias.",
    },
    ExplainTemplate {
        code: "XR0201",
        title: "Column absent in closed DataFrame row schema",
        summary: "The static schema proves that column '{column}' does not exist in the closed DataFrame<{...}>.",
        remediation: "Verify the column spelling or open the row schema with '..R' if extra columns are expected.",
    },
    ExplainTemplate {
        code: "XR0301",
        title: "Package stub (.d.xr) resolution failure",
        summary: "The symbol '{symbol}' could not be resolved against the frozen package manifest or .d.xr stubs.",
        remediation: "Check the package name and symbol spelling, or regenerate stubs with 'xr-stubgen'.",
    },
    ExplainTemplate {
        code: "XR0307",
        title: "Variable may be uninitialized on some control-flow paths",
        summary: "Symbol '{symbol}' is assigned only on a conditional or 0-trip loop path and may be uninitialized when read.",
        remediation: "Initialize '{symbol}' before the conditional/loop or assign it on all branches.",
    },
    ExplainTemplate {
        code: "XR0401",
        title: "Use is.na(x) instead of == NA (lint:equals_na)",
        summary: "Comparing with '== NA' or '!= NA' evaluates to NA in R instead of a logical vector.",
        remediation: "Replace with 'is.na(x)' or '!is.na(x)'.",
    },
    ExplainTemplate {
        code: "XR0402",
        title: "Use is.null(x) instead of == NULL (lint:equals_null)",
        summary: "Comparing with '== NULL' or '!= NULL' returns logical(0) in R instead of a scalar logical.",
        remediation: "Replace with 'is.null(x)' or '!is.null(x)'.",
    },
    ExplainTemplate {
        code: "XR0403",
        title: "Use is.nan(x) instead of == NaN (lint:equals_nan)",
        summary: "Comparing with '== NaN' or '!= NaN' yields NA in R.",
        remediation: "Replace with 'is.nan(x)' or '!is.nan(x)'.",
    },
    ExplainTemplate {
        code: "XR0404",
        title: "Use TRUE/FALSE instead of T/F (lint:true_false_symbol)",
        summary: "'T' and 'F' are mutable variables in R that can be overwritten, unlike reserved keywords TRUE/FALSE.",
        remediation: "Replace 'T' with 'TRUE' and 'F' with 'FALSE'.",
    },
    ExplainTemplate {
        code: "XR0410",
        title: "Use seq_len()/seq_along() instead of 1:length() (lint:seq_length)",
        summary: "'1:length(x)' or '1:nrow(x)' loops backwards from 1 to 0 when the object is empty.",
        remediation: "Use 'seq_along(x)', 'seq_len(nrow(x))', or 'seq_len(ncol(x))'.",
    },
    ExplainTemplate {
        code: "XR0406",
        title: "Use <- instead of = for assignment (lint:assignment_operator)",
        summary: "Tidyverse / R style reserves '=' for named arguments and uses '<-' for assignment.",
        remediation: "Replace '=' assignment with '<-'.",
    },
    ExplainTemplate {
        code: "XR0407",
        title: "Use inherits(x, cls) instead of class(x) == cls (lint:class_equals)",
        summary: "An object in R can have multiple classes, making 'class(x) == \"...\"' fragile.",
        remediation: "Use 'inherits(x, \"...\")'.",
    },
    ExplainTemplate {
        code: "XR0408",
        title: "Use anyNA(x) instead of any(is.na(x)) (lint:any_is_na)",
        summary: "'anyNA(x)' is faster and avoids allocating an intermediate logical vector.",
        remediation: "Replace 'any(is.na(x))' with 'anyNA(x)'.",
    },
    ExplainTemplate {
        code: "XR0409",
        title: "Avoid semicolons to terminate or separate R statements (lint:semicolon)",
        summary: "Tidyverse / lintr style places each R statement on its own line without ';' separators.",
        remediation: "Remove trailing ';' or split ';'-separated statements onto separate lines.",
    },
    ExplainTemplate {
        code: "XR0501",
        title: "Invalid or inconsistent DESCRIPTION / xr.toml metadata",
        summary: "The package DESCRIPTION is missing required CRAN DCF fields, references a missing Collate file, or disagrees with xr.toml.",
        remediation: "Ensure DESCRIPTION defines Package, Title, Version, Description, and License, and matches xr.toml.",
    },
    ExplainTemplate {
        code: "XR0502",
        title: "NAMESPACE export missing from R/ sources",
        summary: "Symbol '{symbol}' is exported in NAMESPACE but has no top-level definition across R/*.xr or R/*.R.",
        remediation: "Define '{symbol}' in R/ or remove the stale export/S3method entry from NAMESPACE.",
    },
    ExplainTemplate {
        code: "XR0405",
        title: "@native function violates static E2 numeric kernel subset",
        summary: "@native symbol '{symbol}' requires closed static numeric parameter/return types and forbids Dynamic, Nullable, <<- super-assignment, ifelse(), or NSE calls (eval/substitute/parent.frame).",
        remediation: "Annotate all parameters and return type as static Numeric/Double/Integer (!na optional) and replace Dynamic/ifelse()/<<- with pure numeric control flow.",
    },
    ExplainTemplate {
        code: "XR0503",
        title: "Undeclared package dependency in DESCRIPTION",
        summary: "Package '{symbol}' is referenced via NAMESPACE or R/ sources without being declared in DESCRIPTION Imports/Depends/Suggests.",
        remediation: "Add '{symbol}' to DESCRIPTION Imports/Depends (or Suggests for runtime library() calls).",
    },
    ExplainTemplate {
        code: "XR0504",
        title: "Duplicate top-level package symbol or lockfile drift",
        summary: "Symbol '{symbol}' is defined at top level in multiple R/ files or xr.lock failed validation.",
        remediation: "Keep a single canonical definition per top-level package symbol and verify xr.lock.",
    },
    ExplainTemplate {
        code: "XR0505",
        title: "Native .Call() C ABI or NAMESPACE registration mismatch",
        summary: "Native .Call('{symbol}') disagrees with src/ R_CallMethodDef[] (expected {expected} arg(s), found {found}) or lacks useDynLib() in NAMESPACE.",
        remediation: "Match the exact registered C symbol name and SEXP arity in src/init.c and declare useDynLib(<pkg>, .registration = TRUE) in NAMESPACE.",
    },
    ExplainTemplate {
        code: "XR0411",
        title: "Roxygen `#' @native`/`@requires`/`@ensures` tag collides with roxygen2",
        summary: "Found '{found}' in a Roxygen block; roxygen2 emits an unknown-tag warning unless single-hash comments are used.",
        remediation: "Rewrite `#' @...` to single-hash `{expected}` after the Roxygen docstring.",
    },
    ExplainTemplate {
        code: "XR0412",
        title: "Non-logical expression inside `stopifnot()`",
        summary: "stopifnot({found}) always errors in R because integer/numeric values are not coerced to logical.",
        remediation: "Use an explicit logical comparison such as `length(x) > 0L`.",
    },
    ExplainTemplate {
        code: "XR0601",
        title: "R runtime execution error",
        summary: "Executing the transpiled R code raised a runtime error.",
        remediation: "Inspect the error message, stack srcref line/column, and partial stdout to fix the runtime failure.",
    },
    ExplainTemplate {
        code: "XR0701",
        title: "Static contract contradiction",
        summary: "Contract preconditions for '{symbol}' are unsatisfiable or violated by concrete arguments (expected {expected}, found {found}).",
        remediation: "Fix the conflicting `# @requires` / `stopifnot()` bounds or pass arguments satisfying the contract.",
    },
    ExplainTemplate {
        code: "XR0702",
        title: "@native loop fell back to checked 1-based indexing",
        summary: "Indexed read '{found}' in `@native` kernel '{symbol}' could not prove dimension equality ({expected}) and fell back from 0..n SIMD.",
        remediation: "Add `# @requires length(vec) == length(bound_vec)` or `all(idx >= 1L & idx <= length(table))` to unlock zero-overhead 0..n SIMD.",
    },
    ExplainTemplate {
        code: "XR0703",
        title: "@native reduction uses Kahan-SIMD8 default (D1-C)",
        summary: "Reduction kernel '{symbol}' defaults to compensated `fp = \"kahan_simd8\"` for catastrophic-cancellation immunity (zero ULP drift).",
        remediation: "Keep the default for numerical stability (e.g. BFGS), or opt into `# @native(fp = \"fast\")` for pure streaming sums.",
    },
];

#[must_use]
pub fn explain_code(code: &str) -> Option<&'static ExplainTemplate> {
    EXPLAIN_TEMPLATES.iter().find(|t| t.code == code)
}

#[must_use]
pub fn render_human(diag: &DiagnosticIr, source: &str) -> String {
    let level = match diag.severity {
        Severity::Error => Level::Error,
        Severity::Warning => Level::Warning,
        Severity::Info => Level::Info,
        Severity::Hint => Level::Help,
    };
    let start = (diag.primary_span.byte_start as usize).min(source.len());
    let end = (diag.primary_span.byte_end as usize)
        .max(start)
        .min(source.len());

    let msg = level.title(&diag.message).id(&diag.code).snippet(
        Snippet::source(source)
            .origin(&diag.primary_span.file)
            .fold(true)
            .annotation(level.span(start..end).label(&diag.message)),
    );
    Renderer::plain().render(msg).to_string()
}

fn fact_scalar<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string())
}

fn fact_text(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| "unknown".to_string())
}

fn interpolate_facts(template: &str, facts: &DiagnosticFacts) -> String {
    template
        .replace("{symbol}", &fact_text(&facts.symbol))
        .replace("{symbol_kind}", &fact_scalar(&facts.symbol_kind))
        .replace("{resolution_mode}", &fact_scalar(&facts.resolution_mode))
        .replace("{certainty}", &fact_scalar(&facts.certainty))
        .replace("{expected}", &fact_text(&facts.expected))
        .replace("{found}", &fact_text(&facts.found))
        .replace("{column}", &fact_text(&facts.column))
}

/// Renders the static `xr explain` template for `diag.code`, interpolating
/// `{symbol}`, `{symbol_kind}`, `{resolution_mode}`, `{certainty}`,
/// `{expected}`, `{found}`, and `{column}` placeholders from `diag.facts`.
///
/// Returns `None` when no audited template exists for the diagnostic code.
#[must_use]
pub fn render_explain_with_facts(diag: &DiagnosticIr) -> Option<String> {
    let template = explain_code(&diag.code)?;
    let facts = &diag.facts;
    Some(format!(
        "{} — {}\n\n{}\n\nRemediation: {}",
        template.code,
        interpolate_facts(template.title, facts),
        interpolate_facts(template.summary, facts),
        interpolate_facts(template.remediation, facts),
    ))
}
