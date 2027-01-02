use super::*;
use crate::app::messages::AgentSessionsMessage;
use crate::workspace::AgentTab;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{
    canvas, column, container, float, image, mouse_area, opaque, row, scrollable, space, text,
};

impl App {
    pub(in crate::app) fn pane_workspace_status_for(
        &self,
        scope: PaneWorkspaceScope,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let Some(workspace) = project.general_at(scope) else {
            return primitives::status_bar_cell(space().width(0), Length::Fill);
        };
        let Some(active_tab) = workspace.active_workspace_tab() else {
            return primitives::status_bar_cell(
                text("No tabs open")
                    .size(Typography::METADATA)
                    .color(palette::status_text()),
                Length::Fill,
            );
        };
        match &active_tab.content {
            WorkspaceTab::Terminal(_) => self.terminal_workspace_status_for(scope),
            WorkspaceTab::Editor(view_id) => {
                let editor_scope = EditorViewScope {
                    project_id: scope.project_id,
                    pane_id: scope.pane_id,
                    view_id: *view_id,
                };
                let (path, full_path, detail) = project
                    .editor_view_at(editor_scope)
                    .map(|(view, document)| {
                        let (line, column) = view.cursor_position();
                        (
                            compact_path(&document.path),
                            document.path.display().to_string(),
                            format!("Ln {}, Col {}   UTF-8   LF", line + 1, column + 1),
                        )
                    })
                    .unwrap_or_else(|| {
                        (
                            "Unavailable file".to_owned(),
                            "Unavailable file".to_owned(),
                            "Editor view is no longer available".to_owned(),
                        )
                    });
                primitives::status_bar_cell(
                    row![
                        controls::status_context_label(path, full_path),
                        self.language_mode_control(editor_scope),
                        text(detail)
                            .size(Typography::METADATA)
                            .color(palette::status_text())
                            .wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center)
                    .clip(true),
                    Length::Fill,
                )
            }
            WorkspaceTab::Agent(tab) => {
                let status = match &tab.runtime {
                    AgentRuntimeState::Running(_) => "Running",
                    AgentRuntimeState::Exited(_) => "Exited",
                    AgentRuntimeState::Dormant => "Dormant",
                };
                primitives::status_bar_cell(
                    row![
                        controls::status_fill_text(format!(
                            "{} · {}",
                            tab.provider,
                            compact_path(&tab.cwd)
                        )),
                        text(status)
                            .size(Typography::METADATA)
                            .color(palette::status_text()),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center)
                    .clip(true),
                    Length::Fill,
                )
            }
            WorkspaceTab::Preview(view_id) => {
                let (location, state) = project
                    .services
                    .previews
                    .get(*view_id)
                    .map(|preview| {
                        (
                            preview.location.display_location(),
                            match preview.load_state {
                                crate::preview::PreviewLoadState::Deferred => "Deferred",
                                crate::preview::PreviewLoadState::Loading => "Loading",
                                crate::preview::PreviewLoadState::Loaded => "Loaded",
                                crate::preview::PreviewLoadState::Failed(_) => "Failed",
                            },
                        )
                    })
                    .unwrap_or_else(|| ("Unavailable Preview".to_owned(), "Unavailable"));
                primitives::status_bar_cell(
                    row![
                        controls::status_fill_text(location),
                        text(state)
                            .size(Typography::METADATA)
                            .color(palette::status_text()),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center)
                    .clip(true),
                    Length::Fill,
                )
            }
        }
    }

    pub(in crate::app) fn terminal_workspace_status_for(
        &self,
        scope: PaneWorkspaceScope,
    ) -> Element<'_, Message> {
        let cwd = self
            .active_project()
            .general_at(scope)
            .and_then(|workspace| workspace.active_working_directory().map(compact_path))
            .unwrap_or_else(|| compact_path(self.active_project().inspector_browse_root()));
        let status_tail: Element<'_, Message> = if self.shell.state.status.is_empty() {
            space().width(0).into()
        } else {
            text(self.shell.state.status.as_str())
                .size(Typography::METADATA)
                .color(palette::status_text())
                .wrapping(iced::widget::text::Wrapping::None)
                .into()
        };
        let outcome = self
            .active_project()
            .general_at(scope)
            .and_then(|w| w.active_terminal_tab())
            .and_then(|tab| tab.activity.outcome)
            .map(|(status, duration)| {
                format!(
                    "{}  {:.1}s",
                    if status == 0 {
                        "✓".to_string()
                    } else {
                        format!("Exit {status}")
                    },
                    duration.as_secs_f32()
                )
            })
            .unwrap_or_default();
        let terminal_status = row![
            controls::status_fill_text(cwd),
            text(outcome)
                .size(Typography::METADATA)
                .color(palette::status_text()),
            status_tail,
        ]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center)
        .clip(true);
        primitives::status_bar_cell(terminal_status, Length::Fill)
    }

    pub(in crate::app) fn inspector_workspace_status(
        &self,
        scope: InspectorWorkspaceScope,
        utility: crate::ui::layout::UtilityLayout,
    ) -> Element<'_, Message> {
        let inspector = self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        let editor_scope = match inspector.mode {
            InspectorMode::Files
            | InspectorMode::Preview
            | InspectorMode::SkillsHooks
            | InspectorMode::Mcp => inspector
                .files
                .active_shared_editor_view
                .and_then(|view_id| self.active_project().editor_view_scope(view_id)),
            _ => None,
        };
        let status_detail = match inspector.mode {
            InspectorMode::Files
            | InspectorMode::Preview
            | InspectorMode::SkillsHooks
            | InspectorMode::Mcp => editor_scope
                .and_then(|scope| self.active_project().editor_view_at(scope))
                .map(|(view, _)| view.cursor_position())
                .map(|(line, column)| format!("Ln {}, Col {}   UTF-8   LF", line + 1, column + 1)),
            InspectorMode::Git => self
                .active_project()
                .git_repository()
                .snapshot
                .as_ref()
                .map(|snapshot| {
                    let count = self.active_project().git_repository().catalog.records.len();
                    format!(
                        "{}   {} change{}",
                        snapshot.branch,
                        count,
                        if count == 1 { "" } else { "s" }
                    )
                }),
            InspectorMode::AgentSessions => {
                let count = self
                    .active_project()
                    .services
                    .agent_sessions
                    .sessions()
                    .count();
                Some(format!(
                    "{count} session{}",
                    if count == 1 { "" } else { "s" }
                ))
            }
        };
        let browse_root = self.active_project().inspector_browse_root();
        let (status_path, status_path_tooltip) = editor_scope
            .and_then(|scope| self.active_project().editor_view_at(scope))
            .map(|(_, document)| {
                (
                    compact_path(&document.path),
                    document.path.display().to_string(),
                )
            })
            .unwrap_or_else(|| (compact_path(browse_root), browse_root.display().to_string()));
        let primary_width =
            if utility.presentation == InspectorUtilityPresentation::DockedInInspector {
                Length::Fixed(utility.primary_width)
            } else {
                Length::Fill
            };
        let mut status_content = row![
            self.inspector_scope_control(scope),
            controls::status_context_label(status_path, status_path_tooltip),
        ]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center);
        if let Some(detail) = status_detail {
            if let Some(editor_scope) = editor_scope {
                status_content = status_content.push(self.language_mode_control(editor_scope));
            }
            status_content = status_content.push(
                text(detail)
                    .size(Typography::METADATA)
                    .wrapping(iced::widget::text::Wrapping::None),
            );
        }
        let inspector = primitives::status_bar_cell(status_content, primary_width);
        if utility.presentation == InspectorUtilityPresentation::DockedInInspector {
            row![
                inspector,
                controls::pinned_panel(self.inspector_utility_status(scope), utility.width,)
            ]
            .spacing(0)
            .width(Length::Fill)
            .height(primitives::StructuralRowRole::StatusBar.height())
            .clip(true)
            .into()
        } else {
            inspector
        }
    }

    pub(in crate::app) fn language_mode_control(
        &self,
        scope: EditorViewScope,
    ) -> Element<'_, Message> {
        let Some((view, document)) = self.active_project().editor_view_at(scope) else {
            return space().width(0).into();
        };
        let effective = document.effective_language();
        let label = effective.definition.label.clone();
        let status_label = if effective.is_auto_detected() {
            format!("{label}  ●")
        } else {
            label.clone()
        };
        let tooltip = if effective.is_auto_detected() {
            format!("Language Mode: {label} · Auto Detected")
        } else {
            format!("Language Mode: {label}")
        };
        let anchor = controls::menu_button(
            controls::MenuButtonRole::Status,
            Icon::Code,
            Some(status_label),
            tooltip,
            controls::MenuButtonState {
                open: view.language_popover_open,
                focused: self.focus.address().target == FocusTarget::LanguageSelector
                    && self.focus.address().editor_view_id == Some(scope.view_id),
                enabled: true,
            },
            Message::EditorViewScoped(scope, Box::new(EditorViewMessage::ToggleLanguageSelector)),
        );
        let choices = self.language_choices(scope);
        let mut rows = column![].spacing(0);
        if choices.is_empty() {
            rows = rows.push(controls::menu_empty_row("No matching languages"));
        } else {
            let auto_present = choices
                .first()
                .is_some_and(|choice| matches!(choice.0, LanguageSelection::AutoDetect));
            for (index, (selection, definition)) in choices.into_iter().enumerate() {
                if matches!(selection, LanguageSelection::AutoDetect) {
                    rows = rows.push(controls::menu_section_label("Detection"));
                } else if index == 0 || (index == 1 && auto_present) {
                    rows = rows.push(controls::menu_section_label("Languages"));
                }
                let row_label = if matches!(selection, LanguageSelection::AutoDetect) {
                    format!("Auto Detect ({})", definition.label)
                } else {
                    definition.label.clone()
                };
                let extensions = definition
                    .extensions
                    .iter()
                    .take(4)
                    .map(|extension| format!(".{extension}"))
                    .collect::<Vec<_>>()
                    .join("  ");
                let selected = selection == effective.selection;
                rows = rows.push(controls::language_mode_row(
                    row_label,
                    extensions,
                    selected,
                    index == view.language_selected_index,
                    Message::EditorViewScoped(
                        scope,
                        Box::new(EditorViewMessage::SelectLanguage(selection)),
                    ),
                ));
            }
        }
        let search = controls::compact_text_field(
            "Search languages",
            &view.language_query,
            language_selector_input_id(scope.view_id),
            move |query| {
                Message::EditorViewScoped(
                    scope,
                    Box::new(EditorViewMessage::LanguageQueryChanged(query)),
                )
            },
        );
        let list = scrollable(rows)
            .height(Length::Fixed(320.0))
            .style(palette::scrollable);
        let popover = controls::overlay_menu_items_at_width(
            column![search, list]
                .spacing(Metrics::SPACE_1)
                .width(Length::Fill)
                .into(),
            360.0,
        );
        AnchoredPopover::new(
            anchor,
            popover,
            view.language_popover_open,
            Message::EditorViewScoped(scope, Box::new(EditorViewMessage::DismissLanguageSelector)),
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2)
        .into()
    }

    pub(in crate::app) fn inspector_scope_control(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        if project.terminal_workspace {
            return space().width(0).into();
        }
        let inspector = project
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        let browse_root = project.inspector_browse_root();
        let git_root = project.git_root();
        let followed_title = inspector
            .context
            .followed_terminal
            .and_then(|terminal_scope| {
                project
                    .general_at(terminal_scope.workspace)
                    .and_then(|workspace| workspace.tab(terminal_scope.tab_id))
                    .map(|tab| tab.display_title())
            });
        let icon = match inspector.context.source {
            InspectorScopeSource::ProjectRoot => Icon::ProjectRoot,
            InspectorScopeSource::FollowTerminal => Icon::FollowTerminal,
            InspectorScopeSource::Custom(_) => Icon::CustomFolder,
        };
        let tooltip = format!(
            "Browse: {}\nGit: {}\nFollowed terminal: {}",
            browse_root.display(),
            git_root
                .map(|root| root.display().to_string())
                .unwrap_or_else(|| "No repository".to_owned()),
            followed_title.unwrap_or_else(|| "None".to_owned()),
        );
        let anchor = controls::inspector_scope_control(
            icon,
            tooltip,
            inspector.presentation.scope_menu_open,
            Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::ToggleScopeMenu),
            ),
        );
        let source = &inspector.context.source;
        let menu = controls::overlay_menu_items_at_width(
            column![
                controls::menu_icon_row(
                    Icon::ProjectRoot,
                    "Project Root",
                    Message::InspectorWorkspaceScoped(
                        scope,
                        Box::new(InspectorWorkspaceMessage::SelectScope(
                            InspectorScopeSource::ProjectRoot,
                        )),
                    ),
                    matches!(source, InspectorScopeSource::ProjectRoot),
                ),
                controls::menu_icon_row(
                    Icon::FollowTerminal,
                    "Follow Active Terminal",
                    Message::InspectorWorkspaceScoped(
                        scope,
                        Box::new(InspectorWorkspaceMessage::SelectScope(
                            InspectorScopeSource::FollowTerminal,
                        )),
                    ),
                    matches!(source, InspectorScopeSource::FollowTerminal),
                ),
                controls::menu_icon_row(
                    Icon::FolderOpen,
                    "Custom Folder",
                    Message::InspectorWorkspaceScoped(
                        scope,
                        Box::new(InspectorWorkspaceMessage::ChooseScopeFolder),
                    ),
                    matches!(source, InspectorScopeSource::Custom(_)),
                ),
            ]
            .spacing(0)
            .into(),
            264.0,
        );
        AnchoredPopover::new(
            anchor,
            menu,
            inspector.presentation.scope_menu_open,
            Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::DismissScopeMenu),
            ),
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2)
        .into()
    }

    fn terminal_entry(&self, collapsed: bool) -> Option<Element<'_, Message>> {
        let project = self
            .workbench
            .projects
            .iter()
            .find(|p| p.terminal_workspace)?;
        let selected = project.id == self.active_project().id;
        Some(crate::native_caret::accessible(
            "Terminal",
            selected,
            crate::accessibility::Action::Project(project.id),
            controls::ProjectRail::terminal(
                project.attention().map(|v| v.symbol()),
                collapsed,
                selected,
                Message::ProjectSelected(project.id),
            ),
        ))
    }

    pub(in crate::app) fn sidebar(&self, width: f32) -> Element<'_, Message> {
        let mut project_list = column![].spacing(0).padding(Padding {
            top: Metrics::SPACE_1,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });
        let project_pointer_feedback_blocked = matches!(
            self.shell.state.open_overlay,
            Some(OverlayState::Project(_))
        );
        for project in self
            .workbench
            .projects
            .iter()
            .filter(|p| !p.terminal_workspace)
        {
            let selected = project.id == self.active_project().id;
            let expanded = self.shell.state.open_overlay == Some(OverlayState::Project(project.id));
            let popover_width = Metrics::project_popover_width(width);
            let project_actions: Element<'_, Message> = AnchoredPopover::new(
                controls::embedded_icon_button(
                    EmbeddedActionRole::ItemTrailing,
                    Icon::More,
                    "Project actions",
                    expanded,
                    Message::ProjectMenuToggled(project.id),
                ),
                ProjectRowMenu::view(
                    project.id,
                    self.shell.state.project_menu_focus,
                    popover_width,
                ),
                expanded,
                Message::OpenOverlayDismissed,
            )
            .gap(Metrics::POPOVER_GAP)
            .safety_inset(Metrics::POPOVER_SAFETY_INSET)
            .into();
            let project_status = project
                .root_status_message()
                .map(controls::ProjectRowMetadata::plain)
                .or_else(|| {
                    project.attention().map(|v| {
                        controls::ProjectRowMetadata::plain(format!("{} {}", v.symbol(), v.label()))
                    })
                })
                .unwrap_or_else(|| project_row_summary(project));
            project_list = project_list.push(crate::native_caret::accessible(
                format!("Project {}", project.name()),
                selected,
                crate::accessibility::Action::Project(project.id),
                controls::project_row(
                    project.name(),
                    project_rail_path(project.root(), width),
                    project_status,
                    selected,
                    expanded,
                    project_pointer_feedback_blocked,
                    Message::ProjectSelected(project.id),
                    project_actions,
                ),
            ));
        }

        controls::ProjectRail::view_at_width(
            self.terminal_entry(false),
            Some(self.command_message("project.open")),
            container(
                scrollable(project_list)
                    .style(palette::scrollable)
                    .height(Length::Fill),
            )
            .width(width)
            .height(Length::Fill)
            .clip(true),
            controls::ProjectRailFooter::view(self.command_message("application.preferences.open")),
            width,
        )
    }

    pub(in crate::app) fn collapsed_sidebar(&self) -> Element<'_, Message> {
        let mut projects = column![]
            .spacing(Metrics::SPACE_2)
            .align_x(Alignment::Center);
        for project in self
            .workbench
            .projects
            .iter()
            .filter(|p| !p.terminal_workspace)
        {
            projects = projects.push(crate::native_caret::accessible(
                format!("Project {}", project.name()),
                project.id == self.active_project().id,
                crate::accessibility::Action::Project(project.id),
                controls::CollapsedProjectButton::view(
                    project_initials(project.name()),
                    project.name(),
                    project.id == self.active_project().id,
                    Message::ProjectSelected(project.id),
                ),
            ));
        }
        controls::ProjectRail::view_at_width(
            self.terminal_entry(true),
            Some(self.command_message("project.open")),
            scrollable(projects)
                .style(palette::scrollable)
                .height(Length::Fill),
            controls::ProjectRailFooter::view(self.command_message("application.preferences.open")),
            Metrics::RAIL_COLLAPSED,
        )
    }

    pub(in crate::app) fn project_overlay_panel(&self, width: f32) -> Element<'_, Message> {
        self.sidebar(width)
    }

    pub(in crate::app) fn terminal_workspace(
        &self,
        scope: PaneWorkspaceScope,
    ) -> Element<'_, Message> {
        let workspace = self
            .active_project()
            .general_at(scope)
            .expect("terminal workspace must exist");
        let tab = workspace
            .active_terminal_tab()
            .expect("terminal canvas requires an active terminal tab");
        let tab_scope = TerminalTabScope {
            workspace: scope,
            tab_id: tab.id,
        };
        let (snapshot, interaction, performance, viewport) = {
            let mut engine = tab.engine.lock().expect("terminal engine lock");
            (
                engine.snapshot_shared(),
                engine.interaction_snapshot(),
                engine.performance_counters(),
                engine.viewport(),
            )
        };
        let application_mouse_reporting = matches!(
            terminal_mouse_policy_for(
                interaction,
                self.config.terminal_mouse_bypass_modifier,
                self.workbench.keyboard_modifiers,
            ),
            TerminalMousePolicy::Application(_)
        );
        let focused = self.focus.is_terminal_tab(tab_scope);
        let terminal_theme = palette::terminal_theme_with_focus(focused);
        let terminal: Element<'_, TerminalCanvasMessage> = canvas(TerminalCanvas {
            cache_identity: scope.project_id
                ^ scope.pane_id.0.rotate_left(21)
                ^ tab_scope.tab_id.rotate_left(42),
            snapshot: Arc::clone(&snapshot),
            interaction,
            theme: terminal_theme,
            performance,
            font_size: self.workbench.font_size,
            cell_width: self.workbench.cell_width,
            row_height: self.workbench.row_height,
            focused,
            cursor_visible: self.workbench.cursor_visible,
            native_caret: focused && !interaction.text_blink && self.native_caret_allowed(),
            selection: tab.visible_span().and_then(|s| viewport.clip(s)),
            matches: self.terminal_matches(PtyTabScope::Terminal(tab_scope), viewport),
            pointer_captured: tab.view.pointer_capture.is_some(),
            application_mouse_reporting,
            report_any_motion: application_mouse_reporting
                && interaction.mouse_mode == TerminalMouseMode::AnyMotion,
            command_modifier: self.workbench.keyboard_modifiers.command(),
            font: font::terminal_font(),
            font_metrics: font::terminal_metrics(),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
        let terminal = terminal.map(move |message| {
            Message::PaneWorkspaceScoped(
                scope,
                Box::new(PaneWorkspaceMessage::Canvas(tab_scope.tab_id, message)),
            )
        });
        self.with_terminal_find(
            PtyTabScope::Terminal(tab_scope),
            container(terminal)
                .padding(Metrics::CONTENT_PADDING)
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true)
                .style(move |_| palette::pane_body(focused))
                .into(),
        )
    }

    pub(in crate::app) fn agent_workspace(
        &self,
        scope: PaneWorkspaceScope,
    ) -> Element<'_, Message> {
        let workspace = self
            .active_project()
            .general_at(scope)
            .expect("Agent workspace must exist");
        let entry = workspace
            .active_workspace_tab()
            .expect("Agent workspace requires an active tab");
        let tab = entry
            .content
            .agent()
            .expect("Agent workspace requires an active Agent tab");
        let tab_scope = AgentTabScope {
            workspace: scope,
            workspace_tab_id: entry.id,
            agent_tab_id: tab.id,
        };
        let focused = self.focus.is_agent_tab(tab_scope);
        let Some(runtime) = tab.running_runtime() else {
            let has_resumable_session = tab.session.is_some();
            let state = match &tab.runtime {
                AgentRuntimeState::Exited(exit) => exit
                    .message
                    .clone()
                    .unwrap_or_else(|| "Agent process exited".to_owned()),
                AgentRuntimeState::Dormant => {
                    "This restored Agent session is dormant and will not launch automatically."
                        .to_owned()
                }
                AgentRuntimeState::Running(_) => unreachable!(),
            };
            let action_label = if has_resumable_session {
                "Resume"
            } else {
                "Start New"
            };
            return container(
                column![
                    text(tab.title.as_str()).size(Typography::PRIMARY),
                    text(state)
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    controls::action_button(
                        action_label,
                        Message::PaneWorkspaceScoped(
                            scope,
                            Box::new(PaneWorkspaceMessage::ResumeAgent(tab.id)),
                        ),
                        ActionKind::Primary,
                    ),
                ]
                .spacing(Metrics::SPACE_3)
                .padding(Metrics::SPACE_4),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| palette::pane_body(focused))
            .into();
        };
        let (snapshot, interaction, performance, viewport) = {
            let mut engine = runtime.engine.lock().expect("Agent PTY engine lock");
            (
                engine.snapshot_shared(),
                engine.interaction_snapshot(),
                engine.performance_counters(),
                engine.viewport(),
            )
        };
        let application_mouse_reporting = matches!(
            terminal_mouse_policy_for(
                interaction,
                self.config.terminal_mouse_bypass_modifier,
                self.workbench.keyboard_modifiers,
            ),
            TerminalMousePolicy::Application(_)
        );
        let terminal: Element<'_, TerminalCanvasMessage> = canvas(TerminalCanvas {
            cache_identity: scope.project_id
                ^ scope.pane_id.0.rotate_left(21)
                ^ tab.id.rotate_left(42),
            snapshot,
            interaction,
            theme: palette::terminal_theme_with_focus(focused),
            performance,
            font_size: self.workbench.font_size,
            cell_width: self.workbench.cell_width,
            row_height: self.workbench.row_height,
            focused,
            cursor_visible: self.workbench.cursor_visible,
            native_caret: focused && !interaction.text_blink && self.native_caret_allowed(),
            selection: runtime.visible_span().and_then(|s| viewport.clip(s)),
            matches: self.terminal_matches(PtyTabScope::Agent(tab_scope), viewport),
            pointer_captured: runtime.view.pointer_capture.is_some(),
            application_mouse_reporting,
            report_any_motion: application_mouse_reporting
                && interaction.mouse_mode == TerminalMouseMode::AnyMotion,
            command_modifier: self.workbench.keyboard_modifiers.command(),
            font: font::terminal_font(),
            font_metrics: font::terminal_metrics(),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
        let terminal = terminal.map(move |message| {
            Message::PaneWorkspaceScoped(
                scope,
                Box::new(PaneWorkspaceMessage::AgentCanvas(
                    tab_scope.agent_tab_id,
                    message,
                )),
            )
        });
        self.with_terminal_find(
            PtyTabScope::Agent(tab_scope),
            container(terminal)
                .padding(Metrics::CONTENT_PADDING)
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true)
                .style(move |_| palette::pane_body(focused))
                .into(),
        )
    }

    pub(in crate::app) fn pane_workspace(
        &self,
        scope: PaneWorkspaceScope,
        width: f32,
    ) -> Element<'_, Message> {
        let workspace = self
            .active_project()
            .general_at(scope)
            .expect("general pane workspace must exist");
        let Some(active_tab) = workspace.active_workspace_tab() else {
            return self.empty_pane_workspace(scope);
        };
        match &active_tab.content {
            WorkspaceTab::Terminal(_) => self.terminal_workspace(scope),
            WorkspaceTab::Editor(view_id) => {
                self.shared_editor_view(self.active_project().inspector_scope(), width, *view_id)
            }
            WorkspaceTab::Agent(_) => self.agent_workspace(scope),
            WorkspaceTab::Preview(view_id) => self.preview_workspace(scope, *view_id),
        }
    }

    fn preview_workspace(
        &self,
        scope: PaneWorkspaceScope,
        view_id: PreviewViewId,
    ) -> Element<'_, Message> {
        self.preview_surface(Some(scope), view_id)
    }

    fn preview_surface(
        &self,
        pane: Option<PaneWorkspaceScope>,
        view_id: PreviewViewId,
    ) -> Element<'_, Message> {
        let inspector = self.active_project().inspector_scope();
        let focused = match pane {
            Some(scope) => self.focus.is_preview(scope.into(), None, view_id),
            None => self
                .focus
                .is_preview(inspector.into(), Some(inspector.instance_id), view_id),
        };
        let Some(preview) = self.active_project().services.previews.get(view_id) else {
            return controls::ReviewContext::view("Preview is unavailable");
        };
        let command = |id| {
            Message::CommandRequested(CommandRequest {
                id: CommandId(id),
                target: CommandTarget {
                    project_id: Some(self.active_project().id),
                    pane,
                    inspector: pane
                        .is_none()
                        .then(|| self.active_project().inspector_scope()),
                    preview: Some(view_id),
                    focus_kind: CommandFocusKind::Preview,
                    ..CommandTarget::default()
                },
            })
        };
        let back = if preview.can_go_back {
            controls::icon_button_above(Icon::ChevronLeft, "Back · ⌘[", command("preview.back"))
        } else {
            controls::disabled_icon_button_above::<Message>(
                Icon::ChevronLeft,
                "No backward history",
            )
        };
        let forward = if preview.can_go_forward {
            controls::icon_button_above(
                Icon::ChevronRight,
                "Forward · ⌘]",
                command("preview.forward"),
            )
        } else {
            controls::disabled_icon_button_above::<Message>(
                Icon::ChevronRight,
                "No forward history",
            )
        };
        let loading = matches!(
            preview.load_state,
            crate::preview::PreviewLoadState::Loading
        );
        let open_external = if preview.location.external_target().is_some() {
            controls::icon_button_above(
                Icon::ExternalLink,
                "Open in Default App",
                command("preview.open-external"),
            )
        } else {
            controls::disabled_icon_button_above::<Message>(
                Icon::ExternalLink,
                "Navigate to a web page or local file first",
            )
        };
        let location_input = mouse_area(
            controls::compact_text_field(
                "Search or enter address",
                &preview.address,
                format!("preview-location-{}", view_id.0),
                move |value| Message::PreviewAddressChanged(view_id, value),
            )
            .on_submit(Message::PreviewAddressSubmitted(view_id))
            .on_focus(Message::PreviewAddressFocused(view_id))
            .on_blur(Message::PreviewAddressBlurred(view_id))
            .on_cursor_change(move |cursor| {
                Message::PreviewAddressCursorChanged(
                    view_id,
                    match cursor {
                        iced::widget::text_input::cursor::State::Index(position) => {
                            crate::preview::PreviewAddressCursor::Caret(position)
                        }
                        iced::widget::text_input::cursor::State::Selection { start, end } => {
                            crate::preview::PreviewAddressCursor::Selection { start, end }
                        }
                    },
                )
            })
            .width(Length::Fill),
        )
        .on_right_press(Message::NativeContextMenuRequested(
            NativeContextMenuTarget::PreviewLocation(view_id),
        ));
        let toolbar = container(
            row![
                back,
                forward,
                controls::icon_button_above(
                    if loading { Icon::Close } else { Icon::Refresh },
                    if loading { "Stop" } else { "Reload · ⌘R" },
                    command("preview.reload"),
                ),
                location_input,
                open_external,
            ]
            .spacing(Metrics::SPACE_1)
            .align_y(Alignment::Center),
        )
        .height(Metrics::CONTROL + Metrics::SPACE_2)
        .padding(Padding::from([
            Metrics::SPACE_1 as u16,
            Metrics::SPACE_2 as u16,
        ]))
        .style(move |_| palette::pane_body(focused));
        let surface: Element<'_, Message> = match (&preview.location, &preview.load_state) {
            (PreviewLocation::Blank, _) => container(
                column![
                    Icon::Preview.text().size(Metrics::ICON),
                    text("Enter an address to start Preview").size(Typography::PRIMARY),
                    text("Web pages and supported local resources open here.")
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                ]
                .spacing(Metrics::SPACE_3)
                .align_x(Alignment::Center),
            )
            .center(Length::Fill)
            .style(move |_| palette::pane_body(focused))
            .into(),
            (_, crate::preview::PreviewLoadState::Failed(error)) => container(
                column![
                    text("Preview could not load").size(Typography::PRIMARY),
                    text(error)
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    row![
                        controls::action_button(
                            "Retry",
                            command("preview.reload"),
                            controls::ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Open in Default App",
                            command("preview.open-external"),
                            controls::ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Copy Location",
                            command("preview.copy-location"),
                            controls::ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2),
                ]
                .spacing(Metrics::SPACE_3)
                .align_x(Alignment::Center),
            )
            .center(Length::Fill)
            .style(move |_| palette::pane_body(focused))
            .into(),
            _ => self
                .workbench
                .preview_snapshots
                .get(&view_id)
                .filter(|(generation, size, _, _)| {
                    self.workbench
                        .native_preview_projection
                        .iter()
                        .find(|projection| projection.id == view_id)
                        .is_some_and(|projection| {
                            crate::preview::preview_snapshot_matches(projection, *generation, *size)
                        })
                })
                .map_or_else(
                    || {
                        container(space())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_| palette::pane_body(focused))
                            .into()
                    },
                    |(_, _, _, handle)| {
                        container(
                            image(handle.clone())
                                .width(Length::Fill)
                                .height(Length::Fill),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_| palette::pane_body(focused))
                        .into()
                    },
                ),
        };
        column![
            toolbar,
            primitives::structural_separator(primitives::StructuralSeparatorAxis::Horizontal,),
            surface
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn empty_pane_workspace(&self, scope: PaneWorkspaceScope) -> Element<'_, Message> {
        let new_terminal = Message::CommandRequested(CommandRequest {
            id: CommandId("pane.terminal.new"),
            target: CommandTarget {
                project_id: Some(scope.project_id),
                pane: Some(scope),
                focus_kind: CommandFocusKind::Other,
                ..CommandTarget::default()
            },
        });
        let quick_open = Message::CommandRequested(CommandRequest {
            id: CommandId("files.quick-open"),
            target: CommandTarget {
                project_id: Some(scope.project_id),
                pane: Some(scope),
                focus_kind: CommandFocusKind::Pane,
                ..CommandTarget::default()
            },
        });
        let focused = self.focus.is_in(FocusTarget::Pane, scope.into());
        container(
            column![
                text("No tabs open").size(Typography::PRIMARY),
                text("This pane is ready for a new tab or an incoming drag.")
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
                row![
                    controls::action_button(
                        "New Terminal",
                        new_terminal,
                        controls::ActionKind::Primary,
                    ),
                    controls::action_button(
                        "Quick Open",
                        quick_open,
                        controls::ActionKind::Neutral,
                    ),
                ]
                .spacing(Metrics::SPACE_2),
                text("Drag a tab here")
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            ]
            .spacing(Metrics::SPACE_3)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .style(move |_| palette::pane_body(focused))
        .into()
    }

    pub(in crate::app) fn inspector(
        &self,
        scope: InspectorWorkspaceScope,
        width: f32,
        utility: crate::ui::layout::UtilityLayout,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let inspector = project
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        let primary_width =
            if utility.presentation == InspectorUtilityPresentation::DockedInInspector {
                (width - utility.width).max(0.0)
            } else {
                width
            };
        let primary = match inspector.mode {
            InspectorMode::Files | InspectorMode::SkillsHooks | InspectorMode::Mcp => {
                self.files_primary_view(scope, primary_width)
            }
            InspectorMode::Preview => inspector.previews.active.map_or_else(
                || controls::ReviewContext::view("No Preview tabs are open"),
                |view_id| self.preview_surface(None, view_id),
            ),
            InspectorMode::Git => self.git_primary_workspace_view(scope, primary_width),
            InspectorMode::AgentSessions => self.agent_sessions_primary_view(scope),
        };
        let primary = primitives::workspace_body(primary, primitives::CornerMask::ALL);
        let body: Element<'_, Message> =
            if utility.presentation == InspectorUtilityPresentation::DockedInInspector {
                row![
                    container(primary).width(Length::Fill).height(Length::Fill),
                    controls::pinned_panel(
                        self.inspector_utility_content_for_placement(scope, false),
                        utility.width,
                    ),
                ]
                .spacing(0)
                .height(Length::Fill)
                .into()
            } else {
                primary
            };
        let focused = self
            .focus
            .is_inspector_target(FocusTarget::Inspector, scope);
        let workspace: Element<'_, Message> = container(body)
            .width(width)
            .height(Length::Fill)
            .clip(true)
            .style(move |_| palette::pane_body(focused))
            .into();
        workspace.map(move |message| map_scoped_inspector_compatibility(scope, message))
    }

    pub(in crate::app) fn inspector_utility_content(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Element<'_, Message> {
        self.inspector_utility_content_for_placement(scope, true)
    }

    fn inspector_utility_content_for_placement(
        &self,
        scope: InspectorWorkspaceScope,
        include_status: bool,
    ) -> Element<'_, Message> {
        let inspector = self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        let content = match inspector.mode {
            InspectorMode::Files
            | InspectorMode::Preview
            | InspectorMode::SkillsHooks
            | InspectorMode::Mcp => self.files_utility_view(scope),
            InspectorMode::Git => {
                if self.active_project().git_root().is_none() {
                    controls::empty_state("No Git repository was found for this project")
                } else {
                    self.git_utility_view(scope, include_status)
                }
            }
            InspectorMode::AgentSessions => self.agent_sessions_utility_view(scope),
        };
        let focused = self
            .focus
            .is_inspector_target(FocusTarget::InspectorUtility, scope);
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| palette::utility_body(focused))
            .into()
    }

    fn inspector_utility_status(&self, scope: InspectorWorkspaceScope) -> Element<'_, Message> {
        let inspector = self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        if inspector.mode == InspectorMode::Git && self.active_project().git_root().is_some() {
            self.git_repository_status_view()
        } else {
            primitives::status_bar_cell(
                space()
                    .width(Length::Fill)
                    .height(primitives::StructuralRowRole::StatusBar.height()),
                Length::Fill,
            )
        }
    }

    pub(in crate::app) fn inspector_utility_overlay_view_at_size(
        &self,
        live_size: Size,
    ) -> Option<Element<'_, Message>> {
        let utility = self.inspector_utility_layout_for_size(live_size);
        if utility.presentation != InspectorUtilityPresentation::WorkspaceOverlay
            && !self.shell.state.motion.utility_drawer.is_rendered()
        {
            return None;
        }
        let scope = self.active_project().inspector_scope();
        let content = self
            .inspector_utility_content(scope)
            .map(move |message| map_scoped_inspector_compatibility(scope, message));
        let surface = mouse_area(container(opaque(controls::DrawerSurface::view(
            content,
            utility.width,
            DrawerEdge::Leading,
        ))))
        .on_enter(Message::InspectorWorkspaceScoped(
            scope,
            Box::new(InspectorWorkspaceMessage::Utility(
                InspectorUtilityMessage::SurfaceEntered,
            )),
        ))
        .on_exit(Message::InspectorWorkspaceScoped(
            scope,
            Box::new(InspectorWorkspaceMessage::Utility(
                InspectorUtilityMessage::SurfaceExited,
            )),
        ));
        let offset = self.shell.state.motion.utility_drawer.offset(utility.width);
        let drawer = float(
            container(surface)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_right(Length::Fill)
                .padding(Padding {
                    top: Metrics::HEADER,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                }),
        )
        .translate(move |_, _| Vector::new(offset, 0.0));
        Some(drawer.into())
    }

    pub(in crate::app) fn inspector_mode_control(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Element<'_, Message> {
        let selected = self
            .active_project()
            .inspector_at(scope)
            .expect("targeted Inspector scope must remain live")
            .mode;
        controls::InspectorFeatureSwitcher::view(
            match selected {
                InspectorMode::Files => 0,
                InspectorMode::Git => 1,
                InspectorMode::AgentSessions => 2,
                _ => 0,
            },
            self.command_message("inspector.files.show"),
            self.command_message("inspector.git.show"),
            self.command_message("inspector.agent-sessions.show"),
        )
    }

    pub(in crate::app) fn files_primary_view(
        &self,
        scope: InspectorWorkspaceScope,
        primary_width: f32,
    ) -> Element<'_, Message> {
        if let Some(view_id) = self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live")
            .files
            .active_shared_editor_view
        {
            return self.shared_editor_view(scope, primary_width, view_id);
        }
        controls::empty_state("Open a file from the Inspector utility or Quick Open")
    }

    pub(in crate::app) fn agent_sessions_primary_view(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let inspector = project
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        let Some(details) = self.agent_session_details_projection(project, inspector) else {
            return if inspector.agent_sessions.selected_target.is_some()
                || inspector.agent_sessions.selected_session.is_some()
            {
                controls::empty_state(
                    "This Agent session is no longer available. Refresh or select another session.",
                )
            } else {
                controls::empty_state("Select an Agent session from the utility")
            };
        };
        let provider_line = details
            .model
            .as_ref()
            .map(|model| format!("{} · {model}", details.provider.display_name))
            .unwrap_or_else(|| details.provider.display_name.clone());
        let primary_action: Element<'_, Message> = match (&details.status, &details.target) {
            (AgentSessionStatus::Unavailable | AgentSessionStatus::Stale, _) => {
                controls::disabled_action_button("Unavailable").into()
            }
            (_, AgentSessionTarget::Open(agent_scope)) => {
                let action = open_agent_session_action(details.status, details.native_id.is_some());
                controls::action_button(
                    action.label(),
                    action.message(scope, *agent_scope),
                    ActionKind::Primary,
                )
                .into()
            }
            (_, AgentSessionTarget::Catalog(key)) => controls::action_button(
                "Resume",
                agent_sessions_message(scope, AgentSessionsMessage::Activate(key.clone())),
                ActionKind::Primary,
            )
            .into(),
        };
        let mut identity = column![
            row![
                Icon::Agent.text(),
                column![
                    text(details.title.clone()).size(Typography::TITLE),
                    text(provider_line)
                        .size(Typography::SECONDARY)
                        .color(palette::text_muted()),
                ]
                .spacing(Metrics::SPACE_1)
                .width(Length::Fill),
                controls::metadata_badge(details.status.label().to_owned()),
            ]
            .spacing(Metrics::SPACE_2)
            .align_y(Alignment::Center),
            primary_action,
        ]
        .spacing(Metrics::SPACE_3);
        identity = identity.push(agent_dashboard_field(
            "Folder",
            details.cwd.display().to_string(),
        ));
        if let Some(repository) = &details.repository {
            identity = identity.push(agent_dashboard_field(
                "Repository",
                repository.root.display().to_string(),
            ));
            identity = identity.push(agent_dashboard_field(
                "Branch",
                match &repository.branch {
                    crate::agents::AgentBranchState::Named(branch) => branch.clone(),
                    crate::agents::AgentBranchState::Detached(commit) => {
                        format!("Detached at {commit}")
                    }
                },
            ));
            if let Some(checkout) = details.checkout_label() {
                identity = identity.push(agent_dashboard_field("Checkout", checkout));
            }
            identity = identity.push(agent_dashboard_field(
                "Working tree",
                format!(
                    "{} changed {}",
                    repository.changed_files,
                    if repository.changed_files == 1 {
                        "file"
                    } else {
                        "files"
                    }
                ),
            ));
        } else if project
            .services
            .agent_sessions
            .repository_probe_in_flight_for(&details.cwd)
        {
            identity = identity.push(agent_dashboard_field(
                "Repository",
                "Inspecting checkout…".to_owned(),
            ));
        } else if let Some(error) = project
            .services
            .agent_sessions
            .repository_probe_error_for(&details.cwd)
        {
            identity = identity.push(agent_dashboard_field(
                "Repository",
                format!("Unavailable · {error}"),
            ));
        } else if project
            .services
            .agent_sessions
            .repository_probe_completed_for(&details.cwd)
        {
            identity = identity.push(agent_dashboard_field(
                "Repository",
                "Not in a Git repository".to_owned(),
            ));
        } else {
            identity = identity.push(agent_dashboard_field(
                "Repository",
                "Repository details pending".to_owned(),
            ));
        }
        if let Some(pane) = details.pane_location {
            identity = identity.push(agent_dashboard_field(
                "Location",
                format!("Pane {}", pane.pane_id.0),
            ));
        }
        if let Some(created) = details.created_at_ms {
            identity = identity.push(agent_dashboard_field(
                "Created",
                format_agent_timestamp(created),
            ));
        }
        if let Some(updated) = details.updated_at_ms {
            identity = identity.push(agent_dashboard_field(
                "Last activity",
                format_agent_timestamp(updated),
            ));
        }
        if let Some(native_id) = &details.native_id {
            identity = identity.push(agent_dashboard_field(
                "Session",
                abbreviated_session_id(native_id),
            ));
        }
        scrollable(
            container(identity)
                .width(Length::Fill)
                .padding(Metrics::SPACE_4),
        )
        .style(palette::scrollable)
        .height(Length::Fill)
        .into()
    }

    pub(in crate::app) fn agent_sessions_utility_view(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let inspector = project
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        let search = controls::text_field(
            "Search sessions…",
            inspector.agent_sessions.query.as_str(),
            "agent-sessions-search",
            move |query| agent_sessions_message(scope, AgentSessionsMessage::QueryChanged(query)),
        )
        .width(Length::Fill);
        let descriptors = self.workbench.agent_providers.descriptors();
        let provider_menu = controls::overlay_menu_items_at_width(
            column(
                descriptors
                    .iter()
                    .filter(|descriptor| descriptor.available())
                    .map(|descriptor| {
                        let action = new_agent_command_id(&descriptor.id)
                            .map(|id| {
                                Message::CommandRequested(CommandRequest {
                                    id,
                                    target: self.current_command_target(),
                                })
                            })
                            .unwrap_or_else(|| {
                                agent_sessions_message(
                                    scope,
                                    AgentSessionsMessage::New(descriptor.id.clone()),
                                )
                            });
                        controls::menu_icon_row(
                            Icon::Agent,
                            format!("New {}", descriptor.display_name),
                            action,
                            false,
                        )
                    })
                    .collect::<Vec<_>>(),
            )
            .spacing(0)
            .into(),
            264.0,
        );
        let new_agent = AnchoredPopover::new(
            controls::menu_button(
                controls::MenuButtonRole::Status,
                Icon::Add,
                None,
                "New Agent session",
                controls::MenuButtonState::enabled(inspector.agent_sessions.new_session_menu_open),
                agent_sessions_message(scope, AgentSessionsMessage::ToggleNewMenu),
            ),
            provider_menu,
            inspector.agent_sessions.new_session_menu_open,
            agent_sessions_message(scope, AgentSessionsMessage::DismissNewMenu),
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2);
        let refresh = controls::icon_button(
            Icon::Refresh,
            "Refresh Agent sessions",
            self.command_message("agents.sessions.refresh"),
        );
        let header = container(
            row![search, new_agent, refresh]
                .spacing(Metrics::SPACE_1)
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Metrics::SPACE_2);
        let mut session_list = column![].spacing(0).width(Length::Fill);
        let focused_scope = self.focused_agent_tab(project).map(|(scope, _)| scope);
        let selected_target = inspector.agent_sessions.selected_target.as_ref();
        let open_keys = project
            .general_workspaces()
            .flat_map(|(_, workspace)| workspace.tabs.iter())
            .filter_map(|entry| match &entry.content {
                WorkspaceTab::Agent(tab) => tab.session.clone(),
                WorkspaceTab::Terminal(_) | WorkspaceTab::Editor(_) | WorkspaceTab::Preview(_) => {
                    None
                }
            })
            .collect::<std::collections::HashSet<_>>();
        for descriptor in descriptors {
            let expanded = inspector
                .agent_sessions
                .expanded_providers
                .contains(&descriptor.id);
            session_list = session_list.push(controls::expandable_tree_row(
                descriptor.display_name.to_owned(),
                if expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                0,
                controls::ListRowState::Idle,
                agent_sessions_message(
                    scope,
                    AgentSessionsMessage::ToggleProvider(descriptor.id.clone()),
                ),
            ));
            if !expanded {
                continue;
            }
            if !descriptor.available() {
                session_list = session_list.push(controls::menu_empty_row(
                    descriptor
                        .unavailable_reason
                        .clone()
                        .unwrap_or_else(|| "Provider unavailable".to_owned()),
                ));
                continue;
            }
            let mut rows = Vec::new();
            for (pane_scope, workspace) in project.general_workspaces() {
                for entry in &workspace.tabs {
                    let WorkspaceTab::Agent(tab) = &entry.content else {
                        continue;
                    };
                    if tab.provider != descriptor.id {
                        continue;
                    }
                    let agent_scope = AgentTabScope {
                        workspace: pane_scope,
                        workspace_tab_id: entry.id,
                        agent_tab_id: tab.id,
                    };
                    let status = agent_tab_status(tab);
                    let catalog = tab
                        .session
                        .as_ref()
                        .and_then(|key| project.services.agent_sessions.session(key));
                    let repository_fields = agent_repository_search_fields(
                        project.services.agent_sessions.repository_context(&tab.cwd),
                    );
                    let mut search_fields = vec![status.label(), descriptor.display_name.as_str()];
                    search_fields.extend(repository_fields.iter().map(String::as_str));
                    let score = catalog
                        .and_then(|session| {
                            session.fuzzy_score(&inspector.agent_sessions.query, &search_fields)
                        })
                        .or_else(|| {
                            crate::agents::fuzzy_subsequence_score(
                                &format!(
                                    "{} {} {} {} {}",
                                    descriptor.display_name,
                                    tab.title,
                                    tab.cwd.display(),
                                    status.label(),
                                    repository_fields.join(" ")
                                ),
                                &inspector.agent_sessions.query,
                            )
                        });
                    if score.is_none() {
                        continue;
                    }
                    rows.push(AgentNavigatorRow {
                        target: AgentSessionTarget::Open(agent_scope),
                        title: tab.title.clone(),
                        context: format!("{} · {}", status.label(), compact_path(&tab.cwd)),
                        open_action: Some(open_agent_session_action(status, tab.session.is_some())),
                        focused: focused_scope == Some(agent_scope),
                        created_at_ms: catalog.and_then(|session| session.created_at_ms),
                        stable_id: tab
                            .session
                            .as_ref()
                            .map(|key| key.native_id.clone())
                            .unwrap_or_else(|| format!("agent-tab-{:020}", tab.id)),
                    });
                }
            }
            if let Some(catalog) = project.services.agent_sessions.catalog(&descriptor.id) {
                for session in &catalog.sessions {
                    if session.archived
                        || open_keys.contains(&session.key)
                        || !crate::agents::canonical_path_is_within(
                            &session.cwd,
                            project.inspector_browse_root(),
                        )
                    {
                        continue;
                    }
                    let repository_fields = agent_repository_search_fields(
                        project
                            .services
                            .agent_sessions
                            .repository_context(&session.cwd),
                    );
                    let mut search_fields = vec!["resumable", descriptor.display_name.as_str()];
                    search_fields.extend(repository_fields.iter().map(String::as_str));
                    let score =
                        session.fuzzy_score(&inspector.agent_sessions.query, &search_fields);
                    if score.is_none() {
                        continue;
                    }
                    rows.push(AgentNavigatorRow {
                        target: AgentSessionTarget::Catalog(session.key.clone()),
                        title: session.title.clone(),
                        context: format!("Resumable · {}", compact_path(&session.cwd)),
                        open_action: None,
                        focused: false,
                        created_at_ms: session.created_at_ms,
                        stable_id: session.key.native_id.clone(),
                    });
                }
                if let Some(error) = &catalog.error {
                    session_list = session_list.push(controls::menu_empty_row(format!(
                        "Last refresh failed · {error}"
                    )));
                }
            }
            sort_agent_navigator_rows(&mut rows);
            if rows.is_empty() {
                session_list = session_list.push(controls::menu_empty_row(
                    if inspector.agent_sessions.query.trim().is_empty() {
                        "No sessions in this context"
                    } else {
                        "No matching sessions"
                    },
                ));
            } else {
                for row in rows {
                    let selected = selected_target == Some(&row.target);
                    let activate = row.activation_message(scope);
                    let select_target = row.target.clone();
                    let action_target = row.target.clone();
                    let action_menu_open = inspector
                        .agent_sessions
                        .action_menu_open_for(&action_target);
                    let mut action_rows = Vec::new();
                    match &row.target {
                        AgentSessionTarget::Open(agent_scope) => {
                            let action = row
                                .open_action
                                .expect("open Agent rows must resolve an action");
                            action_rows.push(controls::menu_row(
                                action.label(),
                                action.menu_message(scope, *agent_scope),
                                ActionKind::Neutral,
                            ));
                            action_rows.push(controls::menu_row(
                                "Close Tab",
                                agent_sessions_message(
                                    scope,
                                    AgentSessionsMessage::CloseOpen(*agent_scope),
                                ),
                                ActionKind::Danger,
                            ));
                        }
                        AgentSessionTarget::Catalog(key) => {
                            action_rows.push(controls::menu_row(
                                "Resume",
                                agent_sessions_message(
                                    scope,
                                    AgentSessionsMessage::Activate(key.clone()),
                                ),
                                ActionKind::Neutral,
                            ));
                        }
                    }
                    let action_menu = controls::overlay_menu_items_at_width(
                        column(action_rows).spacing(0).into(),
                        184.0,
                    );
                    let trailing = AnchoredPopover::new(
                        controls::embedded_icon_button(
                            EmbeddedActionRole::ItemTrailing,
                            Icon::More,
                            "Session actions",
                            action_menu_open,
                            agent_sessions_message(
                                scope,
                                AgentSessionsMessage::ToggleActionMenu(action_target.clone()),
                            ),
                        ),
                        action_menu,
                        action_menu_open,
                        agent_sessions_message(scope, AgentSessionsMessage::DismissActionMenu),
                    )
                    .gap(Metrics::SPACE_1)
                    .safety_inset(Metrics::SPACE_2);
                    session_list = session_list.push(controls::agent_session_row(
                        row.title,
                        row.context,
                        selected,
                        row.focused,
                        agent_sessions_message(scope, AgentSessionsMessage::Select(select_target)),
                        activate,
                        trailing.into(),
                    ));
                }
            }
        }
        column![
            header,
            scrollable(session_list)
                .style(palette::scrollable)
                .height(Length::Fill)
        ]
        .spacing(0)
        .height(Length::Fill)
        .into()
    }

    fn agent_session_details_projection(
        &self,
        project: &Project,
        inspector: &InspectorWorkspace,
    ) -> Option<AgentSessionDetailsProjection> {
        let target = inspector
            .agent_sessions
            .selected_target
            .clone()
            .or_else(|| {
                inspector
                    .agent_sessions
                    .selected_session
                    .clone()
                    .map(AgentSessionTarget::Catalog)
            })?;
        let (provider_id, title, status, cwd, pane_location, key) = match &target {
            AgentSessionTarget::Open(agent_scope) => {
                let tab = project
                    .general_at(agent_scope.workspace)?
                    .agent_tab(agent_scope.agent_tab_id)?;
                (
                    tab.provider.clone(),
                    tab.title.clone(),
                    agent_tab_status(tab),
                    tab.cwd.clone(),
                    Some(agent_scope.workspace),
                    tab.session.clone(),
                )
            }
            AgentSessionTarget::Catalog(key) => {
                let session = project.services.agent_sessions.session(key)?;
                (
                    key.provider.clone(),
                    session.title.clone(),
                    AgentSessionStatus::Resumable,
                    session.cwd.clone(),
                    None,
                    Some(key.clone()),
                )
            }
        };
        let descriptor = self
            .workbench
            .agent_providers
            .get(&provider_id)
            .map(|adapter| adapter.descriptor())
            .or_else(|| {
                project
                    .services
                    .agent_sessions
                    .catalog(&provider_id)
                    .map(|catalog| catalog.descriptor.clone())
            })?;
        let status = if descriptor.available() {
            status
        } else {
            AgentSessionStatus::Unavailable
        };
        let catalog = key
            .as_ref()
            .and_then(|key| project.services.agent_sessions.session(key));
        Some(AgentSessionDetailsProjection {
            target,
            provider: descriptor.clone(),
            title,
            status,
            model: catalog.and_then(|session| session.model.clone()),
            cwd: cwd.clone(),
            repository: project
                .services
                .agent_sessions
                .repository_context(&cwd)
                .cloned(),
            pane_location,
            created_at_ms: catalog.and_then(|session| session.created_at_ms),
            updated_at_ms: catalog.and_then(|session| session.updated_at_ms),
            native_id: key.map(|key| key.native_id),
            capabilities: descriptor.capabilities,
        })
    }

    fn focused_agent_tab<'a>(&self, project: &'a Project) -> Option<(AgentTabScope, &'a AgentTab)> {
        project
            .general_workspaces()
            .find_map(|(pane_scope, workspace)| {
                workspace.tabs.iter().find_map(|entry| {
                    let WorkspaceTab::Agent(tab) = &entry.content else {
                        return None;
                    };
                    let agent_scope = AgentTabScope {
                        workspace: pane_scope,
                        workspace_tab_id: entry.id,
                        agent_tab_id: tab.id,
                    };
                    self.focus
                        .is_agent_tab(agent_scope)
                        .then_some((agent_scope, tab))
                })
            })
    }

    pub(in crate::app) fn shared_editor_view(
        &self,
        _inspector_scope: InspectorWorkspaceScope,
        primary_width: f32,
        view_id: EditorViewId,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let Some(scope) = project.editor_view_scope(view_id) else {
            return controls::empty_state("This editor view is no longer available");
        };
        let Some((view, document)) = project.editor_view_at(scope) else {
            return controls::empty_state("This document is no longer available");
        };
        let focused = self.focus.is_document(scope);
        let editor: Element<'_, Message> = if let Some(diff) = &document.comparison {
            DiffViewer::new(diff, true).view(diff, false)
        } else if document.supports_markdown_preview()
            && view.markdown_presentation == MarkdownPresentation::Preview
        {
            let settings = palette::markdown_settings();
            let rendered = document
                .markdown_preview()
                .view(settings)
                .map(Message::MarkdownLinkClicked);
            let content: Element<'_, Message> = if let Some(front_matter) = document.front_matter()
            {
                let disclosure = controls::front_matter_disclosure(
                    front_matter.format.label(),
                    view.front_matter_expanded,
                    Message::EditorViewScoped(
                        scope,
                        Box::new(EditorViewMessage::ToggleFrontMatter),
                    ),
                );
                let mut preview = column![disclosure].spacing(Metrics::SPACE_2);
                if view.front_matter_expanded {
                    preview = preview.push(
                        container(
                            text(front_matter.source.as_str())
                                .font(font::terminal_font())
                                .size(Typography::CODE),
                        )
                        .width(Length::Fill)
                        .padding(Metrics::SPACE_3)
                        .style(palette::mantle),
                    );
                }
                preview.push(rendered).into()
            } else {
                rendered.into()
            };
            container(
                scrollable(
                    container(content)
                        .width(Length::Fill)
                        .max_width(Metrics::DOCUMENT_MAX)
                        .padding(Metrics::SPACE_3),
                )
                .style(palette::scrollable)
                .id(shared_markdown_preview_id(view_id))
                .on_scroll(move |viewport| {
                    Message::EditorViewScoped(
                        scope,
                        Box::new(EditorViewMessage::PreviewScrolled(
                            viewport.relative_offset().y,
                        )),
                    )
                })
                .height(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| palette::pane_body(focused))
            .into()
        } else {
            mouse_area(view.surface.view().map(move |event| {
                Message::EditorViewScoped(scope, Box::new(EditorViewMessage::Editor(event)))
            }))
            .on_right_press(Message::NativeContextMenuRequested(
                NativeContextMenuTarget::Editor(scope),
            ))
            .into()
        };
        let presentation_actions = if document.supports_markdown_preview() {
            vec![controls::MarkdownPresentationControl::view(
                Some(scope),
                view.markdown_presentation == MarkdownPresentation::Raw,
                self.command_message_for_editor("files.markdown.editor", scope),
                self.command_message_for_editor("files.markdown.preview", scope),
            )]
        } else {
            Vec::new()
        };
        let relative_path = document
            .path
            .strip_prefix(project.inspector_browse_root())
            .unwrap_or(&document.path);
        let document_row = controls::DocumentRow::view(
            relative_path,
            primary_width,
            focused,
            presentation_actions,
        );
        let canvas = container(editor)
            .padding(Metrics::CONTENT_PADDING)
            .style(move |_| palette::pane_body(focused))
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true);
        let conflict_prompt: Element<'_, Message> = if let Some(conflict) =
            document.external_conflict
        {
            let label = match conflict {
                ExternalConflict::Modified if document.comparison.is_some() => "− Disk   + Local",
                ExternalConflict::Modified => "Changed on disk",
                ExternalConflict::Deleted => {
                    "This file was deleted on disk. Keep it as a recovery document?"
                }
            };
            let compare: Element<'_, Message> = if conflict == ExternalConflict::Modified {
                controls::action_button(
                    if document.comparison.is_some() {
                        "Back"
                    } else {
                        "Compare"
                    },
                    Message::CompareDisk(scope),
                    ActionKind::Neutral,
                )
                .into()
            } else {
                space().width(0).into()
            };
            container(
                column![
                    text(label).size(Typography::SECONDARY),
                    row![
                        compare,
                        controls::action_button(
                            "Keep Local",
                            Message::ExternalChangeResolved(scope, ExternalDecision::KeepLocal),
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            if conflict == ExternalConflict::Deleted {
                                "Discard Local Copy"
                            } else {
                                "Reload Disk"
                            },
                            Message::ExternalChangeResolved(scope, ExternalDecision::ReloadDisk),
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_1)
                    .align_y(Alignment::Center),
                ]
                .spacing(Metrics::SPACE_1),
            )
            .padding(Metrics::SPACE_2)
            .style(palette::diagnostic_warning_banner)
            .into()
        } else {
            space().height(0).into()
        };
        column![document_row, conflict_prompt, canvas]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub(in crate::app) fn files_utility_view(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let state = &project
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live")
            .files;
        let file_index = project.file_index();
        let filter = controls::file_filter(&state.filter_query, Message::FilterChanged);
        let toolbar = row![
            controls::icon_button(
                Icon::FilePlus,
                "New file",
                self.command_message("files.create-file"),
            ),
            controls::icon_button(
                Icon::FolderPlus,
                "New folder",
                self.command_message("files.create-folder"),
            ),
            controls::icon_button(
                Icon::Save,
                "Save active file",
                self.command_message("files.save"),
            ),
            controls::icon_button(
                Icon::QuickOpen,
                "Quick Open",
                self.command_message("files.quick-open"),
            ),
            controls::icon_button(Icon::More, "More file actions", Message::FileMoreToggled),
        ]
        .spacing(Metrics::SPACE_1);
        let filter = container(filter)
            .height(primitives::StructuralRowRole::DocumentBar.height())
            .width(Length::Fill)
            .align_y(Alignment::Center);
        let mut pinned_controls =
            column![filter, toolbar]
                .spacing(Metrics::SPACE_1)
                .padding(Padding {
                    top: 0.0,
                    ..Padding::from(Metrics::SPACE_2)
                });
        if state.show_more_actions {
            if state.selected_path.is_some() {
                pinned_controls = pinned_controls.push(
                    row![
                        controls::action_button(
                            "Open in Preview",
                            self.command_message("files.open-in-preview"),
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Rename",
                            self.command_message("files.rename-selected"),
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Delete",
                            self.command_message("files.delete-selected"),
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_1),
                );
            } else {
                pinned_controls = pinned_controls.push(
                    text("Select a file or folder first")
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                );
            }
        }
        if let Some(operation) = state.pending_operation.as_ref() {
            if !matches!(operation, PendingFileOperation::Delete(_)) {
                let action = match operation {
                    PendingFileOperation::Rename(_) => "Rename",
                    _ => "Create",
                };
                let prompt = column![
                    controls::text_field(
                        "Name",
                        &state.operation_input,
                        "file-operation-input",
                        Message::FileOperationInputChanged,
                    )
                    .on_submit(Message::FileOperationConfirmed),
                    row![
                        controls::action_button(
                            action,
                            Message::FileOperationConfirmed,
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Cancel",
                            Message::FileOperationCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_1),
                ]
                .spacing(Metrics::SPACE_1);
                pinned_controls = pinned_controls.push(container(prompt).padding(Metrics::SPACE_1));
            }
        }
        if let Some(error) = state.error.as_ref() {
            pinned_controls = pinned_controls.push(
                text(error)
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            );
        }
        let visible = file_index.visible().collect::<Vec<_>>();
        let virtual_plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(
            visible.len(),
            crate::ui::metrics::resolved().dense_row,
            0.0,
            state.tree_scroll_y,
            state.tree_viewport_height.max(320.0),
        );
        let mut file_rows = column![].spacing(0).width(Length::Fill);
        if virtual_plan.leading_space > 0.0 {
            file_rows = file_rows.push(space().height(virtual_plan.leading_space));
        }
        for entry in &visible[virtual_plan.range.clone()] {
            let label = entry
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned();
            let (icon, message) = if entry.is_directory {
                let icon = if file_index.is_expanded(&entry.path) {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                (icon, Message::DirectoryToggled(entry.path.clone()))
            } else {
                (Icon::File, Message::FileOpened(entry.path.clone()))
            };
            let path = entry.path.clone();
            file_rows = file_rows.push(crate::native_caret::accessible(
                format!(
                    "{} {}",
                    if entry.is_directory { "Folder" } else { "File" },
                    label
                ),
                state.selected_path.as_ref() == Some(&entry.path),
                crate::accessibility::Action::Entry(scope, path.clone(), entry.is_directory),
                mouse_area(controls::file_tree_row(
                    label,
                    icon,
                    entry.depth,
                    state.selected_path.as_ref() == Some(&entry.path),
                    message,
                ))
                .on_right_press(Message::NativeContextMenuRequested(
                    NativeContextMenuTarget::FileTree { scope, path },
                )),
            ));
        }
        if virtual_plan.trailing_space > 0.0 {
            file_rows = file_rows.push(space().height(virtual_plan.trailing_space));
        }
        if let crate::files::FileIndexStatus::Ready {
            files: indexed,
            partial: true,
        } = file_index.status
            && !state.filter_query.trim().is_empty()
        {
            file_rows = file_rows.push(
                text(format!("Large folder: filtering the first {indexed} files"))
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            );
        }
        let tree: Element<'_, Message> = scrollable(file_rows)
            .style(palette::scrollable)
            .height(Length::Fill)
            .on_scroll(|viewport| {
                Message::FileTreeViewportChanged(
                    viewport.absolute_offset().y,
                    viewport.bounds().height,
                )
            })
            .into();
        column![
            pinned_controls,
            container(tree)
                .padding([0.0, Metrics::CONTENT_PADDING])
                .height(Length::Fill),
        ]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    pub(in crate::app) fn git_primary_workspace_view(
        &self,
        scope: InspectorWorkspaceScope,
        primary_width: f32,
    ) -> Element<'_, Message> {
        if self.active_project().git_root().is_none() {
            return self.git_repository_onboarding_primary_view();
        }
        self.git_primary_view(scope, primary_width)
    }

    fn git_repository_onboarding_primary_view(&self) -> Element<'_, Message> {
        let project = self.active_project();
        let repository = project.git_repository();
        let path = compact_path(project.inspector_browse_root());
        let pending = repository.initialization_scope.is_some();
        let mut content = column![].spacing(Metrics::SPACE_3).max_width(560);
        match project.git_repository_discovery() {
            crate::git::GitRepositoryDiscovery::NotRepository => {
                content = content
                    .push(text("This folder is not a Git repository").size(Typography::TITLE));
                content = content.push(
                    text(path)
                        .size(Typography::PRIMARY)
                        .color(palette::text_muted()),
                );
                if let Some(error) = repository.initialization_error.as_deref() {
                    content = content.push(
                        text(error)
                            .size(Typography::METADATA)
                            .color(palette::git_removed_text()),
                    );
                }
                let label = if pending {
                    "Initializing…"
                } else if repository.initialization_error.is_some() {
                    "Retry Initialization"
                } else {
                    "Initialize Repository"
                };
                content = content.push(if pending {
                    controls::disabled_action_button(label).width(Length::Shrink)
                } else {
                    controls::action_button(
                        label,
                        self.command_message("git.repository.initialize"),
                        ActionKind::Primary,
                    )
                    .width(Length::Shrink)
                });
                content = content.push(
                    text("Repositories in parent folders are detected automatically.")
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                );
            }
            crate::git::GitRepositoryDiscovery::Unavailable { error } => {
                content = content
                    .push(text("Git repository state is unavailable").size(Typography::TITLE));
                content = content.push(
                    text(path)
                        .size(Typography::PRIMARY)
                        .color(palette::text_muted()),
                );
                content = content.push(
                    text(error)
                        .size(Typography::METADATA)
                        .color(palette::git_removed_text()),
                );
                content = content.push(
                    controls::action_button(
                        "Refresh",
                        self.command_message("git.refresh"),
                        ActionKind::Neutral,
                    )
                    .width(Length::Shrink),
                );
            }
            crate::git::GitRepositoryDiscovery::Found { .. } => {}
        }
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(Metrics::SPACE_5)
            .into()
    }

    fn git_repository_onboarding_utility_view(&self) -> Element<'_, Message> {
        let project = self.active_project();
        let repository = project.git_repository();
        let pending = repository.initialization_scope.is_some();
        let path = compact_path(project.inspector_browse_root());
        let mut repository_rows = column![
            text(match project.git_repository_discovery() {
                crate::git::GitRepositoryDiscovery::NotRepository => "Not initialized",
                crate::git::GitRepositoryDiscovery::Unavailable { .. } => "Unavailable",
                crate::git::GitRepositoryDiscovery::Found { .. } => "Repository detected",
            })
            .size(Typography::PRIMARY),
            text(path)
                .size(Typography::METADATA)
                .color(palette::text_muted()),
        ]
        .spacing(Metrics::SPACE_2);
        match project.git_repository_discovery() {
            crate::git::GitRepositoryDiscovery::NotRepository => {
                if let Some(error) = repository.initialization_error.as_deref() {
                    repository_rows = repository_rows.push(
                        text(error)
                            .size(Typography::METADATA)
                            .color(palette::git_removed_text()),
                    );
                }
                let label = if pending {
                    "Initializing…"
                } else if repository.initialization_error.is_some() {
                    "Retry Initialization"
                } else {
                    "Initialize Repository"
                };
                repository_rows = repository_rows.push(if pending {
                    controls::disabled_action_button(label).width(Length::Fill)
                } else {
                    controls::action_button(
                        label,
                        self.command_message("git.repository.initialize"),
                        ActionKind::Primary,
                    )
                    .width(Length::Fill)
                });
            }
            crate::git::GitRepositoryDiscovery::Unavailable { error } => {
                repository_rows = repository_rows.push(
                    text(error)
                        .size(Typography::METADATA)
                        .color(palette::git_removed_text()),
                );
            }
            crate::git::GitRepositoryDiscovery::Found { .. } => {}
        }
        repository_rows = repository_rows.push(
            controls::action_button(
                "Refresh",
                self.command_message("git.refresh"),
                ActionKind::Neutral,
            )
            .width(Length::Fill),
        );

        let unavailable = column![
            text("Initialize a repository to enable these actions.")
                .size(Typography::METADATA)
                .color(palette::text_muted()),
            controls::disabled_action_button("Choose Branch").width(Length::Fill),
            controls::disabled_action_button("Commit").width(Length::Fill),
            controls::disabled_action_button("Fetch").width(Length::Fill),
            controls::disabled_action_button("Pull").width(Length::Fill),
            controls::disabled_action_button("Push").width(Length::Fill),
        ]
        .spacing(Metrics::SPACE_2);

        column![
            controls::UtilitySection::view("Repository", repository_rows),
            controls::UtilitySection::view("Repository actions", unavailable),
        ]
        .spacing(Metrics::SPACE_2)
        .into()
    }

    pub(in crate::app) fn git_primary_view(
        &self,
        scope: InspectorWorkspaceScope,
        primary_width: f32,
    ) -> Element<'_, Message> {
        let state = &self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live")
            .git;
        let repository = self.active_project().git_repository();
        let Some(_snapshot) = repository.snapshot.as_ref() else {
            return controls::empty_state(if repository.error.is_some() {
                "Git status could not be loaded"
            } else {
                "Loading Git status..."
            });
        };
        let catalog = &repository.catalog;
        let catalog_row_count = state.catalog_row_count(catalog);
        if catalog.records.is_empty()
            && !matches!(
                catalog.phase,
                crate::git::GitCatalogPhase::Indexing { .. }
                    | crate::git::GitCatalogPhase::LoadingInitial
            )
        {
            return controls::empty_state("Working tree is clean");
        }
        if catalog_row_count == 0 && !state.catalog_filter_query.trim().is_empty() {
            return controls::empty_state("No changed files match the current filter");
        }

        let feed_content_width = (primary_width
            - Metrics::SPACE_2
            - Metrics::GIT_REVIEW_SCROLLBAR_GAP
            - Metrics::DIFF_SCROLLBAR)
            .max(0.0);
        let side_by_side = feed_content_width >= Metrics::DIFF_SIDE_BY_SIDE_MIN;
        let mut feed = column![].spacing(Metrics::SPACE_2).width(Length::Fill);
        if matches!(
            repository.catalog.phase,
            crate::git::GitCatalogPhase::Indexing { .. }
                | crate::git::GitCatalogPhase::LoadingInitial
        ) {
            feed = feed.push(
                container(
                    text(format!(
                        "Indexing changes, {} discovered",
                        repository.catalog.discovered()
                    ))
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
                )
                .width(Length::Fill)
                .padding(Metrics::SPACE_2)
                .style(palette::panel),
            );
        }
        let expanded_heights = state
            .expanded_paths
            .iter()
            .filter_map(|path| {
                let logical_index = state.catalog_logical_index(catalog, path)?;
                let review = catalog.records.get(catalog.index_of_path(path)?)?;
                let patch_height = [DiffSource::Staged, DiffSource::Unstaged]
                    .into_iter()
                    .filter_map(|source| {
                        repository
                            .patches
                            .get(&crate::git::GitPatchKey::new(review.path.clone(), source))
                            .and_then(crate::git::GitPatchState::visible_diff)
                    })
                    .map(DiffViewer::embedded_estimated_height)
                    .sum::<f32>();
                Some((logical_index, 116.0 + patch_height))
            })
            .collect::<Vec<_>>();
        let virtual_plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform_with_overrides(
            catalog_row_count,
            56.0,
            Metrics::SPACE_2,
            &expanded_heights,
            state.feed_scroll_y,
            state.feed_viewport_height.max(640.0),
        );
        if virtual_plan.leading_space > 0.0 {
            feed = feed.push(space().height(virtual_plan.leading_space));
        }
        for logical_index in virtual_plan.range.clone() {
            let Some(record_index) = state.catalog_record_index(logical_index) else {
                continue;
            };
            let Some(review) = catalog.records.get(record_index) else {
                continue;
            };
            feed = feed.push(self.git_file_review_section(
                review,
                state,
                repository,
                feed_content_width,
                side_by_side,
            ));
        }
        if virtual_plan.trailing_space > 0.0 {
            feed = feed.push(space().height(virtual_plan.trailing_space));
        }
        let scrollbar = Scrollbar::new()
            .width(Metrics::DIFF_SCROLLBAR)
            .scroller_width(Metrics::DIFF_SCROLLBAR)
            .spacing(0);
        scrollable(container(feed).width(Length::Fill).padding(Padding {
            top: Metrics::SPACE_2,
            right: Metrics::GIT_REVIEW_SCROLLBAR_GAP,
            bottom: Metrics::SPACE_2,
            left: Metrics::SPACE_2,
        }))
        .style(palette::scrollable)
        .id("git-working-tree-feed")
        .on_scroll(|viewport| {
            Message::GitFeedViewportChanged(viewport.absolute_offset().y, viewport.bounds().height)
        })
        .direction(Direction::Vertical(scrollbar))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn git_file_review_section<'a>(
        &self,
        review: &'a crate::git::GitFileReview,
        state: &'a crate::git::GitWorkspaceState,
        repository: &'a crate::git::GitRepositoryService,
        primary_width: f32,
        side_by_side: bool,
    ) -> Element<'a, Message> {
        let expanded = state.expanded_paths.contains(&review.path);
        let selected = state.selected_path.as_ref() == Some(&review.path);
        let stats_state = review.combined_stats_state(repository.stats.get(&review.path));
        let (added, removed) = stats_state.counts().unwrap_or_default();
        let total = added.saturating_add(removed);
        let status = if review.conflicted {
            Some("Conflicted".to_owned())
        } else {
            match stats_state {
                crate::git::GitLineStatsState::Pending => Some("Indexing…".to_owned()),
                crate::git::GitLineStatsState::Binary => Some("Binary".to_owned()),
                crate::git::GitLineStatsState::MetadataOnly => Some("Metadata".to_owned()),
                crate::git::GitLineStatsState::Submodule => Some("Submodule".to_owned()),
                crate::git::GitLineStatsState::Unavailable => Some("Stats unavailable".to_owned()),
                crate::git::GitLineStatsState::Text { .. } if total > 120 => {
                    Some(format!("{total} lines"))
                }
                crate::git::GitLineStatsState::Text { .. } => None,
            }
        };
        let availability = review.action_availability();
        let mutations_enabled = repository.mutation_actions_enabled();
        let stage = availability
            .stage
            .then(|| self.command_message_for_path("git.selected.stage", review.path.clone()));
        let unstage = availability
            .unstage
            .then(|| self.command_message_for_path("git.selected.unstage", review.path.clone()));
        let discard = availability
            .discard
            .then(|| self.command_message_for_path("git.selected.discard", review.path.clone()));
        let delete = availability.delete.then(|| {
            self.command_message_for_path("git.selected.delete-untracked", review.path.clone())
        });
        let header = controls::git_review_file_header(
            review.path.display().to_string(),
            primary_width,
            status,
            added,
            removed,
            expanded,
            selected,
            Message::GitFileExpansionToggled(review.path.clone()),
            controls::GitReviewFileActions {
                stage,
                unstage,
                discard,
                delete,
                open: Message::GitFileOpenRequested(review.path.clone()),
                mutations_enabled,
            },
        );

        let mut section = column![header].spacing(0);
        if expanded {
            if review.conflicted {
                section = section.push(self.git_conflict_card(review, repository));
            } else {
                let mut has_patch_source = false;
                for source in [DiffSource::Staged, DiffSource::Unstaged] {
                    if review.has_source(source) {
                        has_patch_source = true;
                        section = section.push(self.git_patch_subsection(
                            review,
                            source,
                            state,
                            repository,
                            side_by_side,
                        ));
                    }
                }
                if !has_patch_source {
                    section = section.push(controls::empty_state("No textual patch is available."));
                }
            }
        }
        let focus_source = if review.has_source(DiffSource::Unstaged) {
            DiffSource::Unstaged
        } else {
            DiffSource::Staged
        };
        mouse_area(primitives::bordered_card_surface(
            section,
            SurfaceStyle::default()
                .tone(SurfaceTone::Panel)
                .border(BorderRole::Subtle)
                .radius(RadiusRole::Control),
        ))
        .on_press(Message::GitReviewFileFocused(
            review.path.clone(),
            focus_source,
        ))
        .into()
    }

    fn git_conflict_card<'a>(
        &self,
        review: &'a crate::git::GitFileReview,
        repository: &'a crate::git::GitRepositoryService,
    ) -> Element<'a, Message> {
        let Some(merge) = repository.merge_state.as_ref() else {
            return controls::empty_state(
                "This file has unresolved index entries. Open it in the editor to resolve them.",
            );
        };
        let Some(entry) = merge.entries.iter().find(|entry| entry.path == review.path) else {
            return controls::empty_state(
                "Conflict details changed. Refresh the repository before resolving this file.",
            );
        };
        let target_label = format!("Target · {}", merge.target);
        let incoming_label = format!("Incoming · {}", merge.source);
        let preview = if entry.binary {
            controls::empty_state("Binary conflict. Side-by-side text preview is unavailable.")
        } else {
            let target = entry
                .target_text
                .as_deref()
                .unwrap_or("Target-side content is unavailable.");
            let incoming = entry
                .incoming_text
                .as_deref()
                .unwrap_or("Incoming-side content is unavailable.");
            let comparison = crate::git::compare_conflict_text(target, incoming);
            let mut comparison_rows = column![].spacing(0);
            comparison_rows = comparison_rows.push(
                row![
                    container(
                        text(target_label)
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .width(Length::FillPortion(1))
                    .padding(Metrics::SPACE_2)
                    .style(palette::panel),
                    container(
                        text(incoming_label)
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .width(Length::FillPortion(1))
                    .padding(Metrics::SPACE_2)
                    .style(palette::panel),
                ]
                .spacing(Metrics::HAIRLINE),
            );
            for row in comparison.rows {
                let target_line = row
                    .target_line
                    .map(|line| line.to_string())
                    .unwrap_or_default();
                let incoming_line = row
                    .incoming_line
                    .map(|line| line.to_string())
                    .unwrap_or_default();
                let target_text = row.target_text.unwrap_or_default();
                let incoming_text = row.incoming_text.unwrap_or_default();
                let target = container(
                    row![
                        text(target_line)
                            .size(Typography::CODE)
                            .color(palette::text_muted())
                            .width(Length::Fixed(32.0)),
                        text(target_text)
                            .font(crate::font::terminal_font())
                            .size(Typography::CODE)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                            .width(Length::Fill),
                    ]
                    .spacing(Metrics::SPACE_1)
                    .align_y(Alignment::Start),
                )
                .width(Length::FillPortion(1))
                .padding(Padding::from([
                    Metrics::SPACE_1 as u16,
                    Metrics::SPACE_2 as u16,
                ]))
                .style(if row.equal {
                    palette::transparent
                } else {
                    palette::diff_removed
                });
                let incoming = container(
                    row![
                        text(incoming_line)
                            .size(Typography::CODE)
                            .color(palette::text_muted())
                            .width(Length::Fixed(32.0)),
                        text(incoming_text)
                            .font(crate::font::terminal_font())
                            .size(Typography::CODE)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                            .width(Length::Fill),
                    ]
                    .spacing(Metrics::SPACE_1)
                    .align_y(Alignment::Start),
                )
                .width(Length::FillPortion(1))
                .padding(Padding::from([
                    Metrics::SPACE_1 as u16,
                    Metrics::SPACE_2 as u16,
                ]))
                .style(if row.equal {
                    palette::transparent
                } else {
                    palette::diff_added
                });
                comparison_rows =
                    comparison_rows.push(row![target, incoming].spacing(Metrics::HAIRLINE));
            }
            if comparison.truncated {
                comparison_rows = comparison_rows.push(
                    container(
                        text("Conflict preview truncated. Open in editor to review the full file.")
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .width(Length::Fill)
                    .padding(Metrics::SPACE_2),
                );
            }
            container(comparison_rows)
                .width(Length::Fill)
                .style(palette::panel)
                .into()
        };
        let path = review.path.clone();
        let actions = row![
            controls::action_button(
                "Keep Target",
                self.command_message_for_path("git.conflict.use-ours", path.clone()),
                ActionKind::Neutral,
            ),
            controls::action_button(
                "Keep Incoming",
                self.command_message_for_path("git.conflict.use-theirs", path.clone()),
                ActionKind::Neutral,
            ),
            controls::action_button(
                "Open in Editor",
                self.command_message_for_path("git.selected.open", path.clone()),
                ActionKind::Neutral,
            ),
            controls::action_button(
                "Mark Resolved",
                self.command_message_for_path("git.conflict.mark-resolved", path),
                ActionKind::Primary,
            ),
        ]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center);
        column![
            container(
                text(format!("Resolve {} into {}", merge.source, merge.target))
                    .size(Typography::SECONDARY),
            )
            .width(Length::Fill)
            .padding(Metrics::SPACE_2),
            preview,
            container(actions)
                .width(Length::Fill)
                .padding(Metrics::SPACE_2),
        ]
        .spacing(0)
        .into()
    }

    fn git_patch_subsection<'a>(
        &self,
        review: &'a crate::git::GitFileReview,
        source: DiffSource,
        state: &'a crate::git::GitWorkspaceState,
        repository: &'a crate::git::GitRepositoryService,
        side_by_side: bool,
    ) -> Element<'a, Message> {
        let stats = review.stats(source);
        let heading = row![
            text(source.label())
                .size(Typography::METADATA)
                .color(palette::text_muted()),
            space().width(Length::Fill),
        ]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center);
        let key = crate::git::GitPatchKey::new(review.path.clone(), source);
        let body: Element<'_, Message> = if stats.binary {
            controls::empty_state("Binary change. Patch preview is unavailable.")
        } else if review.conflicted {
            controls::empty_state("Conflict requires resolution before review actions.")
        } else {
            match repository.patches.get(&key) {
                Some(crate::git::GitPatchState::Loading) | None => {
                    if repository.mutation_refresh_in_progress() {
                        space().height(0).into()
                    } else {
                        controls::empty_state("Loading patch...")
                    }
                }
                Some(crate::git::GitPatchState::Failed(error)) => container(
                    text(error)
                        .size(Typography::SECONDARY)
                        .color(palette::git_removed_text()),
                )
                .width(Length::Fill)
                .padding(Metrics::SPACE_3)
                .into(),
                Some(
                    crate::git::GitPatchState::Loaded(diff)
                    | crate::git::GitPatchState::Refreshing(diff),
                ) if diff.hunks.is_empty() => {
                    controls::empty_state("No textual patch is available.")
                }
                Some(
                    crate::git::GitPatchState::Loaded(diff)
                    | crate::git::GitPatchState::Refreshing(diff),
                ) => {
                    let viewport = state.diff_viewports.get(&key).copied().unwrap_or_default();
                    let path = diff.path.clone();
                    let source = diff.source;
                    let actions_enabled = repository.mutation_actions_enabled();
                    let actions = diff
                        .hunks
                        .iter()
                        .map(|hunk| {
                            let target = crate::git::GitHunkTarget {
                                path: diff.path.clone(),
                                source: diff.source,
                                fingerprint: hunk.fingerprint,
                            };
                            match diff.source {
                                DiffSource::Staged => DiffHunkActions {
                                    stage: None,
                                    unstage: Some(Message::GitMutationRequested(
                                        crate::git::GitMutation::Hunk(
                                            crate::git::GitHunkMutation::Unstage(target),
                                        ),
                                    )),
                                    revert: None,
                                    enabled: actions_enabled,
                                },
                                DiffSource::Unstaged => DiffHunkActions {
                                    stage: Some(Message::GitMutationRequested(
                                        crate::git::GitMutation::Hunk(
                                            crate::git::GitHunkMutation::Stage(target.clone()),
                                        ),
                                    )),
                                    unstage: None,
                                    revert: Some(Message::GitConfirmationRequested(
                                        GitConfirmation::RevertHunk(target),
                                    )),
                                    enabled: actions_enabled,
                                },
                            }
                        })
                        .collect::<Vec<_>>();
                    DiffViewer::new(diff, self.config.wrap_long_lines)
                        .view_embedded_windowed_with_actions(
                            diff,
                            side_by_side,
                            viewport.offset,
                            viewport.height,
                            &actions,
                            move |offset, height| {
                                Message::GitDiffViewportChanged(
                                    path.clone(),
                                    source,
                                    offset,
                                    height,
                                )
                            },
                        )
                }
            }
        };
        column![
            container(heading)
                .width(Length::Fill)
                .padding(Padding::from([
                    Metrics::SPACE_1 as u16,
                    Metrics::SPACE_2 as u16,
                ]))
                .style(palette::panel),
            body,
        ]
        .spacing(0)
        .into()
    }

    pub(in crate::app) fn git_utility_view(
        &self,
        scope: InspectorWorkspaceScope,
        include_status: bool,
    ) -> Element<'_, Message> {
        if self.active_project().git_root().is_none() {
            return self.git_repository_onboarding_utility_view();
        }
        let state = &self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live")
            .git;
        let repository_state = self.active_project().git_repository();
        let Some(snapshot) = repository_state.snapshot.as_ref() else {
            return controls::UtilitySection::view(
                "Repository",
                column![
                    text("Loading repository state...")
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    controls::action_button(
                        "Refresh",
                        self.command_message("git.refresh"),
                        ActionKind::Neutral,
                    )
                    .width(Length::Fill)
                ]
                .spacing(Metrics::SPACE_2),
            );
        };
        let catalog = &repository_state.catalog;
        let (staged, modified, untracked) = if state.catalog_filter_query.trim().is_empty() {
            (
                catalog.staged_indices(),
                catalog.modified_indices(),
                catalog.untracked_indices(),
            )
        } else {
            (
                state.catalog_filter_staged_indices.as_slice(),
                state.catalog_filter_modified_indices.as_slice(),
                state.catalog_filter_untracked_indices.as_slice(),
            )
        };

        let branch_label = if snapshot.branch.is_empty() {
            "Detached HEAD".to_owned()
        } else {
            snapshot.branch.clone()
        };
        let branch_anchor = controls::menu_button(
            controls::MenuButtonRole::Utility,
            Icon::Git,
            Some(branch_label.clone()),
            "Choose branch",
            controls::MenuButtonState::enabled(state.show_branch_switcher),
            self.command_message("git.branch.choose"),
        );
        let mut branch_rows = column![
            controls::text_field(
                "Search branches…",
                &state.branch_filter_query,
                "git-branch-filter",
                Message::GitBranchFilterChanged,
            ),
            controls::menu_icon_row(
                Icon::Add,
                "New Branch…",
                self.command_message("git.branch.create"),
                false,
            ),
            controls::menu_icon_row(
                Icon::FolderPlus,
                "New Worktree…",
                self.command_message("git.worktree.create"),
                false,
            ),
            primitives::structural_separator(primitives::StructuralSeparatorAxis::Horizontal,),
            controls::menu_empty_row(format!(
                "Current context · {} local · {} remote",
                snapshot.branches.len(),
                snapshot.remote_branches.len()
            )),
            controls::menu_icon_row(
                Icon::Git,
                branch_label.clone(),
                Message::GitBranchMenuDismissed,
                true,
            ),
        ]
        .spacing(0);

        for worktree in snapshot
            .worktrees
            .iter()
            .filter(|worktree| !worktree.current)
        {
            let label = worktree.branch.as_ref().map_or_else(
                || format!("Detached · {}", compact_worktree_path(&worktree.path)),
                |branch| format!("{branch} · {}", compact_worktree_path(&worktree.path)),
            );
            branch_rows = branch_rows.push(controls::menu_icon_row(
                Icon::Folder,
                label,
                Message::GitWorktreeOpenRequested(worktree.path.clone()),
                false,
            ));
        }
        for branch in state.recent_branches.iter().take(5) {
            if branch != &snapshot.branch {
                branch_rows = branch_rows.push(if snapshot.merge_in_progress {
                    controls::menu_empty_row(format!("{branch} · finish merge first"))
                } else {
                    controls::menu_icon_row(
                        Icon::Git,
                        branch.clone(),
                        Message::GitMutationRequested(crate::git::GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Branch(
                                crate::git::GitBranchMutation::Switch {
                                    name: branch.clone(),
                                },
                            ),
                        )),
                        false,
                    )
                });
            }
        }

        branch_rows = branch_rows.push(primitives::structural_separator(
            primitives::StructuralSeparatorAxis::Horizontal,
        ));

        let matches = &state.branch_filter_matches;
        let virtual_plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(
            matches.len(),
            36.0,
            0.0,
            state.branch_scroll_y,
            state.branch_viewport_height.max(320.0),
        );
        let mut virtual_rows = column![].spacing(0);
        if virtual_plan.leading_space > 0.0 {
            virtual_rows =
                virtual_rows.push(space().height(Length::Fixed(virtual_plan.leading_space)));
        }
        if matches.is_empty() {
            virtual_rows =
                virtual_rows.push(controls::menu_empty_row(if state.branch_filter_pending {
                    "Searching branches…"
                } else {
                    "No matching branches"
                }));
        } else {
            for matched in &matches[virtual_plan.range.clone()] {
                if let Some(section) = matched.section.as_ref() {
                    let (collapsed, message) = match section {
                        crate::git::GitBranchCatalogSection::Local => (
                            state.local_branches_collapsed,
                            Message::GitLocalBranchesToggled,
                        ),
                        crate::git::GitBranchCatalogSection::Remote => (
                            state.remote_branches_collapsed,
                            Message::GitRemoteBranchesToggled,
                        ),
                    };
                    virtual_rows = virtual_rows.push(controls::menu_icon_row(
                        if collapsed {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        },
                        format!("{} · {}", matched.name, matched.count),
                        message,
                        false,
                    ));
                    continue;
                }
                let current = !matched.remote && matched.name == snapshot.branch;
                let remote_tracking = matched
                    .remote
                    .then(|| snapshot.remote_branch(&matched.name))
                    .flatten()
                    .and_then(|remote| snapshot.local_tracking_branch_for(remote));
                let remote_worktree = remote_tracking
                    .and_then(|tracking| snapshot.worktree_for_branch(&tracking.local.name));
                let current_remote_tracking =
                    remote_worktree.is_some_and(|worktree| worktree.current);
                let message = if current || current_remote_tracking {
                    Message::GitBranchMenuDismissed
                } else if matched.remote {
                    Message::GitRemoteBranchTrackingRequested(matched.name.clone())
                } else {
                    Message::GitMutationRequested(crate::git::GitMutation::Repository(
                        crate::git::GitRepositoryMutation::Branch(
                            crate::git::GitBranchMutation::Switch {
                                name: matched.name.clone(),
                            },
                        ),
                    ))
                };
                let label = if let Some(tracking) = remote_tracking {
                    if current_remote_tracking {
                        format!("{} · active as {}", matched.name, tracking.local.name)
                    } else if remote_worktree.is_some() {
                        format!("{} · open worktree", matched.name)
                    } else {
                        format!("{} · local {}", matched.name, tracking.local.name)
                    }
                } else if matched.remote {
                    format!("{} · remote only", matched.name)
                } else {
                    matched.name.clone()
                };
                virtual_rows = virtual_rows.push(if matched.remote {
                    controls::menu_icon_row(Icon::Git, label, message, current_remote_tracking)
                } else if snapshot.merge_in_progress && !current {
                    controls::menu_empty_row(format!("{label} · finish merge first"))
                } else {
                    controls::menu_icon_row(Icon::Git, label, message, current)
                });
            }
        }
        if virtual_plan.trailing_space > 0.0 {
            virtual_rows =
                virtual_rows.push(space().height(Length::Fixed(virtual_plan.trailing_space)));
        }
        let virtual_rows = scrollable(virtual_rows)
            .style(palette::scrollable)
            .height(Length::Fixed(320.0))
            .on_scroll(|viewport| {
                Message::GitBranchViewportChanged(
                    viewport.absolute_offset().y,
                    viewport.bounds().height,
                )
            });
        branch_rows = branch_rows.push(virtual_rows);
        let branch_popover = controls::overlay_menu_items_at_width(
            container(branch_rows).max_height(440.0).into(),
            296.0,
        );
        let branch_menu: Element<'_, Message> = AnchoredPopover::new(
            branch_anchor,
            branch_popover,
            state.show_branch_switcher,
            Message::GitBranchMenuDismissed,
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2)
        .into();
        let fetchable_remotes = snapshot
            .remote_catalog
            .iter()
            .filter(|remote| remote.fetch_available)
            .collect::<Vec<_>>();
        let fetch_anchor = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemTrailing,
            Icon::Refresh,
            if fetchable_remotes.len() > 1 {
                "Choose a remote to fetch"
            } else if fetchable_remotes.is_empty() {
                "No configured remote has a usable fetch URL"
            } else {
                "Fetch"
            },
            false,
            !fetchable_remotes.is_empty(),
            self.command_message("git.fetch"),
        );
        let mut ranked_remotes = snapshot
            .remote_catalog
            .iter()
            .filter_map(|remote| {
                if state.remote_filter_query.trim().is_empty() {
                    Some((0_i64, remote))
                } else {
                    crate::agents::fuzzy_subsequence_score(
                        &format!(
                            "{} {} {}",
                            remote.name, remote.fetch_url_display, remote.push_url_display
                        ),
                        state.remote_filter_query.trim(),
                    )
                    .map(|score| (score, remote))
                }
            })
            .collect::<Vec<_>>();
        ranked_remotes.sort_by(|(left_score, left), (right_score, right)| {
            right_score
                .cmp(left_score)
                .then_with(|| left.name.cmp(&right.name))
        });
        let remote_plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(
            ranked_remotes.len(),
            36.0,
            0.0,
            state.remote_scroll_y,
            state.remote_viewport_height.max(220.0),
        );
        let mut remote_rows = column![controls::text_field(
            "Search remotes…",
            &state.remote_filter_query,
            "git-remote-filter",
            Message::GitRemoteFilterChanged,
        )]
        .spacing(Metrics::SPACE_1);
        if remote_plan.leading_space > 0.0 {
            remote_rows =
                remote_rows.push(space().height(Length::Fixed(remote_plan.leading_space)));
        }
        for (_, remote) in &ranked_remotes[remote_plan.range.clone()] {
            remote_rows = remote_rows.push(if remote.fetch_available {
                controls::menu_icon_row(
                    Icon::Git,
                    remote.name.clone(),
                    Message::GitRemoteChosen(remote.name.clone()),
                    state.repository_selected_source.as_deref() == Some(remote.name.as_str()),
                )
            } else {
                controls::menu_empty_row(format!("{} · no fetch URL", remote.name))
            });
        }
        if ranked_remotes.is_empty() {
            remote_rows = remote_rows.push(controls::menu_empty_row("No matching remotes"));
        }
        if remote_plan.trailing_space > 0.0 {
            remote_rows =
                remote_rows.push(space().height(Length::Fixed(remote_plan.trailing_space)));
        }
        let remote_rows = scrollable(remote_rows)
            .style(palette::scrollable)
            .height(Length::Fixed(220.0))
            .on_scroll(|viewport| {
                Message::GitRemoteViewportChanged(
                    viewport.absolute_offset().y,
                    viewport.bounds().height,
                )
            });
        let remote_popover = controls::overlay_menu_items_at_width(
            container(remote_rows).max_height(280.0).into(),
            260.0,
        );
        let fetch: Element<'_, Message> = AnchoredPopover::new(
            fetch_anchor,
            remote_popover,
            state.show_remote_selector
                && state.remote_selector_purpose == crate::git::GitRemoteSelectorPurpose::Fetch,
            Message::GitRemoteSelectorDismissed,
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2)
        .into();
        let pull_request = snapshot
            .tracking
            .local
            .clone()
            .zip(snapshot.tracking.upstream.clone())
            .map(|(local, upstream)| {
                Message::GitMutationRequested(crate::git::GitMutation::Repository(
                    crate::git::GitRepositoryMutation::Remote(
                        crate::git::GitRemoteMutation::PullFastForwardOnly(
                            crate::git::GitPullRequest {
                                local,
                                upstream,
                                relationship: snapshot.tracking.relationship,
                            },
                        ),
                    ),
                ))
            });
        let pull_enabled = !snapshot.merge_in_progress
            && snapshot.tracking.pull_enabled()
            && pull_request.is_some();
        let pull_tooltip = if snapshot.merge_in_progress {
            "Finish or abort the active merge before pulling"
        } else if snapshot.tracking.upstream.is_none() {
            "Configure an upstream before pulling"
        } else if matches!(
            snapshot.tracking.relationship,
            crate::git::GitTrackingRelationship::Diverged { .. }
        ) {
            "Branches diverged; merge or rebase explicitly before pulling"
        } else if matches!(
            snapshot.tracking.relationship,
            crate::git::GitTrackingRelationship::Ahead { .. }
        ) {
            "The local branch is ahead; there is nothing to pull"
        } else if snapshot.tracking.relationship
            == crate::git::GitTrackingRelationship::UpstreamMissing
        {
            "The configured upstream no longer exists; fetch or choose a new upstream"
        } else if snapshot.tracking.relationship == crate::git::GitTrackingRelationship::InSync {
            "Already up to date"
        } else {
            "Pull fast-forward only"
        };
        let pull = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemTrailing,
            Icon::Download,
            pull_tooltip,
            false,
            pull_enabled,
            self.command_message("git.pull"),
        );
        let push_needs_upstream = snapshot.tracking.upstream.is_none()
            || snapshot.tracking.relationship
                == crate::git::GitTrackingRelationship::UpstreamMissing;
        let push_request = (!push_needs_upstream)
            .then(|| {
                snapshot
                    .tracking
                    .local
                    .clone()
                    .zip(snapshot.tracking.upstream.clone())
                    .map(|(local, destination)| {
                        Message::GitMutationRequested(crate::git::GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Remote(
                                crate::git::GitRemoteMutation::Push(crate::git::GitPushRequest {
                                    local,
                                    destination,
                                    set_upstream: false,
                                }),
                            ),
                        ))
                    })
            })
            .flatten();
        let push_setup_available = !snapshot.merge_in_progress
            && snapshot.tracking.local.is_some()
            && push_needs_upstream
            && snapshot
                .remote_catalog
                .iter()
                .any(|remote| remote.push_available);
        let push_request_available = push_request.is_some();
        let push_message = self.command_message("git.push");
        let push_enabled = !snapshot.merge_in_progress
            && (push_setup_available
                || (snapshot.tracking.push_enabled() && push_request_available));
        let push_tooltip = if snapshot.merge_in_progress {
            "Finish or abort the active merge before pushing"
        } else if matches!(
            snapshot.tracking.relationship,
            crate::git::GitTrackingRelationship::Diverged { .. }
        ) {
            "Branches diverged; reconcile them explicitly before pushing"
        } else if snapshot.tracking.relationship
            == crate::git::GitTrackingRelationship::UpstreamMissing
        {
            "Choose a replacement upstream and push"
        } else if snapshot.tracking.upstream.is_none() {
            "Choose a remote and configure an upstream"
        } else if snapshot.tracking.relationship == crate::git::GitTrackingRelationship::InSync {
            "No commits to push"
        } else {
            "Push to the exact configured upstream"
        };
        let push_anchor = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemTrailing,
            Icon::Upload,
            push_tooltip,
            false,
            push_enabled,
            push_message,
        );
        let mut setup_rows = column![controls::text_field(
            "Search remotes…",
            &state.remote_filter_query,
            "git-upstream-remote-filter",
            Message::GitRemoteFilterChanged,
        )]
        .spacing(Metrics::SPACE_1);
        if remote_plan.leading_space > 0.0 {
            setup_rows = setup_rows.push(space().height(Length::Fixed(remote_plan.leading_space)));
        }
        for (_, remote) in &ranked_remotes[remote_plan.range.clone()] {
            setup_rows = setup_rows.push(if remote.push_available {
                controls::menu_icon_row(
                    Icon::Git,
                    remote.name.clone(),
                    Message::GitRemoteChosen(remote.name.clone()),
                    state.repository_selected_source.as_deref() == Some(remote.name.as_str()),
                )
            } else {
                controls::menu_empty_row(format!("{} · no push URL", remote.name))
            });
        }
        if ranked_remotes.is_empty() {
            setup_rows = setup_rows.push(controls::menu_empty_row("No matching remotes"));
        }
        if remote_plan.trailing_space > 0.0 {
            setup_rows = setup_rows.push(space().height(Length::Fixed(remote_plan.trailing_space)));
        }
        let setup_rows = scrollable(setup_rows)
            .style(palette::scrollable)
            .height(Length::Fixed(220.0))
            .on_scroll(|viewport| {
                Message::GitRemoteViewportChanged(
                    viewport.absolute_offset().y,
                    viewport.bounds().height,
                )
            });
        let setup_popover = controls::overlay_menu_items_at_width(
            container(setup_rows).max_height(280.0).into(),
            260.0,
        );
        let push: Element<'_, Message> = AnchoredPopover::new(
            push_anchor,
            setup_popover,
            state.show_remote_selector
                && state.remote_selector_purpose
                    == crate::git::GitRemoteSelectorPurpose::ConfigureUpstream,
            Message::GitRemoteSelectorDismissed,
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2)
        .into();
        let more_anchor = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemTrailing,
            Icon::More,
            "More repository actions",
            state.show_repository_more,
            true,
            Message::GitRepositoryMoreToggled,
        );
        let untracked_paths = untracked
            .iter()
            .filter_map(|index| catalog.records.get(*index))
            .map(|review| review.path.clone())
            .collect::<Vec<_>>();
        let mut more_items = if snapshot.merge_in_progress {
            column![
                controls::menu_empty_row("A merge is in progress"),
                controls::menu_icon_row(
                    Icon::Discard,
                    "Abort Merge…",
                    self.command_message("git.merge.abort"),
                    false,
                ),
            ]
            .spacing(0)
        } else {
            let mut items = column![].spacing(0);
            items = items.push(if snapshot.is_detached() {
                controls::menu_empty_row("Rename unavailable on detached HEAD")
            } else {
                controls::menu_icon_row(
                    Icon::Pencil,
                    "Rename Current Branch…",
                    self.command_message("git.branch.rename-current"),
                    false,
                )
            });
            items
                .push(controls::menu_icon_row(
                    Icon::Git,
                    "Merge Branch…",
                    self.command_message("git.branch.merge"),
                    false,
                ))
                .push(controls::menu_icon_row(
                    Icon::Trash,
                    "Delete Merged Branch…",
                    self.command_message("git.branch.delete-merged"),
                    false,
                ))
                .push(controls::menu_icon_row(
                    Icon::Folder,
                    "Remove Clean Worktree…",
                    self.command_message("git.worktree.delete"),
                    false,
                ))
        };
        more_items = more_items.push(primitives::structural_separator(
            primitives::StructuralSeparatorAxis::Horizontal,
        ));
        more_items = if untracked_paths.is_empty() {
            more_items.push(controls::menu_empty_row("No untracked files to delete"))
        } else {
            more_items.push(controls::menu_icon_row(
                Icon::Trash,
                "Delete All Untracked…",
                self.command_message("git.delete-all-untracked"),
                false,
            ))
        };
        let more_rows: Element<'_, Message> =
            controls::overlay_menu_items_at_width(more_items.into(), 272.0);
        let more: Element<'_, Message> = AnchoredPopover::new(
            more_anchor,
            more_rows,
            state.show_repository_more,
            Message::GitRepositoryMoreDismissed,
        )
        .gap(Metrics::SPACE_1)
        .safety_inset(Metrics::SPACE_2)
        .into();

        let stage_all = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemTrailing,
            Icon::Stage,
            "Stage all changes",
            false,
            !modified.is_empty() || !untracked.is_empty(),
            self.command_message("git.stage-all"),
        );
        let unstage_all = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemTrailing,
            Icon::Unstage,
            "Unstage all changes",
            false,
            !staged.is_empty(),
            self.command_message("git.unstage-all"),
        );
        let discard_all = controls::embedded_icon_button_enabled(
            EmbeddedActionRole::ItemDestructive,
            Icon::Discard,
            "Discard all changes…",
            false,
            !modified.is_empty() || !staged.is_empty(),
            self.command_message("git.discard-all"),
        );

        let commit_enabled = !state.commit_draft.subject.trim().is_empty()
            && !staged.is_empty()
            && repository_state.pending_action.is_none();
        let commit_request = crate::git::GitCommitRequest {
            subject: state.commit_draft.subject.clone(),
            body: state.commit_draft.body.clone(),
            staged_fingerprint: repository_state.mutation_fingerprint(),
        };
        let commit: Element<'_, Message> = if commit_enabled {
            controls::icon_button(
                Icon::Commit,
                "Commit staged changes",
                Message::GitMutationRequested(crate::git::GitMutation::Commit(
                    commit_request.clone(),
                )),
            )
        } else {
            controls::disabled_icon_button(Icon::Commit, "Commit staged changes")
        };

        let mut command_deck = column![].spacing(Metrics::SPACE_2).width(Length::Fill);
        if snapshot.merge_in_progress {
            let (source, target, unresolved) = repository_state.merge_state.as_ref().map_or_else(
                || ("Incoming".to_owned(), snapshot.branch.clone(), 0),
                |merge| {
                    (
                        merge.source.clone(),
                        merge.target.clone(),
                        merge.conflicts.len(),
                    )
                },
            );
            let continue_merge: Element<'_, Message> = if unresolved == 0 {
                controls::action_button(
                    "Continue Merge",
                    self.command_message("git.merge.continue"),
                    ActionKind::Primary,
                )
                .into()
            } else {
                controls::disabled_action_button("Continue Merge").into()
            };
            command_deck = command_deck.push(
                container(
                    column![
                        text(format!("{source} → {target}")).size(Typography::SECONDARY),
                        text(format!(
                            "{unresolved} unresolved conflict{}",
                            if unresolved == 1 { "" } else { "s" }
                        ))
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                        row![
                            continue_merge,
                            controls::action_button(
                                "Abort Merge…",
                                self.command_message("git.merge.abort"),
                                ActionKind::Danger,
                            ),
                        ]
                        .spacing(Metrics::SPACE_1),
                    ]
                    .spacing(Metrics::SPACE_1),
                )
                .width(Length::Fill)
                .padding(Metrics::SPACE_2)
                .style(palette::panel),
            );
        }
        command_deck = command_deck
            .push(
                row![branch_menu]
                    .width(Length::Fill)
                    .align_y(Alignment::Center),
            )
            .push(
                row![
                    row![stage_all, unstage_all, discard_all]
                        .spacing(Metrics::CONTROL_INLINE_GAP)
                        .align_y(Alignment::Center),
                    row![fetch, pull, push, more]
                        .spacing(Metrics::CONTROL_INLINE_GAP)
                        .align_y(Alignment::Center),
                ]
                .width(Length::Fill)
                .spacing(Metrics::SPACE_3)
                .align_y(Alignment::Center),
            )
            .push(
                row![
                    controls::text_field(
                        "Commit subject",
                        &state.commit_draft.subject,
                        "git-commit-input",
                        Message::GitCommitMessageChanged,
                    )
                    .on_submit(Message::GitMutationRequested(
                        crate::git::GitMutation::Commit(commit_request,)
                    ))
                    .width(Length::Fill),
                    controls::icon_button(
                        Icon::Expand,
                        "Edit commit subject and body",
                        self.command_message("git.commit"),
                    ),
                    commit,
                ]
                .spacing(Metrics::SPACE_1)
                .align_y(Alignment::Center),
            )
            .push(controls::text_field(
                "Filter changed files",
                &state.catalog_filter_query,
                "git-catalog-filter",
                Message::GitCatalogFilterChanged,
            ));

        let navigator = column![]
            .spacing(Metrics::SPACE_2)
            .width(Length::Fill)
            .push(self.git_file_group(
                "Staged",
                crate::git::GitCatalogGroup::Staged,
                catalog,
                staged,
                DiffSource::Staged,
                false,
            ))
            .push(self.git_file_group(
                "Changes",
                crate::git::GitCatalogGroup::Changes,
                catalog,
                modified,
                DiffSource::Unstaged,
                false,
            ))
            .push(self.git_file_group(
                "Untracked",
                crate::git::GitCatalogGroup::Untracked,
                catalog,
                untracked,
                DiffSource::Unstaged,
                true,
            ));

        let navigator = scrollable(container(navigator).width(Length::Fill).padding(Padding {
            top: Metrics::SPACE_2,
            right: Metrics::GIT_REVIEW_SCROLLBAR_GAP,
            bottom: Metrics::SPACE_2,
            left: 0.0,
        }))
        .style(palette::scrollable)
        .on_scroll(|viewport| {
            Message::GitUtilityViewportChanged(
                viewport.absolute_offset().y,
                viewport.bounds().height,
            )
        })
        .height(Length::Fill);
        let mut content = column![
            container(command_deck)
                .width(Length::Fill)
                .padding(Metrics::SPACE_2),
            primitives::structural_separator(primitives::StructuralSeparatorAxis::Horizontal,),
            navigator,
        ]
        .spacing(0)
        .height(Length::Fill);
        if include_status {
            content = content.push(self.git_repository_status_view());
        }
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn git_repository_status_view(&self) -> Element<'_, Message> {
        let repository_state = self.active_project().git_repository();
        let (repository_status, status_is_error) =
            if let Some(error) = repository_state.error.as_ref() {
                (error.clone(), true)
            } else if let Some(pending) = repository_state.pending_action.as_ref() {
                (pending.clone(), false)
            } else {
                match repository_state.catalog.phase {
                    crate::git::GitCatalogPhase::LoadingInitial => {
                        ("Loading repository status".to_owned(), false)
                    }
                    crate::git::GitCatalogPhase::Indexing { discovered } => {
                        (format!("Indexing changes, {discovered} discovered"), false)
                    }
                    crate::git::GitCatalogPhase::Complete { total } => (
                        format!("{total} change{}", if total == 1 { "" } else { "s" }),
                        false,
                    ),
                    crate::git::GitCatalogPhase::Failed {
                        last_good,
                        ref error,
                    } => (format!("{error} · {last_good} last-good changes"), true),
                }
            };
        let label = text(repository_status)
            .size(Typography::METADATA)
            .color(if status_is_error {
                palette::git_removed_text()
            } else {
                palette::status_text()
            })
            .wrapping(iced::widget::text::Wrapping::None);
        let content: Element<'_, Message> = if repository_state.network_operation_active() {
            row![
                label,
                space().width(Length::Fill),
                controls::embedded_icon_button(
                    EmbeddedActionRole::ItemTrailing,
                    Icon::Close,
                    "Cancel Git network operation",
                    false,
                    self.command_message("git.cancel"),
                ),
            ]
            .align_y(Alignment::Center)
            .into()
        } else {
            label.into()
        };
        primitives::status_bar_cell(content, Length::Fill)
    }

    pub(in crate::app) fn git_file_group<'a>(
        &'a self,
        title: &'a str,
        catalog_group: crate::git::GitCatalogGroup,
        catalog: &'a crate::git::GitStatusCatalog,
        indices: &'a [usize],
        source: DiffSource,
        untracked: bool,
    ) -> Element<'a, Message> {
        let state = &self.routed_inspector().git;
        let mutations_enabled = self
            .active_project()
            .git_repository()
            .mutation_actions_enabled();
        let collapsed = state.catalog_group_collapsed(catalog_group);
        let group_header = controls::collapsible_section_header(
            title,
            indices.len(),
            !collapsed,
            Message::GitCatalogGroupToggled(catalog_group),
        );
        let mut group = column![group_header].spacing(Metrics::SPACE_1);
        if collapsed {
            return group.into();
        }
        if indices.is_empty() {
            return group
                .push(
                    container(
                        text("None")
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([0.0, Metrics::SPACE_2])),
                )
                .into();
        }

        let entries = state.section_entries(catalog_group, catalog, indices);
        let plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(
            entries.len(),
            Metrics::GIT_UTILITY_ROW,
            Metrics::SPACE_1,
            state.utility_scroll_y,
            state.utility_viewport_height.max(640.0),
        );
        if plan.leading_space > 0.0 {
            group = group.push(space().height(plan.leading_space));
        }
        for entry in &entries[plan.range.clone()] {
            let crate::git::GitCatalogSectionEntry::Record(catalog_index) = entry else {
                let crate::git::GitCatalogSectionEntry::Group { key, count } = entry else {
                    unreachable!("catalog section entries are records or path groups")
                };
                group = group.push(
                    container(controls::collapsible_section_header(
                        format!("{}/", key.path.display()),
                        *count,
                        state.path_group_expanded(key),
                        Message::GitCatalogPathGroupToggled(key.clone()),
                    ))
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 0.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: Metrics::SPACE_2,
                    }),
                );
                continue;
            };
            let Some(review) = catalog.records.get(*catalog_index) else {
                continue;
            };
            let kind = if source == DiffSource::Staged {
                review.staged_kind.as_ref()
            } else {
                review.unstaged_kind.as_ref()
            };
            let Some(_kind) = kind else {
                continue;
            };
            let selected = state.selected_path.as_ref() == Some(&review.path)
                && state.selected_source == Some(source);
            let availability = review.action_availability();
            group = group.push(controls::git_utility_file_row(
                review.path.display().to_string(),
                selected,
                Message::GitFileSelected(review.path.clone(), source),
                controls::GitUtilityFileActions {
                    stage: availability.stage.then(|| {
                        self.command_message_for_path("git.selected.stage", review.path.clone())
                    }),
                    unstage: availability.unstage.then(|| {
                        self.command_message_for_path("git.selected.unstage", review.path.clone())
                    }),
                    discard: availability.discard.then(|| {
                        self.command_message_for_path("git.selected.discard", review.path.clone())
                    }),
                    delete: (availability.delete || untracked).then(|| {
                        self.command_message_for_path(
                            "git.selected.delete-untracked",
                            review.path.clone(),
                        )
                    }),
                    open: self.command_message_for_path("git.selected.open", review.path.clone()),
                    mutations_enabled,
                },
            ));
        }
        if plan.trailing_space > 0.0 {
            group = group.push(space().height(plan.trailing_space));
        }
        group.into()
    }
}

fn abbreviated_session_id(native_id: &str) -> String {
    const KEEP: usize = 12;
    if native_id.chars().count() <= KEEP {
        native_id.to_owned()
    } else {
        format!("{}…", native_id.chars().take(KEEP).collect::<String>())
    }
}

struct AgentNavigatorRow {
    target: AgentSessionTarget,
    title: String,
    context: String,
    open_action: Option<OpenAgentSessionAction>,
    focused: bool,
    created_at_ms: Option<u64>,
    stable_id: String,
}

impl AgentNavigatorRow {
    fn activation_message(&self, inspector_scope: InspectorWorkspaceScope) -> Message {
        match &self.target {
            AgentSessionTarget::Open(agent_scope) => self
                .open_action
                .expect("open Agent rows must resolve an action")
                .message(inspector_scope, *agent_scope),
            AgentSessionTarget::Catalog(key) => {
                agent_sessions_message(inspector_scope, AgentSessionsMessage::Activate(key.clone()))
            }
        }
    }
}

fn sort_agent_navigator_rows(rows: &mut [AgentNavigatorRow]) {
    rows.sort_by(|left, right| {
        right
            .created_at_ms
            .cmp(&left.created_at_ms)
            .then_with(|| left.stable_id.cmp(&right.stable_id))
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenAgentSessionAction {
    Focus,
    Resume,
    StartNew,
}

impl OpenAgentSessionAction {
    const fn label(self) -> &'static str {
        match self {
            Self::Focus => "Focus",
            Self::Resume => "Resume",
            Self::StartNew => "Start New",
        }
    }

    fn message(
        self,
        inspector_scope: InspectorWorkspaceScope,
        agent_scope: AgentTabScope,
    ) -> Message {
        match self {
            Self::Focus => agent_sessions_message(
                inspector_scope,
                AgentSessionsMessage::FocusOpen(agent_scope),
            ),
            Self::Resume | Self::StartNew => Message::PaneWorkspaceScoped(
                agent_scope.workspace,
                Box::new(PaneWorkspaceMessage::ResumeAgent(agent_scope.agent_tab_id)),
            ),
        }
    }

    fn menu_message(
        self,
        inspector_scope: InspectorWorkspaceScope,
        agent_scope: AgentTabScope,
    ) -> Message {
        match self {
            Self::Focus => agent_sessions_message(
                inspector_scope,
                AgentSessionsMessage::FocusOpen(agent_scope),
            ),
            Self::Resume | Self::StartNew => agent_sessions_message(
                inspector_scope,
                AgentSessionsMessage::LaunchOpen(agent_scope),
            ),
        }
    }
}

const fn open_agent_session_action(
    status: AgentSessionStatus,
    has_resumable_session: bool,
) -> OpenAgentSessionAction {
    match status {
        AgentSessionStatus::Exited | AgentSessionStatus::Dormant => {
            if has_resumable_session {
                OpenAgentSessionAction::Resume
            } else {
                OpenAgentSessionAction::StartNew
            }
        }
        AgentSessionStatus::Running
        | AgentSessionStatus::PendingIdentity
        | AgentSessionStatus::Resumable
        | AgentSessionStatus::Unavailable
        | AgentSessionStatus::Stale => OpenAgentSessionAction::Focus,
    }
}

fn agent_repository_search_fields(
    context: Option<&crate::agents::AgentRepositoryContext>,
) -> Vec<String> {
    let Some(context) = context else {
        return Vec::new();
    };
    let branch = match &context.branch {
        crate::agents::AgentBranchState::Named(branch) => branch.clone(),
        crate::agents::AgentBranchState::Detached(commit) => commit.clone(),
    };
    let checkout = match &context.checkout {
        crate::agents::AgentCheckoutKind::MainCheckout => "main checkout".to_owned(),
        crate::agents::AgentCheckoutKind::LinkedWorktree { common_root } => {
            format!("linked worktree {}", common_root.display())
        }
    };
    vec![context.root.display().to_string(), branch, checkout]
}

fn agent_sessions_message(
    scope: InspectorWorkspaceScope,
    message: AgentSessionsMessage,
) -> Message {
    Message::InspectorWorkspaceScoped(
        scope,
        Box::new(InspectorWorkspaceMessage::AgentSessions(message)),
    )
}

fn agent_tab_status(tab: &AgentTab) -> AgentSessionStatus {
    match &tab.runtime {
        AgentRuntimeState::Running(_) if tab.session.is_some() => AgentSessionStatus::Running,
        AgentRuntimeState::Running(_) => AgentSessionStatus::PendingIdentity,
        AgentRuntimeState::Exited(_) => AgentSessionStatus::Exited,
        AgentRuntimeState::Dormant => AgentSessionStatus::Dormant,
    }
}

fn agent_dashboard_field<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    row![
        text(label)
            .size(Typography::METADATA)
            .color(palette::text_muted())
            .width(120),
        text(value).size(Typography::SECONDARY).width(Length::Fill),
    ]
    .spacing(Metrics::SPACE_3)
    .align_y(Alignment::Center)
    .into()
}

fn format_agent_timestamp(timestamp_ms: u64) -> String {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(timestamp_ms);
    let seconds = now_ms.saturating_sub(timestamp_ms) / 1_000;
    match seconds {
        0..=59 => "Just now".to_owned(),
        60..=3_599 => format!("{} minutes ago", seconds / 60),
        3_600..=86_399 => format!("{} hours ago", seconds / 3_600),
        _ => format!("{} days ago", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_agent_timestamps_do_not_expose_raw_epoch_values() {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert_eq!(format_agent_timestamp(now_ms), "Just now");
        assert!(format_agent_timestamp(now_ms - 120_000).contains("minutes ago"));
    }

    #[test]
    fn paused_open_agent_sessions_resume_instead_of_focusing() {
        assert_eq!(
            open_agent_session_action(AgentSessionStatus::Dormant, true),
            OpenAgentSessionAction::Resume
        );
        assert_eq!(
            open_agent_session_action(AgentSessionStatus::Exited, true),
            OpenAgentSessionAction::Resume
        );
        assert_eq!(
            open_agent_session_action(AgentSessionStatus::Exited, false),
            OpenAgentSessionAction::StartNew
        );
        assert_eq!(
            open_agent_session_action(AgentSessionStatus::Running, true),
            OpenAgentSessionAction::Focus
        );
    }

    #[test]
    fn agent_navigator_order_is_creation_stable_and_ignores_focus() {
        let row = |native_id: &str, created_at_ms: Option<u64>, focused: bool| AgentNavigatorRow {
            target: AgentSessionTarget::Catalog(AgentSessionKey {
                provider: AgentProviderId::new("fixture"),
                native_id: native_id.to_owned(),
            }),
            title: native_id.to_owned(),
            context: String::new(),
            open_action: None,
            focused,
            created_at_ms,
            stable_id: native_id.to_owned(),
        };
        let mut rows = vec![
            row("older", Some(100), true),
            row("newer", Some(200), false),
            row("unknown", None, false),
        ];

        sort_agent_navigator_rows(&mut rows);

        assert_eq!(
            rows.iter()
                .map(|row| row.stable_id.as_str())
                .collect::<Vec<_>>(),
            vec!["newer", "older", "unknown"]
        );
    }
}
