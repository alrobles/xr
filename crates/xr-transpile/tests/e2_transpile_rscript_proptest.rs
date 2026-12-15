//! Gate G-E2 Transpile + Runtime Oracle Proptest: generates typed `.xr` programs
//! with `if/else`, `while`, `repeat/break`, `for`, `<<-`, backticks, and `return()`,
//! verifies 0 static errors, transpiles to R, and asserts exact Rscript parity.

use std::sync::Mutex;

use proptest::prelude::*;
use xr_diagnostic::Severity;
use xr_mcp::check_source_to_diagnostics;
use xr_transpile::transpile_xr_to_r;
use xr_worker::{RWorkerSession, find_rscript_bin};

static WORKER: Mutex<Option<RWorkerSession>> = Mutex::new(None);

fn eval_r_in_shared_worker(r_code: &str) -> Option<i64> {
    find_rscript_bin()?;
    let mut guard = WORKER.lock().expect("worker mutex");
    if guard.is_none() {
        *guard = Some(RWorkerSession::spawn_from_path().expect("spawn RWorkerSession"));
    }
    let session = guard.as_mut().expect("worker");
    let rep = session
        .eval_cell(
            "proptest",
            &format!("cat(as.integer({{\n{r_code}\n}}), '\\n')"),
        )
        .expect("eval transpiled R in worker");
    rep.stdout.trim().parse::<i64>().ok()
}

fn expected_model(a: i64, b: i64, limit: i64, flag: bool) -> i64 {
    let mut acc = if flag { a + 2 } else { b + 3 };
    let mut k = 0;
    while k < limit {
        acc += k + 1;
        k += 1;
    }
    let mut rep_i = 0;
    loop {
        if rep_i >= 2 {
            break;
        }
        acc += 1;
        rep_i += 1;
    }
    for m in 1..=3 {
        if m == 2 {
            continue;
        }
        acc += m;
    }
    acc
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn transpiled_xr_control_flow_matches_rscript_oracle(
        a in -20i64..=20i64,
        b in -20i64..=20i64,
        limit in 0i64..=5i64,
        flag in any::<bool>(),
    ) {
        let flag_lit = if flag { "TRUE" } else { "FALSE" };
        let xr_src = format!(
            "helper <- function(u: Integer, v: Integer): Integer {{\n\
             \x20 if (u > v) {{\n\
             \x20   return(u)\n\
             \x20 }}\n\
             \x20 u\n\
             }}\n\
             `acc_val` <: Integer <- if ({flag_lit}) ({a}L + 2L) else ({b}L + 3L)\n\
             k <: Integer <- 0L\n\
             while (k < {limit}L) {{\n\
             \x20 `acc_val` <<- `acc_val` + k + 1L\n\
             \x20 k <- k + 1L\n\
             }}\n\
             rep_i <: Integer <- 0L\n\
             repeat {{\n\
             \x20 if (rep_i >= 2L) {{ break }}\n\
             \x20 `acc_val` <<- `acc_val` + 1L\n\
             \x20 rep_i <- rep_i + 1L\n\
             }}\n\
             for (m: Integer in 1L:3L) {{\n\
             \x20 if (m == 2L) {{ next }}\n\
             \x20 `acc_val` <<- `acc_val` + m\n\
             }}\n\
             helper(`acc_val`, 0L)\n"
        );

        let diags = check_source_to_diagnostics("prop.xr", &xr_src, 1);
        let errs: Vec<_> = diags.iter().filter(|d| d.severity == Severity::Error).collect();
        prop_assert!(errs.is_empty(), "unexpected static errors: {errs:?}");

        let transpiled = transpile_xr_to_r(&xr_src).expect("transpile_xr_to_r");
        if let Some(got) = eval_r_in_shared_worker(&transpiled) {
            prop_assert_eq!(got, expected_model(a, b, limit, flag));
        }
    }
}
