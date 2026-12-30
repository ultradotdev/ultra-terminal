#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub logo: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalMouseMode {
    #[default]
    Disabled,
    Press,
    PressRelease,
    ButtonMotion,
    AnyMotion,
}

impl TerminalMouseMode {
    pub fn reports(self, event: TerminalMouseEvent) -> bool {
        match event.kind {
            TerminalMouseEventKind::Press => self != Self::Disabled,
            TerminalMouseEventKind::Release => matches!(
                self,
                Self::PressRelease | Self::ButtonMotion | Self::AnyMotion
            ),
            TerminalMouseEventKind::Motion => match self {
                Self::ButtonMotion => event.button != TerminalMouseButton::None,
                Self::AnyMotion => true,
                Self::Disabled | Self::Press | Self::PressRelease => false,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalMouseEncoding {
    #[default]
    Default,
    Utf8,
    Sgr,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalCellPoint {
    pub row: u16,
    pub col: u16,
}

impl TerminalCellPoint {
    pub const fn new(row: u16, col: u16) -> Self {
        Self { row, col }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalMouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    #[default]
    None,
}

impl TerminalMouseButton {
    pub const fn is_wheel(self) -> bool {
        matches!(
            self,
            Self::WheelUp | Self::WheelDown | Self::WheelLeft | Self::WheelRight
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMouseEventKind {
    Press,
    Release,
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalMouseEvent {
    pub cell: TerminalCellPoint,
    pub button: TerminalMouseButton,
    pub kind: TerminalMouseEventKind,
    pub modifiers: TerminalModifiers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalKey {
    Enter,
    Tab,
    Backspace,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowRight,
    ArrowLeft,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    Function(u8),
    Space,
    Character(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalKeyEventKind {
    #[default]
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalKeyLocation {
    #[default]
    Standard,
    Left,
    Right,
    Numpad,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalKeyEvent {
    pub logical_key: TerminalKey,
    pub modified_key: TerminalKey,
    pub physical_key: String,
    pub location: TerminalKeyLocation,
    pub text: Option<String>,
    pub modifiers: TerminalModifiers,
    pub kind: TerminalKeyEventKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardProtocolMode {
    #[default]
    Legacy,
    ModifyOtherKeys(u8),
    Kitty(KittyKeyboardFlags),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KittyKeyboardFlags(u8);

impl KittyKeyboardFlags {
    pub const DISAMBIGUATE_ESCAPE_CODES: u8 = 1;
    pub const REPORT_EVENT_TYPES: u8 = 2;
    pub const REPORT_ALTERNATE_KEYS: u8 = 4;
    pub const REPORT_ALL_KEYS_AS_ESCAPE_CODES: u8 = 8;
    pub const REPORT_ASSOCIATED_TEXT: u8 = 16;
    pub const SUPPORTED: u8 = Self::DISAMBIGUATE_ESCAPE_CODES
        | Self::REPORT_EVENT_TYPES
        | Self::REPORT_ALTERNATE_KEYS
        | Self::REPORT_ALL_KEYS_AS_ESCAPE_CODES
        | Self::REPORT_ASSOCIATED_TEXT;

    pub const fn new(flags: u8) -> Self {
        Self(flags & Self::SUPPORTED)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn contains(self, flag: u8) -> bool {
        self.0 & flag != 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TerminalInput {
    Text(String),
    Key(TerminalKeyEvent),
    Focus(bool),
    Paste(String),
    Resize {
        rows: u16,
        cols: u16,
        pixel_width: u16,
        pixel_height: u16,
    },
    Scroll(i32),
    Mouse(TerminalMouseEvent),
}

pub fn encode_key(
    key: TerminalKey,
    modifiers: TerminalModifiers,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let mut bytes = match key {
        TerminalKey::Enter => b"\r".to_vec(),
        TerminalKey::Tab if modifiers.shift => b"\x1b[Z".to_vec(),
        TerminalKey::Tab => b"\t".to_vec(),
        TerminalKey::Backspace => vec![0x7f],
        TerminalKey::Escape => b"\x1b".to_vec(),
        TerminalKey::ArrowUp => cursor_sequence(application_cursor, b'A'),
        TerminalKey::ArrowDown => cursor_sequence(application_cursor, b'B'),
        TerminalKey::ArrowRight => cursor_sequence(application_cursor, b'C'),
        TerminalKey::ArrowLeft => cursor_sequence(application_cursor, b'D'),
        TerminalKey::Home => b"\x1b[H".to_vec(),
        TerminalKey::End => b"\x1b[F".to_vec(),
        TerminalKey::Insert => b"\x1b[2~".to_vec(),
        TerminalKey::Delete => b"\x1b[3~".to_vec(),
        TerminalKey::PageUp => b"\x1b[5~".to_vec(),
        TerminalKey::PageDown => b"\x1b[6~".to_vec(),
        TerminalKey::Function(number) => function_key_sequence(number, 1)?,
        TerminalKey::Space if modifiers.control => vec![0],
        TerminalKey::Space => b" ".to_vec(),
        TerminalKey::Character(character) if modifiers.control => {
            vec![ctrl_character(character)?]
        }
        TerminalKey::Character(character) => {
            let mut encoded = [0_u8; 4];
            character.encode_utf8(&mut encoded).as_bytes().to_vec()
        }
    };

    if modifiers.alt {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}

pub fn encode_key_event(
    event: &TerminalKeyEvent,
    protocol: KeyboardProtocolMode,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    match protocol {
        KeyboardProtocolMode::Kitty(flags) => encode_kitty_key(event, flags, application_cursor),
        KeyboardProtocolMode::ModifyOtherKeys(level) => {
            encode_modify_other_keys(event, level, application_cursor)
        }
        KeyboardProtocolMode::Legacy => encode_legacy_key(event, application_cursor),
    }
}

fn encode_legacy_key(event: &TerminalKeyEvent, application_cursor: bool) -> Option<Vec<u8>> {
    if event.kind == TerminalKeyEventKind::Release || event.modifiers.logo {
        return None;
    }
    if !event.modifiers.control
        && !event.modifiers.alt
        && let Some(text) = event.text.as_ref().filter(|text| !text.is_empty())
    {
        return Some(text.as_bytes().to_vec());
    }
    encode_legacy_named_or_character(event.logical_key, event.modifiers, application_cursor)
}

fn encode_modify_other_keys(
    event: &TerminalKeyEvent,
    level: u8,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    if event.kind == TerminalKeyEventKind::Release || event.modifiers.logo {
        return None;
    }
    let modified = modifier_parameter(event.modifiers);
    let character = key_codepoint(event.modified_key).or_else(|| key_codepoint(event.logical_key));
    let encode = match level {
        1 => event.modifiers.alt,
        2 => modified > 1,
        3.. => true,
        _ => false,
    };
    if encode && let Some(codepoint) = character {
        return Some(format!("\x1b[27;{modified};{codepoint}~").into_bytes());
    }
    encode_legacy_key(event, application_cursor)
}

fn encode_kitty_key(
    event: &TerminalKeyEvent,
    flags: KittyKeyboardFlags,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let report_all = flags.contains(KittyKeyboardFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES);
    let direct_text = !report_all
        && !event.modifiers.control
        && !event.modifiers.alt
        && !event.modifiers.logo
        && event.text.as_ref().is_some_and(|text| !text.is_empty());
    if direct_text {
        return (event.kind != TerminalKeyEventKind::Release)
            .then(|| event.text.as_ref().unwrap().as_bytes().to_vec());
    }

    if let Some(sequence) = encode_kitty_functional_key(event, flags, application_cursor) {
        return Some(sequence);
    }

    let disambiguate = report_all || flags.contains(KittyKeyboardFlags::DISAMBIGUATE_ESCAPE_CODES);
    let disambiguation_exception = matches!(
        event.logical_key,
        TerminalKey::Enter | TerminalKey::Tab | TerminalKey::Backspace
    );
    let needs_disambiguation = !disambiguation_exception
        && (event.logical_key == TerminalKey::Escape
            || event.modifiers.control
            || event.modifiers.alt
            || event.modifiers.logo);
    let force_csi_u = report_all
        || (disambiguate && needs_disambiguation)
        || matches!(event.logical_key, TerminalKey::Function(13..=35));
    if !force_csi_u {
        return encode_legacy_key(event, application_cursor);
    }
    if event.kind == TerminalKeyEventKind::Release
        && !flags.contains(KittyKeyboardFlags::REPORT_EVENT_TYPES)
    {
        return None;
    }
    let codepoint = kitty_key_code(event.logical_key)?;
    let mut key_codes = codepoint.to_string();
    if flags.contains(KittyKeyboardFlags::REPORT_ALTERNATE_KEYS)
        && let Some(alternate) = key_codepoint(event.modified_key)
        && alternate != codepoint
    {
        key_codes.push(':');
        key_codes.push_str(&alternate.to_string());
    }

    let modifier = modifier_parameter(event.modifiers);
    let reports_events = flags.contains(KittyKeyboardFlags::REPORT_EVENT_TYPES);
    let associated = if flags.contains(KittyKeyboardFlags::REPORT_ASSOCIATED_TEXT)
        && report_all
        && event.kind != TerminalKeyEventKind::Release
    {
        event.text.as_ref().map(|text| {
            text.chars()
                .map(|character| u32::from(character).to_string())
                .collect::<Vec<_>>()
                .join(":")
        })
    } else {
        None
    }
    .filter(|associated| !associated.is_empty());

    let mut sequence = format!("\x1b[{key_codes}");
    if modifier != 1 || reports_events || associated.is_some() {
        sequence.push(';');
        if modifier != 1 || reports_events {
            sequence.push_str(&modifier.to_string());
        }
    }
    if reports_events {
        let event_type = match event.kind {
            TerminalKeyEventKind::Press => 1,
            TerminalKeyEventKind::Repeat => 2,
            TerminalKeyEventKind::Release => 3,
        };
        sequence.push(':');
        sequence.push_str(&event_type.to_string());
    }
    if let Some(associated) = associated {
        sequence.push(';');
        sequence.push_str(&associated);
    }
    sequence.push('u');
    Some(sequence.into_bytes())
}

fn encode_kitty_functional_key(
    event: &TerminalKeyEvent,
    flags: KittyKeyboardFlags,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let descriptor = match event.logical_key {
        TerminalKey::ArrowUp => KittyFunctionalKey::Final('A'),
        TerminalKey::ArrowDown => KittyFunctionalKey::Final('B'),
        TerminalKey::ArrowRight => KittyFunctionalKey::Final('C'),
        TerminalKey::ArrowLeft => KittyFunctionalKey::Final('D'),
        TerminalKey::Home => KittyFunctionalKey::Final('H'),
        TerminalKey::End => KittyFunctionalKey::Final('F'),
        TerminalKey::Insert => KittyFunctionalKey::Tilde(2),
        TerminalKey::Delete => KittyFunctionalKey::Tilde(3),
        TerminalKey::PageUp => KittyFunctionalKey::Tilde(5),
        TerminalKey::PageDown => KittyFunctionalKey::Tilde(6),
        TerminalKey::Function(1..=4) => KittyFunctionalKey::Final(char::from(
            b'P' + match event.logical_key {
                TerminalKey::Function(number) => number - 1,
                _ => unreachable!(),
            },
        )),
        TerminalKey::Function(number @ 5..=12) => KittyFunctionalKey::Tilde(match number {
            5 => 15,
            6 => 17,
            7 => 18,
            8 => 19,
            9 => 20,
            10 => 21,
            11 => 23,
            12 => 24,
            _ => unreachable!(),
        }),
        _ => return None,
    };
    let reports_events = flags.contains(KittyKeyboardFlags::REPORT_EVENT_TYPES);
    if event.kind == TerminalKeyEventKind::Release && !reports_events {
        return None;
    }
    if !reports_events {
        return encode_legacy_named_or_character(
            event.logical_key,
            event.modifiers,
            application_cursor,
        );
    }
    let event_type = match event.kind {
        TerminalKeyEventKind::Press => 1,
        TerminalKeyEventKind::Repeat => 2,
        TerminalKeyEventKind::Release => 3,
    };
    let modifier = modifier_parameter(event.modifiers);
    Some(match descriptor {
        KittyFunctionalKey::Final(final_byte) => {
            format!("\x1b[1;{modifier}:{event_type}{final_byte}").into_bytes()
        }
        KittyFunctionalKey::Tilde(number) => {
            format!("\x1b[{number};{modifier}:{event_type}~").into_bytes()
        }
    })
}

#[derive(Clone, Copy)]
enum KittyFunctionalKey {
    Final(char),
    Tilde(u8),
}

fn encode_legacy_named_or_character(
    key: TerminalKey,
    modifiers: TerminalModifiers,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let modifier = modifier_parameter(modifiers);
    let bytes = match key {
        TerminalKey::ArrowUp => modified_csi(application_cursor, 'A', modifier),
        TerminalKey::ArrowDown => modified_csi(application_cursor, 'B', modifier),
        TerminalKey::ArrowRight => modified_csi(application_cursor, 'C', modifier),
        TerminalKey::ArrowLeft => modified_csi(application_cursor, 'D', modifier),
        TerminalKey::Home => modified_csi(false, 'H', modifier),
        TerminalKey::End => modified_csi(false, 'F', modifier),
        TerminalKey::Insert => modified_tilde(2, modifier),
        TerminalKey::Delete => modified_tilde(3, modifier),
        TerminalKey::PageUp => modified_tilde(5, modifier),
        TerminalKey::PageDown => modified_tilde(6, modifier),
        TerminalKey::Function(number) => function_key_sequence(number, modifier)?,
        _ => return encode_key(key, modifiers, application_cursor),
    };
    Some(bytes)
}

fn modified_csi(application_cursor: bool, final_byte: char, modifier: u8) -> Vec<u8> {
    if modifier == 1 {
        return cursor_sequence(application_cursor, final_byte as u8);
    }
    format!("\x1b[1;{modifier}{final_byte}").into_bytes()
}

fn modified_tilde(code: u8, modifier: u8) -> Vec<u8> {
    if modifier == 1 {
        format!("\x1b[{code}~").into_bytes()
    } else {
        format!("\x1b[{code};{modifier}~").into_bytes()
    }
}

fn function_key_sequence(number: u8, modifier: u8) -> Option<Vec<u8>> {
    let code = match number {
        1..=4 if modifier == 1 => return Some(vec![0x1b, b'O', b'P' + number - 1]),
        1..=4 => {
            return Some(
                format!("\x1b[1;{modifier}{}", char::from(b'P' + number - 1)).into_bytes(),
            );
        }
        5 => 15,
        6 => 17,
        7 => 18,
        8 => 19,
        9 => 20,
        10 => 21,
        11 => 23,
        12 => 24,
        13..=35 => {
            let codepoint = 57_363 + u32::from(number);
            return Some(if modifier == 1 {
                format!("\x1b[{codepoint}u").into_bytes()
            } else {
                format!("\x1b[{codepoint};{modifier}u").into_bytes()
            });
        }
        _ => return None,
    };
    Some(modified_tilde(code, modifier))
}

fn kitty_key_code(key: TerminalKey) -> Option<u32> {
    Some(match key {
        TerminalKey::Escape => 27,
        TerminalKey::Enter => 13,
        TerminalKey::Tab => 9,
        TerminalKey::Backspace => 127,
        TerminalKey::Space => 32,
        TerminalKey::Character(character) => u32::from(character),
        TerminalKey::Function(number @ 1..=35) => 57363 + u32::from(number),
        TerminalKey::Insert
        | TerminalKey::Delete
        | TerminalKey::ArrowLeft
        | TerminalKey::ArrowRight
        | TerminalKey::ArrowUp
        | TerminalKey::ArrowDown
        | TerminalKey::PageUp
        | TerminalKey::PageDown
        | TerminalKey::Home
        | TerminalKey::End => return None,
        TerminalKey::Function(_) => return None,
    })
}

fn key_codepoint(key: TerminalKey) -> Option<u32> {
    match key {
        TerminalKey::Character(character) => Some(u32::from(character)),
        TerminalKey::Space => Some(32),
        TerminalKey::Tab => Some(9),
        TerminalKey::Enter => Some(13),
        TerminalKey::Backspace => Some(127),
        TerminalKey::Escape => Some(27),
        _ => None,
    }
}

fn modifier_parameter(modifiers: TerminalModifiers) -> u8 {
    1 + u8::from(modifiers.shift)
        + u8::from(modifiers.alt) * 2
        + u8::from(modifiers.control) * 4
        + u8::from(modifiers.logo) * 8
}

pub fn encode_mouse(event: TerminalMouseEvent, encoding: TerminalMouseEncoding) -> Option<Vec<u8>> {
    let button = if event.kind == TerminalMouseEventKind::Release
        && encoding != TerminalMouseEncoding::Sgr
    {
        3 + mouse_modifier_code(event.modifiers)
    } else {
        mouse_button_code(event)?
    };
    let x = u32::from(event.cell.col) + 1;
    let y = u32::from(event.cell.row) + 1;

    match encoding {
        TerminalMouseEncoding::Sgr => {
            let final_byte = if event.kind == TerminalMouseEventKind::Release {
                'm'
            } else {
                'M'
            };
            Some(format!("\x1b[<{button};{x};{y}{final_byte}").into_bytes())
        }
        TerminalMouseEncoding::Default => {
            const MAX_COORDINATE: u32 = 223;
            Some(vec![
                0x1b,
                b'[',
                b'M',
                (button + 32).min(u32::from(u8::MAX)) as u8,
                (x.min(MAX_COORDINATE) + 32) as u8,
                (y.min(MAX_COORDINATE) + 32) as u8,
            ])
        }
        TerminalMouseEncoding::Utf8 => {
            const MAX_COORDINATE: u32 = 2_015;
            let mut bytes = b"\x1b[M".to_vec();
            push_utf8_codepoint(&mut bytes, button + 32)?;
            push_utf8_codepoint(&mut bytes, x.min(MAX_COORDINATE) + 32)?;
            push_utf8_codepoint(&mut bytes, y.min(MAX_COORDINATE) + 32)?;
            Some(bytes)
        }
    }
}

fn mouse_button_code(event: TerminalMouseEvent) -> Option<u32> {
    let modifiers = mouse_modifier_code(event.modifiers);
    let base = match event.kind {
        TerminalMouseEventKind::Release => {
            if event.button.is_wheel() || event.button == TerminalMouseButton::None {
                return None;
            }
            match event.button {
                TerminalMouseButton::Left => 0,
                TerminalMouseButton::Middle => 1,
                TerminalMouseButton::Right => 2,
                TerminalMouseButton::WheelUp
                | TerminalMouseButton::WheelDown
                | TerminalMouseButton::WheelLeft
                | TerminalMouseButton::WheelRight
                | TerminalMouseButton::None => unreachable!(),
            }
        }
        TerminalMouseEventKind::Press => match event.button {
            TerminalMouseButton::Left => 0,
            TerminalMouseButton::Middle => 1,
            TerminalMouseButton::Right => 2,
            TerminalMouseButton::WheelUp => 64,
            TerminalMouseButton::WheelDown => 65,
            TerminalMouseButton::WheelLeft => 66,
            TerminalMouseButton::WheelRight => 67,
            TerminalMouseButton::None => return None,
        },
        TerminalMouseEventKind::Motion => {
            32 + match event.button {
                TerminalMouseButton::Left => 0,
                TerminalMouseButton::Middle => 1,
                TerminalMouseButton::Right => 2,
                TerminalMouseButton::None => 3,
                TerminalMouseButton::WheelUp
                | TerminalMouseButton::WheelDown
                | TerminalMouseButton::WheelLeft
                | TerminalMouseButton::WheelRight => return None,
            }
        }
    };
    Some(base + modifiers)
}

fn mouse_modifier_code(modifiers: TerminalModifiers) -> u32 {
    u32::from(modifiers.shift) * 4
        + u32::from(modifiers.alt) * 8
        + u32::from(modifiers.control) * 16
}

fn push_utf8_codepoint(bytes: &mut Vec<u8>, codepoint: u32) -> Option<()> {
    let character = char::from_u32(codepoint)?;
    let mut encoded = [0_u8; 4];
    bytes.extend_from_slice(character.encode_utf8(&mut encoded).as_bytes());
    Some(())
}

fn cursor_sequence(application_cursor: bool, suffix: u8) -> Vec<u8> {
    vec![0x1b, if application_cursor { b'O' } else { b'[' }, suffix]
}

fn ctrl_character(character: char) -> Option<u8> {
    match character.to_ascii_lowercase() {
        'a'..='z' => Some(character.to_ascii_lowercase() as u8 - b'a' + 1),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_cursor_and_control_keys() {
        assert_eq!(
            encode_key(TerminalKey::ArrowUp, TerminalModifiers::default(), false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            encode_key(TerminalKey::ArrowUp, TerminalModifiers::default(), true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            encode_key(
                TerminalKey::Character('c'),
                TerminalModifiers {
                    control: true,
                    ..TerminalModifiers::default()
                },
                false,
            ),
            Some(vec![3])
        );
    }

    #[test]
    fn alt_prefixes_encoded_keys() {
        assert_eq!(
            encode_key(
                TerminalKey::Backspace,
                TerminalModifiers {
                    alt: true,
                    ..TerminalModifiers::default()
                },
                false,
            ),
            Some(vec![0x1b, 0x7f])
        );
    }

    fn key_event(key: TerminalKey, modifiers: TerminalModifiers) -> TerminalKeyEvent {
        TerminalKeyEvent {
            logical_key: key,
            modified_key: key,
            physical_key: "fixture".to_owned(),
            location: TerminalKeyLocation::Standard,
            text: None,
            modifiers,
            kind: TerminalKeyEventKind::Press,
        }
    }

    #[test]
    fn kitty_encoding_reports_modifiers_repeats_releases_and_associated_text() {
        let flags = KittyKeyboardFlags::new(KittyKeyboardFlags::SUPPORTED);
        let mut event = key_event(
            TerminalKey::Character('a'),
            TerminalModifiers {
                shift: true,
                control: true,
                ..TerminalModifiers::default()
            },
        );
        event.modified_key = TerminalKey::Character('A');
        event.text = Some("A".to_owned());
        event.kind = TerminalKeyEventKind::Repeat;
        assert_eq!(
            encode_key_event(&event, KeyboardProtocolMode::Kitty(flags), false),
            Some(b"\x1b[97:65;6:2;65u".to_vec())
        );
        event.kind = TerminalKeyEventKind::Release;
        assert_eq!(
            encode_key_event(&event, KeyboardProtocolMode::Kitty(flags), false),
            Some(b"\x1b[97:65;6:3u".to_vec())
        );
    }

    #[test]
    fn kitty_progressive_flags_preserve_legacy_text_and_enhance_only_requested_events() {
        let mut text_event = key_event(TerminalKey::Character('a'), TerminalModifiers::default());
        text_event.text = Some("a".to_owned());
        assert_eq!(
            encode_key_event(
                &text_event,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(1)),
                false,
            ),
            Some(b"a".to_vec())
        );

        let control = key_event(
            TerminalKey::Character('c'),
            TerminalModifiers {
                control: true,
                ..TerminalModifiers::default()
            },
        );
        assert_eq!(
            encode_key_event(
                &control,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(1)),
                false,
            ),
            Some(b"\x1b[99;5u".to_vec())
        );

        let enter = key_event(TerminalKey::Enter, TerminalModifiers::default());
        assert_eq!(
            encode_key_event(
                &enter,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(1)),
                false,
            ),
            Some(b"\r".to_vec())
        );

        let mut arrow = key_event(TerminalKey::ArrowUp, TerminalModifiers::default());
        arrow.kind = TerminalKeyEventKind::Repeat;
        assert_eq!(
            encode_key_event(
                &arrow,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(2)),
                false,
            ),
            Some(b"\x1b[1;1:2A".to_vec())
        );
        arrow.kind = TerminalKeyEventKind::Release;
        assert_eq!(
            encode_key_event(
                &arrow,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(2)),
                false,
            ),
            Some(b"\x1b[1;1:3A".to_vec())
        );

        assert_eq!(
            encode_key_event(
                &text_event,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(8)),
                false,
            ),
            Some(b"\x1b[97u".to_vec())
        );
        assert_eq!(
            encode_key_event(
                &text_event,
                KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(24)),
                false,
            ),
            Some(b"\x1b[97;;97u".to_vec())
        );
    }

    #[test]
    fn kitty_and_legacy_cover_function_keys_through_f35() {
        for number in 1..=35 {
            let event = key_event(TerminalKey::Function(number), TerminalModifiers::default());
            assert!(
                encode_key_event(
                    &event,
                    KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(1)),
                    false,
                )
                .is_some(),
                "Kitty must encode F{number}"
            );
            assert!(
                encode_key_event(&event, KeyboardProtocolMode::Legacy, false).is_some(),
                "legacy mode must encode F{number}"
            );
        }
        let f13 = key_event(TerminalKey::Function(13), TerminalModifiers::default());
        let f35 = key_event(TerminalKey::Function(35), TerminalModifiers::default());
        assert_eq!(
            encode_key_event(&f13, KeyboardProtocolMode::Legacy, false),
            Some(b"\x1b[57376u".to_vec())
        );
        assert_eq!(
            encode_key_event(&f35, KeyboardProtocolMode::Legacy, false),
            Some(b"\x1b[57398u".to_vec())
        );
    }

    #[test]
    fn modify_other_keys_encodes_modified_text_and_legacy_suppresses_logo_only() {
        let modified = key_event(
            TerminalKey::Character('x'),
            TerminalModifiers {
                alt: true,
                control: true,
                ..TerminalModifiers::default()
            },
        );
        assert_eq!(
            encode_key_event(&modified, KeyboardProtocolMode::ModifyOtherKeys(2), false),
            Some(b"\x1b[27;7;120~".to_vec())
        );
        let alt_tab = key_event(
            TerminalKey::Tab,
            TerminalModifiers {
                alt: true,
                ..TerminalModifiers::default()
            },
        );
        assert_eq!(
            encode_key_event(&alt_tab, KeyboardProtocolMode::ModifyOtherKeys(1), false),
            Some(b"\x1b[27;3;9~".to_vec())
        );
        let shift_tab = key_event(
            TerminalKey::Tab,
            TerminalModifiers {
                shift: true,
                ..TerminalModifiers::default()
            },
        );
        assert_eq!(
            encode_key_event(&shift_tab, KeyboardProtocolMode::ModifyOtherKeys(1), false),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            encode_key_event(&shift_tab, KeyboardProtocolMode::ModifyOtherKeys(2), false),
            Some(b"\x1b[27;2;9~".to_vec())
        );
        let mut plain_space = key_event(TerminalKey::Space, TerminalModifiers::default());
        plain_space.text = Some(" ".to_owned());
        assert_eq!(
            encode_key_event(
                &plain_space,
                KeyboardProtocolMode::ModifyOtherKeys(3),
                false
            ),
            Some(b"\x1b[27;1;32~".to_vec())
        );
        let logo = key_event(
            TerminalKey::Character('x'),
            TerminalModifiers {
                logo: true,
                ..TerminalModifiers::default()
            },
        );
        assert_eq!(
            encode_key_event(&logo, KeyboardProtocolMode::Legacy, false),
            None
        );
    }

    #[test]
    fn encodes_space_with_terminal_modifiers() {
        assert_eq!(
            encode_key(TerminalKey::Space, TerminalModifiers::default(), false),
            Some(vec![b' '])
        );
        assert_eq!(
            encode_key(
                TerminalKey::Space,
                TerminalModifiers {
                    control: true,
                    ..TerminalModifiers::default()
                },
                false,
            ),
            Some(vec![0])
        );
        assert_eq!(
            encode_key(
                TerminalKey::Space,
                TerminalModifiers {
                    alt: true,
                    ..TerminalModifiers::default()
                },
                false,
            ),
            Some(vec![0x1b, b' '])
        );
        assert_eq!(
            encode_key(
                TerminalKey::Space,
                TerminalModifiers {
                    shift: true,
                    ..TerminalModifiers::default()
                },
                false,
            ),
            Some(vec![b' '])
        );
    }

    #[test]
    fn mouse_modes_filter_motion_and_release() {
        let press = TerminalMouseEvent {
            cell: TerminalCellPoint::new(4, 8),
            button: TerminalMouseButton::Left,
            kind: TerminalMouseEventKind::Press,
            modifiers: TerminalModifiers::default(),
        };
        let release = TerminalMouseEvent {
            kind: TerminalMouseEventKind::Release,
            ..press
        };
        let drag = TerminalMouseEvent {
            kind: TerminalMouseEventKind::Motion,
            ..press
        };
        let hover = TerminalMouseEvent {
            button: TerminalMouseButton::None,
            kind: TerminalMouseEventKind::Motion,
            ..press
        };

        assert!(TerminalMouseMode::Press.reports(press));
        assert!(!TerminalMouseMode::Press.reports(release));
        assert!(TerminalMouseMode::PressRelease.reports(release));
        assert!(!TerminalMouseMode::PressRelease.reports(drag));
        assert!(TerminalMouseMode::ButtonMotion.reports(drag));
        assert!(!TerminalMouseMode::ButtonMotion.reports(hover));
        assert!(TerminalMouseMode::AnyMotion.reports(hover));
    }

    #[test]
    fn encodes_sgr_press_release_motion_and_modifiers() {
        let event = TerminalMouseEvent {
            cell: TerminalCellPoint::new(6, 10),
            button: TerminalMouseButton::Right,
            kind: TerminalMouseEventKind::Press,
            modifiers: TerminalModifiers {
                shift: true,
                control: true,
                ..TerminalModifiers::default()
            },
        };
        assert_eq!(
            encode_mouse(event, TerminalMouseEncoding::Sgr),
            Some(b"\x1b[<22;11;7M".to_vec())
        );
        assert_eq!(
            encode_mouse(
                TerminalMouseEvent {
                    kind: TerminalMouseEventKind::Release,
                    ..event
                },
                TerminalMouseEncoding::Sgr,
            ),
            Some(b"\x1b[<22;11;7m".to_vec())
        );
        assert_eq!(
            encode_mouse(
                TerminalMouseEvent {
                    button: TerminalMouseButton::None,
                    kind: TerminalMouseEventKind::Motion,
                    modifiers: TerminalModifiers::default(),
                    ..event
                },
                TerminalMouseEncoding::Sgr,
            ),
            Some(b"\x1b[<35;11;7M".to_vec())
        );
    }

    #[test]
    fn encodes_default_and_utf8_coordinates() {
        let event = TerminalMouseEvent {
            cell: TerminalCellPoint::new(0, 0),
            button: TerminalMouseButton::Left,
            kind: TerminalMouseEventKind::Press,
            modifiers: TerminalModifiers::default(),
        };
        assert_eq!(
            encode_mouse(event, TerminalMouseEncoding::Default),
            Some(vec![0x1b, b'[', b'M', 32, 33, 33])
        );

        let utf8 = encode_mouse(
            TerminalMouseEvent {
                cell: TerminalCellPoint::new(299, 399),
                ..event
            },
            TerminalMouseEncoding::Utf8,
        )
        .unwrap();
        assert_eq!(&utf8[..3], b"\x1b[M");
        assert_eq!(std::str::from_utf8(&utf8[3..]).unwrap(), " ưŌ");
    }

    #[test]
    fn encodes_vertical_and_horizontal_wheel_buttons() {
        let event = |button| TerminalMouseEvent {
            cell: TerminalCellPoint::new(2, 3),
            button,
            kind: TerminalMouseEventKind::Press,
            modifiers: TerminalModifiers::default(),
        };
        assert_eq!(
            encode_mouse(
                event(TerminalMouseButton::WheelUp),
                TerminalMouseEncoding::Sgr
            ),
            Some(b"\x1b[<64;4;3M".to_vec())
        );
        assert_eq!(
            encode_mouse(
                event(TerminalMouseButton::WheelRight),
                TerminalMouseEncoding::Sgr
            ),
            Some(b"\x1b[<67;4;3M".to_vec())
        );
    }
}
