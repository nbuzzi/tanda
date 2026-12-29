//! Files of views, `x.tanda.html`: what they show, what they refuse, and what comes in from outside.
use super::ecosystem::http_request_full;
use super::{command, project, put, tanda, Out};
use std::io::{BufRead, BufReader};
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
