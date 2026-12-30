//! Semantic controls registered during layout painting. AX press requests return
//! to the same scoped controller routes as mouse / keyboard selection.
use crate::workspace::{
    EditorViewScope, InspectorWorkspaceScope, PaneWorkspaceScope, ProjectId, WorkspaceTabId,
};
use iced::Rectangle;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Tour(crate::app::TourAction),
    Paste(bool),
    Recovery(bool),
    CloseEditor(crate::documents::EditorViewId, crate::files::CloseDecision),
    Project(ProjectId),
    Tab(PaneWorkspaceScope, WorkspaceTabId),
    AddTab(PaneWorkspaceScope),
    Preview(InspectorWorkspaceScope, crate::preview::PreviewViewId),
    Markdown(EditorViewScope, bool),
    Editor(EditorViewScope),
    Entry(InspectorWorkspaceScope, PathBuf, bool),
    Command(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub label: String,
    pub selected: bool,
    pub action: Action,
    pub bounds: Rectangle,
}

thread_local! {
    static FRAME: std::cell::RefCell<Vec<Control>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn begin() {
    FRAME.with_borrow_mut(Vec::clear);
}
pub fn record(
    label: &str,
    selected: bool,
    action: &Action,
    bounds: Rectangle,
    viewport: &Rectangle,
) {
    if let Some(bounds) = bounds.intersection(viewport) {
        FRAME.with_borrow_mut(|frame| {
            frame.push(Control {
                label: label.to_owned(),
                selected,
                action: action.clone(),
                bounds,
            })
        });
    }
}

pub fn finish() {
    #[cfg(target_os = "macos")]
    FRAME.with_borrow_mut(|frame| {
        let modal = |item: &Control| {
            matches!(
                item.action,
                Action::Tour(_) | Action::Paste(_) | Action::Recovery(_) | Action::CloseEditor(..)
            )
        };
        if frame.iter().any(modal) {
            frame.retain(modal);
        }
        crate::macos_window::sync_accessibility(frame)
    });
}
