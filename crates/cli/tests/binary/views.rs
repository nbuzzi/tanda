//! Files of views, `x.tanda.html`: what they show, what they refuse, and what comes in from outside.
use super::ecosystem::http_request_full;
use super::{command, project, put, tanda, Out};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};

const HEAD: &str = "@view card(title: Str, children: Option<HtmlNode> = None, big: Bool = false, note: Str = \"none\")
<i title={title}>{title}{children}{note}</i>

@view page(n: Int, s: Str, o: Option<Str> = None, xs: [Str] = [])
";

/// The page with this text in it, for n = 5 and s = `<"s'`
fn show(body: &str) -> Out {
    let dir = project();
    put(dir.path(), "v.tanda.html", &format!("{HEAD}{body}\n"));
    tanda(dir.path(), &["-e", "use \"v.tanda.html\";\nprint(render_html(page(5, \"<\\\"s'\", None, [\"a\", \"b\"])))"])
}

fn shows(body: &str, html: &str) {
    let out = show(body);
    assert_eq!((out.err.as_str(), out.out.trim_end_matches('\n')), ("", html), "{body}");
}

/// The message, with its place in the text of the page
fn refuses(body: &str, message: &str) {
    let out = show(body);
    let found = out.err.strip_prefix("v.tanda.html: ").unwrap_or(&out.err);
    assert!(out.code == 2 && found.starts_with(message), "{body}\nwanted {message}\nfound  {}{}", out.err, out.out);
}

#[test]
fn values_and_logic() {
    shows("<p>{n} {s}</p>", "<p>5 &lt;&quot;s&#39;</p>");
    shows("{1.5:.2}|{n:>3}|{o}|{{ n }}", "1.50|  5||5");
    shows("@if n > 3 { <b>big</b> } @else { small }", " <b>big</b>");
    shows("@if n > 9 { a } @else if n == 5 { five } @else { b }", " five");
    shows("@if let Some(x) = o { {x} } @else { nobody }", " nobody");
    shows("@for x in xs { <li>{x}</li> }", " <li>a</li> <li>b</li>");
    shows("@for (i, x) in xs.enumerate() {{i}{x}}", "0a1b");
    shows("@match n { 1 => { one } 2..=5 if s != \"\" => { some } _ => { many } }", " some");
    shows("@let y = n * 2;\n{y} @* {nothing} *@.", "10 .");
    shows("ana@example.com @@tanda {\"{\"} a @ b", "ana@example.com @tanda { a @ b");
    shows("<ul>\n    <li>a   b</li>\n\n</ul>", "<ul>\n<li>a   b</li>\n</ul>");
    shows("<pre>\n  a\n    {n}\n</pre>", "<pre>\n  a\n    5\n</pre>");
    shows("<textarea>\n<b>{s}</textarea>", "<textarea>\n&lt;b>&lt;&quot;s&#39;</textarea>");
    shows("<div class='a \"b\"'/><br/>", "<div class=\"a &quot;b&quot;\"></div><br>");
}

#[test]
fn attributes() {
    shows("<input value={s} disabled={n > 9} checked={n > 1} title={o} required>", "<input value=\"&lt;&quot;s&#39;\" checked required>");
    shows(
        "<b class={[\"a\", if n > 9 { \"x\" } else { \"\" }, \"b\"]} aria-hidden={n > 9}>c</b>",
        "<b class=\"a b\" aria-hidden=\"false\">c</b>",
    );
    shows("<a href=\"/x/{s}?a={n}&b=2\">c</a>", "<a href=\"/x/%3C%22s%27?a=5&b=2\">c</a>");
    shows("<b style=\"width: {n}px; color: {s}\">c</b>", "<b style=\"width: 5px; color: blocked\">c</b>");
    let form = "<form action=\"/save/5\" method=\"post\" data-tanda-action=\"/save/5\" data-tanda-event=\"submit\"></form>";
    shows("<form on:submit=\"/save/{n}\"></form>", form);
}

#[test]
fn components() {
    shows("<Card title=\"a &amp; {n}\"/>", "<i title=\"a &amp; 5\">a &amp; 5none</i>");
    // Parameters in any order, and those in the middle may be left out.
    shows("<Card note=\"x\" title=\"t\">in <b>{n}</b></Card>", "<i title=\"t\">tin <b>5</b>x</i>");
    refuses("<Card title=\"t\">@section note { y }</Card>", "C023 5:31 expected Str, found HtmlNode");
    refuses("<Card title=\"t\">@section children { y }</Card>", "P011 5:26 children is all that stands outside of sections");
}

#[test]
fn what_is_wrong_is_said_before_it_runs() {
    refuses("<div><p>x</div>", "P011 5:10 expected </p>, found </div>: the <p> is from line 5");
    refuses("<div>\n<p>x</p>", "P011 5:1 <div> is not closed");
    refuses("@if n > 1 { <div> }", "P011 5:19 expected </div> before this `}`");
    refuses("a } b", "P011 5:3 this `}` closes nothing");
    refuses("a < b", "P011 5:3 a `<` in the text is written `&lt;` fix: &lt;");
    refuses("<p>{nn}</p>", "C010 5:5 no name \"nn\", did you mean \"n\"? fix: n");
    refuses("<p>{n > 1}</p>", "C023 5:5 Bool cannot be shown in a page");
    refuses("<p>{xs}</p>", "C023 5:5 [Str] cannot be shown in a page: go through it with @for");
    refuses("<b title={card(s)}></b>", "C023 5:11 HtmlNode cannot be shown in an attribute");
    refuses("<b title=\"a {card(s)}\"></b>", "C023 5:14 HtmlNode cannot be shown in an attribute");
    refuses("{n +}", "P001 5:5 expected a value, found `}`");
    refuses("<p>{n</p>", "P011 5:4 this `{` begins a value and is not closed");
    refuses("@for x in n { a }", "C023 5:11 for cannot go over Int");
    refuses("@match o { Some(x) => { {x} } }", "C040 5:1 match does not cover None");
    refuses("@iff n { x }", "P011 5:1 there is no `@iff`, did you mean `@if`? fix: @if");
    refuses("@if n > 1 { a } else { b }", "P011 5:17 after the `}` of an `@if` this is `@else`");
    refuses("<Crad title=\"x\"/>", "P011 5:2 there is no view and no function crad for <Crad>, did you mean <Card>?");
    refuses("<Card titel=\"x\"/>", "P011 5:7 <Card> has no parameter titel, did you mean title? fix: title");
    refuses("<Card/>", "P011 5:2 <Card> needs title");
    refuses("<Card title={n}/>", "C023 5:14 expected Str, found Int");
    refuses("<a id=\"x\" ID=\"y\"></a>", "P011 5:11 ID is there twice");
}

#[test]
fn no_value_stands_where_it_would_be_code() {
    refuses("<a onclick=\"f({n})\">x</a>", "P011 5:4 no value can stand in onclick");
    refuses("<a ONCLICK={s}>x</a>", "P011 5:4 no value can stand in ONCLICK");
    refuses("<script>let a = @{s};</script>", "P011 5:17 no value can stand in code");
    refuses("<script type=module>let a = \"@{s}\";</script>", "P011 5:30 no value can stand in code");
    refuses("<script type={s}>1</script>", "P011 5:9 no value can stand in type");
    refuses("<iframe srcdoc={s}></iframe>", "P011 5:9 no value can stand in srcdoc");
    refuses("<a href=\" JavaScript:f({n})\">x</a>", "P011 5:10 no value can stand in this address");
    refuses("<meta http-equiv=\"Refresh\" content=\"0;url={s}\">", "P011 5:28 no value can stand in content");
}

/// Every place of a page, with what an attacker would send. The markup around the value has to stay what it is.
#[test]
fn hostile_values_stay_values() {
    let view = "@view page(s: Str, o: Option<Str>, xs: [Str])
<html><title>{s}</title><b title={s} class={xs} data-a=\"x {s}\" style=\"color: {s}\" lang='{s}'>{s}{o}</b><a href={s}>1</a><a href=\"{s}\">2</a>\
<a href=\"/p/{s}?q={s}#{s}\">3</a><img srcset={s}><style>b { color: @{s} }</style><textarea>{s}</textarea><script type=\"application/json\">@{xs}</script></html>
";
    let dir = project();
    put(dir.path(), "v.tanda.html", view);
    let page = |value: &str| {
        put(dir.path(), "value.txt", value);
        let out =
            tanda(dir.path(), &["-e", "use \"v.tanda.html\";\nlet s = read(\"value.txt\"); print(render_html(page(s, Some(s), [s])))"]);
        assert_eq!((out.code, out.err.as_str()), (0, ""), "{value}");
        out.out
    };
    // Everything that is markup: signs, quotes and names of tags, without the values between them
    let shape = |html: &str| html.chars().filter(|c| matches!(c, '<' | '>' | '"' | '\'')).collect::<String>();
    let plain = shape(&page("plain"));
    for value in [
        "<script>alert(1)</script>",
        "\"><img src=x onerror=alert(1)>",
        "' onmouseover='alert(1)",
        "javascript:alert(1)",
        "JaVa\tScRiPt:alert(1)",
        "\u{1}javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "</title><script>alert(1)</script>",
        "</textarea><script>alert(1)</script>",
        "</style><script>alert(1)</script>",
        "</script><script>alert(1)</script>",
        "<!--<script>",
        "red; background: url(javascript:alert(1))",
        "red} * { display: none",
        "expression(alert(1))",
        "\\22 onerror",
        "&#x3C;script&#x3E;",
        "{s} @{s} @if true { x }",
        "\u{2028}\u{2029}\u{feff}\0",
    ] {
        let html = page(value);
        // The JSON has quotes of its own.
        let (html, json) = html.split_once("application/json").unwrap();
        assert!(plain.starts_with(&shape(html)), "{value}\n{html}");
        assert!(!json[2..json.len() - 20].contains(['<', '>']), "{value}\n{json}");
        let lower = html.to_lowercase();
        let address = |mark: &str| lower.split(mark).skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect::<Vec<_>>();
        for address in address("href=\"").into_iter().chain(address("srcset=\"")) {
            assert!(!address.contains("script:") && !address.starts_with("data:"), "{value}\n{address}");
        }
        for style in address("style=\"") {
            assert!(!style.contains(['(', '}', ';', '\\']), "{value}\n{style}");
        }
    }
}

#[test]
fn markup_is_never_read_from_outside() {
    let dir = project();
    let out = tanda(dir.path(), &["-e", "\"{}\".json::<HtmlNode>()"]);
    assert!(out.err.contains("C023") && out.err.contains("markup is only made by a program"), "{}", out.err);
    let code = "import web;\n@action(\"/a\")\nfn a(x: HtmlNode) -> HtmlNode { x }";
    let out = tanda(dir.path(), &["-e", code]);
    assert!(out.err.contains("C023") && out.err.contains("cannot be read from JSON"), "{}", out.err);
}

pub(super) struct Server {
    child: Child,
    pub port: u16,
}

impl Server {
    pub fn start(root: &Path, args: &[&str]) -> Self {
        let mut child = command(root, args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = lines.next().expect("a line").unwrap();
        let port = line.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or_else(|| panic!("{line}"));
        Server { child, port }
    }

    pub fn ask(&self, method: &str, path: &str, body: &str, headers: &str) -> (u16, Vec<(String, String)>, String) {
        http_request_full(self.port, method, path, body, headers)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_view_is_a_page() {
    let dir = project();
    let root = dir.path();
    let views = "@page(\"/about\", \"About\")
@view about()
<p>About us</p>

@view layout(title: Str, children: HtmlNode)
<!doctype html>
<html lang=\"en\"><head><title>{title}</title></head><body>{children}</body></html>

@view hello(name: Str)
@layout layout(title: name)
<h1>Hello {name}</h1>
";
    put(root, "views/site.tanda.html", views);
    let app = "needs listen\nimport web;\nuse \"views/site.tanda.html\";
@page(\"/hello/:name\")\nfn hello_page(name: Str) -> HtmlNode { hello(name) }\nweb_serve(\"127.0.0.1:0\")";
    put(root, "app.tanda", app);
    let server = Server::start(root, &["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"]);
    let (status, _, body) = server.ask("GET", "/about", "", "");
    assert!(status == 200 && body.contains("<title>About</title>") && body.contains("<p>About us</p>"), "{body}");
    let (status, _, body) = server.ask("GET", "/hello/%3Cb%3E", "", "");
    assert_eq!(status, 200);
    assert!(body.starts_with("<!doctype html>\n<html lang=\"en\"><head><title>&lt;b&gt;</title>"), "{body}");
    // The page of the program, and only the script for actions in it
    assert!(body.contains("<h1>Hello &lt;b&gt;</h1><script>(function") && !body.contains("<style>"), "{body}");
}

const FORM: &str = "needs listen
import web;
use \"views/form.tanda.html\";
struct New { title: Str, hours: Int, urgent: Bool, tags: [Str], note: Option<Int> }
@action(\"/add\")
fn add(new: Result<New, Form>) -> HtmlNode {
  match new { Ok(new) => new_form(form({title: new.title, tags: new.tags.len()})), Err(form) => new_form(form) }
}
@action(\"/whole\")
fn whole(new: Result<New, Form>) -> HtmlNode {
  match new { Ok(_) => all(Form { values: {:}, errors: {:} }), Err(form) => all(form) }
}
@post(\"/api\")
fn api(new: Result<New, Form>) -> {fine: Bool, errors: {Str: Str}, values: {Str: Str}} {
  match new { Ok(_) => {fine: true, errors: {:}, values: {:}}, Err(form) => {fine: false, errors: form.errors, values: form.values} }
}
web_serve(\"127.0.0.1:0\")";

#[test]
fn a_form_comes_back_with_its_mistakes() {
    let dir = project();
    let view = "@view new_form(form: Form)
<form id=\"f\"><input name=\"title\" value={form.values.get(\"title\")}>{form.errors.get(\"title\")}|{form.errors.get(\"hours\")}|{form.values.get(\"tags\")}</form>

@view all(form: Form)
<!doctype html><html><body>{new_form(form)}</body></html>
";
    put(dir.path(), "views/form.tanda.html", view);
    put(dir.path(), "app.tanda", FORM);
    let server = Server::start(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"]);
    let script = "X-Tanda-Action: 1\r\nSec-Fetch-Site: same-origin\r\n";
    let ask = |path: &str, body: &str, headers: &str| {
        let (status, headers, body) = server.ask("POST", path, body, headers);
        (status, headers.into_iter().find(|(name, _)| name == "location").map(|(_, to)| to), body)
    };
    // The script of a page: the part alone. All mistakes come at once, and nothing that was typed is lost.
    let (status, _, body) = ask("/add", r#"{"title":"\"><b>","hours":"many","note":"x","other":"no"}"#, script);
    let form = "<form id=\"f\"><input name=\"title\" value=\"&quot;&gt;&lt;b&gt;\">|&quot;many&quot; is not a whole number|</form>\n";
    assert_eq!((status, body.trim_end()), (422, form.trim_end()));
    let (status, _, body) = ask("/add", r#"{"title":"a","hours":"3","tags":["x","y"]}"#, script);
    assert!(status == 200 && body.contains("value=\"a\">||2</form>"), "{status} {body}");
    // A page without JavaScript gets a page, and after a good form it is led back.
    let plain = |path: &str, body: &str| {
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        std::io::Write::write_all(&mut stream, request.as_bytes()).unwrap();
        std::io::read_to_string(stream).unwrap()
    };
    let wrong = plain("/add", "title=a&hours=");
    assert!(wrong.starts_with("HTTP/1.1 422") && wrong.contains("<!DOCTYPE html>") && wrong.contains("value=\"a\""), "{wrong}");
    assert!(plain("/add", "title=a&hours=1&tags=x&tags=y&urgent=on").starts_with("HTTP/1.1 303"));
    // An action that gives a whole page is never led back.
    assert!(plain("/whole", "title=a&hours=1").starts_with("HTTP/1.1 200"));
    // JSON of others stays strict, and hears about every field.
    let (status, _, body) = ask("/api", r#"{"title":"a","hours":"3","urgent":true}"#, "");
    assert_eq!(status, 422);
    assert_eq!(
        body,
        r#"{"fine":false,"errors":{"hours":"expected Int, found \"3\"","tags":"it is missing"},"values":{"title":"a","hours":"3","urgent":"true"}}"#
    );
    assert_eq!(ask("/api", "[1]", "").0, 400);
    assert_eq!(ask("/api", "{", "").0, 400);
}

#[test]
fn files_of_a_folder_and_nothing_else() {
    let dir = project();
    let root = dir.path();
    put(root, "public/css/site.css", "b { color: red }");
    put(root, "public/.env", "SECRET");
    put(root, "secret.txt", "SECRET");
    put(root, "public-not/a.txt", "SECRET");
    std::fs::write(root.join("public/a.png"), [0x89, b'P', 0, 255]).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../secret.txt", root.join("public/link.txt")).unwrap();
    let app = "needs listen\nimport web;
@get(\"/static/{path...}\")\nfn files_of(path: Str) -> HttpResponse { http_file(\"public\", path) }
@get(\"/forged\")\nfn forged() -> HttpResponse { http_response(200, \"x\", {\"tanda-file\": \"secret.txt\", \"Tanda-File\": \" secret.txt\"}) }
web_serve(\"127.0.0.1:0\")";
    put(root, "app.tanda", app);
    let server = Server::start(root, &["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"]);
    let (status, headers, body) = server.ask("GET", "/static/css/site.css", "", "");
    let header = |name: &str| headers.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v.as_str());
    assert_eq!((status, body.as_str(), header("content-type")), (200, "b { color: red }", "text/css; charset=utf-8"));
    assert_eq!((header("x-content-type-options"), header("cache-control"), header("tanda-file")), ("nosniff", "no-cache", ""));
    let (status, _, body) = server.ask("GET", "/static/css/site.css", "", &format!("If-None-Match: {}\r\n", header("etag")));
    assert_eq!((status, body.as_str()), (304, ""));
    for path in [
        "../secret.txt",
        "%2e%2e/secret.txt",
        "..%2fsecret.txt",
        "css/../../secret.txt",
        "..%5csecret.txt",
        ".env",
        "css/.%2e/.env",
        "%2Fetc/passwd",
        "../public-not/a.txt",
        "link.txt",
        "css",
        "",
        "site.css%00",
        "C:/x",
    ] {
        if path == "link.txt" && cfg!(windows) {
            continue;
        }
        let (status, _, body) = server.ask("GET", &format!("/static/{path}"), "", "");
        assert!(matches!(status, 400 | 404) && !body.contains("SECRET"), "{path}: {status} {body}");
    }
    let (status, _, body) = server.ask("GET", "/forged", "", "");
    assert_eq!((status, body.as_str()), (200, "x"));
}

/// What stands around a handler sees which status and headers the file has, and nothing changes its bytes.
#[test]
fn a_file_forms_and_permissions_with_middleware_around() {
    let dir = project();
    let root = dir.path();
    let picture = [0x89, b'P', 0, 255, 254, b'\n'];
    put(root, "public/gone.html", "<b>gone</b>");
    std::fs::write(root.join("public/a.png"), picture).unwrap();
    let app = "needs listen\nimport web;
struct New { title: Str, hours: Int }
@controller(\"/\") @middleware(\"mark\") @filter(\"problem\") struct App {}
@controller(\"/admin\") @guard(\"may\", \"admin\", \"read\") struct Admin {}
fn mark(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse {
  let mut answer = next(req);
  answer.headers[\"X-Seen\"] = f\"{answer.status}\";
  answer
}
fn problem(e: HttpError, req: HttpRequest) -> HttpResponse {
  let mut page = http_file(\"public\", \"gone.html\");
  page.status = e.status;
  page
}
fn may(req: HttpRequest, role: Str, what: Str) -> Option<HttpResponse> {
  if req.query.get(\"as\") == Some(role) { None } else { Some(http_text(403, f\"{role} {what}\")) }
}
fn plus(req: HttpRequest, next: fn() -> Json) -> Json { [next()] }
@get(\"/static/{path...}\") fn files_of(path: Str) -> HttpResponse { http_file(\"public\", path) }
@get(\"/admin/a\") fn a() -> Str { \"in\" }
@get(\"/lent\") @guard(\"may\", \"x\", \"y\") fn lent() -> Str { \"in\" }
@post(\"/new\") @interceptor(\"plus\") fn new(new: Result<New, Form>) -> [Str] { match new { Ok(n) => [n.title], Err(form) => form.errors.keys() } }
web_serve(\"127.0.0.1:0\")";
    put(root, "app.tanda", app);
    let server = Server::start(root, &["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"]);
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.write_all(b"GET /static/a.png HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = vec![];
    stream.read_to_end(&mut raw).unwrap();
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..at]).to_lowercase();
    assert_eq!(raw[at + 4..], picture);
    assert!(head.starts_with("http/1.1 200") && head.contains("x-seen: 200") && head.contains("content-type: image/png"), "{head}");
    assert!(!head.contains("tanda-file"), "{head}");
    let (status, _, body) = server.ask("GET", "/nowhere", "", "");
    assert_eq!((status, body.as_str()), (404, "<b>gone</b>"));
    for (path, status, body) in [
        ("/admin/a", 403, "admin read"),
        ("/admin/a?as=admin", 200, "\"in\""),
        ("/lent?as=admin", 403, "x y"),
        ("/lent?as=x", 200, "\"in\""),
    ] {
        let (found, _, text) = server.ask("GET", path, "", "");
        assert_eq!((found, text.as_str()), (status, body), "{path}");
    }
    let json = |body: &str| server.ask("POST", "/new", body, "");
    let (status, _, body) = json(r#"{"title":"a","hours":2}"#);
    assert_eq!((status, body.as_str()), (200, r#"[["a"]]"#));
    let (status, _, body) = json(r#"{"title":"a"}"#);
    assert_eq!((status, body.as_str()), (422, r#"[["hours"]]"#));
}

/// The policy of a page names each script by its hash. A script of a view may have end tags of others in it, and `>` in its attributes.
#[test]
fn scripts_of_a_view_may_run() {
    let page = "@view a(names: [Str])\n<!doctype html>\n<html><body>\n<script type=\"application/json\" id=\"d\">@{names}</script>\n\
                <script data-a=\"1 > 0\">x(\"</b>\")</script>\n<script src=\"https://cdn.example.com/x.js\"></script>\n</body></html>\n";
    let program = "import web;\nuse \"a.tanda.html\";\nlet policy = http_page(\"\", a([\"<b>\"])).headers[\"Content-Security-Policy\"];\n\
                   let scripts = policy.split(\";\")[0].split(\" \").filter(|s| s.starts_with(\"'sha256\") || s.starts_with(\"http\"));\n\
                   print(scripts.len());\nprint(scripts[1..])";
    // The second hash is that of `x("</b>")`.
    let dir = project();
    put(dir.path(), "a.tanda.html", page);
    let out = tanda(dir.path(), &["-e", program]);
    assert_eq!(
        (out.err.as_str(), out.out.as_str()),
        ("", "3\n[\"'sha256-eLdK1M65tM8Vo12svYmtfO+f5udWNoMXXIBo0E1ydgo='\",\"https://cdn.example.com\"]\n")
    );
}

#[test]
fn a_view_is_checked_by_itself() {
    let dir = project();
    std::fs::create_dir(dir.path().join("views")).unwrap();
    put(dir.path(), "views/a.tanda.html", "@use \"b.tanda.html\"\n@view a(n: Int)\n<b>{n}</b><C/>\n");
    put(dir.path(), "views/b.tanda.html", "@view c()\n<i>c</i>\n");
    let out = tanda(dir.path(), &["check", "views/a.tanda.html"]);
    assert_eq!((out.code, out.out.trim(), out.err.as_str()), (0, "ok", ""));
    put(dir.path(), "views/a.tanda.html", "@view a(n: Int)\n<b>{m}</b>\n");
    let out = tanda(dir.path(), &["check", "views/a.tanda.html"]);
    assert!(out.code == 2 && out.err.starts_with("views/a.tanda.html: C010 2:5"), "{}", out.err);
    let out = tanda(dir.path(), &["views/a.tanda.html"]);
    assert_eq!(
        (out.code, out.err.trim()),
        (2, "tanda: views/a.tanda.html is a view, and a program uses it. `tanda check views/a.tanda.html` checks it")
    );
}

/// Starts again when a file is saved, and only when it is right.
#[test]
fn a_program_is_started_again_when_it_is_saved() {
    let dir = project();
    put(dir.path(), "a.tanda.html", "@view a(n: Int)\n<b>{n}</b>\n");
    put(dir.path(), "app.tanda", "use \"a.tanda.html\";\nprint(render_html(a(1)));\nloop { }");
    let mut child = command(dir.path(), &["--watch", "app.tanda"]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines().map(Result::unwrap);
    let mut err = BufReader::new(child.stderr.take().unwrap()).lines().map(Result::unwrap);
    // When something is not said, the wait for it ends too.
    let child = std::sync::Arc::new(std::sync::Mutex::new(child));
    let late = child.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(40));
        let _ = late.lock().unwrap().kill();
    });
    assert_eq!(out.next().unwrap(), "<b>1</b>");
    put(dir.path(), "a.tanda.html", "@view a(n: Int)\n<b>{m}</b>\n");
    assert!(err.next().unwrap().starts_with("a.tanda.html: C010 2:5"));
    assert_eq!(err.by_ref().nth(1).unwrap(), "the program from before goes on");
    put(dir.path(), "a.tanda.html", "@view a(n: Int)\n<i>{n}</i>\n");
    assert_eq!(err.next().unwrap(), "a.tanda.html: started again");
    assert_eq!(out.next().unwrap(), "<i>1</i>");
    child.lock().unwrap().kill().unwrap();
    child.lock().unwrap().wait().unwrap();
    let wrong = tanda(dir.path(), &["--watch", "-e", "1"]);
    assert_eq!((wrong.code, wrong.err.trim()), (2, "tanda: --watch goes with running a FILE, and not with --plan or --json"));
}

/// The machine writes each value straight at the end of the page. What that costs in steps is what it costs to make the text of the value
/// and then add it, as SPEC.md counts it: the same on every computer, and in every version.
#[test]
fn a_value_counts_the_same_however_it_is_written() {
    let dir = project();
    put(dir.path(), "v.tanda.html", "@view page(s: Str, xs: [Str])\n<b title={s}>{s}@for x in xs {{x}}</b>\n");
    let run = |steps: &str| {
        let program = "use \"v.tanda.html\";\nlet s = \"<\".repeat(3000);\nprint(render_html(page(s, [s, s])).len())";
        tanda(dir.path(), &["--steps", steps, "-e", program])
    };
    let enough = run("239");
    assert_eq!((enough.err.as_str(), enough.out.trim_end()), ("", "48016"));
    let short = run("238");
    assert!(short.err.contains("R009") && short.out.is_empty(), "{}{}", short.err, short.out);
}

const LATER: &str = "needs listen
import web;
use \"p.tanda.html\";
fn slow(n: Int) -> Int { wait(0.3); n }
@page(\"/p\")
fn page() -> HtmlNode {
  let unused = later(|| text(\"unused\"), text(\"\"));
  shop()
}
@action(\"/part\")
fn sent() -> HtmlNode { shop() }
@get(\"/part\")
fn part() -> HttpResponse { http_html(200, render_html(shop())) }
@get(\"/quick\")
fn quick() -> Str { \"quick\" }
web_serve(\"127.0.0.1:0\")
";

/// A page comes before its slow parts, and who cannot take parts gets all of it at once.
#[test]
fn parts_that_come_later() {
    use std::io::{Read, Write};
    let dir = project();
    let view = "@view shop()\n<h1>h</h1>@later { <b>{slow(1)}</b> } @else { <i>soon</i> }@later { {slow(2)} }@later { {1 / (slow(3) - 3)} } @else { <u>no</u> }\n";
    put(dir.path(), "p.tanda.html", view);
    put(dir.path(), "app.tanda", LATER);
    // Outside of a page they are made at once.
    let out = tanda(dir.path(), &["-e", "use \"p.tanda.html\"; fn slow(n: Int) -> Int { n + 1 }\nprint(render_html(shop()))"]);
    assert_eq!((out.err.as_str(), out.out.as_str()), ("", "<h1>h</h1> <b>2</b> 3 1\n"));
    let server = Server::start(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"]);
    let open = || std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();

    // Two requests at once on one connection: the second answer waits for the end of the first page.
    let mut stream = open();
    write!(stream, "GET /p HTTP/1.1\r\nHost: x\r\n\r\nGET /quick HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut bytes = [0; 65536];
    let mut first = String::new();
    while !first.contains("</noscript>") {
        let n = stream.read(&mut bytes).unwrap();
        first.push_str(std::str::from_utf8(&bytes[..n]).unwrap());
    }
    assert!(first.contains("Transfer-Encoding: chunked") && first.contains("url=/p?tanda-whole=1"), "{first}");
    assert!(first.contains("<h1>h</h1><!--tanda-later 2--> <i>soon</i><!--/tanda-later 2-->") && !first.contains("<b>1</b>"), "{first}");
    // Somebody else is served before this page is ready.
    let begin = std::time::Instant::now();
    assert_eq!(server.ask("GET", "/quick", "", "").2, "\"quick\"");
    let others = begin.elapsed();
    let mut rest = String::new();
    stream.read_to_string(&mut rest).unwrap();
    assert!(others < begin.elapsed(), "{others:?}");
    let parts = "<template data-tanda-part=\"2\"> <b>1</b></template>|<template data-tanda-part=\"3\"> 2</template>|<template data-tanda-part=\"4\" data-tanda-failed></template>";
    let places: Vec<_> = parts.split('|').map(|part| rest.find(part).unwrap_or_else(|| panic!("{part}\n{rest}"))).collect();
    assert!(places.is_sorted() && !rest.contains("unused") && !rest.contains("division"), "{rest}");
    let end = rest.find("</body></html>\r\n0\r\n\r\nHTTP/1.1 200 OK").unwrap_or_else(|| panic!("{rest}"));
    assert!(end > places[2] && rest.ends_with("\"quick\""), "{rest}");

    // All of it at once, and what failed stays as it was.
    let mut old = open();
    write!(old, "GET /p HTTP/1.0\r\nHost: x\r\n\r\n").unwrap();
    let mut text = String::new();
    old.read_to_string(&mut text).unwrap();
    assert!(text.contains("Content-Length") && text.contains("<h1>h</h1>") && !text.contains("template data"), "{text}");
    for (method, path) in [("GET", "/p?tanda-whole=1"), ("GET", "/part")] {
        let (status, _, body) = server.ask(method, path, "", "");
        let plain = body.replace(|c: char| c == '\n', "");
        assert!(
            status == 200 && plain.contains("<b>1</b> 2") && plain.contains("<u>no</u>") && !plain.contains("<template"),
            "{path} {status} {body}"
        );
    }
    // An action that fails changes nothing in the page.
    assert_eq!(server.ask("POST", "/part", "{}", "").0, 500);
}

#[test]
fn parts_that_are_kept() {
    let dir = project();
    let view = "@view menu(n: Int)\n@cache \"menu\", 60 { <b>{made(n)}</b>@later { l } }\n@view short(n: Int)\n@cache f\"short {n}\", 0.05 { {made(n)} }\n";
    put(dir.path(), "m.tanda.html", view);
    let program = "use \"m.tanda.html\";
fn made(n: Int) -> Int { print(f\"made {n}\"); n }
let show = |node: HtmlNode| print(render_html(node).trim());
show(menu(1)); show(menu(2));
html_forget(\"menu\"); show(menu(3)); html_forget(\"nothing\");
show(short(4)); show(short(4)); show(short(5)); wait(0.1); show(short(4));
let failed = try { html_cached(\"bad\", 60, || text(f\"{1 / 0}\")) };
show(html_cached(\"bad\", 60, || text(\"good\")))";
    let out = tanda(dir.path(), &["-e", program]);
    let wanted = "made 1\n<b>1</b> l\n<b>1</b> l\nmade 3\n<b>3</b> l\nmade 4\n4\n4\nmade 5\n5\nmade 4\n4\ngood\n";
    assert_eq!((out.err.as_str(), out.out.as_str()), ("", wanted));
}
