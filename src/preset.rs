//! Protection presets and what this engine can actually enforce for each.

use crate::settings::{RESOLVERS, Settings};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Surface {
    S1 = 1,
    S2,
    S3,
    S4,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub label: &'static str,
    pub surface: Surface,
    pub identity: &'static str,
    pub network: &'static str,
    /// Why the preset cannot start yet. A preset whose promises cannot be kept
    /// refuses to run; it never starts with weaker protection.
    pub blocked: Option<&'static str>,
}

const NEEDS_IDENTITY: &str =
    "it needs a uniform browser fingerprint, which the new engine does not provide yet";
const NEEDS_S4: &str = "it needs the strictest surface level and a protected browser fingerprint, which are not built yet";

#[rustfmt::skip]
pub const PRESETS: &[Preset] = &[
    Preset { name: "standard",         label: "Standard",         surface: Surface::S1, identity: "I3", network: "N1", blocked: None },
    Preset { name: "guarded",          label: "Guarded",          surface: Surface::S2, identity: "I3", network: "N1", blocked: None },
    Preset { name: "banking",          label: "Banking",          surface: Surface::S2, identity: "I3", network: "N1", blocked: None },
    Preset { name: "strict",           label: "Strict",           surface: Surface::S3, identity: "I2", network: "N1", blocked: Some(NEEDS_IDENTITY) },
    Preset { name: "research_tor",     label: "Research (Tor)",   surface: Surface::S1, identity: "I2", network: "N2", blocked: None },
    Preset { name: "research_strict",  label: "Research strict",  surface: Surface::S3, identity: "I2", network: "N2", blocked: Some(NEEDS_IDENTITY) },
    Preset { name: "detonation",       label: "Detonation",       surface: Surface::S4, identity: "I2", network: "N2", blocked: Some(NEEDS_S4) },
    Preset { name: "detonation_local", label: "Detonation local", surface: Surface::S4, identity: "I4", network: "N1", blocked: Some(NEEDS_S4) },
];

impl Preset {
    /// Finds a preset that is allowed to start.
    pub fn startable(name: &str) -> Result<&'static Preset, String> {
        let preset = PRESETS.iter().find(|p| p.name == name).ok_or_else(|| {
            let names: Vec<_> = PRESETS.iter().map(|p| p.name).collect();
            format!(
                "unknown preset '{name}'. Choose one of: {}",
                names.join(", ")
            )
        })?;
        match preset.blocked {
            None => Ok(preset),
            Some(why) => Err(format!("{} cannot start: {why}.", preset.label)),
        }
    }

    pub fn is_banking(&self) -> bool {
        self.name == "banking"
    }

    /// All traffic goes through Tor, and nothing about the visit is kept.
    pub fn uses_tor(&self) -> bool {
        self.network == "N2"
    }

    /// With Tor also below S2, because a stranger's computer passes the traffic on.
    pub fn https_only(&self) -> bool {
        self.surface >= Surface::S2 || self.uses_tor()
    }

    /// Link Cleaner, Site X-ray and Session Sweeper. Banking runs without them,
    /// as it ran without extensions before. The download check is not optional.
    pub fn has_modules(&self) -> bool {
        !self.is_banking()
    }

    /// Whether other windows may hand pages to this one.
    pub fn takes_pages(&self) -> bool {
        !self.is_banking() && !self.uses_tor()
    }

    /// Presets a page of this one can be handed to: stricter ones that can start.
    /// A page opened through Tor never moves to a window without it.
    pub fn stricter(&self) -> Vec<&'static Preset> {
        PRESETS
            .iter()
            .filter(|p| p.blocked.is_none() && !p.is_banking() && p.surface > self.surface)
            .filter(|p| p.uses_tor() || !self.uses_tor())
            .collect()
    }

    /// Without a choice of the user, every preset but Banking keeps a history.
    pub fn keeps_history(&self, settings: &Settings) -> bool {
        settings.keep_history.unwrap_or(!self.is_banking())
    }

    /// Plain statements about this preset, for the posture panel. `keeps_data` is
    /// false in a window that forgets everything when it closes.
    pub fn posture(&self, keeps_data: bool, settings: &Settings) -> Vec<(bool, String)> {
        let resolver = settings.dns_resolver.as_str();
        let resolver = RESOLVERS
            .iter()
            .find(|(_, address)| *address == resolver)
            .map_or(resolver, |(name, _)| name);
        let names = format!("Names are looked up over encrypted DNS only, at {resolver}");
        let lines = [
            (
                self.https_only() || settings.https_only,
                if self.uses_tor() {
                    "Unencrypted pages are refused (except onion addresses, which Tor encrypts)"
                } else {
                    "Unencrypted pages are refused (except on this computer)"
                },
            ),
            (true, "Certificate errors cannot be clicked through"),
            (
                true,
                "Link Guard looks for signs of phishing before a page is requested (finding none does not make a site safe)",
            ),
            (
                self.is_banking(),
                "No optional modules (Link Cleaner, Site X-ray, Session Sweeper)",
            ),
            (
                true,
                "Features that need a site permission are off (location, camera, notifications)",
            ),
            (
                true,
                if keeps_data {
                    "Cookies and storage are separate from every other preset and Cell"
                } else {
                    "Cookies, site data and visits are forgotten when this window closes (downloaded files stay)"
                },
            ),
            (
                true,
                if settings.cross_site_cookies.is_empty() {
                    "Sites inside other sites get no cookies and no storage"
                } else {
                    "Sites inside other sites get no cookies and no storage, except where you allowed it"
                },
            ),
            (
                settings.block_ads,
                if settings.ads_allowed.is_empty() {
                    "Requests for known ads and trackers are blocked"
                } else {
                    "Requests for known ads and trackers are blocked, except where you allowed them"
                },
            ),
            (
                true,
                if settings.near_allowed.is_empty() || self.uses_tor() {
                    "Sites cannot reach this computer or other devices in your network"
                } else {
                    "Sites cannot reach this computer or other devices in your network, except where you allowed it"
                },
            ),
            (!self.takes_pages(), "No other window can send a page here"),
            (
                true,
                if self.uses_tor() {
                    "All traffic goes through Tor, on a separate path for each site, or not at all"
                } else {
                    &names
                },
            ),
            (
                true,
                if self.uses_tor() {
                    "WebSockets are refused, because they would bypass Tor"
                } else {
                    "WebSockets to named sites are refused, because they would use unencrypted DNS"
                },
            ),
            (true, "Blocks and changes are written to a sealed audit log"),
            (
                true,
                "Downloads are checked and marked as coming from the internet",
            ),
            (
                true,
                "Pages get the same answers about processors, screen and fonts on every computer, and changed canvas pictures",
            ),
            (
                false,
                "Hiding which browser this is (sites can tell that it is Aegis)",
            ),
            (
                true,
                "Page code runs in a Windows sandbox that cannot open your files",
            ),
            (
                self.uses_tor(),
                "Your IP address is hidden from sites (without Tor, sites can tell that your Cells share one address)",
            ),
            (
                !keeps_data || !self.keeps_history(settings),
                "No list of the pages you visit is kept",
            ),
            (
                self.surface >= Surface::S3 || settings.plain_scripts,
                "Scripts run without speed-ups and WebAssembly, which attackers like to use",
            ),
        ];
        lines
            .into_iter()
            .map(|(on, text)| (on, text.to_owned()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_that_cannot_keep_their_promise_do_not_start() {
        let startable: Vec<_> = PRESETS
            .iter()
            .filter(|p| Preset::startable(p.name).is_ok())
            .map(|p| p.name)
            .collect();
        assert_eq!(
            startable,
            ["standard", "guarded", "banking", "research_tor"]
        );
        assert!(
            Preset::startable("research_strict")
                .unwrap_err()
                .contains("fingerprint")
        );
        assert!(Preset::startable("nope").unwrap_err().contains("unknown"));
    }

    #[test]
    fn banking_is_the_tightest_startable_preset() {
        let banking = Preset::startable("banking").unwrap();
        assert!(banking.https_only());
        assert!(!banking.has_modules());
        assert!(!Preset::startable("standard").unwrap().https_only());
    }

    #[test]
    fn pages_go_only_to_stricter_presets_that_can_start() {
        let names = |from: &str| {
            let preset = Preset::startable(from).unwrap();
            let names: Vec<_> = preset.stricter().iter().map(|p| p.name).collect();
            names
        };
        assert_eq!(names("standard"), ["guarded"]);
        assert!(names("guarded").is_empty());
        assert!(names("banking").is_empty());
        assert!(names("research_tor").is_empty());
    }
}
