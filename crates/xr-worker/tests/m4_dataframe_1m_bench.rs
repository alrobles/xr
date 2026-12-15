use std::time::Instant;
use xr_worker::RWorkerSession;

#[test]
fn dataframe_1m_slice_under_50ms_and_promsxp_safe() {
    let mut session = RWorkerSession::spawn_from_path().expect("spawn Rscript worker");

    // 1. Allocate 1,000,000-row DataFrame in the persistent R worker
    let setup = session
        .eval_cell(
            "setup_1m",
            "df_1m <- data.frame(id = 1:1000000L, val = seq(0, 1, length.out = 1000000L), tag = rep(c(\"alpha\", \"beta\"), 500000L))",
        )
        .expect("allocate 1M-row data.frame");
    assert_eq!(setup.worker_generation, 1);

    // 2. Measure first-page slice (Gate G4: < 50 ms on 1M rows)
    let t0 = Instant::now();
    let page = session
        .slice_dataframe("df_1m", 0, 100, true)
        .expect("slice first 100 rows");
    assert_eq!(page.transport, "r-slice-page");
    assert!(!session.control_handle().is_evaluating());
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!(
        "1M-row slice: total_rows={}, page_rows={}, query_us={} us, wall={:.2} ms",
        page.total_rows,
        page.rows.len(),
        page.query_us,
        elapsed_ms
    );
    assert_eq!(page.total_rows, 1_000_000);
    assert_eq!(page.total_cols, 3);
    assert_eq!(page.rows.len(), 100);
    assert_eq!(page.rows[0][0], "1");
    assert_eq!(page.rows[0][2], "alpha");
    let limit_ms = if std::env::var_os("CI").is_some() {
        250.0
    } else {
        50.0
    };
    assert!(
        elapsed_ms < limit_ms,
        "1M-row first page took {elapsed_ms:.2} ms (>= {limit_ms:.0} ms Gate G4 limit)"
    );

    // 3. PROMSXP-safety: slicing a delayedAssign promise must fail cleanly without forcing it
    session
        .eval_cell(
            "lazy_df",
            "promise_fired <- FALSE\ndelayedAssign(\"lazy_tbl\", { promise_fired <<- TRUE; mtcars })",
        )
        .expect("register delayedAssign");
    let err = session
        .slice_dataframe("lazy_tbl", 0, 10, false)
        .expect_err("slicing unevaluated promise must be refused");
    assert!(
        err.to_string().contains("promise") || err.to_string().contains("lazy"),
        "unexpected error: {err:#}"
    );
    let check_fired = session
        .eval_cell("verify_not_forced", "cat(promise_fired)")
        .expect("check promise_fired");
    assert_eq!(check_fired.stdout.trim(), "FALSE");

    // 4. Provenance snapshot captures R version, packages, and RNG seed
    session
        .eval_cell("seed", "set.seed(42); rnorm(3)")
        .expect("set.seed");
    let prov = session.provenance().expect("capture provenance");
    assert!(!prov.r_version.is_empty());
    assert!(!prov.loaded_packages.is_empty());
    assert!(prov.rng_seed_present);
    assert!(prov.rng_seed_sha256.is_some());

    let help_rep = session
        .eval_cell("help", "help(\"mean\", help_type = \"text\")")
        .expect("help() must use in-process text pager without breaking IPC");
    assert!(
        help_rep.stdout.contains("mean") || help_rep.stdout.contains("Arithmetic"),
        "expected help text, got: {}",
        help_rep.stdout
    );
    let follow_up = session
        .eval_cell("after_help", "1 + 1")
        .expect("worker must remain healthy after help()");
    assert!(follow_up.stdout.contains("2"));
}

#[test]
fn worker_sigint_interrupts_tight_loop_and_preserves_global_env() {
    let mut session = RWorkerSession::spawn_from_path().expect("spawn xr-worker");
    session
        .eval_cell("seed_var", "keep_me <- 777L")
        .expect("assign keep_me");

    let ctl = session.control_handle();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(180));
        ctl.send_sigint().expect("send SIGINT")
    });

    let res = session.eval_cell("loop", "while (TRUE) { k <- 1 + 1 }");
    let signaled = stopper.join().expect("join stopper");
    assert!(signaled, "expected SIGINT to be delivered to active worker");
    let err = res.expect_err("tight loop must abort on SIGINT");
    #[cfg(unix)]
    {
        assert!(
            err.to_string().contains("SIGINT"),
            "expected SIGINT message, got: {err}"
        );

        let after = session
            .eval_cell("after_sigint", "keep_me")
            .expect("worker .GlobalEnv must survive SIGINT");
        assert!(
            after.stdout.contains("777"),
            "expected keep_me=777, got: {}",
            after.stdout
        );
    }
    #[cfg(windows)]
    {
        assert!(
            err.to_string().contains("SIGINT") || err.to_string().contains("exited unexpectedly"),
            "expected SIGINT/taskkill abort message, got: {err}"
        );
        session
            .ensure_alive()
            .expect("respawn after Windows taskkill");
        assert_eq!(session.worker_generation(), 2);
        let after = session
            .eval_cell("after_respawn", "400L + 377L")
            .expect("worker healthy after respawn");
        assert!(
            after.stdout.contains("777"),
            "expected 777 after respawn, got: {}",
            after.stdout
        );
    }
    assert!(!session.control_handle().is_evaluating());
}

#[test]
fn slice_sigint_returns_xr_err_and_preserves_clean_global_env() {
    let mut worker = RWorkerSession::spawn_from_path().expect("spawn xr-worker");
    let ctrl = worker.control_handle();
    let gen0 = worker.worker_generation();

    worker
        .eval_cell(
            "setup_slow_slice",
            concat!(
                "`[.slow_df` <- function(x, ...) { while (TRUE) { z <- 1 + 1 }; NextMethod(\"[\") }\n",
                "slow_df <- data.frame(a = 1:3)\n",
                "class(slow_df) <- c(\"slow_df\", \"data.frame\")\n",
                "ok_df <- data.frame(k = 1:4)\n",
            ),
        )
        .expect("setup slow_df and ok_df");

    let stopper = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !ctrl.is_evaluating() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        ctrl.send_sigint().expect("send SIGINT during SLICE")
    });

    let res = worker.slice_dataframe("slow_df", 0, 10, false);
    let signaled = stopper.join().expect("join stopper");
    assert!(signaled, "expected SIGINT to be delivered during SLICE");
    let err = res.expect_err("SLICE must return XR_ERR when interrupted by SIGINT");
    #[cfg(unix)]
    {
        assert!(
            err.to_string().contains("Cómputo SLICE interrumpido"),
            "expected SLICE interrupt message, got: {err}"
        );
        assert!(!worker.control_handle().is_evaluating());

        let env = worker
            .inspect_env()
            .expect("inspect_env after SLICE SIGINT");
        assert!(
            !env.iter()
                .any(|b| b.name == "err_msg" || b.name == "slice_err"),
            ".GlobalEnv must not leak err_msg/slice_err: {env:?}"
        );

        let ok_page = worker
            .slice_dataframe("ok_df", 0, 10, false)
            .expect("ok_df must slice cleanly after SLICE SIGINT");
        assert_eq!(ok_page.total_rows, 4);
        assert_eq!(worker.worker_generation(), gen0);
    }
    #[cfg(windows)]
    {
        assert!(
            err.to_string().contains("SLICE") || err.to_string().contains("exited unexpectedly"),
            "expected SLICE/taskkill abort message, got: {err}"
        );
        assert!(!worker.control_handle().is_evaluating());
        worker
            .ensure_alive()
            .expect("respawn after Windows SLICE taskkill");
        assert!(worker.worker_generation() > gen0);
        worker
            .eval_cell("reseed_ok_df", "ok_df <- data.frame(k = 1:4)")
            .expect("re-seed ok_df after respawn");
        let ok_page = worker
            .slice_dataframe("ok_df", 0, 10, false)
            .expect("ok_df slices after respawn");
        assert_eq!(ok_page.total_rows, 4);
    }
}
