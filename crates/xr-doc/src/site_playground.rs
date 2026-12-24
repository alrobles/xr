//! Interactive `wasm32` browser playground (`EN`/`ES`/`PT`) and inline live-card runtime (`0% libR`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::i18n::{Locale, UiStrings};
use crate::markdown::RenderedPage;

pub fn stage_playground_assets(project_dir: &Path, out_dir: &Path) -> anyhow::Result<bool> {
    fs::create_dir_all(out_dir.join("assets"))?;
    fs::write(
        out_dir.join("assets/xrsite.css"),
        format!(
            "{}\n{}\n{}",
            crate::site_theme::SITE_CSS,
            crate::site_terminal::TERMINAL_CSS,
            crate::site_webr::WEBR_CSS
        ),
    )?;
    fs::write(
        out_dir.join("assets/xrsite-playground.js"),
        format!(
            "{PLAYGROUND_JS}\n{}\n{}",
            crate::site_terminal::TERMINAL_JS,
            crate::site_webr::WEBR_BRIDGE_JS
        ),
    )?;
    if let Some(wasm_src) = find_wasm_binary(project_dir) {
        fs::copy(wasm_src, out_dir.join("assets/xr_wasm.wasm"))?;
        return Ok(true);
    }
    Ok(false)
}

fn find_wasm_binary(project_dir: &Path) -> Option<PathBuf> {
    if let Some(p) = env::var_os("XR_WASM_PATH") {
        let cand = PathBuf::from(p);
        if cand.is_file() {
            return Some(cand);
        }
    }
    for rel in [
        "target/wasm32-unknown-unknown/release/xr_wasm.wasm",
        "target/wasm32-unknown-unknown/debug/xr_wasm.wasm",
        "assets/xr_wasm.wasm",
    ] {
        let cand = project_dir.join(rel);
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for cand in [
            dir.join("xr_wasm.wasm"),
            dir.join("../../wasm32-unknown-unknown/release/xr_wasm.wasm"),
            dir.join("../../wasm32-unknown-unknown/debug/xr_wasm.wasm"),
        ] {
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

struct PgLabels {
    title: &'static str,
    hero_title: &'static str,
    subtitle: &'static str,
    presets_lbl: &'static str,
    run_btn: &'static str,
    fix_btn: &'static str,
    fmt_btn: &'static str,
    share_btn: &'static str,
    full_pg_btn: &'static str,
    editor_title: &'static str,
    diags_title: &'static str,
    loading: &'static str,
    no_wasm_warn: &'static str,
}

fn labels_for(locale: Locale) -> PgLabels {
    match locale {
        Locale::En => PgLabels {
            title: "Extended R (`xr`) Browser Playground",
            hero_title: "Try Extended R (xr) Live in Your Browser",
            subtitle: "Zero-install WebAssembly compiler (`0% libR`, MIT): check gradual contracts, auto-fix typos, inspect `S3`/`List<{...}>` & Tier-1 types, and transpile 1:1 to Pure R / CRAN / `@native` Rust+C right in your browser.",
            presets_lbl: "Preset",
            run_btn: "Run R (WebR)",
            fix_btn: "Auto-Fix",
            fmt_btn: "Format",
            share_btn: "Share URL",
            full_pg_btn: "Full Playground ↗",
            editor_title: "Extended R (.xr) Source",
            diags_title: "Diagnostics & `xr explain`",
            loading: "Loading xr_wasm.wasm...",
            no_wasm_warn: "WASM binary not bundled in this local preview build; run `bash scripts/build-wasm-playground.sh` before `xr site build` to enable live compilation.",
        },
        Locale::Es => PgLabels {
            title: "Playground Web de Extended R (`xr`)",
            hero_title: "Prueba Extended R (xr) en Vivo en tu Navegador",
            subtitle: "Compilador WebAssembly sin instalación (`0% libR`, MIT): verifica contratos graduales, corrige errores automáticamente, inspecciona tipos `S3`/`List<{...}>` y transpila 1:1 a Pure R / CRAN / `@native` Rust+C directo en tu navegador.",
            presets_lbl: "Ejemplo",
            run_btn: "Ejecutar R (WebR)",
            fix_btn: "Auto-Fix",
            fmt_btn: "Formatear",
            share_btn: "Compartir URL",
            full_pg_btn: "Playground Completo ↗",
            editor_title: "Código Extended R (.xr)",
            diags_title: "Diagnósticos y `xr explain`",
            loading: "Cargando xr_wasm.wasm...",
            no_wasm_warn: "El binario WASM no está incluido en esta vista previa local; ejecuta `bash scripts/build-wasm-playground.sh` antes de `xr site build`.",
        },
        Locale::Pt => PgLabels {
            title: "Playground Web de Extended R (`xr`)",
            hero_title: "Experimente Extended R (xr) ao Vivo no Navegador",
            subtitle: "Compilador WebAssembly sem instalação (`0% libR`, MIT): verifique contratos graduais, corrija erros automaticamente, inspecione tipos `S3`/`List<{...}>` e transpile 1:1 para Pure R / CRAN / `@native` Rust+C no navegador.",
            presets_lbl: "Exemplo",
            run_btn: "Executar R (WebR)",
            fix_btn: "Auto-Fix",
            fmt_btn: "Formatar",
            share_btn: "Compartilhar URL",
            full_pg_btn: "Playground Completo ↗",
            editor_title: "Código Extended R (.xr)",
            diags_title: "Diagnósticos e `xr explain`",
            loading: "Carregando xr_wasm.wasm...",
            no_wasm_warn: "Binário WASM não incluído nesta pré-visualização local; execute `bash scripts/build-wasm-playground.sh` antes de `xr site build`.",
        },
    }
}

pub fn render_home_hero_playground(locale: Locale, has_wasm: bool, ui: &UiStrings) -> String {
    let l = labels_for(locale);
    let widget = build_playground_widget_html(locale, has_wasm, true);
    let kpis = format!(
        r#"<div class="xr-kpi-grid">
  <div class="xr-kpi"><div class="xr-kpi-val">{}</div><div class="xr-kpi-lbl">{}</div></div>
  <div class="xr-kpi"><div class="xr-kpi-val">133x–146x</div><div class="xr-kpi-lbl">{}</div></div>
  <div class="xr-kpi"><div class="xr-kpi-val">2.82x–6.31x</div><div class="xr-kpi-lbl">{}</div></div>
  <div class="xr-kpi"><div class="xr-kpi-val">0% libR</div><div class="xr-kpi-lbl">{}</div></div>
</div>
"#,
        ui.kpi_turns_val, ui.kpi_turns_lbl, ui.kpi_simd_lbl, ui.kpi_mle_lbl, ui.kpi_cleanroom_lbl
    );
    format!(
        r#"<section class="xr-hero-pg">
  <div class="xr-hero-pg-head">
    <div>
      <div class="xr-hero-badges">
        <span class="xr-badge badge-native">WebAssembly · 0% libR</span>
        <span class="xr-badge badge-kahan">&lt; 2 ms in browser</span>
      </div>
      <h2 class="xr-hero-pg-title">{hero_title}</h2>
      <p class="xr-hero-pg-sub">{subtitle}</p>
    </div>
    <a class="xr-btn-cta" href="playground/index.html">{full_pg_btn}</a>
  </div>
  {widget}
</section>
{kpis}"#,
        hero_title = l.hero_title,
        subtitle = l.subtitle,
        full_pg_btn = l.full_pg_btn,
    )
}

pub fn render_playground_page(locale: Locale, has_wasm: bool) -> RenderedPage {
    let l = labels_for(locale);
    let widget = build_playground_widget_html(locale, has_wasm, false);
    let html = format!("<h1>{}</h1>\n<p>{}</p>\n{widget}", l.title, l.subtitle);
    RenderedPage {
        html,
        toc: Vec::new(),
        search_text: format!("{} {}", l.title, l.subtitle),
        has_math: false,
    }
}

fn build_playground_widget_html(locale: Locale, has_wasm: bool, compact_hero: bool) -> String {
    let l = labels_for(locale);
    let warn_html = if has_wasm {
        String::new()
    } else {
        format!(
            "<div class=\"xr-alert alert-warning\"><div class=\"xr-alert-title\">WASM</div>{}</div>",
            l.no_wasm_warn
        )
    };
    let shell_cls = if compact_hero {
        "xr-pg-shell xr-pg-compact"
    } else {
        "xr-pg-shell"
    };
    let rows = if compact_hero { 11 } else { 16 };
    let presets_json = r#"[
  {
    "label": "1. Gradual Contracts & !finite",
    "code": "ricker_step <- function(n: Numeric!finite, r: Numeric!finite, k: Numeric!finite): Numeric!na {\n  # @requires all(n >= 0) && all(k > 0)\n  # @ensures !anyNA(.result)\n  n * exp(r * (1.0 - n / k))\n}\n\npop <- ricker_step(c(12.0, 45.0), 0.35, 100.0)\n"
  },
  {
    "label": "2. stats::optim & S3/List Auto-Fix (XR0201)",
    "code": "fit <- optim(c(0.0, 0.0), function(p) sum((p - 2.0)^2))\nbest_par <: Numeric!finite <- fit$par\n\nclosed_fit <: List<{ par: Numeric!finite, convergence: Integer!na }> <- list(par = best_par, convergence = 0L)\n# Try clicking Auto-Fix to repair the field typo:\nstatus <- closed_fit$convergenc\n"
  },
  {
    "label": "3. Spatial Ecology: terra + sf S3 Safety",
    "code": "library(terra)\nlibrary(sf)\n\nenv_rast <- rast(\"bioclim.tif\")\noccurrences <- st_read(\"occurrences.gpkg\")\nenv_crop <- crop(env_rast, ext(occurrences))\n"
  },
  {
    "label": "4. DataFrame<{...}> + Formula + Pipe |>",
    "code": "plots <: DataFrame<{ plot_id: Integer!na, dbh: Numeric!finite, height: Numeric!finite, ..R }> <- data.frame(\n  plot_id = 1L:4L,\n  dbh = c(12.4, 18.1, 22.0, 15.6),\n  height = c(9.2, 13.5, 16.8, 11.4)\n)\n\nmodel <- plots |> lm(height ~ dbh, data = _)\nsummary_dbh <- mean(plots$dbh)\n"
  },
  {
    "label": "5. @native Kahan-SIMD8 Kernel (Rust + C)",
    "code": "@native\nweighted_sum <- function(x: Numeric!finite, w: Numeric!finite): Numeric {\n  # @requires length(x) == length(w)\n  acc <- 0.0\n  for (i in seq_along(x)) {\n    acc <- acc + x[i] * w[i]\n  }\n  acc\n}\n"
  }
]"#;

    let mini_terminal_html = crate::site_terminal::render_mini_terminal_html(locale, compact_hero);
    format!(
        r#"{warn_html}
<div id="xr-playground-app" class="{shell_cls}">
  <div class="xr-pg-pills">
    <button type="button" class="xr-pg-pill active" data-preset-idx="0">Contracts &amp; !finite</button>
    <button type="button" class="xr-pg-pill" data-preset-idx="1">optim + Auto-Fix</button>
    <button type="button" class="xr-pg-pill" data-preset-idx="2">terra + sf S3</button>
    <button type="button" class="xr-pg-pill" data-preset-idx="3">DataFrame + |&gt;</button>
    <button type="button" class="xr-pg-pill" data-preset-idx="4">@native SIMD</button>
  </div>
  <div class="xr-pg-toolbar">
    <label for="xr-pg-preset" class="xr-pg-lbl">{presets_lbl}:</label>
    <select id="xr-pg-preset" class="xr-pg-select"></select>
    <button type="button" id="xr-pg-run" class="xr-btn-cta">▶ {run_btn}</button>
    <button type="button" id="xr-pg-fix" class="xr-btn-ghost">⚡ {fix_btn}</button>
    <button type="button" id="xr-pg-fmt" class="xr-btn-ghost">✦ {fmt_btn}</button>
    <button type="button" id="xr-pg-share" class="xr-btn-ghost">🔗 {share_btn}</button>
    <span id="xr-pg-status" class="xr-badge">{loading}</span>
  </div>
  <div class="xr-pg-grid">
    <div class="xr-pg-col">
      <div class="xr-code-header"><span class="xr-lang-pill">{editor_title}</span><span id="xr-pg-active-file" class="xr-pg-active-file">scratchpad.xr</span></div>
      <textarea id="xr-pg-editor" spellcheck="false" autocomplete="off" rows="{rows}"></textarea>
    </div>
    <div class="xr-pg-col">
      <div class="xr-code-header">
        <div class="xr-tabs" role="tablist">
          <button type="button" class="xr-pg-tab active" data-out="pure_r">Pure R (--pure-r)</button>
          <button type="button" class="xr-pg-tab" data-out="cran_r">CRAN (--cran)</button>
          <button type="button" class="xr-pg-tab" data-out="d_xr_stubs">Types (.d.xr)</button>
          <button type="button" class="xr-pg-tab" data-out="native">@native Rust / C</button>
        </div>
      </div>
      <pre id="xr-pg-output" class="xr-pg-out"><code></code></pre>
    </div>
  </div>
  <div class="xr-pg-diags-box">
    <h3>{diags_title}</h3>
    <div id="xr-pg-diags" class="xr-pg-diags"></div>
  </div>
  {mini_terminal_html}
</div>
<script type="application/json" id="xr-pg-presets">{presets_json}</script>
"#,
        presets_lbl = l.presets_lbl,
        run_btn = l.run_btn,
        fix_btn = l.fix_btn,
        fmt_btn = l.fmt_btn,
        share_btn = l.share_btn,
        loading = l.loading,
        editor_title = l.editor_title,
        diags_title = l.diags_title,
    )
}

pub const PLAYGROUND_JS: &str = r#"(function () {
  const ds = document.body.dataset;
  const siteRoot = ds.siteRoot || '';
  const localeRoot = ds.localeRoot || '';
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  let wasmPromise = null;

  async function loadXrWasm() {
    if (!wasmPromise) {
      wasmPromise = (async () => {
        const url = siteRoot + 'assets/xr_wasm.wasm';
        let result;
        if (WebAssembly.instantiateStreaming) {
          try {
            result = await WebAssembly.instantiateStreaming(fetch(url), {});
          } catch (_) {
            const resp = await fetch(url);
            const buf = await resp.arrayBuffer();
            result = await WebAssembly.instantiate(buf, {});
          }
        } else {
          const resp = await fetch(url);
          const buf = await resp.arrayBuffer();
          result = await WebAssembly.instantiate(buf, {});
        }
        return result.instance.exports;
      })();
    }
    return wasmPromise;
  }

  async function callWasmJson(fnName, reqObj) {
    const wasm = await loadXrWasm();
    const payload = JSON.stringify(reqObj);
    const bytes = encoder.encode(payload);
    const ptr = wasm.xr_wasm_alloc(bytes.length);
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
    const outLen = wasm[fnName](ptr, bytes.length);
    wasm.xr_wasm_free(ptr, bytes.length);
    const outPtr = wasm.xr_wasm_result_ptr();
    const outBytes = new Uint8Array(wasm.memory.buffer, outPtr, outLen);
    return JSON.parse(decoder.decode(outBytes));
  }

  async function runXrWasm(action, source) {
    return callWasmJson('xr_wasm_run', { action, source });
  }

  let activeMemfsPath = null;
  const activeFileEl = document.getElementById('xr-pg-active-file');
  function setActiveMemfsPath(path) {
    activeMemfsPath = path || null;
    if (activeFileEl) activeFileEl.textContent = path ? ('memfs: ' + path) : 'scratchpad.xr';
  }

  window.__xrPlaygroundBridge = {
    callTermWasm: reqObj => callWasmJson('xr_wasm_term_run', reqObj),
    getActiveMemfsPath: () => activeMemfsPath,
    openInEditor: (path, content) => {
      const ed = document.getElementById('xr-pg-editor');
      if (!ed) return;
      setActiveMemfsPath(path);
      ed.value = content;
      ed.dispatchEvent(new Event('xr-memfs-sync'));
    }
  };

  function encodeB64Url(str) {
    const bytes = encoder.encode(str);
    let bin = '';
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }

  function decodeB64Url(b64) {
    const norm = b64.replace(/-/g, '+').replace(/_/g, '/');
    const pad = norm + '='.repeat((4 - (norm.length % 4)) % 4);
    const bin = atob(pad);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return decoder.decode(bytes);
  }

  function esc(s) {
    return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  }

  // Inline "Live" & "Open in Playground" wiring for all .xr-dual-card blocks
  document.querySelectorAll('.xr-dual-card').forEach(card => {
    const xrPre = card.querySelector('.xr-pane[data-pane="xr"]');
    const rPre = card.querySelector('.xr-pane[data-pane="r"]');
    const openBtn = card.querySelector('[data-open-pg]');
    const liveBtn = card.querySelector('[data-live-toggle]');
    if (!xrPre) return;

    if (openBtn) {
      openBtn.addEventListener('click', e => {
        e.preventDefault();
        const ta = card.querySelector('.xr-live-editor');
        const code = ta ? ta.value : xrPre.innerText;
        window.location.href = localeRoot + 'playground/index.html#code=' + encodeB64Url(code);
      });
    }

    if (liveBtn) {
      liveBtn.addEventListener('click', async () => {
        let ta = card.querySelector('.xr-live-editor');
        let diagBox = card.querySelector('.xr-live-diag');
        if (ta) {
          ta.remove();
          if (diagBox) diagBox.remove();
          xrPre.style.display = '';
          liveBtn.classList.remove('active');
          return;
        }
        const initialCode = xrPre.innerText.replace(/\n$/, '');
        ta = document.createElement('textarea');
        ta.className = 'xr-live-editor';
        ta.spellcheck = false;
        ta.value = initialCode;
        ta.rows = Math.max(4, initialCode.split('\n').length + 1);
        xrPre.style.display = 'none';
        xrPre.parentNode.insertBefore(ta, xrPre.nextSibling);

        diagBox = document.createElement('div');
        diagBox.className = 'xr-live-diag';
        card.appendChild(diagBox);
        liveBtn.classList.add('active');

        const evaluateCard = async () => {
          try {
            const t0 = performance.now();
            const res = await runXrWasm('compile', ta.value);
            const dt = (performance.now() - t0).toFixed(1);
            if (rPre && res.pure_r) {
              const codeEl = rPre.querySelector('code');
              if (codeEl) codeEl.textContent = res.pure_r;
            }
            if (res.diagnostics.length === 0) {
              diagBox.innerHTML = '<span class="xr-badge badge-native">OK (0 errors, ' + dt + ' ms)</span>';
            } else {
              diagBox.innerHTML = res.diagnostics.map(d =>
                '<div class="xr-diag-line xr-sev-' + esc(d.severity) + '"><strong>' + esc(d.code) +
                '</strong> (L' + d.line + ':' + d.col + '): ' + esc(d.message) + '</div>'
              ).join('');
            }
          } catch (err) {
            diagBox.innerHTML = '<span class="xr-sev-error">' + esc(err.message || err) + '</span>';
          }
        };
        ta.addEventListener('input', evaluateCard);
        evaluateCard();
      });
    }
  });

  // Standalone /playground/ page controller
  const app = document.getElementById('xr-playground-app');
  if (!app) return;

  const editor = document.getElementById('xr-pg-editor');
  const presetSel = document.getElementById('xr-pg-preset');
  const runBtn = document.getElementById('xr-pg-run');
  const fixBtn = document.getElementById('xr-pg-fix');
  const fmtBtn = document.getElementById('xr-pg-fmt');
  const shareBtn = document.getElementById('xr-pg-share');
  const statusEl = document.getElementById('xr-pg-status');
  const outCodeEl = document.querySelector('#xr-pg-output code');
  const diagsEl = document.getElementById('xr-pg-diags');
  const presetsRaw = document.getElementById('xr-pg-presets');
  const presets = presetsRaw ? JSON.parse(presetsRaw.textContent || '[]') : [];

  presets.forEach((p, idx) => {
    const opt = document.createElement('option');
    opt.value = String(idx);
    opt.textContent = p.label;
    presetSel.appendChild(opt);
  });

  let activeOutTab = 'pure_r';
  let lastResp = null;

  function renderOutputTab() {
    if (!lastResp || !outCodeEl) return;
    if (activeOutTab === 'pure_r') {
      outCodeEl.textContent = lastResp.pure_r || '-- empty --';
    } else if (activeOutTab === 'cran_r') {
      outCodeEl.textContent = lastResp.cran_r || '-- empty --';
    } else if (activeOutTab === 'd_xr_stubs') {
      outCodeEl.textContent = lastResp.d_xr_stubs || '# No inferred bindings';
    } else if (activeOutTab === 'native') {
      if (!lastResp.has_native) {
        outCodeEl.textContent = '# Add @native above a numeric function to inspect #![no_std] Rust & C shim output.';
      } else {
        outCodeEl.textContent = '/* === Rust (#![no_std] kernels) === */\n' +
          lastResp.rust_kernels_rs + '\n\n/* === C SEXP Shim === */\n' + lastResp.c_shim_c;
      }
    }
  }

  document.querySelectorAll('.xr-pg-tab').forEach(btn => {
    btn.addEventListener('click', () => {
      activeOutTab = btn.getAttribute('data-out') || 'pure_r';
      document.querySelectorAll('.xr-pg-tab').forEach(b => b.classList.toggle('active', b === btn));
      renderOutputTab();
    });
  });

  function renderDiagnostics(res, elapsedMs) {
    if (res.error_count === 0 && res.warning_count === 0) {
      statusEl.className = 'xr-badge badge-native';
      statusEl.textContent = 'OK · ' + elapsedMs + ' ms';
      diagsEl.innerHTML = '<div class="xr-alert alert-tip">0 errors, 0 warnings (' +
        res.bindings.length + ' inferred binding(s), ' + elapsedMs + ' ms in browser WASM).</div>';
      return;
    }
    statusEl.className = res.error_count > 0 ? 'xr-badge badge-contract' : 'xr-badge';
    statusEl.textContent = res.error_count + 'E / ' + res.warning_count + 'W · ' + elapsedMs + ' ms';
    diagsEl.innerHTML = res.diagnostics.map(d => {
      const explainHtml = d.explain
        ? '<details class="xr-explain"><summary>xr explain ' + esc(d.code) + '</summary><pre>' + esc(d.explain) + '</pre></details>'
        : '';
      return '<div class="xr-diag-card xr-sev-' + esc(d.severity) + '">' +
        '<div class="xr-diag-head"><strong>' + esc(d.code) + '</strong> [' + esc(d.severity) + '] ' +
        'L' + d.line + ':' + d.col + ' — ' + esc(d.message) + '</div>' +
        '<pre class="xr-diag-human">' + esc(d.human) + '</pre>' +
        explainHtml + '</div>';
    }).join('');
  }

  let debounceTimer = null;
  async function runAction(action) {
    try {
      const t0 = performance.now();
      const res = await runXrWasm(action, editor.value);
      const dt = (performance.now() - t0).toFixed(1);
      if (action !== 'compile' && res.source) editor.value = res.source;
      if (activeMemfsPath) {
        await callWasmJson('xr_wasm_term_run', { op: 'write', path: activeMemfsPath, content: editor.value });
      }
      lastResp = res;
      renderOutputTab();
      renderDiagnostics(res, dt);
    } catch (err) {
      statusEl.className = 'xr-badge badge-contract';
      statusEl.textContent = 'WASM unavailable';
      diagsEl.innerHTML = '<div class="xr-alert alert-warning">' + esc(err.message || err) + '</div>';
    }
  }

  function syncPresetPills(idx) {
    document.querySelectorAll('.xr-pg-pill').forEach(b => {
      b.classList.toggle('active', b.getAttribute('data-preset-idx') === String(idx));
    });
  }

  document.querySelectorAll('.xr-pg-pill').forEach(btn => {
    btn.addEventListener('click', () => {
      const idx = Number(btn.getAttribute('data-preset-idx') || '0');
      const p = presets[idx];
      if (p) {
        setActiveMemfsPath(null);
        presetSel.value = String(idx);
        syncPresetPills(idx);
        editor.value = p.code;
        runAction('compile');
      }
    });
  });

  editor.addEventListener('xr-memfs-sync', () => runAction('compile'));
  editor.addEventListener('input', () => {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => runAction('compile'), 90);
  });
  presetSel.addEventListener('change', () => {
    const idx = Number(presetSel.value);
    const p = presets[idx];
    if (p) { setActiveMemfsPath(null); syncPresetPills(idx); editor.value = p.code; runAction('compile'); }
  });
  if (runBtn) {
    runBtn.addEventListener('click', async () => {
      await runAction('compile');
      if (!lastResp || !lastResp.ok) {
        if (window.__xrTermLogError) {
          window.__xrTermLogError('Static check failed (' + (lastResp ? lastResp.error_count : 1) + ' error(s)): WebR execution blocked until fixed.');
        }
        diagsEl.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
        return;
      }
      const pkgSync = await callWasmJson('xr_wasm_term_run', { op: 'pkg_pure_r' });
      const entry = activeMemfsPath || 'scratchpad.xr';
      const delegation = {
        target: 'webr-worker',
        mode: 'editor',
        entry,
        package_pure_r: (pkgSync.delegate_runtime && pkgSync.delegate_runtime.package_pure_r) || [],
        entry_pure_r: lastResp.pure_r || ''
      };
      if (window.__xrTermRunDelegation) {
        await window.__xrTermRunDelegation('▶ Run ' + entry + ' (WebR Worker)', delegation);
      }
    });
  }
  fixBtn.addEventListener('click', () => runAction('fix'));
  fmtBtn.addEventListener('click', () => runAction('format'));
  shareBtn.addEventListener('click', () => {
    const hash = '#code=' + encodeB64Url(editor.value);
    history.replaceState(null, '', hash);
    if (navigator.clipboard) navigator.clipboard.writeText(window.location.href);
    const old = shareBtn.textContent;
    shareBtn.textContent = '✓';
    setTimeout(() => { shareBtn.textContent = old; }, 1200);
  });

  if (window.location.hash.startsWith('#code=')) {
    try { editor.value = decodeB64Url(window.location.hash.slice(6)); } catch (_) {}
  }
  if (!editor.value && presets.length > 0) {
    editor.value = presets[0].code;
  }
  runAction('compile');
})();
"#;
