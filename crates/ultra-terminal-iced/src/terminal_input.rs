use iced::keyboard;
use iced::keyboard::key::Named;
use ultra_terminal_core::{
    TerminalInput, TerminalKey, TerminalKeyEvent, TerminalKeyEventKind, TerminalKeyLocation,
    TerminalModifiers,
};

pub fn translate_key_event(
    key: &keyboard::Key,
    modified_key: &keyboard::Key,
    physical_key: keyboard::key::Physical,
    location: keyboard::Location,
    modifiers: keyboard::Modifiers,
    text: Option<&str>,
    kind: TerminalKeyEventKind,
) -> Option<TerminalInput> {
    let modifiers = TerminalModifiers {
        shift: modifiers.shift(),
        control: modifiers.control(),
        alt: modifiers.alt(),
        logo: modifiers.logo(),
    };
    let logical_key = terminal_key(key, physical_key, text)?;
    let modified_key = terminal_key(modified_key, physical_key, text).unwrap_or(logical_key);
    Some(TerminalInput::Key(TerminalKeyEvent {
        logical_key,
        modified_key,
        physical_key: format!("{physical_key:?}"),
        location: match location {
            keyboard::Location::Standard => TerminalKeyLocation::Standard,
            keyboard::Location::Left => TerminalKeyLocation::Left,
            keyboard::Location::Right => TerminalKeyLocation::Right,
            keyboard::Location::Numpad => TerminalKeyLocation::Numpad,
        },
        text: text.filter(|text| !text.is_empty()).map(str::to_owned),
        modifiers,
        kind,
    }))
}

fn terminal_key(
    key: &keyboard::Key,
    physical_key: keyboard::key::Physical,
    text: Option<&str>,
) -> Option<TerminalKey> {
    named_key(key)
        .or_else(|| key.to_latin(physical_key).map(TerminalKey::Character))
        .or_else(|| match key.as_ref() {
            keyboard::Key::Character(value) => value.chars().next().map(TerminalKey::Character),
            keyboard::Key::Named(_) | keyboard::Key::Unidentified => None,
        })
        .or_else(|| text?.chars().next().map(TerminalKey::Character))
}

fn named_key(key: &keyboard::Key) -> Option<TerminalKey> {
    match key.as_ref() {
        keyboard::Key::Named(Named::Enter) => Some(TerminalKey::Enter),
        keyboard::Key::Named(Named::Tab) => Some(TerminalKey::Tab),
        keyboard::Key::Named(Named::Backspace) => Some(TerminalKey::Backspace),
        keyboard::Key::Named(Named::Escape) => Some(TerminalKey::Escape),
        keyboard::Key::Named(Named::ArrowUp) => Some(TerminalKey::ArrowUp),
        keyboard::Key::Named(Named::ArrowDown) => Some(TerminalKey::ArrowDown),
        keyboard::Key::Named(Named::ArrowRight) => Some(TerminalKey::ArrowRight),
        keyboard::Key::Named(Named::ArrowLeft) => Some(TerminalKey::ArrowLeft),
        keyboard::Key::Named(Named::Home) => Some(TerminalKey::Home),
        keyboard::Key::Named(Named::End) => Some(TerminalKey::End),
        keyboard::Key::Named(Named::Insert) => Some(TerminalKey::Insert),
        keyboard::Key::Named(Named::Delete) => Some(TerminalKey::Delete),
        keyboard::Key::Named(Named::PageUp) => Some(TerminalKey::PageUp),
        keyboard::Key::Named(Named::PageDown) => Some(TerminalKey::PageDown),
        keyboard::Key::Named(Named::Space) => Some(TerminalKey::Space),
        keyboard::Key::Named(named) => function_number(named).map(TerminalKey::Function),
        _ => None,
    }
}

fn function_number(named: Named) -> Option<u8> {
    Some(match named {
        Named::F1 => 1,
        Named::F2 => 2,
        Named::F3 => 3,
        Named::F4 => 4,
        Named::F5 => 5,
        Named::F6 => 6,
        Named::F7 => 7,
        Named::F8 => 8,
        Named::F9 => 9,
        Named::F10 => 10,
        Named::F11 => 11,
        Named::F12 => 12,
        Named::F13 => 13,
        Named::F14 => 14,
        Named::F15 => 15,
        Named::F16 => 16,
        Named::F17 => 17,
        Named::F18 => 18,
        Named::F19 => 19,
        Named::F20 => 20,
        Named::F21 => 21,
        Named::F22 => 22,
        Named::F23 => 23,
        Named::F24 => 24,
        Named::F25 => 25,
        Named::F26 => 26,
        Named::F27 => 27,
        Named::F28 => 28,
        Named::F29 => 29,
        Named::F30 => 30,
        Named::F31 => 31,
        Named::F32 => 32,
        Named::F33 => 33,
        Named::F34 => 34,
        Named::F35 => 35,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::{Code, Physical};

    use super::*;

    #[test]
    fn translates_printable_text_and_ime_text() {
        assert_eq!(
            translate_key_event(
                &keyboard::Key::Character("a".into()),
                &keyboard::Key::Character("a".into()),
                Physical::Code(Code::KeyA),
                keyboard::Location::Standard,
                keyboard::Modifiers::empty(),
                Some("a"),
                TerminalKeyEventKind::Press,
            ),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Character('a'),
                modified_key: TerminalKey::Character('a'),
                physical_key: "Code(KeyA)".to_owned(),
                location: TerminalKeyLocation::Standard,
                text: Some("a".to_owned()),
                modifiers: TerminalModifiers::default(),
                kind: TerminalKeyEventKind::Press,
            }))
        );
        assert_eq!(
            translate_key_event(
                &keyboard::Key::Character("é".into()),
                &keyboard::Key::Character("é".into()),
                Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
                keyboard::Location::Standard,
                keyboard::Modifiers::empty(),
                Some("é"),
                TerminalKeyEventKind::Press,
            ),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Character('é'),
                modified_key: TerminalKey::Character('é'),
                physical_key: "Unidentified(Unidentified)".to_owned(),
                location: TerminalKeyLocation::Standard,
                text: Some("é".to_owned()),
                modifiers: TerminalModifiers::default(),
                kind: TerminalKeyEventKind::Press,
            }))
        );
    }

    #[test]
    fn translates_space_and_modifiers() {
        let translate = |modifiers| {
            translate_key_event(
                &keyboard::Key::Named(Named::Space),
                &keyboard::Key::Named(Named::Space),
                Physical::Code(Code::Space),
                keyboard::Location::Standard,
                modifiers,
                Some(" "),
                TerminalKeyEventKind::Press,
            )
        };
        assert_eq!(
            translate(keyboard::Modifiers::empty()),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Space,
                modified_key: TerminalKey::Space,
                physical_key: "Code(Space)".to_owned(),
                location: TerminalKeyLocation::Standard,
                text: Some(" ".to_owned()),
                modifiers: TerminalModifiers::default(),
                kind: TerminalKeyEventKind::Press,
            }))
        );
        assert!(matches!(
            translate(keyboard::Modifiers::CTRL),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Space,
                modifiers: TerminalModifiers { control: true, .. },
                ..
            }))
        ));
        assert!(matches!(
            translate(keyboard::Modifiers::ALT),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Space,
                modifiers: TerminalModifiers { alt: true, .. },
                ..
            }))
        ));
    }

    #[test]
    fn translates_special_and_control_keys() {
        assert!(matches!(
            translate_key_event(
                &keyboard::Key::Named(Named::ArrowUp),
                &keyboard::Key::Named(Named::ArrowUp),
                Physical::Code(Code::ArrowUp),
                keyboard::Location::Standard,
                keyboard::Modifiers::empty(),
                None,
                TerminalKeyEventKind::Press,
            ),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::ArrowUp,
                ..
            }))
        ));
        assert!(matches!(
            translate_key_event(
                &keyboard::Key::Character("c".into()),
                &keyboard::Key::Character("c".into()),
                Physical::Code(Code::KeyC),
                keyboard::Location::Standard,
                keyboard::Modifiers::CTRL,
                Some("c"),
                TerminalKeyEventKind::Press,
            ),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Character('c'),
                modifiers: TerminalModifiers { control: true, .. },
                ..
            }))
        ));
    }

    #[test]
    fn translates_releases_locations_modified_keys_and_f35() {
        assert!(matches!(
            translate_key_event(
                &keyboard::Key::Named(Named::F35),
                &keyboard::Key::Named(Named::F35),
                Physical::Code(Code::F35),
                keyboard::Location::Numpad,
                keyboard::Modifiers::SHIFT,
                None,
                TerminalKeyEventKind::Release,
            ),
            Some(TerminalInput::Key(TerminalKeyEvent {
                logical_key: TerminalKey::Function(35),
                modified_key: TerminalKey::Function(35),
                location: TerminalKeyLocation::Numpad,
                kind: TerminalKeyEventKind::Release,
                ..
            }))
        ));
    }
}
