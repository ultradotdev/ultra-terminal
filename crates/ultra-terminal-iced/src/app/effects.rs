use std::path::PathBuf;

use iced::{Task, window};

use crate::persistence::{TerminalMouseBypassModifier, TerminalScrollDirection};
use crate::ui::focus::FocusAddress;
use crate::ui::metrics::UiDensity;

use super::commands::CommandId;
use super::{ShellMessage, WindowMessage, WorkbenchMessage};
use crate::persistence::ShortcutChordConfig;
use crate::ui::layout::{InspectorIntent, ProjectRailIntent};

#[derive(Clone, Debug)]
pub(crate) struct NotificationRequest {
    pub message: String,
    pub error: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum DialogRequest {
    Dismiss,
    Show(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PersistRequest {
    Debounced,
    Immediate,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NumericPreferencesPatch {
    pub font_size: Option<f32>,
    pub scrollback_lines: Option<usize>,
    pub project_rail_width: Option<f32>,
    pub project_rail_auto_hide_delay: Option<u64>,
    pub inspector_utility_auto_hide_delay: Option<u64>,
    pub inspector_utility_auto_hide_width: Option<f32>,
    pub command_palette_visible_rows: Option<usize>,
}

impl NumericPreferencesPatch {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SettingsPatch {
    Theme(String),
    ConfirmPaste(bool),
    ActivityNotifications(bool),
    PromptEditing(bool),
    ZshSuggestions(bool),
    CrashRecovery(bool),
    RestoreWorkspace(bool),
    WrapLongLines(bool),
    FontSize(f32),
    FontFamily(String, crate::font::LoadedFont),
    Shell(String),
    ScrollbackLines(usize),
    Density(UiDensity),
    DefaultDirectory(PathBuf),
    TerminalMouseBypass(TerminalMouseBypassModifier),
    TerminalScrollDirection(TerminalScrollDirection),
    ToggleRestoreWorkspace,
    ToggleWrapLongLines,
    NormalWindowWidth(f32),
    NormalWindowHeight(f32),
    CurrentProjectInspector(InspectorIntent),
    NewProjectInspectorDefault(bool),
    CollapseEmptyPaneAfterTabMove(bool),
    ProjectRailIntent(ProjectRailIntent),
    InspectorUtilityAutoHideDelay(u64),
    InspectorUtilityAutoHideWidth(f32),
    CommandPaletteVisibleRows(usize),
    NumericPreferences(NumericPreferencesPatch),
    Shortcut(CommandId, Option<ShortcutChordConfig>),
    ResetShortcut(CommandId),
    ResetAllShortcuts,
    InstallTheme(ultra_terminal_theme::ThemeSpec),
    ExportThemeRequested,
    ExportTheme(PathBuf),
}

#[derive(Clone)]
pub(crate) enum AppRoute {
    RefreshWorkbench,
    RefreshInspector,
    ToggleDesignLab,
    OpenPreferences,
    ClosePreferences,
    ConnectSsh(String),
    WindowResized { id: window::Id, size: iced::Size },
    Window(WindowMessage),
    Shell(ShellMessage),
    Workbench(WorkbenchMessage),
}

#[derive(Clone)]
pub(crate) enum AppEffect {
    Route(AppRoute),
    TransferFocus(FocusAddress),
    Notify(NotificationRequest),
    PresentDialog(DialogRequest),
    Persist(PersistRequest),
    ApplySettings(SettingsPatch),
    RefreshLayout,
    CloseWindow(window::Id),
    Exit,
}

pub(crate) struct ControllerResult<M> {
    pub task: Task<M>,
    pub effects: Vec<AppEffect>,
}

impl<M> ControllerResult<M> {
    pub fn none() -> Self {
        Self {
            task: Task::none(),
            effects: Vec::new(),
        }
    }

    pub fn task(task: Task<M>) -> Self {
        Self {
            task,
            effects: Vec::new(),
        }
    }

    pub fn effect(effect: AppEffect) -> Self {
        Self {
            task: Task::none(),
            effects: vec![effect],
        }
    }

    pub fn with_effect(mut self, effect: AppEffect) -> Self {
        self.effects.push(effect);
        self
    }
}
