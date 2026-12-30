use super::*;

impl App {
    pub(in crate::app) fn shell_policy(&self) -> ShellPolicy {
        ShellPolicy {
            project_rail_intent: self.shell.state.project_rail_intent,
            inspector_intent: self.active_project().inspector_placement().intent,
            utility_intent: self.routed_inspector().utility_intent,
            preferred_project_rail_width: self.config.project_rail_width_px,
            preferred_inspector_fraction: self
                .active_project()
                .inspector_placement()
                .preferred_fraction,
            inspector_utility_auto_hide_width: self.config.inspector_utility_auto_hide_width_px,
        }
    }

    pub(in crate::app) fn inspector_utility_reveal_state(&self) -> InspectorUtilityRevealState {
        self.routed_inspector().presentation.utility_reveal
    }

    pub(in crate::app) fn inspector_utility_reveal_state_mut(
        &mut self,
    ) -> &mut InspectorUtilityRevealState {
        &mut self.routed_inspector_mut().presentation.utility_reveal
    }

    pub(in crate::app) fn inspector_tab_navigator_open(&self) -> bool {
        self.routed_inspector().presentation.tab_navigator_open
    }

    pub(in crate::app) fn inspector_tab_navigator_open_at(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> bool {
        self.active_project()
            .inspector_at(scope)
            .is_some_and(|inspector| inspector.presentation.tab_navigator_open)
    }

    pub(in crate::app) fn set_inspector_tab_navigator_open(&mut self, open: bool) {
        self.routed_inspector_mut().presentation.tab_navigator_open = open;
    }

    pub(in crate::app) fn workbench_frame_plan(&self, live_size: Size) -> WorkbenchFramePlan {
        WorkbenchFramePlan::resolve(
            live_size,
            self.shell_policy(),
            self.shell.state.presentation,
            self.inspector_utility_reveal_state().reveal(),
            self.window.backing_scale,
        )
    }

    pub(in crate::app) fn workbench_layout_for_size(&self, live_size: Size) -> ShellLayout {
        self.workbench_frame_plan(live_size).layout
    }

    pub(in crate::app) fn workbench_layout(&self) -> ShellLayout {
        self.workbench_layout_for_size(self.window.last_reported_size)
    }

    pub(in crate::app) fn project_rail_can_pin(&self) -> bool {
        self.project_rail_can_pin_at_size(self.window.last_reported_size)
    }

    pub(in crate::app) fn project_rail_can_pin_at_size(&self, live_size: Size) -> bool {
        ShellLayout::resolve(
            WindowMetrics {
                width: live_size.width,
                height: live_size.height,
            },
            ProjectRailIntent::Pinned,
            self.active_project().inspector_placement().intent,
            self.config.project_rail_width_px,
            self.active_project()
                .inspector_placement()
                .preferred_fraction,
            self.shell.state.presentation.project_rail,
        )
        .project_rail
            != ProjectRailPresentation::Hidden
    }

    pub(in crate::app) fn refresh_shell_layout(&mut self) {
        let next = ShellLayout::resolve(
            WindowMetrics {
                width: self.window.last_reported_size.width,
                height: self.window.last_reported_size.height,
            },
            self.shell.state.project_rail_intent,
            self.active_project().inspector_placement().intent,
            self.config.project_rail_width_px,
            self.active_project()
                .inspector_placement()
                .preferred_fraction,
            self.shell.state.presentation.project_rail,
        );
        self.shell.state.presentation.project_rail = Some(next.project_rail);
        self.shell.state.presentation.inspector = next.inspector;
        let utility = ShellLayout::resolve_utility_with_auto_hide_width(
            next.terminal_rect.width + next.inspector_width,
            next.inspector_rect.map(|rect| rect.width),
            self.active_project()
                .inspector_placement()
                .preferred_fraction,
            self.config.inspector_utility_auto_hide_width_px,
            self.routed_inspector().utility_intent,
            self.inspector_utility_reveal_state().reveal(),
            Some(self.shell.state.presentation.utility),
        );
        if !utility.overlay_available {
            self.inspector_utility_reveal_state_mut().close();
            self.shell.state.motion.utility_drawer.snap_hidden();
        }
        self.shell.state.presentation.utility = utility.presentation;
        match utility.presentation {
            InspectorUtilityPresentation::WorkspaceOverlay => {
                self.shell.state.motion.utility_drawer.set_visible(true)
            }
            InspectorUtilityPresentation::DockedInInspector => {
                self.inspector_utility_reveal_state_mut().close();
                self.shell.state.motion.utility_drawer.snap_hidden();
            }
            InspectorUtilityPresentation::Hidden => {
                if !self.inspector_utility_reveal_state().reveal().is_open()
                    && !self.shell.state.motion.utility_drawer.is_rendered()
                {
                    self.shell.state.motion.utility_drawer.snap_hidden();
                }
            }
        }
        self.shell.state.motion.set_toggles(
            next.project_rail != ProjectRailPresentation::Hidden,
            next.inspector == PanelPresentation::Docked,
            utility.toggle_is_on(self.inspector_utility_reveal_state().reveal()),
        );
        self.sync_workspace_grids();
    }

    pub(in crate::app) fn sync_workspace_grids(&mut self) {
        let layouts = self
            .workbench
            .projects
            .iter()
            .map(|project| (project.id, project.workbench.layout.clone()))
            .collect::<Vec<_>>();
        self.workbench
            .grids
            .retain(|project_id, _| layouts.iter().any(|(id, _)| id == project_id));
        for (project_id, layout) in layouts {
            self.workbench
                .grids
                .entry(project_id)
                .and_modify(|grid| grid.sync_layout(layout.clone()))
                .or_insert_with(|| WorkspaceGrid::new(layout));
        }
    }

    pub(in crate::app) fn dismiss_projects_overlay(&mut self, animated: bool) {
        self.shell.state.project_rail_reveal.close();
        self.shell.state.motion.project_drawer.set_visible(false);
        if !animated {
            self.shell.state.motion.project_drawer.snap_hidden();
        }
    }

    pub(in crate::app) fn dismiss_open_overlay(&mut self) {
        if matches!(
            self.shell.state.open_overlay,
            Some(OverlayState::Project(_))
        ) {
            self.dismiss_focus_target(FocusTarget::ProjectMenu);
        }
        self.shell.state.open_overlay = None;
        for (_, workspace) in self.active_project_mut().general_workspaces_mut() {
            workspace.presentation.tab_navigator_open = false;
        }
        self.set_inspector_tab_navigator_open(false);
        self.shell.state.project_menu_focus = 0;
    }

    pub(in crate::app) fn inspector_utility_layout(&self) -> crate::ui::layout::UtilityLayout {
        let layout = self.workbench_layout();
        ShellLayout::resolve_utility_with_auto_hide_width(
            layout.terminal_rect.width + layout.inspector_width,
            layout.inspector_rect.map(|rect| rect.width),
            self.active_project()
                .inspector_placement()
                .preferred_fraction,
            self.config.inspector_utility_auto_hide_width_px,
            self.routed_inspector().utility_intent,
            self.inspector_utility_reveal_state().reveal(),
            Some(self.shell.state.presentation.utility),
        )
    }

    pub(in crate::app) fn inspector_utility_layout_for_size(
        &self,
        live_size: Size,
    ) -> crate::ui::layout::UtilityLayout {
        self.workbench_frame_plan(live_size).utility.layout
    }

    pub(in crate::app) fn inspector_utility_hover_eligible(&self) -> bool {
        let layout = self.workbench_layout();
        let utility = ShellLayout::resolve_utility_with_auto_hide_width(
            layout.terminal_rect.width + layout.inspector_width,
            layout.inspector_rect.map(|rect| rect.width),
            self.active_project()
                .inspector_placement()
                .preferred_fraction,
            self.config.inspector_utility_auto_hide_width_px,
            self.routed_inspector().utility_intent,
            InspectorUtilityReveal::Closed,
            Some(self.shell.state.presentation.utility),
        );
        utility.overlay_available && utility.presentation == InspectorUtilityPresentation::Hidden
    }

    pub(in crate::app) fn inspector_utility_is_persistently_visible(&self) -> bool {
        self.inspector_utility_layout().presentation
            == InspectorUtilityPresentation::DockedInInspector
    }

    pub(in crate::app) fn inspector_utility_is_available_at_size(&self, live_size: Size) -> bool {
        self.inspector_utility_layout_for_size(live_size).available
    }

    pub(in crate::app) fn inspector_utility_is_visible(&self) -> bool {
        self.inspector_utility_layout().presentation != InspectorUtilityPresentation::Hidden
            || self.shell.state.motion.utility_drawer.is_rendered()
    }

    pub(in crate::app) fn inspector_utility_toggle_is_on(&self) -> bool {
        self.inspector_utility_layout()
            .toggle_is_on(self.inspector_utility_reveal_state().reveal())
    }

    pub(in crate::app) fn inspector_utility_toggle_is_on_at_size(&self, live_size: Size) -> bool {
        self.inspector_utility_layout_for_size(live_size)
            .toggle_is_on(self.inspector_utility_reveal_state().reveal())
    }

    pub(in crate::app) fn toggle_inspector_utility(&mut self) {
        let layout = self.inspector_utility_layout();
        if !layout.available {
            self.dismiss_inspector_utility(true);
            return;
        }
        if layout.presentation == InspectorUtilityPresentation::DockedInInspector {
            self.routed_inspector_mut().utility_intent = InspectorUtilityIntent::Hidden;
            self.dismiss_inspector_utility(true);
            self.mark_persistence();
        } else if layout.dock_available {
            self.routed_inspector_mut().utility_intent = InspectorUtilityIntent::Visible;
            self.inspector_utility_reveal_state_mut().close();
            self.refresh_shell_layout();
            self.mark_persistence();
        } else if self.inspector_utility_reveal_state().reveal().is_open()
            || self.shell.state.motion.utility_drawer.is_rendered()
        {
            self.dismiss_inspector_utility(true);
        } else {
            self.inspector_utility_reveal_state_mut().interact();
            self.refresh_shell_layout();
        }
    }

    pub(in crate::app) fn promote_inspector_utility_preview(&mut self) {
        if self
            .inspector_utility_reveal_state()
            .reveal()
            .is_hover_preview()
        {
            self.inspector_utility_reveal_state_mut().interact();
            self.refresh_shell_layout();
        }
    }

    pub(in crate::app) fn prepare_inspector_utility_for_editor_open(&mut self) {
        self.dismiss_inspector_utility(false);
    }

    pub(in crate::app) fn open_file_from_quick_open(
        &mut self,
        path: PathBuf,
        origin: FocusAddress,
    ) -> Task<Message> {
        let destination = {
            let project = self.active_project();
            let active_pane = project
                .pane_workspace_scope(project.workbench.active_pane)
                .unwrap_or_else(|| project.primary_pane_scope());
            let inspector = project.inspector_scope();
            resolve_quick_open_destination(origin, project.id, active_pane, inspector, |pane| {
                project.general_at(pane).is_some()
            })
        };
        match destination {
            Some(QuickOpenDestination::Pane(pane)) => {
                self.open_shared_file_in_general_pane(pane, path)
            }
            Some(QuickOpenDestination::Inspector(_)) => {
                self.open_shared_file_in_active_inspector(path)
            }
            None => {
                self.notify(
                    "Quick Open target is no longer available",
                    NotificationKind::Error,
                );
                Task::none()
            }
        }
    }

    fn open_shared_file_in_general_pane(
        &mut self,
        pane: PaneWorkspaceScope,
        path: PathBuf,
    ) -> Task<Message> {
        let wrap = self.config.wrap_long_lines;
        let scope = match self
            .active_project_mut()
            .open_editor_path_in_pane(pane, &path, wrap)
        {
            Ok(scope) => scope,
            Err(error) => return self.report_file_open_error(error),
        };
        sync_git_annotations(self.active_project_mut());
        self.refresh_shell_layout();
        self.resize_visible_general_workspaces();
        self.transfer_editor_focus(scope);
        self.mark_persistence();
        self.reveal_pane_workspace_tab(pane)
    }

    fn report_file_open_error(&mut self, error: FileError) -> Task<Message> {
        let message = error.to_string();
        let files = &mut self.routed_inspector_mut().files;
        files.error = Some(message.clone());
        files.load_state = if matches!(
            error,
            FileError::Binary | FileError::UnsupportedEncoding | FileError::TooLarge(_)
        ) {
            crate::files::LoadState::Unsupported
        } else {
            crate::files::LoadState::Error
        };
        self.notify(message, NotificationKind::Error);
        Task::none()
    }

    pub(in crate::app) fn open_shared_file_in_active_inspector(
        &mut self,
        path: PathBuf,
    ) -> Task<Message> {
        self.prepare_inspector_utility_for_editor_open();
        let wrap = self.config.wrap_long_lines;
        let inspector_scope = self.routed_inspector_scope();
        let result = {
            let project = self.active_project_mut();
            project.set_inspector_intent(InspectorIntent::Open);
            project
                .inspector_at_mut(inspector_scope)
                .expect("routed Inspector scope must remain live")
                .mode = InspectorMode::Files;
            project.open_editor_path(&path, wrap)
        };
        let scope = match result {
            Ok(scope) => scope,
            Err(error) => return self.report_file_open_error(error),
        };
        sync_git_annotations(self.active_project_mut());
        self.refresh_shell_layout();
        self.resize_visible_general_workspaces();
        self.transfer_editor_focus(scope);
        self.mark_persistence();
        self.reveal_active_editor_tab()
    }

    pub(in crate::app) fn hide_inspector_utility(&mut self, animated: bool) {
        self.routed_inspector_mut().utility_intent = InspectorUtilityIntent::Hidden;
        self.dismiss_inspector_utility(animated);
        self.refresh_shell_layout();
        self.mark_persistence();
    }

    pub(in crate::app) fn dismiss_inspector_utility(&mut self, animated: bool) {
        self.inspector_utility_reveal_state_mut().close();
        self.shell.state.motion.utility_drawer.set_visible(false);
        if !animated {
            self.shell.state.motion.utility_drawer.snap_hidden();
        }
        // The utility is a pane, not a modal capture. It may have no stack entry.
        if self.focus.address().target == FocusTarget::InspectorUtility {
            self.focus_inspector_content(self.routed_inspector_scope());
        } else {
            self.dismiss_focus_target(FocusTarget::InspectorUtility);
        }
    }
}
