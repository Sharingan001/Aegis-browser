//! Protection presets and what this engine can actually enforce for each.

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
const NEEDS_TOR: &str = "it needs Tor routing, which is not built for the new engine yet";
const NEEDS_SANDBOX: &str = "it needs an isolated sandbox, which is not built yet";

#[rustfmt::skip]
pub const PRESETS: &[Preset] = &[
    Preset { name: "standard",         label: "Standard",         surface: Surface::S1, identity: "I3", network: "N1", blocked: None },
    Preset { name: "guarded",          label: "Guarded",          surface: Surface::S2, identity: "I3", network: "N1", blocked: None },
    Preset { name: "banking",          label: "Banking",          surface: Surface::S2, identity: "I3", network: "N1", blocked: None },
    Preset { name: "strict",           label: "Strict",           surface: Surface::S3, identity: "I2", network: "N1", blocked: Some(NEEDS_IDENTITY) },
    Preset { name: "research_tor",     label: "Research (Tor)",   surface: Surface::S1, identity: "I2", network: "N2", blocked: Some(NEEDS_TOR) },
    Preset { name: "research_strict",  label: "Research strict",  surface: Surface::S3, identity: "I2", network: "N2", blocked: Some(NEEDS_TOR) },
    Preset { name: "detonation",       label: "Detonation",       surface: Surface::S4, identity: "I2", network: "N2", blocked: Some(NEEDS_SANDBOX) },
    Preset { name: "detonation_local", label: "Detonation local", surface: Surface::S4, identity: "I4", network: "N1", blocked: Some(NEEDS_SANDBOX) },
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

    pub fn https_only(&self) -> bool {
        self.surface >= Surface::S2
    }

    /// Link Cleaner, Site X-ray and Session Sweeper. Banking runs without them,
    /// as it ran without extensions before. The download check is not optional.
    pub fn has_modules(&self) -> bool {
        !self.is_banking()
    }

    /// Presets a page of this one can be handed to: stricter ones that can start.
    pub fn stricter(&self) -> Vec<&'static Preset> {
        PRESETS
            .iter()
            .filter(|p| p.blocked.is_none() && !p.is_banking() && p.surface > self.surface)
            .collect()
    }

    /// Plain statements about this preset, for the posture panel.
    pub fn posture(&self) -> Vec<(bool, &'static str)> {
        vec![
            (
                self.https_only(),
                "Unencrypted pages are refused (except on this computer)",
            ),
            (true, "Certificate errors cannot be clicked through"),
            (
                self.is_banking(),
                "No optional modules (Link Cleaner, Site X-ray, Session Sweeper)",
            ),
            (
                true,
                "Features that need a site permission are off (location, camera, notifications)",
            ),
            (true, "Separate cookies and storage for this preset"),
            (self.is_banking(), "No other window can send a page here"),
            (
                true,
                "Names are looked up over encrypted DNS only (Quad9, unless settings.json names another)",
            ),
            (
                true,
                "WebSockets to named sites are refused, because they would use unencrypted DNS",
            ),
            (true, "Blocks and changes are written to a sealed audit log"),
            (
                true,
                "Downloads are checked and marked as coming from the internet",
            ),
            (false, "Fingerprinting protection (not built yet)"),
            (false, "Page code kept in a Windows sandbox (not built yet)"),
        ]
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
        assert_eq!(startable, ["standard", "guarded", "banking"]);
        assert!(
            Preset::startable("research_tor")
                .unwrap_err()
                .contains("Tor")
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
    }
}
