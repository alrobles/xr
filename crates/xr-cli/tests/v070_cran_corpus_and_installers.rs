use std::fs;
use std::path::Path;
use std::process::Command;

use xr_diagnostic::Severity;
use xr_mcp::pkg_check::check_package_dir;
use xr_pkg::generate_package_d_xr_stub;
use xr_transpile::transpile_xr_to_pure_r;

fn create_sample_pkg(root: &Path, name: &str, imports: &[&str], r_files: &[(&str, &str)]) {
    fs::create_dir_all(root.join("R")).expect("mkdir R");
    let imp_line = if imports.is_empty() {
        String::new()
    } else {
        format!("Imports: {}\n", imports.join(", "))
    };
    fs::write(
        root.join("DESCRIPTION"),
        format!(
            "Package: {name}\nType: Package\nTitle: Corpus Package {name}\nVersion: 0.1.0\nAuthor: Corpus Author\nMaintainer: Corpus Author <corpus@example.org>\nDescription: Realistic CRAN corpus package.\nLicense: MIT\nEncoding: UTF-8\n{imp_line}"
        ),
    )
    .expect("write DESCRIPTION");

    let mut ns_lines = vec!["exportPattern(\"^[[:alpha:]]+\")".to_string()];
    for imp in imports {
        ns_lines.push(format!("import({imp})"));
    }
    fs::write(root.join("NAMESPACE"), format!("{}\n", ns_lines.join("\n"))).expect("write NS");
    for (fname, content) in r_files {
        fs::write(root.join("R").join(fname), content).expect("write R file");
    }
}

#[test]
fn pure_r_erasure_and_stub_roundtrip_preserve_s3_and_list_records() {
    let src = "fit_fn <- function(x: List<{ par: Numeric!finite }>): S3<\"my_fit\", { par: Numeric!finite }> {\n  structure(list(par = x$par), class = \"my_fit\")\n}\n";
    let pure = transpile_xr_to_pure_r(src).expect("pure-r");
    assert!(!pure.contains("List<"));
    assert!(!pure.contains("S3<"));
    assert!(!pure.contains("Numeric!finite"));

    let tmp = tempfile::tempdir().expect("tempdir");
    let dep = tmp.path().join("pkg");
    create_sample_pkg(&dep, "recpkg", &[], &[("fit.xr", src)]);
    let rep = generate_package_d_xr_stub(&dep).expect("generate stub");
    assert!(rep.stub_content.contains("List<{ par: Numeric!finite }>"));
    assert!(
        rep.stub_content
            .contains("S3<\"my_fit\", { par: Numeric!finite }>")
    );
}

#[test]
fn sixteen_package_cran_corpus_checks_with_zero_panics_and_zero_false_positives() {
    type CorpusPkg<'a> = (&'a str, Vec<&'a str>, Vec<(&'a str, &'a str)>);
    let tmp = tempfile::tempdir().expect("tempdir");
    let corpus: Vec<CorpusPkg<'_>> = vec![
        (
            "statsglm",
            vec!["stats"],
            vec![(
                "model.R",
                "fit_pois <- function(df) {\n  m <- glm(mpg ~ wt, data = df, family = poisson())\n  list(aic = AIC(m), coef = coef(m))\n}\n",
            )],
        ),
        (
            "optimmle",
            vec!["stats"],
            vec![(
                "mle.R",
                "run_mle <- function(p0) {\n  res <- optim(p0, function(p) sum(p * p), method = \"BFGS\")\n  list(par = res$par, val = res$value, ok = res$convergence == 0L)\n}\n",
            )],
        ),
        (
            "sparsemat",
            vec!["Matrix"],
            vec![(
                "mat.R",
                "build_prec <- function(i, j, x, n) {\n  M <- sparseMatrix(i = i, j = j, x = x, dims = c(n, n))\n  list(nnz = nnzero(M), nrm = norm(M))\n}\n",
            )],
        ),
        (
            "terrasdm",
            vec!["terra"],
            vec![(
                "sdm.R",
                "crop_env <- function(path, pts) {\n  r <- rast(path)\n  extract(r, pts)\n}\n",
            )],
        ),
        (
            "sfjoin",
            vec!["sf"],
            vec![(
                "spatial.R",
                "reproject_join <- function(a, b, crs) {\n  a2 <- st_transform(a, crs)\n  st_join(a2, b)\n}\n",
            )],
        ),
        (
            "dtfast",
            vec!["data.table"],
            vec![(
                "etl.R",
                "load_dt <- function(path) {\n  dt <- fread(path)\n  setkey(dt, \"id\")\n  uniqueN(dt)\n}\n",
            )],
        ),
        (
            "dplyrpipe",
            vec!["dplyr"],
            vec![(
                "pipe.R",
                "utils::globalVariables(c(\"mpg\", \"wt\"))\nsummarize_cars <- function() {\n  mtcars |> filter(mpg > 20) |> select(mpg, wt)\n}\n",
            )],
        ),
        (
            "s3custom",
            vec![],
            vec![(
                "s3.R",
                "new_fit <- function(est) structure(list(est = est), class = \"custom_fit\")\nprint.custom_fit <- function(x, ...) {\n  cat(\"fit:\", x$est, \"\\n\")\n  invisible(x)\n}\n",
            )],
        ),
        (
            "ggplotviz",
            vec!["ggplot2"],
            vec![(
                "plot.R",
                "make_plot <- function(df) {\n  ggplot(df) + geom_point()\n}\n",
            )],
        ),
        (
            "survcox",
            vec!["survival", "stats"],
            vec![(
                "surv.R",
                "fit_surv <- function(f, df) {\n  coxph(f, data = df)\n}\n",
            )],
        ),
        (
            "jsonclient",
            vec!["jsonlite", "httr2"],
            vec![(
                "api.R",
                "decode_payload <- function(txt) {\n  fromJSON(txt)\n}\n",
            )],
        ),
        (
            "optlist",
            vec![],
            vec![(
                "opts.R",
                "default_ctrl <- function(maxit = 100L, tol = 1e-6) {\n  list(maxit = maxit, tol = tol)\n}\nuse_ctrl <- function(ctrl = default_ctrl()) {\n  ctrl$maxit\n}\n",
            )],
        ),
        (
            "nseglobals",
            vec![],
            vec![(
                "globals.R",
                "utils::globalVariables(c(\"species\", \"mass\"))\nselect_cols <- function() c(species, mass)\n",
            )],
        ),
        (
            "nlmemixed",
            vec!["nlme", "stats"],
            vec![(
                "mixed.R",
                "fit_lme <- function(f, df) {\n  lme(f, data = df)\n}\n",
            )],
        ),
        (
            "numquad",
            vec!["stats"],
            vec![(
                "quad.R",
                "area_norm <- function(lo, hi) {\n  res <- integrate(dnorm, lower = lo, upper = hi)\n  res$value\n}\n",
            )],
        ),
        (
            "bootres",
            vec!["boot", "stats"],
            vec![(
                "boot.R",
                "run_boot <- function(x, R = 100L) {\n  boot(x, function(d, i) mean(d[i]), R = R)\n}\n",
            )],
        ),
    ];

    assert!(corpus.len() >= 15);
    for (name, imports, files) in corpus {
        let dir = tmp.path().join(name);
        create_sample_pkg(&dir, name, &imports, &files);
        let rep = check_package_dir(&dir).expect(name);
        let errs: Vec<_> = rep
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(
            errs.is_empty(),
            "CRAN corpus package '{name}' had false-positive errors: {errs:?}"
        );
    }
}

#[test]
fn offline_install_sh_verifies_sha256_and_rejects_tampering() {
    if cfg!(windows) {
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let arch_dir = tmp.path().join("archives");
    let install_dir = tmp.path().join("bin");
    let data_dir = tmp.path().join("share");
    fs::create_dir_all(&arch_dir).expect("mkdir arch");

    let target = if cfg!(target_os = "macos") {
        "aarch64-apple-darwin"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    let ver = env!("CARGO_PKG_VERSION");
    let pkg_dir_name = format!("xr-v{ver}-{target}");
    let stage = tmp.path().join("stage").join(&pkg_dir_name);
    fs::create_dir_all(stage.join("bin")).expect("mkdir bin");
    fs::create_dir_all(stage.join("stubs/tier0")).expect("mkdir tier0");
    fs::create_dir_all(stage.join("stubs/tier1")).expect("mkdir tier1");
    fs::write(stage.join("bin/xr"), "#!/bin/sh\necho \"xr 0.7.0\"\n").expect("write mock xr");
    fs::write(stage.join("bin/xr-worker"), "#!/bin/sh\nexit 0\n").expect("write mock worker");
    fs::write(stage.join("stubs/tier0/core.d.xr"), "# core\n").expect("write core");
    fs::write(stage.join("stubs/tier1/stats.d.xr"), "# stats\n").expect("write stats");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(stage.join("bin/xr"), fs::Permissions::from_mode(0o755))
            .expect("chmod");
        fs::set_permissions(
            stage.join("bin/xr-worker"),
            fs::Permissions::from_mode(0o755),
        )
        .expect("chmod");
    }

    let tar_name = format!("{pkg_dir_name}.tar.gz");
    let tar_status = Command::new("tar")
        .arg("-C")
        .arg(tmp.path().join("stage"))
        .arg("-czf")
        .arg(arch_dir.join(&tar_name))
        .arg(&pkg_dir_name)
        .status()
        .expect("tar");
    assert!(tar_status.success());

    let sums_out = Command::new("sha256sum")
        .current_dir(&arch_dir)
        .arg(&tar_name)
        .output()
        .expect("sha256sum");
    assert!(sums_out.status.success());
    fs::write(
        arch_dir.join(format!("SHA256SUMS-{target}.txt")),
        &sums_out.stdout,
    )
    .expect("write sums");

    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/install.sh")
        .canonicalize()
        .expect("install.sh");

    let ok = Command::new("sh")
        .arg(&script)
        .env("XR_VERSION", format!("v{ver}"))
        .env("XR_ARCHIVE_DIR", &arch_dir)
        .env("XR_INSTALL_DIR", &install_dir)
        .env("XR_DATA_DIR", &data_dir)
        .output()
        .expect("run install.sh");
    assert!(
        ok.status.success(),
        "install.sh failed: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert!(install_dir.join("xr").is_file());
    assert!(data_dir.join("stubs/tier1/stats.d.xr").is_file());

    // Tamper checksum and assert fail-closed
    fs::write(
        arch_dir.join(format!("SHA256SUMS-{target}.txt")),
        format!("0000000000000000000000000000000000000000000000000000000000000000  {tar_name}\n"),
    )
    .expect("tamper sums");
    let fail = Command::new("sh")
        .arg(&script)
        .env("XR_VERSION", format!("v{ver}"))
        .env("XR_ARCHIVE_DIR", &arch_dir)
        .env("XR_INSTALL_DIR", &install_dir)
        .env("XR_DATA_DIR", &data_dir)
        .output()
        .expect("run tampered install.sh");
    assert!(!fail.status.success(), "tampered SHA-256 must fail closed");
}
