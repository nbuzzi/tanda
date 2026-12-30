//! Sandboxed WebAssembly browser runtime for Tanda.
//!
//! Compiles to `wasm32-unknown-unknown` with zero OS, thread, or socket dependencies.
//! Provides a clean C-ABI (`tanda_alloc`, `tanda_free`, `tanda_check`, `tanda_run`, `tanda_call`)
//! returning packed `(ptr << 32) | len` pointers to UTF-8 JSON envelopes:
//! `{ ok, value, output, html?, error? }`.
use serde_json::{json, Value as Json};
use std::sync::Mutex;
use tanda_core::{Change, Effect, Error, Host, Need, Sources, Type, Value};
use tanda_vm::{Compiled, Limits, Machine};

/// Default deterministic limits inside the browser sandbox (no wall-clock `Instant` on wasm32).
fn sandbox_limits() -> Limits {
    Limits { seconds: None, items: 1_000_000, depth: 256, bytes: 16 << 20, steps: 10_000_000, stop: None, memory: None, workers: 0 }
}

/// In-memory host that blocks all external effects and captures `print` output.
#[derive(Default)]
struct WasmHost {
    output: Mutex<Vec<String>>,
}

impl WasmHost {
    fn take_output(&self) -> Vec<String> {
        self.output.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
    }
}

impl Host for WasmHost {
    fn call(&self, name: &str, _args: &[Value], _types: &[Type]) -> Result<Value, Error> {
        Err(Error::new("R011", format!("{name}: not available in the browser sandbox")))
    }

    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        for need in needs {
            if need.effect != Effect::None {
                return Err(Error::new("R011", format!("needs {} is not available in the browser sandbox", need.effect.word())));
            }
        }
        Ok(())
    }

    fn savepoint(&self) -> usize {
        0
    }

    fn rollback(&self, _savepoint: usize) -> Result<(), Error> {
        Ok(())
    }

    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }

    fn print(&self, line: &str) {
        if let Ok(mut out) = self.output.lock() {
            out.push(line.to_string());
        }
    }
}

fn check_program(source: &str) -> Result<tanda_core::hir::Program, Json> {
    let sources = Sources::new(source);
    let ast = match tanda_syntax::parse(source) {
        Ok(ast) => ast,
        Err(diags) => return Err(diags_error(&sources, &diags)),
    };
    tanda_check::check(&ast, source).map_err(|diags| diags_error(&sources, &diags))
}

fn diags_error(sources: &Sources, diags: &[tanda_core::Diag]) -> Json {
    let items: Vec<Json> = diags
        .iter()
        .map(|d| {
            let (line, col) = sources.place(d.span);
            json!({ "code": d.code, "line": line, "col": col, "msg": d.msg })
        })
        .collect();
    let first_code = diags.first().map_or("C000", |d| d.code);
    let first_msg = diags.first().map_or("invalid program", |d| d.msg.as_str());
    json!({
        "ok": false,
        "output": [],
        "error": { "code": first_code, "msg": first_msg, "diagnostics": items }
    })
}

fn runtime_error(err: &Error, output: Vec<String>) -> Json {
    json!({
        "ok": false,
        "output": output,
        "error": { "code": err.code, "msg": err.msg }
    })
}

fn value_response(value: &Value, output: Vec<String>) -> Json {
    let json_val = match tanda_std::to_json(value) {
        Ok(v) => v,
        Err(_) => Json::String(tanda_std::text(value)),
    };
    if tanda_std::ssr::is_html_node(value) {
        match tanda_std::ssr::render_node(value) {
            Ok(html) => json!({ "ok": true, "value": json_val, "output": output, "html": html }),
            Err(err) => runtime_error(&err, output),
        }
    } else {
        json!({ "ok": true, "value": json_val, "output": output })
    }
}

fn json_to_typed_value(json_val: &Json, ty: &Type) -> Result<Value, Error> {
    let text = serde_json::to_string(json_val).map_err(|e| Error::new("R004", e.to_string()))?;
    let Some(tanda_std::Lib::Pure(parse_json)) = tanda_std::lookup("str.json") else {
        return Err(Error::new("R004", "str.json builtin unavailable"));
    };
    parse_json(&[Value::str(text)], std::slice::from_ref(ty))
}

/// Checks Tanda source code and returns a JSON envelope.
pub fn check_source(source: &str) -> Json {
    match check_program(source) {
        Ok(hir) => {
            let funcs: Vec<String> = hir.funcs.iter().map(|f| f.name.clone()).collect();
            json!({ "ok": true, "value": { "functions": funcs }, "output": [] })
        }
        Err(err) => err,
    }
}

/// Type-checks and executes Tanda source code inside the sandboxed VM.
pub fn run_source(source: &str) -> Json {
    let hir = match check_program(source) {
        Ok(hir) => hir,
        Err(err) => return err,
    };
    let host = WasmHost::default();
    if let Err(err) = host.declare(&hir.needs) {
        return runtime_error(&err, host.take_output());
    }
    let limits = sandbox_limits();
    let result = tanda_vm::run(&hir, &host, &limits);
    let output = host.take_output();
    match result {
        Ok(value) => value_response(&value, output),
        Err(err) => runtime_error(&err, output),
    }
}

/// Type-checks Tanda source code and invokes a named function with JSON-encoded arguments.
pub fn call_source(source: &str, fn_name: &str, args_json: &str) -> Json {
    let hir = match check_program(source) {
        Ok(hir) => hir,
        Err(err) => return err,
    };
    let Some(func_idx) = hir.funcs.iter().position(|f| f.name == fn_name) else {
        return runtime_error(&Error::new("R002", format!("no function named {fn_name:?}")), vec![]);
    };
    let func_types = &hir.funcs[func_idx].types;
    let parsed: Json = match serde_json::from_str(if args_json.trim().is_empty() { "[]" } else { args_json }) {
        Ok(v) => v,
        Err(e) => return runtime_error(&Error::new("R004", format!("invalid JSON arguments: {e}")), vec![]),
    };
    let Some(raw_args) = parsed.as_array() else {
        return runtime_error(&Error::new("R004", "arguments must be a JSON array"), vec![]);
    };
    if raw_args.len() != func_types.len() {
        return runtime_error(
            &Error::new("R004", format!("{fn_name} expects {} argument(s), got {}", func_types.len(), raw_args.len())),
            vec![],
        );
    }
    let mut args = Vec::with_capacity(raw_args.len());
    for (raw, ty) in raw_args.iter().zip(func_types.iter()) {
        match json_to_typed_value(raw, ty) {
            Ok(v) => args.push(v),
            Err(err) => return runtime_error(&err, vec![]),
        }
    }
    let host = WasmHost::default();
    if let Err(err) = host.declare(&hir.needs) {
        return runtime_error(&err, host.take_output());
    }
    let compiled = match Compiled::new(&hir) {
        Ok(c) => c,
        Err(err) => return runtime_error(&err, host.take_output()),
    };
    let limits = sandbox_limits();
    let mut machine = Machine::default();
    let result = machine.call(&compiled, func_idx, args.into_iter(), &host, &limits);
    let output = host.take_output();
    match result {
        Ok(value) => value_response(&value, output),
        Err(err) => runtime_error(&err, output),
    }
}

/// Reads a UTF-8 slice from linear memory.
///
/// # Safety
/// Caller must pass a valid pointer and length allocated in this module's linear memory.
unsafe fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, Json> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err(json!({ "ok": false, "output": [], "error": { "code": "R004", "msg": "null input pointer" } }));
    }
    let bytes = std::slice::from_raw_parts(ptr, len);
    std::str::from_utf8(bytes)
        .map_err(|_| json!({ "ok": false, "output": [], "error": { "code": "R004", "msg": "input is not valid UTF-8" } }))
}

fn pack_json(value: &Json) -> u64 {
    let bytes = serde_json::to_vec(value)
        .unwrap_or_else(|_| br#"{"ok":false,"output":[],"error":{"code":"R004","msg":"serialize error"}}"#.to_vec());
    let len = bytes.len();
    let mut boxed = bytes.into_boxed_slice();
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    ((ptr as usize as u64) << 32) | (len as u64)
}

/// Allocates `len` bytes in WASM linear memory for host-to-guest input buffers.
#[no_mangle]
pub extern "C" fn tanda_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::dangling_mut();
    }
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Frees a buffer previously allocated by `tanda_alloc` or returned by `tanda_check`/`tanda_run`/`tanda_call`.
///
/// # Safety
/// `ptr` and `len` must match the allocation returned by this module.
#[no_mangle]
pub unsafe extern "C" fn tanda_free(ptr: *mut u8, len: usize) {
    if len == 0 || ptr.is_null() {
        return;
    }
    drop(Vec::from_raw_parts(ptr, len, len));
}

/// Type-checks Tanda source code and returns a packed `(ptr << 32) | len` JSON result.
///
/// # Safety
/// `src_ptr`/`src_len` must point to valid bytes in linear memory.
#[no_mangle]
pub unsafe extern "C" fn tanda_check(src_ptr: *const u8, src_len: usize) -> u64 {
    let src = match read_utf8(src_ptr, src_len) {
        Ok(s) => s,
        Err(err) => return pack_json(&err),
    };
    pack_json(&check_source(src))
}

/// Runs Tanda source code inside the sandbox and returns a packed `(ptr << 32) | len` JSON result.
///
/// # Safety
/// `src_ptr`/`src_len` must point to valid bytes in linear memory.
#[no_mangle]
pub unsafe extern "C" fn tanda_run(src_ptr: *const u8, src_len: usize) -> u64 {
    let src = match read_utf8(src_ptr, src_len) {
        Ok(s) => s,
        Err(err) => return pack_json(&err),
    };
    pack_json(&run_source(src))
}

/// Calls a named function inside Tanda source code with JSON-encoded arguments.
/// Returns a packed `(ptr << 32) | len` JSON result.
///
/// # Safety
/// All pointer/length pairs must point to valid bytes in linear memory.
#[no_mangle]
pub unsafe extern "C" fn tanda_call(
    src_ptr: *const u8,
    src_len: usize,
    fn_ptr: *const u8,
    fn_len: usize,
    args_ptr: *const u8,
    args_len: usize,
) -> u64 {
    let src = match read_utf8(src_ptr, src_len) {
        Ok(s) => s,
        Err(err) => return pack_json(&err),
    };
    let name = match read_utf8(fn_ptr, fn_len) {
        Ok(s) => s,
        Err(err) => return pack_json(&err),
    };
    let args = match read_utf8(args_ptr, args_len) {
        Ok(s) => s,
        Err(err) => return pack_json(&err),
    };
    pack_json(&call_source(src, name, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_runs_and_captures_print() {
        let ok = check_source("fn add(a: Int, b: Int) -> Int { a + b }");
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["value"]["functions"], json!(["add"]));

        let bad = check_source("let x: Int = \"nope\";");
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["error"]["code"], "C023");

        let ran = run_source("print(\"hi\"); [1, 2, 3].sum()");
        assert_eq!(ran["ok"], true);
        assert_eq!(ran["value"], 6);
        assert_eq!(ran["output"], json!(["hi"]));
    }

    #[test]
    fn calls_function_and_renders_html_node() {
        let src = r#"
fn view(count: Int) -> HtmlNode {
  el("div", {"class": "counter"}, [
    el("span", {:}, [text(f"{count}")]),
    el("button", {"data-tanda-click": "inc"}, [text("+1")])
  ])
}
fn inc(count: Int) -> Int { count + 1 }
"#;
        let res = call_source(src, "view", "[41]");
        assert_eq!(res["ok"], true, "{res}");
        assert_eq!(res["html"], "<div class=\"counter\"><span>41</span><button data-tanda-click=\"inc\">+1</button></div>");
        let next = call_source(src, "inc", "[41]");
        assert_eq!(next["ok"], true);
        assert_eq!(next["value"], 42);
    }

    #[test]
    fn blocks_host_effects_in_sandbox() {
        let res = run_source("needs write\nwrite(\"a.txt\", \"x\")");
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "R011");

        let res = run_source("read(\"secret.txt\")");
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "R011");
    }

    #[test]
    fn rejects_invalid_html_tag_with_r001() {
        let res = run_source("render_html(el(\"bad tag\", {:}, []))");
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "R001");
    }

    #[test]
    fn handles_xss_and_utf8_in_wasm_call() {
        let res = call_source("fn greet(s: Str) -> HtmlNode { el(\"p\", {:}, [text(s)]) }", "greet", r#"["<img src=x> café"]"#);
        assert_eq!(res["ok"], true, "{res}");
        assert_eq!(res["html"], "<p>&lt;img src=x&gt; café</p>");
    }
}
