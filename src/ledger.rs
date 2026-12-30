//! Trust Ledger: sites whose protection Aegis raised, each with its reasons. Aegis
//! only ever raises it, and only the user lowers it. On a raised site, Link Guard
//! stops at any warning sign from the next page on.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Registrable domain to the time of the last visit, in seconds since 1970.
pub type Visits = BTreeMap<String, u64>;

/// One warning sign. Texts name the evidence, so the user can check it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub points: u32,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[default]
    None,
    /// Shown beside the address.
    Notice,
    /// Stops until the user decides.
    Caution,
    /// Stops, and going on takes a deliberate extra step.
    Block,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub rule: String,
    pub text: String,
    /// Seconds since 1970.
    pub time: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    pub reasons: Vec<Reason>,
    /// The user wants neither cautions nor raised protection here.
    pub quiet: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Lower,
    Quiet,
    WarnAgain,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    pub sites: BTreeMap<String, Site>,
    /// Sites that were encrypted on an earlier visit.
    pub encrypted: BTreeSet<String>,
    /// Where the user agreed to type a password.
    pub passwords: BTreeSet<String>,
    /// Lowered since the window opened.
    #[serde(skip)]
    lowered: BTreeSet<String>,
}

impl Ledger {
    pub fn is_raised(&self, site: &str) -> bool {
        self.sites.get(site).is_some_and(|s| !s.reasons.is_empty())
    }

    pub fn is_quiet(&self, site: &str) -> bool {
        self.sites.get(site).is_some_and(|s| s.quiet)
    }

    /// Adds `findings` as reasons, and returns whether any was new. After the user
    /// lowered a site, only the highest level raises it again in this session.
    pub fn raise(&mut self, site: &str, level: Level, findings: &[Finding], time: u64) -> bool {
        let respected =
            self.is_quiet(site) || (self.lowered.contains(site) && level < Level::Block);
        if site.is_empty() || level < Level::Caution || respected {
            return false;
        }
        let reasons = &mut self.sites.entry(site.into()).or_default().reasons;
        let before = reasons.len();
        for f in findings {
            if reasons.iter().all(|r| r.rule != f.rule) {
                reasons.push(Reason {
                    rule: f.rule.into(),
                    text: f.text.clone(),
                    time,
                });
            }
        }
        reasons.len() > before
    }

    /// Carries out what the user chose.
    pub fn change(&mut self, site: &str, change: Change) {
        match change {
            Change::Lower => {
                self.sites.remove(site);
                self.lowered.insert(site.into());
            }
            Change::Quiet => {
                let quiet = Site {
                    quiet: true,
                    ..Site::default()
                };
                self.sites.insert(site.into(), quiet);
            }
            Change::WarnAgain => {
                self.sites.remove(site);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(rule: &'static str) -> Vec<Finding> {
        vec![Finding {
            rule,
            points: 5,
            text: "why".into(),
        }]
    }

    #[test]
    fn aegis_raises_and_only_the_user_lowers() {
        let mut ledger = Ledger::default();
        assert!(!ledger.raise("a.example", Level::Notice, &sign("one"), 1));
        assert!(!ledger.is_raised("a.example"));
        assert!(ledger.raise("a.example", Level::Caution, &sign("one"), 1));
        assert!(!ledger.raise("a.example", Level::Caution, &sign("one"), 2));
        assert!(ledger.raise("a.example", Level::Caution, &sign("two"), 3));
        assert!(!ledger.raise("a.example", Level::Notice, &[], 4));
        assert!(ledger.is_raised("a.example"));
        assert!(!ledger.is_raised("b.example"));

        ledger.change("a.example", Change::Lower);
        assert!(!ledger.is_raised("a.example"));
        assert!(!ledger.raise("a.example", Level::Caution, &sign("one"), 5));
        assert!(ledger.raise("a.example", Level::Block, &sign("one"), 6));
    }

    #[test]
    fn a_quiet_site_is_never_raised_until_the_user_wants_warnings_again() {
        let mut ledger = Ledger::default();
        ledger.raise("a.example", Level::Caution, &sign("one"), 1);
        ledger.change("a.example", Change::Quiet);
        assert!(ledger.is_quiet("a.example") && !ledger.is_raised("a.example"));
        assert!(!ledger.raise("a.example", Level::Block, &sign("one"), 2));
        ledger.change("a.example", Change::WarnAgain);
        assert!(!ledger.is_quiet("a.example"));
        assert!(ledger.raise("a.example", Level::Caution, &sign("one"), 3));
    }
}
