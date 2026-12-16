//! Per-user loopback `xr run --daemon` warm `RWorkerSession` daemon (`0% libR`).

use std::collections::hash_map::RandomState;
use std::env;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xr_worker::RWorkerSession;

const IDLE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStateFile {
    pub pid: u32,
    pub addr: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DaemonRequest {
    token: String,
    kind: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    r_lib_dir: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    r_code: String,
    #[serde(default)]
    want_plot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DaemonResponse {
    ok: bool,
    pid: u32,
    stdout: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    plot_svg: String,
}

#[must_use]
pub fn default_daemon_state_file() -> PathBuf {
    if let Ok(override_dir) = env::var("XR_DAEMON_DIR")
        && !override_dir.trim().is_empty()
    {
        return PathBuf::from(override_dir).join("daemon_v1.json");
    }
    #[cfg(unix)]
    {
        if let Ok(rt) = env::var("XDG_RUNTIME_DIR")
            && !rt.trim().is_empty()
        {
            return PathBuf::from(rt).join("xr-daemon").join("daemon_v1.json");
        }
        let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home)
            .join(".xr")
            .join("daemon")
            .join("daemon_v1.json")
    }
    #[cfg(windows)]
    {
        let base = env::var("LOCALAPPDATA")
            .or_else(|_| env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base)
            .join("xr")
            .join("daemon")
            .join("daemon_v1.json")
    }
}

fn generate_token_hex() -> String {
    let mut hasher = Sha256::new();
    hasher.update(std::process::id().to_le_bytes());
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    hasher.update(now_ns.to_le_bytes());
    for _ in 0..4 {
        let mut h = RandomState::new().build_hasher();
        h.write_u8(0xA5);
        hasher.update(h.finish().to_le_bytes());
    }
    hex::encode(hasher.finalize())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn write_state_file(path: &Path, state: &DaemonStateFile) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(state)?;
    fs::write(&tmp, json.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_state_file(path: &Path) -> Option<DaemonStateFile> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn escape_r_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn send_request(addr: &str, req: &DaemonRequest) -> anyhow::Result<DaemonResponse> {
    let parsed: SocketAddr = addr.parse().context("invalid daemon addr")?;
    let mut stream = TcpStream::connect_timeout(&parsed, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let line = serde_json::to_string(req)?;
    writeln!(stream, "{line}")?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    reader.read_line(&mut resp_line)?;
    let resp: DaemonResponse =
        serde_json::from_str(resp_line.trim()).context("invalid daemon response JSON")?;
    Ok(resp)
}

#[cfg(windows)]
fn clear_std_handle_inheritance() {
    unsafe extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> *mut core::ffi::c_void;
        fn SetHandleInformation(
            h_object: *mut core::ffi::c_void,
            dw_mask: u32,
            dw_flags: u32,
        ) -> i32;
    }
    const STD_HANDLES: [u32; 3] = [0xFFFF_FFF6, 0xFFFF_FFF5, 0xFFFF_FFF4];
    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
    for id in STD_HANDLES {
        unsafe {
            let h = GetStdHandle(id);
            if !h.is_null() && h.addr() != usize::MAX {
                let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

fn ensure_daemon_running(state_path: &Path) -> anyhow::Result<DaemonStateFile> {
    if let Some(st) = read_state_file(state_path)
        && send_request(
            &st.addr,
            &DaemonRequest {
                token: st.token.clone(),
                kind: "status".to_string(),
                cwd: String::new(),
                r_lib_dir: None,
                args: Vec::new(),
                r_code: String::new(),
                want_plot: false,
            },
        )
        .is_ok()
    {
        return Ok(st);
    }

    let exe = env::current_exe().context("failed to resolve current xr binary")?;
    let mut cmd = Command::new(exe);
    cmd.arg("daemon-serve")
        .arg("--state-file")
        .arg(state_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        clear_std_handle_inheritance();
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let _child = cmd.spawn().context("failed to spawn xr daemon-serve")?;

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Some(st) = read_state_file(state_path)
            && send_request(
                &st.addr,
                &DaemonRequest {
                    token: st.token.clone(),
                    kind: "status".to_string(),
                    cwd: String::new(),
                    r_lib_dir: None,
                    args: Vec::new(),
                    r_code: String::new(),
                    want_plot: false,
                },
            )
            .is_ok()
        {
            return Ok(st);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    bail!(
        "timed out waiting for xr daemon-serve at {}",
        state_path.display()
    );
}

pub fn run_via_daemon(
    cwd: &Path,
    r_lib_dir: Option<&Path>,
    args: &[String],
    r_code: &str,
    plot_out: Option<&Path>,
) -> anyhow::Result<ExitCode> {
    let state_path = default_daemon_state_file();
    let st = ensure_daemon_running(&state_path)?;
    let resp = send_request(
        &st.addr,
        &DaemonRequest {
            token: st.token,
            kind: "eval".to_string(),
            cwd: cwd.to_string_lossy().into_owned(),
            r_lib_dir: r_lib_dir.map(|p| p.to_string_lossy().into_owned()),
            args: args.to_vec(),
            r_code: r_code.to_string(),
            want_plot: plot_out.is_some(),
        },
    )?;

    if !resp.stdout.is_empty() {
        println!("{}", resp.stdout);
    }
    if let Some(out_path) = plot_out
        && !resp.plot_svg.trim().is_empty()
    {
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(out_path, resp.plot_svg.as_bytes())?;
    }
    if let Some(err) = resp.error {
        eprintln!("{err}");
    }
    Ok(if resp.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

pub fn cmd_daemon_status() -> anyhow::Result<ExitCode> {
    let state_path = default_daemon_state_file();
    let Some(st) = read_state_file(&state_path) else {
        println!("xr daemon: stopped");
        return Ok(ExitCode::SUCCESS);
    };
    match send_request(
        &st.addr,
        &DaemonRequest {
            token: st.token,
            kind: "status".to_string(),
            cwd: String::new(),
            r_lib_dir: None,
            args: Vec::new(),
            r_code: String::new(),
            want_plot: false,
        },
    ) {
        Ok(resp) if resp.ok => {
            println!("xr daemon: running (pid={}, addr={})", resp.pid, st.addr);
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            println!("xr daemon: stale state file at {}", state_path.display());
            Ok(ExitCode::from(1))
        }
    }
}

pub fn cmd_daemon_stop() -> anyhow::Result<ExitCode> {
    let state_path = default_daemon_state_file();
    let Some(st) = read_state_file(&state_path) else {
        println!("xr daemon: not running");
        return Ok(ExitCode::SUCCESS);
    };
    let _ = send_request(
        &st.addr,
        &DaemonRequest {
            token: st.token,
            kind: "stop".to_string(),
            cwd: String::new(),
            r_lib_dir: None,
            args: Vec::new(),
            r_code: String::new(),
            want_plot: false,
        },
    );
    let _ = fs::remove_file(&state_path);
    println!("xr daemon: stopped");
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_daemon_serve(state_file: &Path) -> anyhow::Result<ExitCode> {
    #[cfg(windows)]
    clear_std_handle_inheritance();
    let mut session = RWorkerSession::spawn_from_path()?;
    let _ = session.eval_cell("daemon_init", "options(xr.base_libpaths = .libPaths())");

    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?.to_string();
    let token = generate_token_hex();
    let pid = std::process::id();

    write_state_file(
        state_file,
        &DaemonStateFile {
            pid,
            addr,
            token: token.clone(),
        },
    )?;

    let mut last_activity = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _peer)) => {
                last_activity = Instant::now();
                let _ = stream.set_nonblocking(false);
                let should_stop = handle_client(stream, &token, pid, &mut session);
                if should_stop {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if last_activity.elapsed() >= IDLE_TIMEOUT {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => break,
        }
    }

    let _ = fs::remove_file(state_file);
    Ok(ExitCode::SUCCESS)
}

fn handle_client(
    mut stream: TcpStream,
    expected_token: &str,
    pid: u32,
    session: &mut RWorkerSession,
) -> bool {
    let mut reader = BufReader::new(stream.try_clone().expect("clone tcp stream"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        return false;
    }
    let Ok(req) = serde_json::from_str::<DaemonRequest>(line.trim()) else {
        return false;
    };
    if !constant_time_eq(&req.token, expected_token) {
        let resp = DaemonResponse {
            ok: false,
            pid,
            stdout: String::new(),
            error: Some("FORBIDDEN: invalid daemon token".to_string()),
            plot_svg: String::new(),
        };
        if let Ok(j) = serde_json::to_string(&resp) {
            let _ = writeln!(stream, "{j}");
        }
        return false;
    }

    match req.kind.as_str() {
        "status" => {
            let resp = DaemonResponse {
                ok: true,
                pid,
                stdout: String::new(),
                error: None,
                plot_svg: String::new(),
            };
            if let Ok(j) = serde_json::to_string(&resp) {
                let _ = writeln!(stream, "{j}");
            }
            false
        }
        "stop" => {
            let resp = DaemonResponse {
                ok: true,
                pid,
                stdout: String::new(),
                error: None,
                plot_svg: String::new(),
            };
            if let Ok(j) = serde_json::to_string(&resp) {
                let _ = writeln!(stream, "{j}");
            }
            true
        }
        _ => {
            let mut preamble = String::from(
                "rm(list = ls(envir = .GlobalEnv, all.names = TRUE), envir = .GlobalEnv)\n",
            );
            if !req.cwd.trim().is_empty() {
                preamble.push_str(&format!("setwd(\"{}\")\n", escape_r_string(&req.cwd)));
            }
            if let Some(lib) = req.r_lib_dir.as_deref() {
                preamble.push_str(&format!(
                    ".libPaths(c(\"{}\", getOption(\"xr.base_libpaths\", .libPaths())))\n",
                    escape_r_string(lib)
                ));
            } else {
                preamble.push_str(".libPaths(getOption(\"xr.base_libpaths\", .libPaths()))\n");
            }
            let r_args: Vec<String> = req
                .args
                .iter()
                .map(|a| format!("\"{}\"", escape_r_string(a)))
                .collect();
            preamble.push_str(&format!(".xr_script_args <- c({})\n", r_args.join(", ")));

            let combined = format!("{preamble}{}", req.r_code);
            let resp = match session.eval_cell("daemon_run", &combined) {
                Ok(rep) => DaemonResponse {
                    ok: true,
                    pid,
                    stdout: rep.stdout,
                    error: if rep.stderr.is_empty() {
                        None
                    } else {
                        Some(rep.stderr)
                    },
                    plot_svg: if req.want_plot {
                        rep.plots_svg.into_iter().next().unwrap_or_default()
                    } else {
                        String::new()
                    },
                },
                Err(e) => DaemonResponse {
                    ok: false,
                    pid,
                    stdout: String::new(),
                    error: Some(format!("{e:#}")),
                    plot_svg: String::new(),
                },
            };
            if let Ok(j) = serde_json::to_string(&resp) {
                let _ = writeln!(stream, "{j}");
            }
            false
        }
    }
}
