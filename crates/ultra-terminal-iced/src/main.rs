mod accessibility;
mod agents;
mod app;
pub mod documents;
mod files;
mod fixture;
mod folder_watcher;
mod font;
mod git;
#[path = "../../../src/git_shared.rs"]
mod git_shared;
mod language;
#[cfg(target_os = "macos")]
mod macos_window;
mod native_caret;
mod palette;
mod persistence;
mod preview;
#[cfg(target_os = "macos")]
mod preview_bridge;
mod product;
mod recovery;
mod syntax;
mod terminal_canvas;
mod terminal_input;
mod ui;
mod ui_capture;
mod updates;
mod window_state;
mod workspace;

fn main() -> iced::Result {
    ultra_terminal_core::shutdown::install_exit_hook();
    app::run()
}
