//! Command Palette: the list of commands and how a search ranks them.

use crate::preset::Preset;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    CleanUrl,
    SiteXray,
    SweepSites,
    Posture,
    DownloadAddress,
    HandOver,
    OpenCell,
    Trust,
    AuditLog,
    Updates,
    About,
}

pub struct Command {
    pub action: Action,
    pub title: &'static str,
    pub description: &'static str,
    keywords: &'static [&'static str],
    category: &'static str,
    needs: Needs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    Nothing,
    /// Belongs to a module that Banking switches off.
    Modules,
    /// Pages may leave this preset for another window.
    Pages,
}

impl Needs {
    fn met(self, preset: &Preset) -> bool {
        match self {
            Self::Nothing => true,
            Self::Modules => preset.has_modules(),
            Self::Pages => preset.takes_pages(),
        }
    }
}

#[rustfmt::skip]
const COMMANDS: &[Command] = &[
    Command { action: Action::NewTab, title: "New Tab", description: "Open an empty tab",
        keywords: &["open"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::CleanUrl, title: "Clean Current URL", description: "Reload this page without tracking parameters (utm_*, fbclid, etc.)",
        keywords: &["url", "clean", "tracking", "sanitize", "strip"], category: "Privacy", needs: Needs::Modules },
    Command { action: Action::SiteXray, title: "Inspect Site Security Posture", description: "Request this page once more, without your cookies, and review its headers",
        keywords: &["xray", "headers", "security", "hsts", "csp", "audit"], category: "Security", needs: Needs::Modules },
    Command { action: Action::SweepSites, title: "Purge Expired Site Data", description: "Preview and clear cookies and storage of sites you no longer visit",
        keywords: &["sweep", "session", "cookies", "cache", "purge", "clear"], category: "Storage", needs: Needs::Modules },
    Command { action: Action::Posture, title: "View Active Tier Posture", description: "Show what this preset protects and what it does not",
        keywords: &["tier", "surface", "identity", "network", "preset"], category: "Aegis Core", needs: Needs::Nothing },
    Command { action: Action::DownloadAddress, title: "Download Current Address", description: "Save the current page's address as a file, after checking it",
        keywords: &["save", "file"], category: "Downloads", needs: Needs::Nothing },
    Command { action: Action::HandOver, title: "Open This Page in Another Cell", description: "Hand the address to another Cell or a stricter preset, without your sign-in",
        keywords: &["hand", "handoff", "guarded", "send", "move", "disposable"], category: "Security", needs: Needs::Pages },
    Command { action: Action::OpenCell, title: "Open or Create a Cell", description: "Open a separate window with its own cookies, such as Work, Banking or a disposable one",
        keywords: &["banking", "guarded", "standard", "window", "switch", "preset", "new", "private"], category: "Aegis Core", needs: Needs::Nothing },
    Command { action: Action::Trust, title: "View Warning Signs and Trust Ledger", description: "Show the signs on this page, and the sites whose protection was raised",
        keywords: &["link", "guard", "phishing", "warnings", "lower", "raised", "site"], category: "Security", needs: Needs::Nothing },
    Command { action: Action::AuditLog, title: "View Audit Log", description: "Show what Aegis blocked, handed over or changed in this preset",
        keywords: &["history", "events", "record", "flight", "recorder"], category: "Security", needs: Needs::Nothing },
    Command { action: Action::Updates, title: "Check for Updates", description: "Ask GitHub for a newer Aegis. Like any website, it sees your IP address",
        keywords: &["version", "upgrade", "release"], category: "Aegis Core", needs: Needs::Nothing },
    Command { action: Action::About, title: "About Aegis", description: "Show the version and who makes Aegis",
        keywords: &["version", "kavryn", "author", "license"], category: "Aegis Core", needs: Needs::Nothing },
];

fn score(command: &Command, query: &str) -> u32 {
    let title = command.title.to_lowercase();
    let description = command.description.to_lowercase();
    let category = command.category.to_lowercase();
    let mut score = if title == query {
        100
    } else if title.starts_with(query) {
        50
    } else if title.contains(query) {
        30
    } else {
        0
    };
    if category == query {
        score += 40;
    }
    for token in query.split_whitespace() {
        let points = [
            (title.contains(token), 15),
            (category.contains(token), 12),
            (command.keywords.iter().any(|k| k.contains(token)), 8),
            (description.contains(token), 5),
        ]
        .iter()
        .filter_map(|(hit, points)| hit.then_some(points))
        .sum::<u32>();
        if points == 0 {
            return 0; // every word must match something
        }
        score += points;
    }
    score
}

/// Commands matching `query`, best first. An empty query lists them all.
pub fn search(query: &str, preset: &Preset) -> Vec<&'static Command> {
    let query = query.trim().to_lowercase();
    let available = COMMANDS.iter().filter(|c| c.needs.met(preset));
    if query.is_empty() {
        return available.collect();
    }
    let mut ranked: Vec<_> = available
        .map(|c| (score(c, &query), c))
        .filter(|(score, _)| *score > 0)
        .collect();
    ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    ranked.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(query: &str, preset: &str) -> Vec<Action> {
        search(query, Preset::startable(preset).unwrap())
            .iter()
            .map(|c| c.action)
            .collect()
    }

    #[test]
    fn ranks_by_relevance_and_needs_every_word() {
        assert_eq!(found("clean", "standard")[0], Action::CleanUrl);
        assert_eq!(found("  HSTS ", "standard")[0], Action::SiteXray);
        assert_eq!(found("purge cookies", "standard")[0], Action::SweepSites);
        assert_eq!(found("guarded", "standard")[0], Action::HandOver);
        assert_eq!(found("create cell", "standard")[0], Action::OpenCell);
        assert_eq!(found("audit log", "standard")[0], Action::AuditLog);
        assert!(found("purge banana", "standard").is_empty());
        assert_eq!(found("", "standard").len(), COMMANDS.len());
    }

    #[test]
    fn banking_offers_no_modules_and_hands_nothing_over() {
        assert_eq!(
            found("", "banking"),
            [
                Action::NewTab,
                Action::Posture,
                Action::DownloadAddress,
                Action::OpenCell,
                Action::Trust,
                Action::AuditLog,
                Action::Updates,
                Action::About
            ]
        );
        assert!(found("hsts", "banking").is_empty());
        assert!(!found("", "research_tor").contains(&Action::HandOver));
    }
}
