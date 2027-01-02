use super::super::*;
use crate::persistence::ShortcutChordConfig;

const FONT_SIZE_DRAFT: u8 = 1 << 0;
const SCROLLBACK_DRAFT: u8 = 1 << 1;
const PROJECT_RAIL_WIDTH_DRAFT: u8 = 1 << 2;
const PROJECT_RAIL_AUTO_HIDE_DRAFT: u8 = 1 << 3;
const UTILITY_AUTO_HIDE_DELAY_DRAFT: u8 = 1 << 4;
const UTILITY_AUTO_HIDE_WIDTH_DRAFT: u8 = 1 << 5;
const COMMAND_PALETTE_VISIBLE_ROWS_DRAFT: u8 = 1 << 6;
const ALL_NUMERIC_DRAFTS: u8 = FONT_SIZE_DRAFT
    | SCROLLBACK_DRAFT
    | PROJECT_RAIL_WIDTH_DRAFT
    | PROJECT_RAIL_AUTO_HIDE_DRAFT
    | UTILITY_AUTO_HIDE_DELAY_DRAFT
    | UTILITY_AUTO_HIDE_WIDTH_DRAFT
    | COMMAND_PALETTE_VISIBLE_ROWS_DRAFT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreferencesCategory {
    General,
    Appearance,
    Terminal,
    Connections,
    Workspace,
    Keybindings,
}

impl PreferencesCategory {
    pub(crate) const ALL: [Self; 6] = [
        Self::General,
        Self::Appearance,
        Self::Terminal,
        Self::Connections,
        Self::Workspace,
        Self::Keybindings,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Connections => "Shell & Connections",
            Self::Terminal => "Terminal",
            Self::Workspace => "Workspace",
            Self::Keybindings => "Keybindings",
        }
    }
}

pub(crate) struct PreferencesController {
    pub shell_config: shell_config::State,
    pub category: PreferencesCategory,
    pub theme_names: Vec<String>,
    pub custom_theme_names: Vec<String>,
    pub pending_theme_import: Option<ultra_terminal_theme::ThemeSpec>,
    pub font_family_names: Vec<String>,
    pub font_load_generation: u64,
    pub font_loading: Option<String>,
    pub keybinding_query: String,
    pub recording_command: Option<CommandId>,
    pub pending_shortcut: Option<(CommandId, ShortcutChordConfig)>,
    pub shortcut_error: Option<String>,
    pub reset_all_requested: bool,
    pub font_size_draft: String,
    pub scrollback_draft: String,
    pub project_rail_width_draft: String,
    pub project_rail_auto_hide_draft: String,
    pub inspector_utility_auto_hide_draft: String,
    pub inspector_utility_auto_hide_width_draft: String,
    pub command_palette_visible_rows_draft: String,
    pub numeric_draft_generation: u64,
    pub dirty_numeric_drafts: u8,
}

impl PreferencesController {
    pub(crate) fn update(&mut self, message: PreferencesMessage) -> ControllerResult<Message> {
        match message {
            PreferencesMessage::PreferencesOpened => {
                ControllerResult::effect(AppEffect::Route(AppRoute::OpenPreferences))
            }
            PreferencesMessage::ShellConfig(action) => self.shell_config.update(action),
            PreferencesMessage::PreferencesClosed => self
                .commit_numeric_drafts(ALL_NUMERIC_DRAFTS)
                .with_effect(AppEffect::Route(AppRoute::ClosePreferences)),
            PreferencesMessage::PreferencesCategorySelected(category) => {
                self.category = category;
                let action = if category == PreferencesCategory::Connections {
                    self.shell_config.open()
                } else {
                    ControllerResult::none()
                };
                action.with_effect(AppEffect::TransferFocus(FocusAddress {
                    target: FocusTarget::Preferences,
                    ..FocusAddress::default()
                }))
            }
            PreferencesMessage::PromptEditingSelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::PromptEditing(value)),
            ),
            PreferencesMessage::ZshSuggestionsSelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ZshSuggestions(value)),
            ),
            PreferencesMessage::ActivityNotificationsSelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ActivityNotifications(value)),
            ),
            PreferencesMessage::ConfirmPasteSelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ConfirmPaste(value)),
            ),
            PreferencesMessage::CrashRecoverySelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::CrashRecovery(value)),
            ),
            PreferencesMessage::RestoreWorkspaceSelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::RestoreWorkspace(value)),
            ),
            PreferencesMessage::WrapLongLinesSelected(value) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::WrapLongLines(value)),
            ),
            PreferencesMessage::WrapLongLinesToggled => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ToggleWrapLongLines),
            ),
            PreferencesMessage::ThemeSelected(theme) => {
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::Theme(theme)))
            }
            PreferencesMessage::ThemeImportRequested => ControllerResult::task(Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .add_filter("Theme JSON", &["json"])
                        .pick_file()
                        .await
                        .map(|handle| handle.path().to_path_buf())
                },
                Message::ThemeImportPathSelected,
            )),
            PreferencesMessage::ThemeImportPathSelected(Some(path)) => {
                ControllerResult::task(Task::perform(
                    async move {
                        ultra_terminal_theme::ThemeLibrary::read_file(&path)
                            .map_err(|error| error.to_string())
                    },
                    Message::ThemeImportLoaded,
                ))
            }
            PreferencesMessage::ThemeImportPathSelected(None) => ControllerResult::none(),
            PreferencesMessage::ThemeImportLoaded(Ok(theme)) => {
                if palette::builtin_theme_names().contains(&theme.name) {
                    self.shortcut_error = Some(format!(
                        "Custom theme {:?} cannot shadow a built-in theme",
                        theme.name
                    ));
                    return ControllerResult::none();
                }
                if self.custom_theme_names.contains(&theme.name) {
                    self.pending_theme_import = Some(theme);
                    ControllerResult::none()
                } else {
                    ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::InstallTheme(
                        theme,
                    )))
                }
            }
            PreferencesMessage::ThemeImportLoaded(Err(error)) => {
                self.shortcut_error = Some(error);
                ControllerResult::none()
            }
            PreferencesMessage::ThemeImportReplaceConfirmed => {
                let Some(theme) = self.pending_theme_import.take() else {
                    return ControllerResult::none();
                };
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::InstallTheme(
                    theme,
                )))
            }
            PreferencesMessage::ThemeImportReplaceCancelled => {
                self.pending_theme_import = None;
                ControllerResult::none()
            }
            PreferencesMessage::ThemeExportRequested => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ExportThemeRequested),
            ),
            PreferencesMessage::ThemeExportPathSelected(Some(path)) => {
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::ExportTheme(path)))
            }
            PreferencesMessage::ThemeExportPathSelected(None) => ControllerResult::none(),
            PreferencesMessage::FontSizeChanged(size) => {
                self.font_size_draft = format!("{size:.0}");
                self.clear_numeric_draft(FONT_SIZE_DRAFT);
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::FontSize(size)))
            }
            PreferencesMessage::FontSizeDraftChanged(value) => {
                self.font_size_draft = value;
                self.schedule_numeric_draft(FONT_SIZE_DRAFT)
            }
            PreferencesMessage::FontSizeCommitted => {
                self.dirty_numeric_drafts |= FONT_SIZE_DRAFT;
                self.commit_numeric_drafts(FONT_SIZE_DRAFT)
            }
            PreferencesMessage::FontFamilySelected(family) => {
                self.font_load_generation = self.font_load_generation.wrapping_add(1).max(1);
                let generation = self.font_load_generation;
                self.font_loading = Some(family.clone());
                self.shortcut_error = None;
                ControllerResult::task(Task::perform(
                    async move {
                        let prepared = crate::font::prepare_family(&family);
                        (generation, family, prepared)
                    },
                    |(generation, family, prepared)| {
                        Message::FontFamilyPrepared(generation, family, prepared)
                    },
                ))
            }
            PreferencesMessage::FontFamilyPrepared(generation, family, prepared) => {
                if generation != self.font_load_generation {
                    return ControllerResult::none();
                }
                match prepared {
                    Ok(loaded) => {
                        let bytes = loaded.bytes.clone();
                        let loaded_for_message = loaded.clone();
                        let family_for_message = family.clone();
                        let task = if let Some(bytes) = bytes {
                            iced::font::load(bytes).map(move |result| {
                                Message::FontFamilyRegistered(
                                    generation,
                                    family_for_message.clone(),
                                    loaded_for_message.clone(),
                                    result.map_err(|_| "Iced rejected the font data".to_owned()),
                                )
                            })
                        } else {
                            Task::done(Message::FontFamilyRegistered(
                                generation,
                                family,
                                loaded,
                                Ok(()),
                            ))
                        };
                        ControllerResult::task(task)
                    }
                    Err(error) => {
                        self.font_loading = None;
                        self.shortcut_error = Some(error);
                        ControllerResult::none()
                    }
                }
            }
            PreferencesMessage::FontFamilyRegistered(generation, family, loaded, result) => {
                if generation != self.font_load_generation {
                    return ControllerResult::none();
                }
                self.font_loading = None;
                match result {
                    Ok(()) => ControllerResult::effect(AppEffect::ApplySettings(
                        SettingsPatch::FontFamily(family, loaded),
                    )),
                    Err(error) => {
                        self.shortcut_error = Some(error);
                        ControllerResult::none()
                    }
                }
            }
            PreferencesMessage::ShellChanged(shell) => {
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::Shell(shell)))
            }
            PreferencesMessage::DefaultDirectoryRequested => ControllerResult::task(Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .pick_folder()
                        .await
                        .map(|handle| handle.path().to_path_buf())
                },
                Message::DefaultDirectorySelected,
            )),
            PreferencesMessage::DefaultDirectorySelected(Some(path)) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::DefaultDirectory(path)),
            ),
            PreferencesMessage::DefaultDirectorySelected(None) => ControllerResult::none(),
            PreferencesMessage::ScrollbackChanged(scrollback) => ControllerResult::effect({
                self.scrollback_draft = scrollback.to_string();
                self.clear_numeric_draft(SCROLLBACK_DRAFT);
                AppEffect::ApplySettings(SettingsPatch::ScrollbackLines(scrollback))
            }),
            PreferencesMessage::ScrollbackDraftChanged(value) => {
                self.scrollback_draft = value;
                self.schedule_numeric_draft(SCROLLBACK_DRAFT)
            }
            PreferencesMessage::ScrollbackCommitted => {
                self.dirty_numeric_drafts |= SCROLLBACK_DRAFT;
                self.commit_numeric_drafts(SCROLLBACK_DRAFT)
            }
            PreferencesMessage::TerminalMouseBypassSelected(modifier) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::TerminalMouseBypass(modifier)),
            ),
            PreferencesMessage::TerminalScrollDirectionSelected(direction) => {
                ControllerResult::effect(AppEffect::ApplySettings(
                    SettingsPatch::TerminalScrollDirection(direction),
                ))
            }
            PreferencesMessage::DensitySelected(density) => {
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::Density(density)))
            }
            PreferencesMessage::ProjectRailWidthDraftChanged(value) => {
                self.project_rail_width_draft = value;
                self.schedule_numeric_draft(PROJECT_RAIL_WIDTH_DRAFT)
            }
            PreferencesMessage::ProjectRailWidthCommitted => {
                self.dirty_numeric_drafts |= PROJECT_RAIL_WIDTH_DRAFT;
                self.commit_numeric_drafts(PROJECT_RAIL_WIDTH_DRAFT)
            }
            PreferencesMessage::ProjectRailAutoHideDraftChanged(value) => {
                self.project_rail_auto_hide_draft = value;
                self.schedule_numeric_draft(PROJECT_RAIL_AUTO_HIDE_DRAFT)
            }
            PreferencesMessage::ProjectRailAutoHideCommitted => {
                self.dirty_numeric_drafts |= PROJECT_RAIL_AUTO_HIDE_DRAFT;
                self.commit_numeric_drafts(PROJECT_RAIL_AUTO_HIDE_DRAFT)
            }
            PreferencesMessage::InspectorUtilityAutoHideDelayChanged(value) => {
                self.inspector_utility_auto_hide_draft = value.to_string();
                self.clear_numeric_draft(UTILITY_AUTO_HIDE_DELAY_DRAFT);
                ControllerResult::effect(AppEffect::ApplySettings(
                    SettingsPatch::InspectorUtilityAutoHideDelay(value),
                ))
            }
            PreferencesMessage::InspectorUtilityAutoHideDraftChanged(value) => {
                self.inspector_utility_auto_hide_draft = value;
                self.schedule_numeric_draft(UTILITY_AUTO_HIDE_DELAY_DRAFT)
            }
            PreferencesMessage::InspectorUtilityAutoHideCommitted => {
                self.dirty_numeric_drafts |= UTILITY_AUTO_HIDE_DELAY_DRAFT;
                self.commit_numeric_drafts(UTILITY_AUTO_HIDE_DELAY_DRAFT)
            }
            PreferencesMessage::InspectorUtilityAutoHideWidthChanged(value) => {
                self.inspector_utility_auto_hide_width_draft = format!("{value:.0}");
                self.clear_numeric_draft(UTILITY_AUTO_HIDE_WIDTH_DRAFT);
                ControllerResult::effect(AppEffect::ApplySettings(
                    SettingsPatch::InspectorUtilityAutoHideWidth(value),
                ))
            }
            PreferencesMessage::InspectorUtilityAutoHideWidthDraftChanged(value) => {
                self.inspector_utility_auto_hide_width_draft = value;
                self.schedule_numeric_draft(UTILITY_AUTO_HIDE_WIDTH_DRAFT)
            }
            PreferencesMessage::InspectorUtilityAutoHideWidthCommitted => {
                self.dirty_numeric_drafts |= UTILITY_AUTO_HIDE_WIDTH_DRAFT;
                self.commit_numeric_drafts(UTILITY_AUTO_HIDE_WIDTH_DRAFT)
            }
            PreferencesMessage::CommandPaletteVisibleRowsChanged(value) => {
                self.command_palette_visible_rows_draft = value.to_string();
                self.clear_numeric_draft(COMMAND_PALETTE_VISIBLE_ROWS_DRAFT);
                ControllerResult::effect(AppEffect::ApplySettings(
                    SettingsPatch::CommandPaletteVisibleRows(value),
                ))
            }
            PreferencesMessage::CommandPaletteVisibleRowsDraftChanged(value) => {
                self.command_palette_visible_rows_draft = value;
                self.schedule_numeric_draft(COMMAND_PALETTE_VISIBLE_ROWS_DRAFT)
            }
            PreferencesMessage::CommandPaletteVisibleRowsCommitted => {
                self.dirty_numeric_drafts |= COMMAND_PALETTE_VISIBLE_ROWS_DRAFT;
                self.commit_numeric_drafts(COMMAND_PALETTE_VISIBLE_ROWS_DRAFT)
            }
            PreferencesMessage::NumericDraftCommitDue(generation) => {
                if generation != self.numeric_draft_generation {
                    ControllerResult::none()
                } else {
                    self.commit_numeric_drafts(ALL_NUMERIC_DRAFTS)
                }
            }
            PreferencesMessage::CurrentProjectInspectorSelected(open) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::CurrentProjectInspector(if open {
                    InspectorIntent::Open
                } else {
                    InspectorIntent::Closed
                })),
            ),
            PreferencesMessage::NewProjectInspectorDefaultSelected(open) => {
                ControllerResult::effect(AppEffect::ApplySettings(
                    SettingsPatch::NewProjectInspectorDefault(open),
                ))
            }
            PreferencesMessage::CollapseEmptyPaneAfterTabMoveSelected(collapse) => {
                ControllerResult::effect(AppEffect::ApplySettings(
                    SettingsPatch::CollapseEmptyPaneAfterTabMove(collapse),
                ))
            }
            PreferencesMessage::ProjectRailIntentSelected(intent) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ProjectRailIntent(intent)),
            ),
            PreferencesMessage::KeybindingQueryChanged(query) => {
                self.keybinding_query = query;
                ControllerResult::none()
            }
            PreferencesMessage::KeybindingRecordingStarted(command) => {
                self.recording_command = Some(command);
                self.pending_shortcut = None;
                self.shortcut_error = None;
                ControllerResult::none()
            }
            PreferencesMessage::KeybindingRecordingCancelled => {
                self.recording_command = None;
                self.pending_shortcut = None;
                self.shortcut_error = None;
                ControllerResult::none()
            }
            PreferencesMessage::KeybindingCleared(command) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::Shortcut(command, None)),
            ),
            PreferencesMessage::KeybindingReset(command) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::ResetShortcut(command)),
            ),
            PreferencesMessage::KeybindingWarningConfirmed => {
                let Some((command, shortcut)) = self.pending_shortcut.take() else {
                    return ControllerResult::none();
                };
                self.recording_command = None;
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::Shortcut(
                    command,
                    Some(shortcut),
                )))
            }
            PreferencesMessage::KeybindingWarningCancelled => {
                self.pending_shortcut = None;
                ControllerResult::none()
            }
            PreferencesMessage::KeybindingResetAllRequested => {
                self.reset_all_requested = true;
                ControllerResult::none()
            }
            PreferencesMessage::KeybindingResetAllConfirmed => {
                self.reset_all_requested = false;
                self.recording_command = None;
                self.pending_shortcut = None;
                ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::ResetAllShortcuts))
            }
            PreferencesMessage::KeybindingResetAllCancelled => {
                self.reset_all_requested = false;
                ControllerResult::none()
            }
        }
    }

    fn schedule_numeric_draft(&mut self, draft: u8) -> ControllerResult<Message> {
        self.dirty_numeric_drafts |= draft;
        self.shortcut_error = None;
        self.numeric_draft_generation = self.numeric_draft_generation.wrapping_add(1).max(1);
        let generation = self.numeric_draft_generation;
        ControllerResult::task(Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(
                    Metrics::PREFERENCES_NUMERIC_SAVE_DEBOUNCE_MS,
                ))
                .await;
                generation
            },
            Message::NumericDraftCommitDue,
        ))
    }

    fn clear_numeric_draft(&mut self, draft: u8) {
        if self.dirty_numeric_drafts & draft != 0 {
            self.dirty_numeric_drafts &= !draft;
            self.numeric_draft_generation = self.numeric_draft_generation.wrapping_add(1).max(1);
            self.shortcut_error = None;
        }
    }

    pub(crate) fn clear_project_rail_width_draft(&mut self) {
        self.clear_numeric_draft(PROJECT_RAIL_WIDTH_DRAFT);
    }

    pub(crate) fn clear_project_rail_auto_hide_draft(&mut self) {
        self.clear_numeric_draft(PROJECT_RAIL_AUTO_HIDE_DRAFT);
    }

    fn commit_numeric_drafts(&mut self, requested: u8) -> ControllerResult<Message> {
        let requested = self.dirty_numeric_drafts & requested;
        if requested == 0 {
            return ControllerResult::none();
        }

        let mut patch = NumericPreferencesPatch::default();
        let mut committed = 0;
        let mut first_error = None;

        if requested & FONT_SIZE_DRAFT != 0 {
            match parse_finite_f32(&self.font_size_draft) {
                Some(value) => {
                    patch.font_size = Some(value);
                    committed |= FONT_SIZE_DRAFT;
                }
                None => first_error = Some("Font size must be a number".to_owned()),
            }
        }
        if requested & SCROLLBACK_DRAFT != 0 {
            match self.scrollback_draft.trim().parse::<usize>() {
                Ok(value) => {
                    patch.scrollback_lines = Some(value);
                    committed |= SCROLLBACK_DRAFT;
                }
                Err(_) if first_error.is_none() => {
                    first_error = Some("Scrollback must be a whole number".to_owned());
                }
                Err(_) => {}
            }
        }
        if requested & PROJECT_RAIL_WIDTH_DRAFT != 0 {
            match parse_finite_f32(&self.project_rail_width_draft) {
                Some(value) => {
                    patch.project_rail_width = Some(value);
                    committed |= PROJECT_RAIL_WIDTH_DRAFT;
                }
                None if first_error.is_none() => {
                    first_error = Some("Project rail width must be a number".to_owned());
                }
                None => {}
            }
        }
        if requested & PROJECT_RAIL_AUTO_HIDE_DRAFT != 0 {
            match self.project_rail_auto_hide_draft.trim().parse::<u64>() {
                Ok(value) => {
                    patch.project_rail_auto_hide_delay = Some(value);
                    committed |= PROJECT_RAIL_AUTO_HIDE_DRAFT;
                }
                Err(_) if first_error.is_none() => {
                    first_error = Some("Auto-hide delay must be a whole number".to_owned());
                }
                Err(_) => {}
            }
        }
        if requested & UTILITY_AUTO_HIDE_DELAY_DRAFT != 0 {
            match self.inspector_utility_auto_hide_draft.trim().parse::<u64>() {
                Ok(value) => {
                    patch.inspector_utility_auto_hide_delay = Some(value);
                    committed |= UTILITY_AUTO_HIDE_DELAY_DRAFT;
                }
                Err(_) if first_error.is_none() => {
                    first_error = Some("Inspector utility delay must be a whole number".to_owned());
                }
                Err(_) => {}
            }
        }
        if requested & UTILITY_AUTO_HIDE_WIDTH_DRAFT != 0 {
            match parse_finite_f32(&self.inspector_utility_auto_hide_width_draft) {
                Some(value) => {
                    patch.inspector_utility_auto_hide_width = Some(value);
                    committed |= UTILITY_AUTO_HIDE_WIDTH_DRAFT;
                }
                None if first_error.is_none() => {
                    first_error =
                        Some("Inspector utility auto-hide width must be a number".to_owned());
                }
                None => {}
            }
        }
        if requested & COMMAND_PALETTE_VISIBLE_ROWS_DRAFT != 0 {
            match self
                .command_palette_visible_rows_draft
                .trim()
                .parse::<usize>()
            {
                Ok(value) => {
                    patch.command_palette_visible_rows = Some(value);
                    committed |= COMMAND_PALETTE_VISIBLE_ROWS_DRAFT;
                }
                Err(_) if first_error.is_none() => {
                    first_error = Some("Command palette entries must be a whole number".to_owned());
                }
                Err(_) => {}
            }
        }

        self.dirty_numeric_drafts &= !committed;
        self.numeric_draft_generation = self.numeric_draft_generation.wrapping_add(1).max(1);
        self.shortcut_error = first_error;

        if patch.is_empty() {
            ControllerResult::none()
        } else {
            ControllerResult::effect(AppEffect::ApplySettings(SettingsPatch::NumericPreferences(
                patch,
            )))
        }
    }
}

fn parse_finite_f32(value: &str) -> Option<f32> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controller() -> PreferencesController {
        PreferencesController {
            category: PreferencesCategory::General,
            shell_config: Default::default(),
            theme_names: Vec::new(),
            custom_theme_names: Vec::new(),
            pending_theme_import: None,
            font_family_names: vec!["Automatic".to_owned()],
            font_load_generation: 0,
            font_loading: None,
            keybinding_query: String::new(),
            recording_command: None,
            pending_shortcut: None,
            shortcut_error: None,
            reset_all_requested: false,
            font_size_draft: "14".to_owned(),
            scrollback_draft: "10000".to_owned(),
            project_rail_width_draft: "240".to_owned(),
            project_rail_auto_hide_draft: "450".to_owned(),
            inspector_utility_auto_hide_draft: "600".to_owned(),
            inspector_utility_auto_hide_width_draft: "560".to_owned(),
            command_palette_visible_rows_draft: "7".to_owned(),
            numeric_draft_generation: 0,
            dirty_numeric_drafts: 0,
        }
    }

    #[test]
    fn numeric_text_commits_emit_typed_settings_and_reject_invalid_input() {
        let mut preferences = controller();
        preferences.update(PreferencesMessage::FontSizeDraftChanged("17.5".to_owned()));
        let result = preferences.update(PreferencesMessage::FontSizeCommitted);
        assert!(matches!(
            result.effects.as_slice(),
            [AppEffect::ApplySettings(SettingsPatch::NumericPreferences(patch))]
                if patch.font_size == Some(17.5)
        ));

        preferences.update(PreferencesMessage::ScrollbackDraftChanged(
            "not-a-number".to_owned(),
        ));
        let result = preferences.update(PreferencesMessage::ScrollbackCommitted);
        assert!(result.effects.is_empty());
        assert_eq!(
            preferences.shortcut_error.as_deref(),
            Some("Scrollback must be a whole number")
        );

        preferences.update(PreferencesMessage::InspectorUtilityAutoHideDraftChanged(
            "750".to_owned(),
        ));
        let result = preferences.update(PreferencesMessage::InspectorUtilityAutoHideCommitted);
        assert!(matches!(
            result.effects.as_slice(),
            [AppEffect::ApplySettings(SettingsPatch::NumericPreferences(patch))]
                if patch.inspector_utility_auto_hide_delay == Some(750)
        ));

        preferences.update(
            PreferencesMessage::InspectorUtilityAutoHideWidthDraftChanged("640".to_owned()),
        );
        let result = preferences.update(PreferencesMessage::InspectorUtilityAutoHideWidthCommitted);
        assert!(matches!(
            result.effects.as_slice(),
            [AppEffect::ApplySettings(SettingsPatch::NumericPreferences(patch))]
                if patch.inspector_utility_auto_hide_width == Some(640.0)
        ));

        preferences.update(PreferencesMessage::CommandPaletteVisibleRowsDraftChanged(
            "8".to_owned(),
        ));
        let result = preferences.update(PreferencesMessage::CommandPaletteVisibleRowsCommitted);
        assert!(matches!(
            result.effects.as_slice(),
            [AppEffect::ApplySettings(SettingsPatch::NumericPreferences(patch))]
                if patch.command_palette_visible_rows == Some(8)
        ));
    }

    #[test]
    fn numeric_drafts_debounce_as_one_generation_owned_batch() {
        let mut preferences = controller();
        preferences.update(PreferencesMessage::FontSizeDraftChanged("16".to_owned()));
        let stale_generation = preferences.numeric_draft_generation;
        preferences.update(PreferencesMessage::ScrollbackDraftChanged(
            "12000".to_owned(),
        ));
        let current_generation = preferences.numeric_draft_generation;

        let stale = preferences.update(PreferencesMessage::NumericDraftCommitDue(stale_generation));
        assert!(stale.effects.is_empty());
        assert_ne!(preferences.dirty_numeric_drafts, 0);

        let current = preferences.update(PreferencesMessage::NumericDraftCommitDue(
            current_generation,
        ));
        assert!(matches!(
            current.effects.as_slice(),
            [AppEffect::ApplySettings(SettingsPatch::NumericPreferences(patch))]
                if patch.font_size == Some(16.0)
                    && patch.scrollback_lines == Some(12_000)
        ));
        assert_eq!(preferences.dirty_numeric_drafts, 0);
    }

    #[test]
    fn closing_preferences_flushes_valid_drafts_and_preserves_invalid_ones() {
        let mut preferences = controller();
        preferences.update(PreferencesMessage::ProjectRailWidthDraftChanged(
            "312".to_owned(),
        ));
        preferences.update(PreferencesMessage::CommandPaletteVisibleRowsDraftChanged(
            "invalid".to_owned(),
        ));

        let result = preferences.update(PreferencesMessage::PreferencesClosed);
        assert!(matches!(
            result.effects.as_slice(),
            [
                AppEffect::ApplySettings(SettingsPatch::NumericPreferences(patch)),
                AppEffect::Route(AppRoute::ClosePreferences),
            ] if patch.project_rail_width == Some(312.0)
                && patch.command_palette_visible_rows.is_none()
        ));
        assert_eq!(
            preferences.dirty_numeric_drafts,
            COMMAND_PALETTE_VISIBLE_ROWS_DRAFT
        );
        assert_eq!(
            preferences.shortcut_error.as_deref(),
            Some("Command palette entries must be a whole number")
        );
    }

    #[test]
    fn explicit_step_change_cancels_an_older_typed_draft() {
        let mut preferences = controller();
        preferences.update(PreferencesMessage::ProjectRailWidthDraftChanged(
            "312".to_owned(),
        ));
        let stale_generation = preferences.numeric_draft_generation;

        preferences.clear_numeric_draft(PROJECT_RAIL_WIDTH_DRAFT);
        preferences.project_rail_width_draft = "320".to_owned();
        let result =
            preferences.update(PreferencesMessage::NumericDraftCommitDue(stale_generation));

        assert!(result.effects.is_empty());
        assert_eq!(preferences.dirty_numeric_drafts, 0);
        assert_eq!(preferences.project_rail_width_draft, "320");
    }

    #[test]
    fn inspector_controls_and_shortcut_warning_emit_explicit_settings() {
        let mut preferences = controller();
        let current = preferences.update(PreferencesMessage::CurrentProjectInspectorSelected(true));
        assert!(matches!(
            current.effects.as_slice(),
            [AppEffect::ApplySettings(
                SettingsPatch::CurrentProjectInspector(InspectorIntent::Open)
            )]
        ));
        let future =
            preferences.update(PreferencesMessage::NewProjectInspectorDefaultSelected(true));
        assert!(matches!(
            future.effects.as_slice(),
            [AppEffect::ApplySettings(
                SettingsPatch::NewProjectInspectorDefault(true)
            )]
        ));
        let final_tab_move = preferences.update(
            PreferencesMessage::CollapseEmptyPaneAfterTabMoveSelected(true),
        );
        assert!(matches!(
            final_tab_move.effects.as_slice(),
            [AppEffect::ApplySettings(
                SettingsPatch::CollapseEmptyPaneAfterTabMove(true)
            )]
        ));

        let command = CommandId("files.quick-open");
        let shortcut = ShortcutChordConfig {
            key: "r".to_owned(),
            modifiers: crate::persistence::ShortcutModifiersConfig {
                control: true,
                ..crate::persistence::ShortcutModifiersConfig::default()
            },
        };
        preferences.recording_command = Some(command);
        preferences.pending_shortcut = Some((command, shortcut.clone()));
        let warning = preferences.update(PreferencesMessage::KeybindingWarningConfirmed);
        assert!(matches!(
            warning.effects.as_slice(),
            [AppEffect::ApplySettings(SettingsPatch::Shortcut(id, Some(bound)))]
                if *id == command && *bound == shortcut
        ));
        assert!(preferences.recording_command.is_none());
        assert!(preferences.pending_shortcut.is_none());
    }

    #[test]
    fn stale_font_completion_cannot_mutate_preferences_state() {
        let mut preferences = controller();
        preferences.font_load_generation = 9;
        preferences.font_loading = Some("Automatic".to_owned());
        let loaded = crate::font::prepare_family("Automatic").unwrap();
        let result = preferences.update(PreferencesMessage::FontFamilyPrepared(
            8,
            "Automatic".to_owned(),
            Ok(loaded),
        ));
        assert!(result.effects.is_empty());
        assert_eq!(preferences.font_loading.as_deref(), Some("Automatic"));
    }
}
