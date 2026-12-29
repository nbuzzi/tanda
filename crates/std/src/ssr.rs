//! Server-side HTML component builders and renderer: `el`, `text`, `fragment`, `render_html`, `http_page`.
use crate::web::{content_type, response_record};
use crate::{arg, list, map, room, string, wrong, Lib, Table};
use std::sync::{Arc, OnceLock};
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("el", Lib::Pure(|a, _| build_el(string(a, 0)?, map(a, 1)?, list(a, 2)?))),
    ("text", Lib::Pure(|a, _| Ok(build_text(string(a, 0)?)))),
    ("fragment", Lib::Pure(|a, _| build_fragment(list(a, 0)?))),
    ("render_html", Lib::Pure(|a, _| html(arg(a, 0)?).map(Value::str))),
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
  if(/^\s*<(!doctype|html)[\s>]/i.test(html)){
    var d=new DOMParser().parseFromString(html,'text/html'),same=null;
    if(target.id)same=d.getElementById(target.id);
    else if(target.hasAttribute('data-tanda-island'))same=d.querySelector('[data-tanda-island="'+CSS.escape(target.getAttribute('data-tanda-island'))+'"]');
    if(!same){target=document.body;same=d.body;}
    target.replaceWith(document.adoptNode(same));
    return;
  }
  var t=document.createElement('template');
  t.innerHTML=html.trim();
  var f=t.content.firstElementChild;
  // Without a target, a part with an id goes to its place.
  if(target===document.body&&f&&f.id)target=document.getElementById(f.id)||target;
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
    if(!r.ok&&r.status!==422)throw new Error('HTTP '+r.status);
    if(r.redirected){location.assign(r.url);return null;}
    return r.text();
  }).then(function(html){
    if(html===null)return;
    swap(target,html);
    var wrong=document.querySelector('[aria-invalid="true"]');
    if(wrong)wrong.focus();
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
  var payload=Object.create(null);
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
  var payload=Object.create(null);
  var fd=new FormData(form,e.submitter);
  fd.forEach(function(v,k){v=String(v);payload[k]=k in payload?[].concat(payload[k],v):v;});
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

pub(crate) fn html(value: &Value) -> Result<&str, Error> {
    match value {
        Value::Record(rec) if rec.name.as_deref() == Some("HtmlNode") => match rec.fields.as_slice() {
            [Value::Str(html)] => Ok(html),
            _ => Err(Error::new("R004", "invalid HtmlNode: only el, text and fragment make one")),
        },
        other => Err(wrong("HtmlNode", Some(other))),
    }
}

/// A node holds its HTML, and is written once: the text of a page grows from the inside out, and nothing walks through it again.
fn build_el(tag: &str, attrs: &Map, children: &[Value]) -> Result<Value, Error> {
    if !is_valid_tag(tag) {
        return Err(Error::new("R001", format!("invalid HTML tag name: {tag:?}")));
    }
    let children = if is_void_tag(tag) { None } else { Some(children) };
    let mut size = 2 * tag.len() + 5;
    for child in children.into_iter().flatten() {
        size += html(child)?.len();
        room(size)?;
    }
    for (name, value) in attrs.iter() {
        let (Value::Str(name), Value::Str(value)) = (&name.0, value) else {
            return Err(wrong("a {Str: Str} attribute map", Some(value)));
        };
        size += name.len() + value.len() + 4;
    }
    let mut out = String::with_capacity(size);
    out.push('<');
    out.push_str(tag);
    for (name, value) in attrs.iter() {
        let (Value::Str(name), Value::Str(value)) = (&name.0, value) else { continue };
        if let Some(event) = name.strip_prefix("on:").filter(|event| !event.is_empty()) {
            out.push_str(" data-tanda-action=\"");
            push_escaped(&mut out, value);
            out.push_str("\" data-tanda-event=\"");
            push_escaped(&mut out, event);
        } else {
            if !is_valid_attr(name) {
                return Err(Error::new("R001", format!("invalid HTML attribute name: {name:?}")));
            }
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            push_escaped(&mut out, value);
        }
        out.push('"');
    }
    if tag.eq_ignore_ascii_case("form") {
        plain_form(attrs, &mut out);
    }
    out.push('>');
    if let Some(children) = children {
        for child in children {
            out.push_str(html(child)?);
        }
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
    room(out.len())?;
    Ok(html_node_record(Value::str(out)))
}

fn build_text(content: &str) -> Value {
    html_node_record(Value::str(escape_html(content)))
}

fn build_fragment(children: &[Value]) -> Result<Value, Error> {
    let mut out = String::new();
    for child in children {
        out.push_str(html(child)?);
        room(out.len())?;
    }
    Ok(html_node_record(Value::str(out)))
}

/// Escapes `&`, `<`, `>`, `"`, and `'` for safe HTML text and attributes.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    push_escaped(&mut out, input);
    out
}

fn push_escaped(out: &mut String, input: &str) {
    let mut from = 0;
    for (at, byte) in input.bytes().enumerate() {
        let name = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
        };
        out.push_str(&input[from..at]);
        out.push_str(name);
        from = at + 1;
    }
    out.push_str(&input[from..]);
}

fn is_valid_tag(tag: &str) -> bool {
    let mut bytes = tag.bytes();
    let Some(first) = bytes.next() else { return false };
    first.is_ascii_alphabetic() && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A space, a slash or a quote would end the name, and what follows would be an attribute of its own, such as `onclick`.
fn is_valid_attr(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| c.is_whitespace() || c.is_control() || "\"'<>/=&`".contains(c))
}

fn is_void_tag(tag: &str) -> bool {
    VOID_TAGS.iter().any(|v| v.eq_ignore_ascii_case(tag))
}

fn map_get<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
    map.get(&Key(Value::str(key)))
}

/// The HTML of an `HtmlNode`.
pub fn render_node(value: &Value) -> Result<String, Error> {
    html(value).map(String::from)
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

/// Is this the whole document, `el("html", ...)` or a view that begins with it?
fn is_document(html: &str) -> bool {
    if has_doctype(html) {
        return true;
    }
    html.get(..5).is_some_and(|tag| tag.eq_ignore_ascii_case("<html")) && matches!(html.as_bytes().get(5), Some(b' ' | b'>'))
}

fn has_doctype(html: &str) -> bool {
    html.get(..9).is_some_and(|start| start.eq_ignore_ascii_case("<!doctype"))
}

/// Is this node a whole page, which needs nothing around it?
pub fn is_page(value: &Value) -> bool {
    html(value).is_ok_and(is_document)
}

/// Renders a complete HTML5 document string with minimal dark/light CSS and progressive enhancement JS.
pub fn render_page_html(title: &str, body: &Value) -> Result<String, Error> {
    let rendered = html(body)?;
    if is_document(rendered) {
        // The program decides about all of it. Only the script for actions is added, at the end of the body.
        let at = rendered.rfind("</body>").or_else(|| rendered.rfind("</html>")).unwrap_or(rendered.len());
        let doctype = if has_doctype(rendered) { "" } else { "<!DOCTYPE html>" };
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
    out.push_str(rendered);
    out.push_str("<script>");
    out.push_str(PROGRESSIVE_JS);
    out.push_str("</script></body></html>");
    room(out.len())?;
    Ok(out)
}

fn http_page(title: &str, body: &Value) -> Result<Value, Error> {
    let page = render_page_html(title, body)?;
    let mut headers = (*content_type("text/html; charset=utf-8")).clone();
    headers.insert(Key(Value::str(POLICY)), Value::str(page_policy(body)?));
    Ok(response_record(200, page, Arc::new(headers)))
}

/// The header that tells a browser what a page may do
pub const POLICY: &str = "Content-Security-Policy";
/// A proxy drops an answer whose headers are too long.
const MOST_POLICY: usize = 6000;

/// The policy of a page: the scripts that the program itself put into its nodes run, and those of its own server.
///
/// Text and attributes are escaped, so a visitor cannot make a tag, and each `<script` in the HTML of a node is one of the program. It is
/// allowed by its hash, or by its origin when it has a `src`. So a script that got in on another way, such as an attribute `onclick` or an
/// address `javascript:`, does not run.
pub fn page_policy(body: &Value) -> Result<String, Error> {
    static OURS: OnceLock<String> = OnceLock::new();
    let page = html(body)?;
    let mut scripts = format!("'self' 'wasm-unsafe-eval' {}", OURS.get_or_init(|| script_hash(PROGRESSIVE_JS)));
    let mut frames = "'self'".to_string();
    for (at, _) in page.match_indices('<') {
        let rest = &page[at + 1..];
        let is = |tag: &str| {
            rest.get(..tag.len()).is_some_and(|start| start.eq_ignore_ascii_case(tag))
                && matches!(rest.as_bytes().get(tag.len()), Some(b' ' | b'>'))
        };
        let (list, tag) = match () {
            _ if is("script") => (&mut scripts, "script"),
            _ if is("iframe") => (&mut frames, "iframe"),
            _ => continue,
        };
        // A `>` in quotes does not end the tag: the program may have written one there.
        let mut quoted = false;
        let end = rest[tag.len()..].find(|c| {
            quoted ^= c == '"';
            c == '>' && !quoted
        });
        let Some((attrs, inside)) = end.map(|end| (&rest[tag.len()..tag.len() + end], &rest[tag.len() + end + 1..])) else { continue };
        let from = attrs.to_ascii_lowercase().find(" src=\"").map(|at| attrs[at + 6..].split('"').next().unwrap_or(""));
        let more = match from {
            Some(address) => origin(address),
            // Data that a script reads is no script, and needs no leave.
            None if tag == "script" && attrs.contains("json\"") => None,
            None if tag == "script" => Some(script_hash(code(inside))),
            None => None,
        };
        if let Some(more) = more.filter(|more| !list.split(' ').any(|before| before == more)) {
            list.push(' ');
            list.push_str(&more);
        }
    }
    let policy =
        format!("script-src {scripts}; frame-src {frames}; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'");
    if policy.len() > MOST_POLICY {
        return Err(Error::new("R009", "the page has too many scripts of its own for one policy: put them into a file, and give its src"));
    }
    Ok(policy)
}

/// The text of a script. It may have other end tags in it, and ends only at its own.
fn code(inside: &str) -> &str {
    let ends = |at: usize| inside.get(at..at + 8).is_some_and(|end| end.eq_ignore_ascii_case("</script"));
    inside.match_indices("</").find(|(at, _)| ends(*at)).map_or(inside, |(at, _)| &inside[..at])
}

fn script_hash(code: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(code.as_bytes())))
}

/// `https://cdn.example.com` of an address there. None for one of this server, and for what could say something else in a policy.
fn origin(address: &str) -> Option<String> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let scheme = scheme.to_ascii_lowercase();
    let fits = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']');
    (matches!(scheme.as_str(), "http" | "https") && !host.is_empty() && host.bytes().all(fits)).then(|| format!("{scheme}://{host}"))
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
    fn escapes_text_and_refuses_what_is_no_node() {
        let safe = build_text("<script>alert(\"x\" & 'y')</script>");
        assert_eq!(render_node(&safe).unwrap(), "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;");

        // The maps of 0.3.0 are no nodes any more.
        let mut forged = Map::default();
        forged.insert(Key(Value::str("v")), Value::str("<b>xss</b>"));
        let forged = html_node_record(Value::Map(Arc::new(forged)));
        assert_eq!(render_node(&forged).unwrap_err().code, "R004");
    }

    #[test]
    fn escapes_values_of_attributes() {
        let node = build_el("div", &attrs(&[("title", "a\"b'c<d>&e")]), &[]).unwrap();
        assert_eq!(render_node(&node).unwrap(), "<div title=\"a&quot;b&#39;c&lt;d&gt;&amp;e\"></div>");
    }

    #[test]
    fn a_name_of_an_attribute_cannot_bring_another_one() {
        for bad in ["", "x onclick", "x/onclick", "x\tonclick", "x\nonclick", "data\"bad", "a'b", "a=b", "a>b", "<a", "a&b", "x\0y"] {
            assert_eq!(build_el("p", &attrs(&[(bad, "alert(1)")]), &[]).unwrap_err().code, "R001", "{bad:?}");
        }
        for good in ["aria-label", "xlink:href", "@click", "v-on.once", "ñ"] {
            let node = build_el("p", &attrs(&[(good, "1")]), &[]).unwrap();
            assert_eq!(render_node(&node).unwrap(), format!("<p {good}=\"1\"></p>"));
        }
    }

    #[test]
    fn a_page_runs_only_the_scripts_of_its_program() {
        let page = |children: &[Value]| page_policy(&build_el("main", &attrs(&[]), children).unwrap()).unwrap();
        let ours = script_hash(PROGRESSIVE_JS);
        let empty = page(&[]);
        let rest = "object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'";
        assert_eq!(empty, format!("script-src 'self' 'wasm-unsafe-eval' {ours}; frame-src 'self'; {rest}"));
        // Text that looks like a script, and an address in another tag, change nothing.
        let from = |tag, src| build_el(tag, &attrs(&[("defer", ""), ("src", src)]), &[]).unwrap();
        assert_eq!(page(&[build_text("<script>alert(1)</script>"), from("img", "https://x.example/a.png")]), empty);
        let quoted = build_el("p", &attrs(&[("title", "<script src=\"https://x.example\">")]), &[]).unwrap();
        assert_eq!(page(&[quoted, build_el("script-like", &attrs(&[]), &[]).unwrap()]), empty);
        // The known hash of `alert(1)`
        let own = build_el("script", &attrs(&[]), &[build_text("alert(1)")]).unwrap();
        let known = "'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI='";
        assert!(page(&[own.clone(), own]).contains(&format!("{ours} {known}; frame-src")));
        let policy = page(&[
            from("script", "https://CDN.example.com/a.js?b"),
            from("script", "/own.js"),
            from("iframe", "https://v.example:8443/1"),
        ]);
        assert!(policy.contains(&format!("{ours} https://cdn.example.com; frame-src 'self' https://v.example:8443;")), "{policy}");
        // Nothing gets into the policy from an address.
        for src in [
            "https://a.example; script-src *",
            "https://*/x.js",
            "https://a b/",
            "data:text/javascript,alert(1)",
            "//x.example/a.js",
            "https:///x",
        ] {
            assert_eq!(page(&[from("script", src)]), empty, "{src}");
        }
    }

    #[test]
    fn rejects_invalid_tags_with_r001() {
        for bad in ["", "1div", "div onclick=x", "script>", "my_tag", "<script>"] {
            let err = build_el(bad, &attrs(&[]), &[]).unwrap_err();
            assert_eq!(err.code, "R001", "tag {bad:?}");
        }
        let custom = build_el("my-card", &attrs(&[]), &[build_text("ok")]).unwrap();
        assert_eq!(render_node(&custom).unwrap(), "<my-card>ok</my-card>");
    }

    #[test]
    fn renders_void_tags_without_closing_tag() {
        for tag in VOID_TAGS {
            let node = build_el(tag, &attrs(&[("data-t", "1")]), &[build_text("ignored")]).unwrap();
            assert_eq!(render_node(&node).unwrap(), format!("<{tag} data-t=\"1\">"));
        }
    }

    #[test]
    fn maps_event_shorthand_attributes() {
        let btn = build_el("button", &attrs(&[("on:click", "/actions/inc"), ("class", "primary")]), &[build_text("+1")]).unwrap();
        assert_eq!(
            render_node(&btn).unwrap(),
            "<button data-tanda-action=\"/actions/inc\" data-tanda-event=\"click\" class=\"primary\">+1</button>"
        );
        let form = build_el("form", &attrs(&[("on:submit", "/actions/add")]), &[]).unwrap();
        assert_eq!(
            render_node(&form).unwrap(),
            "<form data-tanda-action=\"/actions/add\" data-tanda-event=\"submit\" action=\"/actions/add\" method=\"post\"></form>"
        );
        let own = build_el("form", &attrs(&[("on:submit", "/a"), ("action", "/b"), ("method", "get")]), &[]).unwrap();
        assert_eq!(
            render_node(&own).unwrap(),
            "<form data-tanda-action=\"/a\" data-tanda-event=\"submit\" action=\"/b\" method=\"get\"></form>"
        );
    }

    #[test]
    fn renders_nested_fragments_and_page() {
        let frag = build_fragment(&[build_text("a"), build_el("br", &attrs(&[]), &[]).unwrap(), build_text("b")]).unwrap();
        let main = build_el("main", &attrs(&[]), &[frag]).unwrap();
        let html = render_page_html("Hello <World>", &main).unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<title>Hello &lt;World&gt;</title>"));
        assert!(html.contains("<body><main>a<br>b</main><script>"));
        assert!(html.contains("data-tanda-action"));
        assert!(html.contains("prefers-color-scheme:dark"));
    }

    #[test]
    fn a_document_of_the_program_only_gets_the_script() {
        let body = build_el("body", &attrs(&[]), &[build_text("</body>")]).unwrap();
        let page = build_el("html", &attrs(&[("lang", "es")]), &[body]).unwrap();
        let html = render_page_html("unused", &page).unwrap();
        assert!(html.starts_with("<!DOCTYPE html><html lang=\"es\"><body>&lt;/body&gt;<script>(function"), "{html}");
        assert!(html.ends_with("</script></body></html>") && !html.contains("<style>") && !html.contains("unused"), "{html}");
    }
}
