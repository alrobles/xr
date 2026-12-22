use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn xr_no_args_launches_repl_and_evaluates_with_inferred_types() {
    let bin = env!("CARGO_BIN_EXE_xr");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn xr repl");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "df <- data.frame(a = 1:3, b = c(2.0, 4.0, 6.0))").unwrap();
        writeln!(stdin, "df$b").unwrap();
        writeln!(stdin, ":type df").unwrap();
        writeln!(stdin, ":q").unwrap();
    }

    let out = child.wait_with_output().expect("wait xr");
    assert!(
        out.status.success(),
        "xr repl failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("DataFrame<{ a: Numeric, b: Numeric!finite }>"),
        "{stdout}"
    );
    assert!(stdout.contains("[1] 2 4 6"), "{stdout}");
}
