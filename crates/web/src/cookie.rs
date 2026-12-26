//! Cookies (RFC 6265): reading the header `Cookie` of a request, and writing `Set-Cookie` for an answer with every part checked.
use crate::request::is_token;
use crate::response::http_date;
use std::fmt;

/// The pairs of a header `Cookie`, in their order: `SID=31d4; lang=en` gives `("SID", "31d4")` and `("lang", "en")`.
///
/// Browsers send what scripts and old servers once stored, so this does not refuse: a piece that has no `=` or no name, or a
/// name that is not a word, is passed over, and the others are kept. A value in double quotes comes without them.
/// Values are not decoded: what a cookie means is up to who set it.
pub fn parse_cookies(header: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for piece in header.split(';') {
        let Some((name, value)) = piece.split_once('=') else { continue };
        let (name, value) = (name.trim_matches([' ', '\t']), value.trim_matches([' ', '\t']));
        if !is_token(name.as_bytes()) {
            continue;
        }
        let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
        out.push((name.to_string(), value.to_string()));
    }
    out
}

/// Where a browser sends a cookie when the request comes from another site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

/// Why a `Set-Cookie` was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CookieError {
    Name,
    Value,
    Path,
    Domain,
    /// `SameSite=None` and a name that begins with `__Secure-` or `__Host-` need `Secure`: a browser drops the cookie otherwise.
    NeedsSecure,
    /// A name that begins with `__Host-` needs `Path=/` and no `Domain`.
    HostPrefix,
}

impl fmt::Display for CookieError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            CookieError::Name => "the name of a cookie is a word without spaces and without signs such as = ; ,",
            CookieError::Value => {
                "the value of a cookie is visible ASCII without space, comma, semicolon, quote and backslash: encode it first"
            }
            CookieError::Path => "the path of a cookie begins with / and is ASCII without semicolon and control characters",
            CookieError::Domain => "the domain of a cookie is names of letters, digits and - with dots between them",
            CookieError::NeedsSecure => "this cookie needs Secure: SameSite=None and the names __Secure- and __Host- ask for it",
            CookieError::HostPrefix => "a cookie whose name begins with __Host- needs the path / and no domain",
        })
    }
}

/// One cookie to set. The fields are public: fill in what is needed, and `to_header` checks all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetCookie {
    pub name: String,
    pub value: String,
    pub path: Option<String>,
    pub domain: Option<String>,
    /// Seconds that the cookie lives. Zero or less takes the cookie away.
    pub max_age: Option<i64>,
    /// When the cookie ends, in seconds since 1970 in UTC. The caller gives the time: this crate reads no clock.
    pub expires: Option<u64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<SameSite>,
}

impl SetCookie {
    pub fn new(name: &str, value: &str) -> SetCookie {
        SetCookie {
            name: name.to_string(),
            value: value.to_string(),
            path: None,
            domain: None,
            max_age: None,
            expires: None,
            secure: false,
            http_only: false,
            same_site: None,
        }
    }

    /// The value for a header `Set-Cookie`, or what is wrong with the cookie.
    pub fn to_header(&self) -> Result<String, CookieError> {
        // RFC 6265, 4.1.1: the name is a token
        if !is_token(self.name.as_bytes()) {
            return Err(CookieError::Name);
        }
        // The same section: the bytes that a value may have
        let octet = |b: u8| matches!(b, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e);
        if !self.value.bytes().all(octet) {
            return Err(CookieError::Value);
        }
        let mut out = format!("{}={}", self.name, self.value);
        if let Some(path) = &self.path {
            if !path.starts_with('/') || !path.bytes().all(|b| (0x20..0x7f).contains(&b) && b != b';') {
                return Err(CookieError::Path);
            }
            out.push_str(&format!("; Path={path}"));
        }
        if let Some(domain) = &self.domain {
            let label = |l: &str| {
                !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            };
            if !domain.split('.').all(label) {
                return Err(CookieError::Domain);
            }
            out.push_str(&format!("; Domain={domain}"));
        }
        if let Some(seconds) = self.max_age {
            out.push_str(&format!("; Max-Age={seconds}"));
        }
        if let Some(seconds) = self.expires {
            out.push_str(&format!("; Expires={}", http_date(seconds)));
        }
        let prefix = |p: &str| self.name.starts_with(p);
        if !self.secure && (self.same_site == Some(SameSite::None) || prefix("__Secure-") || prefix("__Host-")) {
            return Err(CookieError::NeedsSecure);
        }
        if prefix("__Host-") && (self.path.as_deref() != Some("/") || self.domain.is_some()) {
            return Err(CookieError::HostPrefix);
        }
        if self.secure {
            out.push_str("; Secure");
        }
        if self.http_only {
            out.push_str("; HttpOnly");
        }
        match self.same_site {
            Some(SameSite::Strict) => out.push_str("; SameSite=Strict"),
            Some(SameSite::Lax) => out.push_str("; SameSite=Lax"),
            Some(SameSite::None) => out.push_str("; SameSite=None"),
            None => {}
        }
        Ok(out)
    }
}
