//! Stateful WebAssembly mini-terminal & `xr` CLI command dispatcher (`0% libR`, virtual `memfs`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::memfs_pkg::{default_memfs_files, parse_description_meta};
use crate::terminal_xr::{cmd_xr, cmd_xr_pkg_sync, cmd_xr_repl_line, cmd_xr_run, cmd_xr_type};

#[derive(Debug, Deserialize)]
pub struct TerminalRequest {
    #[serde(default = "default_op")]
    pub op: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub content: String,
}

fn default_op() -> String {
    "exec".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemfsFileEntry {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuntimeDelegation {
    pub target: String,
    pub mode: String,
    pub entry: String,
    pub package_pure_r: Vec<MemfsFileEntry>,
    pub entry_pure_r: String,
    pub inferred_type: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TerminalResponse {
    pub ok: bool,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub clear: bool,
    pub cwd: String,
    pub files: Vec<String>,
    pub open_file: Option<String>,
    pub open_content: Option<String>,
    pub download_files: Vec<MemfsFileEntry>,
    pub delegate_runtime: Option<RuntimeDelegation>,
}

thread_local! {
    static TERM_MEMFS: RefCell<Option<BTreeMap<String, String>>> = const { RefCell::new(None) };
}

fn with_memfs<R>(f: impl FnOnce(&mut BTreeMap<String, String>) -> R) -> R {
    TERM_MEMFS.with(|cell| {
        let mut opt = cell.borrow_mut();
        let map = opt.get_or_insert_with(default_memfs_files);
        f(map)
    })
}

pub(crate) fn normalize_vpath(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches("./").trim_matches('/');
    trimmed.replace('\\', "/")
}

fn package_cwd(files: &BTreeMap<String, String>) -> String {
    let pkg = files
        .get("DESCRIPTION")
        .map(|s| parse_description_meta(s).package_name)
        .unwrap_or_else(|| "ecoxr".to_string());
    format!("/workspace/{pkg}")
}

fn file_list(files: &BTreeMap<String, String>) -> Vec<String> {
    files.keys().cloned().collect()
}

pub(crate) fn base_response(files: &BTreeMap<String, String>) -> TerminalResponse {
    TerminalResponse {
        ok: true,
        exit_code: 0,
        stdout: String::new(),
        stderr: String::new(),
        clear: false,
        cwd: package_cwd(files),
        files: file_list(files),
        open_file: None,
        open_content: None,
        download_files: Vec::new(),
        delegate_runtime: None,
    }
}

/// Evaluates a JSON [`TerminalRequest`] against the thread-local virtual `memfs`.
#[must_use]
pub fn evaluate_terminal_request(req_json: &str) -> String {
    let Ok(req) = serde_json::from_str::<TerminalRequest>(req_json) else {
        let resp = TerminalResponse {
            ok: false,
            exit_code: 2,
            stdout: String::new(),
            stderr: "Invalid JSON terminal request".to_string(),
            clear: false,
            cwd: "/workspace/ecoxr".to_string(),
            files: Vec::new(),
            open_file: None,
            open_content: None,
            download_files: Vec::new(),
            delegate_runtime: None,
        };
        return serde_json::to_string(&resp).unwrap_or_default();
    };

    let resp = with_memfs(|files| match req.op.as_str() {
        "state" => base_response(files),
        "reset" => {
            *files = default_memfs_files();
            let mut r = base_response(files);
            r.stdout = "Virtual package workspace reset to default `ecoxr`.".to_string();
            r
        }
        "read" => {
            let p = normalize_vpath(&req.path);
            let mut r = base_response(files);
            if let Some(c) = files.get(&p).cloned() {
                r.open_file = Some(p);
                r.open_content = Some(c);
            } else {
                r.ok = false;
                r.exit_code = 1;
                r.stderr = format!("No such virtual file: {p}");
            }
            r
        }
        "write" => {
            let p = normalize_vpath(&req.path);
            if p.is_empty() {
                let mut r = base_response(files);
                r.ok = false;
                r.exit_code = 1;
                r.stderr = "write: empty path".to_string();
                return r;
            }
            files.insert(p.clone(), req.content);
            let mut r = base_response(files);
            r.stdout = format!("Saved {p}");
            r
        }
        "repl" => cmd_xr_repl_line(files, &req.command),
        "pkg_pure_r" => cmd_xr_pkg_sync(files),
        _ => exec_command_line(files, &req.command),
    });

    serde_json::to_string(&resp).unwrap_or_default()
}

fn split_shell_words(input: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            } else if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            in_word = true;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                in_word = true;
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                    in_word = true;
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            _ => {
                cur.push(ch);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("Unterminated string quote in command".to_string());
    }
    if in_word {
        words.push(cur);
    }
    Ok(words)
}

fn exec_command_line(files: &mut BTreeMap<String, String>, cmd_line: &str) -> TerminalResponse {
    let trimmed = cmd_line.trim();
    if trimmed.is_empty() {
        return base_response(files);
    }
    if let Some(expr) = trimmed
        .strip_prefix(":type ")
        .or_else(|| trimmed.strip_prefix(":t "))
    {
        return cmd_xr_type(files, expr);
    }
    if let Some(expr) = trimmed
        .strip_prefix(":run ")
        .or_else(|| trimmed.strip_prefix(":r "))
    {
        return cmd_xr_run(files, "eval", &[expr]);
    }

    let words = match split_shell_words(trimmed) {
        Ok(w) => w,
        Err(e) => {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 2;
            r.stderr = e;
            return r;
        }
    };
    if words.is_empty() {
        return base_response(files);
    }

    let args: Vec<&str> = words.iter().map(String::as_str).collect();
    match args[0] {
        "help" => {
            let mut r = base_response(files);
            r.stdout = HELP_TEXT.to_string();
            r
        }
        "clear" => {
            let mut r = base_response(files);
            r.clear = true;
            r
        }
        "reset" => {
            *files = default_memfs_files();
            let mut r = base_response(files);
            r.stdout = "Workspace reset to default `ecoxr` package.".to_string();
            r
        }
        "pwd" => {
            let mut r = base_response(files);
            r.stdout = package_cwd(files);
            r
        }
        "ls" => cmd_ls(files, args.get(1).copied()),
        "tree" => cmd_tree(files, args.get(1).copied()),
        "cat" => cmd_cat(files, args.get(1).copied()),
        "head" => cmd_head(files, &args[1..]),
        "touch" => cmd_touch(files, args.get(1).copied()),
        "mkdir" => cmd_mkdir(files, args.get(1).copied()),
        "rm" => cmd_rm(files, &args[1..]),
        "cp" => cmd_cp(files, args.get(1).copied(), args.get(2).copied()),
        "mv" => cmd_mv(files, args.get(1).copied(), args.get(2).copied()),
        "write" => cmd_write(files, &args[1..]),
        "open" | "edit" => cmd_open(files, args.get(1).copied()),
        "download" => cmd_download(files, args.get(1).copied()),
        "xr" => cmd_xr(files, &args[1..]),
        other => {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 127;
            r.stderr = format!("xr-wasm: command not found: {other}. Type 'help' for commands.");
            r
        }
    }
}

fn cmd_ls(files: &BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let prefix = target.map(normalize_vpath).unwrap_or_default();
    let mut entries = BTreeSet::new();
    for k in files.keys() {
        let rel = if prefix.is_empty() {
            k.as_str()
        } else if let Some(rest) = k.strip_prefix(&format!("{prefix}/")) {
            rest
        } else if k == &prefix {
            entries.insert(k.clone());
            continue;
        } else {
            continue;
        };
        if let Some((dir, _)) = rel.split_once('/') {
            entries.insert(format!("{dir}/"));
        } else {
            entries.insert(rel.to_string());
        }
    }
    let mut r = base_response(files);
    if entries.is_empty() && !prefix.is_empty() {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("ls: cannot access '{prefix}': No such file or directory");
    } else {
        r.stdout = entries.into_iter().collect::<Vec<_>>().join("  ");
    }
    r
}

fn cmd_tree(files: &BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let prefix = target.map(normalize_vpath).unwrap_or_default();
    let matching: Vec<(&String, &String)> = files
        .iter()
        .filter(|(k, _)| prefix.is_empty() || *k == &prefix || k.starts_with(&format!("{prefix}/")))
        .collect();
    let mut r = base_response(files);
    if matching.is_empty() {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("tree: '{prefix}' not found");
        return r;
    }
    let root_lbl = if prefix.is_empty() { "." } else { &prefix };
    let mut lines = vec![root_lbl.to_string()];
    let count = matching.len();
    for (idx, (path, content)) in matching.iter().enumerate() {
        let connector = if idx + 1 == count {
            "└──"
        } else {
            "├──"
        };
        lines.push(format!("{connector} {path} ({} B)", content.len()));
    }
    lines.push(format!("\n{count} file(s) in virtual memfs"));
    r.stdout = lines.join("\n");
    r
}

fn cmd_cat(files: &BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let mut r = base_response(files);
    let Some(raw) = target else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: cat <path>".to_string();
        return r;
    };
    let p = normalize_vpath(raw);
    if let Some(c) = files.get(&p) {
        r.stdout = c.clone();
    } else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("cat: {p}: No such file");
    }
    r
}

fn cmd_head(files: &BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let mut n = 10usize;
    let mut path_arg = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "-n" && i + 1 < args.len() {
            n = args[i + 1].parse().unwrap_or(10);
            i += 2;
        } else {
            path_arg = Some(args[i]);
            i += 1;
        }
    }
    let mut r = base_response(files);
    let Some(raw) = path_arg else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: head [-n N] <path>".to_string();
        return r;
    };
    let p = normalize_vpath(raw);
    if let Some(c) = files.get(&p) {
        r.stdout = c.lines().take(n).collect::<Vec<_>>().join("\n");
    } else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("head: {p}: No such file");
    }
    r
}

fn cmd_touch(files: &mut BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let Some(raw) = target else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: touch <path>".to_string();
        return r;
    };
    let p = normalize_vpath(raw);
    files.entry(p.clone()).or_default();
    let mut r = base_response(files);
    r.stdout = format!("touched {p}");
    r
}

fn cmd_mkdir(files: &mut BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let Some(raw) = target else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: mkdir <dir>".to_string();
        return r;
    };
    let p = normalize_vpath(raw);
    files.entry(format!("{p}/.keep")).or_default();
    let mut r = base_response(files);
    r.stdout = format!("created {p}/");
    r
}

fn cmd_rm(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let recursive = args.iter().any(|a| *a == "-r" || *a == "-rf");
    let target = args.iter().find(|a| !a.starts_with('-')).copied();
    let Some(raw) = target else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: rm [-r] <path>".to_string();
        return r;
    };
    let p = normalize_vpath(raw);
    let mut removed = 0usize;
    if files.remove(&p).is_some() {
        removed += 1;
    }
    if recursive {
        let prefix = format!("{p}/");
        let keys: Vec<String> = files
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        for k in keys {
            files.remove(&k);
            removed += 1;
        }
    }
    let mut r = base_response(files);
    if removed == 0 {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("rm: cannot remove '{p}': No such file");
    } else {
        r.stdout = format!("removed {removed} entry(s)");
    }
    r
}

fn cmd_cp(
    files: &mut BTreeMap<String, String>,
    src: Option<&str>,
    dst: Option<&str>,
) -> TerminalResponse {
    let (Some(s), Some(d)) = (src, dst) else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: cp <src> <dst>".to_string();
        return r;
    };
    let sp = normalize_vpath(s);
    let dp = normalize_vpath(d);
    if let Some(c) = files.get(&sp).cloned() {
        files.insert(dp.clone(), c);
        let mut r = base_response(files);
        r.stdout = format!("{sp} -> {dp}");
        r
    } else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("cp: {sp}: No such file");
        r
    }
}

fn cmd_mv(
    files: &mut BTreeMap<String, String>,
    src: Option<&str>,
    dst: Option<&str>,
) -> TerminalResponse {
    let (Some(s), Some(d)) = (src, dst) else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: mv <src> <dst>".to_string();
        return r;
    };
    let sp = normalize_vpath(s);
    let dp = normalize_vpath(d);
    if let Some(c) = files.remove(&sp) {
        files.insert(dp.clone(), c);
        let mut r = base_response(files);
        r.stdout = format!("{sp} -> {dp}");
        r
    } else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("mv: {sp}: No such file");
        r
    }
}

fn cmd_write(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    if args.len() < 2 {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: write <path> <content>".to_string();
        return r;
    }
    let p = normalize_vpath(args[0]);
    let body = args[1..].join(" ").replace("\\n", "\n");
    files.insert(p.clone(), body);
    let mut r = base_response(files);
    r.stdout = format!("wrote {p}");
    r
}

fn cmd_open(files: &BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let mut r = base_response(files);
    let Some(raw) = target else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: open <path>".to_string();
        return r;
    };
    let p = normalize_vpath(raw);
    if let Some(c) = files.get(&p).cloned() {
        r.open_file = Some(p.clone());
        r.open_content = Some(c);
        r.stdout = format!("Opened {p} in editor.");
    } else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("open: {p}: No such file");
    }
    r
}

fn cmd_download(files: &BTreeMap<String, String>, target: Option<&str>) -> TerminalResponse {
    let prefix = target.map(normalize_vpath).unwrap_or_default();
    let entries: Vec<MemfsFileEntry> = files
        .iter()
        .filter(|(k, _)| prefix.is_empty() || *k == &prefix || k.starts_with(&format!("{prefix}/")))
        .map(|(k, v)| MemfsFileEntry {
            path: k.clone(),
            content: v.clone(),
        })
        .collect();
    let mut r = base_response(files);
    if entries.is_empty() {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("download: '{prefix}' matched 0 files");
    } else {
        r.stdout = format!("Prepared {} file(s) for browser download.", entries.len());
        r.download_files = entries;
    }
    r
}

const HELP_TEXT: &str = "\
Virtual memfs shell + Extended R (`xr`) WASM CLI (0% libR):
  xr check [path] [--fix] [--explain] [--format agent-json]
  xr build --cran [.] [--out dist]     Emit CRAN package + Rust/C @native + .d.xr stubs
  xr build --pure-r [.] [--out dist_r] Emit zero-dependency Pure-R package
  xr doc rd [.] [--out man]            Generate CRAN man/*.Rd from #' + contracts
  xr transpile [--pure-r|--cran] <file> [--out <dst>]
  xr type <expr>  (or :t <expr>)       Infer static type + Pure-R lowering
  xr explain <XRxxxx>                  Show deterministic error explanation
  xr fmt [path] [--check]              Format .xr/.R sources
  xr stub [.] [--out <file>]           Emit .d.xr package stub
  xr run [file]                        Verify + execute file in isolated WebR Worker
  xr eval <expr>  (or :r <expr>)       Static check + execute R/xr expr in WebR Worker
  xr repl                              Enter interactive xr(R)> REPL (:q to exit)
  ls, tree, cat <f>, head <f>, open <f>, write <f> <txt>, rm <f>, download [p], reset, clear";
