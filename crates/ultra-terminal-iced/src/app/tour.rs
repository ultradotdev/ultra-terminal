use super::*;
use crate::ui::workbench_shell::InspectorHeaderRegionPlan;
use iced::widget::{canvas, column, container, row, space, stack, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Back,
    Next,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Commands,
    Terminal,
    Projects,
    Retarget,
    NewProject,
    Tabs,
    PaneMenu,
    Inspector,
    Files,
    Git,
    Agents,
    Utility,
}

const STEPS: [Step; 12] = [
    Step::Commands,
    Step::Terminal,
    Step::Projects,
    Step::Retarget,
    Step::NewProject,
    Step::Tabs,
    Step::PaneMenu,
    Step::Inspector,
    Step::Files,
    Step::Git,
    Step::Agents,
    Step::Utility,
];

pub(super) fn key_action(key: &keyboard::Key, modifiers: keyboard::Modifiers) -> Option<Action> {
    use keyboard::{Key, key::Named};
    if !modifiers.is_empty() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Action::Skip),
        Key::Named(Named::ArrowLeft) => Some(Action::Back),
        Key::Named(Named::ArrowRight | Named::Enter) => Some(Action::Next),
        _ => None,
    }
}

impl App {
    pub(super) fn can_start_tour(&self) -> bool {
        self.shell.product_migration_failure.is_none()
            && self.shell.state.foreground_view.is_none()
            && self.dialog_cancel_message().is_none()
            && self.workbench.preview_grid.is_none()
    }

    pub(super) fn start_tour(&mut self) {
        if !self.can_start_tour() {
            return;
        }
        self.close_command_palette();
        self.close_project_picker();
        self.close_quick_open();
        self.dismiss_open_overlay();
        self.dismiss_projects_overlay(false);
        self.dismiss_inspector_utility(false);
        if self.shell.tour.is_none() {
            self.capture_focus_target(FocusTarget::Dialog);
        }
        self.shell.tour = Some(STEPS[0]);
    }

    pub(super) fn advance_tour(&mut self, action: Action) {
        let Some(step) = self.shell.tour else { return };
        let index = step.index();
        self.shell.tour = match action {
            Action::Skip => None,
            Action::Back => Some(STEPS[index.saturating_sub(1)]),
            Action::Next => STEPS.get(index + 1).copied(),
        };
        if self.shell.tour.is_none() {
            self.dismiss_focus_target(FocusTarget::Dialog);
        }
    }

    fn tour_shortcut(&self, id: &'static str) -> String {
        self.workbench
            .command_registry
            .descriptor(CommandId(id))
            .and_then(|descriptor| descriptor.effective_shortcut(&self.config))
            .map(|binding| format!(" ({})", shortcut_display(&binding)))
            .unwrap_or_default()
    }

    fn tour_project_target(&self, frame: &WorkbenchFramePlan) -> Option<Rectangle> {
        let rail = frame.project_rail?;
        if frame.layout.project_rail != ProjectRailPresentation::Docked {
            return None;
        }
        let header = primitives::StructuralRowRole::ProjectRailHeader.height();
        let projects_y = Metrics::HEADER
            + if self.workbench.projects.iter().any(|p| p.terminal_workspace) {
                header
            } else {
                0.0
            };
        if self.workbench.projects.iter().all(|p| p.terminal_workspace)
            || frame.window.height < 480.0
        {
            return Some(Rectangle {
                x: rail.x + Metrics::SPACE_2,
                y: projects_y,
                width: rail.width - Metrics::SPACE_2 * 2.0,
                height: header,
            });
        }
        let control = metrics::resolved().control;
        let inset = primitives::InteractiveItemStyle::PROJECT_ROW
            .content_inset
            .value();
        Some(Rectangle {
            x: rail.x + rail.width - inset - control,
            y: projects_y + header + Metrics::SPACE_1 + (Metrics::PROJECT_ROW - control) / 2.0,
            width: control,
            height: control,
        })
    }

    pub(super) fn tour_view(
        &self,
        size: Size,
        frame: &WorkbenchFramePlan,
        regions: &WorkspaceRegionPlan,
    ) -> Option<Element<'_, Message>> {
        let step = self.shell.tour?;
        let control = Metrics::CONTROL;
        let leading = |index: f32| Rectangle {
            x: traffic_light_safe_width()
                + Metrics::CONTROL_GROUP_GAP
                + index * (control + Metrics::CONTROL_INLINE_GAP),
            y: (Metrics::HEADER - control) / 2.0,
            width: control,
            height: control,
        };
        let trailing = InspectorHeaderRegionPlan::resolve(size.width, None, step.shows_modes());
        let (target, title, body) = match step {
            Step::Terminal => {
                let rail = frame
                    .project_rail
                    .filter(|_| self.workbench.projects.iter().any(|p| p.terminal_workspace));
                let target = rail.map_or(leading(1.0), |rail| Rectangle {
                    x: rail.x + Metrics::SPACE_2,
                    y: Metrics::HEADER
                        + (primitives::StructuralRowRole::ProjectRailHeader.height() - control)
                            / 2.0,
                    width: (rail.width - 2.0 * Metrics::SPACE_2).max(control),
                    height: control,
                });
                let intro = if rail.is_some() {
                    "Use Terminal for quick tasks."
                } else {
                    "Open the sidebar to find Terminal."
                };
                (
                    target,
                    "Terminal",
                    format!(
                        "{intro} It stays above your projects, even after you close the last tab."
                    ),
                )
            }
            Step::Retarget | Step::NewProject => {
                let target = self.tour_project_target(frame).unwrap_or(leading(1.0));
                if step == Step::Retarget {
                    (target, "Change a project’s folder",
                     "After you cd into a folder, open the … menu on that project. Retarget makes the shell’s current working directory (CWD) the new project root.".to_owned())
                } else {
                    (target, "Keep both projects",
                     "New project from terminal CWD opens that folder separately and keeps the original project open. To keep the running shell, use Move Tab to New Project in the pane menu.".to_owned())
                }
            }
            Step::Tabs | Step::PaneMenu => {
                let pane = regions.top_edge_panes().find(|p| {
                    matches!(
                        self.active_project().workbench.pane(p.pane_id),
                        Some(WorkspacePane::General(_))
                    )
                });
                let pane = pane?;
                let leading_space = frame.layout.top_chrome_leading_reservation;
                let trailing_space = if regions.top_edge_panes().count() == 1 {
                    self.inspector_header_metrics(frame.layout, size).1
                } else {
                    0.0
                };
                let scope = PaneWorkspaceScope {
                    project_id: self.active_project().id,
                    pane_id: pane.pane_id,
                };
                let width = WorkbenchHeader::tab_bar_width(
                    pane.bounds.width,
                    leading_space,
                    trailing_space,
                    true,
                );
                let cluster =
                    AdaptiveTabBarPlan::for_tabs(width, &self.pane_tab_presentations(scope))
                        .trailing_cluster;
                let (slot, title, body) = if step == Step::Tabs {
                    (
                        cluster.primary_action_slot?,
                        "Open a terminal tab",
                        format!(
                            "Use +{} to start another shell in this pane. Switch tabs to move between tasks without stopping a running command.",
                            self.tour_shortcut("pane.terminal.new")
                        ),
                    )
                } else {
                    (cluster.navigator_slot, "Pane tabs menu",
                        "Open the chevron to find tabs, preview a site or split the pane. Move Tab to New Project keeps your shell running and uses its current folder.".to_owned())
                };
                let target = Rectangle {
                    x: pane.bounds.x + leading_space + slot.x,
                    width: slot.width,
                    ..leading(0.0)
                };
                (target, title, body)
            }
            Step::Projects => (
                leading(2.0),
                "Open a project",
                format!(
                    "Open the project picker here{} or with + beside Projects. Search your default directory, or use Choose or Create Folder to browse elsewhere.",
                    self.tour_shortcut("project.open")
                ),
            ),
            Step::Inspector => (
                trailing.inspector_control,
                "Meet the Inspector",
                format!(
                    "Open the Inspector{} beside your shell. The three icons to its left switch between Files, Git and Agent Sessions.",
                    self.tour_shortcut("inspector.toggle")
                ),
            ),
            Step::Files | Step::Git | Step::Agents => {
                let target = step.mode_target(trailing.mode_control?);
                match step {
                    Step::Files => (target, "Files", format!("Pick a file in the tree to edit it beside your shell. Quick Open{} finds a file by name. In Terminal, the tree follows your active shell’s folder.", self.tour_shortcut("files.quick-open"))),
                    Step::Git => (target, "Git", "In a Git repository, pick a changed file to review its diff. Stage individual changes or whole files, then write a commit message.".to_owned()),
                    _ => (target, "Agent Sessions", "Select a session to see its folder and status. Jump to an open agent tab or resume a saved session when the provider supports it.".to_owned()),
                }
            }
            Step::Utility => (
                trailing.utility_control,
                "Inspector utility",
                format!(
                    "Use this button{} to show or hide the file tree, changed files or session list. Replay the tour anytime from Help → Take the Tour.",
                    self.tour_shortcut("inspector.utility.toggle")
                ),
            ),
            Step::Commands => (
                leading(0.0),
                concat!("Welcome to ", env!("ULTRA_PRODUCT_NAME")),
                format!(
                    "The top-left button opens the Command Palette{}. Type a few letters to find an action, then press Return to run it.",
                    self.tour_shortcut("application.command-palette.toggle")
                ),
            ),
        };
        let guide = Spotlight::new(size, target);
        let tour_button = |label: &'static str, action, kind| {
            let description = if action == Action::Next {
                format!("{title}. {body} {label}")
            } else {
                label.to_owned()
            };
            crate::native_caret::accessible(
                description,
                false,
                crate::accessibility::Action::Tour(action),
                controls::action_button(label, Message::Tour(action), kind),
            )
        };
        let mut actions = row![].spacing(Metrics::SPACE_2).align_y(Alignment::Center);
        let last = step.index() + 1 == STEPS.len();
        if !last {
            actions = actions.push(tour_button("Skip tour", Action::Skip, ActionKind::Neutral));
        }
        actions = actions.push(space().width(Length::Fill));
        if step.index() > 0 {
            actions = actions.push(tour_button("Back", Action::Back, ActionKind::Neutral));
        }
        let next = if last { "Done" } else { "Next" };
        actions = actions.push(tour_button(next, Action::Next, ActionKind::Primary));
        let foreground = palette::color(palette::chrome().tooltip_foreground);
        let mut content = column![
            row![
                text(title).size(Typography::TITLE).color(foreground),
                space().width(Length::Fill),
                text(format!("{} / {}", step.index() + 1, STEPS.len()))
                    .size(Typography::METADATA)
                    .color(foreground),
            ]
            .align_y(Alignment::Center),
            text(body)
                .size(Typography::PRIMARY)
                .color(foreground)
                .width(Length::Fill),
        ]
        .spacing(Metrics::SPACE_3);
        if matches!(step, Step::Retarget | Step::NewProject) {
            // The example cannot execute a project command, even on an empty first launch.
            let preview = column![
                controls::menu_row_with_state(
                    ProjectRowMenu::RETARGET,
                    Message::Tour(if step == Step::NewProject {
                        Action::Back
                    } else {
                        Action::Next
                    }),
                    ActionKind::Neutral,
                    step == Step::Retarget
                ),
                controls::menu_row_with_state(
                    ProjectRowMenu::NEW_FROM_CWD,
                    Message::Tour(Action::Next),
                    ActionKind::Neutral,
                    step == Step::NewProject
                ),
            ]
            .spacing(Metrics::SPACE_1);
            content = content.push(primitives::surface(
                preview,
                SurfaceStyle::default()
                    .tone(SurfaceTone::Raised)
                    .radius(RadiusRole::Control),
            ));
        }
        let card = primitives::surface(
            content.push(actions),
            SurfaceStyle::default()
                .tone(SurfaceTone::Tooltip)
                .radius(RadiusRole::Overlay)
                .padding(PaddingRole::Panel)
                .elevation(primitives::ElevationRole::Tooltip),
        );
        let panel = container(container(card).width(guide.width))
            .padding(Padding::default().left(guide.origin.x).top(guide.origin.y));
        Some(
            stack![
                canvas(guide).width(Length::Fill).height(Length::Fill),
                panel,
            ]
            .into(),
        )
    }
}

impl Step {
    pub(in crate::app) fn shows_modes(self) -> bool {
        matches!(
            self,
            Self::Inspector | Self::Files | Self::Git | Self::Agents | Self::Utility
        )
    }

    fn mode_target(self, track: Rectangle) -> Rectangle {
        let index = match self {
            Self::Files => 0,
            Self::Git => 1,
            Self::Agents => 2,
            _ => unreachable!("only Inspector modes have a segment"),
        };
        Rectangle {
            x: track.x + Metrics::EXCLUSIVE_CONTROL_INSET + index as f32 * Metrics::CONTROL,
            width: Metrics::CONTROL,
            ..track
        }
    }

    fn index(self) -> usize {
        STEPS
            .iter()
            .position(|step| *step == self)
            .expect("tour step")
    }
}

struct Spotlight {
    target: Rectangle,
    origin: Point,
    width: f32,
}

impl Spotlight {
    fn new(size: Size, target: Rectangle) -> Self {
        let margin = Metrics::SPACE_2;
        let width = (size.width - margin * 2.0).clamp(0.0, 348.0);
        let x = (target.center_x() - width / 2.0)
            .clamp(margin, (size.width - margin - width).max(margin));
        Self {
            target,
            origin: Point::new(x, target.y + target.height + Metrics::SPACE_4),
            width,
        }
    }
}

impl canvas::Program<Message> for Spotlight {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor
                    .position_in(bounds)
                    .is_some_and(|point| self.target.contains(point)) =>
            {
                Some(canvas::Action::publish(Message::Tour(Action::Next)).and_capture())
            }
            canvas::Event::Keyboard(key) => {
                Some(canvas::Action::publish(Message::Keyboard(key.clone())).and_capture())
            }
            canvas::Event::Mouse(_) | canvas::Event::Touch(_) => Some(canvas::Action::capture()),
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        _: &(),
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor
            .position_in(bounds)
            .is_some_and(|point| self.target.contains(point))
        {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::Idle
        }
    }

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let t = self.target;
        let scrim = palette::color(palette::chrome().scrim);
        let right = t.x + t.width;
        let bottom = t.y + t.height;
        for (x, y, w, h) in [
            (0.0, 0.0, bounds.width, t.y),
            (0.0, t.y, t.x, t.height),
            (right, t.y, bounds.width - right, t.height),
            (0.0, bottom, bounds.width, bounds.height - bottom),
        ] {
            if w > 0.0 && h > 0.0 {
                frame.fill_rectangle(Point::new(x, y), Size::new(w, h), scrim);
            }
        }
        let ring = canvas::Path::rounded_rectangle(
            t.position(),
            t.size(),
            RadiusRole::Control.value().into(),
        );
        frame.stroke(
            &ring,
            canvas::Stroke::default()
                .with_width(2.0)
                .with_color(palette::color(palette::workbench().accent_primary)),
        );
        let x = t.center_x();
        let y = self.origin.y;
        let arrow = canvas::Path::new(|p| {
            p.move_to(Point::new(x, bottom + Metrics::SPACE_1));
            p.line_to(Point::new(x - 10.0, y + 1.0));
            p.line_to(Point::new(x + 10.0, y + 1.0));
            p.close();
        });
        frame.fill(&arrow, palette::color(palette::chrome().tooltip_background));
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn startup(root: &std::path::Path) -> StartupState {
        let paths = CandidatePaths::for_config_dir(root.join("profile"));
        let mut state = persistence::load_startup_from(paths);
        state.config.shell = "/bin/sh".into();
        state.config.default_directory = root.to_owned();
        state
    }

    #[test]
    fn tour_runs_once_and_replays_from_help_and_palette_without_changing_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = App::boot_from(startup(dir.path()), LaunchMode::Normal, true);
        assert_eq!(app.shell.tour, Some(Step::Commands));
        assert_eq!(app.focus.address().target, FocusTarget::Dialog);
        let _ = app.update(Message::Tour(Action::Skip));
        assert_eq!(app.focus.address().target, FocusTarget::Terminal);
        drop(app);

        let (mut app, _) = App::boot_from(startup(dir.path()), LaunchMode::Normal, true);
        assert!(app.shell.tour.is_none());
        let before = serde_json::to_value(app.workspace_state()).unwrap();
        let focus = app.focus.address();
        let menu = app.native_menu_projection();
        let item = menu
            .menus
            .iter()
            .find(|m| m.menu == NativeMenu::Help)
            .unwrap()
            .items
            .iter()
            .find(|i| i.command_id == "application.tour.start")
            .unwrap();
        assert!(item.enabled);
        let _ = app.update(Message::NativeMenuCommandRequested(item.command_id.clone()));
        assert_eq!(app.shell.tour, Some(Step::Commands));
        let _ = app.update(Message::Tour(Action::Next));
        assert_eq!(app.shell.tour, Some(Step::Terminal));
        let _ = app.update(Message::Tour(Action::Back));
        for step in STEPS {
            assert_eq!(app.shell.tour, Some(step));
            for width in [800.0, 1440.0] {
                let size = Size::new(width, 700.0);
                let frame = app.workbench_frame_plan(size);
                let regions = WorkspaceRegionPlan::resolve_for_frame(
                    &app.active_project().workbench.layout,
                    &frame,
                    2.0,
                    |_| PaneMinimum::TERMINAL,
                );
                assert!(app.tour_view(size, &frame, &regions).is_some());
                assert_eq!(
                    app.inspector_header_metrics(frame.layout, size).0,
                    step.shows_modes()
                );
                if step == Step::Retarget
                    && frame.layout.project_rail == ProjectRailPresentation::Docked
                {
                    let target = app.tour_project_target(&frame).unwrap();
                    assert_eq!(
                        target.height,
                        primitives::StructuralRowRole::ProjectRailHeader.height()
                    );
                }
            }
            let _ = app.update(Message::Tour(Action::Next));
        }
        assert!(app.shell.tour.is_none());
        assert_eq!(app.focus.address(), focus);
        assert_eq!(serde_json::to_value(app.workspace_state()).unwrap(), before);
        app.shell.state.command_palette_open = true;
        app.capture_focus_target(FocusTarget::CommandPalette);
        app.shell.state.command_palette_query = "take the tour".into();
        let request = app
            .filtered_palette_commands()
            .into_iter()
            .find(|c| c.descriptor.id.0 == "application.tour.start")
            .unwrap()
            .request;
        let _ = app.perform_command_request(request);
        assert!(!app.shell.state.command_palette_open);
        assert_eq!(app.shell.tour, Some(Step::Commands));
        app.advance_tour(Action::Skip);
        assert_eq!(app.focus.address(), focus);
        let _ = app.open_project(dir.path().to_path_buf(), true);
        app.start_tour();
        let frame = app.workbench_frame_plan(Size::new(1800.0, 900.0));
        let target = app.tour_project_target(&frame).unwrap();
        assert_eq!(target.width, metrics::resolved().control);
        assert!(frame.project_rail.unwrap().contains(target.center()));
        app.advance_tour(Action::Skip);
    }

    #[test]
    fn tour_yields_to_legacy_import() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = startup(dir.path());
        state.legacy_available = true;
        let (mut app, _) = App::boot_from(state, LaunchMode::Normal, true);
        app.start_tour();
        assert!(app.shell.tour.is_none());
        assert!(app.workbench.pending_legacy_import);
    }

    #[test]
    fn tour_inspector_steps_cover_three_distinct_segments_without_moving_the_toggle() {
        for width in [800.0, 1440.0] {
            let header = InspectorHeaderRegionPlan::resolve(width, None, true);
            let track = header.mode_control.unwrap();
            let mut x = track.x + Metrics::EXCLUSIVE_CONTROL_INSET;
            for step in [Step::Files, Step::Git, Step::Agents] {
                assert!(step.shows_modes());
                let target = step.mode_target(track);
                assert_eq!(target.x, x);
                assert_eq!(target.width, Metrics::CONTROL);
                x += target.width;
            }
            assert_eq!(x + Metrics::EXCLUSIVE_CONTROL_INSET, track.x + track.width);
            assert_eq!(
                header.inspector_control,
                InspectorHeaderRegionPlan::resolve(width, None, false).inspector_control
            );
        }
    }

    #[test]
    fn tour_stays_in_bounds_at_both_edges() {
        for width in [640.0, 1024.0, 2200.0] {
            for x in [8.0, width - 40.0] {
                let target = Rectangle {
                    x,
                    y: 7.0,
                    width: 32.0,
                    height: 32.0,
                };
                let guide = Spotlight::new(Size::new(width, 600.0), target);
                assert!(guide.origin.x >= Metrics::SPACE_2);
                assert!(guide.origin.x + guide.width <= width - Metrics::SPACE_2);
                assert!(guide.origin.y > target.y + target.height);
                assert!(guide.origin.x < target.center_x());
                assert!(guide.origin.x + guide.width > target.center_x());
            }
        }
    }

    #[test]
    fn tour_navigation_accepts_plain_keys_only() {
        use keyboard::{Key, Modifiers, key::Named};
        for (key, action) in [
            (Named::Escape, Action::Skip),
            (Named::ArrowLeft, Action::Back),
            (Named::ArrowRight, Action::Next),
            (Named::Enter, Action::Next),
        ] {
            assert_eq!(
                key_action(&Key::Named(key), Modifiers::empty()),
                Some(action)
            );
            assert_eq!(key_action(&Key::Named(key), Modifiers::LOGO), None);
        }
        assert_eq!(
            key_action(&Key::Character("a".into()), Modifiers::empty()),
            None
        );
    }
}
