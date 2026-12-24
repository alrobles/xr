//! Trilingual (`EN`/`ES`/`PT`) client-side WebAssembly `xr` Mini-Terminal UI (`0% libR`).

use crate::i18n::Locale;

struct TermLabels {
    title: &'static str,
    subtitle: &'static str,
    files_lbl: &'static str,
    reset_btn: &'static str,
    dl_btn: &'static str,
    placeholder: &'static str,
    welcome: &'static str,
}

fn term_labels(locale: Locale) -> TermLabels {
    match locale {
        Locale::En => TermLabels {
            title: "xr WASM Mini-Terminal (memfs)",
            subtitle: "Virtual `ecoxr` package in browser memory · `0% libR` · Tab autocomplete · ↑/↓ history",
            files_lbl: "memfs:",
            reset_btn: "Reset memfs",
            dl_btn: "Download",
            placeholder: "Type an xr or shell command (e.g. xr check ., xr build --cran ., tree, help)...",
            welcome: "xr-wasm memfs ready (/workspace/ecoxr). Click a file pill to edit it above, or run `xr check .`, `xr build --cran .`, `xr doc rd .`, `xr type ...`.",
        },
        Locale::Es => TermLabels {
            title: "Mini-Terminal WASM de xr (memfs)",
            subtitle: "Paquete virtual `ecoxr` en memoria · `0% libR` · Autocompletado Tab · Historial ↑/↓",
            files_lbl: "memfs:",
            reset_btn: "Reiniciar memfs",
            dl_btn: "Descargar",
            placeholder: "Escribe un comando xr o shell (ej. xr check ., xr build --cran ., tree, help)...",
            welcome: "memfs xr-wasm listo (/workspace/ecoxr). Haz clic en un archivo para editarlo arriba o ejecuta `xr check .`, `xr build --cran .`, `xr doc rd .`, `xr type ...`.",
        },
        Locale::Pt => TermLabels {
            title: "Mini-Terminal WASM do xr (memfs)",
            subtitle: "Pacote virtual `ecoxr` na memória · `0% libR` · Autocompletar Tab · Histórico ↑/↓",
            files_lbl: "memfs:",
            reset_btn: "Resetar memfs",
            dl_btn: "Baixar",
            placeholder: "Digite um comando xr ou shell (ex. xr check ., xr build --cran ., tree, help)...",
            welcome: "memfs xr-wasm pronto (/workspace/ecoxr). Clique em um arquivo para editar acima ou execute `xr check .`, `xr build --cran .`, `xr doc rd .`, `xr type ...`.",
        },
    }
}

/// Renders the dark interactive WASM Mini-Terminal panel embedded inside the Playground.
#[must_use]
pub fn render_mini_terminal_html(locale: Locale, compact_hero: bool) -> String {
    let l = term_labels(locale);
    let shell_cls = if compact_hero {
        "xr-term-shell xr-term-compact"
    } else {
        "xr-term-shell"
    };
    format!(
        r##"<div id="xr-term-shell" class="{shell_cls}" data-welcome="{welcome}">
  <div class="xr-term-head">
    <div class="xr-term-title-wrap">
      <span class="xr-term-dots" aria-hidden="true"><i></i><i></i><i></i></span>
      <strong>{title}</strong>
      <span class="xr-term-sub">{subtitle}</span>
    </div>
    <div class="xr-term-actions">
      <span id="xr-term-latency" class="xr-term-badge">0% libR · ready</span>
      <span id="xr-webr-status" class="xr-webr-badge xr-webr-idle">WebR Worker: idle (lazy)</span>
      <button type="button" id="xr-webr-restart" class="xr-term-btn" hidden>↻ R Worker</button>
      <button type="button" id="xr-term-reset" class="xr-term-btn">{reset_btn}</button>
      <button type="button" id="xr-term-dl" class="xr-term-btn">⬇ {dl_btn}</button>
    </div>
  </div>
  <div class="xr-term-files-bar">
    <span class="xr-term-files-lbl">{files_lbl}</span>
    <div id="xr-term-files" class="xr-term-files"></div>
  </div>
  <div class="xr-term-chips">
    <button type="button" class="xr-term-chip" data-cmd="xr check .">$ xr check .</button>
    <button type="button" class="xr-term-chip" data-cmd="xr eval &quot;ricker_step(c(12, 45), 0.35, 100)&quot;">$ xr eval ricker_step</button>
    <button type="button" class="xr-term-chip" data-cmd="xr eval &quot;fit_niche_par(c(0, 0))$par&quot;">$ xr eval optim</button>
    <button type="button" class="xr-term-chip" data-cmd="xr eval &quot;plot(ricker_step(seq(5, 120, 5), 0.8, 80), type='b', col='#0f62fe', main='Ricker Niche')&quot;">$ xr plot</button>
    <button type="button" class="xr-term-chip" data-cmd="xr build --cran . --out dist">$ xr build --cran</button>
    <button type="button" class="xr-term-chip" data-cmd="xr doc rd .">$ xr doc rd .</button>
    <button type="button" class="xr-term-chip" data-cmd="xr repl">$ xr repl</button>
  </div>
  <div id="xr-term-screen" class="xr-term-screen" role="log" aria-live="polite"></div>
  <form id="xr-term-form" class="xr-term-prompt">
    <span id="xr-term-cwd" class="xr-term-cwd">ecoxr$</span>
    <input id="xr-term-input" type="text" spellcheck="false" autocomplete="off" placeholder="{placeholder}">
  </form>
</div>"##,
        title = l.title,
        subtitle = l.subtitle,
        files_lbl = l.files_lbl,
        reset_btn = l.reset_btn,
        dl_btn = l.dl_btn,
        placeholder = l.placeholder,
        welcome = l.welcome,
    )
}

pub const TERMINAL_CSS: &str = r##"
.xr-pg-active-file { margin-left: auto; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.76rem; color: var(--muted); }
.xr-term-shell { margin-top: 0.9rem; border: 1px solid #1e293b; border-radius: 10px; background: #0b1020; color: #e2e8f0; overflow: hidden; font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
.xr-term-head { display: flex; justify-content: space-between; align-items: center; gap: 0.6rem; flex-wrap: wrap; padding: 0.45rem 0.75rem; background: #111827; border-bottom: 1px solid #1e293b; font-size: 0.78rem; }
.xr-term-title-wrap { display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap; }
.xr-term-dots { display: inline-flex; gap: 4px; }
.xr-term-dots i { width: 9px; height: 9px; border-radius: 50%; display: inline-block; background: #475569; }
.xr-term-dots i:nth-child(1) { background: #ef4444; }
.xr-term-dots i:nth-child(2) { background: #f59e0b; }
.xr-term-dots i:nth-child(3) { background: #10b981; }
.xr-term-sub { color: #94a3b8; font-size: 0.72rem; }
.xr-term-actions { display: flex; align-items: center; gap: 0.4rem; }
.xr-term-badge { font-size: 0.72rem; color: #34d399; background: rgba(16, 185, 129, 0.12); border: 1px solid rgba(52, 211, 153, 0.3); padding: 0.12rem 0.45rem; border-radius: 999px; }
.xr-term-btn { background: #1e293b; color: #cbd5e1; border: 1px solid #334155; border-radius: 6px; padding: 0.18rem 0.5rem; font-size: 0.74rem; cursor: pointer; }
.xr-term-btn:hover { background: #334155; color: #ffffff; }
.xr-term-files-bar { display: flex; align-items: center; gap: 0.45rem; padding: 0.35rem 0.75rem; background: #0f172a; border-bottom: 1px solid #1e293b; overflow-x: auto; }
.xr-term-files-lbl { font-size: 0.72rem; color: #64748b; white-space: nowrap; }
.xr-term-files { display: flex; gap: 0.35rem; flex-wrap: nowrap; }
.xr-term-file-pill { background: #1e293b; color: #93c5fd; border: 1px solid #334155; border-radius: 6px; padding: 0.12rem 0.45rem; font-size: 0.72rem; cursor: pointer; white-space: nowrap; }
.xr-term-file-pill.active, .xr-term-file-pill:hover { background: #1d4ed8; color: #ffffff; border-color: #3b82f6; }
.xr-term-chips { display: flex; gap: 0.35rem; flex-wrap: wrap; padding: 0.35rem 0.75rem; background: #0d1425; border-bottom: 1px solid #1e293b; }
.xr-term-chip { background: rgba(56, 189, 248, 0.1); color: #7dd3fc; border: 1px solid rgba(56, 189, 248, 0.25); border-radius: 999px; padding: 0.12rem 0.52rem; font-size: 0.72rem; cursor: pointer; font-family: inherit; }
.xr-term-chip:hover { background: rgba(56, 189, 248, 0.22); color: #ffffff; }
.xr-term-screen { height: 220px; overflow-y: auto; padding: 0.6rem 0.75rem; font-size: 0.78rem; line-height: 1.45; white-space: pre-wrap; word-break: break-word; }
.xr-term-compact .xr-term-screen { height: 175px; }
.xr-term-entry { margin-bottom: 0.45rem; }
.xr-term-cmd { color: #38bdf8; font-weight: 600; }
.xr-term-out { color: #e2e8f0; margin-top: 0.12rem; }
.xr-term-err { color: #fca5a5; margin-top: 0.12rem; }
.xr-term-prompt { display: flex; align-items: center; gap: 0.45rem; padding: 0.45rem 0.75rem; background: #090d1a; border-top: 1px solid #1e293b; }
.xr-term-cwd { color: #34d399; font-weight: 700; font-size: 0.8rem; white-space: nowrap; }
#xr-term-input { flex: 1; background: transparent; border: 0; outline: none; color: #f8fafc; font-family: inherit; font-size: 0.8rem; }
"##;

pub const TERMINAL_JS: &str = r##"(function () {
  const shell = document.getElementById('xr-term-shell');
  const bridge = window.__xrPlaygroundBridge;
  if (!shell || !bridge) return;

  const screen = document.getElementById('xr-term-screen');
  const form = document.getElementById('xr-term-form');
  const input = document.getElementById('xr-term-input');
  const filesEl = document.getElementById('xr-term-files');
  const cwdEl = document.getElementById('xr-term-cwd');
  const latencyEl = document.getElementById('xr-term-latency');
  const resetBtn = document.getElementById('xr-term-reset');
  const dlBtn = document.getElementById('xr-term-dl');

  const history = [];
  let histIdx = -1;
  let knownFiles = [];
  let runtimeWorkerHandler = null;
  let replMode = false;

  // Revision 2 seam: an isolated WebR Worker registers its postMessage handler here.
  window.xrRegisterRuntimeWorker = function (handlerFn) {
    runtimeWorkerHandler = typeof handlerFn === 'function' ? handlerFn : null;
  };

  function setReplMode(active, cwd) {
    replMode = active;
    if (!cwdEl) return;
    if (active) {
      cwdEl.textContent = 'xr(R)>';
      cwdEl.classList.add('xr-term-repl-prompt');
    } else {
      cwdEl.textContent = ((cwd || 'ecoxr').split('/').pop() || 'ecoxr') + '$';
      cwdEl.classList.remove('xr-term-repl-prompt');
    }
  }

  function appendPlot(img) {
    if (!img || !img.width || !img.height) return;
    const wrap = document.createElement('div');
    wrap.className = 'xr-term-plot-wrap';
    const canvas = document.createElement('canvas');
    canvas.className = 'xr-term-canvas';
    canvas.width = img.width;
    canvas.height = img.height;
    canvas.style.width = Math.round(img.width / 2) + 'px';
    canvas.style.height = Math.round(img.height / 2) + 'px';
    const ctx = canvas.getContext('2d');
    if (ctx) ctx.drawImage(img, 0, 0, img.width, img.height);
    wrap.appendChild(canvas);
    screen.appendChild(wrap);
    screen.scrollTop = screen.scrollHeight;
  }

  function esc(s) {
    return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  }

  function appendLine(cmd, text, isErr) {
    const div = document.createElement('div');
    div.className = 'xr-term-entry';
    let html = '';
    if (cmd) html += '<div class="xr-term-cmd">' + esc(replMode ? 'xr(R)> ' : 'ecoxr$ ') + esc(cmd) + '</div>';
    if (text) html += '<div class="' + (isErr ? 'xr-term-err' : 'xr-term-out') + '">' + esc(text) + '</div>';
    div.innerHTML = html;
    screen.appendChild(div);
    screen.scrollTop = screen.scrollHeight;
  }

  window.__xrTermLogInfo = text => appendLine(null, text, false);
  window.__xrTermLogError = text => appendLine(null, text, true);

  async function dispatchDelegation(delegation) {
    if (!delegation || !runtimeWorkerHandler) return;
    const rtOut = await runtimeWorkerHandler(delegation);
    if (!rtOut) return;
    if (typeof rtOut === 'string') {
      appendLine(null, rtOut, false);
      return;
    }
    if (rtOut.enterRepl) setReplMode(true, null);
    if (rtOut.stdout) appendLine(null, rtOut.stdout, false);
    if (rtOut.stderr) appendLine(null, rtOut.stderr, true);
    if (Array.isArray(rtOut.images)) {
      rtOut.images.forEach(appendPlot);
    }
  }

  window.__xrTermRunDelegation = async (label, delegation) => {
    appendLine(label, null, false);
    await dispatchDelegation(delegation);
  };

  function triggerDownload(entries) {
    if (!entries || entries.length === 0) return;
    let blob, name;
    if (entries.length === 1) {
      blob = new Blob([entries[0].content], { type: 'text/plain;charset=utf-8' });
      name = entries[0].path.split('/').pop() || 'file.txt';
    } else {
      blob = new Blob([JSON.stringify(entries, null, 2)], { type: 'application/json;charset=utf-8' });
      name = 'ecoxr-memfs-bundle.json';
    }
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  function renderFilePills(files) {
    knownFiles = files || [];
    const active = bridge.getActiveMemfsPath ? bridge.getActiveMemfsPath() : null;
    filesEl.innerHTML = '';
    knownFiles.forEach(path => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'xr-term-file-pill' + (active === path ? ' active' : '');
      btn.textContent = path;
      btn.title = 'open ' + path;
      btn.addEventListener('click', () => runTerminalCmd('open ' + path));
      filesEl.appendChild(btn);
    });
  }

  async function runTerminalOp(reqObj, displayCmd) {
    try {
      const t0 = performance.now();
      const res = await bridge.callTermWasm(reqObj);
      const dt = (performance.now() - t0).toFixed(1);
      if (latencyEl) latencyEl.textContent = '0% libR · ' + dt + ' ms';
      if (!replMode && cwdEl && res.cwd) cwdEl.textContent = (res.cwd.split('/').pop() || 'ecoxr') + '$';
      if (res.clear) screen.innerHTML = '';
      if (displayCmd || res.stdout || res.stderr) {
        const body = [res.stdout, res.stderr].filter(Boolean).join('\n');
        appendLine(displayCmd, body, !res.ok || Boolean(res.stderr && !res.stdout));
      }
      renderFilePills(res.files);
      if (res.open_file != null && res.open_content != null && bridge.openInEditor) {
        bridge.openInEditor(res.open_file, res.open_content);
        renderFilePills(res.files);
      }
      if (res.download_files && res.download_files.length > 0) {
        triggerDownload(res.download_files);
      }
      if (res.delegate_runtime) {
        await dispatchDelegation(res.delegate_runtime);
      }
    } catch (err) {
      appendLine(displayCmd, String(err.message || err), true);
    }
  }

  async function runTerminalCmd(cmd) {
    const trimmed = cmd.trim();
    if (!trimmed) return;
    if (history[history.length - 1] !== trimmed) history.push(trimmed);
    histIdx = history.length;
    if (replMode) {
      if (trimmed === ':q' || trimmed === 'q()' || trimmed === 'quit()' || trimmed === 'exit') {
        appendLine(trimmed, 'Exited xr(R)> REPL.', false);
        setReplMode(false, 'ecoxr');
        return;
      }
      if (trimmed.startsWith(':t ') || trimmed.startsWith(':type ')) {
        await runTerminalOp({ op: 'exec', command: trimmed }, trimmed);
        return;
      }
      await runTerminalOp({ op: 'repl', command: trimmed }, trimmed);
      return;
    }
    await runTerminalOp({ op: 'exec', command: trimmed }, trimmed);
  }

  const CMDS = [
    'xr check .', 'xr check --fix', 'xr check --format agent-json',
    'xr build --cran . --out dist', 'xr build --pure-r . --out dist_r',
    'xr doc rd .', 'xr transpile --pure-r', 'xr type', 'xr explain XR0201',
    'xr fmt', 'xr stub .', 'xr run', 'xr eval', 'xr repl',
    'ls', 'tree', 'cat', 'head', 'open', 'download', 'reset', 'clear', 'help'
  ];

  input.addEventListener('keydown', e => {
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (histIdx > 0) { histIdx -= 1; input.value = history[histIdx] || ''; }
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (histIdx < history.length - 1) { histIdx += 1; input.value = history[histIdx] || ''; }
      else { histIdx = history.length; input.value = ''; }
    } else if (e.key === 'Tab') {
      e.preventDefault();
      const val = input.value;
      const parts = val.split(/\s+/);
      const last = parts[parts.length - 1] || '';
      const pool = parts.length <= 1 ? CMDS : knownFiles.concat(CMDS);
      const hit = pool.find(item => item.startsWith(last));
      if (hit) {
        parts[parts.length - 1] = hit;
        input.value = parts.join(' ');
      }
    } else if (e.ctrlKey && e.key.toLowerCase() === 'l') {
      e.preventDefault();
      screen.innerHTML = '';
    }
  });

  form.addEventListener('submit', e => {
    e.preventDefault();
    const cmd = input.value;
    input.value = '';
    runTerminalCmd(cmd);
  });

  shell.querySelectorAll('.xr-term-chip').forEach(btn => {
    btn.addEventListener('click', () => runTerminalCmd(btn.getAttribute('data-cmd') || ''));
  });
  if (resetBtn) resetBtn.addEventListener('click', () => runTerminalOp({ op: 'reset' }, 'reset'));
  if (dlBtn) dlBtn.addEventListener('click', () => runTerminalCmd('download'));

  appendLine(null, shell.getAttribute('data-welcome') || '', false);
  runTerminalOp({ op: 'state' }, null);
})();
"##;
