//! Site X-ray: a passive review of a site's response headers. Only the findings
//! are kept, never header values or cookie contents.

use http::HeaderMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Ok,
    Info,
    Warn,
}

pub type Finding = (Severity, String);

pub fn review(headers: &HeaderMap, https: bool) -> Vec<Finding> {
    use Severity::*;
    let value = |name: &str| {
        let all: Vec<_> = headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();
        all.join(", ").to_lowercase()
    };
    let mut out = Vec::new();
    let mut add = |severity, text: &str| out.push((severity, text.to_owned()));

    if https && value("strict-transport-security").is_empty() {
        add(
            Warn,
            "No HSTS header: browsers are not told to insist on HTTPS for this site",
        );
    }
    let csp = value("content-security-policy");
    if csp.is_empty() {
        add(
            Warn,
            "No Content-Security-Policy: limited protection against injected scripts",
        );
    } else if csp.contains("unsafe-inline") || csp.contains("unsafe-eval") {
        add(
            Info,
            "CSP allows 'unsafe-inline' or 'unsafe-eval', which weakens its protection",
        );
    }
    if value("x-frame-options").is_empty() && !csp.contains("frame-ancestors") {
        add(
            Warn,
            "No clickjacking protection (X-Frame-Options or CSP frame-ancestors)",
        );
    }
    if value("x-content-type-options") != "nosniff" {
        add(Info, "Missing 'X-Content-Type-Options: nosniff'");
    }
    if value("referrer-policy").is_empty() {
        add(Info, "No Referrer-Policy: browser default applies");
    }
    for cookie in headers.get_all("set-cookie") {
        let cookie = String::from_utf8_lossy(cookie.as_bytes());
        let mut parts = cookie
            .split(';')
            .map(|p| p.split('=').next().unwrap_or("").trim());
        let name = parts.next().unwrap_or("").to_owned();
        let flags: Vec<_> = parts.map(str::to_lowercase).collect();
        let lacks = |flag: &str| !flags.iter().any(|f| f == flag);
        if https && lacks("secure") {
            add(Warn, &format!("Cookie '{name}' lacks the Secure flag"));
        }
        if lacks("httponly") {
            add(
                Info,
                &format!("Cookie '{name}' lacks HttpOnly (readable by page scripts)"),
            );
        }
        if lacks("samesite") {
            add(Info, &format!("Cookie '{name}' has no SameSite attribute"));
        }
    }
    // A version is a digit, a dot and another digit, as in "nginx/1.25".
    if value("server")
        .as_bytes()
        .windows(3)
        .any(|w| w[0].is_ascii_digit() && w[1] == b'.' && w[2].is_ascii_digit())
    {
        add(Info, "Server header reveals a version number");
    }
    if out.is_empty() {
        out.push((
            Ok,
            "No common header issues found (this is not a full security assessment)".into(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderName, HeaderValue};

    fn headers(list: &[(&str, &str)]) -> HeaderMap {
        list.iter()
            .map(|(k, v)| {
                (
                    k.parse::<HeaderName>().unwrap(),
                    HeaderValue::from_str(v).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn well_configured_site_is_clean() {
        let found = review(
            &headers(&[
                ("Strict-Transport-Security", "max-age=1"),
                (
                    "Content-Security-Policy",
                    "default-src 'self'; frame-ancestors 'none'",
                ),
                ("X-Content-Type-Options", "nosniff"),
                ("Referrer-Policy", "no-referrer"),
                ("Set-Cookie", "id=1; Secure; HttpOnly; SameSite=Lax"),
                ("Server", "nginx"),
            ]),
            true,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, Severity::Ok);
    }

    #[test]
    fn missing_protections_are_reported_without_cookie_values() {
        let found = review(
            &headers(&[
                ("Set-Cookie", "sid=SECRETVALUE"),
                ("Server", "Apache/2.4.1"),
            ]),
            true,
        );
        let text: String = found.iter().map(|(_, t)| format!("{t}\n")).collect();
        for expected in [
            "HSTS",
            "Content-Security-Policy",
            "clickjacking",
            "Secure flag",
            "HttpOnly",
            "SameSite",
            "version number",
        ] {
            assert!(text.contains(expected), "missing {expected} in:\n{text}");
        }
        assert!(!text.contains("SECRETVALUE") && !text.contains("2.4.1"));
        assert!(
            !review(&HeaderMap::new(), false)
                .iter()
                .any(|(_, t)| t.contains("HSTS"))
        );
    }
}
