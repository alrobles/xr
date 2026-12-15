//! Out-of-process R execution helper (ADR-003 boundary, MIT pattern inspired by oak_r_process).

pub mod data;
pub mod session;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

pub use data::{DataFrameColumnMeta, DataFramePage, WorkerProvenance};
pub use session::{
    RWorkerSession, WorkerBindingInfo, WorkerControlHandle, WorkerEvalReport, find_rscript_bin,
};

/// Runs an R snippet in a clean `R --vanilla --no-echo` subprocess.
pub fn run_text(r_bin: &Path, text: &str) -> anyhow::Result<Output> {
    let mut file = tempfile::Builder::new().suffix(".R").tempfile()?;
    file.write_all(text.as_bytes())?;
    Command::new(r_bin)
        .arg("--vanilla")
        .arg("--no-echo")
        .arg("-f")
        .arg(file.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?
        .wait_with_output()
        .map_err(Into::into)
}
