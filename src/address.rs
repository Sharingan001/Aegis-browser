//! What an address says by itself: its site, whether it leads to this computer or network, and
//! what typed text means. Nothing here asks a server or knows a setting.

use std::net::{Ipv4Addr, Ipv6Addr};

use servo::is_reg_domain;
use url::Url;

/// The address without a name and password in it, for everything that shows or keeps it.
pub fn without_password(mut url: Url) -> Url {
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url
}

/// The site an address belongs to (`example.co.uk`), or its host for IP
/// addresses and single names.
pub fn site_of(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    if let Some(url::Host::Domain(_)) = url.host() {
        let mut rest = host;
        while !is_reg_domain(rest) {
            match rest.split_once('.') {
                Some((_, parent)) => rest = parent,
                None => return Some(host.to_owned()),
            }
        }
        return Some(rest.to_owned());
    }
    Some(host.to_owned())
}

/// The sites in `text`, which holds names or addresses separated by spaces. Fails with the
/// first word that is neither.
pub fn sites_in(text: &str) -> Result<Vec<String>, String> {
    text.split_whitespace()
        .map(|word| {
            parse_address(word, None)
                .and_then(|url| site_of(&url))
                .ok_or(format!("'{word}' is not a site."))
        })
        .collect()
}

/// Turns typed text into an address. Words become a search with the engine that `search`
/// names; without one they are refused.
pub fn parse_address(text: &str, search: Option<&str>) -> Option<Url> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(url) = Url::parse(text)
        && (matches!(url.scheme(), "http" | "https") || text == "about:blank")
    {
        return Some(url);
    }
    if !text.contains(char::is_whitespace)
        && !text.contains("://")
        && let Ok(mut url) = Url::parse(&format!("https://{text}"))
        && let Some(host) = url.host_str()
    {
        // Few onion services have certificates. Tor encrypts the way to them.
        let bare = host == "localhost" || host.starts_with("127.") || host == "[::1]";
        if bare || is_onion(&url) {
            url.set_scheme("http").ok()?;
            return Some(url);
        }
        if host.contains('.') {
            return Some(url);
        }
    }
    search_url(search?, text)
}

/// The address that searches for `words`. `None` when `template` cannot do that.
pub fn search_url(template: &str, words: &str) -> Option<Url> {
    let words: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
    let (before, after) = template.trim().split_once("%s")?;
    let url = Url::parse(&format!("{before}{words}{after}")).ok()?;
    // The words must not decide which site gets them.
    let fixed = Url::parse(&format!("{before}x{after}")).ok()?;
    (url.scheme() == "https" && url.host_str()? == fixed.host_str()?).then_some(url)
}

/// Tor encrypts the whole way to these. Only its relay connects to them.
pub fn is_onion(url: &Url) -> bool {
    url.domain()
        .is_some_and(|d| d.trim_end_matches('.').ends_with(".onion"))
}

pub fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 198 && matches!(b, 18 | 19))
}

pub fn private_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let inner = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        private_v4(Ipv4Addr::new(a, b, c, d))
    };
    match s {
        // Loopback, unspecified, and IPv4 written as IPv6.
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low] => inner(high, low),
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => inner(high, low),
        // The same, but for a network's own use.
        [0x64, 0xff9b, 1, ..] => true,
        [0x2002, high, low, ..] => inner(high, low),
        [0x2001, 0xdb8, ..] => true,
        // Unique local, link local, site local and multicast.
        [first, ..] => matches!(first >> 8, 0xfc | 0xfd | 0xff) || (first & 0xff00) == 0xfe00,
    }
}

pub fn ends_with_label(name: &str, suffix: &str) -> bool {
    let name = name.trim_end_matches('.');
    name.strip_suffix(suffix)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Names that lead to this computer or network by convention or by design. Any
/// other name can still point there; only asking a name server would tell.
pub fn private_name(name: &str) -> bool {
    [
        "localhost",
        "local",
        "internal",
        "home.arpa",
        "lan",
        "localtest.me",
        "lvh.me",
        "nip.io",
        "sslip.io",
    ]
    .iter()
    .any(|suffix| ends_with_label(name, suffix))
        || name.trim_end_matches('.').is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SEARCH;

    #[test]
    fn typed_text_becomes_an_address_or_a_search() {
        let go = |text: &str| parse_address(text, Some(SEARCH[0].1)).map(String::from);
        assert_eq!(go("example.com").unwrap(), "https://example.com/");
        assert_eq!(
            go(" http://example.com/a ").unwrap(),
            "http://example.com/a"
        );
        assert_eq!(go("localhost:8080/x").unwrap(), "http://localhost:8080/x");
        assert_eq!(go("127.0.0.1:1").unwrap(), "http://127.0.0.1:1/");
        assert_eq!(go("abc.onion").unwrap(), "http://abc.onion/");
        assert_eq!(
            go("rust & servo").unwrap(),
            "https://duckduckgo.com/html/?q=rust+%26+servo"
        );
        assert_eq!(go("about:blank").unwrap(), "about:blank");
        assert_eq!(go(""), None);
        // Never opened directly: these reach the disk or run code.
        assert!(
            go("file:///C:/secret.txt")
                .unwrap()
                .starts_with("https://duckduckgo.com/")
        );
        assert_eq!(parse_address("javascript:alert(1)", None), None);
        assert_eq!(parse_address("two words", None), None);
    }

    #[test]
    fn sites_follow_the_public_suffix_list() {
        let site = |url: &str| site_of(&Url::parse(url).unwrap()).unwrap();
        assert_eq!(site("https://a.b.example.co.uk/"), "example.co.uk");
        assert_eq!(site("https://example.com/"), "example.com");
        assert_eq!(site("http://127.0.0.1:80/"), "127.0.0.1");
        assert_eq!(site("http://localhost/"), "localhost");
        assert_eq!(site_of(&Url::parse("about:blank").unwrap()), None);
        assert_eq!(
            sites_in(" www.example.com https://a.example.co.uk/x?y ").unwrap(),
            ["example.com", "example.co.uk"]
        );
        assert!(sites_in("example.com *").is_err());
    }
}
