pub(crate) mod agent_sessions;
pub(crate) mod editor;
pub(crate) mod files;
pub(crate) mod git;
pub(crate) mod inspector;
pub(crate) mod runtime;
pub(crate) mod terminal;

use super::super::*;
use crate::agents::AgentRefreshPolicy;

#[derive(Clone, Debug)]
pub(crate) enum PendingProjectAction {
    Close(ProjectId),
    Retarget(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentCloseDisposition {
    Close,
    RequestConfirmation,
    AwaitConfirmation,
    Reject,
}

#[derive(Clone, Debug)]
pub(crate) struct PaneSplitDrag {
    pub project_id: ProjectId,
    pub address: WorkspaceSplitAddress,
    pub axis: SplitAxis,
    pub parent_bounds: Rectangle,
    pub starting_ratio: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingPaneClose {
    pub source: PaneWorkspaceScope,
    pub target: PaneWorkspaceScope,
    pub risk: PaneCloseRisk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneCommandRoute {
    SplitRight,
    SplitDown,
    ClosePane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickOpenDestination {
    Pane(PaneWorkspaceScope),
    Inspector(InspectorWorkspaceScope),
}

pub(crate) fn command_focus_context_is_live(
    route: CommandRoute,
    requested: CommandFocusKind,
    fresh: CommandFocusKind,
    exact_editor_is_live: bool,
) -> bool {
    route != CommandRoute::CloseActiveTab
        || requested == CommandFocusKind::PaneTab
        || (requested == CommandFocusKind::Editor && exact_editor_is_live)
        || requested == fresh
}

pub(crate) fn inspector_folder_picker_directory(
    inspector_directory: &Path,
    project_root: &Path,
) -> PathBuf {
    if inspector_directory.is_dir() {
        inspector_directory.to_path_buf()
    } else {
        project_root.to_path_buf()
    }
}

pub(crate) fn command_palette_selection_offset(
    categories: &[CommandCategory],
    selected: usize,
    grouped: bool,
) -> f32 {
    let selected = selected.min(categories.len().saturating_sub(1));
    let row_stride = Metrics::COMMAND_PALETTE_ROW + Metrics::SPACE_1;
    if !grouped || categories.is_empty() {
        return selected as f32 * row_stride;
    }
    let category_count = categories
        .iter()
        .take(selected + 1)
        .enumerate()
        .filter(|(index, category)| *index == 0 || categories[index - 1] != **category)
        .count();
    selected as f32 * row_stride + category_count as f32 * (Metrics::CONTROL + Metrics::SPACE_1)
}

pub(crate) fn command_palette_results_height(
    categories: &[CommandCategory],
    grouped: bool,
    visible_rows: usize,
) -> f32 {
    let row_count = Metrics::clamp_command_palette_visible_rows(visible_rows).min(categories.len());
    if row_count == 0 {
        return Metrics::COMMAND_PALETTE_ROW;
    }
    let category_count = if grouped {
        categories
            .iter()
            .take(row_count)
            .enumerate()
            .filter(|(index, category)| *index == 0 || categories[index - 1] != **category)
            .count()
    } else {
        0
    };
    let element_count = row_count + category_count;
    row_count as f32 * Metrics::COMMAND_PALETTE_ROW
        + category_count as f32 * Metrics::CONTROL
        + element_count.saturating_sub(1) as f32 * Metrics::SPACE_1
}

pub(crate) fn resolve_quick_open_destination(
    origin: FocusAddress,
    project_id: ProjectId,
    active_pane: PaneWorkspaceScope,
    inspector: InspectorWorkspaceScope,
    pane_exists: impl Fn(PaneWorkspaceScope) -> bool,
) -> Option<QuickOpenDestination> {
    let Some(scope) = origin.scope else {
        return pane_exists(active_pane).then_some(QuickOpenDestination::Pane(active_pane));
    };
    if scope.project_id != project_id {
        return None;
    }
    let pane = PaneWorkspaceScope {
        project_id: scope.project_id,
        pane_id: scope.pane_id,
    };
    if pane_exists(pane) {
        return Some(QuickOpenDestination::Pane(pane));
    }
    if scope.pane_id == inspector.pane_id
        && origin
            .inspector_instance_id
            .is_none_or(|instance_id| instance_id == inspector.instance_id)
    {
        return Some(QuickOpenDestination::Inspector(inspector));
    }
    None
}

#[derive(Clone, Debug)]
pub(crate) struct PaneTabDropTarget {
    pub destination: PaneTabDropDestination,
    pub index: usize,
    pub marker: Rectangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneTabDropDestination {
    General(PaneWorkspaceScope),
    Inspector(InspectorWorkspaceScope),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneTabDragSource {
    General {
        pane: PaneWorkspaceScope,
        tab_id: WorkspaceTabId,
    },
    InspectorEditor {
        inspector: InspectorWorkspaceScope,
        view_id: EditorViewId,
    },
    InspectorPreview {
        inspector: InspectorWorkspaceScope,
        view_id: PreviewViewId,
    },
}

impl PaneTabDragSource {
    pub fn project_id(self) -> ProjectId {
        match self {
            Self::General { pane, .. } => pane.project_id,
            Self::InspectorEditor { inspector, .. } => inspector.project_id,
            Self::InspectorPreview { inspector, .. } => inspector.project_id,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PaneTabDrag {
    pub source: PaneTabDragSource,
    pub kind: PaneTabKind,
    pub label: String,
    pub dirty: bool,
    pub width: f32,
    pub origin: Option<Point>,
    pub position: Option<Point>,
    pub dragging: bool,
    pub target: Option<PaneTabDropTarget>,
}

pub(crate) fn resolve_agent_close(
    running: bool,
    target: AgentTabScope,
    pending: Option<AgentTabScope>,
    confirmed: bool,
) -> AgentCloseDisposition {
    if !running {
        return AgentCloseDisposition::Close;
    }
    if confirmed {
        return if pending == Some(target) {
            AgentCloseDisposition::Close
        } else {
            AgentCloseDisposition::Reject
        };
    }
    if pending.is_none() {
        AgentCloseDisposition::RequestConfirmation
    } else {
        AgentCloseDisposition::AwaitConfirmation
    }
}

pub(crate) fn tab_drag_threshold_crossed(origin: Point, current: Point) -> bool {
    let dx = current.x - origin.x;
    let dy = current.y - origin.y;
    dx * dx + dy * dy >= 16.0
}

pub(crate) struct WorkbenchController {
    pub(in crate::app) last_notice: Option<Instant>,
    pub(in crate::app) terminal_find: Option<terminal_tools::Find>,
    pub pending_paste: Option<(PtyTabScope, String)>,
    pub recovery_notice: bool,
    pub command_registry: CommandRegistry,
    pub agent_providers: AgentProviderRegistry,
    pub live_agent_sessions: HashMap<AgentSessionKey, AgentTabScope>,
    pub pending_agent_close: Option<AgentTabScope>,
    pub pending_pane_close: Option<PendingPaneClose>,
    pub pending_website_data_clear: bool,
    pub pane_tab_drag: Option<PaneTabDrag>,
    pub pane_tab_pointer: Option<(PaneTabDragSource, Point)>,
    pub pane_tab_viewport_offsets: HashMap<PaneWorkspaceScope, f32>,
    pub inspector_tab_viewport_offsets: HashMap<InspectorWorkspaceScope, f32>,
    pub pane_split_hovered: Option<(ProjectId, WorkspaceSplitAddress)>,
    pub pane_split_drag: Option<PaneSplitDrag>,
    pub grids: HashMap<ProjectId, WorkspaceGrid>,
    pub preview_grid: Option<WorkspaceGrid>,
    pub preview_active: Option<WorkspacePaneId>,
    pub native_preview_projection: Vec<crate::preview::PreviewSurfaceProjection>,
    pub preview_snapshots: HashMap<
        PreviewViewId,
        (
            PreviewGeneration,
            crate::preview::PreviewSurfaceSize,
            crate::preview::PreviewSnapshotEpoch,
            iced::widget::image::Handle,
        ),
    >,
    /// The exact responsive size used by the current Iced composition.
    ///
    /// Native Preview geometry must use this frame clock instead of cached
    /// window events, which can trail AppKit during continuous live resize.
    pub live_frame_size: Cell<Size>,
    pub persistence_due: Option<Instant>,
    pub pending_legacy_import: bool,
    pub pending_project_action: Option<PendingProjectAction>,
    pub projects: Vec<Project>,
    pub active_project: usize,
    pub next_project_id: ProjectId,
    pub next_tab_id: TabId,
    pub pending_project_close: Option<ProjectId>,
    pub keyboard_modifiers: keyboard::Modifiers,
    pub forwarded_terminal_key_presses: HashMap<String, PtyTabScope>,
    pub host_owned_key_presses: HashSet<String>,
    pub cursor_visible: bool,
    /// Last keyboard or window-focus activity. Cursor blinking rests after
    /// `CURSOR_BLINK_REST_AFTER` without activity so an idle window stops
    /// submitting frames (see docs/gpu-memory-footprint.md).
    pub cursor_blink_activity_at: Instant,
    pub cursor_blink_resting: bool,
    pub font_size: f32,
    pub cell_width: f32,
    pub row_height: f32,
}

pub(crate) struct WorkbenchSubscriptionPolicy {
    pub inspector_utility_reveal: Option<InspectorWorkspaceScope>,
    pub agent_sessions_visible: Option<InspectorWorkspaceScope>,
    pub git_safety_probe: bool,
    pub cursor_blink: bool,
    /// The focused editor whose caret should blink, if any.
    pub editor_caret_blink: Option<EditorViewScope>,
}

pub(crate) fn agent_provider_refresh_interval(
    policy: AgentRefreshPolicy,
    has_pending_session: bool,
    has_running_session: bool,
    visible: bool,
) -> Option<Duration> {
    if has_pending_session {
        Some(policy.pending_interval)
    } else if has_running_session {
        Some(policy.running_interval)
    } else if visible {
        Some(policy.visible_interval)
    } else {
        None
    }
}

impl WorkbenchController {
    pub(crate) fn subscription(
        &self,
        policy: WorkbenchSubscriptionPolicy,
    ) -> Subscription<Message> {
        let mut subscriptions = Vec::new();
        if self.persistence_due.is_some() {
            subscriptions
                .push(time::every(Duration::from_millis(100)).map(|_| Message::PersistTick));
        }
        if self.pane_split_drag.is_some() {
            subscriptions.push(event::listen_with(pane_interaction_release_event));
        }
        if self.pane_tab_drag.is_some() {
            subscriptions.push(event::listen_with(pane_tab_drag_event));
        }
        if let Some(scope) = policy.inspector_utility_reveal {
            subscriptions.push(time::every(Duration::from_millis(16)).with(scope).map(
                |(scope, _)| {
                    Message::InspectorWorkspaceScoped(
                        scope,
                        Box::new(InspectorWorkspaceMessage::Utility(
                            InspectorUtilityMessage::RevealTick,
                        )),
                    )
                },
            ));
        }
        for project in &self.projects {
            let visible = policy.agent_sessions_visible.is_some_and(|scope| {
                scope.project_id == project.id && project.inspector_at(scope).is_some()
            });
            for descriptor in self.agent_providers.descriptors() {
                let Some(adapter) = self.agent_providers.get(&descriptor.id) else {
                    continue;
                };
                let mut has_pending_session = false;
                let mut has_running_session = false;
                for tab in project
                    .general_workspaces()
                    .flat_map(|(_, workspace)| workspace.agent_tabs())
                    .filter(|tab| tab.provider == descriptor.id && tab.is_running())
                {
                    if tab.session.is_some() {
                        has_running_session = true;
                    } else {
                        has_pending_session = true;
                    }
                }
                let Some(interval) = agent_provider_refresh_interval(
                    adapter.refresh_policy(),
                    has_pending_session,
                    has_running_session,
                    visible,
                ) else {
                    continue;
                };
                subscriptions.push(time::every(interval).with((project.id, descriptor.id)).map(
                    |((project_id, provider), _)| {
                        Message::AgentProviderRefreshTick(project_id, provider)
                    },
                ));
            }
        }
        if policy.git_safety_probe {
            subscriptions
                .push(time::every(Duration::from_secs(30)).map(|_| Message::GitSafetyProbeTick));
        }
        if policy.cursor_blink {
            subscriptions
                .push(time::every(Duration::from_millis(500)).map(|_| Message::CursorBlink));
        }
        if let Some(scope) = policy.editor_caret_blink {
            // Matches the code editor's own 530 ms blink interval.
            subscriptions.push(
                time::every(Duration::from_millis(530))
                    .with(scope)
                    .map(|(scope, _)| Message::EditorCaretBlink(scope)),
            );
        }
        for (index, project) in self.projects.iter().enumerate() {
            for (provider, root, receiver) in
                project.services.agent_sessions.metadata_event_receivers()
            {
                subscriptions.push(
                    Subscription::run_with(
                        AgentMetadataEventSource {
                            project_id: project.id,
                            provider,
                            root,
                            receiver,
                        },
                        agent_metadata_event_stream,
                    )
                    .map(|(project_id, provider)| {
                        Message::AgentSessionMetadataChanged(project_id, provider)
                    }),
                );
            }
            if project.terminal_workspace && index == self.active_project {
                let paths = project.terminal_refresh_paths();
                if !paths.is_empty() {
                    subscriptions.push(Subscription::run_with(
                        (project.id, project.inspector_context_generation(), paths),
                        terminal_file_event_stream,
                    ));
                }
            }
            if let Some(watcher) = project.file_watcher() {
                subscriptions.push(
                    Subscription::run_with(
                        FileEventSource {
                            id: project.id,
                            generation: project.inspector_context_generation(),
                            receiver: watcher.event_receiver(),
                        },
                        file_event_stream,
                    )
                    .map(|(project_id, generation, batch)| {
                        Message::FileSystemChanged(project_id, generation, batch)
                    }),
                );
            }
            if let Some(watcher) = project.git_metadata_watcher() {
                subscriptions.push(
                    Subscription::run_with(
                        GitMetadataEventSource {
                            id: project.id,
                            generation: project.inspector_context_generation(),
                            receiver: watcher.event_receiver(),
                        },
                        git_metadata_event_stream,
                    )
                    .map(|(project_id, generation)| {
                        Message::GitMetadataChanged(project_id, generation)
                    }),
                );
            }
            for (workspace, terminal) in project.general_workspaces() {
                for tab in terminal.terminal_tabs() {
                    let scope = TerminalTabScope {
                        workspace,
                        tab_id: tab.id,
                    };
                    subscriptions.push(
                        Subscription::run_with(
                            EventSource {
                                runtime: project.terminal_runtime_scope(tab.id),
                                receiver: tab.events.clone(),
                            },
                            terminal_event_stream,
                        )
                        .map(map_terminal_subscription_event),
                    );
                    if tab.engine.lock().ok().is_some_and(|engine| {
                        engine.interaction_snapshot().capability.synchronized_output
                    }) {
                        subscriptions.push(
                            time::every(Duration::from_secs(1))
                                .with(PtyTabScope::Terminal(scope))
                                .map(|(scope, _)| Message::SynchronizedOutputTimeout(scope)),
                        );
                    }
                }
                for entry in &terminal.tabs {
                    let Some(tab) = entry.content.agent() else {
                        continue;
                    };
                    let Some(runtime) = tab.running_runtime() else {
                        continue;
                    };
                    let scope = AgentTabScope {
                        workspace,
                        workspace_tab_id: entry.id,
                        agent_tab_id: tab.id,
                    };
                    subscriptions.push(
                        Subscription::run_with(
                            AgentEventSource {
                                runtime: AgentRuntimeScope {
                                    project_id: workspace.project_id,
                                    agent_tab_id: tab.id,
                                    generation: tab.runtime_generation(),
                                },
                                receiver: runtime.events.clone(),
                            },
                            agent_event_stream,
                        )
                        .map(map_agent_subscription_event),
                    );
                    if runtime.engine.lock().ok().is_some_and(|engine| {
                        engine.interaction_snapshot().capability.synchronized_output
                    }) {
                        subscriptions.push(
                            time::every(Duration::from_secs(1))
                                .with(PtyTabScope::Agent(scope))
                                .map(|(scope, _)| Message::SynchronizedOutputTimeout(scope)),
                        );
                    }
                }
            }
        }
        Subscription::batch(subscriptions)
    }

    pub(crate) fn update(&mut self, message: WorkbenchMessage) -> ControllerResult<Message> {
        ControllerResult::effect(AppEffect::Route(AppRoute::Workbench(message)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_scope(pane_id: u64, tab_id: u64) -> AgentTabScope {
        AgentTabScope {
            workspace: PaneWorkspaceScope {
                project_id: 7,
                pane_id: WorkspacePaneId(pane_id),
            },
            workspace_tab_id: WorkspaceTabId(tab_id),
            agent_tab_id: tab_id,
        }
    }

    #[test]
    fn running_agent_close_is_a_two_phase_transaction() {
        let target = agent_scope(3, 11);

        assert_eq!(
            resolve_agent_close(true, target, None, false),
            AgentCloseDisposition::RequestConfirmation
        );
        assert_eq!(
            resolve_agent_close(true, target, Some(target), false),
            AgentCloseDisposition::AwaitConfirmation
        );
        assert_eq!(
            resolve_agent_close(true, target, Some(target), true),
            AgentCloseDisposition::Close
        );
    }

    #[test]
    fn confirmation_cannot_close_an_unrelated_agent() {
        let target = agent_scope(3, 11);
        let other = agent_scope(4, 12);

        assert_eq!(
            resolve_agent_close(true, target, Some(other), true),
            AgentCloseDisposition::Reject
        );
        assert_eq!(
            resolve_agent_close(true, target, Some(other), false),
            AgentCloseDisposition::AwaitConfirmation
        );
    }

    #[test]
    fn stopped_agent_closes_without_confirmation() {
        let target = agent_scope(3, 11);
        assert_eq!(
            resolve_agent_close(false, target, None, false),
            AgentCloseDisposition::Close
        );
    }

    #[test]
    fn provider_refresh_cadence_prioritizes_pending_running_and_visibility() {
        let policy = AgentRefreshPolicy::default();
        assert_eq!(
            agent_provider_refresh_interval(policy, true, true, true),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            agent_provider_refresh_interval(policy, false, true, true),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            agent_provider_refresh_interval(policy, false, false, true),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            agent_provider_refresh_interval(policy, false, false, false),
            None
        );
    }

    #[test]
    fn provider_running_override_is_honored_without_changing_other_cadences() {
        let policy = AgentRefreshPolicy {
            running_interval: Duration::from_secs(2),
            ..AgentRefreshPolicy::default()
        };
        assert_eq!(
            agent_provider_refresh_interval(policy, false, true, false),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            agent_provider_refresh_interval(policy, false, false, true),
            Some(Duration::from_secs(5))
        );
    }

    #[test]
    fn palette_height_counts_visible_commands_and_group_headers() {
        let categories = [
            CommandCategory::Application,
            CommandCategory::Application,
            CommandCategory::Project,
            CommandCategory::Project,
            CommandCategory::Pane,
            CommandCategory::Pane,
        ];
        let grouped = command_palette_results_height(&categories, true, 5);
        let filtered = command_palette_results_height(&categories, false, 5);
        assert_eq!(
            filtered,
            5.0 * Metrics::COMMAND_PALETTE_ROW + 4.0 * Metrics::SPACE_1
        );
        assert_eq!(
            grouped,
            filtered + 3.0 * Metrics::CONTROL + 3.0 * Metrics::SPACE_1
        );
    }

    #[test]
    fn palette_height_uses_one_row_for_an_empty_result() {
        assert_eq!(
            command_palette_results_height(&[], false, 5),
            Metrics::COMMAND_PALETTE_ROW
        );
    }
}
