use super::*;
use iced::widget::{column, container, float, mouse_area, responsive, row, space, stack, text};

fn compose_top_chrome<'a>(
    layout: ShellLayout,
    slots: WorkbenchTopChromeSlots<'a, Message>,
) -> Element<'a, Message> {
    let WorkbenchTopChromeSlots {
        leading_actions,
        pane_headers,
        trailing_actions,
    } = slots;
    let rail: Element<'_, Message> = match layout.project_rail {
        ProjectRailPresentation::Docked | ProjectRailPresentation::Collapsed => {
            primitives::titlebar_slot(
                mouse_area(
                    space()
                        .width(Length::Fill)
                        .height(primitives::StructuralRowRole::WindowTitlebar.height()),
                )
                .on_press(Message::WindowDragRequested),
                layout.project_rail_width,
            )
        }
        ProjectRailPresentation::Hidden => space().width(0).into(),
    };
    let mut headers = row![rail]
        .spacing(0)
        .width(Length::Fill)
        .height(primitives::StructuralRowRole::WindowTitlebar.height())
        .align_y(Alignment::Center);
    for header in pane_headers {
        let _pane_id = header.pane_id;
        headers = headers.push(
            container(header.content)
                .width(header.width)
                .height(primitives::StructuralRowRole::WindowTitlebar.height())
                .clip(true),
        );
    }
    // Window movement is owned by explicit empty-chrome hit targets inside the
    // project-rail slot and each top-edge header. Controls remain above them.
    let chrome = primitives::window_titlebar(headers.clip(true));
    let leading_actions = container(leading_actions)
        .height(primitives::StructuralRowRole::WindowTitlebar.height())
        .align_y(Alignment::Center);
    let trailing_actions = container(trailing_actions)
        .width(Length::Fill)
        .height(primitives::StructuralRowRole::WindowTitlebar.height())
        .align_right(Length::Fill)
        .align_y(Alignment::Center)
        .padding(Padding::from([0, Metrics::SPACE_2 as u16]));
    stack![chrome, leading_actions, trailing_actions].into()
}

fn compose_workbench<'a>(
    layout: ShellLayout,
    slots: WorkbenchBaseSlots<'a, Message>,
) -> Element<'a, Message> {
    let WorkbenchBaseSlots {
        top_chrome,
        project_navigation,
        project_workbench,
    } = slots;
    let workbench = project_workbench.content;
    let body: Element<'a, Message> = match layout.project_rail {
        ProjectRailPresentation::Docked => row![project_navigation.docked, workbench]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        ProjectRailPresentation::Collapsed => row![project_navigation.collapsed, workbench]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        ProjectRailPresentation::Hidden => workbench.into(),
    };
    column![top_chrome, body]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn compose_overlays<'a>(
    base: Element<'a, Message>,
    layers: impl IntoIterator<Item = Option<Element<'a, Message>>>,
) -> Element<'a, Message> {
    let mut overlays = OverlayHost::new(base);
    for layer in layers {
        overlays.push(layer);
    }
    overlays.finish()
}

fn shell_view<'a>(
    layout: ShellLayout,
    window_size: Size,
    slots: WorkbenchShellSlots<'a, Message>,
) -> Element<'a, Message> {
    let region_plan = WorkbenchShellRegionPlan::resolve(window_size, layout);
    debug_assert_eq!(
        region_plan.top_chrome.bounds.height,
        primitives::StructuralRowRole::WindowTitlebar.height()
    );

    let WorkbenchShellSlots {
        base,
        foreground,
        overlays,
    } = slots;
    let (surface, overlay_policy) = match foreground {
        Some(foreground) => (foreground.content, foreground.overlay_policy),
        None => (
            compose_workbench(layout, base),
            ForegroundOverlayPolicy::RetainGlobalOverlays,
        ),
    };
    let surface: Element<'a, Message> = container(surface)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(palette::base)
        .into();

    match overlay_policy {
        ForegroundOverlayPolicy::RetainGlobalOverlays => {
            compose_overlays(surface, overlays.into_z_order())
        }
        ForegroundOverlayPolicy::RetainModalAndNotifications => {
            compose_overlays(surface, overlays.into_foreground_z_order())
        }
        ForegroundOverlayPolicy::SuppressGlobalOverlays => surface,
    }
}

impl App {
    pub(in crate::app) fn view(&self) -> Element<'_, Message> {
        crate::native_caret::CaretFrame::new(responsive(move |live_size| {
            self.workbench_view_at_size(live_size)
        }))
        .into()
    }

    pub(in crate::app) fn workbench_view_at_size(&self, live_size: Size) -> Element<'_, Message> {
        self.workbench.live_frame_size.set(live_size);
        if self.workbench.preview_grid.is_some() {
            return self.workspace_grid_preview_view_at_size(live_size);
        }
        let frame = self.workbench_frame_plan(live_size);
        let layout = frame.layout;
        let project = self.active_project();
        let project_id = project.id;
        let active_pane = project.workbench.active_pane;
        let grid = self
            .workbench
            .grids
            .get(&project_id)
            .expect("active project must have a WorkspaceGrid adapter");
        let region_plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        // `responsive` owns the authoritative live frame. Updating existing
        // native surfaces here prevents cached window events from becoming a
        // second geometry clock during AppKit live resize.
        if let Err(error) = crate::preview_bridge::try_sync_preview_surface_geometry(
            &self.preview_surface_projections_at_size(live_size),
        ) {
            eprintln!("Preview geometry synchronization warning: {error}");
        }
        let inspector_region = region_plan
            .pane(project.inspector_scope().pane_id)
            .map(|pane| pane.bounds);
        let utility = frame.utility.layout;
        let grid_content = grid.view(
            &region_plan,
            active_pane,
            |pane_id, _, _| {
                let region = region_plan
                    .pane(pane_id)
                    .expect("visible pane has a region");
                self.production_workspace_pane(region, utility)
            },
            move |pane_id| {
                Message::WorkspacePaneActivated(PaneScope {
                    project_id,
                    pane_id,
                })
            },
        );
        let grid_content: Element<'_, Message> =
            if let Some(review_controls) = self.heterogeneous_pane_review_controls() {
                stack![
                    grid_content,
                    float(
                        container(review_controls)
                            .width(Length::Fill)
                            .align_x(Alignment::Center)
                            .padding(Padding {
                                top: Metrics::SPACE_2,
                                right: 0.0,
                                bottom: 0.0,
                                left: 0.0,
                            }),
                    ),
                ]
                .into()
            } else {
                grid_content
            };
        let foreground = self
            .shell
            .active_foreground()
            .map(|foreground| match foreground {
                ShellForeground::DesignLab => ForegroundSlot {
                    content: self.design_lab_view(),
                    overlay_policy: ForegroundOverlayPolicy::SuppressGlobalOverlays,
                },
                ShellForeground::Preferences => ForegroundSlot {
                    content: self.preferences_view(),
                    overlay_policy: ForegroundOverlayPolicy::RetainModalAndNotifications,
                },
            });

        shell_view(
            layout,
            live_size,
            WorkbenchShellSlots {
                base: WorkbenchBaseSlots {
                    top_chrome: compose_top_chrome(
                        layout,
                        self.workbench_top_chrome_slots(layout, live_size, &region_plan),
                    ),
                    project_navigation: ProjectNavigationSlots {
                        docked: self.sidebar(layout.project_rail_width),
                        collapsed: self.collapsed_sidebar(),
                    },
                    project_workbench: ProjectWorkbenchSlots {
                        content: grid_content,
                    },
                },
                foreground,
                overlays: GlobalOverlaySlots {
                    project_navigation: self.shell_overlay_view_at_size(live_size),
                    resize_boundary: self.workspace_resize_boundary_view(
                        &frame,
                        &region_plan,
                        inspector_region,
                    ),
                    inspector_utility: self.inspector_utility_overlay_view_at_size(live_size),
                    anchored: self.overlay_view(),
                    modal: self
                        .modal_overlay_view()
                        .or_else(|| self.tour_view(live_size, &frame, &region_plan)),
                    interaction: self
                        .pane_tab_drag_overlay_view(live_size)
                        .or_else(|| self.pane_split_drag_overlay_view())
                        .or_else(|| self.split_drag_overlay_view()),
                    notifications: self.notification_stack_view(),
                },
            },
        )
    }

    pub(in crate::app) fn heterogeneous_pane_review_controls(
        &self,
    ) -> Option<Element<'_, Message>> {
        let scenario = self.launch_mode.workbench_scenario()?;
        if scenario.is_git_hunk_actions_candidate() {
            let mut controls = vec![
                text("Layer 8B.2 exact Git mutation review")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                text("Mutation refreshes replace only the changed card in one atomic swap.")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                controls::action_button(
                    "Make selected hunk stale",
                    Message::Workbench(WorkbenchMessage::ReviewMutateGitFixture),
                    ActionKind::Neutral,
                )
                .into(),
                controls::action_button(
                    "Reset isolated repository",
                    Message::Workbench(WorkbenchMessage::ReviewResetScenario),
                    ActionKind::Neutral,
                )
                .into(),
            ];
            let conflict_active = self
                .active_project()
                .root()
                .file_name()
                .is_some_and(|name| name == "git-hunk-conflict");
            let target_name = if conflict_active {
                "git-hunk-actions"
            } else {
                "git-hunk-conflict"
            };
            if conflict_active {
                controls.push(
                    text("Verify no conflict hunk actions, then stage and commit to test hook failure")
                        .size(Typography::METADATA)
                        .color(palette::text_muted())
                        .into(),
                );
            }
            if let Some(project) = self.workbench.projects.iter().find(|project| {
                project
                    .root()
                    .file_name()
                    .is_some_and(|name| name == target_name)
            }) {
                controls.push(
                    controls::action_button(
                        if conflict_active {
                            "Open mutation fixture"
                        } else {
                            "Open conflict fixture"
                        },
                        Message::Workbench(WorkbenchMessage::ProjectSelected(project.id)),
                        ActionKind::Neutral,
                    )
                    .into(),
                );
            }
            return Some(controls::CanvasToolbar::view(controls));
        }
        if scenario.is_git_repository_operations_candidate() {
            return Some(controls::CanvasToolbar::view(vec![
                text("Layer 8B.3 local repository operations review")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                text("Use the Git utility branch menu, More menu, and worktree dialogs.")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
            ]));
        }
        if scenario.is_git_remote_synchronization_candidate() {
            let active_name = self
                .active_project()
                .root()
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("remote synchronization fixture");
            let mut controls = vec![
                text("Layer 8B.3B exact remote synchronization review")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                text(format!("Active state: {active_name}"))
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
            ];
            for (label, project_name) in [
                ("Behind", "git-remote-behind"),
                ("Ahead / Cancel", "git-remote-ahead"),
                ("Diverged", "git-remote-diverged"),
                ("No upstream / Remote-only", "git-remote-no-upstream"),
                ("Up to date", "git-remote-up-to-date"),
                ("Missing upstream / Recover", "git-remote-missing-upstream"),
                ("Unavailable remote / Cached ref", "git-remote-unavailable"),
            ] {
                if let Some(project) = self.workbench.projects.iter().find(|project| {
                    project
                        .root()
                        .file_name()
                        .is_some_and(|name| name == project_name)
                }) {
                    controls.push(
                        controls::action_button(
                            label,
                            Message::Workbench(WorkbenchMessage::ProjectSelected(project.id)),
                            ActionKind::Neutral,
                        )
                        .into(),
                    );
                }
            }
            return Some(controls::CanvasToolbar::view(controls));
        }
        if scenario.is_git_progressive_catalog_candidate() {
            return Some(controls::CanvasToolbar::view(vec![
                text("Layer 8B.1a large repository review")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                controls::action_button(
                    "Refresh unchanged",
                    Message::Workbench(WorkbenchMessage::ReviewRefreshGitFixture),
                    ActionKind::Neutral,
                )
                .into(),
                controls::action_button(
                    "Change one file (watcher)",
                    Message::Workbench(WorkbenchMessage::ReviewMutateGitFixture),
                    ActionKind::Neutral,
                )
                .into(),
            ]));
        }
        if scenario == WorkbenchPreviewScenario::GitReviewFeed {
            return Some(controls::CanvasToolbar::view(vec![
                text("Layer 8A Git review")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                controls::action_button(
                    "Change one file",
                    Message::Workbench(WorkbenchMessage::ReviewMutateGitFixture),
                    ActionKind::Neutral,
                )
                .into(),
            ]));
        }
        if scenario.is_pane_interaction_lifecycle_candidate() {
            return Some(controls::CanvasToolbar::view(vec![
                text("Layer 10 pane interaction lifecycle")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                text("Use each pane menu, drag tabs and dividers, then exercise Close Pane.")
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .into(),
                controls::action_button(
                    "Reset fixture",
                    Message::Workbench(WorkbenchMessage::ReviewResetScenario),
                    ActionKind::Neutral,
                )
                .into(),
            ]));
        }
        (scenario.is_heterogeneous_pane_tabs_candidate()
            || (scenario.is_agent_tabs_candidate() && !scenario.is_agent_sessions_candidate()))
        .then(|| {
            let mut items = vec![
                text(
                    if scenario == WorkbenchPreviewScenario::EmptyPaneLifecycle {
                        "Empty pane lifecycle"
                    } else if scenario.is_agent_tabs_candidate() {
                        "Layer 7C Agent runtime review"
                    } else {
                        "Layer 7B review"
                    },
                )
                .size(Typography::METADATA)
                .color(palette::text_muted())
                .into(),
                controls::action_button(
                    "Split Right",
                    Message::Workbench(WorkbenchMessage::ReviewSplitRight),
                    ActionKind::Neutral,
                )
                .into(),
                controls::action_button(
                    "Split Down",
                    Message::Workbench(WorkbenchMessage::ReviewSplitDown),
                    ActionKind::Neutral,
                )
                .into(),
                controls::action_button(
                    "Move Previous",
                    Message::Workbench(WorkbenchMessage::ReviewMoveActivePrevious),
                    ActionKind::Neutral,
                )
                .into(),
                controls::action_button(
                    "Move Next",
                    Message::Workbench(WorkbenchMessage::ReviewMoveActiveNext),
                    ActionKind::Neutral,
                )
                .into(),
            ];
            if scenario.is_agent_tabs_candidate() {
                let scope = self
                    .active_project()
                    .pane_workspace_scope(self.active_project().workbench.active_pane)
                    .unwrap_or_else(|| self.active_project().primary_pane_scope());
                items.push(
                    controls::action_button(
                        "New Fixture Agent",
                        Message::Workbench(WorkbenchMessage::AgentNewRequested(
                            scope,
                            AgentProviderId::new("mock"),
                        )),
                        ActionKind::Neutral,
                    )
                    .into(),
                );
            } else {
                items.push(
                    controls::action_button(
                        "Open Fixture File",
                        Message::Workbench(WorkbenchMessage::ReviewOpenFixtureDocument),
                        ActionKind::Neutral,
                    )
                    .into(),
                );
            }
            items.push(
                controls::action_button(
                    "Reset",
                    Message::Workbench(WorkbenchMessage::ReviewResetScenario),
                    ActionKind::Neutral,
                )
                .into(),
            );
            controls::CanvasToolbar::view(items)
        })
    }

    pub(in crate::app) fn production_workspace_minimum(
        &self,
        pane_id: WorkspacePaneId,
    ) -> PaneMinimum {
        let project = self.active_project();
        match project.workbench.pane(pane_id) {
            Some(WorkspacePane::General(_)) => PaneMinimum::TERMINAL,
            Some(WorkspacePane::Inspector(_)) => PaneMinimum::INSPECTOR,
            None => PaneMinimum::TERMINAL,
        }
    }

    pub(in crate::app) fn production_workspace_pane(
        &self,
        region: &crate::ui::workspace_grid::PaneRegion,
        utility: crate::ui::layout::UtilityLayout,
    ) -> PaneFrameContent<'_, Message> {
        let pane_id = region.pane_id;
        let primary_width = region.frame.body.width;
        let project = self.active_project();
        match project
            .workbench
            .pane(pane_id)
            .expect("production pane must exist in ProjectWorkbench")
        {
            WorkspacePane::Inspector(inspector) => {
                let scope = InspectorWorkspaceScope {
                    project_id: project.id,
                    pane_id,
                    instance_id: inspector.id,
                };
                PaneFrameContent {
                    header: primitives::pane_tab_bar(
                        self.inspector_content_navigation(scope, primary_width),
                    ),
                    body: self.inspector(scope, primary_width, utility),
                    status: Some(self.inspector_workspace_status(scope, utility)),
                    local_overlay: None,
                }
            }
            WorkspacePane::General(workspace) => {
                let scope = PaneWorkspaceScope {
                    project_id: project.id,
                    pane_id,
                };
                PaneFrameContent {
                    header: WorkbenchHeader::view_pane_actions(
                        self.pane_tab_presentations(scope),
                        self.workbench.agent_providers.descriptors(),
                        scope,
                        primary_width,
                        0.0,
                        0.0,
                        workspace.presentation.tab_navigator_open,
                        project.general_workspaces().count() > 1,
                        false,
                        false,
                    )
                    .map(move |action| map_scoped_pane_tab_action(scope, action)),
                    body: primitives::workspace_body(
                        self.pane_workspace(scope, primary_width),
                        primitives::CornerMask::ALL,
                    ),
                    status: Some(self.pane_workspace_status_for(scope)),
                    local_overlay: None,
                }
            }
        }
    }

    pub(in crate::app) fn workspace_grid_preview_view_at_size(
        &self,
        live_size: Size,
    ) -> Element<'_, Message> {
        let frame = self.workbench_frame_plan(live_size);
        let layout = frame.layout;
        let scenario = self
            .launch_mode
            .workbench_scenario()
            .expect("WorkspaceGrid preview requires a fixture scenario");
        let grid = self
            .workbench
            .preview_grid
            .as_ref()
            .expect("WorkspaceGrid preview requires grid state");
        let active_pane = self
            .workbench
            .preview_active
            .or_else(|| scenario.workspace_grid_initial_pane())
            .expect("WorkspaceGrid preview requires an active pane");
        let workspace_bounds = Rectangle {
            x: layout.terminal_rect.x,
            y: Metrics::HEADER,
            width: layout.terminal_rect.width,
            height: (live_size.height - Metrics::HEADER).max(0.0),
        };
        let region_plan = WorkspaceRegionPlan::resolve(
            grid.layout(),
            workspace_bounds,
            self.window.backing_scale,
            |pane_id| self.workspace_grid_preview_minimum(scenario, pane_id),
        );
        let (leading_actions, trailing_actions, _, _) =
            self.workbench_top_chrome_actions(layout, live_size);
        let top_chrome = compose_top_chrome(
            layout,
            WorkbenchTopChromeSlots {
                leading_actions,
                pane_headers: vec![TopEdgePaneHeader {
                    pane_id: active_pane,
                    width: frame.regions.project_workbench.bounds.width,
                    content: self.workspace_grid_preview_top_chrome(
                        scenario,
                        &region_plan,
                        active_pane,
                    ),
                }],
                trailing_actions,
            },
        );
        let pane_widths = region_plan
            .panes
            .iter()
            .map(|pane| (pane.pane_id, pane.frame.body.width))
            .collect::<HashMap<_, _>>();
        let mut boundaries = frame.regions.structural_boundaries.clone();
        boundaries.extend(region_plan.structural_boundaries.iter().cloned());
        let grid_content = grid.view(
            &region_plan,
            active_pane,
            move |pane_id, placement, active| {
                let primary_width = pane_widths.get(&pane_id).copied().unwrap_or_default();
                self.workspace_grid_preview_pane(
                    scenario,
                    pane_id,
                    placement,
                    active,
                    primary_width,
                )
            },
            Message::WorkspacePreviewPaneActivated,
        );
        shell_view(
            layout,
            live_size,
            WorkbenchShellSlots {
                base: WorkbenchBaseSlots {
                    top_chrome,
                    project_navigation: ProjectNavigationSlots {
                        docked: self.sidebar(layout.project_rail_width),
                        collapsed: self.collapsed_sidebar(),
                    },
                    project_workbench: ProjectWorkbenchSlots {
                        content: grid_content,
                    },
                },
                foreground: None,
                overlays: GlobalOverlaySlots {
                    project_navigation: self.shell_overlay_view_at_size(live_size),
                    resize_boundary: self
                        .static_workspace_boundaries_view(frame.window, boundaries),
                    inspector_utility: None,
                    anchored: self.overlay_view(),
                    modal: self.modal_overlay_view(),
                    interaction: None,
                    notifications: self.notification_stack_view(),
                },
            },
        )
    }

    pub(in crate::app) fn workspace_grid_preview_minimum(
        &self,
        scenario: WorkbenchPreviewScenario,
        pane_id: WorkspacePaneId,
    ) -> PaneMinimum {
        match scenario.workspace_pane_kind(pane_id) {
            Some(FixtureWorkspacePaneKind::TerminalA | FixtureWorkspacePaneKind::TerminalB) => {
                PaneMinimum::TERMINAL
            }
            Some(
                FixtureWorkspacePaneKind::FilesA
                | FixtureWorkspacePaneKind::FilesB
                | FixtureWorkspacePaneKind::Git,
            ) => PaneMinimum::INSPECTOR,
            None => PaneMinimum::TERMINAL,
        }
    }

    pub(in crate::app) fn workspace_grid_preview_top_chrome(
        &self,
        scenario: WorkbenchPreviewScenario,
        plan: &WorkspaceRegionPlan,
        active_pane: WorkspacePaneId,
    ) -> Element<'_, Message> {
        let header_height = primitives::StructuralRowRole::PaneTabBar.height();
        let mut headers = row![].spacing(0).height(header_height);
        for pane in plan.top_edge_panes() {
            let Some(kind) = scenario.workspace_pane_kind(pane.pane_id) else {
                continue;
            };
            headers = headers.push(
                container(self.workspace_grid_preview_header(
                    kind,
                    pane.pane_id == active_pane,
                    pane.bounds.width,
                ))
                .width(pane.bounds.width)
                .height(header_height)
                .clip(true),
            );
        }
        container(headers)
            .width(Length::Fill)
            .height(header_height)
            .clip(true)
            .into()
    }

    pub(in crate::app) fn workspace_grid_preview_pane(
        &self,
        scenario: WorkbenchPreviewScenario,
        pane_id: WorkspacePaneId,
        _placement: PaneHeaderPlacement,
        active: bool,
        primary_width: f32,
    ) -> PaneFrameContent<'_, Message> {
        let kind = scenario
            .workspace_pane_kind(pane_id)
            .expect("fixture pane must have a declared kind");
        PaneFrameContent {
            header: self.workspace_grid_preview_header(kind, active, primary_width),
            body: primitives::workspace_body(
                self.workspace_grid_preview_body(kind, active, primary_width),
                primitives::CornerMask::ALL,
            ),
            status: Some(primitives::status_bar_cell(
                row![
                    text(kind.status())
                        .size(Typography::METADATA)
                        .width(Length::Fill)
                        .wrapping(iced::widget::text::Wrapping::None),
                    text(if active { "Active pane" } else { "" })
                        .size(Typography::METADATA)
                        .color(palette::status_text()),
                ]
                .spacing(Metrics::SPACE_2)
                .align_y(Alignment::Center),
                Length::Fill,
            )),
            local_overlay: None,
        }
    }

    pub(in crate::app) fn workspace_grid_preview_header(
        &self,
        kind: FixtureWorkspacePaneKind,
        active: bool,
        primary_width: f32,
    ) -> Element<'_, Message> {
        let content: Element<'_, Message> = match kind {
            FixtureWorkspacePaneKind::TerminalA | FixtureWorkspacePaneKind::TerminalB => row![
                space().width(Metrics::TAB_STRIP_LEADING_INSET),
                controls::WorkspaceTab::view(
                    kind.label(),
                    kind.label(),
                    active,
                    false,
                    Message::WorkspacePreviewPaneActivated(match kind {
                        FixtureWorkspacePaneKind::TerminalA => {
                            crate::fixture::LAYER_4_TERMINAL_A
                        }
                        FixtureWorkspacePaneKind::TerminalB => {
                            crate::fixture::LAYER_4_TERMINAL_B
                        }
                        _ => unreachable!(),
                    }),
                    Message::WorkspacePreviewPaneActivated(match kind {
                        FixtureWorkspacePaneKind::TerminalA => {
                            crate::fixture::LAYER_4_TERMINAL_A
                        }
                        FixtureWorkspacePaneKind::TerminalB => {
                            crate::fixture::LAYER_4_TERMINAL_B
                        }
                        _ => unreachable!(),
                    }),
                ),
            ]
            .spacing(0)
            .height(primitives::StructuralRowRole::PaneTabBar.height())
            .align_y(Alignment::Center)
            .into(),
            FixtureWorkspacePaneKind::FilesA | FixtureWorkspacePaneKind::FilesB => {
                let (buffer_index, pane_id) = match kind {
                    FixtureWorkspacePaneKind::FilesA => (0, crate::fixture::LAYER_4_FILES_A),
                    FixtureWorkspacePaneKind::FilesB => (1, crate::fixture::LAYER_4_FILES_B),
                    _ => unreachable!(),
                };
                self.inspector_content_navigation_with_selection(
                    self.active_project().inspector_scope(),
                    primary_width,
                    Some(buffer_index),
                )
                .map(move |_| Message::WorkspacePreviewPaneActivated(pane_id))
            }
            FixtureWorkspacePaneKind::Git => controls::ReviewContext::view(kind.label()),
        };
        primitives::pane_tab_bar(content)
    }

    pub(in crate::app) fn workspace_grid_preview_body(
        &self,
        kind: FixtureWorkspacePaneKind,
        active: bool,
        primary_width: f32,
    ) -> Element<'_, Message> {
        let focus_row_height = metrics::resolved().control;
        let active_badge: Element<'_, Message> = if active {
            controls::metadata_badge("Focused".to_owned()).into()
        } else {
            space().width(0).into()
        };
        let body: Element<'_, Message> = match kind {
            FixtureWorkspacePaneKind::TerminalA | FixtureWorkspacePaneKind::TerminalB => {
                let (directory, command, output) = match kind {
                    FixtureWorkspacePaneKind::TerminalA => (
                        "~/Development/fixture/api",
                        "cargo run",
                        "API listening on http://127.0.0.1:3000",
                    ),
                    FixtureWorkspacePaneKind::TerminalB => (
                        "~/Development/fixture/tests",
                        "cargo test",
                        "test result: ok. 42 passed; 0 failed",
                    ),
                    _ => unreachable!(),
                };
                container(
                    column![
                        row![
                            text("Terminal Workspace")
                                .size(Typography::SECONDARY)
                                .color(palette::text_muted()),
                            space().width(Length::Fill),
                            active_badge,
                        ]
                        .height(focus_row_height)
                        .align_y(Alignment::Center),
                        text(format!("{directory}  $ {command}"))
                            .font(font::terminal_font())
                            .size(Typography::PRIMARY),
                        text(output)
                            .font(font::terminal_font())
                            .size(Typography::PRIMARY)
                            .color(palette::git_added_text()),
                        text("❯ ")
                            .font(font::terminal_font())
                            .size(Typography::PRIMARY)
                            .color(palette::git_added_text()),
                    ]
                    .spacing(Metrics::SPACE_2),
                )
                .padding(Metrics::SPACE_3)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::base)
                .into()
            }
            FixtureWorkspacePaneKind::FilesA | FixtureWorkspacePaneKind::FilesB => {
                let (view_index, pane_id) = match kind {
                    FixtureWorkspacePaneKind::FilesA => (0, crate::fixture::LAYER_4_FILES_A),
                    FixtureWorkspacePaneKind::FilesB => (1, crate::fixture::LAYER_4_FILES_B),
                    _ => unreachable!(),
                };
                let inspector_scope = self.active_project().inspector_scope();
                let Some(view_id) = self
                    .active_project()
                    .inspector_at(inspector_scope)
                    .and_then(|inspector| {
                        inspector.files.shared_editor_views.get(view_index).copied()
                    })
                else {
                    return controls::empty_state("Fixture editor view unavailable");
                };
                self.shared_editor_view(inspector_scope, primary_width, view_id)
                    .map(move |message| match message {
                        Message::Workbench(WorkbenchMessage::EditorViewScoped(_, ref event))
                            if matches!(
                                event.as_ref(),
                                EditorViewMessage::Editor(editor_event)
                                    if workspace_preview_editor_activates(editor_event)
                            ) =>
                        {
                            Message::WorkspacePreviewPaneActivated(pane_id)
                        }
                        _ => Message::NotificationTick,
                    })
            }
            FixtureWorkspacePaneKind::Git => {
                let scope = self.active_project().inspector_scope();
                self.git_primary_workspace_view(scope, primary_width)
                    .map(move |message| map_scoped_inspector_compatibility(scope, message))
            }
        };
        body
    }

    pub(in crate::app) fn static_workspace_boundaries_view(
        &self,
        window: Rectangle,
        boundaries: Vec<StructuralBoundary>,
    ) -> Option<Element<'_, Message>> {
        let mut layers: Vec<Element<'_, Message>> = Vec::new();
        for boundary in boundaries {
            let (visual_bounds, _) = boundary.bounds_at_scale(self.window.backing_scale);
            let line = container("")
                .width(visual_bounds.width)
                .height(visual_bounds.height)
                .style(palette::boundary_style(boundary.interaction));
            layers.push(
                container(line)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(Padding {
                        top: visual_bounds.y,
                        right: (window.width - visual_bounds.x - visual_bounds.width).max(0.0),
                        bottom: (window.height - visual_bounds.y - visual_bounds.height).max(0.0),
                        left: visual_bounds.x,
                    })
                    .into(),
            );
        }
        (!layers.is_empty()).then(|| {
            stack(layers)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        })
    }
}
