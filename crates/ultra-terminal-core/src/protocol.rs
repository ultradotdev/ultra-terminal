use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::{KeyboardProtocolMode, KittyKeyboardFlags};

const KEYBOARD_STACK_LIMIT: usize = 32;
const PROTOCOL_BUFFER_LIMIT: usize = 4 * 1024;
const SYNCHRONIZED_OUTPUT_TIMEOUT: Duration = Duration::from_secs(1);
const HYPERLINK_URI_LIMIT: usize = 4 * 1024;
const HYPERLINK_REGISTRY_LIMIT: usize = 2_048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HyperlinkId(pub u32);

#[derive(Clone, Debug, Default)]
struct HyperlinkRegistry {
    uris: Vec<String>,
    active: Option<HyperlinkId>,
}

impl HyperlinkRegistry {
    fn set(&mut self, uri: Option<&str>) -> Option<HyperlinkId> {
        let Some(uri) = uri.filter(|uri| safe_hyperlink_uri(uri)) else {
            self.active = None;
            return None;
        };
        let index = if let Some(index) = self.uris.iter().position(|existing| existing == uri) {
            index
        } else if self.uris.len() < HYPERLINK_REGISTRY_LIMIT {
            self.uris.push(uri.to_owned());
            self.uris.len() - 1
        } else {
            self.active = None;
            return None;
        };
        let id = HyperlinkId(u32::try_from(index + 1).unwrap_or(u32::MAX));
        self.active = Some(id);
        Some(id)
    }

    fn uri(&self, id: HyperlinkId) -> Option<&str> {
        let index = usize::try_from(id.0).ok()?.checked_sub(1)?;
        self.uris.get(index).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalOutputSegment {
    Data(Vec<u8>),
    Hyperlink(Option<String>),
}

#[derive(Debug, Default)]
pub(crate) struct Osc8Scanner {
    pending: Vec<u8>,
}

impl Osc8Scanner {
    pub fn process(&mut self, bytes: &[u8]) -> Vec<TerminalOutputSegment> {
        self.pending.extend_from_slice(bytes);
        let mut segments = Vec::new();
        loop {
            let Some(start) = find_bytes(&self.pending, b"\x1b]8;") else {
                let retain = osc8_prefix_suffix_len(&self.pending);
                let emit_len = self.pending.len().saturating_sub(retain);
                if emit_len > 0 {
                    segments.push(TerminalOutputSegment::Data(
                        self.pending.drain(..emit_len).collect(),
                    ));
                }
                break;
            };
            if start > 0 {
                segments.push(TerminalOutputSegment::Data(
                    self.pending.drain(..start).collect(),
                ));
            }
            let body_start = 4;
            let Some((end, terminator_len)) = find_osc_end(&self.pending[body_start..]) else {
                if self.pending.len() > HYPERLINK_URI_LIMIT + 64 {
                    self.pending.clear();
                    segments.push(TerminalOutputSegment::Hyperlink(None));
                }
                break;
            };
            let body_end = body_start + end;
            let body = String::from_utf8_lossy(&self.pending[body_start..body_end]);
            let uri = body
                .split_once(';')
                .map(|(_, uri)| uri)
                .filter(|uri| !uri.is_empty() && safe_hyperlink_uri(uri))
                .map(str::to_owned);
            segments.push(TerminalOutputSegment::Hyperlink(uri));
            self.pending.drain(..body_end + terminator_len);
        }
        segments
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct KeyboardProtocolStack {
    kitty: Option<KittyKeyboardFlags>,
    entries: Vec<Option<KittyKeyboardFlags>>,
    modify_other_keys: u8,
}

impl KeyboardProtocolStack {
    fn mode(&self) -> KeyboardProtocolMode {
        if let Some(flags) = self.kitty {
            KeyboardProtocolMode::Kitty(flags)
        } else if self.modify_other_keys > 0 {
            KeyboardProtocolMode::ModifyOtherKeys(self.modify_other_keys)
        } else {
            KeyboardProtocolMode::Legacy
        }
    }

    fn set_kitty(&mut self, flags: u8, mode: u8) -> bool {
        let before = self.mode();
        let current = self.kitty.map_or(0, KittyKeyboardFlags::bits);
        let flags = match mode {
            2 => current | flags,
            3 => current & !flags,
            _ => flags,
        };
        self.kitty = Some(KittyKeyboardFlags::new(flags));
        self.mode() != before
    }

    fn push_kitty(&mut self, flags: Option<u8>) -> bool {
        if self.entries.len() == KEYBOARD_STACK_LIMIT {
            self.entries.remove(0);
        }
        self.entries.push(self.kitty);
        self.set_kitty(flags.unwrap_or(0), 1)
    }

    fn pop(&mut self, count: usize) -> bool {
        let before = self.mode();
        for _ in 0..count.max(1) {
            let Some(previous) = self.entries.pop() else {
                self.kitty = None;
                break;
            };
            self.kitty = previous;
        }
        self.mode() != before
    }

    fn set_modify_other_keys(&mut self, level: u8) -> bool {
        let before = self.mode();
        self.modify_other_keys = level.min(3);
        self.mode() != before
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalCapabilityState {
    pub keyboard_mode: KeyboardProtocolMode,
    pub focus_reporting: bool,
    pub synchronized_output: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProtocolUpdate {
    pub responses: Vec<Vec<u8>>,
    pub interactive_changed: bool,
    pub synchronized_started: bool,
    pub synchronized_finished: bool,
}

#[derive(Debug)]
pub(crate) struct TerminalProtocolState {
    main_keyboard: KeyboardProtocolStack,
    alternate_keyboard: KeyboardProtocolStack,
    alternate_screen: bool,
    main_links: HyperlinkRegistry,
    alternate_links: HyperlinkRegistry,
    focus_reporting: bool,
    semantic_focus: bool,
    synchronized_output: bool,
    synchronized_since: Option<Instant>,
    dec_private_modes: HashSet<u16>,
    pending: Vec<u8>,
}

impl Default for TerminalProtocolState {
    fn default() -> Self {
        Self {
            main_keyboard: KeyboardProtocolStack::default(),
            alternate_keyboard: KeyboardProtocolStack::default(),
            alternate_screen: false,
            main_links: HyperlinkRegistry::default(),
            alternate_links: HyperlinkRegistry::default(),
            focus_reporting: false,
            semantic_focus: false,
            synchronized_output: false,
            synchronized_since: None,
            dec_private_modes: HashSet::from([7, 25]),
            pending: Vec::new(),
        }
    }
}

impl TerminalProtocolState {
    pub fn capability_state(&self) -> TerminalCapabilityState {
        TerminalCapabilityState {
            keyboard_mode: self.keyboard_mode(),
            focus_reporting: self.focus_reporting,
            synchronized_output: self.synchronized_output,
        }
    }

    pub fn keyboard_mode(&self) -> KeyboardProtocolMode {
        self.keyboard_stack().mode()
    }

    pub fn focus_report(&mut self, focused: bool) -> Option<&'static [u8]> {
        let changed = self.semantic_focus != focused;
        self.semantic_focus = focused;
        (changed && self.focus_reporting).then_some(if focused { b"\x1b[I" } else { b"\x1b[O" })
    }

    pub fn synchronized_output(&self) -> bool {
        self.synchronized_output
    }

    pub fn set_alternate_screen(&mut self, alternate_screen: bool) -> bool {
        if self.alternate_screen == alternate_screen {
            return false;
        }
        self.alternate_screen = alternate_screen;
        true
    }

    pub fn set_hyperlink(&mut self, uri: Option<&str>) -> Option<HyperlinkId> {
        self.hyperlinks_mut().set(uri)
    }

    pub fn active_hyperlink(&self) -> Option<HyperlinkId> {
        self.hyperlinks().active
    }

    pub fn hyperlink_uri(&self, id: HyperlinkId) -> Option<&str> {
        self.hyperlinks().uri(id)
    }

    pub fn process(&mut self, bytes: &[u8], cursor: (u16, u16)) -> ProtocolUpdate {
        self.pending.extend_from_slice(bytes);
        if self.pending.len() > PROTOCOL_BUFFER_LIMIT {
            let keep_from = self.pending.len() - PROTOCOL_BUFFER_LIMIT;
            self.pending.drain(..keep_from);
        }

        let mut update = ProtocolUpdate::default();
        let mut consumed = 0;
        let mut index = 0;
        while index + 1 < self.pending.len() {
            if self.pending[index] != 0x1b || self.pending[index + 1] != b'[' {
                index += 1;
                consumed = index;
                continue;
            }
            let start = index;
            let Some(final_offset) = self.pending[index + 2..]
                .iter()
                .position(|byte| (0x40..=0x7e).contains(byte))
            else {
                break;
            };
            let final_index = index + 2 + final_offset;
            let final_byte = self.pending[final_index];
            let body = self.pending[index + 2..final_index].to_vec();
            self.apply_csi(&body, final_byte, cursor, &mut update);
            index = final_index + 1;
            consumed = index;
            if start > 0 {
                consumed = consumed.max(start);
            }
        }
        if consumed > 0 {
            self.pending.drain(..consumed);
        }
        update
    }

    pub fn release_stuck_synchronized_output(&mut self, now: Instant) -> bool {
        if self.synchronized_output
            && self
                .synchronized_since
                .is_some_and(|started| now.duration_since(started) >= SYNCHRONIZED_OUTPUT_TIMEOUT)
        {
            self.synchronized_output = false;
            self.synchronized_since = None;
            self.dec_private_modes.remove(&2026);
            return true;
        }
        false
    }

    fn apply_csi(
        &mut self,
        body: &[u8],
        final_byte: u8,
        cursor: (u16, u16),
        update: &mut ProtocolUpdate,
    ) {
        let body = String::from_utf8_lossy(body);
        match final_byte {
            b'u' if body == "?" => {
                let flags = match self.keyboard_mode() {
                    KeyboardProtocolMode::Kitty(flags) => flags.bits(),
                    KeyboardProtocolMode::Legacy | KeyboardProtocolMode::ModifyOtherKeys(_) => 0,
                };
                update
                    .responses
                    .push(format!("\x1b[?{flags}u").into_bytes());
            }
            b'u' if body.starts_with('=') => {
                let mut parameters = body[1..].split(';');
                let flags = parameters.next().and_then(parse_first_u8).unwrap_or(0);
                let mode = parameters.next().and_then(parse_first_u8).unwrap_or(1);
                update.interactive_changed |= self.keyboard_stack_mut().set_kitty(flags, mode);
            }
            b'u' if body.starts_with('>') => {
                let flags = parse_first_u8(&body[1..]);
                update.interactive_changed |= self.keyboard_stack_mut().push_kitty(flags);
            }
            b'u' if body.starts_with('<') => {
                let count = parse_first_usize(&body[1..]).unwrap_or(1);
                update.interactive_changed |= self.keyboard_stack_mut().pop(count);
            }
            b'm' if body.starts_with(">4") => {
                let level = body
                    .strip_prefix(">4;")
                    .and_then(parse_first_u8)
                    .unwrap_or(0);
                update.interactive_changed |=
                    self.keyboard_stack_mut().set_modify_other_keys(level);
            }
            b'm' if body == "?4" => {
                let level = self.keyboard_stack().modify_other_keys;
                update
                    .responses
                    .push(format!("\x1b[>4;{level}m").into_bytes());
            }
            b'h' | b'l' if body.starts_with('?') => {
                let set = final_byte == b'h';
                for mode in body[1..]
                    .split(';')
                    .filter_map(|value| value.parse::<u16>().ok())
                {
                    if supported_private_mode(mode) {
                        if set {
                            if matches!(mode, 9 | 1000 | 1002 | 1003) {
                                for mouse_mode in [9, 1000, 1002, 1003] {
                                    self.dec_private_modes.remove(&mouse_mode);
                                }
                            }
                            self.dec_private_modes.insert(mode);
                        } else {
                            self.dec_private_modes.remove(&mode);
                        }
                    }
                    match mode {
                        1004 => {
                            if self.focus_reporting != set {
                                self.focus_reporting = set;
                                update.interactive_changed = true;
                            }
                        }
                        2026 => {
                            if set && !self.synchronized_output {
                                self.synchronized_output = true;
                                self.synchronized_since = Some(Instant::now());
                                update.synchronized_started = true;
                                update.interactive_changed = true;
                            } else if !set && self.synchronized_output {
                                self.synchronized_output = false;
                                self.synchronized_since = None;
                                update.synchronized_finished = true;
                                update.interactive_changed = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
            b'c' if body.is_empty() || body == "0" => update.responses.push(b"\x1b[?1;2c".to_vec()),
            b'c' if body == ">" || body == ">0" => update.responses.push(b"\x1b[>0;1;0c".to_vec()),
            b'n' if body == "5" => update.responses.push(b"\x1b[0n".to_vec()),
            b'n' if body == "6" => update
                .responses
                .push(format!("\x1b[{};{}R", cursor.0 + 1, cursor.1 + 1).into_bytes()),
            b'p' if body.starts_with('?') && body.ends_with('$') => {
                if let Ok(mode) = body[1..body.len() - 1].parse::<u16>() {
                    let status = self.private_mode_status(mode);
                    update
                        .responses
                        .push(format!("\x1b[?{mode};{status}$y").into_bytes());
                }
            }
            _ => {}
        }
    }

    fn private_mode_status(&self, mode: u16) -> u8 {
        match mode {
            mode if supported_private_mode(mode) => {
                if self.dec_private_modes.contains(&mode) {
                    1
                } else {
                    2
                }
            }
            _ => 0,
        }
    }

    fn keyboard_stack(&self) -> &KeyboardProtocolStack {
        if self.alternate_screen {
            &self.alternate_keyboard
        } else {
            &self.main_keyboard
        }
    }

    fn keyboard_stack_mut(&mut self) -> &mut KeyboardProtocolStack {
        if self.alternate_screen {
            &mut self.alternate_keyboard
        } else {
            &mut self.main_keyboard
        }
    }

    fn hyperlinks(&self) -> &HyperlinkRegistry {
        if self.alternate_screen {
            &self.alternate_links
        } else {
            &self.main_links
        }
    }

    fn hyperlinks_mut(&mut self) -> &mut HyperlinkRegistry {
        if self.alternate_screen {
            &mut self.alternate_links
        } else {
            &mut self.main_links
        }
    }
}

fn safe_hyperlink_uri(uri: &str) -> bool {
    if uri.is_empty() || uri.len() > HYPERLINK_URI_LIMIT || uri.chars().any(char::is_control) {
        return false;
    }
    if let Some(rest) = uri
        .strip_prefix("http://")
        .or_else(|| uri.strip_prefix("https://"))
    {
        return !rest.is_empty() && !rest.starts_with('/');
    }
    if let Some(rest) = uri.strip_prefix("mailto:") {
        return !rest.is_empty();
    }
    if let Some(rest) = uri.strip_prefix("file://") {
        return rest.starts_with('/');
    }
    false
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn find_osc_end(bytes: &[u8]) -> Option<(usize, usize)> {
    for index in 0..bytes.len() {
        if bytes[index] == 0x07 {
            return Some((index, 1));
        }
        if bytes[index] == 0x1b && bytes.get(index + 1) == Some(&b'\\') {
            return Some((index, 2));
        }
    }
    None
}

fn osc8_prefix_suffix_len(bytes: &[u8]) -> usize {
    (1..=bytes.len().min(3))
        .rev()
        .find(|length| b"\x1b]8;".starts_with(&bytes[bytes.len() - length..]))
        .unwrap_or(0)
}

fn parse_first_u8(value: &str) -> Option<u8> {
    value.split(';').next()?.parse().ok()
}

fn supported_private_mode(mode: u16) -> bool {
    matches!(
        mode,
        1 | 6 | 7 | 9 | 25 | 47 | 1000 | 1002 | 1003 | 1004 | 1006 | 1047 | 1049 | 2004 | 2026
    )
}

fn parse_first_usize(value: &str) -> Option<usize> {
    value.split(';').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_sequences_update_and_query_keyboard_flags() {
        let mut state = TerminalProtocolState::default();
        for byte in b"\x1b[=31u" {
            state.process(&[*byte], (0, 0));
        }
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(31))
        );
        let response = state.process(b"\x1b[?u", (0, 0));
        assert_eq!(response.responses, vec![b"\x1b[?31u".to_vec()]);
    }

    #[test]
    fn progressive_flag_modes_set_add_and_remove_exact_bits() {
        let mut state = TerminalProtocolState::default();
        state.process(b"\x1b[=1u", (0, 0));
        state.process(b"\x1b[=6;2u", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(7))
        );
        state.process(b"\x1b[=5;3u", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(2))
        );
        state.process(b"\x1b[>u", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(0))
        );
        state.process(b"\x1b[<u", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(2))
        );
    }

    #[test]
    fn keyboard_stacks_are_separate_and_bounded_per_screen() {
        let mut state = TerminalProtocolState::default();
        for flags in 1..=40 {
            state.process(format!("\x1b[>{flags}u").as_bytes(), (0, 0));
        }
        assert_eq!(state.main_keyboard.entries.len(), KEYBOARD_STACK_LIMIT);
        assert_eq!(
            state.main_keyboard.entries.first(),
            Some(&Some(KittyKeyboardFlags::new(8)))
        );
        state.set_alternate_screen(true);
        assert_eq!(state.keyboard_mode(), KeyboardProtocolMode::Legacy);
        state.process(b"\x1b[>3u", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(KittyKeyboardFlags::new(3))
        );
        state.set_alternate_screen(false);
        state.process(b"\x1b[<u", (0, 0));
        assert!(matches!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(_)
        ));
    }

    #[test]
    fn kitty_takes_precedence_over_modify_other_keys_until_popped() {
        let mut state = TerminalProtocolState::default();
        state.process(b"\x1b[>4;2m", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::ModifyOtherKeys(2)
        );
        state.process(b"\x1b[>1u", (0, 0));
        state.process(b"\x1b[>4;1m", (0, 0));
        assert!(matches!(
            state.keyboard_mode(),
            KeyboardProtocolMode::Kitty(_)
        ));
        assert_eq!(
            state.process(b"\x1b[?4m", (0, 0)).responses,
            vec![b"\x1b[>4;1m".to_vec()]
        );
        state.process(b"\x1b[<u", (0, 0));
        assert_eq!(
            state.keyboard_mode(),
            KeyboardProtocolMode::ModifyOtherKeys(1)
        );
    }

    #[test]
    fn focus_sync_and_truthful_queries_are_core_owned() {
        let mut state = TerminalProtocolState::default();
        let mut update = ProtocolUpdate::default();
        for byte in b"\x1b[?1004h\x1b[?2026h\x1b[5n\x1b[6n\x1b[c\x1b[>c\x1b[?2026$p" {
            let next = state.process(&[*byte], (4, 7));
            update.responses.extend(next.responses);
        }
        assert!(state.capability_state().focus_reporting);
        assert!(state.synchronized_output());
        assert!(update.responses.contains(&b"\x1b[0n".to_vec()));
        assert!(update.responses.contains(&b"\x1b[5;8R".to_vec()));
        assert!(update.responses.contains(&b"\x1b[?1;2c".to_vec()));
        assert!(update.responses.contains(&b"\x1b[>0;1;0c".to_vec()));
        assert!(update.responses.contains(&b"\x1b[?2026;1$y".to_vec()));
    }

    #[test]
    fn private_mode_queries_track_exclusive_mouse_and_alternate_modes() {
        let mut state = TerminalProtocolState::default();
        state.process(b"\x1b[?1000h\x1b[?1003h\x1b[?1047h", (0, 0));
        let update = state.process(
            b"\x1b[?1000$p\x1b[?1003$p\x1b[?1047$p\x1b[?1049$p\x1b[?9999$p",
            (0, 0),
        );
        assert!(update.responses.contains(&b"\x1b[?1000;2$y".to_vec()));
        assert!(update.responses.contains(&b"\x1b[?1003;1$y".to_vec()));
        assert!(update.responses.contains(&b"\x1b[?1047;1$y".to_vec()));
        assert!(update.responses.contains(&b"\x1b[?1049;2$y".to_vec()));
        assert!(update.responses.contains(&b"\x1b[?9999;0$y".to_vec()));
    }

    #[test]
    fn focus_reports_only_semantic_changes_and_remembers_focus_before_mode_enablement() {
        let mut state = TerminalProtocolState::default();
        assert_eq!(state.focus_report(true), None);
        state.process(b"\x1b[?1004h", (0, 0));
        assert_eq!(state.focus_report(true), None);
        assert_eq!(state.focus_report(false), Some(b"\x1b[O".as_slice()));
        assert_eq!(state.focus_report(false), None);
        assert_eq!(state.focus_report(true), Some(b"\x1b[I".as_slice()));
    }

    #[test]
    fn osc8_scanner_handles_split_sequences_and_rejects_unsafe_uris() {
        let mut scanner = Osc8Scanner::default();
        assert_eq!(
            scanner.process(b"before\x1b]8;;https://exa"),
            vec![TerminalOutputSegment::Data(b"before".to_vec())]
        );
        assert_eq!(
            scanner.process(b"mple.com\x1b\\link\x1b]8;;\x1b\\after"),
            vec![
                TerminalOutputSegment::Hyperlink(Some("https://example.com".to_owned())),
                TerminalOutputSegment::Data(b"link".to_vec()),
                TerminalOutputSegment::Hyperlink(None),
                TerminalOutputSegment::Data(b"after".to_vec()),
            ]
        );
        assert_eq!(
            scanner.process(b"\x1b]8;;javascript:alert(1)\x07bad"),
            vec![
                TerminalOutputSegment::Hyperlink(None),
                TerminalOutputSegment::Data(b"bad".to_vec()),
            ]
        );
    }

    #[test]
    fn hyperlink_registries_are_bounded_and_separate_per_screen() {
        let mut state = TerminalProtocolState::default();
        let main = state
            .set_hyperlink(Some("https://example.com/main"))
            .unwrap();
        assert_eq!(state.hyperlink_uri(main), Some("https://example.com/main"));
        state.set_alternate_screen(true);
        assert_eq!(state.active_hyperlink(), None);
        let alternate = state
            .set_hyperlink(Some("mailto:review@example.com"))
            .unwrap();
        assert_eq!(
            state.hyperlink_uri(alternate),
            Some("mailto:review@example.com")
        );
        state.set_alternate_screen(false);
        assert_eq!(state.active_hyperlink(), Some(main));
        assert_eq!(state.set_hyperlink(Some("relative/path")), None);
    }

    #[test]
    fn synchronized_output_force_releases_after_one_second() {
        let mut state = TerminalProtocolState::default();
        state.process(b"\x1b[?2026h", (0, 0));
        let started = state.synchronized_since.unwrap();
        assert!(!state.release_stuck_synchronized_output(started + Duration::from_millis(999)));
        assert!(state.release_stuck_synchronized_output(started + Duration::from_secs(1)));
        assert!(!state.synchronized_output());
        let update = state.process(b"\x1b[?2026$p", (0, 0));
        assert_eq!(update.responses, vec![b"\x1b[?2026;2$y".to_vec()]);
    }
}
