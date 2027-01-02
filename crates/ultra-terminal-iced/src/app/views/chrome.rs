use super::*;
use iced::widget::{container, mouse_area, row, scrollable, space, stack, text};

impl App {
    pub(in crate::app) fn pane_tab_presentations(
        &self,
        scope: PaneWorkspaceScope,
    ) -> Vec<PaneTabPresentation> {
        let project = self.active_project();
        let Some(workspace) = project.general_at(scope) else {
            return Vec::new();
        };
        let dragged_tab = self
            .workbench
            .pane_tab_drag
            .as_ref()
            .filter(|drag| drag.dragging)
            .and_then(|drag| match drag.source {
                PaneTabDragSource::General { pane, tab_id } if pane == scope => Some(tab_id),
                PaneTabDragSource::General { .. }
                | PaneTabDragSource::InspectorEditor { .. }
                | PaneTabDragSource::InspectorPreview { .. } => None,
            });
        workspace
            .tabs
            .iter()
            .map(|entry| match &entry.content {
                WorkspaceTab::Terminal(tab) => PaneTabPresentation {
                    id: entry.id,
                    kind: PaneTabKind::Shell,
                    label: workspace::Attention::title(tab.attention(), tab.display_title()),
                    navigator_label: compact_path(&tab.working_directory),
                    tooltip: tab.title_tooltip(),
                    selected: workspace.active_tab_id == Some(entry.id),
                    focused: workspace.active_tab_id == Some(entry.id)
                        && self.focus.is_terminal_tab(TerminalTabScope {
                            workspace: scope,
                            tab_id: tab.id,
                        }),
                    dirty: false,
                    close_enabled: true,
                    dragging: dragged_tab == Some(entry.id),
                },
                WorkspaceTab::Editor(view_id) => {
                    let editor_scope = EditorViewScope {
                        project_id: scope.project_id,
                        pane_id: scope.pane_id,
                        view_id: *view_id,
                    };
                    let document = project
                        .editor_view_at(editor_scope)
                        .map(|(_, document)| document);
                    let label = document
                        .map(|document| document.file_name().to_owned())
                        .unwrap_or_else(|| "Unavailable file".to_owned());
                    PaneTabPresentation {
                        id: entry.id,
                        kind: PaneTabKind::File,
                        navigator_label: label.clone(),
                        label,
                        tooltip: document
                            .map(|document| document.path.display().to_string())
                            .unwrap_or_else(|| {
                                "This editor view is no longer available".to_owned()
                            }),
                        selected: workspace.active_tab_id == Some(entry.id),
                        focused: workspace.active_tab_id == Some(entry.id)
                            && self.focus.is_document(editor_scope),
                        dirty: document.is_some_and(|document| document.is_modified()),
                        close_enabled: true,
                        dragging: dragged_tab == Some(entry.id),
                    }
                }
                WorkspaceTab::Agent(tab) => {
                    let label = workspace::Attention::title(tab.unread, tab.title.clone());
                    PaneTabPresentation {
                        id: entry.id,
                        kind: PaneTabKind::Agent,
                        navigator_label: label.clone(),
                        label,
                        tooltip: format!(
                            "{} · {}{}",
                            tab.provider,
                            tab.cwd.display(),
                            tab.session
                                .as_ref()
                                .map(|session| format!(" · {}", session.native_id))
                                .unwrap_or_default()
                        ),
                        selected: workspace.active_tab_id == Some(entry.id),
                        focused: workspace.active_tab_id == Some(entry.id)
                            && self.focus.is_agent_tab(AgentTabScope {
                                workspace: scope,
                                workspace_tab_id: entry.id,
                                agent_tab_id: tab.id,
                            }),
                        dirty: false,
                        close_enabled: true,
                        dragging: dragged_tab == Some(entry.id),
                    }
                }
                WorkspaceTab::Preview(view_id) => {
                    let preview = project.services.previews.get(*view_id);
                    let label = preview
                        .map(|preview| preview.title.clone())
                        .unwrap_or_else(|| "Unavailable Preview".to_owned());
                    PaneTabPresentation {
                        id: entry.id,
                        kind: PaneTabKind::Preview,
                        navigator_label: label.clone(),
                        label,
                        tooltip: preview
                            .map(|preview| preview.location.display_location())
                            .unwrap_or_else(|| {
                                "This Preview view is no longer available".to_owned()
                            }),
                        selected: workspace.active_tab_id == Some(entry.id),
                        focused: workspace.active_tab_id == Some(entry.id)
                            && self.focus.is_preview(scope.into(), None, *view_id),
                        dirty: false,
                        close_enabled: true,
                        dragging: dragged_tab == Some(entry.id),
                    }
                }
            })
            .collect()
    }

    pub(in crate::app) fn inspector_content_navigation(
        &self,
        scope: InspectorWorkspaceScope,
        inspector_width: f32,
    ) -> Element<'_, Message> {
        let inspector = self
            .active_project()
            .inspector_at(scope)
            .expect("grid-provided Inspector scope must remain live");
        match inspector.mode {
            InspectorMode::Git => controls::ReviewContext::view("Working Tree"),
            InspectorMode::AgentSessions => controls::ReviewContext::view("Agent Sessions"),
            _ => self.shared_editor_content_navigation(scope, inspector_width),
        }
    }

    pub(in crate::app) fn inspector_content_navigation_with_selection(
        &self,
        scope: InspectorWorkspaceScope,
        inspector_width: f32,
        _selected_buffer: Option<usize>,
    ) -> Element<'_, Message> {
        self.inspector_content_navigation(scope, inspector_width)
    }

    pub(in crate::app) fn shared_editor_content_navigation(
        &self,
        inspector_scope: InspectorWorkspaceScope,
        inspector_width: f32,
    ) -> Element<'_, Message> {
        let project = self.active_project();
        let inspector = project
            .inspector_at(inspector_scope)
            .expect("shared editor Inspector scope must remain live");
        let state = &inspector.files;
        let dragged_editor = self
            .workbench
            .pane_tab_drag
            .as_ref()
            .filter(|drag| drag.dragging)
            .and_then(|drag| match drag.source {
                PaneTabDragSource::InspectorEditor { inspector, view_id }
                    if inspector == inspector_scope =>
                {
                    Some(view_id)
                }
                PaneTabDragSource::General { .. }
                | PaneTabDragSource::InspectorEditor { .. }
                | PaneTabDragSource::InspectorPreview { .. } => None,
            });
        let dragged_preview = self
            .workbench
            .pane_tab_drag
            .as_ref()
            .filter(|drag| drag.dragging)
            .and_then(|drag| match drag.source {
                PaneTabDragSource::InspectorPreview { inspector, view_id }
                    if inspector == inspector_scope =>
                {
                    Some(view_id)
                }
                PaneTabDragSource::General { .. }
                | PaneTabDragSource::InspectorEditor { .. }
                | PaneTabDragSource::InspectorPreview { .. } => None,
            });
        let mut tabs = row![]
            .spacing(Metrics::TAB_GAP)
            .height(primitives::StructuralRowRole::ContentTabBar.height())
            .align_y(Alignment::Center);
        let mut content_width = 0.0;
        let mut navigator_items = Vec::new();
        for view_id in state.shared_editor_views.iter().copied() {
            let Some(scope) = project.editor_view_scope(view_id) else {
                continue;
            };
            let Some((_, document)) = project.editor_view_at(scope) else {
                continue;
            };
            let selected = matches!(
                inspector.mode,
                InspectorMode::Files | InspectorMode::SkillsHooks | InspectorMode::Mcp
            ) && state.active_shared_editor_view == Some(view_id);
            let focused = selected && self.focus.is_document(scope);
            let dirty = document.is_modified();
            tabs = if dragged_editor == Some(view_id) {
                let label = controls::resolved_tab_label(
                    document.file_name(),
                    primitives::TabLevel::Content,
                    dirty,
                );
                tabs.push(
                    container(
                        row![
                            Icon::File.text().size(Metrics::ICON),
                            text(label)
                                .size(Typography::PRIMARY)
                                .color(crate::palette::text_muted()),
                        ]
                        .spacing(Metrics::SPACE_2)
                        .align_y(Alignment::Center),
                    )
                    .width(controls::resolved_tab_width(
                        document.file_name(),
                        primitives::TabLevel::Content,
                        dirty,
                    ))
                    .height(primitives::StructuralRowRole::ContentTabBar.height())
                    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
                    .align_y(Alignment::Center)
                    .clip(true)
                    .style(crate::palette::tab_drag_origin),
                )
            } else {
                tabs.push(crate::native_caret::accessible(
                    format!(
                        "Editor {}{}",
                        document.file_name(),
                        if dirty { " modified" } else { "" }
                    ),
                    selected,
                    crate::accessibility::Action::Editor(scope),
                    mouse_area(controls::ContentTab::view_pointer_owned(
                        document.file_name(),
                        selected,
                        focused,
                        dirty,
                        self.command_message_for_editor("pane.tab.close", scope),
                    ))
                    .on_press(Message::Workbench(
                        WorkbenchMessage::InspectorEditorTabPressed(inspector_scope, view_id),
                    ))
                    .on_move(move |position| {
                        Message::Workbench(WorkbenchMessage::InspectorEditorTabPointerMoved(
                            inspector_scope,
                            view_id,
                            position,
                        ))
                    })
                    .interaction(iced::mouse::Interaction::Pointer),
                ))
            };
            content_width += controls::resolved_tab_width(
                document.file_name(),
                primitives::TabLevel::Content,
                dirty,
            );
            let relative_path = document
                .path
                .strip_prefix(project.inspector_browse_root())
                .unwrap_or(&document.path)
                .to_string_lossy()
                .into_owned();
            navigator_items.push(TabNavigatorItem {
                label: document.file_name().to_owned(),
                tooltip: relative_path,
                selected,
                on_select: Some(Message::EditorViewScoped(
                    scope,
                    Box::new(EditorViewMessage::Select),
                )),
            });
        }
        let mut preview_navigator_items = Vec::new();
        for view_id in inspector.previews.views.iter().copied() {
            let Some(preview) = project.services.previews.get(view_id) else {
                continue;
            };
            let selected = inspector.mode == InspectorMode::Preview
                && inspector.previews.active == Some(view_id);
            let focused = selected
                && self.focus.is_preview(
                    inspector_scope.into(),
                    Some(inspector_scope.instance_id),
                    view_id,
                );
            tabs = if dragged_preview == Some(view_id) {
                let label = controls::resolved_tab_label(
                    &preview.title,
                    primitives::TabLevel::Content,
                    false,
                );
                tabs.push(
                    container(
                        row![
                            Icon::Preview.text().size(Metrics::ICON),
                            text(label)
                                .size(Typography::PRIMARY)
                                .color(crate::palette::text_muted()),
                        ]
                        .spacing(Metrics::SPACE_2)
                        .align_y(Alignment::Center),
                    )
                    .width(controls::resolved_tab_width(
                        &preview.title,
                        primitives::TabLevel::Content,
                        false,
                    ))
                    .height(primitives::StructuralRowRole::ContentTabBar.height())
                    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
                    .align_y(Alignment::Center)
                    .clip(true)
                    .style(crate::palette::tab_drag_origin),
                )
            } else {
                tabs.push(crate::native_caret::accessible(
                    format!("Preview {}", preview.title),
                    selected,
                    crate::accessibility::Action::Preview(inspector_scope, view_id),
                    mouse_area(controls::ContentTab::view_pointer_owned(
                        &preview.title,
                        selected,
                        focused,
                        false,
                        Message::InspectorWorkspaceScoped(
                            inspector_scope,
                            Box::new(InspectorWorkspaceMessage::ClosePreview(view_id)),
                        ),
                    ))
                    .on_press(Message::Workbench(
                        WorkbenchMessage::InspectorPreviewTabPressed(inspector_scope, view_id),
                    ))
                    .on_move(move |position| {
                        Message::Workbench(WorkbenchMessage::InspectorPreviewTabPointerMoved(
                            inspector_scope,
                            view_id,
                            position,
                        ))
                    })
                    .interaction(iced::mouse::Interaction::Pointer),
                ))
            };
            content_width +=
                controls::resolved_tab_width(&preview.title, primitives::TabLevel::Content, false);
            preview_navigator_items.push(TabNavigatorItem {
                label: preview.title.clone(),
                tooltip: preview.location.display_location(),
                selected,
                on_select: Some(Message::InspectorWorkspaceScoped(
                    inspector_scope,
                    Box::new(InspectorWorkspaceMessage::SelectPreview(view_id)),
                )),
            });
        }
        preview_navigator_items.insert(
            0,
            TabNavigatorItem {
                label: "New Preview".to_owned(),
                tooltip: "Open a web Preview in the Inspector".to_owned(),
                selected: false,
                on_select: Some(Message::CommandRequested(CommandRequest {
                    id: CommandId("preview.open-in-inspector"),
                    target: CommandTarget {
                        project_id: Some(project.id),
                        inspector: Some(inspector_scope),
                        ..CommandTarget::default()
                    },
                })),
            },
        );
        let tab_count = state.shared_editor_views.len() + inspector.previews.views.len();
        content_width += Metrics::TAB_GAP * tab_count.saturating_sub(1) as f32;
        let available_width = (inspector_width
            - Metrics::INSPECTOR_ACTION_CLUSTER_WIDTH
            - Metrics::SPACE_2
            - Metrics::CONTROL_INLINE_GAP)
            .max(0.0);
        let tab_plan = AdaptiveTabBarPlan::resolve(available_width, content_width, false);
        let viewport: Element<'_, Message> = scrollable(tabs)
            .id("shared-inspector-content-tabs")
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .height(primitives::StructuralRowRole::ContentTabBar.height())
            .width(tab_plan.viewport_width)
            .on_scroll(move |viewport| {
                Message::Workbench(WorkbenchMessage::InspectorEditorTabViewportChanged(
                    inspector_scope,
                    viewport.absolute_offset().x,
                ))
            })
            .into();
        let navigator_menu = TabNavigator::menu(vec![
            TabNavigatorSection {
                label: "Files".to_owned(),
                items: navigator_items,
                empty_label: Some("No files open".to_owned()),
            },
            TabNavigatorSection {
                label: "Previews".to_owned(),
                items: preview_navigator_items,
                empty_label: Some("No previews open".to_owned()),
            },
        ]);
        let navigator: Element<'_, Message> = AnchoredPopover::new(
            controls::icon_button(
                Icon::ChevronDown,
                "Editor tabs",
                Message::InspectorWorkspaceScoped(
                    inspector_scope,
                    Box::new(InspectorWorkspaceMessage::ToggleTabNavigator),
                ),
            ),
            navigator_menu,
            self.inspector_tab_navigator_open_at(inspector_scope),
            Message::InspectorWorkspaceScoped(
                inspector_scope,
                Box::new(InspectorWorkspaceMessage::DismissTabNavigator),
            ),
        )
        .gap(Metrics::POPOVER_GAP)
        .safety_inset(Metrics::POPOVER_SAFETY_INSET)
        .into();
        row![
            space().width(Metrics::TAB_STRIP_LEADING_INSET),
            viewport,
            space().width(Metrics::TAB_GAP),
            container(navigator)
                .width(Metrics::TAB_NAVIGATOR_SLOT)
                .height(primitives::StructuralRowRole::ContentTabBar.height())
                .center(Metrics::TAB_NAVIGATOR_SLOT),
            space().width(Metrics::TAB_GAP),
        ]
        .spacing(0)
        .height(primitives::StructuralRowRole::ContentTabBar.height())
        .align_y(Alignment::Center)
        .width(tab_plan.strip_width)
        .clip(true)
        .into()
    }

    pub(in crate::app) fn workbench_top_chrome_slots(
        &self,
        layout: ShellLayout,
        live_size: Size,
        region_plan: &WorkspaceRegionPlan,
    ) -> WorkbenchTopChromeSlots<'_, Message> {
        let (leading_actions, trailing_actions, _, trailing_reservation) =
            self.workbench_top_chrome_actions(layout, live_size);
        let project = self.active_project();
        let top_edge_panes = region_plan.top_edge_panes().collect::<Vec<_>>();
        let last_index = top_edge_panes.len().saturating_sub(1);
        let design_lab_pane = top_edge_panes.iter().find_map(|pane| {
            matches!(
                project.workbench.pane(pane.pane_id),
                Some(WorkspacePane::General(_))
            )
            .then_some(pane.pane_id)
        });
        let pane_headers = top_edge_panes
            .into_iter()
            .enumerate()
            .filter_map(|(index, pane)| {
                let content = match project.workbench.pane(pane.pane_id)? {
                    WorkspacePane::General(workspace) => {
                        let scope = PaneWorkspaceScope {
                            project_id: project.id,
                            pane_id: pane.pane_id,
                        };
                        WorkbenchHeader::view_pane_actions(
                            self.pane_tab_presentations(scope),
                            self.workbench.agent_providers.descriptors(),
                            scope,
                            pane.bounds.width,
                            if index == 0 {
                                layout.top_chrome_leading_reservation
                            } else {
                                0.0
                            },
                            if index == last_index {
                                trailing_reservation
                            } else {
                                0.0
                            },
                            workspace.presentation.tab_navigator_open,
                            project.general_workspaces().count() > 1,
                            Some(pane.pane_id) == design_lab_pane,
                            true,
                        )
                        .map(move |action| map_scoped_pane_tab_action(scope, action))
                    }
                    WorkspacePane::Inspector(inspector) => {
                        let scope = InspectorWorkspaceScope {
                            project_id: project.id,
                            pane_id: pane.pane_id,
                            instance_id: inspector.id,
                        };
                        let empty_chrome = mouse_area(
                            space()
                                .width(Length::Fill)
                                .height(primitives::StructuralRowRole::WindowTitlebar.height()),
                        )
                        .on_press(Message::WindowDragRequested);
                        primitives::titlebar_slot(
                            stack![
                                empty_chrome,
                                controls::PaneContentNavigation::view(
                                    self.inspector_content_navigation(scope, pane.bounds.width),
                                ),
                            ],
                            Length::Fill,
                        )
                    }
                };
                Some(TopEdgePaneHeader {
                    pane_id: pane.pane_id,
                    width: pane.bounds.width,
                    content,
                })
            })
            .collect();

        WorkbenchTopChromeSlots {
            leading_actions,
            pane_headers,
            trailing_actions,
        }
    }

    pub(in crate::app) fn inspector_header_metrics(
        &self,
        layout: ShellLayout,
        live_size: Size,
    ) -> (bool, f32) {
        let utility_presentation = self
            .inspector_utility_layout_for_size(live_size)
            .presentation;
        let inspector_mode_visible = self.shell.tour.is_some_and(tour::Step::shows_modes)
            || layout.inspector == PanelPresentation::Docked
            || utility_presentation != InspectorUtilityPresentation::Hidden
            || self.shell.state.motion.utility_drawer.is_rendered();
        let trailing_reservation = (if inspector_mode_visible {
            Metrics::INSPECTOR_ACTION_CLUSTER_WIDTH
        } else {
            Metrics::INSPECTOR_VISIBILITY_CLUSTER_WIDTH
        }) + Metrics::SPACE_2;
        (inspector_mode_visible, trailing_reservation)
    }

    pub(in crate::app) fn workbench_top_chrome_actions(
        &self,
        layout: ShellLayout,
        live_size: Size,
    ) -> (Element<'_, Message>, Element<'_, Message>, bool, f32) {
        let project_rail_pinned = layout.project_rail != ProjectRailPresentation::Hidden;
        let project_rail_can_pin =
            project_rail_pinned || self.project_rail_can_pin_at_size(live_size);
        let project_rail_action = controls::animated_chrome_toggle_button(
            "top-chrome-project-rail",
            Icon::Projects,
            if project_rail_pinned {
                "Unpin Projects"
            } else if project_rail_can_pin {
                "Pin Projects"
            } else {
                "Projects cannot be pinned at this width"
            },
            project_rail_pinned,
            controls::AnimatedToggleVisual::new(self.shell.state.motion.project_toggle.value()),
            project_rail_can_pin,
            self.command_message("application.project-rail.toggle"),
        );
        let project_rail_action: Element<'_, Message> = mouse_area(project_rail_action)
            .on_enter(Message::ProjectRailTriggerEntered)
            .on_exit(Message::ProjectRailTriggerExited)
            .into();
        let command_palette_label = self
            .workbench
            .command_registry
            .descriptor(CommandId("application.command-palette.toggle"))
            .and_then(|descriptor| descriptor.effective_shortcut(&self.config))
            .map(|shortcut| format!("Command Palette · {}", shortcut_display(&shortcut)))
            .unwrap_or_else(|| "Command Palette".to_owned());
        let leading_actions = container(
            row![
                space().width(traffic_light_safe_width()),
                space().width(Metrics::CONTROL_GROUP_GAP),
                controls::TitlebarActionCluster::view([
                    controls::branded_chrome_button(
                        "top-chrome-command-palette",
                        command_palette_label,
                        self.command_message("application.command-palette.toggle"),
                    ),
                    project_rail_action,
                    controls::chrome_icon_button(
                        "top-chrome-open-project",
                        Icon::FolderOpen,
                        "Open Project",
                        controls::ControlBehavior::Momentary,
                        true,
                        self.command_message("project.open"),
                    ),
                ]),
            ]
            .spacing(0)
            .align_y(Alignment::Center),
        )
        .height(primitives::StructuralRowRole::WindowTitlebar.height())
        .align_y(Alignment::Center);
        let (inspector_mode_visible, trailing_reservation) =
            self.inspector_header_metrics(layout, live_size);
        let scope = self.active_project().inspector_scope();
        let mode = self.inspector_mode_control(scope);
        let mode: Element<'_, Message> = mouse_area(mode)
            .on_enter(Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::Utility(
                    InspectorUtilityMessage::ContextEntered,
                )),
            ))
            .on_exit(Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::Utility(
                    InspectorUtilityMessage::ContextExited,
                )),
            ))
            .into();
        let inspector_visibility = controls::animated_chrome_toggle_button(
            "top-chrome-inspector",
            Icon::Inspector,
            if self.multi_terminal_workspace_candidate() {
                "Inspector is outside this two-terminal review"
            } else if layout.inspector == PanelPresentation::Docked {
                "Hide Inspector"
            } else {
                "Show Inspector"
            },
            layout.inspector == PanelPresentation::Docked,
            controls::AnimatedToggleVisual::new(self.shell.state.motion.inspector_toggle.value()),
            !self.multi_terminal_workspace_candidate(),
            self.command_message("inspector.toggle"),
        );
        let inspector_visibility = crate::native_caret::accessible(
            "Inspector",
            layout.inspector == PanelPresentation::Docked,
            crate::accessibility::Action::Command("inspector.toggle"),
            inspector_visibility,
        );
        let utility_visible = self.inspector_utility_toggle_is_on_at_size(live_size);
        let utility_available = self.inspector_utility_is_available_at_size(live_size);
        let utility_button = controls::animated_chrome_toggle_button(
            "top-chrome-inspector-utility",
            Icon::UtilityRail,
            if self.multi_terminal_workspace_candidate() {
                "Inspector utility is outside this two-terminal review"
            } else if utility_visible {
                "Hide Inspector utility"
            } else {
                "Show Inspector utility"
            },
            utility_visible,
            controls::AnimatedToggleVisual::new(self.shell.state.motion.utility_toggle.value()),
            !self.multi_terminal_workspace_candidate() && utility_available,
            self.command_message("inspector.utility.toggle"),
        );
        let utility_button = if utility_available {
            crate::native_caret::accessible(
                "Inspector utility",
                utility_visible,
                crate::accessibility::Action::Command("inspector.utility.toggle"),
                utility_button,
            )
        } else {
            utility_button
        };
        let utility: Element<'_, Message> = mouse_area(utility_button)
            .on_enter(Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::Utility(
                    InspectorUtilityMessage::TriggerEntered,
                )),
            ))
            .on_exit(Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::Utility(
                    InspectorUtilityMessage::TriggerExited,
                )),
            ))
            .into();
        let mut inspector_action_items = Vec::with_capacity(3);
        if inspector_mode_visible {
            inspector_action_items.push(mode);
        }
        inspector_action_items.push(inspector_visibility);
        inspector_action_items.push(utility);
        let trailing_actions = controls::TitlebarActionCluster::view(inspector_action_items);
        (
            leading_actions.into(),
            trailing_actions,
            inspector_mode_visible,
            trailing_reservation,
        )
    }
}
