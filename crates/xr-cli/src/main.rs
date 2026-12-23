//! `xr` (Extended R) single-binary CLI entrypoint (MIT, 0% libR).

mod daemon;
mod doc_cmd;
mod pkg_cmd;
mod repl;

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand, ValueEnum};
use xr_diagnostic::{Severity, explain_code, render_human};
use xr_mcp::check_source_in_project;
use xr_mcp::pkg_check::{check_package_dir, resolve_package_dir};
use xr_pkg::{CasStore, XrLockfile, materialize_offline_library};
use xr_transpile::{
    build_cran_target, build_provenance_for_package, build_provenance_for_source,
    donate_pure_r_target, format_xr_source, transpile_xr_to_pure_r, write_provenance_atomic,
};

#[derive(Debug, Parser)]
#[command(name = "xr", version, about = "Extended R (xr) compiler & toolchain")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Human,
    AgentJson,
}

#[derive(Debug, Subcommand)]
enum DaemonSubcommand {
    /// Print daemon status
    Status,
    /// Stop the running per-user daemon
    Stop,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Statically check an .R or .xr file without launching R
    Check {
        file: PathBuf,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
        /// Print phase microsecond timings (parse/hir/typecheck/total) to stderr
        #[arg(long)]
        timings: bool,
        /// Treat warnings (e.g. XR0301, XR040x) as errors
        #[arg(long)]
        deny_warnings: bool,
        /// Write `.xr-provenance.json` manifest (including `fp_mode` & `guard_tier`)
        #[arg(long)]
        provenance: Option<PathBuf>,
        /// Apply machine-applicable fixes and format CST before checking
        #[arg(long)]
        fix: bool,
        /// Include deterministic remediation explanations for any reported diagnostic codes
        #[arg(long)]
        explain: bool,
        /// Fuzz parameter types and `# @requires` contract boundaries via Rscript
        #[arg(long)]
        test_contracts: bool,
    },
    /// Deterministic offline explanation for an XR diagnostic code
    Explain { code: String },
    /// Format an .R or .xr file cleanly using the lossless CST
    Fmt {
        file: PathBuf,
        #[arg(long)]
        check: bool,
    },
    /// Transpile .xr to CRAN-compatible .R (or --pure-r)
    Build {
        #[arg(long)]
        cran: bool,
        #[arg(long)]
        pure_r: bool,
        #[arg(default_value = ".")]
        input: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
        /// Write `.xr-provenance.json` manifest
        #[arg(long)]
        provenance: Option<PathBuf>,
    },
    /// Transpile .xr / annotated .R to zero-residue standard R (--pure-r)
    Transpile {
        #[arg(long)]
        pure_r: bool,
        #[arg(default_value = ".")]
        input: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Validate a canonical xr.lock lockfile
    LockVerify {
        #[arg(default_value = "xr.lock")]
        lockfile: PathBuf,
    },
    /// Start the xr MCP server
    Mcp,
    /// Start the Content-Length-framed xr LSP server over stdio
    Lsp,
    /// Launch the interactive xr interpreter (REPL)
    Repl,
    /// Run static lintr/jarl checks and alignment verification (optionally --fix)
    Lint {
        file: PathBuf,
        #[arg(long)]
        fix: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Generate .d.xr type stubs from installed CRAN packages (0% libR)
    Stubgen {
        #[arg(long)]
        top50: bool,
        #[arg(long, value_delimiter = ',')]
        packages: Vec<String>,
        #[arg(long, default_value = "stubs/cran50")]
        out_dir: PathBuf,
    },
    /// Ingest a .tar.gz package tarball into a 0444 CasStore
    CasIngest {
        tarball: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        version: String,
        #[arg(long, default_value = ".xr/cas")]
        cas: PathBuf,
    },
    /// Materialize offline .xr/library/ from xr.lock and verified 0444 CasStore
    Materialize {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long, default_value = ".xr/cas")]
        cas: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Initialize a new xr.toml project
    Init {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        registry: Option<String>,
    },
    /// Add a dependency from XRAN and update xr.lock + .xr/library/
    Add {
        package: String,
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        registry: Option<String>,
    },
    /// Remove a dependency from xr.toml
    Remove {
        package: String,
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Resolve xr.toml against XRAN into canonical xr.lock
    Lock {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        registry: Option<String>,
    },
    /// Sync .xr/library/ (and optionally compile .xr/r-lib) from xr.toml / xr.lock
    Sync {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        registry: Option<String>,
        #[arg(long)]
        compile_r_lib: bool,
    },
    /// Package and publish a dual CRAN+xr package to XRAN
    Publish {
        #[arg(default_value = ".")]
        pkg_dir: PathBuf,
        #[arg(long, default_value = pkg_cmd::DEFAULT_XRAN_URL)]
        registry: String,
        #[arg(long, default_value = "XRAN_PUBLISH_TOKEN")]
        token_env: String,
    },
    /// Search packages on an XRAN registry
    Search {
        query: Option<String>,
        #[arg(long, default_value = pkg_cmd::DEFAULT_XRAN_URL)]
        registry: String,
    },
    /// Port an R package into an .xr package with .d.xr type stubs
    Port {
        src_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    /// Typecheck, transpile, and execute an .xr script (isolated by default; --daemon for warm reuse)
    Run {
        script: Option<PathBuf>,
        #[arg(long)]
        deny_warnings: bool,
        #[arg(long)]
        daemon: bool,
        #[arg(long)]
        daemon_stop: bool,
        #[arg(long)]
        no_native: bool,
        #[arg(long)]
        plot_out: Option<PathBuf>,
        #[arg(long)]
        provenance: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Documentation & literate `.xrmd` tools (`rd`, `render`)
    Doc {
        #[command(subcommand)]
        action: doc_cmd::DocSubcommand,
    },
    /// Static `pkgdown`-style website generator & GitHub Pages deploy (`build`, `init-pages`, `deploy`)
    Site {
        #[command(subcommand)]
        action: doc_cmd::SiteSubcommand,
    },
    /// Manage the per-user warm R daemon (`status` / `stop`)
    Daemon {
        #[command(subcommand)]
        action: DaemonSubcommand,
    },
    #[command(hide = true)]
    DaemonServe {
        #[arg(long)]
        state_file: PathBuf,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("xr error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    let Some(command) = cli.command else {
        return repl::run_interactive_repl();
    };
    match command {
        Commands::Check {
            file,
            format,
            timings,
            deny_warnings,
            provenance,
            fix,
            explain,
            test_contracts,
        } => {
            if fix || explain || test_contracts {
                let rep = xr_mcp::compound_tools::verify_and_autofix_path_with_opts(
                    &file,
                    fix,
                    deny_warnings,
                    test_contracts,
                )?;
                if let Some(prov_path) = provenance.as_deref() {
                    if let Some(pkg_dir) = resolve_package_dir(&file) {
                        let prov = build_provenance_for_package(&pkg_dir)?;
                        write_provenance_atomic(prov_path, &prov)?;
                    } else if let Ok(src) = fs::read_to_string(&file)
                        && let Ok(prov) = build_provenance_for_source(&file.to_string_lossy(), &src)
                    {
                        write_provenance_atomic(prov_path, &prov)?;
                    }
                }
                if timings {
                    eprintln!(
                        "timings_us parse={} hir={} typecheck={} total={}",
                        rep.timings.parse_us,
                        rep.timings.hir_us,
                        rep.timings.typecheck_us,
                        rep.timings.total_us
                    );
                }
                match format {
                    OutputFormat::AgentJson => {
                        println!("{}", serde_json::to_string_pretty(&rep)?);
                    }
                    OutputFormat::Human => {
                        if rep.applied_fixes > 0 || rep.formatted {
                            println!(
                                "xr autofix: applied {} fix(es){}",
                                rep.applied_fixes,
                                if rep.formatted { ", CST formatted" } else { "" }
                            );
                        }
                        let fallback_src = rep
                            .source
                            .clone()
                            .unwrap_or_else(|| fs::read_to_string(&file).unwrap_or_default());
                        let mut printed_explain = std::collections::BTreeSet::new();
                        for d in &rep.diagnostics {
                            let src = if rep.source.is_some() {
                                fallback_src.as_str()
                            } else {
                                ""
                            };
                            if src.is_empty() {
                                let disk =
                                    fs::read_to_string(&d.primary_span.file).unwrap_or_default();
                                println!("{}", render_human(d, &disk));
                            } else {
                                println!("{}", render_human(d, src));
                            }
                            if explain
                                && printed_explain.insert(d.code.clone())
                                && let Some(exp) = rep.explanations.get(&d.code)
                            {
                                println!("  Remediation ({}): {}", d.code, exp.remediation);
                            }
                        }
                        if let Some(ref fuzz) = rep.contract_fuzz {
                            for h in &fuzz.silent_holes {
                                eprintln!(
                                    "Contract hole in {} [{}]: {}",
                                    h.function, h.probe, h.detail
                                );
                            }
                        }
                        if rep.clean {
                            let k_info: Vec<String> = rep
                                .native_kernels
                                .iter()
                                .map(|k| format!("{}[{}, {}]", k.function, k.guard_tier, k.fp_mode))
                                .collect();
                            let fuzz_msg = rep.contract_fuzz.as_ref().map_or(String::new(), |f| {
                                format!(", contracts {}/{}", f.probes_passed, f.probes_total)
                            });
                            println!(
                                "xr check OK: {} ({} @native kernel(s){}, {} elided call(s){})",
                                file.display(),
                                k_info.len(),
                                if k_info.is_empty() {
                                    String::new()
                                } else {
                                    format!(": {}", k_info.join(", "))
                                },
                                rep.elided_call_sites.len(),
                                fuzz_msg
                            );
                        }
                    }
                }
                return Ok(if rep.clean {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                });
            }
            if let Some(pkg_dir) = resolve_package_dir(&file) {
                let rep = check_package_dir(&pkg_dir)?;
                if let Some(prov_path) = provenance.as_deref() {
                    let prov = build_provenance_for_package(&pkg_dir)?;
                    write_provenance_atomic(prov_path, &prov)?;
                }
                if timings {
                    eprintln!(
                        "timings_us parse={} hir={} typecheck={} total={}",
                        rep.timings.parse_us,
                        rep.timings.hir_us,
                        rep.timings.typecheck_us,
                        rep.timings.total_us
                    );
                }
                match format {
                    OutputFormat::AgentJson => {
                        println!("{}", serde_json::to_string_pretty(&rep.diagnostics)?);
                    }
                    OutputFormat::Human => {
                        for d in &rep.diagnostics {
                            let src = fs::read_to_string(pkg_dir.join(&d.primary_span.file))
                                .unwrap_or_default();
                            println!("{}", render_human(d, &src));
                        }
                        if rep.diagnostics.is_empty() {
                            println!(
                                "xr check OK: {} ({} file(s), {} export(s))",
                                pkg_dir.display(),
                                rep.checked_files.len(),
                                rep.exported_symbols.len()
                            );
                        }
                    }
                }
                let has_err = rep.diagnostics.iter().any(|d| {
                    d.severity == Severity::Error
                        || (deny_warnings && d.severity == Severity::Warning)
                });
                return Ok(if has_err {
                    ExitCode::from(1)
                } else {
                    ExitCode::SUCCESS
                });
            }

            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            let (diags, phase_timings) = if doc_cmd::is_literate_ext(&file) {
                xr_doc::literate::check_literate_str(&file.to_string_lossy(), &source)
            } else {
                check_source_in_project(&file, &source, 1)
            };
            if let Some(prov_path) = provenance.as_deref()
                && let Ok(prov) = build_provenance_for_source(&file.to_string_lossy(), &source)
            {
                write_provenance_atomic(prov_path, &prov)?;
            }
            if timings {
                eprintln!(
                    "timings_us parse={} hir={} typecheck={} total={}",
                    phase_timings.parse_us,
                    phase_timings.hir_us,
                    phase_timings.typecheck_us,
                    phase_timings.total_us
                );
            }
            match format {
                OutputFormat::AgentJson => {
                    println!("{}", serde_json::to_string_pretty(&diags)?);
                }
                OutputFormat::Human => {
                    for d in &diags {
                        println!("{}", render_human(d, &source));
                    }
                }
            }
            let has_err = diags.iter().any(|d| {
                d.severity == Severity::Error || (deny_warnings && d.severity == Severity::Warning)
            });
            if has_err {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        Commands::Explain { code } => {
            if let Some(tpl) = explain_code(&code) {
                println!(
                    "{} — {}\n\n{}\n\nRemediation: {}",
                    tpl.code, tpl.title, tpl.summary, tpl.remediation
                );
                Ok(ExitCode::SUCCESS)
            } else {
                eprintln!("Unknown diagnostic code: {code}");
                Ok(ExitCode::from(2))
            }
        }
        Commands::Fmt { file, check } => {
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            let formatted = format_xr_source(&source)?;
            if check {
                if formatted == source {
                    Ok(ExitCode::SUCCESS)
                } else {
                    eprintln!("{} needs formatting", file.display());
                    Ok(ExitCode::from(1))
                }
            } else {
                if formatted != source {
                    fs::write(&file, formatted)?;
                }
                Ok(ExitCode::SUCCESS)
            }
        }
        Commands::Build {
            cran,
            pure_r,
            input,
            out,
            format,
            provenance,
        } => {
            if !cran && !pure_r {
                bail!("pass `--cran` or `--pure-r` to `xr build`");
            }
            let res = if pure_r {
                donate_pure_r_target(&input, out.as_deref())
            } else {
                build_cran_target(&input, out.as_deref())
            };
            match res {
                Ok(report) => {
                    if cran && input.is_dir() && input.join("xr.toml").is_file() {
                        let prov = build_provenance_for_package(&input)?;
                        write_provenance_atomic(&input.join(".xr-provenance.json"), &prov)?;
                    }
                    if let Some(prov_path) = provenance.as_deref() {
                        let prov = if input.is_dir() {
                            build_provenance_for_package(&input)?
                        } else {
                            let src = fs::read_to_string(&input)?;
                            build_provenance_for_source(&input.to_string_lossy(), &src)?
                        };
                        write_provenance_atomic(prov_path, &prov)?;
                    }
                    match format {
                        OutputFormat::Human => println!(
                            "{} ready at {} ({} .xr transpiled, {} files copied)",
                            if pure_r {
                                "Pure-R donation"
                            } else {
                                "CRAN build"
                            },
                            report.output_root.display(),
                            report.transpiled_files,
                            report.copied_files
                        ),
                        OutputFormat::AgentJson => {
                            let payload = serde_json::json!({
                                "status": "ok",
                                "output_root": report.output_root.display().to_string(),
                                "transpiled_files": report.transpiled_files,
                                "copied_files": report.copied_files,
                                "diagnostics": [],
                            });
                            println!("{}", serde_json::to_string_pretty(&payload)?);
                        }
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(err) if matches!(format, OutputFormat::AgentJson) => {
                    let diag = pkg_cmd::make_runtime_diagnostic(
                        &input.to_string_lossy(),
                        "XR0501",
                        xr_diagnostic::CompilerPhase::Transpile,
                        xr_diagnostic::FactType::PackageContractViolation,
                        &format!("{err:#}"),
                        1,
                        1,
                    );
                    println!("{}", serde_json::to_string_pretty(&[diag])?);
                    Ok(ExitCode::from(1))
                }
                Err(err) => Err(err),
            }
        }
        Commands::Transpile {
            pure_r,
            input,
            out,
            format,
        } => {
            if !pure_r {
                bail!("pass `--pure-r` to `xr transpile`");
            }
            if input.is_file() && doc_cmd::is_literate_ext(&input) {
                let src = fs::read_to_string(&input)
                    .with_context(|| format!("failed to read {}", input.display()))?;
                let donated = xr_doc::literate::donate_literate_to_rmd(&src)?;
                if let Some(ref out_p) = out {
                    fs::write(out_p, &donated)?;
                } else if matches!(format, OutputFormat::Human) {
                    print!("{donated}");
                } else {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "status": "ok",
                            "r_source": donated,
                            "diagnostics": [],
                        }))?
                    );
                }
                return Ok(ExitCode::SUCCESS);
            }
            if input.is_file() && out.is_none() {
                let src = fs::read_to_string(&input)
                    .with_context(|| format!("failed to read {}", input.display()))?;
                let pure = transpile_xr_to_pure_r(&src)?;
                match format {
                    OutputFormat::Human => print!("{pure}"),
                    OutputFormat::AgentJson => {
                        let payload = serde_json::json!({
                            "status": "ok",
                            "r_source": pure,
                            "diagnostics": [],
                        });
                        println!("{}", serde_json::to_string_pretty(&payload)?);
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }
            let report = donate_pure_r_target(&input, out.as_deref())?;
            match format {
                OutputFormat::Human => println!(
                    "Pure-R donation ready at {} ({} file(s) transpiled, {} copied)",
                    report.output_root.display(),
                    report.transpiled_files,
                    report.copied_files
                ),
                OutputFormat::AgentJson => {
                    let payload = serde_json::json!({
                        "status": "ok",
                        "output_root": report.output_root.display().to_string(),
                        "transpiled_files": report.transpiled_files,
                        "copied_files": report.copied_files,
                        "diagnostics": [],
                    });
                    println!("{}", serde_json::to_string_pretty(&payload)?);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::LockVerify { lockfile } => {
            let raw = fs::read_to_string(&lockfile)
                .with_context(|| format!("failed to read {}", lockfile.display()))?;
            let parsed = XrLockfile::from_toml_str(&raw)?;
            parsed.validate()?;
            println!(
                "xr.lock OK (version {}, {} packages)",
                parsed.lock_version,
                parsed.packages.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Mcp => {
            xr_mcp::server::run_stdio_mcp_server()?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Lsp => {
            xr_mcp::lsp::run_stdio_lsp_server()?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Repl => repl::run_interactive_repl(),
        Commands::Lint { file, fix, format } => doc_cmd::run_lint_command(&file, fix, format),
        Commands::Stubgen {
            top50,
            packages,
            out_dir,
        } => {
            let pkgs: Vec<String> = if top50 || packages.is_empty() {
                xr_stubgen::TOP_50_CRAN_PACKAGES
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect()
            } else {
                packages
            };
            let rscript = xr_stubgen::find_system_rscript()
                .context("Rscript not found on PATH; cannot run stubgen")?;
            let manifest = xr_stubgen::harvest_packages(&rscript, &pkgs, &out_dir)?;
            println!(
                "xr stubgen OK: {} packages harvested to {} (schema {})",
                manifest.packages.len(),
                out_dir.display(),
                manifest.schema_version
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::CasIngest {
            tarball,
            name,
            version,
            cas,
        } => {
            let store = CasStore::new(&cas);
            let entry = store.ingest_tarball_file(&name, &version, &tarball, "noarch")?;
            println!(
                "xr cas-ingest OK: {}@{} sha256={} dir={}",
                entry.package,
                entry.version,
                entry.tarball_sha256,
                entry.entry_dir.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Materialize { project, cas, out } => {
            let store = CasStore::new(&cas);
            let rep = materialize_offline_library(&project, &store, out.as_deref())?;
            println!(
                "xr materialize OK: {} package(s) materialized to {} (skipped base: {})",
                rep.materialized_packages.len(),
                rep.library_dir.display(),
                rep.skipped_base_packages.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Init {
            dir,
            name,
            registry,
        } => pkg_cmd::cmd_init(&dir, name.as_deref(), registry.as_deref()),
        Commands::Add {
            package,
            project,
            registry,
        } => pkg_cmd::cmd_add(&project, &package, registry.as_deref()),
        Commands::Remove { package, project } => pkg_cmd::cmd_remove(&project, &package),
        Commands::Lock { project, registry } => pkg_cmd::cmd_lock(&project, registry.as_deref()),
        Commands::Sync {
            project,
            registry,
            compile_r_lib,
        } => pkg_cmd::cmd_sync(&project, registry.as_deref(), compile_r_lib),
        Commands::Publish {
            pkg_dir,
            registry,
            token_env,
        } => pkg_cmd::cmd_publish(&pkg_dir, &registry, &token_env),
        Commands::Search { query, registry } => pkg_cmd::cmd_search(query.as_deref(), &registry),
        Commands::Port { src_dir, out, name } => pkg_cmd::cmd_port(&src_dir, &out, name.as_deref()),
        Commands::Run {
            script,
            deny_warnings,
            daemon,
            daemon_stop,
            no_native,
            plot_out,
            provenance,
            format,
            args,
        } => {
            if daemon_stop {
                return daemon::cmd_daemon_stop();
            }
            let script_path = script
                .as_deref()
                .context("missing <SCRIPT> path (or pass --daemon-stop)")?;
            pkg_cmd::cmd_run(
                script_path,
                deny_warnings,
                daemon,
                no_native,
                plot_out.as_deref(),
                provenance.as_deref(),
                matches!(format, OutputFormat::AgentJson),
                &args,
            )
        }
        Commands::Doc { action } => doc_cmd::cmd_doc(action),
        Commands::Site { action } => doc_cmd::cmd_site(action),
        Commands::Daemon { action } => match action {
            DaemonSubcommand::Status => daemon::cmd_daemon_status(),
            DaemonSubcommand::Stop => daemon::cmd_daemon_stop(),
        },
        Commands::DaemonServe { state_file } => daemon::cmd_daemon_serve(&state_file),
    }
}
