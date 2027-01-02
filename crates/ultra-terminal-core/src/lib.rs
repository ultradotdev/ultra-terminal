pub mod buffer;
mod engine;
mod input;
mod protocol;
mod scene;
pub mod shutdown;

pub use engine::{
    CursorShape, TerminalEngine, TerminalEvent, TerminalInteractionSnapshot,
    TerminalPerformanceCounters, TerminalPerformanceSnapshot, TerminalSnapshot,
    TerminalSpawnCommand, TerminalSpawnOptions,
};
pub use input::{
    KeyboardProtocolMode, KittyKeyboardFlags, TerminalCellPoint, TerminalInput, TerminalKey,
    TerminalKeyEvent, TerminalKeyEventKind, TerminalKeyLocation, TerminalModifiers,
    TerminalMouseButton, TerminalMouseEncoding, TerminalMouseEvent, TerminalMouseEventKind,
    TerminalMouseMode, encode_key, encode_key_event, encode_mouse,
};
pub use protocol::{HyperlinkId, TerminalCapabilityState};
pub use scene::{
    CellSnapshot, CursorScene, Point, PowerlineGlyph, Rect, Rgb, SceneGlyph, SceneRun,
    TerminalColor, TerminalScene, TerminalTheme, UnderlineStyle, build_scene,
    powerline_shape_points,
};
