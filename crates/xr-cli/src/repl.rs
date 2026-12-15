//! Interactive `xr` interpreter / REPL (`xr` or `xr repl`) combining `<2 ms`
//! static `xr` type inference & Rust-grade diagnostics with persistent
//! out-of-process `xr-worker` (`Rscript --vanilla`, 0% `libR`) evaluation.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use xr_diagnostic::{Certainty, FixApplicability, Severity, render_human, validate_and_apply_fix};
use xr_mcp::check_source_with_bindings;
use xr_transpile::transpile_xr_to_r;
use xr_types::XrType;
use xr_worker::RWorkerSession;

const REPL_HELP: &str = r#"Comandos del intérprete interactivo xr:
  :help, :?        Mostrar esta ayuda y ejemplos rápidos
  :type <expr>     Inferir el tipo estático de <expr> sin ejecutar R (<2 ms)
  :r <expr>        Mostrar el código R CRAN transpilado 1:1 para <expr>
  :env             Inspeccionar variables en .GlobalEnv (PROMSXP-safe) y tipos inferidos
  :fix             Aplicar el último arreglo automático sugerido y evaluarlo
  :plots           Listar gráficos SVG guardados en esta sesión
  :reset           Reiniciar el worker R en blanco (nueva generación)
  :q, :quit, q()   Salir del intérprete

Ejemplos para probar la sintaxis de xr / R:
  df <- subset(mtcars, mpg > 20)
  head(df, 4)
  df$mpgg                         # Error XR0201 con sugerencia automática df$mpg
  A <- matrix(rnorm(9), 3, 3); B <- matrix(rnorm(9), 3, 3); A + B
  plot(df$wt, df$mpg, main = "MPG vs Peso", pch = 19, col = "teal")"#;

pub fn run_interactive_repl() -> anyhow::Result<ExitCode> {
    let interactive = io::stdin().is_terminal();
    let mut worker = RWorkerSession::spawn_from_path()?;

    if interactive {
        println!(
            "xr {} — Intérprete Interactivo de Extended R (0% libR · worker gen {})",
            env!("CARGO_PKG_VERSION"),
            worker.worker_generation()
        );
        println!(
            "Escribe código R/xr para explorar datos, o :help para comandos (:q para salir).\n"
        );
    }

    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();

    let mut history_xr = String::new();
    let mut prev_types: BTreeMap<String, String> = BTreeMap::new();
    let mut last_fix_snippet: Option<String> = None;
    let mut saved_plots: Vec<PathBuf> = Vec::new();
    let mut buf = String::new();

    loop {
        if interactive {
            let prompt = if buf.is_empty() { "xr> " } else { "  + " };
            write!(stdout, "{prompt}")?;
            stdout.flush()?;
        }

        let mut line = String::new();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            if !buf.trim().is_empty() {
                eval_repl_chunk(
                    &buf,
                    &mut worker,
                    &mut history_xr,
                    &mut prev_types,
                    &mut last_fix_snippet,
                    &mut saved_plots,
                );
            }
            if interactive {
                println!();
            }
            break;
        }

        let trimmed = line.trim();
        if buf.is_empty() {
            if trimmed.is_empty() {
                continue;
            }
            if matches!(trimmed, ":q" | ":quit" | "q()" | "quit()") {
                break;
            }
            if matches!(trimmed, ":help" | ":?") {
                println!("{REPL_HELP}");
                continue;
            }
            if trimmed == ":reset" {
                let gen_id = worker.restart()?;
                history_xr.clear();
                prev_types.clear();
                last_fix_snippet = None;
                println!("Worker R reiniciado (generación {gen_id}).");
                continue;
            }
            if trimmed == ":plots" {
                if saved_plots.is_empty() {
                    println!("No hay gráficos SVG capturados todavía en esta sesión.");
                } else {
                    for (idx, p) in saved_plots.iter().enumerate() {
                        println!("  [{}] {}", idx + 1, p.display());
                    }
                }
                continue;
            }
            if trimmed == ":env" {
                print_env(&mut worker, &prev_types)?;
                continue;
            }
            if let Some(expr) = trimmed.strip_prefix(":type ") {
                inspect_expr_type(expr, &history_xr);
                continue;
            }
            if let Some(expr) = trimmed.strip_prefix(":r ") {
                match transpile_xr_to_r(expr) {
                    Ok(r_code) => print!("{r_code}"),
                    Err(errs) => {
                        for e in errs {
                            eprintln!("error de sintaxis: {}", e.message);
                        }
                    }
                }
                continue;
            }
            if trimmed == ":fix" {
                if let Some(fixed) = last_fix_snippet.take() {
                    println!("Aplicando arreglo: {}", fixed.trim());
                    eval_repl_chunk(
                        &fixed,
                        &mut worker,
                        &mut history_xr,
                        &mut prev_types,
                        &mut last_fix_snippet,
                        &mut saved_plots,
                    );
                } else {
                    println!("No hay ningún arreglo pendiente.");
                }
                continue;
            }
        }

        buf.push_str(&line);
        if needs_continuation(&buf) {
            continue;
        }

        let chunk = std::mem::take(&mut buf);
        eval_repl_chunk(
            &chunk,
            &mut worker,
            &mut history_xr,
            &mut prev_types,
            &mut last_fix_snippet,
            &mut saved_plots,
        );
    }

    Ok(ExitCode::SUCCESS)
}

fn eval_repl_chunk(
    chunk: &str,
    worker: &mut RWorkerSession,
    history_xr: &mut String,
    prev_types: &mut BTreeMap<String, String>,
    last_fix_snippet: &mut Option<String>,
    saved_plots: &mut Vec<PathBuf>,
) {
    let prev_len = history_xr.len();
    let candidate = if history_xr.is_empty() {
        chunk.to_string()
    } else {
        format!("{history_xr}\n{chunk}")
    };

    let (diags, timings, bindings) = check_source_with_bindings("<repl>.xr", &candidate, 1);
    let new_diags: Vec<_> = diags
        .into_iter()
        .filter(|d| (d.primary_span.byte_start as usize) >= prev_len)
        .collect();

    let has_errors = new_diags.iter().any(|d| d.severity == Severity::Error);
    for d in &new_diags {
        eprintln!("{}", render_human(d, &candidate));
        if d.facts.certainty == Certainty::ProvenClosedProfile
            && let Some(fix) = d
                .fixes
                .iter()
                .find(|f| f.applicability == FixApplicability::MachineApplicable)
            && let Ok(patched_all) = validate_and_apply_fix(&candidate, fix, d.facts.certainty)
            && patched_all.len() > prev_len
        {
            let slice = patched_all[prev_len..].trim_start_matches('\n').to_string();
            *last_fix_snippet = Some(slice);
        }
    }
    if has_errors {
        if last_fix_snippet.is_some() {
            eprintln!("Tip: escribe :fix para aplicar la corrección sugerida automáticamente.");
        }
        return;
    }

    match worker.eval_cell("repl", chunk) {
        Ok(rep) => {
            *history_xr = candidate;
            if !rep.stdout.trim().is_empty() {
                println!("{}", rep.stdout.trim_end());
            }
            if !rep.stderr.trim().is_empty() {
                eprintln!("{}", rep.stderr.trim_end());
            }
            for svg in rep.plots_svg {
                if let Ok(path) = persist_repl_plot(saved_plots.len() + 1, &svg) {
                    println!("📈 Gráfico SVG guardado en: {}", path.display());
                    saved_plots.push(path);
                }
            }
            let mut changed_types = Vec::new();
            for (name, ty) in bindings {
                let desc = ty.detailed_schema_name();
                if prev_types.get(&name).map(String::as_str) != Some(desc.as_str()) {
                    prev_types.insert(name.clone(), desc.clone());
                    changed_types.push(format!("{name}: {desc}"));
                }
            }
            if !changed_types.is_empty() {
                println!("↳ {} ({} µs)", changed_types.join(" | "), timings.total_us);
            }
        }
        Err(err) => {
            eprintln!("error R: {err:#}");
        }
    }
}

fn inspect_expr_type(expr: &str, history_xr: &str) {
    let probe_name = "__xr_probe__";
    let candidate = if history_xr.is_empty() {
        format!("{probe_name} <- ({expr})\n")
    } else {
        format!("{history_xr}\n{probe_name} <- ({expr})\n")
    };
    let (diags, timings, bindings) = check_source_with_bindings("<probe>.xr", &candidate, 1);
    for d in &diags {
        if d.severity == Severity::Error {
            eprintln!("{}", render_human(d, &candidate));
        }
    }
    if let Some((_, ty)) = bindings.iter().find(|(n, _)| n == probe_name) {
        println!(
            "Tipo inferido: {} ({} µs)",
            ty.detailed_schema_name(),
            timings.total_us
        );
    } else {
        println!(
            "Tipo inferido: {} ({} µs)",
            XrType::Dynamic.display_name(),
            timings.total_us
        );
    }
}

fn print_env(
    worker: &mut RWorkerSession,
    prev_types: &BTreeMap<String, String>,
) -> anyhow::Result<()> {
    let live = worker.inspect_env()?;
    if live.is_empty() {
        println!(".GlobalEnv vacío.");
        return Ok(());
    }
    for b in live {
        let inferred = prev_types.get(&b.name).map(String::as_str).unwrap_or("-");
        println!("  {:18} | R: {:20} | xr: {}", b.name, b.kind, inferred);
    }
    Ok(())
}

fn persist_repl_plot(idx: usize, svg: &str) -> anyhow::Result<PathBuf> {
    let dir = env::temp_dir().join("xr-repl-plots");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("plot_{idx:03}.svg"));
    fs::write(&path, svg)?;
    Ok(path)
}

fn needs_continuation(src: &str) -> bool {
    let mut parens = 0_i32;
    let mut braces = 0_i32;
    let mut brackets = 0_i32;
    let mut in_sq = false;
    let mut in_dq = false;
    let mut prev_escape = false;

    for ch in src.chars() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' && (in_sq || in_dq) {
            prev_escape = true;
            continue;
        }
        if ch == '\'' && !in_dq {
            in_sq = !in_sq;
            continue;
        }
        if ch == '"' && !in_sq {
            in_dq = !in_dq;
            continue;
        }
        if in_sq || in_dq {
            continue;
        }
        match ch {
            '(' => parens += 1,
            ')' => parens -= 1,
            '{' => braces += 1,
            '}' => braces -= 1,
            '[' => brackets += 1,
            ']' => brackets -= 1,
            _ => {}
        }
    }

    if in_sq || in_dq || parens > 0 || braces > 0 || brackets > 0 {
        return true;
    }
    let trimmed = src.trim_end();
    ["|>", "<-", "+", "-", "*", "/", ","]
        .iter()
        .any(|op| trimmed.ends_with(op))
}
