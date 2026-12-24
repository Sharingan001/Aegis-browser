//! Keyboard shortcuts, written like `Ctrl+Shift+T`. The commands and their usual keys are
//! in `palette`; the user can change them in the settings.

use std::collections::BTreeMap;

use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

use crate::palette::{Action, COMMANDS, Command};

/// Named keys that may be used, as they are written.
const NAMED: &[(NamedKey, &str)] = &[
    (NamedKey::ArrowLeft, "Left"),
    (NamedKey::ArrowRight, "Right"),
    (NamedKey::ArrowUp, "Up"),
    (NamedKey::ArrowDown, "Down"),
    (NamedKey::Tab, "Tab"),
    (NamedKey::Home, "Home"),
    (NamedKey::End, "End"),
    (NamedKey::PageUp, "PageUp"),
    (NamedKey::PageDown, "PageDown"),
    (NamedKey::Delete, "Delete"),
    (NamedKey::F1, "F1"),
    (NamedKey::F2, "F2"),
    (NamedKey::F3, "F3"),
    (NamedKey::F4, "F4"),
    (NamedKey::F5, "F5"),
    (NamedKey::F6, "F6"),
    (NamedKey::F7, "F7"),
    (NamedKey::F8, "F8"),
    (NamedKey::F9, "F9"),
    (NamedKey::F10, "F10"),
    (NamedKey::F11, "F11"),
    (NamedKey::F12, "F12"),
];

/// What was pressed, such as `Ctrl+T`. `None` for keys that only type.
pub fn written(key: &Key, place: PhysicalKey, held: ModifiersState) -> Option<String> {
    let name = match key {
        Key::Named(named) => NAMED.iter().find(|(k, _)| k == named)?.1.to_owned(),
        Key::Character(text) => {
            // "Plus" needs a word of its own, and shares its key with "=" on many keyboards.
            match text.as_str() {
                "+" | "=" => "Plus".into(),
                "-" | "_" => "Minus".into(),
                text if text.len() == 1 => text.to_ascii_uppercase(),
                // Keyboards for other scripts: the place of the key decides.
                _ => letter_at(place)?.to_string(),
            }
        }
        _ => return None,
    };
    let function = name.len() > 1 && name.starts_with('F');
    if !(held.control_key() || held.alt_key() || function) {
        return None;
    }
    let mut keys = Vec::new();
    for (is_held, name) in [
        (held.control_key(), "Ctrl"),
        (held.alt_key(), "Alt"),
        // Which sign needs Shift differs between keyboards.
        (
            held.shift_key() && !matches!(name.as_str(), "Plus" | "Minus"),
            "Shift",
        ),
    ] {
        if is_held {
            keys.push(name);
        }
    }
    keys.push(&name);
    Some(keys.join("+"))
}

/// The letter or digit at this place on an English keyboard.
fn letter_at(place: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = place else {
        return None;
    };
    if matches!(code, KeyCode::NumpadAdd | KeyCode::NumpadSubtract) {
        return None;
    }
    let name = format!("{code:?}");
    let letter = name.strip_prefix("Key").or(name.strip_prefix("Digit"))?;
    letter.chars().next()
}

/// The keys of a command, or an empty text.
pub fn keys_of<'a>(command: &Command, changed: &'a BTreeMap<String, String>) -> &'a str
where
    'static: 'a,
{
    changed.get(command.id).map_or(command.keys, String::as_str)
}

pub fn keys_for(action: Action, changed: &BTreeMap<String, String>) -> &str {
    COMMANDS
        .iter()
        .find(|c| c.action == action)
        .map_or("", |c| keys_of(c, changed))
}

pub fn find(pressed: &str, changed: &BTreeMap<String, String>) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| keys_of(c, changed) == pressed)
}

/// Gives a command new keys. Windows and text fields need some keys for themselves.
pub fn change(
    command: &Command,
    pressed: &str,
    changed: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    const TAKEN: &[&str] = &[
        "Alt+F4",
        "Alt+Tab",
        "Ctrl+A",
        "Ctrl+C",
        "Ctrl+V",
        "Ctrl+X",
        "Ctrl+Y",
        "Ctrl+Z",
        "Ctrl+Left",
        "Ctrl+Right",
        "Ctrl+Home",
        "Ctrl+End",
        "Ctrl+Delete",
    ];
    if TAKEN.contains(&pressed) {
        return Err(format!("{pressed} is needed for Windows or for typing."));
    }
    if let Some(other) = find(pressed, changed).filter(|c| c.id != command.id) {
        return Err(format!("{pressed} already belongs to \"{}\".", other.title));
    }
    if pressed == command.keys {
        changed.remove(command.id);
    } else {
        changed.insert(command.id.into(), pressed.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: &str, place: KeyCode, held: ModifiersState) -> Option<String> {
        written(&Key::Character(key.into()), PhysicalKey::Code(place), held)
    }

    #[test]
    fn keys_go_by_their_letter_on_any_keyboard() {
        let ctrl = ModifiersState::CONTROL;
        // On a French keyboard, W is where the English one has Z.
        assert_eq!(press("w", KeyCode::KeyZ, ctrl).unwrap(), "Ctrl+W");
        // A Russian keyboard has no Latin letters.
        assert_eq!(press("е", KeyCode::KeyT, ctrl).unwrap(), "Ctrl+T");
        let both = ctrl | ModifiersState::SHIFT;
        assert_eq!(press("T", KeyCode::KeyT, both).unwrap(), "Ctrl+Shift+T");
        assert_eq!(press("+", KeyCode::Equal, both).unwrap(), "Ctrl+Plus");
        assert_eq!(press("t", KeyCode::KeyT, ModifiersState::empty()), None);
        let f5 = Key::Named(NamedKey::F5);
        let place = PhysicalKey::Code(KeyCode::F5);
        assert_eq!(written(&f5, place, ModifiersState::empty()).unwrap(), "F5");
    }

    #[test]
    fn no_two_commands_share_keys() {
        let mut changed = BTreeMap::new();
        for command in COMMANDS.iter().filter(|c| !c.keys.is_empty()) {
            assert_eq!(find(command.keys, &changed).unwrap().id, command.id);
        }
        let reload = find("Ctrl+R", &changed).unwrap();
        assert!(change(reload, "Ctrl+T", &mut changed).is_err());
        assert!(change(reload, "Ctrl+C", &mut changed).is_err());
        change(reload, "Ctrl+Alt+R", &mut changed).unwrap();
        assert_eq!(find("Ctrl+Alt+R", &changed).unwrap().id, reload.id);
        assert!(find("Ctrl+R", &changed).is_none());
        change(reload, "Ctrl+R", &mut changed).unwrap();
        assert!(changed.is_empty());
    }
}
