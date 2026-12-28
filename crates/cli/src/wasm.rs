//! `tanda wasm <file.tanda> -o <out_dir> [--runtime <path>]`: checks a program and emits a browser bundle.
use crate::args::Settings;
use crate::output;
use crate::run::{self, Script};
use std::path::{Path, PathBuf};
use tanda_core::{Sources, Span};

const BROWSER_JS: &str = r#"// Tanda browser WebAssembly SDK (ESM)
const encoder = new TextEncoder();
const decoder = new TextDecoder();

export async function loadTanda(wasmUrl = "./tanda.wasm") {
  const response = await fetch(wasmUrl);
  if (!response.ok) {
    throw new Error(`failed to load ${wasmUrl}: HTTP ${response.status}`);
  }
  const bytes = await response.arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const exports = instance.exports;
  const memory = exports.memory;

  function allocString(text) {
    const data = encoder.encode(String(text));
    const ptr = exports.tanda_alloc(data.length);
    if (data.length > 0) {
      new Uint8Array(memory.buffer, ptr, data.length).set(data);
    }
    return [ptr, data.length];
  }

  function unpack(raw) {
    const u = BigInt.asUintN(64, raw);
    const ptr = Number(u >> 32n);
    const len = Number(u & 0xffffffffn);
    const copy = len > 0 ? new Uint8Array(memory.buffer, ptr, len).slice() : new Uint8Array(0);
    exports.tanda_free(ptr, len);
    return JSON.parse(decoder.decode(copy));
  }

  function check(source) {
    const [sp, sl] = allocString(source);
    try {
      return unpack(exports.tanda_check(sp, sl));
    } finally {
      exports.tanda_free(sp, sl);
    }
  }

  function run(source) {
    const [sp, sl] = allocString(source);
    try {
      return unpack(exports.tanda_run(sp, sl));
    } finally {
      exports.tanda_free(sp, sl);
    }
  }

  function call(source, fnName, args = []) {
    const [sp, sl] = allocString(source);
    const [fp, fl] = allocString(fnName);
    const [ap, al] = allocString(JSON.stringify(args));
    try {
      return unpack(exports.tanda_call(sp, sl, fp, fl, ap, al));
    } finally {
      exports.tanda_free(sp, sl);
      exports.tanda_free(fp, fl);
      exports.tanda_free(ap, al);
    }
  }

  function mount(el, source, fnName = "view", initialState = 0) {
    if (!el) throw new Error("mount target element is required");
    let state = initialState;

    function showResult(res) {
      if (!res.ok) {
        const msg = res.error ? `${res.error.code} ${res.error.msg}` : "Tanda error";
        throw new Error(msg);
      }
      if (typeof res.html === "string") {
        el.innerHTML = res.html;
      } else if (typeof res.value === "string") {
        el.textContent = res.value;
      } else {
        el.textContent = JSON.stringify(res.value);
      }
    }

    function render() {
      const res = call(source, fnName, [state]);
      showResult(res);
      return res;
    }

    function dispatch(action, args) {
      const res = call(source, action, args);
      if (!res.ok) {
        const msg = res.error ? `${res.error.code} ${res.error.msg}` : "Tanda error";
        throw new Error(msg);
      }
      if (typeof res.html === "string") {
        el.innerHTML = res.html;
      } else {
        state = res.value;
        render();
      }
    }

    el.addEventListener("click", (event) => {
      const target = event.target && event.target.closest("[data-tanda-click]");
      if (!target || !el.contains(target)) return;
      const action = target.getAttribute("data-tanda-click");
      if (!action) return;
      event.preventDefault();
      dispatch(action, [state]);
    });

    el.addEventListener("input", (event) => {
      const target = event.target && event.target.closest("[data-tanda-input]");
      if (!target || !el.contains(target)) return;
      const action = target.getAttribute("data-tanda-input");
      if (!action) return;
      dispatch(action, [state, String(target.value ?? "")]);
    });

    render();
    return {
      getState: () => state,
      setState: (next) => {
        state = next;
        return render();
      },
      render,
    };
  }

  return { check, run, call, mount };
}
"#;

const INDEX_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <link rel="icon" href="data:,">
  <title>Tanda WebAssembly App</title>
  <style>
    :root { color-scheme: light dark; --bg: #f6f7f9; --card: #fff; --fg: #181b20; --muted: #5c6573; --border: #d8dde6; --accent: #2563eb; --accent-fg: #fff; --btn: #eef1f6; }
    @media (prefers-color-scheme: dark) {
      :root { --bg: #0f1217; --card: #171b22; --fg: #eef1f6; --muted: #9aa3b2; --border: #2a313c; --accent: #3b82f6; --accent-fg: #fff; --btn: #232934; }
    }
    * { box-sizing: border-box; }
    body { margin: 0; padding: 2rem 1rem; font: 16px/1.5 system-ui, -apple-system, Segoe UI, Roboto, sans-serif; background: var(--bg); color: var(--fg); }
    main { max-width: 640px; margin: 0 auto; display: flex; flex-direction: column; gap: 1rem; }
    .card { background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 1.5rem; display: flex; flex-direction: column; gap: 1rem; }
    .row { display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap; }
    .count { font-size: 2.25rem; font-weight: 700; font-variant-numeric: tabular-nums; min-width: 2.5ch; text-align: center; }
    button { appearance: none; border: 1px solid var(--border); background: var(--btn); color: var(--fg); border-radius: 8px; padding: 0.45rem 0.9rem; font: inherit; font-weight: 500; cursor: pointer; }
    button.primary { background: var(--accent); border-color: var(--accent); color: var(--accent-fg); }
    .muted { color: var(--muted); font-size: 0.9rem; }
    pre.err { color: #ef4444; white-space: pre-wrap; }
  </style>
</head>
<body>
  <main id="app"><p class="muted">Loading Tanda WebAssembly runtime…</p></main>
  <script type="module">
    import { loadTanda } from "./tanda-browser.js";
    const root = document.getElementById("app");
    try {
      const [tanda, source] = await Promise.all([
        loadTanda("./tanda.wasm"),
        fetch("./app.tanda").then((r) => {
          if (!r.ok) throw new Error(`failed to load app.tanda: HTTP ${r.status}`);
          return r.text();
        }),
      ]);
      const checked = tanda.check(source);
      if (!checked.ok) {
        throw new Error(`${checked.error.code} ${checked.error.msg}`);
      }
      const fns = (checked.value && checked.value.functions) || [];
      if (fns.includes("view")) {
        tanda.mount(root, source, "view", 0);
      } else if (fns.includes("render")) {
        tanda.mount(root, source, "render", 0);
      } else {
        const res = tanda.run(source);
        if (!res.ok) throw new Error(`${res.error.code} ${res.error.msg}`);
        if (typeof res.html === "string") {
          root.innerHTML = res.html;
        } else {
          root.textContent = JSON.stringify(res.value, null, 2);
        }
      }
    } catch (err) {
      const pre = document.createElement("pre");
      pre.className = "err";
      pre.textContent = String(err);
      root.replaceChildren(pre);
    }
  </script>
</body>
</html>
"#;

pub fn resolve_runtime(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        if path.is_file() {
            return Ok(path.to_path_buf());
        }
        return Err(format!("wasm runtime not found at {}", path.display()));
    }
    if let Ok(env_path) = std::env::var("TANDA_WASM") {
        let path = PathBuf::from(&env_path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!("TANDA_WASM runtime not found at {}", path.display()));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ["tanda.wasm", "tanda_wasm.wasm"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    Err("could not find tanda.wasm; pass --runtime PATH, set TANDA_WASM, or place tanda.wasm beside tanda".into())
}

/// Checks `file`, copies the runtime `.wasm`, and writes `app.tanda`, `tanda-browser.js`, and `index.html` into `out`.
/// Returns `Ok(0)` on success, `Ok(2)` when the program fails checking, or `Err((exit_code, msg))`.
pub fn bundle(file: &Path, out: &Path, runtime: Option<&Path>, set: &Settings) -> Result<(i32, Option<String>), (i32, String)> {
    let bytes = std::fs::read(file).map_err(|e| (2, format!("{}: {e}", file.display())))?;
    let text = String::from_utf8(bytes).map_err(|_| (2, "the program is not UTF-8 text".to_string()))?;
    let text = text.strip_prefix('\u{feff}').map(String::from).unwrap_or(text);
    let script = Script { text: text.clone(), file: Some(file.to_path_buf()), pack: None };

    let broken = |panic| vec![tanda_core::Diag::new("P000", Span::default(), format!("error inside of tanda: {panic}"))];
    let mut sources = Sources::new(script.text.clone());
    let diags = run::guarded(|| run::check(&mut sources, &script, set).err().unwrap_or_default()).unwrap_or_else(broken);
    if !diags.is_empty() {
        let failure = run::problems(diags, &sources);
        return Ok((2, Some(output::failed(&failure))));
    }

    let wasm_src = resolve_runtime(runtime).map_err(|msg| (1, msg))?;
    std::fs::create_dir_all(out).map_err(|e| (1, format!("{}: {e}", out.display())))?;
    std::fs::write(out.join("app.tanda"), text.as_bytes()).map_err(|e| (1, format!("app.tanda: {e}")))?;
    std::fs::copy(&wasm_src, out.join("tanda.wasm")).map_err(|e| (1, format!("tanda.wasm: {e}")))?;
    std::fs::write(out.join("tanda-browser.js"), BROWSER_JS.as_bytes()).map_err(|e| (1, format!("tanda-browser.js: {e}")))?;
    std::fs::write(out.join("index.html"), INDEX_HTML.as_bytes()).map_err(|e| (1, format!("index.html: {e}")))?;
    Ok((0, None))
}
