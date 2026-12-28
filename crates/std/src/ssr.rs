//! Server-side HTML component builders and renderer: `el`, `text`, `fragment`, `render_html`, `http_page`.
use crate::web::{content_type, response_record};
use crate::{arg, list, map, room, string, wrong, Lib, Table};
use std::sync::{Arc, OnceLock};
use tanda_core::value::{too_deep, Key, Map, Record, MAX_LEVELS};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("el", Lib::Pure(|a, _| build_el(string(a, 0)?, map(a, 1)?, list(a, 2)?))),
    ("text", Lib::Pure(|a, _| Ok(build_text(string(a, 0)?)))),
    ("fragment", Lib::Pure(|a, _| build_fragment(list(a, 0)?))),
    ("render_html", Lib::Pure(|a, _| render_node(arg(a, 0)?).map(Value::str))),
    ("http_page", Lib::Pure(|a, _| http_page(string(a, 0)?, arg(a, 1)?))),
];

const VOID_TAGS: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

const PAGE_CSS: &str = "\
:root{color-scheme:light dark;--bg:#f6f7f9;--card:#fff;--fg:#181b20;--muted:#5c6573;--border:#d8dde6;--accent:#2563eb;--accent-fg:#fff;--btn:#eef1f6;--btn-fg:#181b20}\
@media(prefers-color-scheme:dark){:root{--bg:#0f1217;--card:#171b22;--fg:#eef1f6;--muted:#9aa3b2;--border:#2a313c;--accent:#3b82f6;--accent-fg:#fff;--btn:#232934;--btn-fg:#eef1f6}}\
*{box-sizing:border-box}\
body{margin:0;padding:2rem 1rem;font:16px/1.5 system-ui,-apple-system,Segoe UI,Roboto,sans-serif;background:var(--bg);color:var(--fg)}\
main,.container{max-width:720px;margin:0 auto;display:flex;flex-direction:column;gap:1rem}\
h1,h2,h3{margin:0;line-height:1.2}\
p{margin:0;color:var(--muted)}\
.card{background:var(--card);border:1px solid var(--border);border-radius:12px;padding:1.25rem;display:flex;flex-direction:column;gap:.85rem;box-shadow:0 1px 2px rgba(0,0,0,.04)}\
.row{display:flex;align-items:center;gap:.5rem;flex-wrap:wrap}\
.count{font-size:2rem;font-weight:700;font-variant-numeric:tabular-nums;min-width:2.5ch;text-align:center}\
button,.btn{appearance:none;border:1px solid var(--border);background:var(--btn);color:var(--btn-fg);border-radius:8px;padding:.45rem .85rem;font:inherit;font-weight:500;cursor:pointer}\
button:hover,.btn:hover{filter:brightness(.96)}\
button.primary,.btn.primary{background:var(--accent);border-color:var(--accent);color:var(--accent-fg)}\
input[type=text],input:not([type]){flex:1;min-width:180px;border:1px solid var(--border);background:var(--card);color:var(--fg);border-radius:8px;padding:.45rem .7rem;font:inherit}\
ul.list{list-style:none;margin:0;padding:0;display:flex;flex-direction:column;gap:.4rem}\
ul.list li{display:flex;align-items:center;justify-content:space-between;gap:.5rem;padding:.5rem .75rem;border:1px solid var(--border);border-radius:8px}\
.badge{font-size:.75rem;padding:.15rem .5rem;border-radius:999px;background:var(--btn);color:var(--muted)}";

const PROGRESSIVE_JS: &str = r#"(function(){
function swap(target,html){
  var t=document.createElement('template');
  t.innerHTML=html.trim();
  var f=t.content.firstElementChild;
  if(f&&((target.id&&f.id===target.id)||(target.hasAttribute('data-tanda-island')&&f.getAttribute('data-tanda-island')===target.getAttribute('data-tanda-island')))){
    target.replaceWith(t.content);
  }else{
    target.innerHTML=html;
  }
}
function findTarget(el){
  var sel=el.getAttribute('data-tanda-target');
  if(sel){var t=document.querySelector(sel);if(t)return t;}
  return el.closest('[data-tanda-island]')||document.body;
}
function send(el,action,payload){
  var target=findTarget(el);
  fetch(action,{
    method:'POST',
    headers:{'Content-Type':'application/json','X-Tanda-Action':'1'},
    body:JSON.stringify(payload)
  }).then(function(r){
    if(!r.ok)throw new Error('HTTP '+r.status);
    return r.text();
  }).then(function(html){
    swap(target,html);
  }).catch(function(err){
    if(console&&console.error)console.error('tanda action failed:',err);
  });
}
document.addEventListener('click',function(e){
  var el=e.target&&e.target.closest('[data-tanda-action]');
  if(!el)return;
  var ev=el.getAttribute('data-tanda-event')||'click';
  if(ev!=='click'||el.tagName==='FORM')return;
  e.preventDefault();
  var payload={};
  for(var k in el.dataset){
    if(k!=='tandaAction'&&k!=='tandaEvent'&&k!=='tandaTarget')payload[k]=el.dataset[k];
  }
  send(el,el.getAttribute('data-tanda-action'),payload);
});
document.addEventListener('submit',function(e){
  var form=e.target&&e.target.closest('form[data-tanda-action],form[action]');
  if(!form)return;
  var action=form.getAttribute('data-tanda-action');
  var ev=form.getAttribute('data-tanda-event')||'submit';
  if(!action||ev!=='submit')return;
  e.preventDefault();
  var payload={};
  var fd=new FormData(form,e.submitter);
  fd.forEach(function(v,k){payload[k]=String(v);});
  send(form,action,payload);
});
})();"#;

pub(crate) fn html_node_record(node: Value) -> Value {
    type Shape = (Arc<str>, Arc<[Arc<str>]>);
    static NAMES: OnceLock<Shape> = OnceLock::new();
    let (label, names) = NAMES
        .get_or_init(|| {
            let names: Arc<[Arc<str>]> = match tanda_core::types::record("HtmlNode") {
                Some(tanda_core::Type::Record(shape)) => shape.fields.iter().map(|(n, _)| n.clone()).collect(),
                _ => Arc::from([]),
            };
            (Arc::from("HtmlNode"), names)
        })
        .clone();
    Value::Record(Arc::new(Record { name: Some(label), names, fields: vec![node] }))
}

/// Returns true when `value` is an `HtmlNode` record.
pub fn is_html_node(value: &Value) -> bool {
    matches!(value, Value::Record(rec) if rec.name.as_deref() == Some("HtmlNode") && rec.fields.len() == 1)
}

fn unwrap_node(value: &Value) -> Result<&Value, Error> {
    match value {
        Value::Record(rec) if rec.name.as_deref() == Some("HtmlNode") && rec.fields.len() == 1 => Ok(&rec.fields[0]),
        other => Err(wrong("HtmlNode", Some(other))),
    }
}

/// The text of a node that a view has written
pub(crate) fn plain_node(value: &Value) -> Option<Value> {
    unwrap_node(value).ok().filter(|node| matches!(node, Value::Str(_))).cloned()
}

fn build_el(tag: &str, attrs: &Arc<Map>, children: &Arc<Vec<Value>>) -> Result<Value, Error> {
    let mut attr_map = Map::default();
    for (k, v) in attrs.iter() {
        let (Value::Str(key), Value::Str(val)) = (&k.0, v) else {
            return Err(wrong("a {Str: Str} attribute map", Some(v)));
        };
        attr_map.insert(Key(Value::Str(key.clone())), Value::Str(val.clone()));
    }
    let mut child_nodes = Vec::with_capacity(children.len());
    for child in children.iter() {
        child_nodes.push(unwrap_node(child)?.clone());
    }
    let mut obj = Map::default();
    obj.insert(Key(Value::str("t")), Value::str("el"));
    obj.insert(Key(Value::str("tag")), Value::str(tag));
    obj.insert(Key(Value::str("attrs")), Value::Map(Arc::new(attr_map)));
    obj.insert(Key(Value::str("children")), Value::list(child_nodes));
    Ok(html_node_record(Value::Map(Arc::new(obj))))
}

fn build_text(content: &str) -> Value {
    let mut obj = Map::default();
    obj.insert(Key(Value::str("t")), Value::str("text"));
    obj.insert(Key(Value::str("v")), Value::str(escape_html(content)));
    obj.insert(Key(Value::str("escaped")), Value::Bool(true));
    html_node_record(Value::Map(Arc::new(obj)))
}

fn build_fragment(children: &Arc<Vec<Value>>) -> Result<Value, Error> {
    let mut child_nodes = Vec::with_capacity(children.len());
    for child in children.iter() {
        child_nodes.push(unwrap_node(child)?.clone());
    }
    let mut obj = Map::default();
    obj.insert(Key(Value::str("t")), Value::str("frag"));
    obj.insert(Key(Value::str("children")), Value::list(child_nodes));
    Ok(html_node_record(Value::Map(Arc::new(obj))))
}

/// Escapes `&`, `<`, `>`, `"`, and `'` for safe HTML text and attributes.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn push_escaped(out: &mut String, input: &str) {
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
}

fn is_valid_tag(tag: &str) -> bool {
    let mut bytes = tag.bytes();
    let Some(first) = bytes.next() else { return false };
    first.is_ascii_alphabetic() && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_void_tag(tag: &str) -> bool {
    VOID_TAGS.iter().any(|v| v.eq_ignore_ascii_case(tag))
}

fn map_get<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
    map.get(&Key(Value::str(key)))
}

/// Renders an `HtmlNode` value into a safe HTML string.
pub fn render_node(value: &Value) -> Result<String, Error> {
    let inner = unwrap_node(value)?;
    let mut out = String::new();
    render_inner(inner, &mut out, 0)?;
    room(out.len())?;
    Ok(out)
}

fn render_inner(node: &Value, out: &mut String, depth: usize) -> Result<(), Error> {
    if depth >= MAX_LEVELS {
        return Err(Error::new("R004", too_deep()));
    }
    // A view has written it already, with every value escaped.
    if let Value::Str(html) = node {
        out.push_str(html);
        return room(out.len());
    }
    let Value::Map(obj) = node else {
        return Err(Error::new("R004", "invalid HtmlNode payload: expected map"));
    };
    let kind = match map_get(obj, "t") {
        Some(Value::Str(s)) => s.as_ref(),
        _ => return Err(Error::new("R004", "invalid HtmlNode payload: missing type field \"t\"")),
    };
    match kind {
        "text" => {
            let text = match map_get(obj, "v") {
                Some(Value::Str(s)) => s.as_ref(),
                _ => return Err(Error::new("R004", "invalid text HtmlNode: missing string field \"v\"")),
            };
            let escaped = matches!(map_get(obj, "escaped"), Some(Value::Bool(true)));
            if escaped {
                out.push_str(text);
            } else {
                push_escaped(out, text);
            }
            room(out.len())
        }
        "frag" => {
            let Some(Value::List(children)) = map_get(obj, "children") else {
                return Err(Error::new("R004", "invalid fragment HtmlNode: missing list field \"children\""));
            };
            for child in children.iter() {
                render_inner(child, out, depth + 1)?;
            }
            Ok(())
        }
        "el" => {
            let tag = match map_get(obj, "tag") {
                Some(Value::Str(s)) => s.as_ref(),
                _ => return Err(Error::new("R004", "invalid element HtmlNode: missing string field \"tag\"")),
            };
            if !is_valid_tag(tag) {
                return Err(Error::new("R001", format!("invalid HTML tag name: {tag:?}")));
            }
            out.push('<');
            out.push_str(tag);
            if let Some(Value::Map(attrs)) = map_get(obj, "attrs") {
                for (k, v) in attrs.iter() {
                    let (Value::Str(name), Value::Str(val)) = (&k.0, v) else {
                        return Err(Error::new("R004", "HTML attribute names and values must be Str"));
                    };
                    if let Some(event) = name.strip_prefix("on:").filter(|ev| !ev.is_empty()) {
                        out.push_str(" data-tanda-action=\"");
                        push_escaped(out, val);
                        out.push_str("\" data-tanda-event=\"");
                        push_escaped(out, event);
                        out.push('"');
                    } else {
                        out.push(' ');
                        push_escaped(out, name);
                        out.push_str("=\"");
                        push_escaped(out, val);
                        out.push('"');
                    }
                }
                if tag.eq_ignore_ascii_case("form") {
                    plain_form(attrs, out);
                }
            }
            out.push('>');
            if is_void_tag(tag) {
                return room(out.len());
            }
            if let Some(Value::List(children)) = map_get(obj, "children") {
                for child in children.iter() {
                    render_inner(child, out, depth + 1)?;
                }
            }
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
            room(out.len())
        }
        other => Err(Error::new("R004", format!("unknown HtmlNode kind: {other:?}"))),
    }
}

/// A form with `on:submit` works without JavaScript too: the browser sends it to the same place.
fn plain_form(attrs: &Map, out: &mut String) {
    let Some(Value::Str(to)) = map_get(attrs, "on:submit") else { return };
    if map_get(attrs, "action").is_none() {
        out.push_str(" action=\"");
        push_escaped(out, to);
        out.push('"');
    }
    if map_get(attrs, "method").is_none() {
        out.push_str(" method=\"post\"");
    }
}

/// Is this node the whole document, `el("html", ...)` or a view that begins with it?
fn is_document(node: &Value) -> bool {
    let obj = match unwrap_node(node) {
        Ok(Value::Map(obj)) => obj,
        Ok(Value::Str(html)) => return has_doctype(html) || begins(html, "<html>") || begins(html, "<html "),
        _ => return false,
    };
    matches!(map_get(obj, "tag"), Some(Value::Str(tag)) if tag.eq_ignore_ascii_case("html"))
}

fn begins(html: &str, with: &str) -> bool {
    let html = html.trim_start().as_bytes();
    html.len() >= with.len() && html[..with.len()].eq_ignore_ascii_case(with.as_bytes())
}

fn has_doctype(html: &str) -> bool {
    begins(html, "<!doctype")
}

/// Renders a complete HTML5 document string with minimal dark/light CSS and progressive enhancement JS.
pub fn render_page_html(title: &str, body: &Value) -> Result<String, Error> {
    let rendered = render_node(body)?;
    if is_document(body) {
        // The program decides about all of it. Only the script for actions is added, at the end of the body.
        let at = rendered.rfind("</body>").or_else(|| rendered.rfind("</html>")).unwrap_or(rendered.len());
        let doctype = if has_doctype(&rendered) { "" } else { "<!DOCTYPE html>" };
        let out = [doctype, &rendered[..at], "<script>", PROGRESSIVE_JS, "</script>", &rendered[at..]].concat();
        room(out.len())?;
        return Ok(out);
    }
    let mut out = String::with_capacity(rendered.len() + PAGE_CSS.len() + PROGRESSIVE_JS.len() + 256);
    out.push_str("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><link rel=\"icon\" href=\"data:,\"><title>");
    push_escaped(&mut out, title);
    out.push_str("</title><style>");
    out.push_str(PAGE_CSS);
    out.push_str("</style></head><body>");
    out.push_str(&rendered);
    out.push_str("<script>");
    out.push_str(PROGRESSIVE_JS);
    out.push_str("</script></body></html>");
    room(out.len())?;
    Ok(out)
}

fn http_page(title: &str, body: &Value) -> Result<Value, Error> {
    let html = render_page_html(title, body)?;
    Ok(response_record(200, html, content_type("text/html; charset=utf-8")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs(pairs: &[(&str, &str)]) -> Arc<Map> {
        let mut m = Map::default();
        for (k, v) in pairs {
            m.insert(Key(Value::str(k)), Value::str(v));
        }
        Arc::new(m)
    }

    #[test]
    fn escapes_text_and_raw_forged_text() {
        let safe = build_text("<script>alert(\"x\" & 'y')</script>");
        assert_eq!(render_node(&safe).unwrap(), "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;");

        let mut forged = Map::default();
        forged.insert(Key(Value::str("t")), Value::str("text"));
        forged.insert(Key(Value::str("v")), Value::str("<b>xss</b>"));
        let forged_node = html_node_record(Value::Map(Arc::new(forged)));
        assert_eq!(render_node(&forged_node).unwrap(), "&lt;b&gt;xss&lt;/b&gt;");
    }

    #[test]
    fn escapes_attribute_names_and_values() {
        let node = build_el("div", &attrs(&[("title", "a\"b'c<d>&e"), ("data\"bad", "ok")]), &Arc::new(vec![])).unwrap();
        assert_eq!(render_node(&node).unwrap(), "<div title=\"a&quot;b&#39;c&lt;d&gt;&amp;e\" data&quot;bad=\"ok\"></div>");
    }

    #[test]
    fn rejects_invalid_tags_with_r001() {
        for bad in ["", "1div", "div onclick=x", "script>", "my_tag", "<script>"] {
            let node = build_el(bad, &attrs(&[]), &Arc::new(vec![])).unwrap();
            let err = render_node(&node).unwrap_err();
            assert_eq!(err.code, "R001", "tag {bad:?}");
        }
        let custom = build_el("my-card", &attrs(&[]), &Arc::new(vec![build_text("ok")])).unwrap();
        assert_eq!(render_node(&custom).unwrap(), "<my-card>ok</my-card>");
    }

    #[test]
    fn renders_void_tags_without_closing_tag() {
        for tag in VOID_TAGS {
            let node = build_el(tag, &attrs(&[("data-t", "1")]), &Arc::new(vec![build_text("ignored")])).unwrap();
            assert_eq!(render_node(&node).unwrap(), format!("<{tag} data-t=\"1\">"));
        }
    }

    #[test]
    fn maps_event_shorthand_attributes() {
        let btn =
            build_el("button", &attrs(&[("on:click", "/actions/inc"), ("class", "primary")]), &Arc::new(vec![build_text("+1")])).unwrap();
        assert_eq!(
            render_node(&btn).unwrap(),
            "<button data-tanda-action=\"/actions/inc\" data-tanda-event=\"click\" class=\"primary\">+1</button>"
        );
        let form = build_el("form", &attrs(&[("on:submit", "/actions/add")]), &Arc::new(vec![])).unwrap();
        assert_eq!(
            render_node(&form).unwrap(),
            "<form data-tanda-action=\"/actions/add\" data-tanda-event=\"submit\" action=\"/actions/add\" method=\"post\"></form>"
        );
        let own = build_el("form", &attrs(&[("on:submit", "/a"), ("action", "/b"), ("method", "get")]), &Arc::new(vec![])).unwrap();
        assert_eq!(
            render_node(&own).unwrap(),
            "<form data-tanda-action=\"/a\" data-tanda-event=\"submit\" action=\"/b\" method=\"get\"></form>"
        );
    }

    #[test]
    fn renders_nested_fragments_and_page() {
        let frag =
            build_fragment(&Arc::new(vec![build_text("a"), build_el("br", &attrs(&[]), &Arc::new(vec![])).unwrap(), build_text("b")]))
                .unwrap();
        let main = build_el("main", &attrs(&[]), &Arc::new(vec![frag])).unwrap();
        let html = render_page_html("Hello <World>", &main).unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<title>Hello &lt;World&gt;</title>"));
        assert!(html.contains("<body><main>a<br>b</main><script>"));
        assert!(html.contains("data-tanda-action"));
        assert!(html.contains("prefers-color-scheme:dark"));
    }

    #[test]
    fn a_document_of_the_program_only_gets_the_script() {
        let body = build_el("body", &attrs(&[]), &Arc::new(vec![build_text("</body>")])).unwrap();
        let page = build_el("html", &attrs(&[("lang", "es")]), &Arc::new(vec![body])).unwrap();
        let html = render_page_html("unused", &page).unwrap();
        assert!(html.starts_with("<!DOCTYPE html><html lang=\"es\"><body>&lt;/body&gt;<script>(function"), "{html}");
        assert!(html.ends_with("</script></body></html>") && !html.contains("<style>") && !html.contains("unused"), "{html}");
    }
}
