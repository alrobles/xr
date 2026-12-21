//! Out-of-process R execution helper (ADR-003 boundary, MIT pattern inspired by oak_r_process).

pub mod data;
pub mod pdf_svg;
mod pdf_svg_render;
pub mod r_locator;
pub mod session;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

pub use data::{DataFrameColumnMeta, DataFramePage, WorkerProvenance};
pub use pdf_svg::pdf_uncompressed_to_svg;
pub use r_locator::{
    allowed_worker_env_keys, derive_sibling_r_bin, find_r_bin, find_rscript_bin,
    strip_windows_verbatim_prefix,
};
pub use session::{RWorkerSession, WorkerBindingInfo, WorkerControlHandle, WorkerEvalReport};

/// Runs an R snippet in a clean `R --vanilla --no-echo` subprocess.
pub fn run_text(r_bin: &Path, text: &str) -> anyhow::Result<Output> {
    let mut file = tempfile::Builder::new().suffix(".R").tempfile()?;
    file.write_all(text.as_bytes())?;
    let mut cmd = Command::new(r_bin);
    cmd.env_clear();
    for key in allowed_worker_env_keys() {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    cmd.arg("--vanilla")
        .arg("--no-echo")
        .arg("-f")
        .arg(file.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?
        .wait_with_output()
        .map_err(Into::into)
}
