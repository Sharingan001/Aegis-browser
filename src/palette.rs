//! Command Palette: the list of commands and how a search ranks them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    CleanUrl,
    SiteXray,
    SweepSites,
    Posture,
    DownloadAddress,
}

pub struct Command {
    pub action: Action,
    pub title: &'static str,
    pub description: &'static str,
    keywords: &'static [&'static str],
    category: &'static str,
    /// Belongs to a module that Banking switches off.
    module: bool,
}

#[rustfmt::skip]
const COMMANDS: &[Command] = &[
    Command { action: Action::NewTab, title: "New Tab", description: "Open an empty tab",
        keywords: &["open"], category: "Tabs", module: false },
    Command { action: Action::CleanUrl, title: "Clean Current URL", description: "Reload this page without tracking parameters (utm_*, fbclid, etc.)",
        keywords: &["url", "clean", "tracking", "sanitize", "strip"], category: "Privacy", module: true },
    Command { action: Action::SiteXray, title: "Inspect Site Security Posture", description: "Request this page once more, without your cookies, and review its headers",
        keywords: &["xray", "headers", "security", "hsts", "csp", "audit"], category: "Security", module: true },
    Command { action: Action::SweepSites, title: "Purge Expired Site Data", description: "Preview and clear cookies and storage of sites you no longer visit",
        keywords: &["sweep", "session", "cookies", "cache", "purge", "clear"], category: "Storage", module: true },
    Command { action: Action::Posture, title: "View Active Tier Posture", description: "Show what this preset protects and what it does not",
        keywords: &["tier", "surface", "identity", "network", "preset"], category: "Aegis Core", module: false },
    Command { action: Action::DownloadAddress, title: "Download Current Address", description: "Save the current page's address as a file, after checking it",
        keywords: &["save", "file"], category: "Downloads", module: false },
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
pub fn search(query: &str, modules: bool) -> Vec<&'static Command> {
    let query = query.trim().to_lowercase();
    let available = COMMANDS.iter().filter(|c| modules || !c.module);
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

    #[test]
    fn ranks_by_relevance_and_needs_every_word() {
        assert_eq!(search("clean", true)[0].action, Action::CleanUrl);
        assert_eq!(search("  HSTS ", true)[0].action, Action::SiteXray);
        assert_eq!(search("purge cookies", true)[0].action, Action::SweepSites);
        assert!(search("purge banana", true).is_empty());
        assert_eq!(search("", true).len(), COMMANDS.len());
    }

    #[test]
    fn banking_offers_no_module_commands() {
        let actions: Vec<_> = search("", false).iter().map(|c| c.action).collect();
        assert_eq!(
            actions,
            [Action::NewTab, Action::Posture, Action::DownloadAddress]
        );
        assert!(search("hsts", false).is_empty());
    }
}
