//! Isolated lazy-loaded `WebR` `Web Worker` bridge (`ChannelType.PostMessage`, `ADR-003` boundary).

pub const WEBR_CSS: &str = r##"
.xr-webr-badge { font-size: 0.72rem; padding: 0.12rem 0.48rem; border-radius: 999px; border: 1px solid #334155; }
.xr-webr-idle { color: #94a3b8; background: rgba(148, 163, 184, 0.12); }
.xr-webr-busy { color: #fbbf24; background: rgba(245, 158, 11, 0.15); border-color: rgba(251, 191, 36, 0.35); }
.xr-webr-live { color: #38bdf8; background: rgba(56, 189, 248, 0.14); border-color: rgba(56, 189, 248, 0.35); }
.xr-term-repl-prompt { color: #f59e0b !important; }
.xr-term-plot-wrap { margin: 0.45rem 0; padding: 0.35rem; background: #ffffff; border-radius: 8px; display: inline-block; max-width: 100%; }
.xr-term-canvas { display: block; max-width: 100%; height: auto; border-radius: 4px; }
"##;

pub const WEBR_BRIDGE_JS: &str = r##"(function () {
  if (typeof window === 'undefined' || typeof window.xrRegisterRuntimeWorker !== 'function') return;

  const statusEl = document.getElementById('xr-webr-status');
  const restartBtn = document.getElementById('xr-webr-restart');
  const encoder = new TextEncoder();

  let webRPromise = null;
  let webRInstance = null;
  let lastPkgSig = null;
  let execQueue = Promise.resolve();

  function setStatus(cls, text, showRestart) {
    if (statusEl) {
      statusEl.className = 'xr-webr-badge ' + cls;
      statusEl.textContent = text;
    }
    if (restartBtn) {
      restartBtn.hidden = !showRestart;
    }
  }

  async function importWebRModule() {
    const importer = window.__xrWebrImport || (u => import(u));
    const primary = window.XR_WEBR_URL || 'https://webr.r-wasm.org/v0.4.2/webr.mjs';
    try {
      return await importer(primary);
    } catch (_) {
      return importer('https://webr.r-wasm.org/latest/webr.mjs');
    }
  }

  async function ensureWebR() {
    if (!webRPromise) {
      setStatus('xr-webr-busy', 'WebR Worker: booting...', false);
      webRPromise = (async () => {
        const mod = await importWebRModule();
        const ch = (mod.ChannelType && mod.ChannelType.PostMessage != null)
          ? mod.ChannelType.PostMessage
          : 3;
        const webR = new mod.WebR({ channelType: ch });
        await webR.init();
        webRInstance = webR;
        setStatus('xr-webr-live', 'WebR Worker: isolated (postMessage)', true);
        return webR;
      })().catch(err => {
        webRPromise = null;
        webRInstance = null;
        setStatus('xr-webr-idle', 'WebR Worker: failed', false);
        throw err;
      });
    }
    return webRPromise;
  }

  async function syncPackageVfs(webR, pkgFiles) {
    if (!pkgFiles || pkgFiles.length === 0) return;
    const sig = pkgFiles.map(f => f.path + ':' + f.content.length + ':' + f.content).join('\n');
    if (sig === lastPkgSig) return;

    const dirs = new Set(['/tmp/ecoxr', '/tmp/ecoxr/R']);
    for (const f of pkgFiles) {
      const parts = f.path.split('/');
      let cur = '/tmp/ecoxr';
      for (let i = 0; i < parts.length - 1; i++) {
        cur += '/' + parts[i];
        dirs.add(cur);
      }
    }
    for (const d of dirs) {
      try { await webR.FS.mkdir(d); } catch (_) {}
    }
    for (const f of pkgFiles) {
      await webR.FS.writeFile('/tmp/ecoxr/' + f.path, encoder.encode(f.content));
    }
    for (const f of pkgFiles) {
      if (f.path.startsWith('R/') && (f.path.endsWith('.R') || f.path.endsWith('.r'))) {
        await webR.evalRVoid("sys.source('/tmp/ecoxr/" + f.path + "', envir = globalenv())");
      }
    }
    lastPkgSig = sig;
  }

  function extractLineText(item) {
    if (!item) return '';
    const d = item.data;
    if (typeof d === 'string') return d;
    if (d && typeof d.message === 'string') return d.message;
    return d == null ? '' : String(d);
  }

  function runInWebRWorker(delegation) {
    const task = execQueue.then(async () => {
      try {
        const webR = await ensureWebR();
        await syncPackageVfs(webR, delegation.package_pure_r || []);
        if (delegation.mode === 'repl_init') {
          return {
            stdout: 'WebR Worker ready (R session initialized with `ecoxr` Pure-R package).',
            stderr: '',
            images: [],
            enterRepl: true
          };
        }
        const shelter = await new webR.Shelter();
        try {
          const cap = await shelter.captureR(delegation.entry_pure_r || '', {
            withAutoprint: true,
            captureStreams: true,
            captureConditions: false,
            captureGraphics: { width: 540, height: 320, bg: '#ffffff' }
          });
          const outLines = [];
          const errLines = [];
          for (const item of (cap.output || [])) {
            const text = extractLineText(item);
            if (!text) continue;
            if (item.type === 'stdout') outLines.push(text);
            else errLines.push(text);
          }
          return {
            stdout: outLines.join('\n'),
            stderr: errLines.join('\n'),
            images: cap.images || [],
            enterRepl: false
          };
        } finally {
          try { await shelter.purge(); } catch (_) {}
        }
      } catch (err) {
        return {
          stdout: '',
          stderr: String(err && err.message ? err.message : err),
          images: [],
          enterRepl: false
        };
      }
    });
    execQueue = task.catch(() => {});
    return task;
  }

  async function restartWebRWorker() {
    if (webRInstance) {
      try { await webRInstance.close(); } catch (_) {}
    }
    webRPromise = null;
    webRInstance = null;
    lastPkgSig = null;
    setStatus('xr-webr-idle', 'WebR Worker: idle (lazy)', false);
    if (window.__xrTermLogInfo) {
      window.__xrTermLogInfo('WebR Worker terminated cleanly (will lazy-boot on next xr run / xr eval / xr repl).');
    }
  }

  if (restartBtn) {
    restartBtn.addEventListener('click', () => { restartWebRWorker(); });
  }

  window.xrRegisterRuntimeWorker(runInWebRWorker);
  window.__xrWebrController = { runInWebRWorker, restartWebRWorker };
})();
"##;
