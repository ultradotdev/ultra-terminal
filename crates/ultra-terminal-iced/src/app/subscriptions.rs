use super::*;

fn captured_semantic_keyboard_event(
    event: iced::Event,
    status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    match (event, status) {
        (iced::Event::Keyboard(event), event::Status::Captured) => Some(Message::Keyboard(event)),
        _ => None,
    }
}

impl App {
    pub(in crate::app) fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            keyboard::listen().map(Message::Keyboard),
            self.window.subscription(),
            self.shell.subscription(),
            self.capture.subscription(),
        ];
        #[cfg(target_os = "macos")]
        {
            subscriptions.push(
                crate::macos_window::native_menu_command_subscription()
                    .map(Message::NativeMenuCommandRequested),
            );
            subscriptions.push(
                crate::preview_bridge::preview_native_event_subscription()
                    .map(Message::PreviewNativeEvent),
            );
        }
        if matches!(
            self.focus.address().target,
            FocusTarget::Terminal
                | FocusTarget::Agent
                | FocusTarget::QuickOpen
                | FocusTarget::ProjectPicker
                | FocusTarget::CommandPalette
                | FocusTarget::LanguageSelector
        ) || (self.focus.address().target == FocusTarget::Preferences
            && self.preferences.recording_command.is_some())
        {
            subscriptions.push(event::listen_with(captured_semantic_keyboard_event));
        }
        if !self.launch_mode.is_fixture()
            && self.config.crash_recovery
            && !self.paths.persistence_blocked
            && self.has_dirty_files()
        {
            subscriptions
                .push(iced::time::every(Duration::from_secs(2)).map(|_| Message::RecoveryTick));
        }
        if self.capture.latency.is_some() {
            subscriptions
                .push(time::every(Duration::from_millis(300)).map(|_| Message::LatencyTick));
        }
        let git_safety_probe = self.active_project().inspector_placement().intent
            == InspectorIntent::Open
            && self.routed_inspector().mode == InspectorMode::Git
            && self.active_project().git_root().is_some()
            && self
                .active_project()
                .git_repository()
                .pending_action
                .is_none();
        // The Core Animation caret blinks without Iced messages or Metal
        // frames; the tick is only needed while Metal owns the caret.
        let native_caret_blinks = self.native_caret_allowed() && crate::native_caret::owns_blink();
        subscriptions.push(
            crate::native_caret::ownership_subscription().map(|()| Message::NativeCaretChanged),
        );
        let cursor_blink = self
            .focused_terminal_tab_scope()
            .and_then(|scope| self.terminal_interaction(scope))
            .or_else(|| {
                self.focused_agent_tab_scope()
                    .and_then(|scope| self.agent_interaction(scope))
            })
            .is_some_and(|interaction| {
                should_subscribe_terminal_blink(
                    self.window.focused,
                    interaction.cursor_blink
                        && !self.workbench.cursor_blink_resting
                        && !native_caret_blinks,
                    interaction.text_blink,
                )
            });
        // The code editor's caret blinks from the same rested tick, so an
        // idle editor also stops rendering frames.
        let editor_caret_blink = self
            .focus
            .editor_scope()
            .filter(|_| self.window.focused && !self.workbench.cursor_blink_resting);
        subscriptions.push(
            self.workbench
                .subscription(controllers::workbench::WorkbenchSubscriptionPolicy {
                    inspector_utility_reveal: self
                        .inspector_utility_reveal_state()
                        .needs_tick()
                        .then(|| self.active_project().inspector_scope()),
                    agent_sessions_visible: (self.routed_inspector().mode
                        == InspectorMode::AgentSessions)
                        .then(|| self.active_project().inspector_scope()),
                    git_safety_probe,
                    cursor_blink,
                    editor_caret_blink,
                }),
        );
        Subscription::batch(subscriptions)
    }

    /// Whether the focused terminal's caret may be painted by the
    /// Core Animation layer (`crate::native_caret`).
    ///
    /// The layer sits above all Metal content, so it is only used while no
    /// modal, drawer, drag preview or foreground surface can be painted over
    /// the terminal. Toasts and Iced overlays are handled geometrically by
    /// `native_caret::occlude`. Fixture and capture modes keep the Metal
    /// caret so screenshots include it.
    pub(in crate::app) fn native_caret_allowed(&self) -> bool {
        if self.workbench.terminal_find.is_some()
            || !crate::native_caret::available()
            || !self.window.focused
            || self.launch_mode.is_fixture()
            || self.shell.active_foreground().is_some()
            || self.workbench.preview_grid.is_some()
        {
            return false;
        }
        let live_size = self.workbench.live_frame_size.get();
        self.modal_overlay_view().is_none()
            && self.shell_overlay_view_at_size(live_size).is_none()
            && self
                .inspector_utility_overlay_view_at_size(live_size)
                .is_none()
            && self.pane_tab_drag_overlay_view(live_size).is_none()
            && self.pane_split_drag_overlay_view().is_none()
            && self.split_drag_overlay_view().is_none()
    }

    /// Leaves the focused editor's caret steadily visible while blinking
    /// rests (idle or window unfocused).
    pub(in crate::app) fn rest_editor_caret(&mut self) {
        if let Some(scope) = self.focus.editor_scope()
            && let Some(view) = self.active_project_mut().editor_view_mut_at(scope)
        {
            view.surface.rest_caret();
        }
    }

    /// Restarts the cursor blink rest timer after keyboard or focus activity.
    pub(in crate::app) fn wake_cursor_blink(&mut self) {
        self.workbench.cursor_blink_activity_at = Instant::now();
        if self.workbench.cursor_blink_resting {
            self.workbench.cursor_blink_resting = false;
            self.workbench.cursor_visible = true;
        }
    }

    pub(in crate::app) fn handle_keyboard(&mut self, event: keyboard::Event) -> Task<Message> {
        if matches!(event, keyboard::Event::KeyPressed { .. }) {
            self.wake_cursor_blink();
        }
        if let keyboard::Event::ModifiersChanged(modifiers) = &event {
            self.workbench.keyboard_modifiers = *modifiers;
            return Task::none();
        }
        if let keyboard::Event::KeyReleased {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
        } = &event
        {
            self.workbench.keyboard_modifiers = *modifiers;
            let key_id = terminal_key_identity(*physical_key);
            if self.workbench.host_owned_key_presses.remove(&key_id) {
                return Task::none();
            }
            let Some(origin) = self
                .workbench
                .forwarded_terminal_key_presses
                .remove(&key_id)
            else {
                return Task::none();
            };
            if let Some(input) = terminal_input::translate_key_event(
                key,
                modified_key,
                *physical_key,
                *location,
                *modifiers,
                None,
                ultra_terminal_core::TerminalKeyEventKind::Release,
            ) {
                match origin {
                    PtyTabScope::Terminal(scope) => self.send_terminal(scope, input),
                    PtyTabScope::Agent(scope) => self.send_agent(scope, input),
                }
            }
            return Task::none();
        }
        let keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
            text,
            repeat,
        } = event
        else {
            return Task::none();
        };
        self.workbench.keyboard_modifiers = modifiers;
        if self.shell.tour.is_some() {
            if !repeat && let Some(action) = tour::key_action(&key, modifiers) {
                self.advance_tour(action);
            }
            return Task::none();
        }
        if self.workbench.terminal_find.is_some() {
            use terminal_tools::Action;
            let action = match key.as_ref() {
                keyboard::Key::Named(keyboard::key::Named::Escape) => Action::Close,
                keyboard::Key::Named(keyboard::key::Named::Enter) => {
                    Action::Step(modifiers.shift())
                }
                keyboard::Key::Character("g") if modifiers.command() => {
                    Action::Step(modifiers.shift())
                }
                keyboard::Key::Character("f") if modifiers.command() => {
                    return self.open_terminal_find();
                }
                keyboard::Key::Character("q") if modifiers.command() => {
                    return self.update(self.command_message("application.quit"));
                }
                _ => return Task::none(),
            };
            return self.update_terminal_find(action);
        }
        if let Some(command) = self.preferences.recording_command {
            if matches!(
                key.as_ref(),
                keyboard::Key::Named(keyboard::key::Named::Escape)
            ) {
                return self.update(Message::KeybindingRecordingCancelled);
            }
            if self.preferences.pending_shortcut.is_some() {
                return Task::none();
            }
            if repeat {
                return Task::none();
            }
            let Some(shortcut) = shortcut_from_event(&key, modifiers) else {
                self.preferences.shortcut_error =
                    Some("Press one observable key with any modifiers".into());
                return Task::none();
            };
            self.workbench
                .host_owned_key_presses
                .insert(terminal_key_identity(physical_key));
            self.preferences.shortcut_error = None;
            if shortcut_requires_interception_warning(&shortcut) {
                self.preferences.pending_shortcut = Some((command, shortcut));
                return Task::none();
            }
            return self.apply_settings_patch(SettingsPatch::Shortcut(command, Some(shortcut)));
        }
        if self.focus.address().target == FocusTarget::LanguageSelector {
            let address = self.focus.address();
            let Some(pane) = address.scope else {
                return Task::none();
            };
            let Some(view_id) = address.editor_view_id else {
                return Task::none();
            };
            let scope = EditorViewScope {
                project_id: pane.project_id,
                pane_id: pane.pane_id,
                view_id,
            };
            let action = match key.as_ref() {
                keyboard::Key::Named(keyboard::key::Named::ArrowDown) => {
                    Some(EditorViewMessage::MoveLanguageSelection(1))
                }
                keyboard::Key::Named(keyboard::key::Named::ArrowUp) => {
                    Some(EditorViewMessage::MoveLanguageSelection(-1))
                }
                keyboard::Key::Named(keyboard::key::Named::Home) => {
                    Some(EditorViewMessage::LanguageSelectionBoundary(false))
                }
                keyboard::Key::Named(keyboard::key::Named::End) => {
                    Some(EditorViewMessage::LanguageSelectionBoundary(true))
                }
                keyboard::Key::Named(keyboard::key::Named::Enter) => {
                    Some(EditorViewMessage::SubmitLanguageSelection)
                }
                keyboard::Key::Named(keyboard::key::Named::Escape) => {
                    Some(EditorViewMessage::DismissLanguageSelector)
                }
                _ => None,
            };
            if let Some(action) = action {
                return self.update(Message::EditorViewScoped(scope, Box::new(action)));
            }
        }
        if self.shell.state.project_picker.open {
            match key.as_ref() {
                keyboard::Key::Named(keyboard::key::Named::ArrowDown) => {
                    return self.move_project_picker_selection(1);
                }
                keyboard::Key::Named(keyboard::key::Named::ArrowUp) => {
                    return self.move_project_picker_selection(-1);
                }
                keyboard::Key::Named(keyboard::key::Named::Home) => {
                    return self.update(Message::ProjectPickerSelectionBoundary(false));
                }
                keyboard::Key::Named(keyboard::key::Named::End) => {
                    return self.update(Message::ProjectPickerSelectionBoundary(true));
                }
                keyboard::Key::Named(keyboard::key::Named::Enter) => {
                    return self.update(Message::ProjectPickerSubmitted);
                }
                _ => {}
            }
        }
        if self.routed_inspector().files.quick_open_visible {
            match quick_open_key_action(&key) {
                Some(QuickOpenKeyAction::Next) => {
                    return self.move_quick_open_selection(1);
                }
                Some(QuickOpenKeyAction::Previous) => {
                    return self.move_quick_open_selection(-1);
                }
                Some(QuickOpenKeyAction::First) => {
                    return self.move_quick_open_selection_to_boundary(false);
                }
                Some(QuickOpenKeyAction::Last) => {
                    return self.move_quick_open_selection_to_boundary(true);
                }
                Some(QuickOpenKeyAction::Open) => {
                    return self.update(Message::QuickOpenSubmitted);
                }
                None => {}
            }
        }
        if self.shell.state.command_palette_open {
            match key.as_ref() {
                keyboard::Key::Named(keyboard::key::Named::ArrowDown) => {
                    return self.move_command_palette_selection(1);
                }
                keyboard::Key::Named(keyboard::key::Named::ArrowUp) => {
                    return self.move_command_palette_selection(-1);
                }
                keyboard::Key::Named(keyboard::key::Named::Home) => {
                    return self.update(Message::CommandPaletteSelectionBoundary(false));
                }
                keyboard::Key::Named(keyboard::key::Named::End) => {
                    return self.update(Message::CommandPaletteSelectionBoundary(true));
                }
                keyboard::Key::Named(keyboard::key::Named::Enter) => {
                    return self.update(Message::CommandPaletteSubmitted);
                }
                _ => {}
            }
        }
        if let Some(OverlayState::Project(id)) = self.shell.state.open_overlay {
            let named = match key.as_ref() {
                keyboard::Key::Named(named) => Some(named),
                _ => None,
            };
            match named {
                Some(keyboard::key::Named::ArrowDown) => {
                    self.shell.state.project_menu_focus =
                        (self.shell.state.project_menu_focus + 1) % ProjectRowMenu::ACTION_COUNT;
                    return Task::none();
                }
                Some(keyboard::key::Named::ArrowUp) => {
                    self.shell.state.project_menu_focus =
                        (self.shell.state.project_menu_focus + ProjectRowMenu::ACTION_COUNT - 1)
                            % ProjectRowMenu::ACTION_COUNT;
                    return Task::none();
                }
                Some(keyboard::key::Named::Home) => {
                    self.shell.state.project_menu_focus = 0;
                    return Task::none();
                }
                Some(keyboard::key::Named::End) => {
                    self.shell.state.project_menu_focus = ProjectRowMenu::ACTION_COUNT - 1;
                    return Task::none();
                }
                Some(keyboard::key::Named::Enter | keyboard::key::Named::Space) => {
                    return self.update(ProjectRowMenu::action(
                        id,
                        self.shell.state.project_menu_focus,
                    ));
                }
                Some(keyboard::key::Named::Tab) => {
                    self.dismiss_open_overlay();
                    return Task::none();
                }
                _ => {}
            }
        }
        if matches!(
            key.as_ref(),
            keyboard::Key::Named(keyboard::key::Named::Escape)
        ) {
            if self.workbench.pane_tab_drag.is_some() {
                self.cancel_general_tab_drag();
                return Task::none();
            }
            if self.workbench.pane_split_drag.is_some() {
                self.cancel_general_pane_resize();
                return Task::none();
            }
            if let Some(cancel) = self.dialog_cancel_message() {
                return self.update(cancel);
            }
            if self.routed_inspector().files.quick_open_visible {
                self.routed_inspector_mut().files.quick_open_visible = false;
                self.routed_inspector_mut().files.quick_open_query.clear();
                self.routed_inspector_mut().files.quick_open_results.clear();
                self.routed_inspector_mut()
                    .files
                    .reset_quick_open_selection();
                self.dismiss_focus_target(FocusTarget::QuickOpen);
                return Task::none();
            }
            if self.shell.state.command_palette_open {
                self.close_command_palette();
                return Task::none();
            }
            if self.shell.state.project_picker.open {
                self.close_project_picker();
                return Task::none();
            }
            if self.focus.address().target == FocusTarget::InspectorUtility
                && self.inspector_utility_layout().presentation
                    == InspectorUtilityPresentation::WorkspaceOverlay
                && self.inspector_utility_is_persistently_visible()
            {
                self.hide_inspector_utility(true);
                return Task::none();
            }
            if self.inspector_utility_reveal_state().reveal().is_open() {
                self.dismiss_inspector_utility(true);
                return Task::none();
            }
            let terminal_scope = self.resolved_primary_pane_scope();
            if self
                .active_project()
                .general_at(terminal_scope)
                .is_some_and(|workspace| workspace.presentation.tab_navigator_open)
            {
                if let Some(workspace) = self.active_project_mut().general_at_mut(terminal_scope) {
                    workspace.presentation.tab_navigator_open = false;
                }
                return Task::none();
            }
            if self.inspector_tab_navigator_open() {
                self.set_inspector_tab_navigator_open(false);
                return Task::none();
            }
            if self.shell.state.project_rail_reveal.reveal().is_open() {
                self.dismiss_projects_overlay(true);
                return Task::none();
            }
            if self.shell.state.open_overlay.is_some() {
                self.dismiss_open_overlay();
                return Task::none();
            }
            if self.shell.state.foreground_view == Some(ForegroundView::Preferences) {
                self.preferences.shell_config.close();
                self.shell.state.foreground_view = None;
                self.dismiss_focus_target(FocusTarget::Preferences);
                return Task::none();
            }
        }
        if (self.shell.state.motion.project_drawer.is_animating()
            && !self.shell.state.motion.project_drawer.target_visible())
            || (self.shell.state.motion.utility_drawer.is_animating()
                && !self.shell.state.motion.utility_drawer.target_visible())
        {
            return Task::none();
        }
        if self.confirmation_surface().is_some() {
            return Task::none();
        }
        if self.shell.state.foreground_view.is_none()
            && self.shell.state.open_overlay.is_none()
            && !self.shell.state.command_palette_open
            && !self.shell.state.project_picker.open
            && !self.routed_inspector().files.quick_open_visible
            && let Some(scope) = self.focused_terminal_tab_scope()
            && let Some(tab) = self.terminal_tab_mut(scope)
            && (modifiers.command() || modifiers.alt() || modifiers.shift())
            && tab
                .engine
                .lock()
                .is_ok_and(|engine| engine.editing_prompt())
        {
            use keyboard::{Key, key::Named};
            let cmd = modifiers.command() && !modifiers.alt() && !modifiers.control();
            let option = modifiers.alt() && !modifiers.command() && !modifiers.control();
            let shift = modifiers.shift();
            let widget = match key.as_ref() {
                Key::Character("z") if cmd => Some(if shift { 5 } else { 4 }),
                Key::Named(Named::Enter) if shift && modifiers == keyboard::Modifiers::SHIFT => {
                    Some(3)
                }
                Key::Named(Named::ArrowLeft) if cmd && !shift => Some(6),
                Key::Named(Named::ArrowRight) if cmd && !shift => Some(7),
                Key::Named(Named::ArrowLeft) if option && !shift => Some(8),
                Key::Named(Named::ArrowRight) if option && !shift => Some(9),
                _ => None,
            };
            if let Some(code) = widget {
                self.send_terminal(scope, TerminalInput::Text(format!("\x1b[911{code}~")));
                self.workbench
                    .host_owned_key_presses
                    .insert(terminal_key_identity(physical_key));
                return Task::none();
            }
        }
        let conflicts = self
            .workbench
            .command_registry
            .shortcut_conflicts(&self.config);
        let shortcut = self
            .workbench
            .command_registry
            .bindable_descriptors()
            .find_map(|descriptor| {
                let shortcut = descriptor.effective_shortcut(&self.config)?;
                (shortcut_matches(&shortcut, &key, modifiers)
                    && !conflicts.contains_key(&shortcut)
                    && (!repeat || descriptor.repeatable))
                    .then_some(descriptor.id)
            });
        if let Some(id) = shortcut {
            self.workbench
                .host_owned_key_presses
                .insert(terminal_key_identity(physical_key));
            return self.perform_command_request(CommandRequest {
                id,
                target: self.current_command_target(),
            });
        }
        if !matches!(
            self.focus.address().target,
            FocusTarget::Terminal | FocusTarget::Agent
        ) {
            return Task::none();
        }

        let terminal = self.focused_terminal_tab_scope();
        let agent = self.focused_agent_tab_scope();
        let interaction = terminal
            .and_then(|scope| self.terminal_interaction(scope))
            .or_else(|| agent.and_then(|scope| self.agent_interaction(scope)));
        let Some(_interaction) = interaction else {
            return Task::none();
        };
        if let Some(input) = terminal_input::translate_key_event(
            &key,
            &modified_key,
            physical_key,
            location,
            modifiers,
            text.as_deref(),
            if repeat {
                ultra_terminal_core::TerminalKeyEventKind::Repeat
            } else {
                ultra_terminal_core::TerminalKeyEventKind::Press
            },
        ) {
            let current = terminal
                .map(PtyTabScope::Terminal)
                .or_else(|| agent.map(PtyTabScope::Agent))
                .expect("focused PTY scope was resolved above");
            let origin = *self
                .workbench
                .forwarded_terminal_key_presses
                .entry(terminal_key_identity(physical_key))
                .or_insert(current);
            match origin {
                PtyTabScope::Terminal(scope) => self.send_terminal(scope, input),
                PtyTabScope::Agent(scope) => self.send_agent(scope, input),
            }
        }
        Task::none()
    }
}

fn terminal_key_identity(physical_key: keyboard::key::Physical) -> String {
    format!("{physical_key:?}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuickOpenKeyAction {
    Next,
    Previous,
    First,
    Last,
    Open,
}

fn quick_open_key_action(key: &keyboard::Key) -> Option<QuickOpenKeyAction> {
    match key.as_ref() {
        keyboard::Key::Named(keyboard::key::Named::ArrowDown) => Some(QuickOpenKeyAction::Next),
        keyboard::Key::Named(keyboard::key::Named::ArrowUp) => Some(QuickOpenKeyAction::Previous),
        keyboard::Key::Named(keyboard::key::Named::Home) => Some(QuickOpenKeyAction::First),
        keyboard::Key::Named(keyboard::key::Named::End) => Some(QuickOpenKeyAction::Last),
        keyboard::Key::Named(keyboard::key::Named::Enter) => Some(QuickOpenKeyAction::Open),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_keyboard_events_remain_available_to_the_semantic_focus_owner() {
        let keyboard_event = keyboard::Event::ModifiersChanged(keyboard::Modifiers::SHIFT);

        assert!(matches!(
            captured_semantic_keyboard_event(
                iced::Event::Keyboard(keyboard_event.clone()),
                event::Status::Captured,
                window::Id::unique(),
            ),
            Some(Message::Workbench(WorkbenchMessage::Keyboard(event)))
                if event == keyboard_event
        ));
        assert!(
            captured_semantic_keyboard_event(
                iced::Event::Keyboard(keyboard_event),
                event::Status::Ignored,
                window::Id::unique(),
            )
            .is_none()
        );
        assert!(
            captured_semantic_keyboard_event(
                iced::Event::Mouse(mouse::Event::CursorLeft),
                event::Status::Captured,
                window::Id::unique(),
            )
            .is_none()
        );
    }

    #[test]
    fn release_routing_requires_a_forwarded_press_and_retains_its_exact_origin() {
        let first = PtyTabScope::Terminal(TerminalTabScope {
            workspace: PaneWorkspaceScope {
                project_id: 1,
                pane_id: WorkspacePaneId(2),
            },
            tab_id: 3,
        });
        let second = PtyTabScope::Terminal(TerminalTabScope {
            workspace: PaneWorkspaceScope {
                project_id: 1,
                pane_id: WorkspacePaneId(4),
            },
            tab_id: 5,
        });
        let key = terminal_key_identity(keyboard::key::Physical::Code(keyboard::key::Code::KeyT));
        let mut origins = HashMap::new();

        assert!(origins.remove(&key).is_none());
        let origin = *origins.entry(key.clone()).or_insert(first);
        assert_eq!(origin, first);
        let repeat_origin = *origins.entry(key.clone()).or_insert(second);
        assert_eq!(repeat_origin, first);
        assert_eq!(origins.remove(&key), Some(first));
    }

    #[test]
    fn quick_open_claims_resource_navigation_keys_before_global_shortcuts() {
        assert_eq!(
            quick_open_key_action(&keyboard::Key::Named(keyboard::key::Named::ArrowDown)),
            Some(QuickOpenKeyAction::Next)
        );
        assert_eq!(
            quick_open_key_action(&keyboard::Key::Named(keyboard::key::Named::ArrowUp)),
            Some(QuickOpenKeyAction::Previous)
        );
        assert_eq!(
            quick_open_key_action(&keyboard::Key::Named(keyboard::key::Named::Home)),
            Some(QuickOpenKeyAction::First)
        );
        assert_eq!(
            quick_open_key_action(&keyboard::Key::Named(keyboard::key::Named::End)),
            Some(QuickOpenKeyAction::Last)
        );
        assert_eq!(
            quick_open_key_action(&keyboard::Key::Named(keyboard::key::Named::Enter)),
            Some(QuickOpenKeyAction::Open)
        );
        assert_eq!(
            quick_open_key_action(&keyboard::Key::Character("x".into())),
            None
        );
    }
}
