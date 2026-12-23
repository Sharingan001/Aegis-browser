//! Link Cleaner: removes tracking parameters before a page is requested.

use std::collections::BTreeMap;

use url::{Url, form_urlencoded};

#[rustfmt::skip]
const TRACKING: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "mc_eid", "mc_cid", "igshid", "yclid",
    "_hsenc", "_hsmi", "ref_src", "ref_url", "vero_id", "spm", "si",
];
const TRACKING_PREFIXES: &[&str] = &["utm_", "pk_", "mtm_", "hsa_"];

/// Site (or `*`) to the parameters that must stay on it.
pub type KeepMap = BTreeMap<String, Vec<String>>;

fn is_kept(host: &str, param: &str, keep: &KeepMap) -> bool {
    keep.iter().any(|(site, params)| {
        let site = site.trim().to_lowercase();
        let site = site
            .strip_prefix("*.")
            .or(site.strip_prefix('.'))
            .unwrap_or(&site);
        let applies = site == "*"
            || host == site
            || host.strip_suffix(site).is_some_and(|h| h.ends_with('.'));
        applies && params.iter().any(|p| p.eq_ignore_ascii_case(param))
    })
}

/// Returns the cleaned address and the removed parameter names, or `None` when
/// there is nothing to remove. Everything else in the address stays byte for byte.
pub fn clean(url: &Url, keep: &KeepMap) -> Option<(Url, Vec<String>)> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_lowercase();
    let mut removed = Vec::new();
    let kept: Vec<&str> = url
        .query()?
        .split('&')
        .filter(|pair| {
            let Some((name, _)) = form_urlencoded::parse(pair.as_bytes()).next() else {
                return true;
            };
            let lower = name.to_lowercase();
            let tracks = TRACKING.contains(&lower.as_str())
                || TRACKING_PREFIXES.iter().any(|p| lower.starts_with(p));
            if tracks && !is_kept(&host, &lower, keep) {
                removed.push(name.into_owned());
                return false;
            }
            true
        })
        .collect();
    if removed.is_empty() {
        return None;
    }
    let query = kept.join("&");
    let mut cleaned = url.clone();
    cleaned.set_query((!query.is_empty()).then_some(&query));
    Some((cleaned, removed))
}

/// A page that forwards to `target` without revealing the original address.
/// The engine cannot redirect an intercepted request, so this stands in for it.
pub fn forwarding_page(target: &Url) -> String {
    // Escaping `<` keeps the address from ever closing the script element.
    let quoted = serde_json::to_string(target.as_str())
        .expect("a string always serializes")
        .replace('<', "\\u003c");
    format!(
        "<!doctype html><title>Cleaning link</title><script>location.replace({quoted})</script>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(url: &str, keep: &KeepMap) -> Option<String> {
        clean(&Url::parse(url).unwrap(), keep).map(|(url, _)| url.into())
    }

    #[test]
    fn strips_trackers_and_leaves_the_rest_untouched() {
        let none = KeepMap::new();
        let (url, removed) = clean(
            &Url::parse("https://shop.example/p?id=7&utm_source=x&q=a%20b+c&FBCLID=1#top").unwrap(),
            &none,
        )
        .unwrap();
        assert_eq!(url.as_str(), "https://shop.example/p?id=7&q=a%20b+c#top");
        assert_eq!(removed, ["utm_source", "FBCLID"]);
        assert_eq!(
            cleaned("https://a.example/?gclid=1", &none).unwrap(),
            "https://a.example/"
        );
        assert_eq!(
            cleaned("https://a.example/?%75tm_id=1&b", &none).unwrap(),
            "https://a.example/?b"
        );
        assert_eq!(cleaned("https://a.example/?id=7", &none), None);
        assert_eq!(cleaned("https://a.example/", &none), None);
        assert_eq!(cleaned("data:text/plain,?utm_source=x", &none), None);
    }

    #[test]
    fn keep_map_applies_to_the_site_and_its_subdomains_only() {
        let keep = KeepMap::from([("*.shop.example".into(), vec!["SPM".into()])]);
        assert_eq!(cleaned("https://shop.example/?spm=1", &keep), None);
        assert_eq!(cleaned("https://m.shop.example/?spm=1", &keep), None);
        assert!(cleaned("https://evilshop.example/?spm=1", &keep).is_some());
        let everywhere = KeepMap::from([("*".into(), vec!["si".into()])]);
        assert_eq!(cleaned("https://any.example/?si=1", &everywhere), None);
    }

    #[test]
    fn forwarding_page_cannot_be_broken_out_of() {
        let url = Url::parse("https://a.example/#</script><script>alert(1)</script>").unwrap();
        let page = forwarding_page(&url);
        assert_eq!(page.matches("</script>").count(), 1);
    }
}
