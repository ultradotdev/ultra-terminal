use super::*;

fn paste_needs_review(text: &str, warn: bool) -> bool {
    text.chars()
        .any(|c| c.is_control() && (warn || !matches!(c, '\n' | '\r' | '\t')))
}

impl App {
    pub(super) fn request_paste(&mut self, scope: PtyTabScope, text: String) {
        if self.focused_pty_scope() != Some(scope) || self.confirmation_surface().is_some() {
            return;
        }
        if paste_needs_review(&text, self.config.confirm_paste) {
            self.workbench.pending_paste = Some((scope, text));
            self.capture_focus_target(FocusTarget::Dialog);
        } else {
            self.send_pty(scope, TerminalInput::Paste(text));
        }
    }

    pub(in crate::app) fn update(&mut self, message: Message) -> Task<Message> {
        let result =
            match message {
                Message::Window(message) => self.window.update(message, &self.launch_mode),
                Message::Shell(message) => self.shell.update(message),
                Message::Workbench(message) => self.workbench.update(message),
                Message::Preferences(message) => self.preferences.update(message),
                Message::Capture(message) => {
                    if self.launch_mode.workbench_scenario().is_some_and(
                        WorkbenchPreviewScenario::is_pane_interaction_lifecycle_candidate,
                    ) && self.capture.ticks >= 1
                    {
                        // Startup focus routing intentionally dismisses transient overlays. Reapply
                        // the deterministic Layer 10 review state immediately before capture.
                        self.prepare_pane_interaction_capture_state();
                    }
                    if self.launch_mode.workbench_scenario().is_some_and(
                        WorkbenchPreviewScenario::is_comprehensive_command_surfaces_candidate,
                    ) && self.capture.ticks >= 1
                    {
                        self.prepare_command_surface_capture_state();
                    }
                    if self
                        .launch_mode
                        .workbench_scenario()
                        .is_some_and(|scenario| {
                            scenario == WorkbenchPreviewScenario::PreferencesCommandConfiguration
                        })
                        && self.capture.ticks >= 1
                    {
                        self.prepare_preferences_capture_state();
                    }
                    let focus_id = self.capture_focus_id();
                    self.capture.update(message, focus_id)
                }
                Message::DesignLab(message) => self.design_lab.update(message),
            };
        let task = self.apply_controller_result(result);
        if self.workbench.terminal_find.as_ref().is_some_and(|find| {
            Some(find.scope) != self.focused_pty_scope() || self.confirmation_surface().is_some()
        }) {
            self.workbench.terminal_find = None;
        }
        if self.window.focused
            && let Some(scope) = self.focused_pty_scope()
        {
            match scope {
                PtyTabScope::Terminal(t) => {
                    if let Some(tab) = self.terminal_tab_mut(t) {
                        tab.activity.unread = None
                    }
                }
                PtyTabScope::Agent(t) => {
                    if let Some(tab) = self.agent_tab_mut(t) {
                        tab.unread = None
                    }
                }
            }
        }
        // An asynchronous confirmation always takes priority over onboarding.
        if self.shell.tour.is_some() && self.dialog_cancel_message().is_some() {
            self.shell.tour = None;
        }
        #[cfg(target_os = "macos")]
        if self.window.preview_window_id.is_some() {
            let projection = self.native_menu_projection();
            if let Err(error) = crate::macos_window::sync_native_menu(&projection) {
                eprintln!("Iced native menu warning: {error}");
            }
        }
        Task::batch([
            task,
            self.latency_readback(),
            self.sync_preview_surfaces_if_changed(),
            self.sync_terminal_inspector(),
            self.sync_project_watchers(),
        ])
    }

    fn apply_controller_result(&mut self, result: ControllerResult<Message>) -> Task<Message> {
        let mut tasks = vec![result.task];
        for effect in result.effects {
            tasks.push(self.apply_effect(effect));
        }
        Task::batch(tasks)
    }

    fn apply_effect(&mut self, effect: AppEffect) -> Task<Message> {
        match effect {
            AppEffect::Route(AppRoute::Window(message)) => self.update_window_route(message),
            AppEffect::Route(AppRoute::Shell(message)) => self.update_shell_route(message),
            AppEffect::Route(AppRoute::Workbench(message)) => self.update_workbench_route(message),
            AppEffect::Route(AppRoute::ToggleDesignLab) => {
                self.shell.state.show_design_lab = !self.shell.state.show_design_lab;
                self.refresh_shell_layout();
                Task::none()
            }
            AppEffect::Route(AppRoute::OpenPreferences) => {
                self.close_command_palette();
                self.close_quick_open();
                self.dismiss_projects_overlay(false);
                self.dismiss_open_overlay();
                self.shell.state.foreground_view = Some(ForegroundView::Preferences);
                self.capture_focus_target(FocusTarget::Preferences);
                if self.preferences.category == PreferencesCategory::Connections {
                    return self.preferences.shell_config.open().task;
                }
                Task::none()
            }
            AppEffect::Route(AppRoute::ConnectSsh(host)) => {
                let scope = self.active_project().primary_pane_scope();
                let mut next = self.workbench.next_tab_id;
                let scrollback = self.config.scrollback;
                let result = self
                    .active_project_mut()
                    .general_at_mut(scope)
                    .ok_or_else(|| anyhow::anyhow!("Terminal pane unavailable"))
                    .and_then(|w| w.add_ssh(&mut next, host, scrollback));
                match result {
                    Ok(tab_id) => {
                        self.workbench.next_tab_id = next;
                        let target = TerminalTabScope {
                            workspace: scope,
                            tab_id,
                        };
                        self.transfer_terminal_focus(target);
                        self.resize_terminal_workspace(scope);
                        self.mark_persistence();
                        self.refresh_following_inspector_for_terminal(target)
                    }
                    Err(e) => {
                        self.notify(e.to_string(), NotificationKind::Error);
                        Task::none()
                    }
                }
            }
            AppEffect::Route(AppRoute::ClosePreferences) => {
                self.preferences.shell_config.close();
                self.shell.state.foreground_view = None;
                self.dismiss_focus_target(FocusTarget::Preferences);
                Task::none()
            }
            AppEffect::Route(AppRoute::WindowResized { id: _, size }) => {
                self.workbench.live_frame_size.set(size);
                self.refresh_shell_layout();
                if self.workbench_layout().project_rail != ProjectRailPresentation::Hidden
                    && self.shell.state.project_rail_reveal.reveal().is_open()
                {
                    self.dismiss_projects_overlay(false);
                }
                self.resize_visible_general_workspaces();
                Task::none()
            }
            AppEffect::Route(AppRoute::RefreshWorkbench | AppRoute::RefreshInspector)
            | AppEffect::RefreshLayout => {
                self.refresh_shell_layout();
                Task::none()
            }
            AppEffect::TransferFocus(address) => {
                self.transfer_focus(address);
                Task::none()
            }
            AppEffect::Notify(request) => {
                self.notify(
                    request.message,
                    if request.error {
                        NotificationKind::Error
                    } else {
                        NotificationKind::Info
                    },
                );
                Task::none()
            }
            AppEffect::PresentDialog(DialogRequest::Dismiss) => {
                self.dismiss_focus_target(FocusTarget::Dialog);
                Task::none()
            }
            AppEffect::PresentDialog(DialogRequest::Show(message)) => {
                self.notify(message, NotificationKind::Info);
                self.capture_focus_target(FocusTarget::Dialog);
                Task::none()
            }
            AppEffect::Persist(PersistRequest::Debounced) => {
                self.mark_persistence();
                Task::none()
            }
            AppEffect::Persist(PersistRequest::Immediate) => {
                self.persist_now();
                Task::none()
            }
            AppEffect::ApplySettings(patch) => self.apply_settings_patch(patch),
            AppEffect::CloseWindow(id) => window::close(id),
            AppEffect::Exit => iced::exit(),
        }
    }

    fn capture_focus_id(&self) -> Option<&'static str> {
        if self.confirmation_surface().is_some() {
            None
        } else if self.shell.state.command_palette_open {
            Some("command-palette-input")
        } else if self.routed_inspector().files.quick_open_visible {
            Some("quick-open-input")
        } else if self.shell.state.foreground_view.is_some() {
            None
        } else if self.inspector_utility_is_visible()
            && self.routed_inspector().mode == InspectorMode::Files
            && self.focus.address().target == FocusTarget::InspectorUtility
        {
            Some("file-filter-input")
        } else if self
            .routed_inspector()
            .files
            .active_shared_editor_view
            .is_some()
        {
            Some("file-editor")
        } else {
            None
        }
    }

    pub(in crate::app) fn apply_settings_patch(&mut self, patch: SettingsPatch) -> Task<Message> {
        match patch {
            SettingsPatch::Theme(theme) => match palette::set_theme(&theme, &self.paths.themes_dir)
            {
                Ok(()) => {
                    self.config.theme = theme.clone();
                    for project in &mut self.workbench.projects {
                        project.refresh_editor_theme();
                    }
                    self.save_config_with_feedback(format!("Theme changed to {theme}."));
                }
                Err(error) => self.notify(error, NotificationKind::Error),
            },
            SettingsPatch::PromptEditing(value) => {
                self.config.prompt_editing = value;
                self.save_config_silently();
            }
            SettingsPatch::ZshSuggestions(value) => {
                self.config.zsh_suggestions = value;
                self.save_config_silently();
                if value
                    && !Path::new("/opt/homebrew/share/zsh-autosuggestions/zsh-autosuggestions.zsh")
                        .is_file()
                {
                    self.notify(
                        "Install with brew install zsh-autosuggestions, then open a new Zsh tab",
                        NotificationKind::Info,
                    );
                }
            }
            SettingsPatch::ActivityNotifications(value) => {
                self.config.activity_notifications = value;
                self.save_config_silently();
                if value {
                    terminal_tools::desktop_notice(0);
                }
            }
            SettingsPatch::ConfirmPaste(value) => {
                self.config.confirm_paste = value;

                self.save_config_silently();
            }
            SettingsPatch::CrashRecovery(value) => {
                self.config.crash_recovery = value;
                if !value {
                    for project in &mut self.workbench.projects {
                        let _ = project.services.documents.checkpoint(None);
                    }
                }
                self.save_config_silently();
            }
            SettingsPatch::RestoreWorkspace(value) => {
                self.config.restore_workspace = value;
                self.save_config_with_feedback("Workspace restoration preference saved.");
            }
            SettingsPatch::WrapLongLines(value) => {
                self.config.wrap_long_lines = value;
                for project in &mut self.workbench.projects {
                    project.set_editor_wrap_enabled(value);
                }
                self.design_lab.editor.set_wrap_enabled(value);
                self.save_config_with_feedback(if value {
                    "Long lines will wrap in files and Git diffs."
                } else {
                    "Long lines will scroll horizontally in files and Git diffs."
                });
            }
            SettingsPatch::FontSize(value) => {
                let size = value.clamp(Metrics::FONT_SIZE_MIN, Metrics::FONT_SIZE_MAX);
                self.preferences.font_size_draft = format!("{size:.0}");
                self.config.font_size = size;
                self.workbench.font_size = size;
                let font_metrics = font::terminal_metrics();
                self.workbench.cell_width = size * font_metrics.advance_ratio;
                self.workbench.row_height = size * font_metrics.line_ratio;
                self.resize_visible_general_workspaces();
                self.save_config_with_feedback(format!("Terminal font size set to {size:.0} pt."));
            }
            SettingsPatch::FontFamily(family, loaded) => {
                font::activate(&loaded);
                self.config.font_family = family.clone();
                let metrics = font::terminal_metrics();
                self.workbench.cell_width = self.workbench.font_size * metrics.advance_ratio;
                self.workbench.row_height = self.workbench.font_size * metrics.line_ratio;
                for project in &mut self.workbench.projects {
                    project.refresh_editor_font();
                }
                self.design_lab.editor.refresh_font();
                self.resize_visible_general_workspaces();
                self.save_config_with_feedback(format!("Terminal font changed to {family}."));
            }
            SettingsPatch::Shell(value) => {
                self.config.shell = value;
                self.save_config_silently();
                self.focus.set(FocusTarget::Preferences);
            }
            SettingsPatch::ScrollbackLines(value) => {
                self.config.scrollback =
                    value.clamp(Metrics::SCROLLBACK_MIN, Metrics::SCROLLBACK_MAX);
                self.preferences.scrollback_draft = self.config.scrollback.to_string();
                self.save_config_with_feedback(format!(
                    "New terminals will retain {} lines.",
                    self.config.scrollback
                ));
            }
            SettingsPatch::Density(value) => {
                self.config.ui_density = value;
                metrics::set_density(value);
                self.save_config_silently();
            }
            SettingsPatch::DefaultDirectory(path) => {
                self.config.default_directory = path;
                if let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|p| p.terminal_workspace)
                {
                    project.set_terminal_directory(
                        persistence::default_project_directory(&self.config).0,
                    );
                }
                self.save_config_with_feedback("Default project directory updated.");
            }
            SettingsPatch::TerminalMouseBypass(modifier) => {
                self.config.terminal_mouse_bypass_modifier = modifier;
                let message = if modifier == TerminalMouseBypassModifier::Disabled {
                    "Application mouse bypass disabled.".to_owned()
                } else {
                    format!(
                        "{} will bypass terminal application mouse reporting.",
                        modifier.label()
                    )
                };
                self.save_config_with_feedback(message);
            }
            SettingsPatch::TerminalScrollDirection(direction) => {
                self.config.terminal_scroll_direction = direction;
                self.save_config_with_feedback(match direction {
                    TerminalScrollDirection::Natural => {
                        "Terminal scrolling now follows the platform direction."
                    }
                    TerminalScrollDirection::Inverted => "Terminal scrolling is inverted.",
                });
            }
            SettingsPatch::ToggleRestoreWorkspace => {
                self.config.restore_workspace = !self.config.restore_workspace;
                self.save_config_with_feedback("Workspace restoration preference saved.");
            }
            SettingsPatch::ToggleWrapLongLines => {
                let enabled = !self.config.wrap_long_lines;
                return self.apply_settings_patch(SettingsPatch::WrapLongLines(enabled));
            }
            SettingsPatch::NormalWindowWidth(width) => {
                self.config.window.normal_size.width = width;
                self.config.window = self.config.window.validated();
                self.save_config_with_feedback(format!(
                    "Normal window width set to {:.0} px for the next launch.",
                    self.config.window.normal_size.width
                ));
            }
            SettingsPatch::NormalWindowHeight(height) => {
                self.config.window.normal_size.height = height;
                self.config.window = self.config.window.validated();
                self.save_config_with_feedback(format!(
                    "Normal window height set to {:.0} px for the next launch.",
                    self.config.window.normal_size.height
                ));
            }
            SettingsPatch::CurrentProjectInspector(intent) => {
                self.active_project_mut().set_inspector_intent(intent);
                self.mark_persistence();
                self.refresh_shell_layout();
            }
            SettingsPatch::NewProjectInspectorDefault(open) => {
                self.config.new_project_inspector_open = open;
                self.save_config_with_feedback(if open {
                    "New projects will open with the Inspector visible."
                } else {
                    "New projects will open with the Inspector closed."
                });
            }
            SettingsPatch::CollapseEmptyPaneAfterTabMove(collapse) => {
                self.config.collapse_empty_pane_after_tab_move = collapse;
                self.save_config_with_feedback(if collapse {
                    "Moving a final tab will close its source pane."
                } else {
                    "Moving a final tab will keep its source pane."
                });
            }
            SettingsPatch::ProjectRailIntent(intent) => {
                self.config.project_rail_intent = intent;
                self.shell.state.project_rail_intent = intent;
                self.dismiss_projects_overlay(false);
                self.refresh_shell_layout();
                self.save_config_with_feedback(match intent {
                    ProjectRailIntent::Pinned => "Project rail pinned.",
                    ProjectRailIntent::Unpinned => "Project rail unpinned.",
                });
            }
            SettingsPatch::InspectorUtilityAutoHideDelay(delay_ms) => {
                self.config.inspector_utility_auto_hide_delay_ms =
                    Metrics::clamp_project_rail_auto_hide_delay_ms(delay_ms);
                self.preferences.inspector_utility_auto_hide_draft =
                    self.config.inspector_utility_auto_hide_delay_ms.to_string();
                self.save_config_with_feedback(format!(
                    "Inspector utility auto-hide set to {} ms.",
                    self.config.inspector_utility_auto_hide_delay_ms
                ));
            }
            SettingsPatch::InspectorUtilityAutoHideWidth(width) => {
                self.config.inspector_utility_auto_hide_width_px =
                    Metrics::clamp_inspector_utility_auto_hide_width_px(width);
                self.preferences.inspector_utility_auto_hide_width_draft =
                    format!("{:.0}", self.config.inspector_utility_auto_hide_width_px);
                self.refresh_shell_layout();
                self.save_config_with_feedback(format!(
                    "Inspector utility auto-hide width set to {:.0} px.",
                    self.config.inspector_utility_auto_hide_width_px
                ));
            }
            SettingsPatch::CommandPaletteVisibleRows(rows) => {
                self.config.command_palette_visible_rows =
                    Metrics::clamp_command_palette_visible_rows(rows);
                self.preferences.command_palette_visible_rows_draft =
                    self.config.command_palette_visible_rows.to_string();
                self.save_config_with_feedback(format!(
                    "Command palette will show {} entries before scrolling.",
                    self.config.command_palette_visible_rows
                ));
            }
            SettingsPatch::NumericPreferences(patch) => {
                let mut resize_terminals = false;
                let mut refresh_layout = false;
                if let Some(value) = patch.font_size {
                    let size = value.clamp(Metrics::FONT_SIZE_MIN, Metrics::FONT_SIZE_MAX);
                    self.preferences.font_size_draft = format!("{size:.0}");
                    self.config.font_size = size;
                    self.workbench.font_size = size;
                    let font_metrics = font::terminal_metrics();
                    self.workbench.cell_width = size * font_metrics.advance_ratio;
                    self.workbench.row_height = size * font_metrics.line_ratio;
                    resize_terminals = true;
                }
                if let Some(value) = patch.scrollback_lines {
                    self.config.scrollback =
                        value.clamp(Metrics::SCROLLBACK_MIN, Metrics::SCROLLBACK_MAX);
                    self.preferences.scrollback_draft = self.config.scrollback.to_string();
                }
                if let Some(value) = patch.project_rail_width {
                    self.config.project_rail_width_px = Metrics::clamp_project_rail_width_px(value);
                    self.preferences.project_rail_width_draft =
                        format!("{:.0}", self.config.project_rail_width_px);
                    refresh_layout = true;
                }
                if let Some(value) = patch.project_rail_auto_hide_delay {
                    self.config.project_rail_auto_hide_delay_ms =
                        Metrics::clamp_project_rail_auto_hide_delay_ms(value);
                    self.preferences.project_rail_auto_hide_draft =
                        self.config.project_rail_auto_hide_delay_ms.to_string();
                }
                if let Some(value) = patch.inspector_utility_auto_hide_delay {
                    self.config.inspector_utility_auto_hide_delay_ms =
                        Metrics::clamp_project_rail_auto_hide_delay_ms(value);
                    self.preferences.inspector_utility_auto_hide_draft =
                        self.config.inspector_utility_auto_hide_delay_ms.to_string();
                }
                if let Some(value) = patch.inspector_utility_auto_hide_width {
                    self.config.inspector_utility_auto_hide_width_px =
                        Metrics::clamp_inspector_utility_auto_hide_width_px(value);
                    self.preferences.inspector_utility_auto_hide_width_draft =
                        format!("{:.0}", self.config.inspector_utility_auto_hide_width_px);
                    refresh_layout = true;
                }
                if let Some(value) = patch.command_palette_visible_rows {
                    self.config.command_palette_visible_rows =
                        Metrics::clamp_command_palette_visible_rows(value);
                    self.preferences.command_palette_visible_rows_draft =
                        self.config.command_palette_visible_rows.to_string();
                }
                if refresh_layout {
                    self.refresh_shell_layout();
                }
                if resize_terminals {
                    self.resize_visible_general_workspaces();
                }
                self.save_config_silently();
            }
            SettingsPatch::Shortcut(command, binding) => {
                match self.workbench.command_registry.set_shortcut_override(
                    &mut self.config,
                    command,
                    binding,
                ) {
                    Ok(()) => {
                        self.preferences.recording_command = None;
                        self.preferences.pending_shortcut = None;
                        self.preferences.shortcut_error = None;
                        self.save_config_with_feedback("Keybinding updated.");
                    }
                    Err(error) => self.preferences.shortcut_error = Some(error),
                }
            }
            SettingsPatch::ResetShortcut(command) => {
                self.workbench
                    .command_registry
                    .reset_shortcut(&mut self.config, command);
                self.preferences.shortcut_error = None;
                self.save_config_with_feedback("Keybinding restored to its default.");
            }
            SettingsPatch::ResetAllShortcuts => {
                self.config.shortcut_overrides.clear();
                self.preferences.shortcut_error = None;
                self.save_config_with_feedback("All keybindings restored to their defaults.");
            }
            SettingsPatch::InstallTheme(theme) => {
                match persistence::save_theme_spec(&self.paths.themes_dir, &theme).and_then(|_| {
                    palette::set_theme(&theme.name, &self.paths.themes_dir)
                        .map_err(anyhow::Error::msg)
                }) {
                    Ok(()) => {
                        self.config.theme = theme.name.clone();
                        let (names, warnings) = palette::theme_names(&self.paths.themes_dir);
                        self.preferences.theme_names = names;
                        self.preferences.custom_theme_names =
                            palette::custom_theme_names(&self.paths.themes_dir);
                        self.preferences.pending_theme_import = None;
                        for project in &mut self.workbench.projects {
                            project.refresh_editor_theme();
                        }
                        self.save_config_with_feedback(format!(
                            "Imported and selected theme {}.",
                            theme.name
                        ));
                        if !warnings.is_empty() {
                            self.notify(warnings.join("  "), NotificationKind::Error);
                        }
                    }
                    Err(error) => self.preferences.shortcut_error = Some(error.to_string()),
                }
            }
            SettingsPatch::ExportThemeRequested => {
                if ultra_terminal_theme::is_ultra_theme(&self.config.theme) {
                    self.notify(
                        "Official Ultra themes cannot be exported separately.",
                        NotificationKind::Error,
                    );
                    return Task::none();
                }
                let theme = match palette::theme_spec(&self.config.theme, &self.paths.themes_dir) {
                    Ok(theme) => theme,
                    Err(error) => {
                        self.preferences.shortcut_error = Some(error);
                        return Task::none();
                    }
                };
                let filename = format!("{}.json", theme.name);
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .add_filter("Theme JSON", &["json"])
                            .set_file_name(&filename)
                            .save_file()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    Message::ThemeExportPathSelected,
                );
            }
            SettingsPatch::ExportTheme(path) => {
                match palette::theme_spec(&self.config.theme, &self.paths.themes_dir)
                    .map_err(anyhow::Error::msg)
                    .and_then(|theme| persistence::export_theme_spec(&path, &theme))
                {
                    Ok(()) => self.notify(
                        format!("Exported theme to {}.", path.display()),
                        NotificationKind::Info,
                    ),
                    Err(error) => self.preferences.shortcut_error = Some(error.to_string()),
                }
            }
        }
        Task::none()
    }

    fn update_window_route(&mut self, message: WindowMessage) -> Task<Message> {
        match message {
            WindowMessage::WindowDragRequested
            | WindowMessage::WindowDragFound(_)
            | WindowMessage::WindowOpened(_)
            | WindowMessage::WindowResized(_, _)
            | WindowMessage::WindowMoved(_, _)
            | WindowMessage::WindowScaleChanged(_, _)
            | WindowMessage::NormalWindowWidthChanged(_)
            | WindowMessage::NormalWindowHeightChanged(_) => {
                unreachable!("Window messages are routed through WindowController")
            }
            #[cfg(target_os = "macos")]
            WindowMessage::NativeWindowChromeApplied(_) => {
                unreachable!("Native chrome results are routed through WindowController")
            }
            #[cfg(target_os = "macos")]
            WindowMessage::NativeWindowChromeRefreshTick => {
                unreachable!("Native chrome refresh is routed through WindowController")
            }
            WindowMessage::WindowGeometryTick => {
                let now = Instant::now();
                if self.window.state.close_sample_timed_out(now) {
                    self.window.state.abandon_pending();
                    return self.finish_window_close_with_last_valid_state();
                }
                if self.window.state.debounced_sample_due(now) {
                    return self
                        .begin_window_geometry_sample(GeometrySamplePurpose::Debounced, now);
                }
            }
            WindowMessage::WindowGeometrySizeSampled(generation, size) => {
                return self
                    .accept_window_geometry_part(generation, GeometrySamplePart::Size(size));
            }
            WindowMessage::WindowGeometryPositionSampled(generation, position) => {
                return self.accept_window_geometry_part(
                    generation,
                    GeometrySamplePart::Position(position),
                );
            }
            WindowMessage::WindowGeometryMaximizedSampled(generation, maximized) => {
                return self.accept_window_geometry_part(
                    generation,
                    GeometrySamplePart::Maximized(maximized),
                );
            }
            WindowMessage::WindowGeometryModeSampled(generation, mode) => {
                return self
                    .accept_window_geometry_part(generation, GeometrySamplePart::Mode(mode));
            }
            WindowMessage::WindowFocused => {
                self.window.focused = true;
                self.wake_cursor_blink();
                if let Some(scope) = self.focused_pty_scope() {
                    self.send_pty(scope, TerminalInput::Focus(true));
                }
                let mut tasks = Vec::with_capacity(2);
                if self.routed_inspector().mode == InspectorMode::AgentSessions {
                    tasks
                        .push(self.refresh_agent_sessions(self.active_project().inspector_scope()));
                }
                if self.routed_inspector().mode == InspectorMode::Git
                    && self.active_project().git_root().is_some()
                {
                    tasks.push(self.refresh_git_if_idle(self.active_project().id));
                }
                return Task::batch(tasks);
            }
            WindowMessage::WindowUnfocused => {
                self.cancel_general_pane_resize();
                self.cancel_general_tab_drag();
                if let Some(scope) = self.focused_pty_scope() {
                    self.send_pty(scope, TerminalInput::Focus(false));
                }
                self.window.focused = false;
                // Blinking stops while the window is in the background (each
                // blink tick rebuilds the whole UI); rest the cursor visible.
                self.workbench.cursor_visible = true;
                self.rest_editor_caret();
                self.workbench.keyboard_modifiers = keyboard::Modifiers::default();
                self.workbench.forwarded_terminal_key_presses.clear();
                self.cancel_terminal_pointer_captures();
                if self.shell.state.inspector_split_dragging {
                    self.shell.state.inspector_split_dragging = false;
                    self.shell.state.inspector_split_hovered = false;
                    self.mark_persistence();
                }
                if self.shell.state.project_rail_reveal.reveal().is_open() {
                    self.dismiss_projects_overlay(false);
                }
                self.shell.state.project_rail_reveal.reset();
                if self.inspector_utility_reveal_state().reveal()
                    == InspectorUtilityReveal::HoverPreview
                {
                    self.dismiss_inspector_utility(false);
                } else if self.inspector_utility_reveal_state().reveal()
                    == InspectorUtilityReveal::Closed
                {
                    self.inspector_utility_reveal_state_mut().close();
                }
            }
            WindowMessage::WindowCloseRequested(id) => {
                self.advance_tour(tour::Action::Skip);
                if self.has_dirty_files()
                    || self.running_agent_count() > 0
                    || self.running_shell_count() > 0
                {
                    self.window.pending_close = Some(id);
                    self.close_quick_open();
                    self.close_command_palette();
                    self.close_project_picker();
                    self.capture_focus_target(FocusTarget::Dialog);
                } else {
                    return self.begin_window_close(id);
                }
            }
            WindowMessage::WindowCloseSave => {
                if self.save_all_files() {
                    if let Some(id) = self.window.pending_close.take() {
                        self.dismiss_focus_target(FocusTarget::Dialog);
                        return self.begin_window_close(id);
                    }
                }
            }
            WindowMessage::WindowCloseDiscard => {
                if let Some(id) = self.window.pending_close.take() {
                    self.dismiss_focus_target(FocusTarget::Dialog);
                    return self.begin_window_close(id);
                }
            }
            WindowMessage::WindowCloseCancelled => {
                self.window.pending_close = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
        }
        Task::none()
    }

    fn update_shell_route(&mut self, message: ShellMessage) -> Task<Message> {
        if (self.workbench.preview_grid.is_some() || self.multi_terminal_workspace_candidate())
            && matches!(
                &message,
                ShellMessage::InspectorToggled | ShellMessage::InspectorUtilityToggled
            )
        {
            return Task::none();
        }
        match message {
            ShellMessage::ProjectMenuToggled(id) => {
                let should_open = self.shell.state.open_overlay != Some(OverlayState::Project(id));
                self.dismiss_open_overlay();
                if should_open {
                    self.shell.state.open_overlay = Some(OverlayState::Project(id));
                    self.shell.state.project_menu_focus = 0;
                    self.capture_focus_target(FocusTarget::ProjectMenu);
                }
            }
            ShellMessage::OpenOverlayDismissed => {
                self.dismiss_open_overlay();
            }
            ShellMessage::ProjectRailToggled => {
                let was_pinned = self.shell.state.project_rail_intent.is_pinned();
                let next_intent = self
                    .shell
                    .project_rail_intent
                    .toggled(self.project_rail_can_pin());
                if next_intent == self.shell.state.project_rail_intent {
                    return Task::none();
                }
                if was_pinned {
                    self.shell
                        .state
                        .project_rail_reveal
                        .suppress_until_trigger_exit();
                } else {
                    self.shell.state.project_rail_reveal.close();
                }
                self.dismiss_projects_overlay(false);
                self.shell.state.project_rail_intent = next_intent;
                self.config.project_rail_intent = next_intent;
                let _ = persistence::save_config(&self.paths, &self.config);
                if self.shell.state.foreground_view == Some(ForegroundView::Preferences) {
                    self.focus.set(FocusTarget::Preferences);
                }
                self.refresh_shell_layout();
                self.resize_visible_general_workspaces();
                self.mark_persistence();
            }
            ShellMessage::ProjectRailTriggerEntered => {
                let base_hidden =
                    self.workbench_layout().project_rail == ProjectRailPresentation::Hidden;
                self.shell
                    .state
                    .project_rail_reveal
                    .trigger_entered(Instant::now(), base_hidden);
            }
            ShellMessage::ProjectRailTriggerExited => {
                self.shell.state.project_rail_reveal.trigger_exited(
                    Instant::now(),
                    Duration::from_millis(self.config.project_rail_auto_hide_delay_ms),
                );
            }
            ShellMessage::ProjectRailEntered => {
                self.shell.state.project_rail_reveal.rail_entered();
            }
            ShellMessage::ProjectRailExited => {
                self.shell.state.project_rail_reveal.rail_exited(
                    Instant::now(),
                    Duration::from_millis(self.config.project_rail_auto_hide_delay_ms),
                );
            }
            ShellMessage::ProjectRailRevealTick => {
                let base_hidden =
                    self.workbench_layout().project_rail == ProjectRailPresentation::Hidden;
                match self
                    .shell
                    .project_rail_reveal
                    .tick(Instant::now(), base_hidden)
                {
                    Some(HoverRevealTransition::OpenPreview) => {
                        self.shell.state.motion.project_drawer.set_visible(true)
                    }
                    Some(HoverRevealTransition::DismissPreview) => {
                        self.shell.state.motion.project_drawer.set_visible(false)
                    }
                    None => {}
                }
            }
            ShellMessage::InspectorToggled => {
                let intent = self.active_project().inspector_placement().intent;
                if intent == InspectorIntent::Open {
                    let utility_intent = self.routed_inspector().utility_intent.inspector_closed();
                    self.routed_inspector_mut().utility_intent = utility_intent;
                    self.dismiss_inspector_utility(false);
                }
                self.active_project_mut()
                    .set_inspector_intent(match intent {
                        InspectorIntent::Closed => InspectorIntent::Open,
                        InspectorIntent::Open => InspectorIntent::Closed,
                    });
                self.shell.state.inspector_split_hovered = false;
                self.shell.state.inspector_split_dragging = false;
                self.refresh_shell_layout();
                match self.active_project().inspector_placement().intent {
                    InspectorIntent::Closed => {
                        self.focus.clear_transient();
                        self.focus_visible_general_tab();
                    }
                    InspectorIntent::Open => {
                        self.focus_inspector_content(self.active_project().inspector_scope());
                    }
                }
                self.resize_visible_general_workspaces();
                self.mark_persistence();
                if self.active_project().inspector_placement().intent == InspectorIntent::Open
                    && self.routed_inspector().mode == InspectorMode::Git
                {
                    return self.refresh_git(self.active_project().id);
                }
            }
            ShellMessage::InspectorUtilityToggled => {
                self.toggle_inspector_utility();
            }
            ShellMessage::InspectorUtilityTriggerEntered => {
                let hidden = self.inspector_utility_hover_eligible();
                self.inspector_utility_reveal_state_mut()
                    .trigger_entered(Instant::now(), hidden);
            }
            ShellMessage::InspectorUtilityTriggerExited => {
                let delay = Duration::from_millis(self.config.inspector_utility_auto_hide_delay_ms);
                self.inspector_utility_reveal_state_mut()
                    .trigger_exited(Instant::now(), delay);
            }
            ShellMessage::InspectorUtilityEntered => {
                self.inspector_utility_reveal_state_mut().utility_entered();
            }
            ShellMessage::InspectorUtilityExited => {
                let delay = Duration::from_millis(self.config.inspector_utility_auto_hide_delay_ms);
                self.inspector_utility_reveal_state_mut()
                    .utility_exited(Instant::now(), delay);
            }
            ShellMessage::InspectorUtilityContextEntered => {
                self.inspector_utility_reveal_state_mut().context_entered();
            }
            ShellMessage::InspectorUtilityContextExited => {
                let delay = Duration::from_millis(self.config.inspector_utility_auto_hide_delay_ms);
                self.inspector_utility_reveal_state_mut()
                    .context_exited(Instant::now(), delay);
            }
            ShellMessage::InspectorUtilityRevealTick => {
                let context_focused = self
                    .inspector_utility_reveal_state()
                    .reveal()
                    .is_hover_preview()
                    && self.focus.address().target == FocusTarget::InspectorUtility;
                let delay = Duration::from_millis(self.config.inspector_utility_auto_hide_delay_ms);
                self.inspector_utility_reveal_state_mut()
                    .context_focus_changed(context_focused, Instant::now(), delay);
                let hidden = self.inspector_utility_hover_eligible();
                match self
                    .inspector_utility_reveal_state_mut()
                    .tick(Instant::now(), hidden)
                {
                    Some(HoverRevealTransition::OpenPreview) => {
                        self.shell.state.motion.utility_drawer.set_visible(true)
                    }
                    Some(HoverRevealTransition::DismissPreview) => {
                        self.shell.state.motion.utility_drawer.set_visible(false)
                    }
                    None => {}
                }
            }
            ShellMessage::InspectorSplitStarted => {
                if self.workbench_layout().inspector == PanelPresentation::Docked {
                    self.shell.state.inspector_split_dragging = true;
                    self.dismiss_open_overlay();
                }
            }
            ShellMessage::InspectorSplitEntered => {
                self.shell.state.inspector_split_hovered = true;
            }
            ShellMessage::InspectorSplitExited => {
                self.shell.state.inspector_split_hovered = false;
            }
            ShellMessage::InspectorSplitDragged(position) => {
                if self.shell.state.inspector_split_dragging
                    && self.workbench_layout().inspector == PanelPresentation::Docked
                {
                    let layout = self.workbench_layout();
                    let workbench_width =
                        (self.window.last_reported_size.width - layout.project_rail_width).max(1.0);
                    let fraction = ((self.window.last_reported_size.width - position.x)
                        / workbench_width)
                        .clamp(
                            Metrics::INSPECTOR_FRACTION_MIN,
                            Metrics::INSPECTOR_FRACTION_MAX,
                        );
                    self.active_project_mut()
                        .set_preferred_inspector_fraction(fraction);
                    self.refresh_shell_layout();
                    self.resize_visible_general_workspaces();
                }
            }
            ShellMessage::InspectorSplitEnded => {
                if self.shell.state.inspector_split_dragging {
                    self.shell.state.inspector_split_dragging = false;
                    self.mark_persistence();
                }
            }
            ShellMessage::NotificationDismissed(id) => {
                self.shell
                    .state
                    .notifications
                    .retain(|notification| notification.id != id);
            }
            ShellMessage::UpdateModeSelected(mode) => crate::updates::set_mode(mode),
            ShellMessage::Tour(action) => self.advance_tour(action),
            ShellMessage::NotificationTick => {
                let now = Instant::now();
                self.shell
                    .state
                    .notifications
                    .retain(|notification| notification.expires_at > now);
            }
            ShellMessage::MotionFrame(frame_time) => {
                self.shell.state.motion.tick(frame_time);
            }
            ShellMessage::QuickOpenToggled => {
                self.dismiss_open_overlay();
                self.close_project_picker();
                if self.shell.state.command_palette_open {
                    self.shell.state.command_palette_open = false;
                    self.shell.state.command_palette_query.clear();
                    self.dismiss_focus_target(FocusTarget::CommandPalette);
                }
                let quick_open_visible = {
                    let files = &mut self.routed_inspector_mut().files;
                    files.quick_open_visible = !files.quick_open_visible;
                    files.quick_open_query.clear();
                    files.reset_quick_open_selection();
                    files.quick_open_visible
                };
                if quick_open_visible {
                    let scope = self.active_project().inspector_scope();
                    self.capture_inspector_focus_target(FocusTarget::QuickOpen, scope);
                } else {
                    self.dismiss_focus_target(FocusTarget::QuickOpen);
                }
                if quick_open_visible {
                    return Task::batch([
                        self.refresh_quick_open_results(),
                        iced::widget::operation::focus("quick-open-input"),
                    ]);
                }
            }
            ShellMessage::QuickOpenChanged(query) => {
                let files = &mut self.routed_inspector_mut().files;
                files.quick_open_query = query;
                files.reset_quick_open_selection();
                self.focus.set(FocusTarget::QuickOpen);
                return self.refresh_quick_open_results();
            }
            ShellMessage::QuickOpenSubmitted => {
                let selected = self.routed_inspector().files.quick_open_selected;
                let path = self
                    .routed_inspector()
                    .files
                    .quick_open_results
                    .get(selected)
                    .map(|entry| entry.path.clone());
                if let Some(path) = path {
                    let destination = self.dismiss_focus_target(FocusTarget::QuickOpen);
                    {
                        let files = &mut self.routed_inspector_mut().files;
                        files.quick_open_visible = false;
                        files.quick_open_query.clear();
                        files.quick_open_results.clear();
                        files.reset_quick_open_selection();
                    }
                    return self.open_file_from_quick_open(path, destination);
                }
            }
            ShellMessage::QuickOpenSelected(path) => {
                {
                    let files = &mut self.routed_inspector_mut().files;
                    files.quick_open_visible = false;
                    files.quick_open_query.clear();
                    files.quick_open_results.clear();
                    files.reset_quick_open_selection();
                }
                let destination = self.dismiss_focus_target(FocusTarget::QuickOpen);
                self.dismiss_inspector_utility(false);
                return self.open_file_from_quick_open(path, destination);
            }
            ShellMessage::QuickOpenClosed => {
                let files = &mut self.routed_inspector_mut().files;
                files.quick_open_visible = false;
                files.quick_open_query.clear();
                files.quick_open_results.clear();
                files.reset_quick_open_selection();
                self.dismiss_focus_target(FocusTarget::QuickOpen);
            }
            ShellMessage::CommandPaletteToggled => {
                if self.shell.state.command_palette_open {
                    self.close_command_palette();
                } else if self.routed_inspector().git.pending_confirmation.is_none() {
                    self.close_quick_open();
                    self.close_project_picker();
                    self.dismiss_open_overlay();
                    self.shell.state.command_palette_query.clear();
                    self.shell.state.command_palette_open = true;
                    self.select_first_enabled_palette_command();
                    self.capture_focus_target(FocusTarget::CommandPalette);
                    return iced::widget::operation::focus("command-palette-input");
                }
            }
            ShellMessage::CommandPaletteChanged(query) => {
                self.shell.state.command_palette_query = query;
                self.select_first_enabled_palette_command();
                self.focus.set(FocusTarget::CommandPalette);
            }
            ShellMessage::CommandPaletteSubmitted => {
                if let Some(command) = self.selected_palette_command() {
                    return self.perform_command_request(command.request);
                }
            }
            ShellMessage::CommandPaletteActionSelected(request) => {
                return self.perform_command_request(request);
            }
            ShellMessage::CommandPaletteSelectionBoundary(end) => {
                let commands = self.filtered_palette_commands();
                self.shell.state.command_palette_selected = if end {
                    commands
                        .iter()
                        .rposition(|command| command.availability.is_enabled())
                        .unwrap_or(0)
                } else {
                    commands
                        .iter()
                        .position(|command| command.availability.is_enabled())
                        .unwrap_or(0)
                };
                return self.scroll_command_palette_selection();
            }
            ShellMessage::ProjectPickerChanged(query) => {
                self.shell.state.project_picker.query = query;
                self.shell.state.project_picker.selected = 0;
                self.focus.set(FocusTarget::ProjectPicker);
            }
            ShellMessage::ProjectPickerSubmitted => {
                let selected = self.shell.state.project_picker.selected;
                let path = self
                    .shell
                    .state
                    .project_picker
                    .filtered()
                    .get(selected)
                    .map(|entry| entry.path.clone());
                if let Some(path) = path {
                    return self.open_project_from_picker(path);
                }
            }
            ShellMessage::ProjectPickerSelected(path) => {
                return self.open_project_from_picker(path);
            }
            ShellMessage::ProjectPickerClosed => {
                self.close_project_picker();
            }
            ShellMessage::ProjectPickerSelectionBoundary(end) => {
                let len = self.shell.state.project_picker.filtered().len();
                self.shell.state.project_picker.selected =
                    if end { len.saturating_sub(1) } else { 0 };
                return self.scroll_project_picker_selection();
            }
            ShellMessage::ProjectPickerScanned(generation, root, result) => {
                self.shell
                    .state
                    .project_picker
                    .accept(generation, &root, result);
            }
        }
        Task::none()
    }

    fn update_workbench_route(&mut self, message: WorkbenchMessage) -> Task<Message> {
        if (self.workbench.preview_grid.is_some() || self.multi_terminal_workspace_candidate())
            && matches!(&message, WorkbenchMessage::InspectorSelected(_))
        {
            return Task::none();
        }
        match message {
            WorkbenchMessage::TerminalFind(action) => return self.update_terminal_find(action),
            WorkbenchMessage::PreviewAddressFocused(id) => {
                self.transfer_preview_location_focus(id);
            }
            WorkbenchMessage::PreviewAddressBlurred(id) => {
                let address = self.focus.address();
                if address.target == FocusTarget::PreviewLocation
                    && address.preview_view_id == Some(id)
                {
                    self.transfer_focus(crate::ui::focus::FocusAddress {
                        target: FocusTarget::Preview,
                        ..address
                    });
                }
            }
            WorkbenchMessage::PreviewAddressCursorChanged(id, cursor) => {
                if let Some(preview) = self.active_project_mut().services.previews.get_mut(id) {
                    preview.address_cursor = cursor;
                }
            }
            WorkbenchMessage::PreviewAddressPasteLoaded(id, contents) => {
                if self.focus.address().target == FocusTarget::PreviewLocation
                    && self.focus.address().preview_view_id == Some(id)
                    && let Some(contents) = contents
                    && let Some(caret) = self.replace_preview_address_selection(id, &contents)
                {
                    return iced::widget::operation::move_cursor_to(
                        format!("preview-location-{}", id.0),
                        caret,
                    );
                }
            }
            WorkbenchMessage::PreviewAddressChanged(id, address) => {
                if let Some(preview) = self.active_project_mut().services.previews.get_mut(id) {
                    preview.edit_address(address);
                }
            }
            WorkbenchMessage::PreviewAddressSubmitted(id) => {
                return self.submit_preview_address(id);
            }
            WorkbenchMessage::PreviewNativeEvent(event) => {
                return self.handle_preview_native_event(event);
            }
            WorkbenchMessage::PreviewLoadTimedOut(id, generation) => {
                if let Some(preview) = self.active_project_mut().services.previews.get_mut(id)
                    && preview.generation == generation
                    && matches!(
                        preview.load_state,
                        crate::preview::PreviewLoadState::Loading
                    )
                {
                    preview.fail_navigation(
                        generation,
                        "The Preview did not finish loading. Check the address or try again."
                            .to_owned(),
                    );
                }
            }
            WorkbenchMessage::PreviewNativeCommandApplied(result) => {
                if let Err(error) = result {
                    self.notify(error, NotificationKind::Error);
                }
            }
            WorkbenchMessage::PreviewWebsiteDataClearConfirmed => {
                if self.workbench.pending_website_data_clear {
                    self.workbench.pending_website_data_clear = false;
                    self.dismiss_focus_target(FocusTarget::Dialog);
                    return self.apply_preview_native_command(
                        crate::preview::PreviewNativeCommand::ClearWebsiteData,
                    );
                }
            }
            WorkbenchMessage::PreviewWebsiteDataClearCancelled => {
                self.workbench.pending_website_data_clear = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::NativeMenuCommandRequested(id) => {
                #[cfg(target_os = "macos")]
                if let Some(action) = crate::macos_window::accessibility_action(&id) {
                    use crate::accessibility::Action;
                    if self.shell.tour.is_some() {
                        if let Action::Tour(action) = action {
                            self.advance_tour(action);
                        }
                        return Task::none();
                    }
                    if let Some(surface) = self.confirmation_surface() {
                        let message = match (surface, action) {
                            (ConfirmationSurface::Paste, Action::Paste(accept)) => {
                                Message::PasteDecision(accept)
                            }
                            (ConfirmationSurface::Recovery, Action::Recovery(show)) => {
                                Message::RecoveryDecision(show)
                            }
                            (
                                ConfirmationSurface::EditorClose,
                                Action::CloseEditor(view, decision),
                            ) if self.routed_inspector().files.pending_shared_editor_close
                                == Some(view) =>
                            {
                                Message::EditorCloseResolved(decision)
                            }
                            _ => return Task::none(),
                        };
                        return self.update(message);
                    }
                    if self.focus.address().target == FocusTarget::Preferences {
                        return Task::none();
                    }
                    let message = match action {
                        Action::Tour(_)
                        | Action::Paste(_)
                        | Action::Recovery(_)
                        | Action::CloseEditor(..) => {
                            return Task::none();
                        }
                        Action::Project(id) => Message::ProjectSelected(id),
                        Action::Tab(scope, id) => Message::PaneWorkspaceScoped(
                            scope,
                            Box::new(PaneWorkspaceMessage::SelectWorkspaceTab(id)),
                        ),
                        Action::AddTab(scope) => Message::PaneWorkspaceScoped(
                            scope,
                            Box::new(PaneWorkspaceMessage::AddTab),
                        ),
                        Action::Preview(scope, id) => Message::InspectorWorkspaceScoped(
                            scope,
                            Box::new(InspectorWorkspaceMessage::SelectPreview(id)),
                        ),
                        Action::Markdown(scope, preview) => self.command_message_for_editor(
                            if preview {
                                "files.markdown.preview"
                            } else {
                                "files.markdown.editor"
                            },
                            scope,
                        ),
                        Action::Editor(scope) => {
                            Message::EditorViewScoped(scope, Box::new(EditorViewMessage::Select))
                        }
                        Action::Entry(scope, path, dir) => {
                            if self.active_project().inspector_scope() != scope {
                                return Task::none();
                            }
                            if dir {
                                Message::DirectoryToggled(path)
                            } else {
                                Message::FileOpened(path)
                            }
                        }
                        Action::Command(command) => self.command_message(command),
                    };
                    return self.update(message);
                }
                let command = self
                    .workbench
                    .command_registry
                    .descriptors()
                    .iter()
                    .find(|descriptor| descriptor.id.0 == id)
                    .map(|descriptor| descriptor.id);
                let Some(id) = command else {
                    self.notify("Unknown native menu command", NotificationKind::Error);
                    return Task::none();
                };
                return self.perform_command_request(CommandRequest {
                    id,
                    target: self.current_command_target(),
                });
            }
            WorkbenchMessage::NativeContextMenuRequested(context) => {
                let file_context = matches!(&context, NativeContextMenuTarget::FileTree { .. });
                let valid = match context {
                    NativeContextMenuTarget::Editor(scope) => {
                        if self.active_project().editor_view_at(scope).is_some() {
                            self.transfer_editor_focus(scope);
                            true
                        } else {
                            false
                        }
                    }
                    NativeContextMenuTarget::PreviewLocation(id) => {
                        self.transfer_preview_location_focus(id)
                    }
                    NativeContextMenuTarget::FileTree { scope, path } => {
                        let live = self.active_project().inspector_at(scope).is_some()
                            && self
                                .active_project()
                                .file_index()
                                .visible()
                                .any(|entry| entry.path == path);
                        if !live {
                            false
                        } else {
                            self.active_project_mut()
                                .inspector_at_mut(scope)
                                .expect("validated Inspector scope must remain live")
                                .files
                                .selected_path = Some(path);
                            self.transfer_inspector_focus(FocusTarget::InspectorUtility, scope);
                            self.mark_persistence();
                            true
                        }
                    }
                };
                if !valid {
                    return Task::none();
                }
                let projection = self.native_menu_projection();
                let file_commands = [
                    "files.open-selected",
                    "files.open-in-preview",
                    "files.create-file",
                    "files.create-folder",
                    "files.rename-selected",
                    "files.delete-selected",
                ];
                let owned_items;
                let items = if file_context {
                    owned_items = file_commands
                        .iter()
                        .filter_map(|command_id| {
                            projection
                                .menus
                                .iter()
                                .flat_map(|group| group.items.iter())
                                .find(|item| item.command_id == *command_id)
                                .cloned()
                        })
                        .enumerate()
                        .map(|(order, mut item)| {
                            let (label, section) = match item.command_id.as_str() {
                                "files.open-selected" => ("Open".to_owned(), 0),
                                "files.open-in-preview" => ("Open in Preview".to_owned(), 0),
                                "files.create-file" => ("New File Here".to_owned(), 1),
                                "files.create-folder" => ("New Folder Here".to_owned(), 1),
                                "files.rename-selected" => ("Rename".to_owned(), 2),
                                "files.delete-selected" => ("Delete".to_owned(), 2),
                                _ => (item.label.clone(), item.section),
                            };
                            item.label = label;
                            item.submenu = None;
                            item.section = section;
                            item.order = order as u16;
                            item
                        })
                        .collect::<Vec<_>>();
                    owned_items.as_slice()
                } else {
                    projection
                        .menus
                        .iter()
                        .find(|group| group.menu == NativeMenu::Edit)
                        .map(|group| group.items.as_slice())
                        .unwrap_or_default()
                };
                #[cfg(target_os = "macos")]
                if let Err(error) = crate::macos_window::show_native_context_menu(
                    if file_context { "File" } else { "Edit" },
                    items,
                ) {
                    self.notify(error, NotificationKind::Error);
                }
                return Task::none();
            }
            WorkbenchMessage::CommandRequested(request) => {
                return self.perform_command_request(request);
            }
            WorkbenchMessage::PaneWorkspaceScoped(scope, message) => {
                return self.update_pane_workspace(scope, *message);
            }
            WorkbenchMessage::InspectorWorkspaceScoped(scope, message) => {
                return self.update_inspector_workspace(scope, *message);
            }
            WorkbenchMessage::EditorViewScoped(scope, message) => {
                return self.update_editor_view(scope, *message);
            }
            WorkbenchMessage::TerminalRuntimeEvent(runtime, event) => {
                let Some(scope) = self
                    .workbench
                    .projects
                    .iter()
                    .find_map(|project| project.terminal_scope_for_runtime(runtime))
                else {
                    return Task::none();
                };
                return self.apply_scoped_terminal_event(scope, event);
            }
            WorkbenchMessage::AgentRuntimeEvent(runtime, event) => {
                let Some(scope) = self
                    .workbench
                    .projects
                    .iter()
                    .find(|project| project.id == runtime.project_id)
                    .and_then(|project| project.agent_scope_for_runtime(runtime))
                else {
                    return Task::none();
                };
                return self.apply_scoped_agent_event(scope, event);
            }
            WorkbenchMessage::WorkspacePaneActivated(scope) => {
                // A canvas press may activate its pane in the same event
                // cycle. Pane activation must preserve the pointer capture
                // that press just established so drag motion and Shift-local
                // selection continue to receive movement. It must also
                // preserve exact child focus established by that press. The
                // editor intentionally lets its click bubble for pane
                // activation; replacing its focus with generic Pane focus
                // immediately removes the caret and keyboard ownership.
                let active_project_id = self.active_project().id;
                let child_focus = self.focus.address();
                let preserve_child_focus =
                    pane_activation_preserves_child_focus(child_focus, scope);
                let mut accepted_scope = false;
                let focus_target = if let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|project| project.id == scope.project_id)
                    && project.accepts_scope(active_project_id, scope)
                {
                    accepted_scope = true;
                    project.workbench.active_pane = scope.pane_id;
                    project.general_at(scope.into()).and_then(|workspace| {
                        workspace
                            .active_workspace_tab()
                            .map(|entry| PaneFocusTarget::from_tab(scope.into(), entry))
                    })
                } else {
                    None
                };
                if accepted_scope && preserve_child_focus {
                    if child_focus.target == FocusTarget::Terminal
                        && let Some(tab_id) = child_focus.terminal_tab_id
                    {
                        return self.refresh_following_inspector_for_terminal(TerminalTabScope {
                            workspace: scope.into(),
                            tab_id,
                        });
                    }
                    return Task::none();
                }
                match focus_target {
                    Some(PaneFocusTarget::Terminal(terminal_scope)) => {
                        self.transfer_terminal_focus(terminal_scope);
                        return self.refresh_following_inspector_for_terminal(terminal_scope);
                    }
                    Some(PaneFocusTarget::Editor(editor_scope)) => {
                        self.transfer_editor_focus(editor_scope)
                    }
                    Some(PaneFocusTarget::Agent(agent_scope)) => {
                        self.transfer_agent_focus(agent_scope)
                    }
                    Some(PaneFocusTarget::Preview(preview_scope, view_id)) => {
                        self.transfer_preview_focus(preview_scope, view_id)
                    }
                    None => self.transfer_pane_focus(scope),
                }
            }
            WorkbenchMessage::WorkspacePreviewPaneActivated(pane_id) => {
                if self
                    .workbench
                    .preview_grid
                    .as_ref()
                    .is_some_and(|grid| grid.contains(pane_id))
                {
                    self.workbench.preview_active = Some(pane_id);
                }
            }
            WorkbenchMessage::PaneCommandRequested(scope, command) => match command {
                PaneCommandRoute::SplitRight => {
                    return self.split_general_pane_from(scope, SplitAxis::Vertical);
                }
                PaneCommandRoute::SplitDown => {
                    return self.split_general_pane_from(scope, SplitAxis::Horizontal);
                }
                PaneCommandRoute::ClosePane => {
                    return self.request_general_pane_close(scope);
                }
            },
            WorkbenchMessage::PaneCloseMoveTabs => {
                return self.move_tabs_and_close_pending_pane();
            }
            WorkbenchMessage::PaneCloseContents | WorkbenchMessage::PaneCloseDiscardContents => {
                return self.close_pending_pane_contents(false);
            }
            WorkbenchMessage::PaneCloseSaveContents => {
                return self.close_pending_pane_contents(true);
            }
            WorkbenchMessage::PaneCloseCancelled => {
                self.workbench.pending_pane_close = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::PaneTabPressed(scope, tab_id) => {
                self.begin_general_tab_drag(scope, tab_id);
            }
            WorkbenchMessage::PaneTabPointerMoved(scope, tab_id, position) => {
                self.record_general_tab_pointer(scope, tab_id, position);
            }
            WorkbenchMessage::PaneTabViewportChanged(scope, offset) => {
                self.workbench
                    .pane_tab_viewport_offsets
                    .insert(scope, offset.max(0.0));
            }
            WorkbenchMessage::InspectorEditorTabPressed(scope, view_id) => {
                self.begin_inspector_editor_tab_drag(scope, view_id);
                return self.update_editor_view(
                    EditorViewScope {
                        project_id: scope.project_id,
                        pane_id: scope.pane_id,
                        view_id,
                    },
                    EditorViewMessage::Select,
                );
            }
            WorkbenchMessage::InspectorEditorTabPointerMoved(scope, view_id, position) => {
                self.record_inspector_editor_tab_pointer(scope, view_id, position);
            }
            WorkbenchMessage::InspectorPreviewTabPressed(scope, view_id) => {
                self.begin_inspector_preview_tab_drag(scope, view_id);
                return self.update_inspector_workspace(
                    scope,
                    InspectorWorkspaceMessage::SelectPreview(view_id),
                );
            }
            WorkbenchMessage::InspectorPreviewTabPointerMoved(scope, view_id, position) => {
                self.record_inspector_preview_tab_pointer(scope, view_id, position);
            }
            WorkbenchMessage::InspectorEditorTabViewportChanged(scope, offset) => {
                self.workbench
                    .inspector_tab_viewport_offsets
                    .insert(scope, offset.max(0.0));
            }
            WorkbenchMessage::PaneTabDragMoved(position) => {
                return self.drag_general_tab(position);
            }
            WorkbenchMessage::PaneTabDragReleased => {
                return self.finish_general_tab_drag();
            }
            WorkbenchMessage::PaneTabDragCancelled => {
                self.cancel_general_tab_drag();
            }
            WorkbenchMessage::PaneSplitResizeEntered(project_id, address) => {
                if project_id == self.active_project().id {
                    self.workbench.pane_split_hovered = Some((project_id, address));
                }
            }
            WorkbenchMessage::PaneSplitResizeExited(project_id, address) => {
                if self
                    .workbench
                    .pane_split_hovered
                    .as_ref()
                    .is_some_and(|candidate| *candidate == (project_id, address))
                {
                    self.workbench.pane_split_hovered = None;
                }
            }
            WorkbenchMessage::PaneSplitResizeStarted(project_id, address, axis, bounds) => {
                self.start_general_pane_resize(project_id, address, axis, bounds);
            }
            WorkbenchMessage::PaneSplitResizeDragged(position) => {
                self.drag_general_pane_resize(position);
            }
            WorkbenchMessage::PaneSplitResizeEnded => {
                self.finish_general_pane_resize();
            }
            WorkbenchMessage::PaneSplitResizeCancelled => {
                self.cancel_general_pane_resize();
            }
            WorkbenchMessage::ReviewSplitRight => {
                return self.heterogeneous_review_split(SplitAxis::Vertical);
            }
            WorkbenchMessage::ReviewSplitDown => {
                return self.heterogeneous_review_split(SplitAxis::Horizontal);
            }
            WorkbenchMessage::ReviewMoveActivePrevious => {
                return self.heterogeneous_review_move_active(-1);
            }
            WorkbenchMessage::ReviewMoveActiveNext => {
                return self.heterogeneous_review_move_active(1);
            }
            WorkbenchMessage::ReviewOpenFixtureDocument => {
                return self.heterogeneous_review_open_fixture_document();
            }
            WorkbenchMessage::ReviewRefreshGitFixture => {
                return self.git_review_refresh_fixture();
            }
            WorkbenchMessage::ReviewMutateGitFixture => {
                return self.git_review_mutate_fixture();
            }
            WorkbenchMessage::ReviewResetScenario => {
                if self
                    .launch_mode
                    .workbench_scenario()
                    .is_some_and(WorkbenchPreviewScenario::is_git_hunk_actions_candidate)
                {
                    return self.git_hunk_actions_reset_fixture();
                }
                return self.heterogeneous_review_reset();
            }
            WorkbenchMessage::ProjectSelected(id) => {
                self.cancel_general_pane_resize();
                self.cancel_general_tab_drag();
                self.cancel_terminal_pointer_captures();
                self.shell.state.inspector_split_hovered = false;
                self.shell.state.inspector_split_dragging = false;
                if let Some(index) = self
                    .workbench
                    .projects
                    .iter()
                    .position(|project| project.id == id)
                {
                    self.workbench.active_project = index;
                    self.dismiss_open_overlay();
                    self.dismiss_projects_overlay(true);
                    self.shell.state.project_rail_reveal.reset();
                    self.dismiss_inspector_utility(false);
                    self.focus.clear_transient();
                    self.focus_visible_general_tab();
                    self.refresh_shell_layout();
                    self.resize_visible_general_workspaces();
                    self.mark_persistence();
                    return Task::batch([
                        self.active_project()
                            .active_terminal_pane_scope()
                            .map(|scope| self.reveal_pane_workspace_tab(scope))
                            .unwrap_or_else(Task::none),
                        self.refresh_git(self.active_project().id),
                        if self.routed_inspector().mode == InspectorMode::AgentSessions {
                            self.refresh_agent_sessions(self.active_project().inspector_scope())
                        } else {
                            Task::none()
                        },
                        if !self.active_project().terminal_workspace
                            && self.active_project().inspector_scope_source()
                                == &InspectorScopeSource::FollowTerminal
                        {
                            let inspector_scope = self.active_project().inspector_scope();
                            self.active_project()
                                .active_terminal_tab_scope()
                                .map(|terminal_scope| {
                                    self.follow_terminal_context(inspector_scope, terminal_scope)
                                })
                                .unwrap_or_else(Task::none)
                        } else {
                            Task::none()
                        },
                    ]);
                }
            }
            WorkbenchMessage::ProjectCloseConfirmed => {
                let Some(id) = self.workbench.pending_project_close.take() else {
                    return Task::none();
                };
                if self.project_has_dirty_files(id) {
                    self.workbench.pending_project_action = Some(PendingProjectAction::Close(id));
                    return Task::none();
                }
                self.dismiss_focus_target(FocusTarget::Dialog);
                return self.close_project(id);
            }
            WorkbenchMessage::ProjectCloseCancelled => {
                self.workbench.pending_project_close = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::AgentNewRequested(scope, provider) => {
                self.dismiss_open_overlay();
                return self.request_agent_new(scope, provider);
            }
            WorkbenchMessage::AgentNewPrepared(scope, provider, title, result) => {
                return self.apply_agent_new_prepared(scope, provider, title, result);
            }
            WorkbenchMessage::AgentResumePrepared(scope, expected_session, result) => {
                return self.apply_agent_resume_prepared(scope, expected_session, result);
            }
            WorkbenchMessage::AgentSessionOpenPrepared(
                inspector_scope,
                pane_scope,
                record,
                result,
            ) => {
                return self.apply_agent_session_open_prepared(
                    inspector_scope,
                    pane_scope,
                    record,
                    result,
                );
            }
            WorkbenchMessage::AgentProviderRefreshTick(project_id, provider) => {
                return self.refresh_agent_provider(project_id, provider, true, None);
            }
            WorkbenchMessage::AgentSessionMetadataChanged(project_id, provider) => {
                // Session logs change on every message an agent CLI writes.
                // Rediscover immediately only while the catalog is on screen;
                // running and pending agent tabs keep their own refresh ticks,
                // and opening the panel refreshes it.
                if project_id == self.active_project().id
                    && self.routed_inspector().mode == InspectorMode::AgentSessions
                {
                    return self.refresh_agent_provider(project_id, provider, true, None);
                }
            }
            WorkbenchMessage::AgentProviderRefreshDue(project_id, provider, token) => {
                return self.refresh_agent_provider(project_id, provider, true, Some(token));
            }
            WorkbenchMessage::AgentProviderLoaded(project_id, provider, generation, result) => {
                return self.apply_agent_provider_loaded(project_id, provider, generation, result);
            }
            WorkbenchMessage::AgentEnvironmentResolved(result) => {
                if let Some(environment) = self.workbench.agent_providers.runtime_environment() {
                    match result {
                        Ok(snapshot) => environment.apply(snapshot),
                        Err(error) => {
                            environment.finish_with_fallback();
                            eprintln!("Agent login environment fallback: {error}");
                        }
                    }
                }
                let project_ids = self
                    .workbench
                    .projects
                    .iter()
                    .map(|project| project.id)
                    .collect::<Vec<_>>();
                let providers = self
                    .workbench
                    .agent_providers
                    .descriptors()
                    .into_iter()
                    .map(|descriptor| descriptor.id)
                    .collect::<Vec<_>>();
                let mut tasks = Vec::new();
                for project_id in project_ids {
                    for provider in &providers {
                        tasks.push(self.refresh_agent_provider(
                            project_id,
                            provider.clone(),
                            false,
                            None,
                        ));
                    }
                }
                return Task::batch(tasks);
            }
            WorkbenchMessage::AgentCloseConfirmed => {
                let Some(scope) = self.workbench.pending_agent_close else {
                    return Task::none();
                };
                self.dismiss_focus_target(FocusTarget::Dialog);
                let task = self.update_pane_workspace(
                    scope.workspace,
                    PaneWorkspaceMessage::ConfirmCloseWorkspaceTab(scope.workspace_tab_id),
                );
                self.workbench.pending_agent_close = None;
                return task;
            }
            WorkbenchMessage::AgentCloseCancelled => {
                self.workbench.pending_agent_close = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::OpenProjectRequested => {
                return self.open_project_picker();
            }
            WorkbenchMessage::ChooseProjectFolderRequested => {
                let root = self.config.default_directory.clone();
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_directory(root)
                            .set_can_create_directories(true)
                            .set_title("Choose or Create Project Folder")
                            .pick_folder()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    Message::ProjectFolderSelected,
                );
            }
            WorkbenchMessage::ProjectFolderSelected(Some(root)) => {
                self.close_project_picker();
                return self.open_project_and_focus(root);
            }
            WorkbenchMessage::ProjectFolderSelected(None) => {
                if self.shell.state.project_picker.open {
                    return iced::widget::operation::focus("project-picker-input");
                }
            }
            WorkbenchMessage::ProjectActionSave => {
                if self.save_pending_project_files() {
                    return self.apply_pending_project_action(false);
                }
            }
            WorkbenchMessage::ProjectActionDiscard => {
                return self.apply_pending_project_action(true);
            }
            WorkbenchMessage::ProjectActionCancelled => {
                self.workbench.pending_project_action = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::LegacyImportAccepted => {
                let import = persistence::read_legacy(&self.paths);
                let mut root_task = Task::none();
                self.config = import.config;
                self.workbench.font_size = self
                    .config
                    .font_size
                    .clamp(Metrics::FONT_SIZE_MIN, Metrics::FONT_SIZE_MAX);
                self.config.font_size = self.workbench.font_size;
                metrics::set_density(self.config.ui_density);
                let font_metrics = font::terminal_metrics();
                self.workbench.cell_width = self.workbench.font_size * font_metrics.advance_ratio;
                self.workbench.row_height = self.workbench.font_size * font_metrics.line_ratio;
                let theme_warnings =
                    palette::initialize(&self.config.theme, &self.paths.themes_dir);
                if let Some(workspace) = import.workspace {
                    self.workbench.projects.clear();
                    root_task = self.restore_workspace(workspace);
                    self.ensure_terminal_workspace();
                }
                self.workbench.pending_legacy_import = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
                let mut import_warnings = import.warnings;
                import_warnings.extend(theme_warnings);
                self.shell.state.status = if import_warnings.is_empty() {
                    concat!(
                        "Imported the existing ",
                        env!("ULTRA_PRODUCT_NAME"),
                        " workspace."
                    )
                    .into()
                } else {
                    import_warnings.join("  ")
                };
                let _ = persistence::save_config(&self.paths, &self.config);
                self.mark_persistence();
                return root_task;
            }
            WorkbenchMessage::LegacyImportDeclined => {
                self.workbench.pending_legacy_import = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
                self.mark_persistence();
            }
            WorkbenchMessage::ProductMigrationRetry => {
                let mut paths = self.paths.clone();
                paths.persistence_blocked = false;
                match persistence::prepare_product_state(&paths) {
                    Ok(_) => return self.restart_after_product_migration(),
                    Err(error) => {
                        self.shell.product_migration_failure = Some(error);
                        self.shell.product_migration_start_fresh_confirmation = false;
                    }
                }
            }
            WorkbenchMessage::ProductMigrationRevealDataFolder => {
                #[cfg(target_os = "macos")]
                if let Err(error) = std::process::Command::new("open")
                    .arg(&self.paths.config_dir)
                    .spawn()
                {
                    self.shell.state.status =
                        format!("Could not reveal the application data folder: {error}");
                }
            }
            WorkbenchMessage::ProductMigrationStartFreshRequested => {
                self.shell.product_migration_start_fresh_confirmation = true;
            }
            WorkbenchMessage::ProductMigrationStartFreshCancelled => {
                self.shell.product_migration_start_fresh_confirmation = false;
            }
            WorkbenchMessage::ProductMigrationStartFreshConfirmed => {
                let mut paths = self.paths.clone();
                paths.persistence_blocked = false;
                match persistence::start_fresh_product_state(&paths) {
                    Ok(()) => return self.restart_after_product_migration(),
                    Err(error) => {
                        self.shell.product_migration_failure =
                            Some(persistence::ProductMigrationFailure {
                                message: error.to_string(),
                            });
                        self.shell.product_migration_start_fresh_confirmation = false;
                    }
                }
            }
            WorkbenchMessage::ProductMigrationQuit => return iced::exit(),
            WorkbenchMessage::ProjectMenuRetarget(id) => {
                if self
                    .workbench
                    .projects
                    .iter()
                    .any(|p| p.id == id && p.terminal_workspace)
                {
                    return Task::none();
                }
                self.dismiss_open_overlay();
                self.activate_project(id);
                if let Some(root) = self.active_terminal_cwd() {
                    if self.dirty_files_outside(&root) {
                        self.workbench.pending_project_action =
                            Some(PendingProjectAction::Retarget(root));
                        self.capture_focus_target(FocusTarget::Dialog);
                    } else {
                        return self.retarget_active_project(root, false);
                    }
                } else {
                    self.notify(
                        "No focused terminal working directory is available.",
                        NotificationKind::Error,
                    );
                }
            }
            WorkbenchMessage::ProjectMenuNewFromCwd(id) => {
                self.dismiss_open_overlay();
                self.activate_project(id);
                if let Some(root) = self.active_terminal_cwd() {
                    return self.open_project(root, false);
                } else {
                    self.notify(
                        "No focused terminal working directory is available.",
                        NotificationKind::Error,
                    );
                }
            }
            WorkbenchMessage::ProjectMenuClose(id) => {
                if self
                    .workbench
                    .projects
                    .iter()
                    .any(|p| p.id == id && p.terminal_workspace)
                {
                    return Task::none();
                }
                self.dismiss_open_overlay();
                self.workbench.pending_project_close = Some(id);
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::ProjectRailAutoHideDelayChanged(delay_ms) => {
                self.preferences.clear_project_rail_auto_hide_draft();
                self.config.project_rail_auto_hide_delay_ms =
                    Metrics::clamp_project_rail_auto_hide_delay_ms(delay_ms);
                self.preferences.project_rail_auto_hide_draft =
                    self.config.project_rail_auto_hide_delay_ms.to_string();
                let _ = persistence::save_config(&self.paths, &self.config);
            }
            WorkbenchMessage::ProjectRailWidthChanged(width) => {
                self.preferences.clear_project_rail_width_draft();
                self.config.project_rail_width_px = Metrics::clamp_project_rail_width_px(width);
                self.preferences.project_rail_width_draft =
                    format!("{:.0}", self.config.project_rail_width_px);
                self.refresh_shell_layout();
                let _ = persistence::save_config(&self.paths, &self.config);
            }
            WorkbenchMessage::InspectorSelected(mode) => {
                if self
                    .inspector_utility_reveal_state()
                    .reveal()
                    .is_hover_preview()
                {
                    let delay =
                        Duration::from_millis(self.config.inspector_utility_auto_hide_delay_ms);
                    self.inspector_utility_reveal_state_mut()
                        .context_focus_changed(true, Instant::now(), delay);
                    self.focus_routed_utility();
                }
                self.routed_inspector_mut().mode = mode;
                self.mark_persistence();
                if mode == InspectorMode::Git {
                    return self.refresh_git(self.active_project().id);
                }
                if mode == InspectorMode::AgentSessions {
                    return self.refresh_agent_sessions(self.active_project().inspector_scope());
                }
            }
            WorkbenchMessage::Keyboard(event) => return self.handle_keyboard(event),
            WorkbenchMessage::LatencyTick => return self.latency_tick(),
            WorkbenchMessage::LatencyFrame => {
                if let Some(probe) = &mut self.capture.latency {
                    probe.frame_ready();
                }
            }
            WorkbenchMessage::RecoveryTick => {
                if self.config.crash_recovery
                    && !self.paths.persistence_blocked
                    && !self.launch_mode.is_fixture()
                {
                    for project in &mut self.workbench.projects {
                        if let Err(error) = project
                            .services
                            .documents
                            .checkpoint(Some(&self.paths.config_dir))
                        {
                            self.notify(
                                format!("Recovery copy failed: {error}"),
                                NotificationKind::Error,
                            );
                            break;
                        }
                    }
                }
            }
            WorkbenchMessage::RecoveryDecision(show) => {
                if !self.workbench.recovery_notice {
                    return Task::none();
                }
                self.workbench.recovery_notice = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
                if show
                    && let Err(e) = std::process::Command::new("/usr/bin/open")
                        .arg(crate::recovery::folder(&self.paths.config_dir))
                        .spawn()
                {
                    self.notify(e.to_string(), NotificationKind::Error);
                }
            }
            WorkbenchMessage::PasteDecision(accept) => {
                if let Some((scope, text)) = self.workbench.pending_paste.take() {
                    self.dismiss_focus_target(FocusTarget::Dialog);
                    if accept && self.focused_pty_scope() == Some(scope) {
                        self.send_pty(scope, TerminalInput::Paste(text));
                    }
                }
            }
            WorkbenchMessage::PasteLoaded(scope, Some(text)) => {
                self.request_paste(PtyTabScope::Terminal(scope), text)
            }
            WorkbenchMessage::AgentPasteLoaded(scope, Some(text)) => {
                self.request_paste(PtyTabScope::Agent(scope), text)
            }
            WorkbenchMessage::PasteLoaded(_, None)
            | WorkbenchMessage::AgentPasteLoaded(_, None) => {}
            #[cfg(target_os = "macos")]
            WorkbenchMessage::CursorBlink => {
                // Rest on the visible phase; blinking text (if any) keeps
                // the tick alive and continues toggling after that.
                if !self.workbench.cursor_blink_resting
                    && self.workbench.cursor_visible
                    && cursor_blink_should_rest(self.workbench.cursor_blink_activity_at.elapsed())
                {
                    self.workbench.cursor_blink_resting = true;
                } else {
                    self.workbench.cursor_visible = !self.workbench.cursor_visible
                }
            }
            WorkbenchMessage::EditorCaretBlink(scope) => {
                if cursor_blink_should_rest(self.workbench.cursor_blink_activity_at.elapsed()) {
                    self.workbench.cursor_blink_resting = true;
                    self.rest_editor_caret();
                } else if self.focus.editor_scope() == Some(scope)
                    && let Some(view) = self.active_project_mut().editor_view_mut_at(scope)
                {
                    view.surface.blink_caret();
                }
            }
            // Ownership of the caret blink moved between Metal and the
            // native layer. Nothing to change; the update rebuilds the
            // subscriptions so the Metal blink tick follows ownership.
            WorkbenchMessage::NativeCaretChanged => {}
            WorkbenchMessage::SynchronizedOutputTimeout(scope) => {
                self.release_synchronized_output_timeout(scope)
            }
            WorkbenchMessage::FilterChanged(query) => {
                self.promote_inspector_utility_preview();
                let scope = self.routed_inspector_scope();
                let project = self.active_project_mut();
                project
                    .inspector_at_mut(scope)
                    .expect("routed Inspector scope must remain live")
                    .files
                    .filter_query = query;
                self.focus_routed_utility();
                self.mark_persistence();
                return self.refresh_file_filter_results();
            }
            WorkbenchMessage::FileTreeViewportChanged(offset, height) => {
                let files = &mut self.routed_inspector_mut().files;
                files.tree_scroll_y = offset.max(0.0);
                files.tree_viewport_height = height.max(1.0);
            }
            WorkbenchMessage::FileOpened(path) => {
                return self.open_shared_file_in_active_inspector(path);
            }
            WorkbenchMessage::DirectoryToggled(path) => {
                self.promote_inspector_utility_preview();
                let scope = self.routed_inspector_scope();
                let project = self.active_project_mut();
                let needs_load = project.file_index_mut().toggle_directory(&path);
                let expanded_directories = project.file_index().expanded_directories().clone();
                let project_id = project.id;
                let root_generation = project.inspector_context_generation();
                let root = project.inspector_browse_root().to_path_buf();
                let inspector = project
                    .inspector_at_mut(scope)
                    .expect("routed Inspector scope must remain live");
                inspector.files.expanded_directories = expanded_directories;
                inspector.files.selected_path = Some(path.clone());
                self.focus_routed_utility();
                self.mark_persistence();
                if needs_load {
                    let directory = path.clone();
                    return Task::perform(
                        async move {
                            crate::files::read_directory(&root, &directory)
                                .map_err(|error| error.to_string())
                        },
                        move |result| {
                            Message::DirectoryLoaded(project_id, root_generation, path, result)
                        },
                    );
                }
            }
            WorkbenchMessage::DirectoryLoaded(project_id, root_generation, path, result) => {
                let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|project| project.id == project_id)
                else {
                    return Task::none();
                };
                if project.inspector_context_generation() != root_generation {
                    return Task::none();
                }
                let error = result.as_ref().err().cloned();
                project
                    .file_index_mut()
                    .apply_directory_loaded(path, result);
                let scope = project.inspector_scope();
                project
                    .inspector_at_mut(scope)
                    .expect("singleton Inspector scope must remain live")
                    .files
                    .error = error;
            }
            WorkbenchMessage::FileOperationRequested(operation) => {
                self.promote_inspector_utility_preview();
                let opens_dialog = matches!(operation, PendingFileOperation::Delete(_));
                let files = &mut self.routed_inspector_mut().files;
                files.operation_input = match &operation {
                    PendingFileOperation::Rename(path) => path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or_default()
                        .to_owned(),
                    _ => String::new(),
                };
                files.pending_operation = Some(operation);
                files.show_more_actions = false;
                files.pending_delete_dirty = false;
                if opens_dialog {
                    self.close_quick_open();
                    self.close_command_palette();
                    self.capture_focus_target(FocusTarget::Dialog);
                } else {
                    self.focus_routed_utility();
                }
            }
            WorkbenchMessage::FileMoreToggled => {
                self.promote_inspector_utility_preview();
                let files = &mut self.routed_inspector_mut().files;
                files.show_more_actions = !files.show_more_actions;
                self.focus_routed_utility();
            }
            WorkbenchMessage::FileOperationInputChanged(input) => {
                self.routed_inspector_mut().files.operation_input = input;
            }
            WorkbenchMessage::FileOperationConfirmed => {
                let operation = match self.pending_file_operation() {
                    Ok(operation) => operation,
                    Err(error) => {
                        self.routed_inspector_mut().files.error = Some(error.clone());
                        self.notify(error, NotificationKind::Error);
                        return Task::none();
                    }
                };
                if let FileOperation::Delete(path) = &operation
                    && !self
                        .active_project()
                        .modified_document_paths_under(path)
                        .is_empty()
                {
                    self.routed_inspector_mut().files.pending_delete_dirty = true;
                    return Task::none();
                }
                if matches!(operation, FileOperation::Delete(_)) {
                    self.dismiss_focus_target(FocusTarget::Dialog);
                }
                return self.execute_file_operation(operation);
            }
            WorkbenchMessage::FileOperationCancelled => {
                let closes_dialog = matches!(
                    self.routed_inspector().files.pending_operation,
                    Some(PendingFileOperation::Delete(_))
                );
                let files = &mut self.routed_inspector_mut().files;
                files.pending_operation = None;
                files.operation_input.clear();
                files.pending_delete_dirty = false;
                files.show_more_actions = false;
                if closes_dialog {
                    self.dismiss_focus_target(FocusTarget::Dialog);
                }
            }
            WorkbenchMessage::FileOperationCompleted(scope, generation, result) => {
                let project_id = scope.project_id;
                let feedback = result.as_ref().ok().map(|result| match result {
                    FileOperationResult::Created(path) => {
                        format!("Created {}", compact_path(path))
                    }
                    FileOperationResult::Renamed { to, .. } => {
                        format!("Renamed to {}", compact_path(to))
                    }
                    FileOperationResult::Deleted(path) => {
                        format!("Deleted {}", compact_path(path))
                    }
                });
                let wrap_long_lines = self.config.wrap_long_lines;
                let Some(project) = self.workbench.projects.iter_mut().find(|project| {
                    project.id == project_id
                        && project.accepts_generation(generation)
                        && project.inspector_at(scope).is_some()
                }) else {
                    return Task::none();
                };
                match result {
                    Ok(result) => {
                        let created_file = match &result {
                            FileOperationResult::Created(path) if path.is_file() => {
                                Some(path.clone())
                            }
                            _ => None,
                        };
                        project.apply_editor_file_operation(&result);
                        let inspector = project
                            .inspector_at_mut(scope)
                            .expect("validated Inspector scope must remain live");
                        inspector.files.apply_operation_result(&result);
                        inspector.files.pending_operation = None;
                        inspector.files.operation_input.clear();
                        inspector.files.pending_delete_dirty = false;
                        inspector.files.error = None;
                        if let Some(path) = created_file {
                            let _ = project.open_editor_path(&path, wrap_long_lines);
                        }
                        if let Some(feedback) = feedback {
                            self.notify(feedback, NotificationKind::Info);
                        }
                        self.dismiss_focus_target(FocusTarget::Dialog);
                        self.mark_persistence();
                        return self.reindex_project(project_id);
                    }
                    Err(error) => {
                        let was_delete = matches!(
                            project
                                .inspector_at(scope)
                                .expect("validated Inspector scope must remain live")
                                .files
                                .pending_operation,
                            Some(PendingFileOperation::Delete(_))
                        );
                        let inspector = project
                            .inspector_at_mut(scope)
                            .expect("validated Inspector scope must remain live");
                        if was_delete {
                            inspector.files.pending_operation = None;
                            inspector.files.pending_delete_dirty = false;
                        }
                        inspector.files.error = Some(error.clone());
                        if was_delete {
                            self.dismiss_focus_target(FocusTarget::Dialog);
                        }
                        self.notify(error, NotificationKind::Error);
                    }
                }
            }
            WorkbenchMessage::DirtyDeleteSave => return self.resolve_dirty_delete(true),
            WorkbenchMessage::DirtyDeleteDiscard => return self.resolve_dirty_delete(false),
            WorkbenchMessage::DirtyDeleteCancelled => {
                self.routed_inspector_mut().files.pending_delete_dirty = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::MarkdownLinkClicked(uri) => {
                match crate::preview::markdown_target(&uri) {
                    Ok(target) => {
                        #[cfg(target_os = "macos")]
                        if let Err(error) = crate::preview_bridge::open_external_target(&target) {
                            self.notify(error, NotificationKind::Error);
                        }
                    }
                    Err(_) => self.notify(
                        "Only HTTP and HTTPS links without credentials can open from Markdown.",
                        NotificationKind::Error,
                    ),
                }
            }
            WorkbenchMessage::EditorCloseResolved(decision) => {
                let Some(view_id) = self
                    .routed_inspector_mut()
                    .files
                    .pending_shared_editor_close
                    .take()
                else {
                    return Task::none();
                };
                let scope = self.routed_inspector_scope();
                match self
                    .active_project_mut()
                    .close_inspector_editor(view_id, decision, false)
                {
                    SaveOutcome::NeedsOverwrite => {
                        let files = &mut self.routed_inspector_mut().files;
                        files.pending_shared_editor_close = Some(view_id);
                        files.pending_overwrite = true;
                        return Task::none();
                    }
                    SaveOutcome::Failed(error) => self.notify(error, NotificationKind::Error),
                    SaveOutcome::Saved => {}
                }
                let restored = self.dismiss_focus_target(FocusTarget::Dialog);
                if restored.editor_view_id == Some(view_id)
                    && self.active_project().editor_view_scope(view_id).is_none()
                {
                    self.focus_inspector_content(scope);
                }
                self.mark_persistence();
            }
            WorkbenchMessage::FileSaved => {
                let label = self
                    .active_project()
                    .active_editor_document()
                    .map(|document| document.file_name().to_owned())
                    .unwrap_or_else(|| "file".to_owned());
                match self.active_project_mut().save_active_editor(false) {
                    SaveOutcome::Saved => {
                        self.notify(format!("Saved {label}"), NotificationKind::Info);
                        self.mark_persistence();
                    }
                    SaveOutcome::NeedsOverwrite => {
                        self.routed_inspector_mut().files.pending_overwrite = true;
                        self.close_quick_open();
                        self.close_command_palette();
                        self.capture_focus_target(FocusTarget::Dialog);
                    }
                    SaveOutcome::Failed(error) => self.notify(error, NotificationKind::Error),
                }
            }
            WorkbenchMessage::FileOverwriteConfirmed => {
                let pending = self
                    .routed_inspector_mut()
                    .files
                    .pending_shared_editor_close
                    .take();
                let outcome = match pending {
                    Some(view) => self.active_project_mut().close_inspector_editor(
                        view,
                        CloseDecision::Save,
                        true,
                    ),
                    None => self.active_project_mut().save_active_editor(true),
                };
                self.routed_inspector_mut().files.pending_overwrite = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
                if let SaveOutcome::Failed(error) = outcome {
                    self.notify(error, NotificationKind::Error);
                } else {
                    if pending.is_some() && self.focus.address().editor_view_id == pending {
                        self.focus_inspector_content(self.routed_inspector_scope());
                    }
                    self.notify("Saved file", NotificationKind::Info);
                    self.mark_persistence();
                }
            }
            WorkbenchMessage::FileOverwriteCancelled => {
                self.routed_inspector_mut().files.pending_overwrite = false;
                self.routed_inspector_mut()
                    .files
                    .pending_shared_editor_close = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::CompareDisk(scope) => {
                if let Some((_, doc)) = self.active_project().editor_view_at(scope) {
                    let id = doc.id;
                    if let Some(request) = self
                        .active_project_mut()
                        .services
                        .documents
                        .compare_request(id)
                    {
                        return Task::perform(async move { request.run() }, move |result| {
                            Message::ComparedDisk(scope.project_id, result)
                        });
                    }
                }
            }
            WorkbenchMessage::ComparedDisk(project, result) => {
                if let Some(project) = self.workbench.projects.iter_mut().find(|p| p.id == project)
                    && let Err(error) = project.services.documents.apply_comparison(&result)
                {
                    self.notify(error, NotificationKind::Info);
                }
            }
            WorkbenchMessage::ExternalChangeResolved(scope, decision) => {
                if let Err(error) = self
                    .active_project_mut()
                    .resolve_editor_external(scope, decision)
                {
                    self.notify(error.to_string(), NotificationKind::Error);
                }
                self.mark_persistence();
            }
            WorkbenchMessage::EditorDiskChecked(id, generation, results) => {
                if let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|p| p.id == id && p.inspector_context_generation() == generation)
                {
                    project.services.documents.apply_disk_checks(results);
                }
            }
            WorkbenchMessage::FileSystemChanged(project_id, root_generation, batch) => {
                let Some(project_index) = self
                    .workbench
                    .projects
                    .iter()
                    .position(|project| project.id == project_id)
                else {
                    return Task::none();
                };
                let project = &self.workbench.projects[project_index];
                if project.inspector_context_generation() != root_generation {
                    return Task::none();
                }
                let checks = self.workbench.projects[project_index]
                    .services
                    .documents
                    .disk_checks(&batch);
                let project = &mut self.workbench.projects[project_index];
                let root = project.inspector_browse_root().to_path_buf();
                let directories = if batch.requires_full_refresh() {
                    project.file_index_mut().invalidate_loaded_directories()
                } else {
                    project.file_index_mut().invalidate_paths(&batch.paths)
                };
                project.file_index_mut().mark_catalog_stale();
                let mut tasks = directories
                    .into_iter()
                    .map(|directory| {
                        let root = root.clone();
                        let loaded_path = directory.clone();
                        Task::perform(
                            async move {
                                crate::files::read_directory(&root, &directory)
                                    .map_err(|error| error.to_string())
                            },
                            move |result| {
                                Message::DirectoryLoaded(
                                    project_id,
                                    root_generation,
                                    loaded_path,
                                    result,
                                )
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                if !checks.is_empty() {
                    tasks.push(Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                checks
                                    .into_iter()
                                    .map(crate::documents::DiskCheck::run)
                                    .collect::<Vec<_>>()
                            })
                            .await
                            .unwrap_or_default()
                        },
                        move |results| {
                            Message::EditorDiskChecked(project_id, root_generation, results)
                        },
                    ));
                }
                tasks.push(self.refresh_active_searches(project_id));
                // A folder that is not a repository can only become one when
                // `.git` appears at its root, which changes the root folder.
                // Anything else cannot affect Git, so skip the probe.
                let project = &self.workbench.projects[project_index];
                let git_relevant = project.git_root().is_some()
                    || batch.requires_full_refresh()
                    || batch.paths.iter().any(|path| path == &root);
                if git_relevant {
                    tasks.push(self.refresh_git_if_idle(project_id));
                }
                return Task::batch(tasks);
            }
            WorkbenchMessage::SearchCatalogLoaded(
                project_id,
                root_generation,
                generation,
                result,
            ) => {
                let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|project| project.id == project_id)
                else {
                    return Task::none();
                };
                if project.inspector_context_generation() != root_generation
                    || !project.apply_search_catalog(generation, result)
                {
                    return Task::none();
                }
                let index_error = match project.file_index().status.clone() {
                    crate::files::FileIndexStatus::Error(message) => Some(message),
                    _ => None,
                };
                for (_, inspector) in project.workbench.inspector_workspaces_mut() {
                    inspector.files.error = index_error.clone();
                }
                return self.refresh_active_searches(project_id);
            }
            WorkbenchMessage::QuickOpenResultsLoaded(
                project_id,
                root_generation,
                query_generation,
                results,
            ) => {
                if self.active_project().id != project_id
                    || self.active_project().inspector_context_generation() != root_generation
                    || self.routed_inspector().files.quick_open_generation != query_generation
                    || !self.routed_inspector().files.quick_open_visible
                {
                    return Task::none();
                }
                let files = &mut self.routed_inspector_mut().files;
                files.quick_open_results = results;
                files.quick_open_selected = files
                    .quick_open_selected
                    .min(files.quick_open_results.len().saturating_sub(1));
            }
            WorkbenchMessage::FileFilterResultsLoaded(
                project_id,
                root_generation,
                query_generation,
                query,
                results,
            ) => {
                if self.active_project().id != project_id
                    || self.active_project().inspector_context_generation() != root_generation
                    || self.routed_inspector().files.filter_generation != query_generation
                    || self.routed_inspector().files.filter_query != query
                {
                    return Task::none();
                }
                self.active_project_mut()
                    .file_index_mut()
                    .set_filtered_results(query, results);
            }
            WorkbenchMessage::ProjectRootPrepared(project_id, generation, prepared) => {
                let result = prepared.lock().expect("prepared project root lock").take();
                let Some(result) = result else {
                    return Task::none();
                };
                let Some(project_index) = self
                    .workbench
                    .projects
                    .iter()
                    .position(|project| project.id == project_id)
                else {
                    return Task::none();
                };
                match result {
                    Ok(prepared) => {
                        if !self.workbench.projects[project_index].apply_root_runtime(prepared) {
                            return Task::none();
                        }
                        if self.launch_mode.workbench_scenario().is_some_and(
                            WorkbenchPreviewScenario::is_inspector_workspace_ownership_candidate,
                        ) {
                            self.configure_inspector_workspace_ownership_project(project_id);
                        }
                        if self.launch_mode.is_fixture()
                            && crate::fixture::requested_inspector() == Some(FixtureInspector::Git)
                            && self.workbench.projects[project_index].git_root().is_some()
                        {
                            self.workbench.projects[project_index]
                                .set_inspector_intent(InspectorIntent::Open);
                            let scope = self.workbench.projects[project_index].inspector_scope();
                            self.workbench.projects[project_index]
                                .inspector_at_mut(scope)
                                .expect("fixture Inspector scope must remain live")
                                .mode = InspectorMode::Git;
                        }
                        if self.workbench.active_project == project_index {
                            self.refresh_shell_layout();
                            self.resize_visible_general_workspaces();
                        }
                        self.mark_persistence();
                        let source = self.workbench.projects[project_index]
                            .inspector_scope_source()
                            .clone();
                        let inspector_scope =
                            self.workbench.projects[project_index].inspector_scope();
                        match source {
                            InspectorScopeSource::FollowTerminal => {
                                let terminal_scope = self.workbench.projects[project_index]
                                    .active_terminal_tab_scope();
                                return terminal_scope
                                    .map(|terminal_scope| {
                                        self.follow_terminal_context(
                                            inspector_scope,
                                            terminal_scope,
                                        )
                                    })
                                    .unwrap_or_else(Task::none);
                            }
                            InspectorScopeSource::Custom(custom_root) => {
                                return self.prepare_inspector_context(
                                    inspector_scope,
                                    InspectorScopeSource::Custom(custom_root.clone()),
                                    custom_root,
                                    None,
                                );
                            }
                            InspectorScopeSource::ProjectRoot => {}
                        }
                        return Task::batch([
                            self.load_restored_directories(project_id),
                            self.refresh_git(project_id),
                        ]);
                    }
                    Err(error) => {
                        if self.workbench.projects[project_index]
                            .reject_root_runtime(generation, error.clone())
                        {
                            self.notify(error, NotificationKind::Error);
                        }
                    }
                }
            }
            WorkbenchMessage::InspectorContextPrepared(scope, generation, prepared) => {
                let result = prepared
                    .lock()
                    .expect("prepared Inspector context lock")
                    .take();
                let Some(result) = result else {
                    return Task::none();
                };
                let Some(project_index) = self
                    .workbench
                    .projects
                    .iter()
                    .position(|project| project.id == scope.project_id)
                else {
                    return Task::none();
                };
                if self.workbench.projects[project_index]
                    .inspector_at(scope)
                    .is_none()
                {
                    return Task::none();
                }
                match result {
                    Ok(runtime) => {
                        if !self.workbench.projects[project_index]
                            .apply_inspector_context_runtime(runtime)
                        {
                            return Task::none();
                        }
                        if self.workbench.active_project == project_index {
                            self.refresh_shell_layout();
                        }
                        self.mark_persistence();
                        return Task::batch([
                            self.load_restored_directories(scope.project_id),
                            self.refresh_active_searches(scope.project_id),
                            self.refresh_git(scope.project_id),
                        ]);
                    }
                    Err(error) => {
                        if self.workbench.projects[project_index]
                            .reject_inspector_context_runtime(generation, error.clone())
                        {
                            self.notify(error, NotificationKind::Error);
                        }
                    }
                }
            }
            WorkbenchMessage::InspectorContextFolderSelected(scope, Some(root)) => {
                return self.prepare_inspector_context(
                    scope,
                    InspectorScopeSource::Custom(root.clone()),
                    root,
                    None,
                );
            }
            WorkbenchMessage::InspectorContextFolderSelected(_, None) => {}
            WorkbenchMessage::GitRepositoryInitializationRequested(inspector) => {
                return self.initialize_git_repository(inspector);
            }
            WorkbenchMessage::GitRepositoryInitializationCompleted(result) => {
                let Some(project_index) = self
                    .workbench
                    .projects
                    .iter()
                    .position(|project| project.id == result.scope.project_id)
                else {
                    return Task::none();
                };
                let error = result.result.as_ref().err().cloned();
                if !self.workbench.projects[project_index]
                    .git_repository_mut()
                    .finish_initialization(&result.scope, error)
                {
                    return Task::none();
                }
                let Ok(outcome) = result.result else {
                    return Task::none();
                };
                if self.workbench.projects[project_index].inspector_scope()
                    != result.scope.inspector
                {
                    return Task::none();
                }
                let discovery = crate::git::GitRepositoryDiscovery::Found {
                    root: outcome.root().to_path_buf(),
                };
                match self.workbench.projects[project_index].apply_git_repository_discovery(
                    result.scope.context_generation,
                    &result.scope.inspected_path,
                    discovery,
                ) {
                    Ok(true) => return self.refresh_git(result.scope.project_id),
                    Ok(false) => {}
                    Err(error) => {
                        self.workbench.projects[project_index]
                            .git_repository_mut()
                            .initialization_error = Some(error);
                    }
                }
            }
            WorkbenchMessage::GitRepositoryDiscoveryCompleted(result) => {
                let Some(project_index) = self
                    .workbench
                    .projects
                    .iter()
                    .position(|project| project.id == result.scope.project_id)
                else {
                    return Task::none();
                };
                let project = &mut self.workbench.projects[project_index];
                if project.inspector_scope() != result.scope.inspector
                    || project.git_repository().initialization_scope.is_some()
                {
                    return Task::none();
                }
                let found = result.discovery.root().is_some();
                match project.apply_git_repository_discovery(
                    result.scope.context_generation,
                    &result.scope.inspected_path,
                    result.discovery,
                ) {
                    Ok(true) if found => return self.refresh_git(result.scope.project_id),
                    Ok(_) => {}
                    Err(error) => {
                        project.git_repository_mut().initialization_error = Some(error);
                    }
                }
            }
            WorkbenchMessage::GitRefreshRequested => {
                return self.refresh_git(self.active_project().id);
            }
            WorkbenchMessage::GitSafetyProbeTick => {
                return self.probe_git_safety_fingerprint(self.active_project().id);
            }
            WorkbenchMessage::GitMetadataChanged(project_id, generation) => {
                let Some(project) = self.workbench.projects.iter().find(|project| {
                    project.id == project_id && project.inspector_context_generation() == generation
                }) else {
                    return Task::none();
                };
                if project.git_root().is_none() {
                    return Task::none();
                }
                return self.probe_git_safety_fingerprint(project_id);
            }
            WorkbenchMessage::GitRepositoryFingerprintRecorded(
                project_id,
                generation,
                Ok(fingerprint),
            ) => {
                if let Some(project) = self.workbench.projects.iter_mut().find(|project| {
                    project.id == project_id && project.inspector_context_generation() == generation
                }) {
                    project
                        .git_repository_mut()
                        .record_repository_fingerprint(fingerprint);
                }
            }
            WorkbenchMessage::GitRepositoryFingerprintRecorded(_, _, Err(_)) => {}
            WorkbenchMessage::GitSafetyFingerprintLoaded(
                project_id,
                generation,
                Ok(fingerprint),
            ) => {
                let Some(project) = self.workbench.projects.iter_mut().find(|project| {
                    project.id == project_id && project.inspector_context_generation() == generation
                }) else {
                    return Task::none();
                };
                let changed = project
                    .git_repository()
                    .repository_fingerprint_changed(fingerprint);
                project
                    .git_repository_mut()
                    .record_repository_fingerprint(fingerprint);
                if changed {
                    return self.refresh_git_if_idle(project_id);
                }
            }
            WorkbenchMessage::GitSafetyFingerprintLoaded(_, _, Err(_)) => {}
            WorkbenchMessage::GitLoaded(project_id, generation, refresh_generation, result) => {
                let Some(project_index) = self.workbench.projects.iter().position(|project| {
                    project.id == project_id
                        && project.accepts_generation(generation)
                        && project.git_repository().accepts_refresh(refresh_generation)
                }) else {
                    return Task::none();
                };
                self.workbench.projects[project_index]
                    .git_repository_mut()
                    .finish_refresh(refresh_generation);
                match result {
                    Ok(snapshot) => {
                        let project = &mut self.workbench.projects[project_index];
                        let first_conflict = snapshot
                            .reviews
                            .iter()
                            .find(|review| review.conflicted)
                            .map(|review| review.path.clone());
                        for (_, inspector) in project.workbench.inspector_workspaces_mut() {
                            let selected_exists =
                                inspector
                                    .git
                                    .selected_path
                                    .as_ref()
                                    .is_some_and(|selected| {
                                        snapshot
                                            .reviews
                                            .iter()
                                            .any(|review| &review.path == selected)
                                    });
                            if !selected_exists {
                                inspector.git.selected_path =
                                    snapshot.reviews.first().map(|review| review.path.clone());
                                inspector.git.selected_source = None;
                            }
                            if !inspector.git.expansion_initialized {
                                inspector.git.expanded_paths = snapshot.default_expanded_paths();
                                inspector.git.expansion_initialized = true;
                            }
                            if inspector.git.select_first_conflict_after_refresh {
                                inspector.git.select_first_conflict_after_refresh = false;
                                if let Some(path) = first_conflict.clone() {
                                    inspector.git.select_and_expand_conflict(path);
                                }
                            }
                        }
                        let expanded = project
                            .inspector_at(project.inspector_scope())
                            .map(|inspector| inspector.git.expanded_paths.clone())
                            .unwrap_or_default();
                        let repository = project.git_repository_mut();
                        let requested = repository.apply_snapshot(snapshot, &expanded);
                        repository.finish_action_refresh();
                        return Task::batch(requested.into_iter().map(|key| {
                            self.load_git_file_diff(
                                project_id,
                                generation,
                                crate::git::GitPatchJob::stable(key),
                            )
                        }));
                    }
                    Err(error) => {
                        let repository =
                            self.workbench.projects[project_index].git_repository_mut();
                        repository.error = Some(error.clone());
                        repository.finish_action_refresh();
                        self.notify(error, NotificationKind::Error);
                    }
                }
            }
            WorkbenchMessage::GitCatalogEvent(project_id, generation, event) => {
                let catalog_generation = event.generation();
                let Some(project_index) = self.workbench.projects.iter().position(|project| {
                    project.id == project_id && project.accepts_generation(generation)
                }) else {
                    return Task::none();
                };
                let expanded = self.workbench.projects[project_index]
                    .inspector_at(self.workbench.projects[project_index].inspector_scope())
                    .map(|inspector| inspector.git.expanded_paths.clone())
                    .unwrap_or_default();
                let Some(apply_result) = self.workbench.projects[project_index]
                    .git_repository_mut()
                    .apply_catalog_event(event, &expanded)
                else {
                    return Task::none();
                };
                let continuation = apply_result.continue_ingestion.then(|| {
                    Task::done(Message::GitCatalogEvent(
                        project_id,
                        generation,
                        crate::git::GitCatalogEvent::Continue {
                            generation: catalog_generation,
                        },
                    ))
                });
                let followup_refresh = apply_result.completed
                    && self.workbench.projects[project_index]
                        .git_repository_mut()
                        .take_followup_refresh();
                if let Some(error) = apply_result.error.clone() {
                    self.notify(error, NotificationKind::Error);
                }
                let mut requested = apply_result.requested_patches;
                let reveal_first_conflict = apply_result.completed
                    && self.workbench.projects[project_index]
                        .inspector_at(self.workbench.projects[project_index].inspector_scope())
                        .is_some_and(|inspector| inspector.git.select_first_conflict_after_refresh);

                if apply_result.visible_changed || reveal_first_conflict {
                    let project = &mut self.workbench.projects[project_index];
                    let mut expanded =
                        project.reconcile_git_catalog_presentation(apply_result.completed);
                    if apply_result.completed {
                        let scope = project.inspector_scope();
                        let select_conflict =
                            project.inspector_at(scope).is_some_and(|inspector| {
                                inspector.git.select_first_conflict_after_refresh
                            });
                        if select_conflict {
                            let first_conflict = project
                                .git_repository()
                                .catalog
                                .records
                                .iter()
                                .find(|review| review.conflicted)
                                .map(|review| review.path.clone());
                            if let Some(inspector) = project.inspector_at_mut(scope) {
                                inspector.git.select_first_conflict_after_refresh = false;
                                if let Some(path) = first_conflict {
                                    inspector.git.select_and_expand_conflict(path.clone());
                                    expanded.insert(path);
                                }
                            }
                        }
                    }
                    let missing_expanded_patches = {
                        let repository = project.git_repository();
                        expanded
                            .iter()
                            .filter_map(|path| {
                                repository
                                    .catalog
                                    .index_of_path(path)
                                    .and_then(|index| repository.catalog.records.get(index))
                            })
                            .flat_map(|review| {
                                [DiffSource::Staged, DiffSource::Unstaged]
                                    .into_iter()
                                    .filter_map(move |source| {
                                        review.has_source(source).then(|| {
                                            crate::git::GitPatchKey::new(
                                                review.path.clone(),
                                                source,
                                            )
                                        })
                                    })
                            })
                            .filter(|key| !repository.patches.contains_key(key))
                            .collect::<Vec<_>>()
                    };
                    for key in missing_expanded_patches {
                        project
                            .git_repository_mut()
                            .patches
                            .insert(key.clone(), crate::git::GitPatchState::Loading);
                        requested.push(crate::git::GitPatchJob::stable(key));
                    }
                    let viewport_start = project
                        .inspector_at(project.inspector_scope())
                        .map(|inspector| (inspector.git.feed_scroll_y / 64.0) as usize)
                        .unwrap_or_default();
                    let viewport_count = project
                        .inspector_at(project.inspector_scope())
                        .map(|inspector| {
                            (inspector.git.feed_viewport_height.max(640.0) / 64.0) as usize
                        })
                        .unwrap_or(10);
                    let mut stat_paths = project.git_catalog_paths_in_range(
                        viewport_start.saturating_sub(viewport_count),
                        viewport_count.saturating_mul(3),
                    );
                    stat_paths.extend(expanded);
                    project.git_repository_mut().queue_stats(stat_paths);
                }
                self.workbench.projects[project_index]
                    .git_repository_mut()
                    .queue_patch_jobs(requested);
                self.workbench.projects[project_index]
                    .git_repository_mut()
                    .finish_action_refresh_if_ready();

                let mut tasks = Vec::with_capacity(4);
                if let Some(continuation) = continuation {
                    tasks.push(continuation);
                }
                tasks.push(self.schedule_git_enrichment(project_id, generation));
                if apply_result.retry_refresh {
                    tasks.push(self.refresh_git(project_id));
                } else if followup_refresh {
                    tasks.push(self.refresh_git_if_idle(project_id));
                }
                return Task::batch(tasks);
            }
            WorkbenchMessage::GitFileSelected(path, source) => {
                let scope = self.routed_inspector_scope();
                let project_id = scope.project_id;
                let generation = self.active_project().inspector_context_generation();
                let needs_load;
                let review_offset;
                {
                    let project = self.active_project_mut();
                    let inspector = project
                        .inspector_at(scope)
                        .expect("routed Inspector scope must remain live");
                    let catalog = &project.git_repository().catalog;
                    let review_count = inspector.git.catalog_row_count(catalog);
                    let review_index = inspector
                        .git
                        .catalog_logical_index(catalog, &path)
                        .unwrap_or_default();
                    review_offset = if review_count <= 1 {
                        0.0
                    } else {
                        review_index as f32 / (review_count - 1) as f32
                    };
                    let inspector = project
                        .inspector_at_mut(scope)
                        .expect("routed Inspector scope must remain live");
                    inspector.git.selected_path = Some(path.clone());
                    inspector.git.selected_source = Some(source);
                    inspector.git.expanded_paths.insert(path.clone());
                    let key = crate::git::GitPatchKey::new(path.clone(), source);
                    needs_load = !project.git_repository().patches.contains_key(&key);
                    if needs_load {
                        project
                            .git_repository_mut()
                            .patches
                            .insert(key, crate::git::GitPatchState::Loading);
                    }
                }
                let mut tasks = vec![iced::widget::operation::snap_to(
                    "git-working-tree-feed",
                    iced::widget::operation::RelativeOffset {
                        x: 0.0,
                        y: review_offset,
                    },
                )];
                if needs_load {
                    let key = crate::git::GitPatchKey::new(path, source);
                    self.active_project_mut()
                        .git_repository_mut()
                        .queue_patches([key]);
                    tasks.push(self.schedule_git_enrichment(project_id, generation));
                }
                return Task::batch(tasks);
            }
            WorkbenchMessage::GitReviewFileFocused(path, source) => {
                let scope = self.routed_inspector_scope();
                let inspector = self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("routed Inspector scope must remain live");
                inspector.git.selected_path = Some(path);
                inspector.git.selected_source = Some(source);
            }
            WorkbenchMessage::GitFileExpansionToggled(path) => {
                let scope = self.routed_inspector_scope();
                let project_id = scope.project_id;
                let generation = self.active_project().inspector_context_generation();
                let mut requested = Vec::new();
                {
                    let project = self.active_project_mut();
                    let inspector = project
                        .inspector_at_mut(scope)
                        .expect("routed Inspector scope must remain live");
                    inspector.git.selected_path = Some(path.clone());
                    inspector.git.expansion_initialized = true;
                    if !inspector.git.expanded_paths.remove(&path) {
                        inspector.git.expanded_paths.insert(path.clone());
                        if let Some(review) =
                            project.git_repository().catalog.record(&path).cloned()
                        {
                            for source in [DiffSource::Staged, DiffSource::Unstaged] {
                                let key = crate::git::GitPatchKey::new(path.clone(), source);
                                if review.has_source(source)
                                    && !project.git_repository().patches.contains_key(&key)
                                {
                                    project
                                        .git_repository_mut()
                                        .patches
                                        .insert(key.clone(), crate::git::GitPatchState::Loading);
                                    requested.push(key);
                                }
                            }
                        }
                    }
                }
                self.active_project_mut()
                    .git_repository_mut()
                    .queue_patches(requested);
                return self.schedule_git_enrichment(project_id, generation);
            }
            WorkbenchMessage::GitFileOpenRequested(path) => {
                let path = if path.is_absolute() {
                    path
                } else {
                    self.active_project()
                        .git_root()
                        .unwrap_or_else(|| self.active_project().inspector_browse_root())
                        .join(path)
                };
                return self.open_shared_file_in_active_inspector(path);
            }
            WorkbenchMessage::GitFeedViewportChanged(offset, height) => {
                let project_id = self.active_project().id;
                let generation = self.active_project().inspector_context_generation();
                let start = (offset.max(0.0) / 64.0) as usize;
                let count = (height.max(640.0) / 64.0) as usize;
                let paths = self.active_project().git_catalog_paths_in_range(
                    start.saturating_sub(count),
                    count.saturating_mul(3),
                );
                {
                    let project = self.active_project_mut();
                    let git = &mut project
                        .inspector_at_mut(project.inspector_scope())
                        .expect("active Inspector must remain live")
                        .git;
                    git.feed_scroll_y = offset.max(0.0);
                    git.feed_viewport_height = height.max(1.0);
                    project.git_repository_mut().queue_stats(paths);
                }
                return self.schedule_git_enrichment(project_id, generation);
            }
            WorkbenchMessage::GitUtilityViewportChanged(offset, height) => {
                let project_id = self.active_project().id;
                let generation = self.active_project().inspector_context_generation();
                let start = (offset.max(0.0) / 76.0) as usize;
                let count = (height.max(640.0) / 76.0) as usize;
                let paths = self.active_project().git_catalog_paths_in_range(
                    start.saturating_sub(count),
                    count.saturating_mul(3),
                );
                {
                    let project = self.active_project_mut();
                    let git = &mut project
                        .inspector_at_mut(project.inspector_scope())
                        .expect("active Inspector must remain live")
                        .git;
                    git.utility_scroll_y = offset.max(0.0);
                    git.utility_viewport_height = height.max(1.0);
                    project.git_repository_mut().queue_stats(paths);
                }
                return self.schedule_git_enrichment(project_id, generation);
            }
            WorkbenchMessage::GitDiffViewportChanged(path, source, offset, height) => {
                let key = crate::git::GitPatchKey::new(path, source);
                self.routed_inspector_mut().git.diff_viewports.insert(
                    key,
                    crate::git::GitDiffViewport {
                        offset: offset.max(0.0),
                        height: height.max(1.0),
                    },
                );
            }
            WorkbenchMessage::GitFileStatsLoaded(project_id, generation, path, result) => {
                let Some(project) = self.workbench.projects.iter_mut().find(|project| {
                    project.id == project_id && project.accepts_generation(generation)
                }) else {
                    return Task::none();
                };
                project.git_repository_mut().finish_stat_job(path, result);
                self.trim_git_enrichment(project_id, generation);
                return self.schedule_git_enrichment(project_id, generation);
            }
            WorkbenchMessage::GitFileDiffLoaded(project_id, generation, job, result) => {
                let Some(project) = self.workbench.projects.iter_mut().find(|project| {
                    project.id == project_id && project.accepts_generation(generation)
                }) else {
                    return Task::none();
                };
                let apply_result = project.git_repository_mut().apply_patch_result(job, result);
                let mut anchor_task = Task::none();
                if apply_result.visible_changed {
                    let expanded =
                        project.reconcile_git_catalog_presentation(apply_result.completed);
                    project.git_repository_mut().queue_stats(expanded);
                    sync_git_annotations(project);
                    if let Some(anchor) = apply_result.anchor {
                        anchor_task = iced::widget::operation::scroll_to(
                            "git-working-tree-feed",
                            iced::widget::operation::AbsoluteOffset {
                                x: 0.0,
                                y: anchor.absolute_scroll_y,
                            },
                        );
                    }
                }
                if let Some(error) = apply_result.error {
                    self.notify(
                        format!(
                            "Git changed, but the replacement review could not be prepared: {error}"
                        ),
                        NotificationKind::Error,
                    );
                }
                self.trim_git_enrichment(project_id, generation);
                let mut tasks = vec![
                    anchor_task,
                    self.schedule_git_enrichment(project_id, generation),
                ];
                if apply_result.retry_refresh {
                    tasks.push(self.refresh_git(project_id));
                } else if apply_result.completed
                    && self
                        .workbench
                        .projects
                        .iter_mut()
                        .find(|project| {
                            project.id == project_id && project.accepts_generation(generation)
                        })
                        .is_some_and(|project| project.git_repository_mut().take_followup_refresh())
                {
                    tasks.push(self.refresh_git_if_idle(project_id));
                }
                return Task::batch(tasks);
            }
            WorkbenchMessage::GitCatalogFilterChanged(query) => {
                self.promote_inspector_utility_preview();
                let project_id = self.active_project().id;
                let generation = self.active_project().inspector_context_generation();
                let visible_paths = self.active_project_mut().set_git_catalog_filter(query);
                self.active_project_mut()
                    .git_repository_mut()
                    .queue_stats(visible_paths);
                self.focus_routed_utility();
                return self.schedule_git_enrichment(project_id, generation);
            }
            WorkbenchMessage::GitCommitMessageChanged(message) => {
                let modal_open = self.routed_inspector().git.commit_modal_open;
                if !modal_open {
                    self.promote_inspector_utility_preview();
                }
                self.routed_inspector_mut().git.commit_draft.subject = message;
                if modal_open {
                    self.capture_focus_target(FocusTarget::Dialog);
                } else {
                    self.focus_routed_utility();
                }
                self.mark_persistence();
            }
            WorkbenchMessage::GitCommitBodyEdited(action) => {
                self.shell.git_commit_body_editor.perform(action);
                self.routed_inspector_mut().git.commit_draft.body =
                    self.shell.git_commit_body_editor.text();
                self.capture_focus_target(FocusTarget::Dialog);
                self.mark_persistence();
            }
            WorkbenchMessage::GitCommitModalOpened => {
                self.close_quick_open();
                self.close_command_palette();
                self.shell.git_commit_body_editor = iced::widget::text_editor::Content::with_text(
                    &self.routed_inspector().git.commit_draft.body,
                );
                self.routed_inspector_mut().git.commit_modal_open = true;
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitCommitModalCancelled => {
                self.routed_inspector_mut().git.commit_modal_open = false;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitBranchInputChanged(branch) => {
                self.routed_inspector_mut().git.branch_input = branch;
                self.capture_focus_target(FocusTarget::Dialog);
                self.mark_persistence();
            }
            WorkbenchMessage::GitBranchStartPointChanged(start_point) => {
                self.routed_inspector_mut().git.branch_start_point = start_point;
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitBranchFilterChanged(query) => {
                self.promote_inspector_utility_preview();
                self.routed_inspector_mut().git.branch_filter_query = query;
                self.focus_routed_utility();
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitBranchFilterCompleted(generation, query, matches) => {
                let git = &mut self.routed_inspector_mut().git;
                if git.branch_filter_generation != generation || git.branch_filter_query != query {
                    return Task::none();
                }
                git.branch_filter_pending = false;
                git.branch_filter_matches = matches;
            }
            WorkbenchMessage::GitBranchViewportChanged(offset, height) => {
                let git = &mut self.routed_inspector_mut().git;
                git.branch_scroll_y = offset.max(0.0);
                git.branch_viewport_height = height.max(1.0);
            }
            WorkbenchMessage::GitLocalBranchesToggled => {
                let git = &mut self.routed_inspector_mut().git;
                git.local_branches_collapsed = !git.local_branches_collapsed;
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitRemoteBranchesToggled => {
                let git = &mut self.routed_inspector_mut().git;
                git.remote_branches_collapsed = !git.remote_branches_collapsed;
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitBranchSwitcherToggled => {
                self.promote_inspector_utility_preview();
                let remote_branch_count = self
                    .active_project()
                    .git_repository()
                    .snapshot
                    .as_ref()
                    .map_or(0, |snapshot| snapshot.remote_branches.len());
                let show_branch_switcher = {
                    let git = &mut self.routed_inspector_mut().git;
                    git.show_branch_switcher = !git.show_branch_switcher;
                    if git.show_branch_switcher
                        && git.branch_filter_generation == 0
                        && remote_branch_count > 100
                    {
                        git.remote_branches_collapsed = true;
                    }
                    git.show_branch_switcher
                };
                self.focus_routed_utility();
                if show_branch_switcher {
                    return self.schedule_git_branch_filter();
                }
            }
            WorkbenchMessage::GitBranchMenuDismissed => {
                self.routed_inspector_mut().git.show_branch_switcher = false;
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitRemoteSelectorToggled(purpose) => {
                self.promote_inspector_utility_preview();
                let git = &mut self.routed_inspector_mut().git;
                let same = git.show_remote_selector && git.remote_selector_purpose == purpose;
                git.show_remote_selector = !same;
                git.remote_selector_purpose = purpose;
                git.remote_filter_query.clear();
                git.remote_scroll_y = 0.0;
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitRemoteSelectorDismissed => {
                let git = &mut self.routed_inspector_mut().git;
                git.show_remote_selector = false;
                git.remote_filter_query.clear();
                git.remote_scroll_y = 0.0;
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitRemoteFilterChanged(query) => {
                let git = &mut self.routed_inspector_mut().git;
                git.remote_filter_query = query;
                git.remote_scroll_y = 0.0;
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitRemoteViewportChanged(offset, height) => {
                let git = &mut self.routed_inspector_mut().git;
                git.remote_scroll_y = offset.max(0.0);
                git.remote_viewport_height = height.max(1.0);
            }
            WorkbenchMessage::GitRemoteChosen(name) => {
                let snapshot = self
                    .active_project()
                    .git_repository()
                    .snapshot
                    .clone()
                    .unwrap_or_default();
                let purpose = self.routed_inspector().git.remote_selector_purpose;
                let Some(remote) = snapshot.remote(&name).cloned() else {
                    self.routed_inspector_mut().git.show_remote_selector = false;
                    self.notify(
                        "That remote changed. Refresh and choose it again.",
                        NotificationKind::Info,
                    );
                    return self.refresh_git(self.active_project().id);
                };
                {
                    let git = &mut self.routed_inspector_mut().git;
                    git.show_remote_selector = false;
                    git.remote_filter_query.clear();
                }
                match purpose {
                    crate::git::GitRemoteSelectorPurpose::Fetch => {
                        return self.perform_git_mutation(crate::git::GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Remote(
                                crate::git::GitRemoteMutation::Fetch(crate::git::GitFetchRequest {
                                    remote,
                                }),
                            ),
                        ));
                    }
                    crate::git::GitRemoteSelectorPurpose::ConfigureUpstream => {
                        let Some(local) = snapshot.tracking.local else {
                            self.notify("A checked-out local branch is required before setting an upstream.", NotificationKind::Info);
                            return Task::none();
                        };
                        let git = &mut self.routed_inspector_mut().git;
                        git.repository_dialog =
                            Some(crate::git::GitRepositoryDialogKind::ConfigureUpstream);
                        git.repository_selected_source = Some(remote.name);
                        git.repository_primary_input = local.name;
                        self.capture_focus_target(FocusTarget::Dialog);
                    }
                }
            }
            WorkbenchMessage::GitRemoteBranchTrackingRequested(short_name) => {
                let snapshot = self
                    .active_project()
                    .git_repository()
                    .snapshot
                    .clone()
                    .unwrap_or_default();
                let Some(remote_branch) = snapshot.remote_branch(&short_name).cloned() else {
                    self.notify(
                        "That remote branch changed. Refresh and choose it again.",
                        NotificationKind::Info,
                    );
                    return self.refresh_git(self.active_project().id);
                };
                if let Some(tracking) = snapshot.local_tracking_branch_for(&remote_branch).cloned()
                {
                    let owning_worktree =
                        snapshot.worktree_for_branch(&tracking.local.name).cloned();
                    {
                        let git = &mut self.routed_inspector_mut().git;
                        git.show_branch_switcher = false;
                        git.branch_filter_query.clear();
                    }
                    if let Some(worktree) = owning_worktree {
                        if worktree.current {
                            self.notify(
                                format!(
                                    "{} already tracks this remote branch in the current worktree.",
                                    tracking.local.name
                                ),
                                NotificationKind::Info,
                            );
                            return Task::none();
                        }
                        self.focus_routed_utility();
                        return self.open_project(worktree.path, true);
                    }
                    return self.perform_git_mutation(crate::git::GitMutation::Repository(
                        crate::git::GitRepositoryMutation::Remote(
                            crate::git::GitRemoteMutation::CreateTrackingBranch(
                                crate::git::GitTrackingBranchRequest {
                                    remote_branch,
                                    local_branch: tracking.local.name,
                                    switch_after_creation: true,
                                },
                            ),
                        ),
                    ));
                }
                let git = &mut self.routed_inspector_mut().git;
                git.show_branch_switcher = false;
                git.repository_dialog =
                    Some(crate::git::GitRepositoryDialogKind::CreateTrackingBranch);
                git.repository_selected_source = Some(remote_branch.short_name());
                git.repository_primary_input = remote_branch.branch;
                git.repository_switch_after_creation = true;
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitNetworkCancelRequested => {
                if self
                    .active_project_mut()
                    .git_repository_mut()
                    .cancel_network_operation()
                {
                    self.notify("Cancelling Git network operation…", NotificationKind::Info);
                }
            }
            WorkbenchMessage::GitRepositoryMoreToggled => {
                let git = &mut self.routed_inspector_mut().git;
                git.show_repository_more = !git.show_repository_more;
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitRepositoryMoreDismissed => {
                self.routed_inspector_mut().git.show_repository_more = false;
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitBranchCreateDialogOpened => {
                self.close_quick_open();
                self.close_command_palette();
                let git = &mut self.routed_inspector_mut().git;
                git.show_branch_switcher = false;
                git.branch_dialog_open = true;
                git.branch_start_point.clear();
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitBranchCreateDialogCancelled => {
                let git = &mut self.routed_inspector_mut().git;
                git.branch_dialog_open = false;
                git.branch_start_point.clear();
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitWorktreeCreateDialogOpened => {
                self.close_quick_open();
                self.close_command_palette();
                let git = &mut self.routed_inspector_mut().git;
                git.show_branch_switcher = false;
                git.repository_dialog = Some(crate::git::GitRepositoryDialogKind::CreateWorktree);
                git.repository_primary_input.clear();
                git.repository_secondary_input.clear();
                git.branch_filter_query.clear();
                self.capture_focus_target(FocusTarget::Dialog);
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitRepositoryDialogOpened(kind) => {
                self.close_quick_open();
                self.close_command_palette();
                let snapshot = self
                    .active_project()
                    .git_repository()
                    .snapshot
                    .clone()
                    .unwrap_or_default();
                let git = &mut self.routed_inspector_mut().git;
                git.show_repository_more = false;
                git.repository_dialog = Some(kind);
                git.repository_primary_input = match kind {
                    crate::git::GitRepositoryDialogKind::RenameCurrentBranch => {
                        snapshot.branch.clone()
                    }
                    crate::git::GitRepositoryDialogKind::RemoveWorktree => snapshot
                        .worktrees
                        .iter()
                        .find(|worktree| !worktree.current && !worktree.locked)
                        .map(|worktree| worktree.path.display().to_string())
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                git.repository_secondary_input.clear();
                git.repository_selected_source = None;
                git.repository_selected_source_label = None;
                git.repository_selected_source_worktree = None;
                git.repository_selected_target = None;
                git.repository_merge_cleanup_source = false;
                git.repository_selector_role = crate::git::GitBranchSelectorRole::Source;
                git.branch_filter_query.clear();
                git.branch_scroll_y = 0.0;
                git.merge_preview_pending = false;
                git.merge_preview = None;
                git.merge_preview_error = None;
                if matches!(kind, crate::git::GitRepositoryDialogKind::MergeBranch) {
                    git.repository_selected_target = snapshot.current_branch().map(str::to_owned);
                    git.repository_selected_source = snapshot
                        .branches
                        .iter()
                        .find(|branch| Some(branch.as_str()) != snapshot.current_branch())
                        .cloned();
                } else if matches!(
                    kind,
                    crate::git::GitRepositoryDialogKind::DeleteMergedBranch
                ) {
                    git.repository_selected_source = snapshot
                        .branches
                        .iter()
                        .find(|branch| branch.as_str() != snapshot.branch)
                        .cloned();
                }
                self.capture_focus_target(FocusTarget::Dialog);
                if matches!(
                    kind,
                    crate::git::GitRepositoryDialogKind::MergeBranch
                        | crate::git::GitRepositoryDialogKind::DeleteMergedBranch
                ) {
                    let filter = self.schedule_git_branch_filter();
                    if matches!(kind, crate::git::GitRepositoryDialogKind::MergeBranch) {
                        return Task::batch([filter, self.schedule_git_merge_preview()]);
                    }
                    return filter;
                }
            }
            WorkbenchMessage::GitRepositoryDialogCancelled => {
                let git = &mut self.routed_inspector_mut().git;
                git.repository_dialog = None;
                git.repository_primary_input.clear();
                git.repository_secondary_input.clear();
                git.repository_selected_source = None;
                git.repository_selected_source_label = None;
                git.repository_selected_source_worktree = None;
                git.repository_selected_target = None;
                git.repository_merge_cleanup_source = false;
                git.branch_filter_query.clear();
                git.merge_preview_pending = false;
                git.merge_preview = None;
                git.merge_preview_error = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitRepositoryPrimaryInputChanged(value) => {
                let kind = self.routed_inspector().git.repository_dialog;
                let uses_branch_filter = matches!(
                    kind,
                    Some(crate::git::GitRepositoryDialogKind::DeleteMergedBranch)
                );
                let git = &mut self.routed_inspector_mut().git;
                git.repository_primary_input = value.clone();
                if uses_branch_filter {
                    git.branch_filter_query = value;
                    git.branch_scroll_y = 0.0;
                }
                self.capture_focus_target(FocusTarget::Dialog);
                if uses_branch_filter {
                    return self.schedule_git_branch_filter();
                }
            }
            WorkbenchMessage::GitRepositorySecondaryInputChanged(value) => {
                let is_worktree = matches!(
                    self.routed_inspector().git.repository_dialog,
                    Some(crate::git::GitRepositoryDialogKind::CreateWorktree)
                );
                let git = &mut self.routed_inspector_mut().git;
                git.repository_secondary_input = value.clone();
                if is_worktree {
                    git.branch_filter_query = value;
                    git.branch_scroll_y = 0.0;
                }
                self.capture_focus_target(FocusTarget::Dialog);
                if is_worktree {
                    return self.schedule_git_branch_filter();
                }
            }
            WorkbenchMessage::GitRepositoryBranchSelectorActivated(role) => {
                let git = &mut self.routed_inspector_mut().git;
                git.repository_selector_role = role;
                git.branch_filter_query.clear();
                git.branch_scroll_y = 0.0;
                self.capture_focus_target(FocusTarget::Dialog);
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitRepositoryBranchQueryChanged(value) => {
                let git = &mut self.routed_inspector_mut().git;
                git.branch_filter_query = value;
                git.branch_scroll_y = 0.0;
                self.capture_focus_target(FocusTarget::Dialog);
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitMergeBranchesSwapped => {
                if self
                    .routed_inspector()
                    .git
                    .repository_selected_source_worktree
                    .is_some()
                {
                    self.capture_focus_target(FocusTarget::Dialog);
                    return Task::none();
                }
                let git = &mut self.routed_inspector_mut().git;
                std::mem::swap(
                    &mut git.repository_selected_source,
                    &mut git.repository_selected_target,
                );
                git.repository_selected_source_label = None;
                git.repository_merge_cleanup_source = false;
                git.branch_filter_query.clear();
                git.branch_scroll_y = 0.0;
                self.capture_focus_target(FocusTarget::Dialog);
                return Task::batch([
                    self.schedule_git_branch_filter(),
                    self.schedule_git_merge_preview(),
                ]);
            }
            WorkbenchMessage::GitMergeCleanupSourceToggled(enabled) => {
                self.routed_inspector_mut()
                    .git
                    .repository_merge_cleanup_source = enabled;
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitTrackingSwitchToggled(enabled) => {
                self.routed_inspector_mut()
                    .git
                    .repository_switch_after_creation = enabled;
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitRepositoryBranchChosen(branch) => {
                let kind = self.routed_inspector().git.repository_dialog;
                let git = &mut self.routed_inspector_mut().git;
                if matches!(
                    kind,
                    Some(crate::git::GitRepositoryDialogKind::CreateWorktree)
                ) {
                    git.repository_secondary_input = branch.clone();
                } else if matches!(kind, Some(crate::git::GitRepositoryDialogKind::MergeBranch)) {
                    match git.repository_selector_role {
                        crate::git::GitBranchSelectorRole::Source => {
                            git.repository_selected_source = Some(branch.clone());
                            git.repository_selected_source_label = None;
                            git.repository_selected_source_worktree = None;
                            git.repository_merge_cleanup_source = false;
                        }
                        crate::git::GitBranchSelectorRole::Target => {
                            git.repository_selected_target = Some(branch.clone());
                        }
                    }
                } else if matches!(
                    kind,
                    Some(crate::git::GitRepositoryDialogKind::DeleteMergedBranch)
                ) {
                    git.repository_selected_source = Some(branch.clone());
                } else {
                    git.repository_primary_input = branch.clone();
                }
                git.branch_filter_query.clear();
                git.branch_scroll_y = 0.0;
                self.capture_focus_target(FocusTarget::Dialog);
                if matches!(kind, Some(crate::git::GitRepositoryDialogKind::MergeBranch)) {
                    return Task::batch([
                        self.schedule_git_branch_filter(),
                        self.schedule_git_merge_preview(),
                    ]);
                }
                return self.schedule_git_branch_filter();
            }
            WorkbenchMessage::GitRepositoryDetachedWorktreeChosen(path, oid) => {
                let short_oid = oid.chars().take(8).collect::<String>();
                let label = format!("Detached {short_oid} · {}", compact_worktree_path(&path));
                let git = &mut self.routed_inspector_mut().git;
                git.repository_selected_source = Some(oid);
                git.repository_selected_source_label = Some(label);
                git.repository_selected_source_worktree = Some(path);
                git.repository_merge_cleanup_source = false;
                git.branch_filter_query.clear();
                git.branch_scroll_y = 0.0;
                self.capture_focus_target(FocusTarget::Dialog);
                return Task::batch([
                    self.schedule_git_branch_filter(),
                    self.schedule_git_merge_preview(),
                ]);
            }
            WorkbenchMessage::GitRepositoryWorktreeChosen(path) => {
                self.routed_inspector_mut().git.repository_primary_input =
                    path.display().to_string();
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitWorktreeOpenRequested(root) => {
                self.routed_inspector_mut().git.show_branch_switcher = false;
                self.focus_routed_utility();
                return self.open_project(root, true);
            }
            WorkbenchMessage::GitMergePreviewCompleted(generation, source, target, result) => {
                let git = &mut self.routed_inspector_mut().git;
                if git.merge_preview_generation != generation
                    || git.repository_selected_source.as_deref() != Some(source.as_str())
                    || git.repository_selected_target.as_deref() != Some(target.as_str())
                {
                    return Task::none();
                }
                git.merge_preview_pending = false;
                match result {
                    Ok(preview) => {
                        git.merge_preview = Some(preview);
                        git.merge_preview_error = None;
                    }
                    Err(error) => {
                        git.merge_preview = None;
                        git.merge_preview_error = Some(error.user_message());
                    }
                }
            }
            WorkbenchMessage::GitCatalogGroupToggled(group) => {
                self.routed_inspector_mut().git.toggle_catalog_group(group);
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitCatalogPathGroupToggled(key) => {
                self.routed_inspector_mut().git.toggle_path_group(key);
                self.focus_routed_utility();
            }
            WorkbenchMessage::GitMutationRequested(mutation) => {
                if let crate::git::GitMutation::Repository(
                    crate::git::GitRepositoryMutation::Branch(
                        crate::git::GitBranchMutation::Merge(request),
                    ),
                ) = &mutation
                    && request.cleanup == crate::git::GitMergeCleanup::RemoveSourceWorktree
                    && let Some(path) = request.source.worktree.as_ref()
                {
                    let destination = path.canonicalize().unwrap_or_else(|_| path.clone());
                    if self.workbench.projects.iter().any(|project| {
                        project
                            .root()
                            .canonicalize()
                            .unwrap_or_else(|_| project.root().to_path_buf())
                            == destination
                    }) {
                        self.notify(
                            "Close the detached worktree project and its live tabs before removing it after the merge.",
                            NotificationKind::Info,
                        );
                        return Task::none();
                    }
                }
                if let crate::git::GitMutation::Repository(
                    crate::git::GitRepositoryMutation::Worktree(
                        crate::git::GitWorktreeMutation::RemoveClean { path },
                    ),
                ) = &mutation
                {
                    let destination = if path.is_absolute() {
                        path.clone()
                    } else {
                        self.active_project()
                            .git_root()
                            .and_then(Path::parent)
                            .unwrap_or_else(|| self.active_project().root())
                            .join(path)
                    };
                    let destination = destination.canonicalize().unwrap_or(destination);
                    if self.workbench.projects.iter().any(|project| {
                        project
                            .root()
                            .canonicalize()
                            .unwrap_or_else(|_| project.root().to_path_buf())
                            == destination
                    }) {
                        self.notify(
                            "Close the linked worktree project and its live tabs before removing it.",
                            NotificationKind::Info,
                        );
                        return Task::none();
                    }
                }
                self.promote_inspector_utility_preview();
                return self.perform_git_mutation(mutation);
            }
            WorkbenchMessage::GitMutationCompleted(result) => {
                let crate::git::GitMutationResult {
                    scope,
                    mutation,
                    result,
                    path_presentation,
                } = result;
                let project_id = scope.project_id;
                let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|project| project.id == project_id)
                else {
                    return Task::none();
                };
                if !project.accepts_generation(scope.repository_generation)
                    || project.inspector_at(scope.inspector).is_none()
                {
                    project.git_repository_mut().finish_mutation(scope);
                    return Task::none();
                }
                let succeeded = result.is_ok();
                let stale = result
                    .as_ref()
                    .is_err_and(|error| error.kind == crate::git::GitBackendErrorKind::Stale);
                let cancelled = result
                    .as_ref()
                    .is_err_and(|error| error.kind == crate::git::GitBackendErrorKind::Cancelled);
                let repository_mutation =
                    matches!(mutation, crate::git::GitMutation::Repository(_));
                let remote_mutation = matches!(
                    &mutation,
                    crate::git::GitMutation::Repository(crate::git::GitRepositoryMutation::Remote(
                        _
                    ))
                );
                let fetch_mutation = matches!(
                    &mutation,
                    crate::git::GitMutation::Repository(crate::git::GitRepositoryMutation::Remote(
                        crate::git::GitRemoteMutation::Fetch(_)
                    ))
                );
                let merge_mutation = matches!(
                    &mutation,
                    crate::git::GitMutation::Repository(crate::git::GitRepositoryMutation::Branch(
                        crate::git::GitBranchMutation::Merge(_)
                            | crate::git::GitBranchMutation::ContinueMerge
                    ))
                );
                let mut local_apply = None;
                let mut refresh_needed = false;
                let (message, kind) = match result {
                    Ok(outcome) => {
                        let merge_conflicted =
                            matches!(outcome, crate::git::GitOperationOutcome::MergeConflicted(_));
                        let first_conflict = match &outcome {
                            crate::git::GitOperationOutcome::MergeConflicted(state) => {
                                state.conflicts.first().cloned()
                            }
                            crate::git::GitOperationOutcome::NoChange
                            | crate::git::GitOperationOutcome::Changed => None,
                        };
                        let message = match &outcome {
                            crate::git::GitOperationOutcome::NoChange => {
                                "The selected source is already integrated into the target."
                                    .to_owned()
                            }
                            crate::git::GitOperationOutcome::Changed => mutation.success_message(),
                            crate::git::GitOperationOutcome::MergeConflicted(state) => format!(
                                "Merge paused on {} with {} unresolved conflict{}.",
                                state.target,
                                state.conflicts.len(),
                                if state.conflicts.len() == 1 { "" } else { "s" }
                            ),
                        };
                        if let Some(project) = self
                            .workbench
                            .projects
                            .iter_mut()
                            .find(|project| project.id == project_id)
                        {
                            let feed_scroll_y = project
                                .inspector_at(scope.inspector)
                                .map(|inspector| inspector.git.feed_scroll_y)
                                .unwrap_or_default();
                            let repository = project.git_repository_mut();
                            repository.finish_mutation(scope);
                            if fetch_mutation {
                                repository.record_successful_fetch();
                            }
                            repository.error = None;
                            repository.merge_state = match &outcome {
                                crate::git::GitOperationOutcome::MergeConflicted(state) => {
                                    Some(state.clone())
                                }
                                _ if merge_mutation
                                    || matches!(
                                        mutation,
                                        crate::git::GitMutation::Repository(
                                            crate::git::GitRepositoryMutation::Branch(
                                                crate::git::GitBranchMutation::AbortMerge
                                            )
                                        )
                                    ) =>
                                {
                                    None
                                }
                                _ => repository.merge_state.clone(),
                            };
                            if let crate::git::GitMutation::Conflict(
                                crate::git::GitConflictMutation::Keep { path, .. }
                                | crate::git::GitConflictMutation::MarkResolved { path },
                            ) = &mutation
                            {
                                repository.mark_merge_path_resolved(path);
                            }
                            repository.prepare_mutation_refresh(&mutation, feed_scroll_y);
                            match path_presentation {
                                Some(Ok(presentation)) => {
                                    local_apply =
                                        Some(repository.apply_path_presentation(presentation));
                                }
                                Some(Err(_)) | None => {
                                    refresh_needed = true;
                                }
                            }
                            if let crate::git::GitMutation::Repository(
                                crate::git::GitRepositoryMutation::Branch(branch_mutation),
                            ) = &mutation
                            {
                                let branch = match branch_mutation {
                                    crate::git::GitBranchMutation::Create {
                                        name,
                                        switch_after_creation: true,
                                        ..
                                    }
                                    | crate::git::GitBranchMutation::Switch { name }
                                    | crate::git::GitBranchMutation::Rename {
                                        new_name: name,
                                        ..
                                    } => Some(name.clone()),
                                    _ => None,
                                };
                                let renamed_from = match branch_mutation {
                                    crate::git::GitBranchMutation::Rename {
                                        current_name, ..
                                    } => Some(current_name.clone()),
                                    _ => None,
                                };
                                let git = &mut project
                                    .inspector_at_mut(scope.inspector)
                                    .expect("validated Inspector scope must remain live")
                                    .git;
                                git.show_branch_switcher = false;
                                git.branch_filter_query.clear();
                                git.branch_dialog_open = false;
                                git.branch_start_point.clear();
                                git.repository_dialog = None;
                                git.repository_primary_input.clear();
                                git.repository_secondary_input.clear();
                                git.repository_selected_source = None;
                                git.repository_selected_source_label = None;
                                git.repository_selected_source_worktree = None;
                                git.repository_selected_target = None;
                                git.repository_merge_cleanup_source = false;
                                git.branch_filter_query.clear();
                                git.merge_preview_pending = false;
                                git.merge_preview = None;
                                git.merge_preview_error = None;
                                if let Some(renamed_from) = renamed_from {
                                    git.recent_branches.retain(|recent| recent != &renamed_from);
                                }
                                if let Some(branch) = branch {
                                    git.recent_branches.retain(|recent| recent != &branch);
                                    git.recent_branches.insert(0, branch);
                                    git.recent_branches.truncate(5);
                                }
                                if merge_conflicted {
                                    git.select_first_conflict_after_refresh = true;
                                    if let Some(path) = first_conflict {
                                        git.select_and_expand_conflict(path);
                                    }
                                }
                            } else if matches!(mutation, crate::git::GitMutation::Repository(_)) {
                                let git = &mut project
                                    .inspector_at_mut(scope.inspector)
                                    .expect("validated Inspector scope must remain live")
                                    .git;
                                git.show_remote_selector = false;
                                git.remote_filter_query.clear();
                                git.repository_dialog = None;
                                git.repository_primary_input.clear();
                                git.repository_secondary_input.clear();
                                git.repository_selected_source = None;
                                git.repository_selected_source_label = None;
                                git.repository_selected_source_worktree = None;
                                git.repository_selected_target = None;
                                git.repository_merge_cleanup_source = false;
                                git.branch_filter_query.clear();
                                git.merge_preview_pending = false;
                                git.merge_preview = None;
                                git.merge_preview_error = None;
                            }
                            if matches!(mutation, crate::git::GitMutation::Commit(_)) {
                                let git = &mut project
                                    .inspector_at_mut(scope.inspector)
                                    .expect("validated Inspector scope must remain live")
                                    .git;
                                git.commit_draft = crate::git::GitCommitDraft::default();
                                git.commit_modal_open = false;
                                self.shell.git_commit_body_editor =
                                    iced::widget::text_editor::Content::new();
                            }
                        }
                        (message, NotificationKind::Info)
                    }
                    Err(error) => {
                        let status_summary = error.summary.clone();
                        let error_message = error.user_message();
                        if let Some(project) = self
                            .workbench
                            .projects
                            .iter_mut()
                            .find(|project| project.id == project_id)
                        {
                            let feed_scroll_y = project
                                .inspector_at(scope.inspector)
                                .map(|inspector| inspector.git.feed_scroll_y)
                                .unwrap_or_default();
                            let repository = project.git_repository_mut();
                            repository.finish_mutation(scope);
                            repository.error = (!cancelled).then_some(status_summary);
                            if !cancelled && (stale || repository_mutation) {
                                repository.prepare_mutation_refresh(&mutation, feed_scroll_y);
                                refresh_needed = true;
                            }
                            if merge_mutation {
                                let git = &mut project
                                    .inspector_at_mut(scope.inspector)
                                    .expect("validated Inspector scope must remain live")
                                    .git;
                                git.select_first_conflict_after_refresh = true;
                            }
                        }
                        (
                            error_message,
                            if cancelled {
                                NotificationKind::Info
                            } else {
                                NotificationKind::Error
                            },
                        )
                    }
                };
                if !remote_mutation || (!succeeded && !cancelled) {
                    self.notify(message, kind);
                }
                self.mark_persistence();
                if let Some(apply_result) = local_apply {
                    let Some(project) = self
                        .workbench
                        .projects
                        .iter_mut()
                        .find(|project| project.id == project_id)
                    else {
                        return Task::none();
                    };
                    let expanded =
                        project.reconcile_git_catalog_presentation(apply_result.completed);
                    project.git_repository_mut().queue_stats(expanded);
                    sync_git_annotations(project);
                    let anchor_task = apply_result.anchor.map_or_else(Task::none, |anchor| {
                        iced::widget::operation::scroll_to(
                            "git-working-tree-feed",
                            iced::widget::operation::AbsoluteOffset {
                                x: 0.0,
                                y: anchor.absolute_scroll_y,
                            },
                        )
                    });
                    let generation = project.inspector_context_generation();
                    return Task::batch([
                        anchor_task,
                        self.schedule_git_enrichment(project_id, generation),
                    ]);
                }
                if (succeeded || stale || repository_mutation) && refresh_needed {
                    return self.refresh_git(project_id);
                }
            }
            WorkbenchMessage::GitActionRequested(action) => {
                self.promote_inspector_utility_preview();
                if matches!(&action, GitAction::CheckoutBranch { .. }) {
                    let git = &mut self.routed_inspector_mut().git;
                    git.show_branch_switcher = false;
                    git.branch_filter_query.clear();
                }
                return self.perform_git_action(action);
            }
            WorkbenchMessage::GitActionCompleted(scope, generation, result) => {
                let project_id = scope.project_id;
                if !self.workbench.projects.iter().any(|project| {
                    project.id == project_id
                        && project.accepts_generation(generation)
                        && project.inspector_at(scope).is_some()
                }) {
                    return Task::none();
                }
                let action = result.action;
                let (message, kind) = match result.result {
                    Ok(message) => {
                        if let Some(project) = self
                            .workbench
                            .projects
                            .iter_mut()
                            .find(|project| project.id == project_id)
                        {
                            let repository = project.git_repository_mut();
                            repository.error = None;
                            repository.prepare_action_refresh(&action);
                            if matches!(action, GitAction::CreateBranch { .. }) {
                                let inspector = project
                                    .inspector_at_mut(scope)
                                    .expect("validated Inspector scope must remain live");
                                inspector.git.branch_input.clear();
                                inspector.git.branch_filter_query.clear();
                                inspector.git.branch_dialog_open = false;
                                inspector.git.show_branch_switcher = false;
                            }
                        }
                        (message, NotificationKind::Info)
                    }
                    Err(error) => {
                        if let Some(project) = self
                            .workbench
                            .projects
                            .iter_mut()
                            .find(|project| project.id == project_id)
                        {
                            project.git_repository_mut().pending_action = None;
                            project.git_repository_mut().error = Some(error.clone());
                        }
                        (error, NotificationKind::Error)
                    }
                };
                self.notify(message, kind);
                self.mark_persistence();
                return self.refresh_git(project_id);
            }
            WorkbenchMessage::GitConfirmationRequested(confirmation) => {
                self.close_quick_open();
                self.close_command_palette();
                self.routed_inspector_mut().git.show_repository_more = false;
                let inspector = self
                    .focus
                    .dispatch_inspector_scope()
                    .unwrap_or_else(|| self.active_project().inspector_scope());
                if let Some(scope) = self.git_mutation_scope(inspector) {
                    self.routed_inspector_mut().git.pending_confirmation =
                        Some(crate::git::GitPendingConfirmation {
                            scope,
                            confirmation,
                        });
                }
                self.capture_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::GitConfirmationConfirmed => {
                let confirmation = self.routed_inspector_mut().git.pending_confirmation.take();
                self.dismiss_focus_target(FocusTarget::Dialog);
                if let Some(pending) = confirmation {
                    let current = self.git_mutation_scope(pending.scope.inspector);
                    if current != Some(pending.scope) {
                        self.notify(
                            "The repository changed while confirmation was open. Refresh and try again.",
                            NotificationKind::Info,
                        );
                        return self.refresh_git(pending.scope.project_id);
                    }
                    return self.perform_git_mutation(pending.confirmation.mutation());
                }
            }
            WorkbenchMessage::GitConfirmationCancelled => {
                self.routed_inspector_mut().git.pending_confirmation = None;
                self.dismiss_focus_target(FocusTarget::Dialog);
            }
            WorkbenchMessage::PersistTick => self.persist_if_due(),
        }
        Task::none()
    }

    fn restart_after_product_migration(&mut self) -> Task<Message> {
        match std::env::current_exe()
            .and_then(|executable| std::process::Command::new(executable).spawn().map(|_| ()))
        {
            Ok(()) => iced::exit(),
            Err(error) => {
                self.shell.product_migration_failure = Some(persistence::ProductMigrationFailure {
                    message: format!(
                        "Migration completed, but the application could not relaunch automatically: {error}. Quit and reopen the application."
                    ),
                });
                Task::none()
            }
        }
    }
}

#[cfg(test)]
#[test]
fn paste_review_respects_preferences_and_always_flags_control_sequences() {
    assert!(!paste_needs_review("cargo test", true));
    for value in ["a\nb", "x\r", "x\ty"] {
        assert!(paste_needs_review(value, true));
        assert!(!paste_needs_review(value, false));
    }
    assert!(paste_needs_review("\x1b", false));
}
