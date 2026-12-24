use std::fs;

use xr_doc::{MarkdownRenderOpts, build_site, render_markdown};

#[test]
fn package_site_builds_trilingual_playground_when_wasm_present() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("pkg");
    fs::create_dir_all(pkg.join("R")).expect("mkdir R");
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: pgdemo\nType: Package\nTitle: PG Demo\nVersion: 0.1.0\nAuthor: Demo Author\nMaintainer: Demo Author <demo@example.org>\nDescription: Demo.\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .expect("write DESCRIPTION");
    fs::write(
        pkg.join("R/fn.R"),
        "#' Add\n#' @export\nadd_one <- function(x) x + 1\n",
    )
    .expect("write R");
    let fake_wasm = tmp.path().join("fake.wasm");
    fs::write(&fake_wasm, b"\0asm\x01\0\0\0").expect("write wasm");
    unsafe {
        std::env::set_var("XR_WASM_PATH", &fake_wasm);
    }

    let out = tmp.path().join("site");
    let rep = build_site(&pkg, &out, false).expect("build_site");
    unsafe {
        std::env::remove_var("XR_WASM_PATH");
    }
    assert!(rep.pages_written > 0);
    assert!(out.join("assets/xr_wasm.wasm").is_file());
    assert!(out.join("assets/xrsite-playground.js").is_file());
    assert!(out.join("playground/index.html").is_file());
    assert!(out.join("es/playground/index.html").is_file());
    assert!(out.join("pt/playground/index.html").is_file());

    let es_pg = fs::read_to_string(out.join("es/playground/index.html")).expect("read es pg");
    assert!(es_pg.contains("Playground Web de Extended R"));
    assert!(es_pg.contains("xr-pg-presets"));
    assert!(es_pg.contains("id=\"xr-pg-run\""));
    assert!(es_pg.contains("Ejecutar R (WebR)"));
    assert!(es_pg.contains("id=\"xr-term-shell\""));
    assert!(es_pg.contains("id=\"xr-term-input\""));
    assert!(es_pg.contains("id=\"xr-webr-status\""));
    assert!(es_pg.contains("id=\"xr-webr-restart\""));
    assert!(es_pg.contains("Mini-Terminal WASM de xr"));

    let js = fs::read_to_string(out.join("assets/xrsite-playground.js")).expect("read js");
    assert!(js.contains("xr_wasm_term_run"));
    assert!(js.contains("xrRegisterRuntimeWorker"));
    assert!(js.contains("ChannelType"));
    assert!(js.contains("PostMessage"));
    assert!(js.contains("captureR"));
    let css = fs::read_to_string(out.join("assets/xrsite.css")).expect("read css");
    assert!(css.contains(".xr-term-shell"));
    assert!(css.contains(".xr-term-canvas"));
}

#[test]
fn dual_code_cards_include_live_and_playground_buttons() {
    let md = "```xr\nx <: Numeric!finite <- 1.0\n```\n";
    let rendered = render_markdown(md, &MarkdownRenderOpts::with_dual_tabs());
    assert!(rendered.html.contains("data-live-toggle"));
    assert!(rendered.html.contains("data-open-pg"));
    assert!(rendered.html.contains("data-copy-code"));
}

#[test]
fn homepage_hero_places_live_playground_before_readme_heading() {
    let ui = xr_doc::Locale::En.strings();
    let hero = xr_doc::site_playground::render_home_hero_playground(xr_doc::Locale::En, true, ui);
    assert!(hero.contains("xr-hero-pg"));
    assert!(hero.contains("id=\"xr-playground-app\""));
    assert!(hero.contains("id=\"xr-pg-run\""));
    assert!(hero.contains("id=\"xr-term-shell\""));
    assert!(hero.contains("id=\"xr-term-input\""));
    assert!(hero.contains("id=\"xr-webr-status\""));
    assert!(hero.contains("data-preset-idx=\"4\""));
}

#[test]
fn nodejs_verifies_lazy_webr_postmessage_worker_bridge_and_static_gate() {
    let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/wasm32-unknown-unknown/release/xr_wasm.wasm");
    if !wasm_path.is_file()
        || std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
    {
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let bridge_path = tmp.path().join("webr_bridge.js");
    fs::write(&bridge_path, xr_doc::site_webr::WEBR_BRIDGE_JS).expect("write bridge js");

    let harness = r#"
const fs = require('fs');
const vm = require('vm');
const wasmBytes = fs.readFileSync(process.argv[1]);
const bridgeJs = fs.readFileSync(process.argv[2], 'utf8');

(async () => {
  const { instance } = await WebAssembly.instantiate(wasmBytes, {});
  const exp = instance.exports;
  const enc = new TextEncoder();
  const dec = new TextDecoder();

  function termCall(req) {
    const bytes = enc.encode(JSON.stringify(req));
    const ptr = exp.xr_wasm_alloc(bytes.length);
    new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes);
    const outLen = exp.xr_wasm_term_run(ptr, bytes.length);
    exp.xr_wasm_free(ptr, bytes.length);
    const outPtr = exp.xr_wasm_result_ptr();
    return JSON.parse(dec.decode(new Uint8Array(exp.memory.buffer, outPtr, outLen)));
  }

  let registeredHandler = null;
  let webrImports = 0;
  let webrClosed = 0;
  const vfs = new Map();
  const sourced = [];
  const captured = [];
  let purged = 0;

  const statusEl = { className: '', textContent: '' };
  const restartBtn = { hidden: true, addEventListener: () => {} };
  const windowObj = {
    xrRegisterRuntimeWorker(fn) { registeredHandler = fn; },
    __xrWebrImport: async () => {
      webrImports += 1;
      return {
        ChannelType: { PostMessage: 3 },
        WebR: class {
          constructor(opts) { this.opts = opts; }
          async init() {
            if (this.opts.channelType !== 3) throw new Error('Expected ChannelType.PostMessage');
          }
          FS = {
            async mkdir() {},
            async writeFile(p, bytes) { vfs.set(p, dec.decode(bytes)); }
          };
          async evalRVoid(code) { sourced.push(code); }
          Shelter = class {
            async captureR(code, opts) {
              captured.push({ code, opts });
              return {
                output: [{ type: 'stdout', data: '[1] 15.1066 47.4193' }],
                images: [{ width: 540, height: 320 }]
              };
            }
            async purge() { purged += 1; }
          };
          async close() { webrClosed += 1; }
        }
      };
    }
  };
  const ctx = vm.createContext({
    window: windowObj,
    document: {
      getElementById(id) {
        if (id === 'xr-webr-status') return statusEl;
        if (id === 'xr-webr-restart') return restartBtn;
        return null;
      }
    },
    TextEncoder,
    TextDecoder,
    console
  });
  vm.runInContext(bridgeJs, ctx);
  if (webrImports !== 0 || typeof registeredHandler !== 'function') {
    throw new Error('WebR must stay lazy until first execution');
  }

  // 1. Static check error must block WebR execution
  const bad = termCall({ op: 'exec', command: 'xr eval "fit_niche_par(c(0, 0))$convergenc"' });
  if (bad.ok || bad.delegate_runtime !== null || webrImports !== 0) {
    throw new Error('Static error should block WebR execution');
  }

  // 2. Valid xr eval delegates to lazy PostMessage WebR Worker + syncs synthesized stopifnot contracts
  const good = termCall({ op: 'exec', command: 'xr eval "ricker_step(c(12, 45), 0.35, 100)"' });
  if (!good.ok || !good.delegate_runtime) throw new Error('Expected delegate_runtime');
  const res = await registeredHandler(good.delegate_runtime);
  if (webrImports !== 1 || purged !== 1 || !res.stdout.includes('15.1066') || res.images.length !== 1) {
    throw new Error('Unexpected WebR execution result: ' + JSON.stringify(res));
  }
  const modelR = vfs.get('/tmp/ecoxr/R/model.R') || '';
  if (!modelR.includes('stopifnot(') || sourced.length < 2) {
    throw new Error('Expected Pure-R contract-guarded package synced to WebR VFS');
  }
  await windowObj.__xrWebrController.restartWebRWorker();
  if (webrClosed !== 1 || !restartBtn.hidden) {
    throw new Error('Expected restartWebRWorker to close WebR Worker');
  }
  console.log('WEBR_BRIDGE_NODE_OK');
})();
"#;

    let out = std::process::Command::new("node")
        .arg("-e")
        .arg(harness)
        .arg(&wasm_path)
        .arg(&bridge_path)
        .output()
        .expect("run node");
    assert!(
        out.status.success(),
        "node webr bridge test failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("WEBR_BRIDGE_NODE_OK"), "stdout: {stdout}");
}
