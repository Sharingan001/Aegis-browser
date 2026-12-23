//! Presets, the S/I/N combination rules, and the aegis.cfg generator.
//! Ported from tools/tier_matrix.py and tools/generate_autoconfig.py.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const CFG_PATH: &str = "config/autoconfig/aegis.cfg";
const TEMPLATE: &str = include_str!("aegis.cfg.in");
const DEAD_PROXY_PORT: u16 = crate::launch::DEAD_PROXY_PORT;

#[derive(Debug)]
pub struct Preset {
    pub name: &'static str,
    pub surface: &'static str,
    pub identity: &'static str,
    pub network: &'static str,
    /// Why this preset cannot be launched yet; `None` means it can.
    pub blocked: Option<&'static str>,
}

const NEEDS_TOR: Option<&str> = Some("Tor is not ported to Windows yet");

#[rustfmt::skip]
pub const PRESETS: [Preset; 8] = [
    Preset { name: "standard", surface: "S1", identity: "I3", network: "N1", blocked: None },
    Preset { name: "guarded", surface: "S2", identity: "I3", network: "N1", blocked: None },
    Preset { name: "banking", surface: "S2", identity: "I3", network: "N1",
        blocked: Some("extension isolation is not ported to Windows yet") },
    Preset { name: "strict", surface: "S3", identity: "I2", network: "N1", blocked: None },
    Preset { name: "research_tor", surface: "S1", identity: "I2", network: "N2", blocked: NEEDS_TOR },
    Preset { name: "research_strict", surface: "S3", identity: "I2", network: "N2", blocked: NEEDS_TOR },
    Preset { name: "detonation", surface: "S4", identity: "I2", network: "N2", blocked: NEEDS_TOR },
    Preset { name: "detonation_local", surface: "S4", identity: "I4", network: "N1",
        blocked: Some("it needs a disposable profile, which is not built yet") },
];

/// The preset a requested combination resolves to, and whether it is an exact
/// (canonical) match. `None` means the combination is rejected.
pub fn evaluate(s: &str, i: &str, n: &str) -> Option<(&'static str, bool)> {
    match (s, i, n) {
        ("S1", "I2", "N2") => Some(("research_tor", true)),
        ("S4", "I2", "N2") => Some(("detonation", true)),
        ("S2" | "S3", "I2", "N2") => Some(("research_strict", false)),
        ("S4", "I1" | "I2" | "I3" | "I4", "N0" | "N1") => {
            Some(("detonation_local", i == "I4" && n == "N1"))
        }
        ("S3", "I1" | "I2" | "I3", "N0" | "N1") => Some(("strict", i == "I2" && n == "N1")),
        ("S1" | "S2", "I2", "N0" | "N1") => Some(("strict", false)),
        ("S1", "I1" | "I3", "N0" | "N1") => Some(("standard", i == "I3" && n == "N1")),
        ("S2", "I1" | "I3", "N0" | "N1") => Some(("guarded", i == "I3" && n == "N1")),
        _ => None,
    }
}

#[derive(Clone)]
struct Pref {
    value: Value,
    locked: bool,
    overrides: bool,
}

type Prefs = BTreeMap<String, Pref>;

/// Read one axis and resolve inheritance. A tier may not silently change a
/// preference that the tier before it set.
fn load_axis(root: &Path, axis: &str, order: &[&str]) -> Result<Vec<(String, Prefs)>, String> {
    let mut done: Vec<(String, Prefs)> = Vec::new();
    for tier in order {
        let path = root.join(format!("config/axes/{axis}/{}.json", tier.to_lowercase()));
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut prefs = match data["extends"].as_str() {
            Some(parent) => done
                .iter()
                .find(|(name, _)| name == parent)
                .ok_or_else(|| format!("{tier} extends unknown tier {parent}"))?
                .1
                .clone(),
            None => Prefs::new(),
        };
        for control in data["controls"].as_array().into_iter().flatten() {
            for (name, value) in control["set"].as_object().into_iter().flatten() {
                let pref = Pref {
                    value: value.clone(),
                    locked: control["locked"].as_bool().unwrap_or(false),
                    overrides: control["override_of"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty()),
                };
                prefs.insert(name.clone(), pref);
            }
        }
        if let Some((parent, parent_prefs)) = done.last() {
            for (name, old) in parent_prefs {
                match prefs.get(name) {
                    None => return Err(format!("{tier} dropped {name} from {parent}")),
                    Some(new) if new.value != old.value && !new.overrides => {
                        return Err(format!("{tier} changed {name} without override_of"));
                    }
                    _ => {}
                }
            }
        }
        done.push((tier.to_string(), prefs));
    }
    Ok(done)
}

fn write_prefs(out: &mut String, prefs: &Prefs, lock_all: bool) {
    for (name, pref) in prefs {
        let call = if pref.locked || lock_all {
            "lockPref"
        } else {
            "defaultPref"
        };
        if let Some(env) = pref.value.as_str().and_then(|v| v.strip_prefix("@env:")) {
            out.push_str(&format!(
                r#"  // {name}: per-instance value from {env}; fail-closed to {DEAD_PROXY_PORT}
  var envTorPort = "";
  try {{ if (typeof getenv === "function") {{ envTorPort = getenv("{env}"); }} }} catch (eP) {{}}
  var torPort = (/^[0-9]+$/.test(envTorPort) && parseInt(envTorPort, 10) > 0 && parseInt(envTorPort, 10) < 65536) ? parseInt(envTorPort, 10) : {DEAD_PROXY_PORT};
  {call}("{name}", torPort);
"#
            ));
        } else {
            out.push_str(&format!("  {call}(\"{name}\", {});\n", pref.value));
        }
    }
}

fn axis_js(tiers: &[(String, Prefs)], variable: &str, label: &str) -> String {
    let mut out = String::new();
    for (tier, prefs) in tiers {
        let also = if tier == "N2" {
            format!(" || {variable} === \"N3\"")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "if ({variable} === \"{tier}\"{also}) {{\n  // {label} {tier}\n"
        ));
        write_prefs(&mut out, prefs, false);
        out.push_str("} else \n");
    }
    out
}

/// As `axis_js`, ending in a branch that locks the strictest (last) tier.
fn axis_js_fail_closed(tiers: &[(String, Prefs)], variable: &str, label: &str) -> String {
    let mut out = axis_js(tiers, variable, label);
    let (tier, prefs) = &tiers[tiers.len() - 1];
    out.push_str(&format!("{{\n  // Fallback fail-closed {tier}\n"));
    write_prefs(&mut out, prefs, true);
    out.push_str("}\n");
    out
}

/// Build aegis.cfg from the axis files under `root`.
pub fn generate(root: &Path) -> Result<String, String> {
    let surface = load_axis(root, "surface", &["S1", "S2", "S3", "S4"])?;
    let identity = load_axis(root, "identity", &["I1", "I3", "I2", "I4"])?;
    let network = load_axis(root, "network", &["N0", "N1", "N2"])?;

    let (mut canonical, mut allowed) = (String::new(), String::new());
    for s in ["S1", "S2", "S3", "S4"] {
        for i in ["I1", "I2", "I3", "I4"] {
            for n in ["N0", "N1", "N2", "N3"] {
                if let Some((preset, exact)) = evaluate(s, i, n) {
                    let line = format!("  \"{s}/{i}/{n}\": \"{preset}\",\n");
                    if exact {
                        canonical.push_str(&line);
                    }
                    allowed.push_str(&line);
                }
            }
        }
    }

    let cfg = TEMPLATE
        .replace("@CANONICAL@", &canonical)
        .replace("@ALLOWED@", &allowed)
        .replace(
            "@SURFACE@",
            &axis_js_fail_closed(&surface, "activeSurface", "Surface Tier"),
        )
        .replace(
            "@IDENTITY@",
            &axis_js_fail_closed(&identity, "activeIdentity", "Identity Level"),
        )
        .replace(
            "@NETWORK@",
            &axis_js(&network, "activeNetwork", "Network Tier"),
        );
    if !cfg.is_ascii() {
        return Err("generated aegis.cfg is not ASCII".into());
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_config_matches_the_committed_file() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let committed = fs::read_to_string(root.join(CFG_PATH)).unwrap();
        assert!(
            generate(root).unwrap() == committed,
            "run: cargo run -- gen-config"
        );
    }

    #[test]
    fn combinations_never_lower_protection() {
        let rank = |order: &[&str], tier: &str| order.iter().position(|t| *t == tier).unwrap();
        let surface = ["S1", "S2", "S3", "S4"];
        let identity = ["I1", "I3", "I2", "I4"];
        let network = ["N0", "N1", "N2", "N3"];
        let mut accepted = 0;
        for s in surface {
            for i in identity {
                for n in network {
                    let Some((name, exact)) = evaluate(s, i, n) else {
                        continue;
                    };
                    accepted += 1;
                    let p = PRESETS.iter().find(|p| p.name == name).unwrap();
                    assert!(
                        rank(&surface, p.surface) >= rank(&surface, s),
                        "{s}/{i}/{n}"
                    );
                    assert!(
                        rank(&identity, p.identity) >= rank(&identity, i),
                        "{s}/{i}/{n}"
                    );
                    assert!(
                        rank(&network, p.network) >= rank(&network, n),
                        "{s}/{i}/{n}"
                    );
                    assert_eq!(
                        exact,
                        (p.surface, p.identity, p.network) == (s, i, n)
                            && name != "research_strict"
                    );
                }
            }
        }
        assert_eq!(accepted, 30);
    }

    #[test]
    fn undocumented_weakening_is_rejected() {
        let root = std::env::temp_dir().join(format!("aegis-axis-{}", std::process::id()));
        let dir = root.join("config/axes/surface");
        fs::create_dir_all(&dir).unwrap();
        let control = r#"{"controls": [{"locked": true, "set": {"a.b": true}}]}"#;
        fs::write(dir.join("s1.json"), control).unwrap();
        let check = |s2: &str| {
            fs::write(dir.join("s2.json"), s2).unwrap();
            load_axis(&root, "surface", &["S1", "S2"]).map(|_| ())
        };
        let changed = r#"{"extends": "S1", "controls": [{"set": {"a.b": false}}]}"#;
        assert!(check(changed).unwrap_err().contains("without override_of"));
        assert!(
            check(r#"{"controls": []}"#)
                .unwrap_err()
                .contains("dropped a.b")
        );
        check(&changed.replace(r#"{"set""#, r#"{"override_of": "S1", "set""#)).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
