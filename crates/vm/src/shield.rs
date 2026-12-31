//! What `web_serve` adds to every answer to protect the visitor, and which pages of other sites it listens to.
//!
//! A browser sends the cookies of a visitor along with what a page of any other site asks it to send. So a request that changes something
//! counts only when it comes from a page of this server, from no page at all, or from a site that `web_allow_origin` named. The browser
//! itself says where it comes from, in headers that a page cannot write, so no token has to be carried through the forms.
use tanda_web::request::Request;
use tanda_web::response::Response;

/// For answers that are HTML and have no policy of their own. It breaks no page: scripts stay as they are.
const HTML_POLICY: &str = "object-src 'none'; base-uri 'none'; frame-ancestors 'self'";
/// So many seconds a browser remembers what a preflight said.
const REMEMBER: &str = "600";
/// Any site, for an API that is open to all. Cookies do not come along then.
const ANY: &str = "*";

/// The origin that a program names, as browsers write it: `https://app.example.com`, with the port when it has another one.
pub fn origin(text: &str) -> Result<String, String> {
    if text == ANY {
        return Ok(text.into());
    }
    let wrong = || format!("{text:?} is no origin: write it as https://app.example.com, without a path, or \"*\" for all sites");
    let (scheme, host) = text.split_once("://").ok_or_else(wrong)?;
    let (scheme, host) = (scheme.to_ascii_lowercase(), host.to_ascii_lowercase());
    let fits = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']');
    if !matches!(scheme.as_str(), "http" | "https") || host.is_empty() || !host.bytes().all(fits) {
        return Err(wrong());
    }
    // A browser leaves the usual port away.
    let usual = if scheme == "https" { ":443" } else { ":80" };
    Ok(format!("{scheme}://{}", host.strip_suffix(usual).unwrap_or(&host)))
}

fn named<'a>(request: &'a Request, origins: &[String]) -> Option<&'a str> {
    let from = request.headers.get("origin")?;
    origins.iter().any(|origin| origin == from).then_some(from)
}

/// The site whose page sent this request, when it is not one that may change something here. The text is empty when the browser says that
/// it is another site and not which one.
pub fn stranger(request: &Request, origins: &[String]) -> Option<String> {
    let from = request.headers.get("origin");
    let own = match request.headers.get("sec-fetch-site") {
        Some(site) => matches!(site, "same-origin" | "none"),
        // An older browser, or an address that is not safe. A program that is no browser sends neither of the two.
        None => match from {
            None => true,
            Some(from) => from.split_once("://").is_some_and(|(_, host)| request.host().is_some_and(|own| own.eq_ignore_ascii_case(host))),
        },
    };
    if own || named(request, origins).is_some() {
        return None;
    }
    // Open to all is open to who shows a key of its own, and not to who borrows the cookies of a visitor.
    if origins.iter().any(|origin| origin == ANY) && request.headers.get("cookie").is_none() {
        return None;
    }
    Some(from.and_then(|from| origin(from).ok()).unwrap_or_default())
}

/// Which site may read the answer, for the header `Access-Control-Allow-Origin`
fn reader<'a>(request: &'a Request, origins: &[String]) -> Option<&'a str> {
    request.headers.get("origin")?;
    named(request, origins).or_else(|| origins.iter().any(|origin| origin == ANY).then_some(ANY))
}

fn let_read(response: &mut Response, request: &Request, origins: &[String]) {
    let Some(who) = reader(request, origins) else { return };
    let _ = response.set("Access-Control-Allow-Origin", who);
    if who != ANY {
        let _ = response.set("Access-Control-Allow-Credentials", "true");
    }
}

/// The answer to a browser that asks before it sends. Who is not named learns the methods, and nothing that lets a page go on.
pub fn preflight(request: &Request, methods: &str, origins: &[String]) -> Response {
    let mut response = Response::new(204);
    let _ = response.set("Allow", methods);
    if reader(request, origins).is_some() {
        let headers = request.headers.get("access-control-request-headers").unwrap_or("Content-Type, Authorization");
        let _ = response.set("Access-Control-Allow-Methods", methods);
        let _ = response.set("Access-Control-Allow-Headers", headers);
        let _ = response.set("Access-Control-Max-Age", REMEMBER);
    }
    response
}

/// The answer as it leaves. What the program has set itself stays.
pub fn finish(mut response: Response, request: &Request, origins: &[String]) -> Response {
    let mut usual = |name: &str, value: &str| {
        if response.header(name).is_none() {
            let _ = response.set(name, value);
        }
    };
    // A file that a visitor sent in as a picture does not run as a script.
    usual("X-Content-Type-Options", "nosniff");
    // Addresses can have names and keys in them. Other sites only learn the host.
    usual("Referrer-Policy", "strict-origin-when-cross-origin");
    let html = response.header("content-type").is_some_and(|kind| kind.to_ascii_lowercase().starts_with("text/html"));
    if html && response.header("content-security-policy").is_none() {
        let _ = response.set("Content-Security-Policy", HTML_POLICY);
    }
    if response.header("access-control-allow-origin").is_none() {
        let_read(&mut response, request, origins);
    }
    // The same address answers differently for different sites, and a store in between has to know.
    if origins.iter().any(|origin| origin != ANY) {
        let vary = match response.header("vary") {
            Some(before) if before.split(',').any(|name| matches!(name.trim().to_ascii_lowercase().as_str(), "origin" | "*")) => None,
            Some(before) => Some(format!("{before}, Origin")),
            None => Some("Origin".to_string()),
        };
        if let Some(vary) = vary {
            let _ = response.set("Vary", &vary);
        }
    }
    response
}

/// Is it a mark that shows a text in another order than it has?
pub fn turns(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// For the output, where a line of a visitor must not look like one of the server.
pub fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || turns(c) { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanda_web::request::{parse, Limits, Step};

    fn ask(method: &str, headers: &str) -> Request {
        let text = format!("{method} /a HTTP/1.1\r\nHost: shop.example:8080\r\n{headers}\r\n");
        match parse(text.as_bytes(), &Limits::default()) {
            Ok(Step::Done { request, .. }) => request,
            other => panic!("{other:?}"),
        }
    }

    fn sites(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| origin(text).unwrap()).collect()
    }

    #[test]
    fn an_origin_is_a_scheme_and_a_host() {
        assert_eq!(origin("https://App.Example.com").unwrap(), "https://app.example.com");
        assert_eq!(origin("https://a.example:443").unwrap(), "https://a.example");
        assert_eq!(origin("http://localhost:3000").unwrap(), "http://localhost:3000");
        for bad in [
            "",
            "a.example",
            "https://",
            "https://a.example/",
            "https://a.example/x",
            "ftp://a.example",
            "null",
            "https://*.a.example",
            "https://a\r\nb",
        ] {
            assert!(origin(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_pages_of_this_server_change_something() {
        let none = sites(&[]);
        for fine in [
            "",
            "Sec-Fetch-Site: same-origin\r\nOrigin: http://shop.example:8080\r\n",
            "Sec-Fetch-Site: none\r\n",
            "Origin: http://shop.example:8080\r\n",
            // Behind a proxy with TLS the scheme differs, and the host is the same.
            "Origin: https://SHOP.example:8080\r\n",
        ] {
            assert_eq!(stranger(&ask("POST", fine), &none), None, "{fine}");
        }
        for (bad, from) in [
            ("Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n", "https://evil.example"),
            ("Sec-Fetch-Site: same-site\r\nOrigin: http://other.shop.example\r\n", "http://other.shop.example"),
            ("Sec-Fetch-Site: cross-site\r\n", ""),
            ("Origin: https://evil.example\r\n", "https://evil.example"),
            ("Origin: http://shop.example\r\n", "http://shop.example"),
            ("Origin: http://shop.example:8080.evil.example\r\n", "http://shop.example:8080.evil.example"),
            ("Origin: null\r\n", ""),
        ] {
            assert_eq!(stranger(&ask("POST", bad), &none), Some(from.to_string()), "{bad}");
        }
    }

    #[test]
    fn a_named_site_may_and_all_sites_may_without_cookies() {
        let from = |more: &str| ask("POST", &format!("Sec-Fetch-Site: cross-site\r\nOrigin: https://app.example\r\n{more}"));
        let app = sites(&["https://app.example"]);
        assert_eq!(stranger(&from("Cookie: a=b\r\n"), &app), None);
        assert!(stranger(&from(""), &sites(&["https://other.example"])).is_some());
        assert_eq!(stranger(&from(""), &sites(&["*"])), None);
        assert!(stranger(&from("Cookie: a=b\r\n"), &sites(&["*"])).is_some());
        assert_eq!(stranger(&from("Cookie: a=b\r\n"), &sites(&["*", "https://app.example"])), None);
    }

    #[test]
    fn a_preflight_opens_nothing_by_itself() {
        let request = ask("OPTIONS", "Origin: https://app.example\r\nAccess-Control-Request-Headers: X-A\r\n");
        let closed = finish(preflight(&request, "POST, OPTIONS", &[]), &request, &[]);
        assert_eq!(closed.header("allow"), Some("POST, OPTIONS"));
        assert!(!closed.headers().iter().any(|(name, _)| name.starts_with("Access-Control")), "{closed:?}");
        let app = sites(&["https://app.example"]);
        let open = finish(preflight(&request, "POST, OPTIONS", &app), &request, &app);
        assert_eq!(open.header("access-control-allow-origin"), Some("https://app.example"));
        assert_eq!(open.header("access-control-allow-headers"), Some("X-A"));
        assert_eq!((open.header("access-control-allow-credentials"), open.header("vary")), (Some("true"), Some("Origin")));
        let all = sites(&["*"]);
        let open = finish(preflight(&request, "POST, OPTIONS", &all), &request, &all);
        assert_eq!((open.header("access-control-allow-origin"), open.header("access-control-allow-credentials")), (Some("*"), None));
    }

    #[test]
    fn what_the_program_says_stays() {
        let request = ask("GET", "");
        let html = Response::new(200).with("Content-Type", "text/html").unwrap();
        let usual = finish(html.clone(), &request, &[]);
        assert_eq!(usual.header("content-security-policy"), Some(HTML_POLICY));
        assert_eq!(usual.header("x-content-type-options"), Some("nosniff"));
        let own = html.with("content-security-policy", "default-src 'none'").unwrap().with("Referrer-Policy", "no-referrer").unwrap();
        let own = finish(own, &request, &[]);
        assert_eq!(
            (own.header("content-security-policy"), own.header("referrer-policy")),
            (Some("default-src 'none'"), Some("no-referrer"))
        );
        assert_eq!(finish(Response::text(200, "a"), &request, &[]).header("content-security-policy"), None);
        let varied = Response::text(200, "a").with("Vary", "Accept").unwrap();
        assert_eq!(finish(varied, &request, &sites(&["https://a.example"])).header("vary"), Some("Accept, Origin"));
    }

    #[test]
    fn a_line_of_the_output_is_one_line() {
        assert_eq!(one_line("a\r\n500 b\x1b[2J"), "a  500 b [2J");
        assert_eq!(one_line("a\u{202e}b\u{2067}c\u{200f}"), "a b c ");
    }
}
