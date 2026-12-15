//! M3 Gate G3 torture test: 100 consecutive `inspect_env()` calls over `delayedAssign`
//! and `makeActiveBinding` with 0 forced side effects, plus `.xr` evaluation & `worker_generation`.

use xr_worker::{RWorkerSession, find_rscript_bin};

#[test]
fn persistent_worker_promsxp_torture_and_generation_restart() {
    if find_rscript_bin().is_none() {
        return;
    }

    let mut worker = RWorkerSession::spawn_from_path().expect("spawn RWorkerSession");
    assert_eq!(worker.worker_generation(), 1);

    // Typed .xr cell transpiles and evaluates cleanly
    let rep = worker
        .eval_cell("c1", "x <: Numeric!na <- 21 * 2\ncat(x, '\\n')\n")
        .expect("eval typed .xr cell");
    assert_eq!(rep.worker_generation, 1);
    assert!(rep.stdout.contains("42"));

    // Register delayedAssign & activeBinding side-effect bombs
    worker
        .eval_cell(
            "bombs",
            concat!(
                "side_effect_count <- 0L\n",
                "delayedAssign(\"lazy_bomb\", { side_effect_count <<- side_effect_count + 1L; 99L })\n",
                "makeActiveBinding(\"act_bomb\", function() { side_effect_count <<- side_effect_count + 1L; 77L }, .GlobalEnv)\n",
            ),
        )
        .expect("register bombs");

    // Gate G3: 100 consecutive inspect_env() calls must NEVER force delayedAssign or activeBinding
    for _ in 0..100 {
        let bindings = worker.inspect_env().expect("inspect_env");
        let lazy = bindings
            .iter()
            .find(|b| b.name == "lazy_bomb")
            .expect("lazy_bomb");
        assert!(!lazy.forced);
        let act = bindings
            .iter()
            .find(|b| b.name == "act_bomb")
            .expect("act_bomb");
        assert_eq!(act.kind, "active_binding");
        assert!(!act.forced);
    }

    let check_count = worker
        .eval_cell(
            "check",
            "cat(\"COUNT=\", side_effect_count, \"\\n\", sep=\"\")\n",
        )
        .expect("check side_effect_count");
    assert!(
        check_count.stdout.contains("COUNT=0"),
        "expected COUNT=0, got: {}",
        check_count.stdout
    );

    // Restart increments worker_generation and clears .GlobalEnv
    let gen2 = worker.restart().expect("restart worker");
    assert_eq!(gen2, 2);
    assert_eq!(worker.worker_generation(), 2);
    assert!(worker.inspect_env().unwrap().is_empty());

    // Rebinding an eager variable to delayedAssign must NOT force it on inspect_env()
    worker
        .eval_cell(
            "eager_then_lazy",
            "rebound <- 42\ndelayedAssign(\"rebound\", stop(\"BOOM\"))\n",
        )
        .expect("rebind eager to lazy");
    let b2 = worker.inspect_env().expect("inspect after rebind");
    let reb = b2.iter().find(|b| b.name == "rebound").expect("rebound");
    assert!(!reb.forced);

    // Verbose >100 KiB stderr output must drain on background thread without pipe deadlock
    let noisy = worker
        .eval_cell(
            "noisy_stderr",
            "message(strrep(\"W\", 110000))\ncat(\"NOISE_DONE\\n\")\n",
        )
        .expect("eval >100 KiB stderr without deadlock");
    assert!(noisy.stdout.contains("NOISE_DONE"));

    // withVisible auto-printing + headless SVG plot capture (no blank SVG on non-plot expressions)
    let vis = worker
        .eval_cell("vis", "21 + 21\n")
        .expect("auto-print 21+21");
    assert!(
        vis.stdout.contains("42"),
        "expected auto-printed 42, got: {}",
        vis.stdout
    );
    assert!(
        vis.plots_svg.is_empty(),
        "non-plot expression must not emit SVG"
    );

    let cap = worker
        .eval_cell(
            "cap_svg",
            "cat(tryCatch({ f <- tempfile(fileext = \".svg\"); grDevices::svg(f); graphics::plot(1:5); grDevices::dev.off(); file.exists(f) }, error = function(e) FALSE))\n",
        )
        .expect("check runtime svg device");
    let plt = worker
        .eval_cell("plt", "plot(1:5, (1:5)^2, main = \"Test SVG\")\n")
        .expect("plot svg");
    if cap.stdout.contains("TRUE") {
        assert_eq!(plt.plots_svg.len(), 1);
        assert!(plt.plots_svg[0].contains("<svg"));
    }
}
