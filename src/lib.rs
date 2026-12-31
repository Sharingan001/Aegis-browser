//! Aegis: a privacy-first browser for Windows, written in Rust on the Servo engine.

#![cfg(windows)]

pub mod address;
pub mod audit;
pub mod blocker;
pub mod bookmarks;
pub mod camera;
pub mod cell;
mod decoder;
pub mod diagnostics;
pub mod downloads;
pub mod engine;
pub mod handoff;
pub mod history;
pub mod ledger;
pub mod linkguard;
pub mod links;
mod media;
pub mod palette;
mod picture;
pub mod preset;
pub mod profile;
pub mod relay;
pub mod sandbox;
pub mod settings;
pub mod shortcuts;
mod sound;
mod speaker;
pub mod store;
pub mod system;
mod theme;
pub mod update;
pub mod window;
pub mod xray;

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    /// Modules that need each other can only be understood and changed together. What several of
    /// them need belongs in one below them, such as `address` or `system`.
    #[test]
    fn no_modules_need_each_other_in_a_circle() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut needs = BTreeMap::new();
        for file in std::fs::read_dir(source).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            if path.extension().is_none_or(|e| e != "rs") || name == "lib" || name == "main" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let text = text.split("#[cfg(test)]").next().unwrap();
            let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
            let used: BTreeSet<String> = code
                .flat_map(|line| line.split("crate::").skip(1))
                .map(|rest| {
                    rest.chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect()
                })
                .filter(|used| *used != name)
                .collect();
            needs.insert(name, used);
        }
        assert!(needs["engine"].contains("address"), "{needs:?}");
        // Takes away modules that need none of the others. What stays needs itself.
        while let Some(free) = needs.iter().find_map(|(name, used)| {
            let free = used.iter().all(|u| !needs.contains_key(u));
            free.then(|| name.clone())
        }) {
            needs.remove(&free);
        }
        assert!(needs.is_empty(), "a circle in {needs:#?}");
    }
}
