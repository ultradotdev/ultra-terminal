use super::super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProjectPickerGeneration(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectPickerEntry {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ProjectPickerState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub root: PathBuf,
    pub entries: Vec<ProjectPickerEntry>,
    pub loading: bool,
    pub error: Option<String>,
    pub generation: ProjectPickerGeneration,
}

impl ProjectPickerState {
    pub(crate) fn begin(&mut self, root: PathBuf) -> ProjectPickerGeneration {
        self.generation.0 = self.generation.0.wrapping_add(1);
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.root = root;
        self.entries.clear();
        self.loading = true;
        self.error = None;
        self.generation
    }

    pub(crate) fn close(&mut self) {
        self.generation.0 = self.generation.0.wrapping_add(1);
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.entries.clear();
        self.loading = false;
        self.error = None;
    }

    pub(crate) fn accept(
        &mut self,
        generation: ProjectPickerGeneration,
        root: &Path,
        result: Result<Vec<ProjectPickerEntry>, String>,
    ) -> bool {
        if !self.open || self.generation != generation || self.root != root {
            return false;
        }
        self.loading = false;
        match result {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(error) => {
                self.entries.clear();
                self.error = Some(error);
            }
        }
        self.selected = 0;
        true
    }

    pub(crate) fn filtered(&self) -> Vec<&ProjectPickerEntry> {
        rank_project_picker_entries(&self.entries, &self.query)
    }
}

pub(crate) fn scan_project_picker_root(root: &Path) -> Result<Vec<ProjectPickerEntry>, String> {
    let metadata = std::fs::metadata(root)
        .map_err(|error| format!("Cannot read project directory {}: {error}", root.display()))?;
    if !metadata.is_dir() {
        return Err(format!(
            "Configured project directory is not a folder: {}",
            root.display()
        ));
    }
    let mut entries = std::fs::read_dir(root)
        .map_err(|error| format!("Cannot read project directory {}: {error}", root.display()))?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !entry.path().is_dir() {
                return None;
            }
            Some(ProjectPickerEntry {
                path: entry.path(),
                name,
            })
        })
        .collect::<Vec<_>>();
    entries.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
            .then_with(|| left.path.cmp(&right.path))
    });
    Ok(entries)
}

pub(crate) fn rank_project_picker_entries<'a>(
    entries: &'a [ProjectPickerEntry],
    query: &str,
) -> Vec<&'a ProjectPickerEntry> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return entries.iter().collect();
    }
    let mut ranked = entries
        .iter()
        .filter_map(|entry| {
            let name = entry.name.to_ascii_lowercase();
            let path = entry.path.to_string_lossy().to_ascii_lowercase();
            let contiguous = name
                .find(&query)
                .map(|offset| (0_i32, offset as i32))
                .or_else(|| path.find(&query).map(|offset| (1_i32, offset as i32)));
            let fuzzy = crate::agents::fuzzy_subsequence_score(&entry.name, &query)
                .or_else(|| crate::agents::fuzzy_subsequence_score(&path, &query));
            contiguous
                .map(|(scope, offset)| (entry, 0_i32, scope, offset, 0_i64))
                .or_else(|| fuzzy.map(|score| (entry, 1_i32, 0_i32, 0_i32, -score)))
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| {
        (
            left.1,
            left.2,
            left.3,
            left.4,
            left.0.name.to_ascii_lowercase(),
        )
            .cmp(&(
                right.1,
                right.2,
                right.3,
                right.4,
                right.0.name.to_ascii_lowercase(),
            ))
    });
    ranked.into_iter().map(|(entry, ..)| entry).collect()
}

pub(crate) struct ShellController {
    pub(in crate::app) tour: Option<tour::Step>,
    pub state: WorkbenchShell,
    pub git_commit_body_editor: iced::widget::text_editor::Content,
    pub product_migration_failure: Option<persistence::ProductMigrationFailure>,
    pub product_migration_start_fresh_confirmation: bool,
}

impl ShellController {
    pub(crate) fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = Vec::new();
        if self.state.project_rail_reveal.has_pending_timer() {
            subscriptions.push(
                time::every(Duration::from_millis(16)).map(|_| Message::ProjectRailRevealTick),
            );
        }
        if self.state.inspector_split_dragging {
            subscriptions.push(event::listen_with(inspector_split_release_event));
        }
        if !self.state.notifications.is_empty() {
            subscriptions
                .push(time::every(Duration::from_millis(250)).map(|_| Message::NotificationTick));
        }
        if self.state.motion.is_animating() {
            subscriptions.push(window::frames().map(Message::MotionFrame));
        }
        Subscription::batch(subscriptions)
    }

    pub(crate) fn update(&mut self, message: ShellMessage) -> ControllerResult<Message> {
        ControllerResult::effect(AppEffect::Route(AppRoute::Shell(message)))
    }
}

#[cfg(test)]
mod project_picker_tests {
    use super::*;

    #[test]
    fn scan_is_immediate_non_hidden_and_includes_directory_symlinks() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("Alpha")).unwrap();
        std::fs::create_dir(root.path().join("alpha-tools")).unwrap();
        std::fs::create_dir(root.path().join(".hidden")).unwrap();
        std::fs::create_dir_all(root.path().join("Alpha/nested")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("Alpha"), root.path().join("linked")).unwrap();

        let entries = scan_project_picker_root(root.path()).unwrap();
        let names = entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["Alpha", "alpha-tools", "linked"]);
        assert!(!names.contains(&".hidden"));
        assert!(!names.contains(&"nested"));
    }

    #[test]
    fn contiguous_matches_rank_before_fuzzy_subsequences() {
        let entries = [
            ProjectPickerEntry {
                path: PathBuf::from("/tmp/u-l-t-r-a"),
                name: "u-l-t-r-a".into(),
            },
            ProjectPickerEntry {
                path: PathBuf::from("/tmp/ultra-terminal"),
                name: "ultra-terminal".into(),
            },
        ];
        let ranked = rank_project_picker_entries(&entries, "ultra");
        assert_eq!(ranked[0].name, "ultra-terminal");
        assert_eq!(ranked[1].name, "u-l-t-r-a");
    }

    #[test]
    fn stale_scan_results_cannot_replace_current_entries() {
        let mut state = ProjectPickerState::default();
        let stale = state.begin(PathBuf::from("/tmp/first"));
        let current = state.begin(PathBuf::from("/tmp/second"));
        assert!(!state.accept(stale, Path::new("/tmp/first"), Ok(Vec::new())));
        assert!(state.accept(
            current,
            Path::new("/tmp/second"),
            Ok(vec![ProjectPickerEntry {
                path: PathBuf::from("/tmp/second/project"),
                name: "project".into(),
            }]),
        ));
        assert_eq!(state.entries.len(), 1);
    }
}

impl std::ops::Deref for ShellController {
    type Target = WorkbenchShell;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl std::ops::DerefMut for ShellController {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

pub(crate) struct WorkbenchShell {
    pub project_rail_intent: ProjectRailIntent,
    pub presentation: ShellPresentationSnapshot,
    pub open_overlay: Option<OverlayState>,
    pub project_menu_focus: usize,
    pub project_rail_reveal: ProjectRailRevealState,
    pub motion: ShellMotionState,
    pub inspector_split_hovered: bool,
    pub inspector_split_dragging: bool,
    pub notifications: Vec<Notification>,
    pub next_notification_id: u64,
    pub show_design_lab: bool,
    pub foreground_view: Option<ForegroundView>,
    pub command_palette_open: bool,
    pub command_palette_query: String,
    pub command_palette_selected: usize,
    pub project_picker: ProjectPickerState,
    pub status: String,
}

pub(crate) struct ShellMotionState {
    pub project_drawer: SlideMotion,
    pub utility_drawer: SlideMotion,
    pub project_toggle: ToggleMotion,
    pub inspector_toggle: ToggleMotion,
    pub utility_toggle: ToggleMotion,
}

impl ShellMotionState {
    pub(crate) fn new(reduced_motion: bool) -> Self {
        Self {
            project_drawer: SlideMotion::hidden(reduced_motion),
            utility_drawer: SlideMotion::hidden(reduced_motion),
            project_toggle: ToggleMotion::new(false, reduced_motion),
            inspector_toggle: ToggleMotion::new(false, reduced_motion),
            utility_toggle: ToggleMotion::new(false, reduced_motion),
        }
    }

    pub(crate) fn set_toggles(&mut self, project_on: bool, inspector_on: bool, utility_on: bool) {
        self.project_toggle.set_on(project_on);
        self.inspector_toggle.set_on(inspector_on);
        self.utility_toggle.set_on(utility_on);
    }

    pub(crate) fn snap_toggles(&mut self, project_on: bool, inspector_on: bool, utility_on: bool) {
        self.project_toggle.snap_to(project_on);
        self.inspector_toggle.snap_to(inspector_on);
        self.utility_toggle.snap_to(utility_on);
    }

    pub(crate) fn tick(&mut self, frame_time: Instant) {
        self.project_drawer.tick(frame_time);
        self.utility_drawer.tick(frame_time);
        self.project_toggle.tick(frame_time);
        self.inspector_toggle.tick(frame_time);
        self.utility_toggle.tick(frame_time);
    }

    pub(crate) fn is_animating(&self) -> bool {
        self.project_drawer.is_animating()
            || self.utility_drawer.is_animating()
            || self.project_toggle.is_animating()
            || self.inspector_toggle.is_animating()
            || self.utility_toggle.is_animating()
    }
}

impl WorkbenchShell {
    pub(crate) fn new(
        project_rail_intent: ProjectRailIntent,
        reduced_motion: bool,
        show_design_lab: bool,
        status: String,
    ) -> Self {
        Self {
            project_rail_intent,
            presentation: ShellPresentationSnapshot {
                project_rail: None,
                inspector: PanelPresentation::Hidden,
                utility: InspectorUtilityPresentation::Hidden,
            },
            open_overlay: None,
            project_menu_focus: 0,
            project_rail_reveal: ProjectRailRevealState::default(),
            motion: ShellMotionState::new(reduced_motion),
            inspector_split_hovered: false,
            inspector_split_dragging: false,
            notifications: Vec::new(),
            next_notification_id: 1,
            show_design_lab,
            foreground_view: None,
            command_palette_open: false,
            command_palette_query: String::new(),
            command_palette_selected: 0,
            project_picker: ProjectPickerState::default(),
            status,
        }
    }

    pub(crate) fn active_foreground(&self) -> Option<ShellForeground> {
        if self.show_design_lab {
            Some(ShellForeground::DesignLab)
        } else if self.foreground_view == Some(ForegroundView::Preferences) {
            Some(ShellForeground::Preferences)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayState {
    Project(ProjectId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForegroundView {
    Preferences,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellForeground {
    DesignLab,
    Preferences,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfirmationSurface {
    Paste,
    Recovery,
    WindowClose,
    ProjectAction,
    ProjectClose,
    AgentClose,
    PaneClose,
    WebsiteData,
    LegacyImport,
    EditorClose,
    FileOverwrite,
    DirtyDelete,
    FileDelete,
    Git,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ConfirmationAvailability {
    pub window_close: bool,
    pub project_action: bool,
    pub project_close: bool,
    pub agent_close: bool,
    pub pane_close: bool,
    pub website_data: bool,
    pub legacy_import: bool,
    pub editor_close: bool,
    pub file_overwrite: bool,
    pub dirty_delete: bool,
    pub file_delete: bool,
    pub git: bool,
}

impl ConfirmationSurface {
    pub(crate) fn resolve(availability: ConfirmationAvailability) -> Option<Self> {
        [
            (Self::WindowClose, availability.window_close),
            (Self::ProjectAction, availability.project_action),
            (Self::ProjectClose, availability.project_close),
            (Self::AgentClose, availability.agent_close),
            (Self::PaneClose, availability.pane_close),
            (Self::WebsiteData, availability.website_data),
            (Self::LegacyImport, availability.legacy_import),
            (Self::FileOverwrite, availability.file_overwrite),
            (Self::EditorClose, availability.editor_close),
            (Self::DirtyDelete, availability.dirty_delete),
            (Self::FileDelete, availability.file_delete),
            (Self::Git, availability.git),
        ]
        .into_iter()
        .find_map(|(surface, available)| available.then_some(surface))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotificationKind {
    Info,
    Error,
}

#[derive(Clone, Debug)]
pub(crate) struct Notification {
    pub id: u64,
    pub message: String,
    pub kind: NotificationKind,
    pub expires_at: Instant,
}
