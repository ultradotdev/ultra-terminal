use super::*;
use std::collections::HashSet;

pub(crate) fn preserve_requested_project_target(
    fresh: &mut CommandTarget,
    requested: &CommandTarget,
) {
    if requested.project_id.is_some() {
        fresh.project_id = requested.project_id;
    }
}

impl App {
    pub(in crate::app) fn ensure_terminal_workspace(&mut self) {
        if self.workbench.projects.iter().any(|p| p.terminal_workspace) {
            return;
        }
        let (root, warning) = persistence::default_project_directory(&self.config);
        if let Some(warning) = warning {
            self.shell.state.status = warning;
        }
        let id = self.workbench.next_project_id;
        self.workbench.next_project_id = id.saturating_add(1);
        let mut project = Project::standalone(id, root.clone());
        if self.workbench.projects.is_empty() {
            let pane = project.primary_pane_scope();
            if let Err(error) = project
                .general_at_mut(pane)
                .expect("initial pane")
                .add_tab_at(&mut self.workbench.next_tab_id, root, &self.config)
            {
                self.shell.state.status = error.to_string();
            }
        } else {
            self.workbench.active_project += 1;
        }
        self.workbench.projects.insert(0, project);
        self.sync_workspace_grids();
    }

    pub(in crate::app) fn restore_workspace(&mut self, state: PersistedWorkspace) -> Task<Message> {
        let mut warnings = Vec::new();
        let mut preparations = Vec::new();
        let active_id = state.active_project_id;
        let legacy_inspector_visible = state.inspector_visible;
        self.workbench.projects.clear();
        for project in &state.projects {
            match Project::restore(
                project,
                legacy_inspector_visible,
                &mut self.workbench.next_tab_id,
                &self.config,
                &mut warnings,
            ) {
                Ok(project) => {
                    self.workbench.next_project_id = self
                        .workbench
                        .next_project_id
                        .max(project.id.saturating_add(1));
                    if !project.terminal_workspace {
                        preparations.push((project.id, project.root().to_path_buf()));
                    }
                    self.workbench.projects.push(project);
                }
                Err(error) => warnings.push(error.to_string()),
            }
        }
        self.workbench.active_project = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == active_id)
            .unwrap_or(0);
        if !warnings.is_empty() {
            self.shell.state.status = warnings.join("  ");
        }
        Task::batch(
            preparations
                .into_iter()
                .map(|(project_id, root)| self.prepare_project_root(project_id, root)),
        )
    }

    pub(in crate::app) fn workspace_state(&self) -> Option<PersistedWorkspace> {
        let active_project_id = self
            .workbench
            .projects
            .get(self.workbench.active_project)?
            .id;
        Some(PersistedWorkspace {
            schema_version: persistence::WORKSPACE_SCHEMA_VERSION,
            active_project_id,
            inspector_visible: self
                .workbench
                .projects
                .iter()
                .any(|project| project.inspector_placement().intent == InspectorIntent::Open),
            projects: self
                .workbench
                .projects
                .iter()
                .map(|project| {
                    let terminal_scope = project.persistence_pane_scope();
                    let active_tab_id = terminal_scope
                        .and_then(|scope| project.general_at(scope))
                        .and_then(workspace::PrimaryPanePersistenceAdapter::active_tab_id)
                        .unwrap_or_default();
                    let (inspector, inspector_placement) =
                        workspace::PrimaryInspectorPersistenceAdapter::primary(project);
                    let current_browse_root = project.inspector_browse_root().to_path_buf();
                    let mut browse_contexts = vec![PersistedFilesContext {
                        root: current_browse_root.clone(),
                        filter_query: inspector.files.filter_query.clone(),
                        expanded_directories: inspector
                            .files
                            .expanded_directories
                            .iter()
                            .cloned()
                            .collect(),
                        selected_path: inspector.files.selected_path.clone(),
                        tree_scroll: 0.0,
                    }];
                    browse_contexts.extend(
                        inspector
                            .context
                            .browse_states
                            .iter()
                            .filter(|(root, _)| *root != &current_browse_root)
                            .take(15)
                            .map(|(root, state)| PersistedFilesContext {
                                root: root.clone(),
                                filter_query: state.filter_query.clone(),
                                expanded_directories: state
                                    .expanded_directories
                                    .iter()
                                    .cloned()
                                    .collect(),
                                selected_path: state.selected_path.clone(),
                                tree_scroll: state.tree_scroll,
                            }),
                    );
                    let current_git_root = project.git_root().map(Path::to_path_buf);
                    let mut repository_contexts = current_git_root
                        .as_ref()
                        .map(|root| {
                            vec![PersistedGitContext {
                                root: root.clone(),
                                selected_path: inspector.git.selected_path.clone(),
                                selected_source: inspector.git.selected_source,
                                expanded_paths: inspector
                                    .git
                                    .expanded_paths
                                    .iter()
                                    .cloned()
                                    .collect(),
                                expansion_initialized: inspector.git.expansion_initialized,
                                review_scroll: 0.0,
                                commit_message: inspector.git.commit_draft.subject.clone(),
                                commit_body: inspector.git.commit_draft.body.clone(),
                                branch_input: inspector.git.branch_input.clone(),
                                recent_branches: inspector.git.recent_branches.clone(),
                            }]
                        })
                        .unwrap_or_default();
                    repository_contexts.extend(
                        inspector
                            .context
                            .repository_states
                            .iter()
                            .filter(|(root, _)| Some(*root) != current_git_root.as_ref())
                            .take(16usize.saturating_sub(repository_contexts.len()))
                            .map(|(root, state)| PersistedGitContext {
                                root: root.clone(),
                                selected_path: state.selected_path.clone(),
                                selected_source: state.selected_source,
                                expanded_paths: state.expanded_paths.iter().cloned().collect(),
                                expansion_initialized: state.expansion_initialized,
                                review_scroll: state.review_scroll,
                                commit_message: state.commit_subject.clone(),
                                commit_body: state.commit_body.clone(),
                                branch_input: state.branch_input.clone(),
                                recent_branches: state.recent_branches.clone(),
                            }),
                    );
                    let general_layout = project.workbench.general_layout();
                    let active_general_pane = project
                        .workbench
                        .general_at(project.workbench.active_pane)
                        .map(|_| project.workbench.active_pane)
                        .unwrap_or(project.workbench.primary_general_id());
                    let persisted_workbench = PersistedProjectWorkbench {
                        primary_general_pane_id: project.workbench.primary_general_id(),
                        general_layout: (&general_layout).into(),
                        active_pane_id: active_general_pane,
                        panes: project
                            .workbench
                            .general_pane_ids_in_layout()
                            .into_iter()
                            .filter_map(|pane_id| {
                                let pane = project.workbench.general_at(pane_id)?;
                                let tabs = pane
                                    .tabs
                                    .iter()
                                    .filter_map(|entry| {
                                        let content = match &entry.content {
                                            WorkspaceTab::Terminal(tab) => {
                                                PersistedWorkspaceTab::Terminal(
                                                    PersistedTerminalTab {
                                                        id: tab.id,
                                                        title: tab
                                                            .persisted_legacy_title()
                                                            .to_owned(),
                                                        working_directory: tab
                                                            .working_directory
                                                            .clone(),
                                                    },
                                                )
                                            }
                                            WorkspaceTab::Editor(view_id) => {
                                                let view = project
                                                    .workbench
                                                    .editor_views
                                                    .view(*view_id)?;
                                                let document = project
                                                    .services
                                                    .documents
                                                    .document(view.document)?;
                                                let (cursor_line, cursor_column) =
                                                    view.cursor_position();
                                                PersistedWorkspaceTab::Editor(
                                                    persistence::PersistedEditorView {
                                                        view_id: *view_id,
                                                        document_id: view.document,
                                                        document_path: document.path.clone(),
                                                        cursor_line,
                                                        cursor_column,
                                                        viewport_scroll: view.viewport_scroll(),
                                                        wrap: view.surface.wrap_enabled(),
                                                        markdown_presentation: view
                                                            .markdown_presentation,
                                                        markdown_preview_scroll: view
                                                            .markdown_preview_scroll,
                                                        language_override: document
                                                            .language_override(),
                                                    },
                                                )
                                            }
                                            WorkspaceTab::Agent(tab) => {
                                                PersistedWorkspaceTab::Agent(
                                                    persistence::PersistedAgentTab {
                                                        provider: tab.provider.0.clone(),
                                                        native_session_id: tab
                                                            .session
                                                            .as_ref()
                                                            .map(|session| {
                                                                session.native_id.clone()
                                                            }),
                                                        title: tab.title.clone(),
                                                        working_directory: tab.cwd.clone(),
                                                    },
                                                )
                                            }
                                            WorkspaceTab::Preview(view_id) => {
                                                let view =
                                                    project.services.previews.get(*view_id)?;
                                                let location = view
                                                    .last_completed_location
                                                    .as_ref()
                                                    .unwrap_or(&view.location)
                                                    .clone();
                                                PersistedWorkspaceTab::Preview(
                                                    persistence::PersistedPreviewView {
                                                        view_id: *view_id,
                                                        title: view.title.clone(),
                                                        location,
                                                    },
                                                )
                                            }
                                        };
                                        Some(PersistedWorkspaceTabEntry {
                                            id: entry.id,
                                            content,
                                        })
                                    })
                                    .collect();
                                Some(PersistedGeneralPane {
                                    id: pane_id,
                                    active_tab_id: pane.active_tab_id,
                                    tabs,
                                })
                            })
                            .collect(),
                    };
                    PersistedProject {
                        terminal_workspace: project.terminal_workspace,
                        id: project.id,
                        name: project.name().to_owned(),
                        root: project.root().to_path_buf(),
                        git_root: project.git_root().map(Path::to_path_buf),
                        active_tab_id,
                        inspector_mode: inspector.mode,
                        inspector_intent: Some(inspector_placement.intent),
                        preferred_inspector_fraction: inspector_placement.preferred_fraction,
                        inspector_utility_intent: inspector.utility_intent,
                        inspector_context: PersistedInspectorContext {
                            source: inspector.context.source.clone(),
                            custom_folder: inspector.context.custom_folder.clone(),
                            browse_contexts,
                            repository_contexts,
                        },
                        files: PrimaryEditorPersistenceAdapter::persist(project, inspector),
                        agent_sessions: persistence::PersistedAgentSessionsPresentation {
                            query: inspector.agent_sessions.query.clone(),
                            selected_session: inspector.agent_sessions.selected_session.clone(),
                            expanded_providers: inspector
                                .agent_sessions
                                .expanded_providers
                                .iter()
                                .cloned()
                                .collect(),
                        },
                        inspector_previews: persistence::PersistedInspectorPreviews {
                            active: inspector.previews.active,
                            views: inspector
                                .previews
                                .views
                                .iter()
                                .filter_map(|view_id| {
                                    let view = project.services.previews.get(*view_id)?;
                                    Some(persistence::PersistedPreviewView {
                                        view_id: *view_id,
                                        title: view.title.clone(),
                                        location: view
                                            .last_completed_location
                                            .as_ref()
                                            .unwrap_or(&view.location)
                                            .clone(),
                                    })
                                })
                                .collect(),
                        },
                        git: PersistedGit {
                            selected_path: inspector.git.selected_path.clone(),
                            selected_source: inspector.git.selected_source,
                            expanded_paths: inspector.git.expanded_paths.iter().cloned().collect(),
                            expansion_initialized: inspector.git.expansion_initialized,
                            commit_message: inspector.git.commit_draft.subject.clone(),
                            commit_body: inspector.git.commit_draft.body.clone(),
                            branch_input: inspector.git.branch_input.clone(),
                            recent_branches: inspector.git.recent_branches.clone(),
                            diff_states: Vec::new(),
                        },
                        workbench: Some(persisted_workbench),
                        tabs: project
                            .general_workspaces()
                            .flat_map(|(_, workspace)| workspace.terminal_tabs())
                            .map(|tab| PersistedTerminalTab {
                                id: tab.id,
                                title: tab.persisted_legacy_title().to_owned(),
                                working_directory: tab.working_directory.clone(),
                            })
                            .collect(),
                    }
                })
                .collect(),
        })
    }

    pub(in crate::app) fn mark_persistence(&mut self) {
        if !self.launch_mode.is_fixture() || self.launch_mode.allows_fixture_workspace_persistence()
        {
            self.workbench.persistence_due = Some(Instant::now() + Duration::from_millis(300));
        }
    }

    pub(in crate::app) fn notify(&mut self, message: impl Into<String>, kind: NotificationKind) {
        let message = message.into();
        self.shell.state.status = message.clone();
        let duration = match kind {
            NotificationKind::Info => Duration::from_secs(5),
            NotificationKind::Error => Duration::from_secs(8),
        };
        let notification = Notification {
            id: self.shell.state.next_notification_id,
            message,
            kind,
            expires_at: Instant::now() + duration,
        };
        self.shell.state.next_notification_id =
            self.shell.state.next_notification_id.saturating_add(1);
        self.shell.state.notifications.push(notification);
        if self.shell.state.notifications.len() > 8 {
            self.shell.state.notifications.remove(0);
        }
    }

    pub(in crate::app) fn save_config_silently(&mut self) {
        if self.launch_mode.is_fixture() && !self.launch_mode.allows_fixture_workspace_persistence()
        {
            return;
        }
        if let Err(error) = persistence::save_config(&self.paths, &self.config) {
            self.notify(error.to_string(), NotificationKind::Error);
        }
    }

    pub(in crate::app) fn save_config_with_feedback(&mut self, message: impl Into<String>) {
        if self.launch_mode.is_fixture() {
            self.notify(message, NotificationKind::Info);
            return;
        }
        match persistence::save_config(&self.paths, &self.config) {
            Ok(()) => self.notify(message, NotificationKind::Info),
            Err(error) => self.notify(error.to_string(), NotificationKind::Error),
        }
    }

    pub(in crate::app) fn close_quick_open(&mut self) {
        if self.routed_inspector().files.quick_open_visible {
            self.routed_inspector_mut().files.quick_open_visible = false;
            self.routed_inspector_mut().files.quick_open_query.clear();
            self.routed_inspector_mut().files.quick_open_results.clear();
            self.routed_inspector_mut()
                .files
                .reset_quick_open_selection();
            self.dismiss_focus_target(FocusTarget::QuickOpen);
        }
    }

    pub(in crate::app) fn close_command_palette(&mut self) {
        if self.shell.state.command_palette_open {
            self.shell.state.command_palette_open = false;
            self.shell.state.command_palette_query.clear();
            self.dismiss_focus_target(FocusTarget::CommandPalette);
        }
    }

    pub(in crate::app) fn close_project_picker(&mut self) {
        if self.shell.state.project_picker.open {
            self.shell.state.project_picker.close();
            self.dismiss_focus_target(FocusTarget::ProjectPicker);
        }
    }

    pub(in crate::app) fn open_project_picker(&mut self) -> Task<Message> {
        self.close_quick_open();
        self.close_command_palette();
        self.dismiss_open_overlay();
        let root = self.config.default_directory.clone();
        let generation = self.shell.state.project_picker.begin(root.clone());
        self.capture_focus_target(FocusTarget::ProjectPicker);
        let scan_root = root.clone();
        Task::batch([
            iced::widget::operation::focus("project-picker-input"),
            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        crate::app::controllers::shell::scan_project_picker_root(&scan_root)
                    })
                    .await
                    .unwrap_or_else(|error| Err(format!("Project scan failed: {error}")))
                },
                move |result| Message::ProjectPickerScanned(generation, root, result),
            ),
        ])
    }

    pub(in crate::app) fn open_project_from_picker(&mut self, path: PathBuf) -> Task<Message> {
        self.shell.state.project_picker.close();
        self.dismiss_focus_target(FocusTarget::ProjectPicker);
        self.open_project_and_focus(path)
    }

    pub(in crate::app) fn open_project_and_focus(&mut self, path: PathBuf) -> Task<Message> {
        let task = self.open_project(path, true);
        self.focus_visible_general_tab();
        task
    }

    pub(in crate::app) fn close_preferences(&mut self) {
        if self.shell.state.foreground_view == Some(ForegroundView::Preferences) {
            self.shell.state.foreground_view = None;
            self.dismiss_focus_target(FocusTarget::Preferences);
        }
    }

    pub(in crate::app) fn current_command_target(&self) -> CommandTarget {
        let project = self.active_project();
        let address = self.focus.command_context_address();
        let focused_pane = address
            .scope
            .filter(|scope| scope.project_id == project.id)
            .map(|scope| PaneWorkspaceScope {
                project_id: scope.project_id,
                pane_id: scope.pane_id,
            })
            .filter(|scope| project.general_at(*scope).is_some());
        let pane = focused_pane
            .or_else(|| project.pane_workspace_scope(project.workbench.active_pane))
            .or_else(|| Some(self.resolved_primary_pane_scope()));
        let tab_id = pane
            .and_then(|scope| {
                project
                    .general_at(scope)
                    .and_then(|workspace| workspace.active_workspace_tab())
                    .map(|entry| entry.id)
            })
            .map(Some)
            .unwrap_or(None);
        // Semantic workbench focus is authoritative. AppKit can briefly keep a
        // WKWebView descendant as first responder while an Iced editor is
        // taking focus, but that native handoff must never redirect editor
        // commands back into a stale Preview surface.
        let focus_kind = match address.target {
            FocusTarget::Terminal => CommandFocusKind::Terminal,
            FocusTarget::Agent => CommandFocusKind::Agent,
            FocusTarget::Editor => CommandFocusKind::Editor,
            FocusTarget::Preview => CommandFocusKind::Preview,
            FocusTarget::PreviewLocation => CommandFocusKind::PreviewLocation,
            FocusTarget::Pane => CommandFocusKind::Pane,
            _ => CommandFocusKind::Other,
        };
        let agent = if focus_kind == CommandFocusKind::Agent {
            pane.and_then(|workspace| {
                let agent_tab_id = address.agent_tab_id?;
                let workspace_tab_id = project
                    .general_at(workspace)?
                    .workspace_tab_id_for_agent(agent_tab_id)?;
                Some(AgentTabScope {
                    workspace,
                    workspace_tab_id,
                    agent_tab_id,
                })
            })
        } else {
            None
        };
        let focused_editor = if focus_kind == CommandFocusKind::Editor {
            address.scope.and_then(|scope| {
                let editor = EditorViewScope {
                    project_id: scope.project_id,
                    pane_id: scope.pane_id,
                    view_id: address.editor_view_id?,
                };
                project.editor_view_at(editor).map(|_| editor)
            })
        } else {
            None
        };
        let inspector = self.routed_inspector_scope();
        let presentation = project.inspector_at(inspector);
        let preview = matches!(
            focus_kind,
            CommandFocusKind::Preview | CommandFocusKind::PreviewLocation
        )
        .then(|| {
            address
                .preview_view_id
                .or_else(|| {
                    pane.and_then(|scope| {
                        project
                            .general_at(scope)?
                            .active_workspace_tab()?
                            .content
                            .preview_view_id()
                    })
                })
                .or_else(|| presentation.and_then(|state| state.previews.active))
        })
        .flatten();
        let (selected_path, selected_path_owner) = presentation
            .and_then(|state| match state.mode {
                InspectorMode::Git => state
                    .git
                    .selected_path
                    .clone()
                    .map(|path| (path, CommandOwner::Git)),
                InspectorMode::Files => state
                    .files
                    .selected_path
                    .clone()
                    .map(|path| (path, CommandOwner::Files)),
                InspectorMode::AgentSessions
                | InspectorMode::Preview
                | InspectorMode::SkillsHooks
                | InspectorMode::Mcp => None,
            })
            .map_or((None, None), |(path, owner)| (Some(path), Some(owner)));
        CommandTarget {
            project_id: Some(project.id),
            pane,
            tab_id,
            inspector: Some(inspector),
            inspector_mode: presentation.map(|state| state.mode),
            editor: focused_editor.or_else(|| project.active_editor_scope()),
            agent,
            agent_session: presentation
                .and_then(|state| state.agent_sessions.selected_target.clone()),
            preview,
            selected_path,
            selected_path_owner,
            git_scope: self.git_mutation_scope(inspector),
            focus_kind,
        }
    }

    pub(in crate::app) fn command_message(&self, id: &'static str) -> Message {
        Message::CommandRequested(CommandRequest {
            id: CommandId(id),
            target: self.current_command_target(),
        })
    }

    pub(in crate::app) fn command_message_for_path(
        &self,
        id: &'static str,
        path: PathBuf,
    ) -> Message {
        let mut target = self.current_command_target();
        target.selected_path = Some(path);
        target.selected_path_owner = Some(CommandOwner::Git);
        Message::CommandRequested(CommandRequest {
            id: CommandId(id),
            target,
        })
    }

    pub(in crate::app) fn command_message_for_editor(
        &self,
        id: &'static str,
        editor: EditorViewScope,
    ) -> Message {
        let mut target = self.current_command_target();
        target.project_id = Some(editor.project_id);
        target.editor = Some(editor);
        target.focus_kind = CommandFocusKind::Editor;
        Message::CommandRequested(CommandRequest {
            id: CommandId(id),
            target,
        })
    }

    fn command_availability(
        &self,
        descriptor: &CommandDescriptor,
        target: &CommandTarget,
    ) -> CommandAvailability {
        let disabled = |reason: &str| CommandAvailability::Disabled(reason.to_owned());
        if self.shell.tour.is_some()
            && !matches!(
                descriptor.route,
                CommandRoute::Quit | CommandRoute::StartTour
            )
        {
            return disabled("Finish or skip the tour first");
        }
        if descriptor.route == CommandRoute::StartTour && !self.can_start_tour() {
            return disabled("Return to the workspace to take the tour");
        }
        match descriptor.scope {
            CommandScopeRequirement::Application => {}
            CommandScopeRequirement::Project if target.project_id.is_none() => {
                return disabled("No project is active");
            }
            CommandScopeRequirement::Inspector if target.inspector.is_none() => {
                return disabled("No Inspector is available");
            }
            CommandScopeRequirement::Pane if target.pane.is_none() => {
                return disabled("No general pane is focused");
            }
            CommandScopeRequirement::Editor if target.editor.is_none() => {
                return disabled("No editor is focused");
            }
            CommandScopeRequirement::Agent if target.agent.is_none() => {
                return disabled("No Agent tab is focused");
            }
            CommandScopeRequirement::Preview if target.preview.is_none() => {
                return disabled("No Preview tab is focused");
            }
            CommandScopeRequirement::Git if self.active_project().git_root().is_none() => {
                return match self.active_project().git_repository_discovery() {
                    crate::git::GitRepositoryDiscovery::NotRepository => {
                        disabled("Initialize a repository to enable this command")
                    }
                    crate::git::GitRepositoryDiscovery::Unavailable { error } => disabled(error),
                    crate::git::GitRepositoryDiscovery::Found { .. } => {
                        disabled("Git repository state is unavailable")
                    }
                };
            }
            CommandScopeRequirement::SelectedFile if target.selected_path.is_none() => {
                return disabled("Select a file first");
            }
            CommandScopeRequirement::SelectedAgentSession if target.agent_session.is_none() => {
                return disabled("Select an Agent session first");
            }
            _ => {}
        }
        match descriptor.route {
            CommandRoute::CommandOutput(action) => {
                let tab = target
                    .pane
                    .and_then(|p| self.active_project().general_at(p))
                    .and_then(|w| w.active_terminal_tab());
                if target.focus_kind == CommandFocusKind::Terminal
                    && tab.is_some_and(|t| action.available(t))
                {
                    CommandAvailability::Enabled
                } else {
                    disabled("No matching shell command in this terminal")
                }
            }
            CommandRoute::Find
                if matches!(
                    target.focus_kind,
                    CommandFocusKind::Terminal | CommandFocusKind::Agent
                ) =>
            {
                CommandAvailability::Enabled
            }
            CommandRoute::Find | CommandRoute::FindAndReplace
                if target.focus_kind != CommandFocusKind::Editor =>
            {
                disabled("Focus an editor first")
            }
            CommandRoute::Undo | CommandRoute::Redo
                if !matches!(
                    target.focus_kind,
                    CommandFocusKind::Editor
                        | CommandFocusKind::Preview
                        | CommandFocusKind::PreviewLocation
                ) =>
            {
                disabled("Focus an editor or Preview first")
            }
            CommandRoute::Cut
                if !matches!(
                    target.focus_kind,
                    CommandFocusKind::Editor
                        | CommandFocusKind::Preview
                        | CommandFocusKind::PreviewLocation
                ) =>
            {
                disabled("Focus an editor or Preview first")
            }
            CommandRoute::Undo | CommandRoute::Redo | CommandRoute::Cut
                if target.focus_kind == CommandFocusKind::Preview =>
            {
                CommandAvailability::Enabled
            }
            CommandRoute::Undo | CommandRoute::Redo
                if target.focus_kind == CommandFocusKind::PreviewLocation =>
            {
                target
                    .preview
                    .and_then(|id| self.active_project().services.previews.get(id))
                    .map_or_else(
                        || disabled("The focused Preview is no longer available"),
                        |preview| match descriptor.route {
                            CommandRoute::Undo if !preview.can_undo_address() => {
                                disabled("Nothing to undo")
                            }
                            CommandRoute::Redo if !preview.can_redo_address() => {
                                disabled("Nothing to redo")
                            }
                            _ => CommandAvailability::Enabled,
                        },
                    )
            }
            CommandRoute::Cut if target.focus_kind == CommandFocusKind::PreviewLocation => target
                .preview
                .and_then(|id| self.active_project().services.previews.get(id))
                .filter(|preview| preview.address_cursor.selection().is_some())
                .map_or_else(
                    || disabled("The Preview address field has no selection"),
                    |_| CommandAvailability::Enabled,
                ),
            CommandRoute::Undo
            | CommandRoute::Redo
            | CommandRoute::Cut
            | CommandRoute::Find
            | CommandRoute::FindAndReplace => {
                let Some(scope) = target.editor else {
                    return disabled("Focus an editor first");
                };
                let Some((view, _)) = self.active_project().editor_view_at(scope) else {
                    return disabled("The focused editor is no longer available");
                };
                match descriptor.route {
                    CommandRoute::Undo if !view.surface.can_undo() => disabled("Nothing to undo"),
                    CommandRoute::Redo if !view.surface.can_redo() => disabled("Nothing to redo"),
                    CommandRoute::Cut if !view.surface.has_selection() => {
                        disabled("The focused editor has no selection")
                    }
                    _ => CommandAvailability::Enabled,
                }
            }
            CommandRoute::Copy => match target.focus_kind {
                CommandFocusKind::Editor => target
                    .editor
                    .and_then(|scope| self.active_project().editor_view_at(scope))
                    .filter(|(view, _)| view.surface.has_selection())
                    .map_or_else(
                        || disabled("The focused editor has no selection"),
                        |_| CommandAvailability::Enabled,
                    ),
                CommandFocusKind::Terminal => target
                    .pane
                    .and_then(|pane| {
                        let tab_id = target.tab_id?;
                        let workspace = self.active_project().general_at(pane)?;
                        workspace
                            .workspace_tab(tab_id)?
                            .content
                            .terminal()?
                            .has_selection()
                            .then_some(())
                    })
                    .map_or_else(
                        || disabled("The focused terminal has no local selection"),
                        |_| CommandAvailability::Enabled,
                    ),
                CommandFocusKind::Agent => target
                    .agent
                    .and_then(|scope| {
                        self.pty_runtime(PtyTabScope::Agent(scope))?
                            .has_selection()
                            .then_some(())
                    })
                    .map_or_else(
                        || disabled("The focused Agent has no local selection"),
                        |_| CommandAvailability::Enabled,
                    ),
                CommandFocusKind::Preview => CommandAvailability::Enabled,
                CommandFocusKind::PreviewLocation => target
                    .preview
                    .and_then(|id| self.active_project().services.previews.get(id))
                    .filter(|preview| preview.address_cursor.selection().is_some())
                    .map_or_else(
                        || disabled("The Preview address field has no selection"),
                        |_| CommandAvailability::Enabled,
                    ),
                _ => disabled("Focus an editor, terminal, or Agent first"),
            },
            CommandRoute::Paste | CommandRoute::SelectAll
                if !matches!(
                    target.focus_kind,
                    CommandFocusKind::Editor
                        | CommandFocusKind::Terminal
                        | CommandFocusKind::Agent
                        | CommandFocusKind::Preview
                        | CommandFocusKind::PreviewLocation
                ) =>
            {
                disabled("Focus an editor, terminal, or Agent first")
            }
            CommandRoute::PreviewBack => target
                .preview
                .and_then(|id| self.active_project().services.previews.get(id))
                .filter(|preview| preview.can_go_back)
                .map_or_else(
                    || disabled("The focused Preview has no backward history"),
                    |_| CommandAvailability::Enabled,
                ),
            CommandRoute::PreviewForward => target
                .preview
                .and_then(|id| self.active_project().services.previews.get(id))
                .filter(|preview| preview.can_go_forward)
                .map_or_else(
                    || disabled("The focused Preview has no forward history"),
                    |_| CommandAvailability::Enabled,
                ),
            CommandRoute::PreviewFocusLocation
            | CommandRoute::PreviewReload
            | CommandRoute::PreviewCopyLocation => target
                .preview
                .and_then(|id| self.active_project().services.previews.get(id))
                .map_or_else(
                    || disabled("The focused Preview is no longer available"),
                    |_| CommandAvailability::Enabled,
                ),
            CommandRoute::PreviewOpenExternal => target
                .preview
                .and_then(|id| self.active_project().services.previews.get(id))
                .map_or_else(
                    || disabled("The focused Preview is no longer available"),
                    |preview| {
                        if preview.location.external_target().is_some() {
                            CommandAvailability::Enabled
                        } else {
                            disabled("Navigate to a web page or local file first")
                        }
                    },
                ),
            CommandRoute::PreviewOpenSelectedFile => {
                let Some(path) = target.selected_path.as_ref() else {
                    return disabled("Select a browser-renderable file first");
                };
                let root = match self.preview_read_root_for_path(path) {
                    Ok(root) => root,
                    Err(error) => return disabled(&error),
                };
                match crate::preview::resolve_local_preview(path, &root) {
                    Ok(_) => CommandAvailability::Enabled,
                    Err(error) => disabled(&error.to_string()),
                }
            }
            CommandRoute::ToggleInspectorUtility
                if !self.inspector_utility_is_available_at_size(self.window.last_reported_size) =>
            {
                disabled("Inspector utility is unavailable below its auto-hide width")
            }
            CommandRoute::NextTab | CommandRoute::PreviousTab if target.tab_id.is_none() => {
                disabled("No tab is open in the focused pane")
            }
            CommandRoute::ClosePane
                if self
                    .active_project()
                    .workbench
                    .general_pane_ids_in_layout()
                    .len()
                    <= 1 =>
            {
                disabled("The project has only one pane")
            }
            CommandRoute::CloseActiveTab
                if !matches!(
                    target.focus_kind,
                    CommandFocusKind::Terminal
                        | CommandFocusKind::Agent
                        | CommandFocusKind::Editor
                        | CommandFocusKind::Preview
                        | CommandFocusKind::PaneTab
                ) =>
            {
                disabled("Focus a terminal, Agent, or editor tab first")
            }
            CommandRoute::CloseActiveTab
                if target.focus_kind == CommandFocusKind::Editor && target.editor.is_none() =>
            {
                disabled("The focused editor is no longer available")
            }
            CommandRoute::CloseProject | CommandRoute::RetargetProject
                if self.active_project().terminal_workspace =>
            {
                disabled("Terminal is a permanent workspace")
            }
            CommandRoute::MoveTerminalToProject => {
                if target
                    .pane
                    .and_then(|scope| self.active_project().general_at(scope))
                    .and_then(|pane| pane.active_workspace_tab())
                    .is_some_and(|entry| {
                        Some(entry.id) == target.tab_id && entry.content.terminal().is_some()
                    })
                {
                    CommandAvailability::Enabled
                } else {
                    disabled("Select a terminal tab first")
                }
            }
            CommandRoute::NewProjectFromTerminalCwd => {
                let project = target.project_id.and_then(|id| {
                    self.workbench
                        .projects
                        .iter()
                        .find(|project| project.id == id)
                });
                if project
                    .and_then(Project::active_working_directory)
                    .is_some()
                {
                    CommandAvailability::Enabled
                } else {
                    disabled("No terminal working directory is available for that project")
                }
            }
            CommandRoute::NewFile | CommandRoute::NewFolder
                if target.inspector_mode != Some(InspectorMode::Files) =>
            {
                disabled("Open the Files Inspector first")
            }
            CommandRoute::SaveFile => {
                let Some(scope) = target.editor else {
                    return disabled("No editor is focused");
                };
                match self.active_project().editor_view_at(scope) {
                    Some((_, document)) if document.is_modified() => CommandAvailability::Enabled,
                    Some(_) => disabled("The active file has no unsaved changes"),
                    None => disabled("The editor is no longer available"),
                }
            }
            CommandRoute::SelectLanguageMode => {
                let Some(scope) = target.editor else {
                    return disabled("No editor is focused");
                };
                if self.active_project().editor_view_at(scope).is_some() {
                    CommandAvailability::Enabled
                } else {
                    disabled("The editor is no longer available")
                }
            }
            CommandRoute::MarkdownEditor | CommandRoute::MarkdownPreview => {
                let Some(scope) = target.editor else {
                    return disabled("No editor is focused");
                };
                match self.active_project().editor_view_at(scope) {
                    Some((_, document)) if document.supports_markdown_preview() => {
                        CommandAvailability::Enabled
                    }
                    Some(_) => disabled("The active file is not Markdown"),
                    None => disabled("The editor is no longer available"),
                }
            }
            CommandRoute::NewAgent(provider) => {
                let id = AgentProviderId::new(provider);
                match self.workbench.agent_providers.get(&id) {
                    Some(adapter) if adapter.descriptor().available() => {
                        CommandAvailability::Enabled
                    }
                    Some(adapter) => disabled(
                        adapter
                            .descriptor()
                            .unavailable_reason
                            .as_deref()
                            .unwrap_or("The Agent CLI is unavailable"),
                    ),
                    None => disabled("The Agent provider is unavailable"),
                }
            }
            CommandRoute::OpenSelectedPath
            | CommandRoute::RenameSelectedPath
            | CommandRoute::DeleteSelectedPath
                if target.selected_path_owner != Some(CommandOwner::Files) =>
            {
                disabled("Select a path in the Files Inspector first")
            }
            CommandRoute::GitOpenSelectedFile
                if target.selected_path_owner != Some(CommandOwner::Git) =>
            {
                disabled("Select a changed file in the Git Inspector first")
            }
            CommandRoute::GitOpenSelectedFile => {
                let Some(path) = target.selected_path.as_ref() else {
                    return disabled("Select a changed file first");
                };
                if self
                    .active_project()
                    .git_repository()
                    .catalog
                    .record(path)
                    .is_some()
                {
                    CommandAvailability::Enabled
                } else {
                    disabled("The selected file is no longer in the Git catalog")
                }
            }
            CommandRoute::GitInitializeRepository => {
                let project = self.active_project();
                if project.git_repository().initialization_scope.is_some() {
                    disabled("Repository initialization is already in progress")
                } else {
                    match project.git_repository_discovery() {
                        crate::git::GitRepositoryDiscovery::NotRepository => {
                            CommandAvailability::Enabled
                        }
                        crate::git::GitRepositoryDiscovery::Found { .. } => {
                            disabled("This folder is already inside a Git repository")
                        }
                        crate::git::GitRepositoryDiscovery::Unavailable { error } => {
                            disabled(error)
                        }
                    }
                }
            }
            CommandRoute::GitCancel => {
                if self
                    .active_project()
                    .git_repository()
                    .network_operation_active()
                {
                    CommandAvailability::Enabled
                } else {
                    disabled("No Git network operation is running")
                }
            }
            CommandRoute::GitFetch => {
                let Some(snapshot) = self.active_project().git_repository().snapshot.as_ref()
                else {
                    return disabled("Git status has not loaded yet");
                };
                if snapshot
                    .remote_catalog
                    .iter()
                    .any(|remote| remote.fetch_available)
                {
                    CommandAvailability::Enabled
                } else {
                    disabled("No configured remote has a usable fetch URL")
                }
            }
            CommandRoute::GitPull => {
                let Some(snapshot) = self.active_project().git_repository().snapshot.as_ref()
                else {
                    return disabled("Git status has not loaded yet");
                };
                use crate::git::GitTrackingRelationship as Relationship;
                if snapshot.merge_in_progress {
                    disabled("Finish or abort the active merge before pulling")
                } else if snapshot.tracking.upstream.is_none() {
                    disabled("Configure an upstream before pulling")
                } else {
                    match snapshot.tracking.relationship {
                        Relationship::Behind { .. } => CommandAvailability::Enabled,
                        Relationship::Diverged { .. } => {
                            disabled("Branches diverged; reconcile them explicitly")
                        }
                        Relationship::Ahead { .. } => {
                            disabled("The local branch is ahead; there is nothing to pull")
                        }
                        Relationship::UpstreamMissing => {
                            disabled("The configured upstream no longer exists")
                        }
                        Relationship::InSync => disabled("Already up to date"),
                        _ => disabled("The branch cannot be pulled in its current state"),
                    }
                }
            }
            CommandRoute::GitPush => {
                let Some(snapshot) = self.active_project().git_repository().snapshot.as_ref()
                else {
                    return disabled("Git status has not loaded yet");
                };
                use crate::git::GitTrackingRelationship as Relationship;
                let can_choose_upstream = snapshot.tracking.local.is_some()
                    && snapshot
                        .remote_catalog
                        .iter()
                        .any(|remote| remote.push_available);
                if snapshot.merge_in_progress {
                    disabled("Finish or abort the active merge before pushing")
                } else if matches!(
                    snapshot.tracking.relationship,
                    Relationship::Diverged { .. }
                ) {
                    disabled("Branches diverged; reconcile them explicitly")
                } else if snapshot.tracking.upstream.is_none()
                    || snapshot.tracking.relationship == Relationship::UpstreamMissing
                {
                    if can_choose_upstream {
                        CommandAvailability::Enabled
                    } else {
                        disabled("No usable push remote is available")
                    }
                } else if snapshot.tracking.push_enabled() {
                    CommandAvailability::Enabled
                } else if snapshot.tracking.relationship == Relationship::InSync {
                    disabled("No commits to push")
                } else {
                    disabled("The branch cannot be pushed in its current state")
                }
            }
            CommandRoute::GitStageSelectedFile
            | CommandRoute::GitUnstageSelectedFile
            | CommandRoute::GitDiscardSelectedFile
            | CommandRoute::GitDeleteSelectedUntracked
            | CommandRoute::GitResolveOurs
            | CommandRoute::GitResolveTheirs
            | CommandRoute::GitMarkResolved => {
                if target.selected_path_owner != Some(CommandOwner::Git) {
                    return disabled("Select a changed file in the Git Inspector first");
                }
                let repository = self.active_project().git_repository();
                if !repository.mutation_actions_enabled() {
                    return disabled("Git state is changing; try again in a moment");
                }
                let Some(path) = target.selected_path.as_ref() else {
                    return disabled("Select a changed file first");
                };
                let Some(record) = repository.catalog.record(path) else {
                    return disabled("The selected file is no longer in the Git catalog");
                };
                let actions = record.action_availability();
                let enabled = match descriptor.route {
                    CommandRoute::GitStageSelectedFile => actions.stage,
                    CommandRoute::GitUnstageSelectedFile => actions.unstage,
                    CommandRoute::GitDiscardSelectedFile => actions.discard,
                    CommandRoute::GitDeleteSelectedUntracked => actions.delete,
                    CommandRoute::GitResolveOurs
                    | CommandRoute::GitResolveTheirs
                    | CommandRoute::GitMarkResolved => record.conflicted,
                    _ => false,
                };
                if enabled {
                    CommandAvailability::Enabled
                } else {
                    disabled("That action is not available for the selected file")
                }
            }
            CommandRoute::GitStageAll
            | CommandRoute::GitUnstageAll
            | CommandRoute::GitDiscardAll
            | CommandRoute::GitDeleteAllUntracked
            | CommandRoute::GitCommit => {
                let repository = self.active_project().git_repository();
                if !repository.mutation_actions_enabled() {
                    return disabled("Git state is changing; try again in a moment");
                }
                let catalog = &repository.catalog;
                let enabled = match descriptor.route {
                    CommandRoute::GitStageAll => {
                        !catalog.modified_indices().is_empty()
                            || !catalog.untracked_indices().is_empty()
                    }
                    CommandRoute::GitUnstageAll | CommandRoute::GitCommit => {
                        !catalog.staged_indices().is_empty()
                    }
                    CommandRoute::GitDiscardAll => {
                        !catalog.modified_indices().is_empty()
                            || !catalog.staged_indices().is_empty()
                    }
                    CommandRoute::GitDeleteAllUntracked => !catalog.untracked_indices().is_empty(),
                    _ => false,
                };
                if enabled {
                    CommandAvailability::Enabled
                } else {
                    disabled("There are no matching changes")
                }
            }
            CommandRoute::GitContinueMerge => {
                match self.active_project().git_repository().merge_state.as_ref() {
                    Some(merge) if merge.conflicts.is_empty() => CommandAvailability::Enabled,
                    Some(_) => disabled("Resolve every conflict before continuing the merge"),
                    None => disabled("No merge is in progress"),
                }
            }
            CommandRoute::GitAbortMerge => {
                if self.active_project().git_repository().merge_state.is_some() {
                    CommandAvailability::Enabled
                } else {
                    disabled("No merge is in progress")
                }
            }
            route
                if matches!(
                    route,
                    CommandRoute::GitOpenSelectedFile
                        | CommandRoute::GitStageSelectedFile
                        | CommandRoute::GitUnstageSelectedFile
                        | CommandRoute::GitDiscardSelectedFile
                        | CommandRoute::GitDeleteSelectedUntracked
                        | CommandRoute::GitStageAll
                        | CommandRoute::GitUnstageAll
                        | CommandRoute::GitDiscardAll
                        | CommandRoute::GitDeleteAllUntracked
                        | CommandRoute::GitCommit
                        | CommandRoute::GitFetch
                        | CommandRoute::GitPull
                        | CommandRoute::GitPush
                        | CommandRoute::GitCancel
                        | CommandRoute::GitChooseBranch
                        | CommandRoute::GitCreateBranch
                        | CommandRoute::GitRenameCurrentBranch
                        | CommandRoute::GitCreateWorktree
                        | CommandRoute::GitDeleteMergedBranch
                        | CommandRoute::GitDeleteWorktree
                        | CommandRoute::GitMergeBranch
                        | CommandRoute::GitConfigureUpstream
                        | CommandRoute::GitContinueMerge
                        | CommandRoute::GitAbortMerge
                        | CommandRoute::GitResolveOurs
                        | CommandRoute::GitResolveTheirs
                        | CommandRoute::GitMarkResolved
                ) && self.active_project().git_root().is_none() =>
            {
                match self.active_project().git_repository_discovery() {
                    crate::git::GitRepositoryDiscovery::NotRepository => {
                        disabled("Initialize a repository to enable this command")
                    }
                    crate::git::GitRepositoryDiscovery::Unavailable { error } => disabled(error),
                    crate::git::GitRepositoryDiscovery::Found { .. } => {
                        disabled("Git repository state is unavailable")
                    }
                }
            }
            _ => CommandAvailability::Enabled,
        }
    }

    pub(in crate::app) fn native_menu_projection(&self) -> NativeMenuProjection {
        let target = self.current_command_target();
        let conflicts = self
            .workbench
            .command_registry
            .shortcut_conflicts(&self.config);
        let mut menus = NativeMenu::ALL
            .into_iter()
            .map(|menu| NativeMenuGroupProjection {
                menu,
                label: menu.label().to_owned(),
                items: Vec::new(),
            })
            .collect::<Vec<_>>();
        for descriptor in self.workbench.command_registry.descriptors() {
            let NativeMenuVisibility::Placed(placement) = descriptor.native_menu else {
                continue;
            };
            let availability = self.command_availability(descriptor, &target);
            // AppKit owns native menu key equivalents before Iced receives the
            // original key event. While the Iced-owned Preview location field
            // is focused, leave its standard text-editing chords to the
            // text_input so they cannot be redirected to a WKWebView.
            let shortcut = if (self.workbench.terminal_find.is_some()
                || target.focus_kind == CommandFocusKind::PreviewLocation)
                && matches!(
                    descriptor.route,
                    CommandRoute::Cut
                        | CommandRoute::Copy
                        | CommandRoute::Paste
                        | CommandRoute::SelectAll
                ) {
                None
            } else {
                descriptor.effective_shortcut(&self.config)
            };
            let shortcut_conflict = shortcut
                .as_ref()
                .is_some_and(|shortcut| conflicts.contains_key(shortcut));
            let checked = match descriptor.native_check {
                NativeCheckProjection::None => None,
                NativeCheckProjection::ProjectRail => {
                    Some(self.shell.state.project_rail_intent.is_pinned())
                }
                NativeCheckProjection::Inspector => Some(
                    self.active_project().inspector_placement().intent == InspectorIntent::Open,
                ),
                NativeCheckProjection::InspectorUtility => {
                    Some(self.inspector_utility_is_persistently_visible())
                }
                NativeCheckProjection::InspectorMode(mode) => {
                    Some(self.routed_inspector().mode == mode)
                }
                NativeCheckProjection::Markdown(presentation) => target
                    .editor
                    .and_then(|scope| self.active_project().editor_view_at(scope))
                    .map(|(view, _)| view.markdown_presentation == presentation),
            };
            let menu = menus
                .iter_mut()
                .find(|group| group.menu == placement.menu)
                .expect("every native menu placement has a projected group");
            let label = placement
                .label
                .unwrap_or(descriptor.label)
                .strip_prefix("Git: ")
                .filter(|_| placement.menu == NativeMenu::SourceControl)
                .unwrap_or_else(|| placement.label.unwrap_or(descriptor.label));
            menu.items.push(NativeMenuItemProjection {
                command_id: descriptor.id.0.to_owned(),
                label: label.to_owned(),
                submenu: placement.submenu.map(str::to_owned),
                section: placement.section,
                order: placement.order,
                enabled: availability.is_enabled() && !shortcut_conflict,
                disabled_reason: if shortcut_conflict {
                    Some("Shortcut conflicts with another command".to_owned())
                } else {
                    availability.reason().map(str::to_owned)
                },
                checked,
                shortcut,
                shortcut_conflict,
            });
        }
        for menu in &mut menus {
            menu.items.sort_by(|left, right| {
                (
                    left.submenu.as_deref(),
                    left.section,
                    left.order,
                    &left.label,
                )
                    .cmp(&(
                        right.submenu.as_deref(),
                        right.section,
                        right.order,
                        &right.label,
                    ))
            });
        }
        let system_items = [
            (
                NativeMenu::Application,
                concat!("About ", env!("ULTRA_PRODUCT_NAME")),
                None,
            ),
            (NativeMenu::Application, "Services", None),
            (
                NativeMenu::Application,
                concat!("Hide ", env!("ULTRA_PRODUCT_NAME")),
                Some("⌘H"),
            ),
            (NativeMenu::Application, "Hide Others", Some("⌥⌘H")),
            (NativeMenu::Application, "Show All", None),
            (NativeMenu::Window, "Minimize", Some("⌘M")),
            (NativeMenu::Window, "Zoom", None),
            (NativeMenu::Window, "Enter Full Screen", Some("⌃⌘F")),
            (NativeMenu::Window, "Bring All to Front", None),
        ]
        .into_iter()
        .map(
            |(menu, label, key_equivalent)| NativeSystemMenuItemProjection {
                menu,
                label: label.to_owned(),
                key_equivalent: key_equivalent.map(str::to_owned),
            },
        )
        .collect();
        NativeMenuProjection {
            menus,
            system_items,
        }
    }

    pub(in crate::app) fn filtered_palette_commands(&self) -> Vec<ResolvedCommand> {
        let target = self.current_command_target();
        self.workbench
            .command_registry
            .matching_descriptors(&self.shell.state.command_palette_query)
            .into_iter()
            .map(|(descriptor, _score)| ResolvedCommand {
                availability: self.command_availability(&descriptor, &target),
                request: CommandRequest {
                    id: descriptor.id,
                    target: target.clone(),
                },
                descriptor,
            })
            .collect()
    }

    pub(in crate::app) fn selected_palette_command(&self) -> Option<ResolvedCommand> {
        let commands = self.filtered_palette_commands();
        if commands.is_empty() {
            return None;
        }
        let start = self
            .shell
            .state
            .command_palette_selected
            .min(commands.len() - 1);
        (0..commands.len())
            .map(|offset| (start + offset) % commands.len())
            .find_map(|index| {
                commands[index]
                    .availability
                    .is_enabled()
                    .then(|| commands[index].clone())
            })
    }

    pub(in crate::app) fn select_first_enabled_palette_command(&mut self) {
        self.shell.state.command_palette_selected = self
            .filtered_palette_commands()
            .iter()
            .position(|command| command.availability.is_enabled())
            .unwrap_or(0);
    }

    pub(in crate::app) fn move_command_palette_selection(
        &mut self,
        direction: isize,
    ) -> Task<Message> {
        let commands = self.filtered_palette_commands();
        if commands.is_empty() {
            self.shell.state.command_palette_selected = 0;
            return Task::none();
        }
        let availability = commands
            .iter()
            .map(|command| command.availability.clone())
            .collect::<Vec<_>>();
        if let Some(index) = next_enabled_index(
            &availability,
            self.shell.state.command_palette_selected,
            direction,
        ) {
            self.shell.state.command_palette_selected = index;
        }
        self.scroll_command_palette_selection()
    }

    pub(in crate::app) fn scroll_command_palette_selection(&self) -> Task<Message> {
        let commands = self.filtered_palette_commands();
        let categories = commands
            .iter()
            .map(|command| command.descriptor.category)
            .collect::<Vec<_>>();
        let grouped = self.shell.state.command_palette_query.trim().is_empty();
        iced::widget::operation::scroll_to(
            "command-palette-results",
            iced::widget::operation::AbsoluteOffset {
                x: 0.0,
                y: command_palette_selection_offset(
                    &categories,
                    self.shell.state.command_palette_selected,
                    grouped,
                ),
            },
        )
    }

    pub(in crate::app) fn move_quick_open_selection(&mut self, direction: isize) -> Task<Message> {
        let result_count = self.routed_inspector().files.quick_open_results.len();
        self.routed_inspector_mut()
            .files
            .move_quick_open_selection(result_count, direction);
        self.scroll_quick_open_selection()
    }

    pub(in crate::app) fn move_quick_open_selection_to_boundary(
        &mut self,
        end: bool,
    ) -> Task<Message> {
        let result_count = self.routed_inspector().files.quick_open_results.len();
        self.routed_inspector_mut()
            .files
            .move_quick_open_selection_to_boundary(result_count, end);
        self.scroll_quick_open_selection()
    }

    fn scroll_quick_open_selection(&self) -> Task<Message> {
        iced::widget::operation::scroll_to(
            "quick-open-results",
            iced::widget::operation::AbsoluteOffset {
                x: 0.0,
                y: self.routed_inspector().files.quick_open_selected as f32
                    * (crate::ui::metrics::resolved().dense_row + Metrics::SPACE_1),
            },
        )
    }

    pub(in crate::app) fn move_project_picker_selection(
        &mut self,
        direction: isize,
    ) -> Task<Message> {
        let len = self.shell.state.project_picker.filtered().len();
        if len == 0 {
            self.shell.state.project_picker.selected = 0;
            return Task::none();
        }
        let current = self.shell.state.project_picker.selected.min(len - 1);
        self.shell.state.project_picker.selected = if direction < 0 {
            (current + len - 1) % len
        } else {
            (current + 1) % len
        };
        self.scroll_project_picker_selection()
    }

    pub(in crate::app) fn scroll_project_picker_selection(&self) -> Task<Message> {
        iced::widget::operation::scroll_to(
            "project-picker-results",
            iced::widget::operation::AbsoluteOffset {
                x: 0.0,
                y: self.shell.state.project_picker.selected as f32
                    * (crate::ui::metrics::resolved().dense_row + Metrics::SPACE_1),
            },
        )
    }

    pub(in crate::app) fn perform_command_request(
        &mut self,
        request: CommandRequest,
    ) -> Task<Message> {
        let Some(descriptor) = self
            .workbench
            .command_registry
            .descriptor(request.id)
            .cloned()
        else {
            self.notify("Unknown command", NotificationKind::Error);
            return Task::none();
        };
        let mut fresh = self.current_command_target();
        let project = self.active_project();
        let needs_project = descriptor.scope != CommandScopeRequirement::Application;
        let closing_preview = descriptor.route == CommandRoute::CloseActiveTab
            && request.target.focus_kind == CommandFocusKind::Preview;
        let needs_pane = (descriptor.scope == CommandScopeRequirement::Pane && !closing_preview)
            || (descriptor.route == CommandRoute::CloseActiveTab
                && !matches!(
                    request.target.focus_kind,
                    CommandFocusKind::Editor | CommandFocusKind::Preview
                ));
        let needs_tab = matches!(
            descriptor.route,
            CommandRoute::NextTab | CommandRoute::PreviousTab | CommandRoute::MoveTerminalToProject
        ) || (descriptor.route == CommandRoute::CloseActiveTab
            && !matches!(
                request.target.focus_kind,
                CommandFocusKind::Editor | CommandFocusKind::Preview
            ));
        let needs_inspector = matches!(
            descriptor.scope,
            CommandScopeRequirement::Inspector
                | CommandScopeRequirement::Git
                | CommandScopeRequirement::SelectedFile
                | CommandScopeRequirement::SelectedAgentSession
        );
        let needs_inspector_mode = matches!(
            descriptor.route,
            CommandRoute::NewFile | CommandRoute::NewFolder
        );
        let needs_editor = descriptor.scope == CommandScopeRequirement::Editor
            || (descriptor.route == CommandRoute::CloseActiveTab
                && request.target.focus_kind == CommandFocusKind::Editor);
        let needs_agent = descriptor.scope == CommandScopeRequirement::Agent;
        let needs_preview = descriptor.scope == CommandScopeRequirement::Preview;
        let needs_agent_session = descriptor.scope == CommandScopeRequirement::SelectedAgentSession;
        let needs_path = descriptor.scope == CommandScopeRequirement::SelectedFile;
        let needs_git = descriptor.owner == CommandOwner::Git;
        let pane_live = !needs_pane
            || request.target.pane.is_some_and(|pane| {
                pane.project_id == project.id && project.general_at(pane).is_some()
            });
        let tab_live = !needs_tab
            || request.target.tab_id.is_some_and(|tab_id| {
                request
                    .target
                    .pane
                    .or(fresh.pane)
                    .and_then(|pane| project.general_at(pane))
                    .and_then(|workspace| workspace.workspace_tab(tab_id))
                    .is_some()
            });
        let inspector_live = !needs_inspector
            || request
                .target
                .inspector
                .is_some_and(|scope| project.inspector_at(scope).is_some());
        let inspector_mode_live =
            !needs_inspector_mode || request.target.inspector_mode == fresh.inspector_mode;
        let editor_live = !needs_editor
            || request
                .target
                .editor
                .is_some_and(|scope| project.editor_view_at(scope).is_some());
        let focus_kind_live = command_focus_context_is_live(
            descriptor.route,
            request.target.focus_kind,
            fresh.focus_kind,
            editor_live,
        );
        let agent_live = !needs_agent
            || request
                .target
                .agent
                .is_some_and(|scope| self.agent_tab(scope).is_some());
        let preview_live = !needs_preview
            || request.target.preview.is_some_and(|id| {
                project.services.previews.get(id).is_some() && fresh.preview == Some(id)
            });
        let agent_session_live = !needs_agent_session
            || request
                .target
                .agent_session
                .as_ref()
                .is_some_and(|target| match target {
                    AgentSessionTarget::Open(scope) => self.agent_tab(*scope).is_some(),
                    AgentSessionTarget::Catalog(key) => {
                        project.services.agent_sessions.session(key).is_some()
                    }
                });
        let path_live = !needs_path
            || request.target.selected_path.as_ref().is_some_and(|path| {
                path.exists() || project.git_repository().catalog.record(path).is_some()
            });
        let project_live = !needs_project
            || request.target.project_id.is_some_and(|project_id| {
                let exists = self
                    .workbench
                    .projects
                    .iter()
                    .any(|candidate| candidate.id == project_id);
                let may_target_background = descriptor.owner == CommandOwner::Project;
                exists && (may_target_background || project_id == project.id)
            });
        let git_scope_live = !needs_git
            || request
                .target
                .git_scope
                .is_some_and(|scope| fresh.git_scope == Some(scope));
        if !(project_live
            && pane_live
            && tab_live
            && inspector_live
            && inspector_mode_live
            && editor_live
            && agent_live
            && preview_live
            && agent_session_live
            && path_live
            && git_scope_live
            && focus_kind_live)
        {
            self.notify(
                "Command context changed; reopen the palette and try again",
                NotificationKind::Error,
            );
            return Task::none();
        }
        // Project-owned commands may intentionally target a background row in
        // the Project Rail. Validation above proves that exact project remains
        // live; preserve it instead of silently redirecting to the active one.
        preserve_requested_project_target(&mut fresh, &request.target);
        if request.target.pane.is_some() {
            fresh.pane = request.target.pane;
        }
        if request.target.tab_id.is_some() {
            fresh.tab_id = request.target.tab_id;
        }
        if request.target.inspector.is_some() {
            fresh.inspector = request.target.inspector;
            fresh.inspector_mode = request.target.inspector_mode;
        }
        if request.target.editor.is_some() {
            fresh.editor = request.target.editor;
        }
        if request.target.agent.is_some() {
            fresh.agent = request.target.agent;
        }
        if request.target.preview.is_some() {
            fresh.preview = request.target.preview;
        }
        if request.target.selected_path.is_some() {
            fresh.selected_path = request.target.selected_path;
            fresh.selected_path_owner = request.target.selected_path_owner;
        }
        if request.target.agent_session.is_some() {
            fresh.agent_session = request.target.agent_session;
        }
        if request.target.git_scope.is_some() {
            fresh.git_scope = request.target.git_scope;
        }
        fresh.focus_kind = request.target.focus_kind;
        if let CommandAvailability::Disabled(reason) =
            self.command_availability(&descriptor, &fresh)
        {
            self.notify(reason, NotificationKind::Info);
            return Task::none();
        }
        if !matches!(descriptor.route, CommandRoute::ToggleCommandPalette) {
            self.close_command_palette();
        }
        self.dispatch_command(descriptor.route, fresh)
    }

    pub(in crate::app) fn preview_address_selected_text(
        &self,
        id: PreviewViewId,
    ) -> Option<String> {
        let preview = self.active_project().services.previews.get(id)?;
        let (start, end) = preview.address_cursor.selection()?;
        (start != end).then(|| {
            iced::widget::text_input::Value::new(&preview.address)
                .select(start, end)
                .to_string()
        })
    }

    pub(in crate::app) fn replace_preview_address_selection(
        &mut self,
        id: PreviewViewId,
        replacement: &str,
    ) -> Option<usize> {
        let preview = self.active_project_mut().services.previews.get_mut(id)?;
        let mut value = iced::widget::text_input::Value::new(&preview.address);
        let (start, end) = preview.address_cursor.selection().unwrap_or_else(|| {
            let caret = preview.address_cursor.caret().min(value.len());
            (caret, caret)
        });
        value.remove_many(start.min(value.len()), end.min(value.len()));
        let replacement = iced::widget::text_input::Value::new(replacement);
        let replacement_len = replacement.len();
        value.insert_many(start.min(value.len()), replacement);
        let caret = start.min(value.len()).saturating_add(replacement_len);
        preview.edit_address(value.to_string());
        preview.address_cursor = crate::preview::PreviewAddressCursor::Caret(caret);
        Some(caret)
    }

    fn dispatch_command(&mut self, route: CommandRoute, target: CommandTarget) -> Task<Message> {
        use crate::git::{
            GitConflictMutation, GitConflictSide, GitFileMutation, GitIndexMutation, GitMutation,
            GitRemoteMutation, GitRepositoryDialogKind, GitRepositoryMutation,
        };
        match route {
            CommandRoute::Internal => Task::none(),
            CommandRoute::CommandOutput(action) => self.command_output(action),
            CommandRoute::Find
                if matches!(
                    target.focus_kind,
                    CommandFocusKind::Terminal | CommandFocusKind::Agent
                ) =>
            {
                self.open_terminal_find()
            }
            CommandRoute::CheckForUpdates => {
                crate::updates::check();
                Task::none()
            }
            CommandRoute::Quit => self.window.preview_window_id.map_or_else(Task::none, |id| {
                self.update(Message::WindowCloseRequested(id))
            }),
            CommandRoute::StartTour => {
                self.start_tour();
                Task::none()
            }
            CommandRoute::OpenHelp => {
                #[cfg(target_os = "macos")]
                if let Err(error) = std::process::Command::new("open")
                    .arg(env!("CARGO_PKG_REPOSITORY"))
                    .spawn()
                {
                    self.notify(
                        format!("Could not open Help: {error}"),
                        NotificationKind::Error,
                    );
                }
                Task::none()
            }
            CommandRoute::Undo
            | CommandRoute::Redo
            | CommandRoute::Cut
            | CommandRoute::Find
            | CommandRoute::FindAndReplace => {
                if target.focus_kind == CommandFocusKind::PreviewLocation {
                    let id = target.preview.expect("validated Preview location");
                    if matches!(route, CommandRoute::Undo | CommandRoute::Redo) {
                        let caret = self
                            .active_project_mut()
                            .services
                            .previews
                            .get_mut(id)
                            .and_then(|preview| match route {
                                CommandRoute::Undo => preview.undo_address(),
                                CommandRoute::Redo => preview.redo_address(),
                                _ => None,
                            });
                        return caret.map_or_else(Task::none, |caret| {
                            iced::widget::operation::move_cursor_to(
                                format!("preview-location-{}", id.0),
                                caret,
                            )
                        });
                    }
                    if route == CommandRoute::Cut
                        && let Some(contents) = self.preview_address_selected_text(id)
                        && let Some(caret) = self.replace_preview_address_selection(id, "")
                    {
                        return Task::batch([
                            iced::clipboard::write(contents),
                            iced::widget::operation::move_cursor_to(
                                format!("preview-location-{}", id.0),
                                caret,
                            ),
                        ]);
                    }
                    return Task::none();
                }
                if target.focus_kind == CommandFocusKind::Preview {
                    let action = match route {
                        CommandRoute::Undo => crate::preview::PreviewEditCommand::Undo,
                        CommandRoute::Redo => crate::preview::PreviewEditCommand::Redo,
                        CommandRoute::Cut => crate::preview::PreviewEditCommand::Cut,
                        _ => unreachable!(),
                    };
                    return self.apply_preview_native_command(
                        crate::preview::PreviewNativeCommand::Edit {
                            id: target.preview.expect("validated Preview"),
                            action,
                        },
                    );
                }
                let Some(scope) = target.editor else {
                    return Task::none();
                };
                let event = match route {
                    CommandRoute::Undo => iced_code_editor::Message::Undo,
                    CommandRoute::Redo => iced_code_editor::Message::Redo,
                    CommandRoute::Cut => iced_code_editor::Message::Cut,
                    CommandRoute::Find => iced_code_editor::Message::OpenSearch,
                    CommandRoute::FindAndReplace => iced_code_editor::Message::OpenSearchReplace,
                    _ => unreachable!(),
                };
                self.update(Message::EditorViewScoped(
                    scope,
                    Box::new(EditorViewMessage::Editor(event)),
                ))
            }
            CommandRoute::Copy => match target.focus_kind {
                CommandFocusKind::Editor => target.editor.map_or_else(Task::none, |scope| {
                    self.update(Message::EditorViewScoped(
                        scope,
                        Box::new(EditorViewMessage::Editor(iced_code_editor::Message::Copy)),
                    ))
                }),
                CommandFocusKind::Terminal => {
                    self.focused_terminal_tab_scope()
                        .map_or_else(Task::none, |scope| {
                            self.selected_text(scope)
                                .map_or_else(Task::none, iced::clipboard::write)
                        })
                }
                CommandFocusKind::Agent => {
                    self.focused_agent_tab_scope()
                        .map_or_else(Task::none, |scope| {
                            self.agent_selected_text(scope)
                                .map_or_else(Task::none, iced::clipboard::write)
                        })
                }
                CommandFocusKind::Preview => {
                    self.apply_preview_native_command(crate::preview::PreviewNativeCommand::Edit {
                        id: target.preview.expect("validated Preview"),
                        action: crate::preview::PreviewEditCommand::Copy,
                    })
                }
                CommandFocusKind::PreviewLocation => target.preview.map_or_else(Task::none, |id| {
                    self.preview_address_selected_text(id)
                        .map_or_else(Task::none, iced::clipboard::write)
                }),
                _ => Task::none(),
            },
            CommandRoute::Paste => match target.focus_kind {
                CommandFocusKind::Editor => target.editor.map_or_else(Task::none, |scope| {
                    self.update(Message::EditorViewScoped(
                        scope,
                        Box::new(EditorViewMessage::Editor(iced_code_editor::Message::Paste(
                            String::new(),
                        ))),
                    ))
                }),
                CommandFocusKind::Terminal => {
                    self.focused_terminal_tab_scope()
                        .map_or_else(Task::none, |scope| {
                            iced::clipboard::read()
                                .map(move |contents| Message::PasteLoaded(scope, contents))
                        })
                }
                CommandFocusKind::Agent => {
                    self.focused_agent_tab_scope()
                        .map_or_else(Task::none, |scope| {
                            iced::clipboard::read()
                                .map(move |contents| Message::AgentPasteLoaded(scope, contents))
                        })
                }
                CommandFocusKind::Preview => {
                    self.apply_preview_native_command(crate::preview::PreviewNativeCommand::Edit {
                        id: target.preview.expect("validated Preview"),
                        action: crate::preview::PreviewEditCommand::Paste,
                    })
                }
                CommandFocusKind::PreviewLocation => target.preview.map_or_else(Task::none, |id| {
                    iced::clipboard::read()
                        .map(move |contents| Message::PreviewAddressPasteLoaded(id, contents))
                }),
                _ => Task::none(),
            },
            CommandRoute::SelectAll => match target.focus_kind {
                CommandFocusKind::Editor => target.editor.map_or_else(Task::none, |scope| {
                    self.update(Message::EditorViewScoped(
                        scope,
                        Box::new(EditorViewMessage::Editor(
                            iced_code_editor::Message::SelectAll,
                        )),
                    ))
                }),
                CommandFocusKind::Terminal => {
                    if let Some(scope) = self.focused_terminal_tab_scope() {
                        self.select_all_terminal(scope);
                    }
                    Task::none()
                }
                CommandFocusKind::Agent => {
                    if let Some(scope) = self.focused_agent_tab_scope() {
                        self.select_all_agent(scope);
                    }
                    Task::none()
                }
                CommandFocusKind::Preview => {
                    self.apply_preview_native_command(crate::preview::PreviewNativeCommand::Edit {
                        id: target.preview.expect("validated Preview"),
                        action: crate::preview::PreviewEditCommand::SelectAll,
                    })
                }
                CommandFocusKind::PreviewLocation => {
                    let id = target.preview.expect("validated Preview location");
                    if let Some(preview) = self.active_project_mut().services.previews.get_mut(id) {
                        let len = iced::widget::text_input::Value::new(&preview.address).len();
                        preview.address_cursor =
                            crate::preview::PreviewAddressCursor::Selection { start: 0, end: len };
                    }
                    iced::widget::operation::select_all(format!("preview-location-{}", id.0))
                }
                _ => Task::none(),
            },
            CommandRoute::ToggleCommandPalette => self.update(Message::CommandPaletteToggled),
            CommandRoute::OpenPreferences => {
                if self.shell.state.foreground_view == Some(ForegroundView::Preferences) {
                    self.update(Message::PreferencesClosed)
                } else {
                    self.update(Message::PreferencesOpened)
                }
            }
            CommandRoute::OpenThemePreferences => {
                self.preferences.category = PreferencesCategory::Appearance;
                if self.shell.state.foreground_view == Some(ForegroundView::Preferences) {
                    self.update(Message::PreferencesCategorySelected(
                        PreferencesCategory::Appearance,
                    ))
                } else {
                    self.update(Message::PreferencesOpened)
                }
            }
            CommandRoute::ImportTheme => self.update(Message::ThemeImportRequested),
            CommandRoute::ExportTheme => self.update(Message::ThemeExportRequested),
            CommandRoute::ToggleProjectRail => self.update(Message::ProjectRailToggled),
            CommandRoute::OpenProject => self.update(Message::OpenProjectRequested),
            CommandRoute::ChooseProjectFolder => self.update(Message::ChooseProjectFolderRequested),
            CommandRoute::CloseProject => self.update(Message::ProjectMenuClose(
                target.project_id.expect("validated project"),
            )),
            CommandRoute::RetargetProject => self.update(Message::ProjectMenuRetarget(
                target.project_id.expect("validated project"),
            )),
            CommandRoute::MoveTerminalToProject => self.move_terminal_to_project(
                target.pane.expect("validated pane"),
                target.tab_id.expect("validated tab"),
            ),
            CommandRoute::NewProjectFromTerminalCwd => self.update(Message::ProjectMenuNewFromCwd(
                target.project_id.expect("validated project"),
            )),
            CommandRoute::ToggleInspector => self.update(Message::InspectorToggled),
            CommandRoute::ToggleInspectorUtility => self.update(Message::InspectorUtilityToggled),
            CommandRoute::ShowFiles => self.show_inspector_mode(InspectorMode::Files),
            CommandRoute::ShowGit => self.show_inspector_mode(InspectorMode::Git),
            CommandRoute::ShowAgentSessions => {
                self.show_inspector_mode(InspectorMode::AgentSessions)
            }
            CommandRoute::NewPreview => self.open_new_preview_in_pane(
                target.pane.expect("validated pane"),
                PreviewLocation::Blank,
            ),
            CommandRoute::OpenPreviewInInspector => {
                self.open_new_preview_in_inspector(PreviewLocation::Blank)
            }
            CommandRoute::PreviewFocusLocation => target.preview.map_or_else(Task::none, |id| {
                self.transfer_preview_location_focus(id);
                iced::widget::operation::focus(format!("preview-location-{}", id.0))
            }),
            CommandRoute::PreviewBack => {
                self.apply_preview_native_command(crate::preview::PreviewNativeCommand::Back(
                    target.preview.expect("validated Preview"),
                ))
            }
            CommandRoute::PreviewForward => {
                self.apply_preview_native_command(crate::preview::PreviewNativeCommand::Forward(
                    target.preview.expect("validated Preview"),
                ))
            }
            CommandRoute::PreviewReload => {
                let id = target.preview.expect("validated Preview");
                let command =
                    if self
                        .active_project()
                        .services
                        .previews
                        .get(id)
                        .is_some_and(|preview| {
                            matches!(
                                preview.load_state,
                                crate::preview::PreviewLoadState::Loading
                            )
                        })
                    {
                        crate::preview::PreviewNativeCommand::Stop(id)
                    } else {
                        crate::preview::PreviewNativeCommand::Reload(id)
                    };
                self.apply_preview_native_command(command)
            }
            CommandRoute::PreviewOpenExternal => {
                let id = target.preview.expect("validated Preview");
                let Some(target) = self
                    .active_project()
                    .services
                    .previews
                    .get(id)
                    .and_then(|preview| preview.location.external_target())
                else {
                    return Task::none();
                };
                Task::done(Message::PreviewNativeCommandApplied(
                    crate::preview_bridge::open_external_target(&target),
                ))
            }
            CommandRoute::PreviewCopyLocation => {
                let id = target.preview.expect("validated Preview");
                self.active_project()
                    .services
                    .previews
                    .get(id)
                    .and_then(|preview| preview.location.webview_url().ok())
                    .map_or_else(Task::none, iced::clipboard::write)
            }
            CommandRoute::PreviewClearWebsiteData => {
                self.workbench.pending_website_data_clear = true;
                self.capture_focus_target(FocusTarget::Dialog);
                Task::none()
            }
            CommandRoute::PreviewOpenSelectedFile => {
                let path = target.selected_path.expect("validated path");
                let root = self.preview_read_root_for_path(&path);
                match root.and_then(|root| {
                    crate::preview::resolve_local_preview(&path, &root)
                        .map_err(|error| error.to_string())
                }) {
                    Ok(location) => self.open_new_preview_in_inspector(location),
                    Err(error) => {
                        self.notify(error.to_string(), NotificationKind::Error);
                        Task::none()
                    }
                }
            }
            CommandRoute::NewTerminal => self.update(Message::PaneWorkspaceScoped(
                target.pane.expect("validated pane"),
                Box::new(PaneWorkspaceMessage::AddTab),
            )),
            CommandRoute::NewAgent(provider) => self.update(Message::AgentNewRequested(
                target.pane.expect("validated pane"),
                AgentProviderId::new(provider),
            )),
            CommandRoute::CloseActiveTab if target.focus_kind == CommandFocusKind::Editor => self
                .update(Message::EditorViewScoped(
                    target.editor.expect("validated editor"),
                    Box::new(EditorViewMessage::Close),
                )),
            CommandRoute::CloseActiveTab if target.focus_kind == CommandFocusKind::Preview => {
                let id = target.preview.expect("validated Preview");
                let general =
                    self.active_project()
                        .general_workspaces()
                        .find_map(|(scope, workspace)| {
                            workspace
                                .workspace_tab_id_for_preview(id)
                                .map(|tab_id| (scope, tab_id))
                        });
                if let Some((scope, tab_id)) = general {
                    self.update(Message::PaneWorkspaceScoped(
                        scope,
                        Box::new(PaneWorkspaceMessage::CloseWorkspaceTab(tab_id)),
                    ))
                } else {
                    self.close_inspector_preview(self.active_project().inspector_scope(), id)
                }
            }
            CommandRoute::CloseActiveTab => self.update(Message::PaneWorkspaceScoped(
                target.pane.expect("validated pane"),
                Box::new(PaneWorkspaceMessage::CloseWorkspaceTab(
                    target.tab_id.expect("validated tab"),
                )),
            )),
            CommandRoute::NextTab | CommandRoute::PreviousTab => {
                let Some(pane) = target.pane else {
                    return Task::none();
                };
                let Some(workspace) = self.active_project().general_at(pane) else {
                    return Task::none();
                };
                let len = workspace.tabs.len();
                let Some(active) = workspace
                    .tabs
                    .iter()
                    .position(|tab| Some(tab.id) == target.tab_id)
                else {
                    return Task::none();
                };
                if len == 0 {
                    return Task::none();
                }
                let index = if matches!(route, CommandRoute::PreviousTab) {
                    (active + len - 1) % len
                } else {
                    (active + 1) % len
                };
                self.update(Message::PaneWorkspaceScoped(
                    pane,
                    Box::new(PaneWorkspaceMessage::SelectWorkspaceTab(
                        workspace.tabs[index].id,
                    )),
                ))
            }
            CommandRoute::SplitRight => self.update(Message::PaneCommandRequested(
                target.pane.expect("validated pane"),
                PaneCommandRoute::SplitRight,
            )),
            CommandRoute::SplitDown => self.update(Message::PaneCommandRequested(
                target.pane.expect("validated pane"),
                PaneCommandRoute::SplitDown,
            )),
            CommandRoute::ClosePane => self.update(Message::PaneCommandRequested(
                target.pane.expect("validated pane"),
                PaneCommandRoute::ClosePane,
            )),
            CommandRoute::SaveFile => self.update(Message::FileSaved),
            CommandRoute::QuickOpen => {
                if target.focus_kind == CommandFocusKind::Pane {
                    let Some(pane) = target.pane else {
                        return Task::none();
                    };
                    if self.active_project().general_at(pane).is_none() {
                        self.notify(
                            "Quick Open target is no longer available",
                            NotificationKind::Error,
                        );
                        return Task::none();
                    }
                    self.transfer_pane_focus(pane.into());
                }
                self.update(Message::QuickOpenToggled)
            }
            CommandRoute::OpenSelectedPath => {
                let path = target.selected_path.expect("validated path");
                if path.is_dir() {
                    self.update(Message::DirectoryToggled(path))
                } else {
                    self.update(Message::FileOpened(path))
                }
            }
            CommandRoute::NewFile => self.update(Message::FileOperationRequested(
                PendingFileOperation::CreateFile,
            )),
            CommandRoute::NewFolder => self.update(Message::FileOperationRequested(
                PendingFileOperation::CreateDirectory,
            )),
            CommandRoute::RenameSelectedPath => self.update(Message::FileOperationRequested(
                PendingFileOperation::Rename(target.selected_path.expect("validated path")),
            )),
            CommandRoute::DeleteSelectedPath => self.update(Message::FileOperationRequested(
                PendingFileOperation::Delete(target.selected_path.expect("validated path")),
            )),
            CommandRoute::SelectLanguageMode => self.update(Message::EditorViewScoped(
                target.editor.expect("validated editor"),
                Box::new(EditorViewMessage::ToggleLanguageSelector),
            )),
            CommandRoute::MarkdownEditor | CommandRoute::MarkdownPreview => {
                let presentation = if matches!(route, CommandRoute::MarkdownPreview) {
                    MarkdownPresentation::Preview
                } else {
                    MarkdownPresentation::Raw
                };
                self.update(Message::EditorViewScoped(
                    target.editor.expect("validated editor"),
                    Box::new(EditorViewMessage::SelectMarkdownPresentation(presentation)),
                ))
            }
            CommandRoute::RefreshAgentSessions => self.update(Message::InspectorWorkspaceScoped(
                target.inspector.expect("validated Inspector"),
                Box::new(InspectorWorkspaceMessage::AgentSessions(
                    AgentSessionsMessage::Refresh,
                )),
            )),
            CommandRoute::FocusSelectedAgentSession => {
                let inspector = target.inspector.expect("validated Inspector");
                match target.agent_session.expect("validated Agent session") {
                    AgentSessionTarget::Open(scope) => {
                        self.update(Message::InspectorWorkspaceScoped(
                            inspector,
                            Box::new(InspectorWorkspaceMessage::AgentSessions(
                                AgentSessionsMessage::FocusOpen(scope),
                            )),
                        ))
                    }
                    AgentSessionTarget::Catalog(key) => {
                        self.update(Message::InspectorWorkspaceScoped(
                            inspector,
                            Box::new(InspectorWorkspaceMessage::AgentSessions(
                                AgentSessionsMessage::Activate(key),
                            )),
                        ))
                    }
                }
            }
            CommandRoute::CloseActiveAgentTab => {
                let agent = target.agent.expect("validated Agent tab");
                self.update(Message::PaneWorkspaceScoped(
                    agent.workspace,
                    Box::new(PaneWorkspaceMessage::CloseWorkspaceTab(
                        agent.workspace_tab_id,
                    )),
                ))
            }
            CommandRoute::GitInitializeRepository => {
                self.update(Message::GitRepositoryInitializationRequested(
                    target.inspector.expect("validated Inspector"),
                ))
            }
            CommandRoute::GitRefresh => self.update(Message::GitRefreshRequested),
            CommandRoute::GitOpenSelectedFile => self.update(Message::GitFileOpenRequested(
                target.selected_path.expect("validated path"),
            )),
            CommandRoute::GitStageSelectedFile => {
                self.update(Message::GitMutationRequested(GitMutation::File(
                    GitFileMutation::Stage(target.selected_path.expect("validated path")),
                )))
            }
            CommandRoute::GitUnstageSelectedFile => {
                self.update(Message::GitMutationRequested(GitMutation::File(
                    GitFileMutation::Unstage(target.selected_path.expect("validated path")),
                )))
            }
            CommandRoute::GitDiscardSelectedFile => self.update(Message::GitConfirmationRequested(
                GitConfirmation::DiscardFile(target.selected_path.expect("validated path")),
            )),
            CommandRoute::GitDeleteSelectedUntracked => self.update(
                Message::GitConfirmationRequested(GitConfirmation::DeleteUntrackedFile(
                    target.selected_path.expect("validated path"),
                )),
            ),
            CommandRoute::GitStageAll => self.update(Message::GitMutationRequested(
                GitMutation::Index(GitIndexMutation::StageAll),
            )),
            CommandRoute::GitUnstageAll => self.update(Message::GitConfirmationRequested(
                GitConfirmation::UnstageAll,
            )),
            CommandRoute::GitDiscardAll => self.update(Message::GitConfirmationRequested(
                GitConfirmation::DiscardAll,
            )),
            CommandRoute::GitDeleteAllUntracked => {
                let catalog = &self.active_project().git_repository().catalog;
                let paths = catalog
                    .untracked_indices()
                    .iter()
                    .filter_map(|index| catalog.records.get(*index))
                    .map(|record| record.path.clone())
                    .collect();
                self.update(Message::GitConfirmationRequested(
                    GitConfirmation::DeleteAllUntracked(paths),
                ))
            }
            CommandRoute::GitCommit => self.update(Message::GitCommitModalOpened),
            CommandRoute::GitFetch => {
                let remotes = self
                    .active_project()
                    .git_repository()
                    .snapshot
                    .as_ref()
                    .map(|snapshot| {
                        snapshot
                            .remote_catalog
                            .iter()
                            .filter(|remote| remote.fetch_available)
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if remotes.len() == 1 {
                    self.update(Message::GitMutationRequested(GitMutation::Repository(
                        GitRepositoryMutation::Remote(GitRemoteMutation::Fetch(
                            crate::git::GitFetchRequest {
                                remote: remotes[0].clone(),
                            },
                        )),
                    )))
                } else {
                    self.update(Message::GitRemoteSelectorToggled(
                        crate::git::GitRemoteSelectorPurpose::Fetch,
                    ))
                }
            }
            CommandRoute::GitPull => self.dispatch_git_pull(),
            CommandRoute::GitPush => self.dispatch_git_push(),
            CommandRoute::GitCancel => self.update(Message::GitNetworkCancelRequested),
            CommandRoute::GitChooseBranch => self.update(Message::GitBranchSwitcherToggled),
            CommandRoute::GitCreateBranch => self.update(Message::GitBranchCreateDialogOpened),
            CommandRoute::GitRenameCurrentBranch => self.update(
                Message::GitRepositoryDialogOpened(GitRepositoryDialogKind::RenameCurrentBranch),
            ),
            CommandRoute::GitCreateWorktree => self.update(Message::GitRepositoryDialogOpened(
                GitRepositoryDialogKind::CreateWorktree,
            )),
            CommandRoute::GitDeleteMergedBranch => self.update(Message::GitRepositoryDialogOpened(
                GitRepositoryDialogKind::DeleteMergedBranch,
            )),
            CommandRoute::GitDeleteWorktree => self.update(Message::GitRepositoryDialogOpened(
                GitRepositoryDialogKind::RemoveWorktree,
            )),
            CommandRoute::GitMergeBranch => self.update(Message::GitRepositoryDialogOpened(
                GitRepositoryDialogKind::MergeBranch,
            )),
            CommandRoute::GitConfigureUpstream => self.update(Message::GitRemoteSelectorToggled(
                crate::git::GitRemoteSelectorPurpose::ConfigureUpstream,
            )),
            CommandRoute::GitContinueMerge => {
                self.update(Message::GitMutationRequested(GitMutation::Repository(
                    GitRepositoryMutation::Branch(crate::git::GitBranchMutation::ContinueMerge),
                )))
            }
            CommandRoute::GitAbortMerge => self.update(Message::GitConfirmationRequested(
                GitConfirmation::AbortMerge,
            )),
            CommandRoute::GitResolveOurs | CommandRoute::GitResolveTheirs => {
                let side = if matches!(route, CommandRoute::GitResolveOurs) {
                    GitConflictSide::Target
                } else {
                    GitConflictSide::Incoming
                };
                self.update(Message::GitMutationRequested(GitMutation::Conflict(
                    GitConflictMutation::Keep {
                        path: target.selected_path.expect("validated path"),
                        side,
                    },
                )))
            }
            CommandRoute::GitMarkResolved => self.update(Message::GitMutationRequested(
                GitMutation::Conflict(GitConflictMutation::MarkResolved {
                    path: target.selected_path.expect("validated path"),
                }),
            )),
        }
    }

    fn show_inspector_mode(&mut self, mode: InspectorMode) -> Task<Message> {
        let scope = self.routed_inspector_scope();
        let project = self.active_project_mut();
        project.set_inspector_intent(InspectorIntent::Open);
        project
            .inspector_at_mut(scope)
            .expect("routed Inspector scope must remain live")
            .mode = mode;
        self.close_preferences();
        self.refresh_shell_layout();
        self.resize_visible_general_workspaces();
        self.focus_inspector_content(scope);
        self.mark_persistence();
        if mode == InspectorMode::Git {
            self.refresh_git(self.active_project().id)
        } else {
            Task::none()
        }
    }

    fn open_new_preview_in_pane(
        &mut self,
        scope: PaneWorkspaceScope,
        location: PreviewLocation,
    ) -> Task<Message> {
        if let Some(workspace) = self.active_project_mut().general_at_mut(scope) {
            workspace.presentation.tab_navigator_open = false;
        }
        if let PreviewLocation::Local { path, .. } = &location
            && let Some(id) = self.active_project().services.previews.find_local(path)
            && self.focus_existing_preview(id)
        {
            return Task::none();
        }
        let focus_location = matches!(location, PreviewLocation::Blank);
        let view = crate::preview::PreviewViewState::new(location);
        let id = view.id;
        let project = self.active_project_mut();
        project.services.previews.insert(view);
        let Some(workspace) = project.general_at_mut(scope) else {
            project.services.previews.remove(id);
            self.notify(
                "The Preview target pane is no longer available",
                NotificationKind::Error,
            );
            return Task::none();
        };
        workspace.open_preview(id);
        project.workbench.active_pane = scope.pane_id;
        if focus_location {
            self.transfer_preview_location_focus(id);
        } else {
            self.transfer_preview_focus(scope, id);
        }
        self.mark_persistence();
        let reveal = self.reveal_pane_workspace_tab(scope);
        if focus_location {
            Task::batch([
                reveal,
                iced::widget::operation::focus(format!("preview-location-{}", id.0)),
            ])
        } else {
            reveal
        }
    }

    fn open_new_preview_in_inspector(&mut self, location: PreviewLocation) -> Task<Message> {
        self.set_inspector_tab_navigator_open(false);
        if let PreviewLocation::Local { path, .. } = &location
            && let Some(id) = self.active_project().services.previews.find_local(path)
            && self.focus_existing_preview(id)
        {
            return Task::none();
        }
        let focus_location = matches!(location, PreviewLocation::Blank);
        let view = crate::preview::PreviewViewState::new(location);
        let id = view.id;
        let scope = self.active_project().inspector_scope();
        let project = self.active_project_mut();
        project.services.previews.insert(view);
        let Some(inspector) = project.inspector_at_mut(scope) else {
            project.services.previews.remove(id);
            self.notify(
                "The Preview Inspector is no longer available",
                NotificationKind::Error,
            );
            return Task::none();
        };
        inspector.previews.open(id);
        inspector.mode = InspectorMode::Preview;
        project.set_inspector_intent(InspectorIntent::Open);
        if focus_location {
            self.transfer_preview_location_focus(id);
        } else {
            self.transfer_inspector_focus(FocusTarget::Preview, scope);
        }
        self.refresh_shell_layout();
        self.mark_persistence();
        let reveal = self.reveal_inspector_preview_tab(id);
        if focus_location {
            Task::batch([
                reveal,
                iced::widget::operation::focus(format!("preview-location-{}", id.0)),
            ])
        } else {
            reveal
        }
    }

    fn focus_existing_preview(&mut self, id: PreviewViewId) -> bool {
        let project_id = self.active_project().id;
        let general = self
            .active_project()
            .general_workspaces()
            .find_map(|(scope, workspace)| {
                workspace
                    .workspace_tab_id_for_preview(id)
                    .map(|tab_id| (scope, tab_id))
            });
        if let Some((scope, tab_id)) = general {
            if let Some(workspace) = self.active_project_mut().general_at_mut(scope) {
                workspace.active_tab_id = Some(tab_id);
            }
            self.active_project_mut().workbench.active_pane = scope.pane_id;
            self.transfer_preview_focus(scope, id);
            return true;
        }
        let inspector_scope = self.active_project().inspector_scope();
        let in_inspector = self
            .active_project()
            .inspector_at(inspector_scope)
            .is_some_and(|inspector| inspector.previews.views.contains(&id));
        if in_inspector {
            let project = self.active_project_mut();
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("validated Inspector must remain live");
            inspector.previews.select(id);
            inspector.mode = InspectorMode::Preview;
            project.set_inspector_intent(InspectorIntent::Open);
            self.transfer_inspector_focus(FocusTarget::Preview, inspector_scope);
            return true;
        }
        debug_assert_eq!(project_id, self.active_project().id);
        false
    }

    pub(in crate::app) fn close_inspector_preview(
        &mut self,
        scope: InspectorWorkspaceScope,
        id: PreviewViewId,
    ) -> Task<Message> {
        let removed = self
            .active_project_mut()
            .inspector_at_mut(scope)
            .is_some_and(|inspector| inspector.previews.remove(id));
        if !removed {
            return Task::none();
        }
        let next = self
            .active_project()
            .inspector_at(scope)
            .and_then(|inspector| inspector.previews.active);
        if let Some(next) = next {
            if let Some(inspector) = self.active_project_mut().inspector_at_mut(scope) {
                inspector.mode = InspectorMode::Preview;
            }
            self.transfer_inspector_focus(FocusTarget::Preview, scope);
            debug_assert!(self.active_project().services.previews.get(next).is_some());
        } else {
            if let Some(inspector) = self.active_project_mut().inspector_at_mut(scope) {
                inspector.mode = InspectorMode::Files;
            }
            self.transfer_inspector_focus(FocusTarget::Inspector, scope);
        }
        if !self.preview_is_open(id) {
            self.active_project_mut().services.previews.remove(id);
            self.workbench.preview_snapshots.remove(&id);
        }
        self.mark_persistence();
        Task::none()
    }

    fn preview_is_open(&self, id: PreviewViewId) -> bool {
        self.active_project()
            .general_workspaces()
            .any(|(_, workspace)| workspace.workspace_tab_id_for_preview(id).is_some())
            || self
                .active_project()
                .inspector_at(self.active_project().inspector_scope())
                .is_some_and(|inspector| inspector.previews.views.contains(&id))
    }

    pub(in crate::app) fn apply_preview_native_command(
        &self,
        command: crate::preview::PreviewNativeCommand,
    ) -> Task<Message> {
        let Some(window_id) = self.window.preview_window_id else {
            return Task::none();
        };
        iced::window::run(window_id, move |window| {
            crate::preview_bridge::apply_preview_command(window, command)
        })
        .map(Message::PreviewNativeCommandApplied)
    }

    pub(in crate::app) fn submit_preview_address(&mut self, id: PreviewViewId) -> Task<Message> {
        let Some(preview) = self.active_project().services.previews.get(id) else {
            return Task::none();
        };
        let address = preview.address.trim().to_owned();
        let current_root = match &preview.location {
            PreviewLocation::Local { read_root, .. } => Some(read_root.clone()),
            PreviewLocation::Blank | PreviewLocation::Remote { .. } => None,
        };
        let resolution = if address.starts_with('/') {
            let path = Path::new(&address);
            current_root
                .map(Ok)
                .unwrap_or_else(|| self.preview_read_root_for_path(path))
                .and_then(|root| {
                    crate::preview::resolve_local_preview(path, &root)
                        .map_err(|error| error.to_string())
                })
                .map(crate::preview::PreviewNavigation::InApp)
        } else {
            let candidate = if address.contains("://")
                || address.starts_with("mailto:")
                || address.starts_with("tel:")
            {
                address
            } else if address == "localhost"
                || address.starts_with("localhost:")
                || address == "127.0.0.1"
                || address.starts_with("127.0.0.1:")
                || address.starts_with("[::1]")
            {
                format!("http://{address}")
            } else {
                format!("https://{address}")
            };
            crate::preview::resolve_remote_navigation(&candidate).map_err(|error| error.to_string())
        };
        match resolution {
            Ok(crate::preview::PreviewNavigation::InApp(location)) => {
                let creates_native_surface = self
                    .active_project()
                    .services
                    .previews
                    .get(id)
                    .is_some_and(|preview| !preview.location.uses_native_surface());
                let preview = self
                    .active_project_mut()
                    .services
                    .previews
                    .get_mut(id)
                    .expect("validated Preview must remain live");
                let generation = preview.begin_navigation(location.clone());
                let Ok(url) = location.webview_url() else {
                    return Task::none();
                };
                self.mark_persistence();
                if creates_native_surface {
                    return Task::none();
                }
                self.apply_preview_native_command(crate::preview::PreviewNativeCommand::Navigate {
                    id,
                    generation,
                    url,
                })
            }
            Ok(crate::preview::PreviewNavigation::External(url)) => Task::perform(
                async move {
                    std::process::Command::new("/usr/bin/open")
                        .arg(url.as_str())
                        .spawn()
                        .map(|_| ())
                        .map_err(|error| format!("Could not open external location: {error}"))
                },
                Message::PreviewNativeCommandApplied,
            ),
            Err(error) => {
                if let Some(preview) = self.active_project_mut().services.previews.get_mut(id) {
                    preview.load_state =
                        crate::preview::PreviewLoadState::Failed(error.to_string());
                }
                Task::none()
            }
        }
    }

    fn preview_read_root_for_path(&self, path: &Path) -> Result<PathBuf, String> {
        let canonical_path = path
            .canonicalize()
            .map_err(|error| format!("Could not resolve local Preview path: {error}"))?;
        let project_root = self
            .active_project()
            .root()
            .canonicalize()
            .map_err(|error| format!("Could not resolve project root: {error}"))?;
        if canonical_path.starts_with(&project_root) {
            return Ok(project_root);
        }
        if let InspectorScopeSource::Custom(root) = self.active_project().inspector_scope_source() {
            let root = root
                .canonicalize()
                .map_err(|error| format!("Could not resolve custom Inspector root: {error}"))?;
            if canonical_path.starts_with(&root) {
                return Ok(root);
            }
        }
        Err(
            "Local Previews are limited to the project or an explicitly selected Inspector root"
                .to_owned(),
        )
    }

    pub(in crate::app) fn handle_preview_native_event(
        &mut self,
        event: crate::preview::PreviewNativeEvent,
    ) -> Task<Message> {
        use crate::preview::PreviewNativeEvent as Event;
        match event {
            Event::LoadStarted {
                id,
                generation,
                url,
            } => {
                let location = self.resolve_native_preview_location(id, &url);
                if let Some(location) = location
                    && let Some(preview) = self.active_project_mut().services.previews.get_mut(id)
                {
                    preview.begin_native_navigation(generation, location);
                }
                return Task::perform(
                    async move { tokio::time::sleep(Duration::from_secs(12)).await },
                    move |_| Message::PreviewLoadTimedOut(id, generation),
                );
            }
            Event::LoadFinished {
                id,
                generation,
                url,
                can_go_back,
                can_go_forward,
            } => {
                let location = self.resolve_native_preview_location(id, &url);
                if let Some(location) = location {
                    let title = self
                        .active_project()
                        .services
                        .previews
                        .get(id)
                        .map(|preview| preview.title.clone());
                    if self
                        .active_project_mut()
                        .services
                        .previews
                        .get_mut(id)
                        .is_some_and(|preview| {
                            preview.complete_navigation(
                                generation,
                                location,
                                title,
                                can_go_back,
                                can_go_forward,
                            )
                        })
                    {
                        self.mark_persistence();
                    }
                }
            }
            Event::TitleChanged {
                id,
                generation,
                title,
            } => {
                if let Some(preview) = self.active_project_mut().services.previews.get_mut(id)
                    && preview.generation == generation
                    && !title.trim().is_empty()
                {
                    preview.title = title;
                    self.mark_persistence();
                }
            }
            Event::RelatedPopupCreated {
                opener_id,
                opener_generation,
                id,
                generation: _,
                url,
            } => {
                let opener_is_live = self
                    .active_project()
                    .services
                    .previews
                    .get(opener_id)
                    .is_some_and(|preview| preview.generation == opener_generation);
                let Some(location) = opener_is_live
                    .then(|| self.resolve_native_preview_location(opener_id, &url))
                    .flatten()
                else {
                    return self.apply_preview_native_command(
                        crate::preview::PreviewNativeCommand::Remove(id),
                    );
                };
                let popup = crate::preview::PreviewViewState::restore(id, location, None);
                self.active_project_mut().services.previews.insert(popup);
                if !self.open_related_preview(opener_id, id) {
                    self.active_project_mut().services.previews.remove(id);
                    return self.apply_preview_native_command(
                        crate::preview::PreviewNativeCommand::Remove(id),
                    );
                }
                self.mark_persistence();
            }
            Event::DownloadFinished {
                id: _,
                url,
                succeeded,
            } => {
                let name = url::Url::parse(&url)
                    .ok()
                    .and_then(|url| {
                        url.path_segments()
                            .and_then(|mut segments| segments.next_back())
                            .filter(|name| !name.is_empty())
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| "file".to_owned());
                self.notify(
                    if succeeded {
                        format!("Downloaded {name}")
                    } else {
                        format!("Download failed: {name}")
                    },
                    if succeeded {
                        NotificationKind::Info
                    } else {
                        NotificationKind::Error
                    },
                );
            }
            Event::SnapshotReady {
                id,
                generation,
                size,
                epoch,
                png,
            } => {
                if self
                    .active_project()
                    .services
                    .previews
                    .get(id)
                    .is_some_and(|preview| preview.generation == generation)
                {
                    self.workbench.preview_snapshots.insert(
                        id,
                        (
                            generation,
                            size,
                            epoch,
                            iced::widget::image::Handle::from_bytes(png.as_ref().to_vec()),
                        ),
                    );
                    return Task::perform(
                        async move {
                            tokio::time::sleep(Duration::from_millis(16)).await;
                            Event::SnapshotFramePresented {
                                id,
                                generation,
                                size,
                                epoch,
                            }
                        },
                        Message::PreviewNativeEvent,
                    );
                }
            }
            Event::SnapshotSettleDue => {
                return self.apply_preview_native_command(
                    crate::preview::PreviewNativeCommand::RefreshSettledSnapshots,
                );
            }
            Event::SnapshotFramePresented {
                id,
                generation,
                size,
                epoch,
            } => {
                return self.apply_preview_native_command(
                    crate::preview::PreviewNativeCommand::CommitExactOcclusion {
                        id,
                        generation,
                        size,
                        epoch,
                    },
                );
            }
            Event::Failed {
                id,
                generation,
                message,
            } => {
                if let Some(preview) = self.active_project_mut().services.previews.get_mut(id) {
                    preview.fail_navigation(generation, message);
                }
            }
            Event::WebsiteDataCleared(result) => match result {
                Ok(()) => {
                    self.workbench.native_preview_projection.clear();
                    self.workbench.preview_snapshots.clear();
                    self.notify("Website data cleared", NotificationKind::Info);
                }
                Err(error) => self.notify(error, NotificationKind::Error),
            },
            Event::ExternalOpenCompleted(result) => {
                if let Err(error) = result {
                    self.notify(error, NotificationKind::Error);
                }
            }
        }
        Task::none()
    }

    fn resolve_native_preview_location(
        &self,
        id: PreviewViewId,
        url: &str,
    ) -> Option<PreviewLocation> {
        let preview = self.active_project().services.previews.get(id)?;
        crate::preview::resolve_native_event_location(&preview.location, url)
    }

    fn open_related_preview(&mut self, opener: PreviewViewId, popup: PreviewViewId) -> bool {
        let general = self
            .active_project()
            .general_workspaces()
            .find_map(|(scope, workspace)| {
                workspace
                    .workspace_tab_id_for_preview(opener)
                    .map(|_| scope)
            });
        if let Some(scope) = general {
            let project = self.active_project_mut();
            let Some(workspace) = project.general_at_mut(scope) else {
                return false;
            };
            workspace.open_preview(popup);
            project.workbench.active_pane = scope.pane_id;
            self.transfer_preview_focus(scope, popup);
            return true;
        }
        let inspector_scope = self.active_project().inspector_scope();
        let opener_is_inspector = self
            .active_project()
            .inspector_at(inspector_scope)
            .is_some_and(|inspector| inspector.previews.views.contains(&opener));
        if opener_is_inspector {
            let project = self.active_project_mut();
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("validated Inspector must remain live");
            inspector.previews.open(popup);
            inspector.mode = InspectorMode::Preview;
            self.transfer_inspector_focus(FocusTarget::Preview, inspector_scope);
            return true;
        }
        false
    }

    pub(in crate::app) fn preview_surface_projections(
        &self,
    ) -> Vec<crate::preview::PreviewSurfaceProjection> {
        self.preview_surface_projections_at_size(self.workbench.live_frame_size.get())
    }

    pub(in crate::app) fn preview_surface_projections_at_size(
        &self,
        live_size: Size,
    ) -> Vec<crate::preview::PreviewSurfaceProjection> {
        let frame = self.workbench_frame_plan(live_size);
        let project = self.active_project();
        let Some(grid) = self.workbench.grids.get(&project.id) else {
            return Vec::new();
        };
        let regions = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let mut locally_occluded = HashSet::<PreviewViewId>::new();
        for (_, workspace) in project.general_workspaces() {
            if workspace.presentation.tab_navigator_open
                && let Some(id) = workspace
                    .active_workspace_tab()
                    .and_then(|tab| tab.content.preview_view_id())
            {
                locally_occluded.insert(id);
            }
        }
        let inspector_scope = project.inspector_scope();
        if let Some(inspector) = project.inspector_at(inspector_scope)
            && inspector.mode == InspectorMode::Preview
            && (inspector.presentation.tab_navigator_open
                || inspector.presentation.scope_menu_open
                || inspector.agent_sessions.new_session_menu_open
                || inspector.agent_sessions.action_menu_target.is_some()
                || inspector.git.show_branch_switcher
                || inspector.git.show_remote_selector
                || inspector.git.show_repository_more)
            && let Some(id) = inspector.previews.active
        {
            locally_occluded.insert(id);
        }
        let global_iced_overlay_open = self.shell.tour.is_some()
            || self.shell.state.foreground_view.is_some()
            || self.shell.state.command_palette_open
            || self.shell.state.project_picker.open
            || self.routed_inspector().files.quick_open_visible
            || self.shell.state.open_overlay.is_some()
            || self.shell_overlay_view_at_size(live_size).is_some()
            || self
                .inspector_utility_overlay_view_at_size(live_size)
                .is_some()
            || self
                .workbench
                .pane_tab_drag
                .as_ref()
                .is_some_and(|drag| drag.dragging)
            || self.modal_overlay_view().is_some();
        let occlusion = crate::preview::PreviewSurfaceOcclusion {
            global: global_iced_overlay_open,
            local: locally_occluded,
        };
        let toolbar_height = Metrics::CONTROL + Metrics::SPACE_2;
        let mut owned_bounds = HashMap::new();
        let mut active = HashSet::<PreviewViewId>::new();
        for (scope, workspace) in project.general_workspaces() {
            let Some(region) = regions.pane(scope.pane_id) else {
                continue;
            };
            let body = region.frame.body;
            let content_bounds = Rectangle {
                y: body.y + toolbar_height,
                height: (body.height - toolbar_height).max(1.0),
                ..body
            };
            for id in workspace
                .tabs
                .iter()
                .filter_map(|tab| tab.content.preview_view_id())
            {
                owned_bounds.insert(id, (content_bounds, crate::ui::primitives::CornerMask::ALL));
            }
            if let Some(id) = workspace
                .active_workspace_tab()
                .and_then(|tab| tab.content.preview_view_id())
            {
                active.insert(id);
            }
        }
        if let Some(inspector) = project.inspector_at(inspector_scope)
            && let Some(region) = regions.pane(inspector_scope.pane_id)
        {
            let mut body = region.frame.body;
            let docked = frame.utility.layout.presentation
                == crate::ui::layout::InspectorUtilityPresentation::DockedInInspector;
            if docked {
                body.width = (body.width - frame.utility.layout.width).max(0.0);
            }
            body.y += toolbar_height;
            body.height = (body.height - toolbar_height).max(1.0);
            for id in inspector.previews.views.iter().copied() {
                owned_bounds.insert(id, (body, crate::ui::primitives::CornerMask::ALL));
            }
            if inspector.mode == InspectorMode::Preview
                && let Some(id) = inspector.previews.active
            {
                active.insert(id);
            }
        }
        let instantiated = self
            .workbench
            .native_preview_projection
            .iter()
            .map(|projection| projection.id)
            .collect::<HashSet<_>>();
        let mut ids = owned_bounds.keys().copied().collect::<HashSet<_>>();
        ids.extend(
            instantiated
                .into_iter()
                .filter(|id| project.services.previews.get(*id).is_some()),
        );
        let mut projections =
            ids.into_iter()
                .filter_map(|id| {
                    let preview = project.services.previews.get(id)?;
                    if !preview.location.uses_native_surface() {
                        return None;
                    }
                    let owning_pane = owned_bounds.get(&id).map(|(bounds, _)| {
                        crate::preview::PreviewSurfaceBounds {
                            x: bounds.x as f64,
                            y: bounds.y as f64,
                            width: bounds.width as f64,
                            height: bounds.height as f64,
                        }
                    });
                    let previous = self
                        .workbench
                        .native_preview_projection
                        .iter()
                        .find(|projection| projection.id == id)
                        .map(|projection| projection.bounds);
                    let bounds = crate::preview::resolve_preview_surface_bounds(
                        owning_pane,
                        previous,
                        Metrics::HAIRLINE as f64,
                    )?;
                    let read_root = match &preview.location {
                        PreviewLocation::Local { read_root, .. } => Some(read_root.clone()),
                        PreviewLocation::Blank | PreviewLocation::Remote { .. } => None,
                    };
                    let palette = palette::workbench();
                    let background = palette.surface_base;
                    let presentation = if !active.contains(&id)
                        || matches!(
                            preview.load_state,
                            crate::preview::PreviewLoadState::Failed(_)
                        ) {
                        crate::preview::PreviewSurfacePresentation::Inactive
                    } else if occlusion.allows(id) {
                        crate::preview::PreviewSurfacePresentation::Live
                    } else {
                        crate::preview::PreviewSurfacePresentation::Occluded
                    };
                    Some(crate::preview::PreviewSurfaceProjection {
                        id,
                        generation: preview.generation,
                        url: preview.location.webview_url().ok()?,
                        read_root,
                        bounds,
                        corners: owned_bounds
                            .get(&id)
                            .map_or(crate::ui::primitives::CornerMask::NONE, |(_, corners)| {
                                *corners
                            }),
                        background: palette::preview_surface(background),
                        presentation,
                    })
                })
                .collect::<Vec<_>>();
        projections.sort_by_key(|projection| projection.id);
        projections
    }

    pub(in crate::app) fn sync_preview_surfaces_if_changed(&mut self) -> Task<Message> {
        let Some(window_id) = self.window.preview_window_id else {
            return Task::none();
        };
        let projections = self.preview_surface_projections();
        if projections == self.workbench.native_preview_projection {
            return Task::none();
        }
        self.workbench.native_preview_projection = projections.clone();
        match crate::preview_bridge::try_sync_preview_surfaces(&projections) {
            Ok(true) => return Task::none(),
            Ok(false) => {}
            Err(error) => {
                return Task::done(Message::PreviewNativeCommandApplied(Err(error)));
            }
        }
        iced::window::run(window_id, move |window| {
            crate::preview_bridge::sync_preview_surfaces(window, &projections)
        })
        .map(Message::PreviewNativeCommandApplied)
    }

    fn dispatch_git_pull(&mut self) -> Task<Message> {
        let request = self
            .active_project()
            .git_repository()
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .tracking
                    .local
                    .clone()
                    .zip(snapshot.tracking.upstream.clone())
                    .map(|(local, upstream)| crate::git::GitPullRequest {
                        local,
                        upstream,
                        relationship: snapshot.tracking.relationship,
                    })
            });
        if let Some(request) = request {
            self.update(Message::GitMutationRequested(
                crate::git::GitMutation::Repository(crate::git::GitRepositoryMutation::Remote(
                    crate::git::GitRemoteMutation::PullFastForwardOnly(request),
                )),
            ))
        } else {
            self.notify(
                "Configure an upstream before pulling",
                NotificationKind::Info,
            );
            Task::none()
        }
    }

    fn dispatch_git_push(&mut self) -> Task<Message> {
        let request = self
            .active_project()
            .git_repository()
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .tracking
                    .local
                    .clone()
                    .zip(snapshot.tracking.upstream.clone())
                    .map(|(local, destination)| crate::git::GitPushRequest {
                        local,
                        destination,
                        set_upstream: false,
                    })
            });
        if let Some(request) = request {
            self.update(Message::GitMutationRequested(
                crate::git::GitMutation::Repository(crate::git::GitRepositoryMutation::Remote(
                    crate::git::GitRemoteMutation::Push(request),
                )),
            ))
        } else {
            self.update(Message::GitRemoteSelectorToggled(
                crate::git::GitRemoteSelectorPurpose::ConfigureUpstream,
            ))
        }
    }

    pub(in crate::app) fn persist_if_due(&mut self) {
        if self
            .workbench
            .persistence_due
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.persist_now();
        }
    }

    pub(in crate::app) fn persist_now(&mut self) {
        self.workbench.persistence_due = None;
        if self.launch_mode.is_fixture() && !self.launch_mode.allows_fixture_workspace_persistence()
        {
            return;
        }
        if let Some(workspace) = self.workspace_state()
            && let Err(error) = persistence::save_workspace(&self.paths, &workspace)
        {
            self.notify(error.to_string(), NotificationKind::Error);
        }
    }

    pub(in crate::app) fn begin_window_close(&mut self, id: window::Id) -> Task<Message> {
        if self.launch_mode.is_fixture() {
            if self.launch_mode.allows_fixture_workspace_persistence() {
                self.persist_now();
            }
            return Self::close_after_persistence(id);
        }
        self.window.closing_after_geometry_sample = Some(id);
        let task = self.begin_window_geometry_sample(GeometrySamplePurpose::Close, Instant::now());
        if self.window.state.active_window().is_none() {
            return self.finish_window_close_with_last_valid_state();
        }
        task
    }

    pub(in crate::app) fn begin_window_geometry_sample(
        &mut self,
        purpose: GeometrySamplePurpose,
        now: Instant,
    ) -> Task<Message> {
        let Some((id, generation)) = self.window.state.begin_sample(purpose, now) else {
            return Task::none();
        };
        Task::batch([
            window::size(id).map(move |size| Message::WindowGeometrySizeSampled(generation, size)),
            window::position(id)
                .map(move |position| Message::WindowGeometryPositionSampled(generation, position)),
            window::is_maximized(id).map(move |maximized| {
                Message::WindowGeometryMaximizedSampled(generation, maximized)
            }),
            window::mode(id).map(move |mode| Message::WindowGeometryModeSampled(generation, mode)),
        ])
    }

    pub(in crate::app) fn accept_window_geometry_part(
        &mut self,
        generation: u64,
        part: GeometrySamplePart,
    ) -> Task<Message> {
        let Some(sample) = self.window.state.accept(generation, part) else {
            return Task::none();
        };
        self.apply_window_geometry_sample(sample);
        if sample.purpose == GeometrySamplePurpose::Close {
            return self.finish_window_close_with_last_valid_state();
        }
        Task::none()
    }

    pub(in crate::app) fn apply_window_geometry_sample(&mut self, sample: CompletedGeometrySample) {
        if self.launch_mode.is_fixture() {
            return;
        }
        self.config.window = merge_window_geometry(self.config.window, sample);
        self.save_config_silently();
    }

    pub(in crate::app) fn finish_window_close_with_last_valid_state(&mut self) -> Task<Message> {
        let Some(id) = self.window.closing_after_geometry_sample.take() else {
            return Task::none();
        };
        self.persist_now();
        Self::close_after_persistence(id)
    }

    fn close_after_persistence(id: window::Id) -> Task<Message> {
        // Delay stopping sessions until the close decision and workspace
        // snapshot are final. Cancelling a prompt must leave every tab live.
        #[cfg(not(test))]
        ultra_terminal_core::shutdown::shutdown();
        crate::updates::finish_quit();
        window::close(id)
    }

    /// Keeps filesystem watching scoped to the active project. Background
    /// projects hold no watchers; when one becomes active its watchers are
    /// recreated and only its loaded folders, search catalog, and Git state
    /// are refreshed. Runs after every update, so every way of switching
    /// projects (and every root retarget) is covered.
    pub(in crate::app) fn sync_terminal_inspector(&mut self) -> Task<Message> {
        let project = self.active_project();
        if !project.terminal_workspace
            || (project.inspector_placement().intent == InspectorIntent::Closed
                && self.routed_inspector().utility_intent != InspectorUtilityIntent::Visible
                && !self.shell.state.motion.utility_drawer.is_rendered()
                && !self.routed_inspector().files.quick_open_visible)
        {
            return Task::none();
        }
        let Some((terminal, root)) = project.terminal_inspector_target() else {
            return Task::none();
        };
        self.prepare_inspector_context(
            project.inspector_scope(),
            InspectorScopeSource::FollowTerminal,
            root,
            terminal,
        )
    }

    pub(in crate::app) fn sync_project_watchers(&mut self) -> Task<Message> {
        let active_id = self.active_project().id;
        let mut resumed = None;
        for project in &mut self.workbench.projects {
            if project.id != active_id {
                project.suspend_watchers();
            } else if project.watchers_suspended() {
                let root_generation = project.inspector_context_generation();
                let root = project.inspector_browse_root().to_path_buf();
                let directories = project.resume_watchers();
                resumed = Some((project.id, root_generation, root, directories));
            }
        }
        let Some((project_id, root_generation, root, directories)) = resumed else {
            return Task::none();
        };
        let mut tasks =
            Self::directory_reload_tasks(project_id, root_generation, &root, directories);
        tasks.push(self.refresh_active_searches(project_id));
        tasks.push(self.refresh_git_if_idle(project_id));
        Task::batch(tasks)
    }

    pub(in crate::app) fn directory_reload_tasks(
        project_id: ProjectId,
        root_generation: RootGeneration,
        root: &Path,
        directories: Vec<PathBuf>,
    ) -> Vec<Task<Message>> {
        directories
            .into_iter()
            .map(|directory| {
                let root = root.to_path_buf();
                let loaded_path = directory.clone();
                Task::perform(
                    async move {
                        crate::files::read_directory(&root, &directory)
                            .map_err(|error| error.to_string())
                    },
                    move |result| {
                        Message::DirectoryLoaded(project_id, root_generation, loaded_path, result)
                    },
                )
            })
            .collect()
    }

    /// Called after the app itself changed files (create, rename, delete).
    /// Marks the search catalog stale; it reloads only if a search is showing.
    pub(in crate::app) fn reindex_project(&mut self, project_id: ProjectId) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        else {
            return Task::none();
        };
        project.file_index_mut().mark_catalog_stale();
        self.refresh_active_searches(project_id)
    }

    /// Re-runs Quick Open and the file filter for the active project when they
    /// are visible. Nothing happens for background projects or closed search.
    pub(in crate::app) fn refresh_active_searches(
        &mut self,
        project_id: ProjectId,
    ) -> Task<Message> {
        if project_id != self.active_project().id {
            return Task::none();
        }
        let mut tasks = Vec::new();
        if self.routed_inspector().files.quick_open_visible {
            tasks.push(self.refresh_quick_open_results());
        }
        if !self.routed_inspector().files.filter_query.trim().is_empty() {
            tasks.push(self.refresh_file_filter_results());
        }
        Task::batch(tasks)
    }

    /// Loads the active project's search catalog if search needs it. The load
    /// runs on the blocking pool, never on the UI thread or an async worker.
    pub(in crate::app) fn ensure_search_catalog(&mut self, project_id: ProjectId) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        else {
            return Task::none();
        };
        let root_generation = project.inspector_context_generation();
        let Some(request) = project.request_search_catalog() else {
            return Task::none();
        };
        let generation = request.generation;
        let standalone = project.terminal_workspace;
        Task::perform(
            blocking(move || {
                if standalone {
                    let home = persistence::home_directory();
                    let home = home.canonicalize().unwrap_or(home);
                    if home.starts_with(&request.root) {
                        return crate::files::read_directory(&request.root, &request.root)
                            .map(|entries| crate::files::SearchCatalog {
                                entries,
                                partial: true,
                            })
                            .map_err(|error| error.to_string());
                    }
                }
                crate::files::load_search_catalog(&request.root).map_err(|error| error.to_string())
            }),
            move |result| {
                Message::SearchCatalogLoaded(project_id, root_generation, generation, result)
            },
        )
    }

    pub(in crate::app) fn refresh_quick_open_results(&mut self) -> Task<Message> {
        let project_id = self.active_project().id;
        let catalog = self.ensure_search_catalog(project_id);
        let root_generation = self.active_project().inspector_context_generation();
        let entries = self.active_project().file_index().search_entries();
        let files = &mut self.routed_inspector_mut().files;
        files.quick_open_generation = files.quick_open_generation.saturating_add(1);
        let query_generation = files.quick_open_generation;
        let query = files.quick_open_query.clone();
        let matches = Task::perform(
            async move { crate::files::quick_open_matches(entries, &query) },
            move |results| {
                Message::QuickOpenResultsLoaded(
                    project_id,
                    root_generation,
                    query_generation,
                    results,
                )
            },
        );
        Task::batch([catalog, matches])
    }

    pub(in crate::app) fn refresh_file_filter_results(&mut self) -> Task<Message> {
        let project_id = self.active_project().id;
        let root_generation = self.active_project().inspector_context_generation();
        let entries = self.active_project().file_index().search_entries();
        let files = &mut self.routed_inspector_mut().files;
        files.filter_generation = files.filter_generation.saturating_add(1);
        let query_generation = files.filter_generation;
        let query = files.filter_query.clone();
        if query.trim().is_empty() {
            self.active_project_mut()
                .file_index_mut()
                .set_visible_query(String::new());
            return Task::none();
        }
        let task_query = query.clone();
        let catalog = self.ensure_search_catalog(project_id);
        let matches = Task::perform(
            async move { crate::files::filtered_path_matches(entries, &task_query) },
            move |results| {
                Message::FileFilterResultsLoaded(
                    project_id,
                    root_generation,
                    query_generation,
                    query,
                    results,
                )
            },
        );
        Task::batch([catalog, matches])
    }

    pub(in crate::app) fn load_restored_directories(&self, project_id: ProjectId) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == project_id)
        else {
            return Task::none();
        };
        let root_generation = project.inspector_context_generation();
        let root = project.inspector_browse_root().to_path_buf();
        let scope = project.inspector_scope();
        let directories = project
            .inspector_at(scope)
            .expect("singleton Inspector scope must remain live")
            .files
            .expanded_directories
            .iter()
            .filter(|path| path.starts_with(&root) && path.is_dir())
            .cloned()
            .collect::<Vec<_>>();
        Task::batch(directories.into_iter().map(|directory| {
            let root = root.clone();
            let loaded_path = directory.clone();
            Task::perform(
                async move {
                    crate::files::read_directory(&root, &directory)
                        .map_err(|error| error.to_string())
                },
                move |result| {
                    Message::DirectoryLoaded(project_id, root_generation, loaded_path, result)
                },
            )
        }))
    }

    pub(in crate::app) fn refresh_git(&mut self, project_id: ProjectId) -> Task<Message> {
        self.refresh_git_with_policy(project_id, false)
    }

    fn git_repository_initialization_scope(
        &self,
        project_id: ProjectId,
    ) -> Option<crate::git::GitRepositoryInitializationScope> {
        let project = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == project_id)?;
        Some(crate::git::GitRepositoryInitializationScope {
            project_id,
            inspector: project.inspector_scope(),
            context_generation: project.inspector_context_generation(),
            inspected_path: project.inspector_browse_root().to_path_buf(),
        })
    }

    pub(in crate::app) fn initialize_git_repository(
        &mut self,
        inspector: InspectorWorkspaceScope,
    ) -> Task<Message> {
        let project_id = inspector.project_id;
        let Some(scope) = self.git_repository_initialization_scope(project_id) else {
            return Task::none();
        };
        if scope.inspector != inspector {
            return Task::none();
        }
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        else {
            return Task::none();
        };
        if project
            .git_repository_mut()
            .begin_initialization(scope.clone())
            .is_err()
        {
            return Task::none();
        }
        let target = scope.inspected_path.clone();
        Task::perform(
            blocking(move || crate::git::initialize_git_repository(&target)),
            move |result| {
                Message::GitRepositoryInitializationCompleted(
                    crate::git::GitRepositoryInitializationResult { scope, result },
                )
            },
        )
    }

    pub(in crate::app) fn refresh_git_if_idle(&mut self, project_id: ProjectId) -> Task<Message> {
        self.refresh_git_with_policy(project_id, true)
    }

    fn refresh_git_with_policy(
        &mut self,
        project_id: ProjectId,
        only_if_idle: bool,
    ) -> Task<Message> {
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == project_id)
        else {
            return Task::none();
        };
        let Some(root) = self.workbench.projects[project_index]
            .git_root()
            .map(Path::to_path_buf)
        else {
            let Some(scope) = self.git_repository_initialization_scope(project_id) else {
                return Task::none();
            };
            let target = scope.inspected_path.clone();
            return Task::perform(
                blocking(move || crate::git::discover_git_repository(&target)),
                move |discovery| {
                    Message::GitRepositoryDiscoveryCompleted(
                        crate::git::GitRepositoryDiscoveryResult { scope, discovery },
                    )
                },
            );
        };
        let generation = self.workbench.projects[project_index].inspector_context_generation();
        let (refresh_generation, cancellation) = {
            let repository = self.workbench.projects[project_index].git_repository_mut();
            let generation = if only_if_idle {
                let Some(generation) = repository.begin_catalog_refresh_if_idle() else {
                    return Task::none();
                };
                generation
            } else {
                repository.begin_catalog_refresh()
            };
            (generation, repository.catalog_cancellation())
        };
        let fingerprint_root = root.clone();
        Task::batch([
            Task::run(
                crate::git::progressive_catalog_stream(root, refresh_generation, cancellation),
                move |event| Message::GitCatalogEvent(project_id, generation, event),
            ),
            Task::perform(
                blocking(move || crate::git::load_git_repository_fingerprint(&fingerprint_root)),
                move |result| {
                    Message::GitRepositoryFingerprintRecorded(project_id, generation, result)
                },
            ),
        ])
    }

    pub(in crate::app) fn probe_git_safety_fingerprint(
        &self,
        project_id: ProjectId,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == project_id)
        else {
            return Task::none();
        };
        let Some(root) = project.git_root().map(Path::to_path_buf) else {
            return Task::none();
        };
        let generation = project.inspector_context_generation();
        Task::perform(
            blocking(move || crate::git::load_git_repository_fingerprint(&root)),
            move |result| Message::GitSafetyFingerprintLoaded(project_id, generation, result),
        )
    }

    pub(in crate::app) fn load_git_file_diff(
        &self,
        project_id: ProjectId,
        generation: RootGeneration,
        job: crate::git::GitPatchJob,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == project_id && project.accepts_generation(generation))
        else {
            return Task::none();
        };
        let Some(root) = project.git_root().map(Path::to_path_buf) else {
            return Task::none();
        };
        let path = job.key.path.clone();
        let source = job.key.source;
        Task::perform(
            blocking(move || crate::git::load_file_diff(&root, &path, source)),
            move |result| Message::GitFileDiffLoaded(project_id, generation, job.clone(), result),
        )
    }

    pub(in crate::app) fn load_git_file_stats(
        &self,
        project_id: ProjectId,
        generation: RootGeneration,
        path: PathBuf,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == project_id && project.accepts_generation(generation))
        else {
            return Task::none();
        };
        let Some(root) = project.git_root().map(Path::to_path_buf) else {
            return Task::none();
        };
        let Some(review) = project.git_repository().catalog.record(&path).cloned() else {
            return Task::none();
        };
        let result_path = path.clone();
        Task::perform(
            blocking(move || crate::git::load_review_stats(&root, &review)),
            move |result| {
                Message::GitFileStatsLoaded(project_id, generation, result_path.clone(), result)
            },
        )
    }

    pub(in crate::app) fn schedule_git_enrichment(
        &mut self,
        project_id: ProjectId,
        generation: RootGeneration,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id && project.accepts_generation(generation))
        else {
            return Task::none();
        };
        let stat_jobs = project.git_repository_mut().take_stat_jobs();
        let patch_jobs = project.git_repository_mut().take_patch_jobs();
        Task::batch(
            stat_jobs
                .into_iter()
                .map(|path| self.load_git_file_stats(project_id, generation, path))
                .chain(
                    patch_jobs
                        .into_iter()
                        .map(|job| self.load_git_file_diff(project_id, generation, job)),
                ),
        )
    }

    pub(in crate::app) fn trim_git_enrichment(
        &mut self,
        project_id: ProjectId,
        generation: RootGeneration,
    ) {
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id && project.accepts_generation(generation))
        else {
            return;
        };
        let inspector_scope = project.inspector_scope();
        let Some(git) = project
            .inspector_at(inspector_scope)
            .map(|inspector| inspector.git.clone())
        else {
            return;
        };
        if project.git_repository().snapshot.is_none() {
            return;
        }
        let catalog = &project.git_repository().catalog;
        let mut retained_stats = git.expanded_paths.clone();
        if let Some(path) = git.selected_path.clone() {
            retained_stats.insert(path);
        }
        for (offset, height) in [
            (git.feed_scroll_y, git.feed_viewport_height),
            (git.utility_scroll_y, git.utility_viewport_height),
        ] {
            let start = (offset.max(0.0) / 64.0) as usize;
            let count = (height.max(640.0) / 64.0) as usize;
            retained_stats.extend(
                catalog
                    .records
                    .iter()
                    .skip(start.saturating_sub(count))
                    .take(count.saturating_mul(3))
                    .map(|review| review.path.clone()),
            );
        }
        let mut retained_patches = std::collections::HashSet::new();
        for review in catalog.records.iter().filter(|review| {
            git.expanded_paths.contains(&review.path)
                || git.selected_path.as_ref() == Some(&review.path)
        }) {
            for source in [DiffSource::Staged, DiffSource::Unstaged] {
                if review.has_source(source) {
                    retained_patches
                        .insert(crate::git::GitPatchKey::new(review.path.clone(), source));
                }
            }
        }
        project
            .git_repository_mut()
            .trim_enrichment_caches(&retained_stats, &retained_patches);
    }

    pub(in crate::app) fn perform_git_action(&mut self, action: GitAction) -> Task<Message> {
        let scope = self
            .focus
            .dispatch_inspector_scope()
            .unwrap_or_else(|| self.active_project().inspector_scope());
        if self.active_project().inspector_at(scope).is_none() {
            return Task::none();
        }
        if self
            .active_project()
            .git_repository()
            .pending_action
            .is_some()
        {
            return Task::none();
        }
        let generation = self.active_project().inspector_context_generation();
        let Some(root) = self.active_project().git_root().map(Path::to_path_buf) else {
            self.notify(
                "This project is not inside a Git repository.",
                NotificationKind::Error,
            );
            return Task::none();
        };
        self.active_project_mut()
            .git_repository_mut()
            .pending_action = Some(action.description());
        self.active_project_mut().git_repository_mut().error = None;
        Task::perform(
            blocking(move || crate::git::execute_action(&root, action)),
            move |result| Message::GitActionCompleted(scope, generation, result),
        )
    }

    pub(in crate::app) fn git_mutation_scope(
        &self,
        inspector: InspectorWorkspaceScope,
    ) -> Option<crate::git::GitMutationScope> {
        let project = self.active_project();
        project.inspector_at(inspector)?;
        Some(crate::git::GitMutationScope {
            project_id: project.id,
            inspector,
            repository_generation: project.inspector_context_generation(),
            repository_fingerprint: project.git_repository().mutation_fingerprint(),
        })
    }

    pub(in crate::app) fn perform_git_mutation(
        &mut self,
        mutation: crate::git::GitMutation,
    ) -> Task<Message> {
        let inspector = self
            .focus
            .dispatch_inspector_scope()
            .unwrap_or_else(|| self.active_project().inspector_scope());
        let Some(scope) = self.git_mutation_scope(inspector) else {
            return Task::none();
        };
        let Some(root) = self.active_project().git_root().map(Path::to_path_buf) else {
            self.notify(
                "This project is not inside a Git repository.",
                NotificationKind::Error,
            );
            return Task::none();
        };
        if let Err(message) = self
            .active_project_mut()
            .git_repository_mut()
            .begin_mutation(scope, mutation.description())
        {
            self.notify(message, NotificationKind::Info);
            return Task::none();
        }
        let network_cancellation = matches!(
            mutation,
            crate::git::GitMutation::Repository(crate::git::GitRepositoryMutation::Remote(_))
        )
        .then(|| {
            self.active_project_mut()
                .git_repository_mut()
                .begin_network_operation()
        });
        Task::perform(
            async move {
                match network_cancellation {
                    None => crate::git::execute_mutation(&root, scope, mutation),
                    Some(cancellation) => crate::git::execute_mutation_cancellable(
                        &root,
                        scope,
                        mutation,
                        cancellation,
                    ),
                }
            },
            Message::GitMutationCompleted,
        )
    }

    pub(in crate::app) fn schedule_git_branch_filter(&mut self) -> Task<Message> {
        let (
            generation,
            query,
            local,
            remote,
            local_collapsed,
            remote_collapsed,
            pinned,
            hide_pinned_context,
        ) = {
            let project = self.active_project_mut();
            let snapshot = project
                .git_repository()
                .snapshot
                .clone()
                .unwrap_or_default();
            let mut pinned = snapshot
                .worktrees
                .iter()
                .filter_map(|worktree| worktree.branch.clone())
                .collect::<HashSet<_>>();
            pinned.insert(snapshot.branch.clone());
            let inspector_scope = project.inspector_scope();
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("active Inspector must remain live");
            let dialog_needs_complete_local_catalog = matches!(
                inspector.git.repository_dialog,
                Some(
                    crate::git::GitRepositoryDialogKind::CreateWorktree
                        | crate::git::GitRepositoryDialogKind::MergeBranch
                        | crate::git::GitRepositoryDialogKind::DeleteMergedBranch
                )
            );
            if dialog_needs_complete_local_catalog {
                if let Some(source) = inspector.git.repository_selected_source.clone() {
                    pinned.insert(source);
                }
                if let Some(target) = inspector.git.repository_selected_target.clone() {
                    pinned.insert(target);
                }
            } else {
                pinned.extend(inspector.git.recent_branches.iter().cloned());
            }
            inspector.git.branch_filter_generation =
                inspector.git.branch_filter_generation.saturating_add(1);
            inspector.git.branch_filter_pending = true;
            (
                inspector.git.branch_filter_generation,
                inspector.git.branch_filter_query.clone(),
                snapshot.branches,
                snapshot.remote_branches,
                inspector.git.local_branches_collapsed,
                inspector.git.remote_branches_collapsed,
                pinned,
                !dialog_needs_complete_local_catalog,
            )
        };
        let filter_query = query.clone();
        Task::perform(
            async move {
                crate::git::filter_branch_catalog(
                    local,
                    remote,
                    filter_query,
                    local_collapsed,
                    remote_collapsed,
                    pinned,
                    hide_pinned_context,
                )
            },
            move |matches| Message::GitBranchFilterCompleted(generation, query, matches),
        )
    }

    pub(in crate::app) fn schedule_git_merge_preview(&mut self) -> Task<Message> {
        let Some(root) = self.active_project().git_root().map(Path::to_path_buf) else {
            return Task::none();
        };
        let (generation, source, target) = {
            let git = &mut self.routed_inspector_mut().git;
            git.merge_preview_generation = git.merge_preview_generation.saturating_add(1);
            git.merge_preview_pending = true;
            git.merge_preview = None;
            git.merge_preview_error = None;
            (
                git.merge_preview_generation,
                git.repository_selected_source.clone().unwrap_or_default(),
                git.repository_selected_target.clone().unwrap_or_default(),
            )
        };
        if target.is_empty() || source.is_empty() {
            self.routed_inspector_mut().git.merge_preview_pending = false;
            return Task::none();
        }
        let requested_source = source.clone();
        let requested_target = target.clone();
        Task::perform(
            async move {
                crate::git::GitBackend::merge_preview(
                    &crate::git::SystemGitBackend,
                    crate::git::GitMergePreviewRequest {
                        root,
                        source,
                        target,
                    },
                )
            },
            move |result| {
                Message::GitMergePreviewCompleted(
                    generation,
                    requested_source,
                    requested_target,
                    result,
                )
            },
        )
    }

    pub(in crate::app) fn pending_file_operation(&self) -> Result<FileOperation, String> {
        let project = self.active_project();
        let files = &self.routed_inspector().files;
        let operation = files
            .pending_operation
            .as_ref()
            .ok_or_else(|| "No file operation is pending.".to_owned())?;
        let input = PathBuf::from(files.operation_input.trim());
        let selected = files.selected_path.as_deref();
        let selected_directory = selected.filter(|path| path.is_dir());
        let base = selected_directory
            .or_else(|| selected.and_then(Path::parent))
            .unwrap_or(project.inspector_browse_root());
        let relative_base = base
            .strip_prefix(project.inspector_browse_root())
            .map_err(|_| "Selected path is outside the Inspector browse root.".to_owned())?;
        match operation {
            PendingFileOperation::CreateFile => {
                Ok(FileOperation::CreateFile(relative_base.join(input)))
            }
            PendingFileOperation::CreateDirectory => {
                Ok(FileOperation::CreateDirectory(relative_base.join(input)))
            }
            PendingFileOperation::Rename(from) => {
                let parent = from.parent().unwrap_or(project.inspector_browse_root());
                let relative_parent = parent
                    .strip_prefix(project.inspector_browse_root())
                    .map_err(|_| {
                        "Selected path is outside the Inspector browse root.".to_owned()
                    })?;
                Ok(FileOperation::Rename {
                    from: from.clone(),
                    to: relative_parent.join(input),
                })
            }
            PendingFileOperation::Delete(path) => Ok(FileOperation::Delete(path.clone())),
        }
    }

    pub(in crate::app) fn execute_file_operation(&self, operation: FileOperation) -> Task<Message> {
        let scope = self
            .focus
            .dispatch_inspector_scope()
            .unwrap_or_else(|| self.active_project().inspector_scope());
        if self.active_project().inspector_at(scope).is_none() {
            return Task::none();
        }
        let generation = self.active_project().inspector_context_generation();
        let root = self.active_project().inspector_browse_root().to_path_buf();
        Task::perform(
            async move { operation.execute(&root).map_err(|error| error.to_string()) },
            move |result| Message::FileOperationCompleted(scope, generation, result),
        )
    }

    pub(in crate::app) fn resolve_dirty_delete(&mut self, save: bool) -> Task<Message> {
        let operation = match self.pending_file_operation() {
            Ok(FileOperation::Delete(path)) => FileOperation::Delete(path),
            Ok(_) => return Task::none(),
            Err(error) => {
                self.routed_inspector_mut().files.error = Some(error);
                return Task::none();
            }
        };
        let FileOperation::Delete(path) = &operation else {
            return Task::none();
        };
        if save {
            if let Err(error) = self
                .active_project_mut()
                .save_modified_documents_under(path)
            {
                self.routed_inspector_mut().files.error = Some(error);
                return Task::none();
            }
        } else {
            self.active_project_mut().discard_documents_under(path);
        }
        self.routed_inspector_mut().files.pending_delete_dirty = false;
        self.dismiss_focus_target(FocusTarget::Dialog);
        self.execute_file_operation(operation)
    }

    pub(in crate::app) fn prepare_project_root(
        &mut self,
        project_id: ProjectId,
        requested_root: PathBuf,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        else {
            return Task::none();
        };
        if project.terminal_workspace {
            return Task::none();
        }
        let generation = project.begin_root_retarget(requested_root.clone());
        Task::perform(
            async move { ProjectRootRuntime::prepare(requested_root, generation) },
            move |result| {
                Message::ProjectRootPrepared(
                    project_id,
                    generation,
                    Arc::new(Mutex::new(Some(result))),
                )
            },
        )
    }

    pub(in crate::app) fn prepare_inspector_context(
        &mut self,
        scope: InspectorWorkspaceScope,
        source: InspectorScopeSource,
        requested_root: PathBuf,
        followed_terminal: Option<TerminalTabScope>,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == scope.project_id)
        else {
            return Task::none();
        };
        if project.inspector_at(scope).is_none()
            || (project.terminal_workspace && source != InspectorScopeSource::FollowTerminal)
        {
            return Task::none();
        }
        let watch = !project.terminal_workspace;
        let generation = project.begin_inspector_context_transition(
            source,
            requested_root.clone(),
            followed_terminal,
        );
        Task::perform(
            async move { InspectorContextRuntime::prepare(requested_root, generation, watch) },
            move |result| {
                Message::InspectorContextPrepared(
                    scope,
                    generation,
                    Arc::new(Mutex::new(Some(result))),
                )
            },
        )
    }

    pub(in crate::app) fn follow_terminal_context(
        &mut self,
        scope: InspectorWorkspaceScope,
        terminal_scope: TerminalTabScope,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)
        else {
            return Task::none();
        };
        let Some(cwd) = project
            .general_at(terminal_scope.workspace)
            .and_then(|workspace| workspace.tab(terminal_scope.tab_id))
            .map(|tab| tab.working_directory.clone())
        else {
            return Task::none();
        };
        self.prepare_inspector_context(
            scope,
            InspectorScopeSource::FollowTerminal,
            cwd,
            Some(terminal_scope),
        )
    }

    pub(in crate::app) fn refresh_following_inspector_for_terminal(
        &mut self,
        terminal_scope: TerminalTabScope,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == terminal_scope.workspace.project_id)
        else {
            return Task::none();
        };
        // Terminal reconciles its visible Inspector after focus and cwd updates.
        if project.terminal_workspace
            || project.inspector_scope_source() != &InspectorScopeSource::FollowTerminal
        {
            return Task::none();
        }
        let inspector_scope = project.inspector_scope();
        let followed = project
            .inspector_at(inspector_scope)
            .and_then(|inspector| inspector.context.followed_terminal);
        if followed.is_some_and(|followed| followed != terminal_scope)
            && project.active_terminal_tab_scope() != Some(terminal_scope)
        {
            return Task::none();
        }
        self.follow_terminal_context(inspector_scope, terminal_scope)
    }

    pub(in crate::app) fn open_project(
        &mut self,
        root: PathBuf,
        switch_existing: bool,
    ) -> Task<Message> {
        self.open_project_with_scope(root, switch_existing, InspectorScopeSource::ProjectRoot)
    }

    pub(in crate::app) fn open_project_with_scope(
        &mut self,
        root: PathBuf,
        switch_existing: bool,
        inspector_scope_source: InspectorScopeSource,
    ) -> Task<Message> {
        let root = match root.canonicalize() {
            Ok(root) if root.is_dir() => root,
            Ok(root) => {
                self.notify(
                    format!("Project path is not a directory: {}", root.display()),
                    NotificationKind::Error,
                );
                return Task::none();
            }
            Err(error) => {
                self.notify(
                    format!("Cannot open project {}: {error}", root.display()),
                    NotificationKind::Error,
                );
                return Task::none();
            }
        };
        if switch_existing
            && let Some(index) = self
                .workbench
                .projects
                .iter()
                .position(|project| !project.terminal_workspace && project.root() == root)
        {
            self.workbench.active_project = index;
            self.resize_visible_general_workspaces();
            self.mark_persistence();
            return Task::none();
        }
        let id = self.workbench.next_project_id;
        match Project::spawn(
            id,
            root.clone(),
            &mut self.workbench.next_tab_id,
            &self.config,
            inspector_scope_source,
        ) {
            Ok(project) => self.install_project(project, root),
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                Task::none()
            }
        }
    }

    fn move_terminal_to_project(
        &mut self,
        scope: PaneWorkspaceScope,
        tab_id: workspace::WorkspaceTabId,
    ) -> Task<Message> {
        let Some(tab) = self
            .active_project()
            .general_at(scope)
            .and_then(|pane| pane.active_workspace_tab())
            .filter(|entry| entry.id == tab_id)
            .and_then(|entry| entry.content.terminal())
        else {
            return Task::none();
        };
        let runtime = self.active_project().terminal_runtime_scope(tab.id);
        let Some(root) = tab
            .working_directory
            .canonicalize()
            .ok()
            .filter(|path| path.is_dir())
        else {
            self.notify(
                "The terminal’s folder is unavailable. Change directories and try again."
                    .to_owned(),
                NotificationKind::Error,
            );
            return Task::none();
        };
        self.cancel_terminal_pointer_captures_in_workspace(scope);
        let pane = self
            .active_project_mut()
            .general_at_mut(scope)
            .expect("validated pane");
        pane.presentation.tab_navigator_open = false;
        let (_, entry) = pane.remove_workspace_tab(tab_id).expect("validated tab");
        // A failed optional collapse must never drop the running shell.
        if let Err(error) = self.collapse_empty_source_pane(scope) {
            self.notify(error.to_string(), NotificationKind::Error);
        }
        let project = Project::from_terminal_tab(
            self.workbench.next_project_id,
            root.clone(),
            entry,
            runtime,
        );
        let task = self.install_project(project, root);
        self.focus_visible_general_tab();
        task
    }

    fn install_project(&mut self, mut project: Project, root: PathBuf) -> Task<Message> {
        let id = project.id;
        if self.config.new_project_inspector_open {
            project.set_inspector_intent(InspectorIntent::Open);
        }
        self.workbench.next_project_id = id.saturating_add(1);
        self.workbench.projects.push(project);
        self.workbench.active_project = self.workbench.projects.len() - 1;
        self.sync_workspace_grids();
        self.resize_visible_general_workspaces();
        // The project is open even if Git discovery or watcher setup stalls.
        self.mark_persistence();
        self.prepare_project_root(id, root)
    }

    pub(in crate::app) fn close_project(&mut self, id: ProjectId) -> Task<Message> {
        let Some(index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == id)
        else {
            return Task::none();
        };
        if self.workbench.projects[index].terminal_workspace {
            return Task::none();
        }
        self.cancel_terminal_pointer_captures();
        self.workbench
            .live_agent_sessions
            .retain(|_, scope| scope.workspace.project_id != id);
        self.workbench.projects.remove(index);
        self.workbench.grids.remove(&id);
        if self.workbench.projects.is_empty() {
            let (root, warning) = persistence::default_project_directory(&self.config);
            if let Some(warning) = warning {
                self.notify(warning, NotificationKind::Error);
            }
            return self.open_project_with_scope(root, false, InspectorScopeSource::FollowTerminal);
        } else {
            if index < self.workbench.active_project {
                self.workbench.active_project -= 1;
            }
            self.workbench.active_project = self
                .workbench
                .active_project
                .min(self.workbench.projects.len() - 1);
            self.resize_visible_general_workspaces();
            self.mark_persistence();
        }
        Task::none()
    }

    pub(in crate::app) fn activate_project(&mut self, id: ProjectId) {
        if let Some(index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == id)
        {
            self.workbench.active_project = index;
            self.resize_visible_general_workspaces();
            self.mark_persistence();
        }
    }

    pub(in crate::app) fn reveal_pane_workspace_tab(
        &self,
        scope: PaneWorkspaceScope,
    ) -> Task<Message> {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)
        else {
            return Task::none();
        };
        let Some(workspace) = project.general_at(scope) else {
            return Task::none();
        };
        iced::widget::operation::snap_to(
            pane_tab_scroll_id(scope),
            iced::widget::operation::RelativeOffset {
                x: ShellLayout::selected_tab_offset(
                    workspace.tabs.len(),
                    workspace.active_index().unwrap_or_default(),
                ),
                y: 0.0,
            },
        )
    }

    pub(in crate::app) fn reveal_active_editor_tab(&self) -> Task<Message> {
        let files = &self.routed_inspector().files;
        let active_index = files
            .active_shared_editor_view
            .and_then(|active| {
                files
                    .shared_editor_views
                    .iter()
                    .position(|view_id| *view_id == active)
            })
            .unwrap_or_default();
        iced::widget::operation::snap_to(
            "shared-inspector-content-tabs",
            iced::widget::operation::RelativeOffset {
                x: ShellLayout::selected_tab_offset(files.shared_editor_views.len(), active_index),
                y: 0.0,
            },
        )
    }

    pub(in crate::app) fn reveal_inspector_preview_tab(&self, id: PreviewViewId) -> Task<Message> {
        let inspector = self.routed_inspector();
        let editor_count = inspector.files.shared_editor_views.len();
        let preview_index = inspector
            .previews
            .views
            .iter()
            .position(|candidate| *candidate == id)
            .unwrap_or_default();
        let tab_count = editor_count + inspector.previews.views.len();
        iced::widget::operation::snap_to(
            "shared-inspector-content-tabs",
            iced::widget::operation::RelativeOffset {
                x: ShellLayout::selected_tab_offset(tab_count, editor_count + preview_index),
                y: 0.0,
            },
        )
    }

    pub(in crate::app) fn active_terminal_cwd(&self) -> Option<PathBuf> {
        let scope = self.resolved_terminal_tab_scope()?;
        self.active_project()
            .general_at(scope.workspace)?
            .tab(scope.tab_id)
            .map(|tab| tab.working_directory.clone())
    }

    pub(in crate::app) fn dirty_files_outside(&self, root: &Path) -> bool {
        self.active_project().has_modified_documents_outside(root)
    }

    pub(in crate::app) fn project_has_dirty_files(&self, id: ProjectId) -> bool {
        self.workbench
            .projects
            .iter()
            .find(|project| project.id == id)
            .is_some_and(Project::has_modified_documents)
    }

    pub(in crate::app) fn has_dirty_files(&self) -> bool {
        self.workbench
            .projects
            .iter()
            .any(Project::has_modified_documents)
    }

    pub(in crate::app) fn running_agent_count(&self) -> usize {
        self.workbench
            .projects
            .iter()
            .flat_map(|project| project.general_workspaces())
            .flat_map(|(_, workspace)| workspace.agent_tabs())
            .filter(|tab| tab.is_running())
            .count()
    }

    pub(in crate::app) fn running_shell_count(&self) -> usize {
        self.workbench
            .projects
            .iter()
            .flat_map(|project| project.general_workspaces())
            .flat_map(|(_, workspace)| workspace.terminal_tabs())
            .filter(|tab| tab.has_active_process())
            .count()
    }

    pub(in crate::app) fn save_all_files(&mut self) -> bool {
        let mut ok = true;
        for project in &mut self.workbench.projects {
            if let Err(error) = project.save_modified_documents(None) {
                self.shell.state.status = error;
                ok = false;
            }
        }
        ok
    }

    pub(in crate::app) fn save_pending_project_files(&mut self) -> bool {
        match self.workbench.pending_project_action.as_ref() {
            Some(PendingProjectAction::Close(id)) => {
                let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|project| project.id == *id)
                else {
                    return false;
                };
                match project.save_modified_documents(None) {
                    Ok(()) => true,
                    Err(error) => {
                        self.shell.state.status = error;
                        false
                    }
                }
            }
            Some(PendingProjectAction::Retarget(root)) => {
                let root = root.clone();
                match self
                    .active_project_mut()
                    .save_modified_documents(Some(&root))
                {
                    Ok(()) => true,
                    Err(error) => {
                        self.shell.state.status = error;
                        false
                    }
                }
            }
            None => false,
        }
    }

    pub(in crate::app) fn apply_pending_project_action(&mut self, discard: bool) -> Task<Message> {
        let Some(action) = self.workbench.pending_project_action.take() else {
            return Task::none();
        };
        self.dismiss_focus_target(FocusTarget::Dialog);
        match action {
            PendingProjectAction::Close(id) => self.close_project(id),
            PendingProjectAction::Retarget(root) => self.retarget_active_project(root, discard),
        }
    }

    pub(in crate::app) fn retarget_active_project(
        &mut self,
        root: PathBuf,
        _discard: bool,
    ) -> Task<Message> {
        if self.active_project().terminal_workspace {
            return Task::none();
        }
        let project_id = self.active_project().id;
        self.active_project_mut()
            .set_inspector_scope_source(InspectorScopeSource::ProjectRoot);
        self.notify(
            format!("Retargeting project to {}...", root.display()),
            NotificationKind::Info,
        );
        self.prepare_project_root(project_id, root)
    }

    pub(in crate::app) fn update_editor_view(
        &mut self,
        scope: EditorViewScope,
        message: EditorViewMessage,
    ) -> Task<Message> {
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == scope.project_id)
        else {
            return Task::none();
        };
        if project_index != self.workbench.active_project
            || !self.workbench.projects[project_index].accepts_editor_view_scope(scope)
        {
            return Task::none();
        }
        let pane_is_general = matches!(
            self.workbench.projects[project_index]
                .workbench
                .pane(scope.pane_id),
            Some(workspace::WorkspacePane::General(_))
        );
        let inspector_scope = self.workbench.projects[project_index].inspector_scope();
        match message {
            EditorViewMessage::Editor(event) => {
                if workspace_preview_editor_activates(&event) {
                    self.transfer_editor_focus(scope);
                }
                let lost_exact_focus = matches!(event, iced_code_editor::Message::CanvasFocusLost)
                    && self.focus.editor_scope() == Some(scope);
                let task = match self.workbench.projects[project_index]
                    .update_editor_view(scope, &event)
                {
                    Ok(task) => task.map(move |event| {
                        Message::EditorViewScoped(scope, Box::new(EditorViewMessage::Editor(event)))
                    }),
                    Err(_) => Task::none(),
                };
                if lost_exact_focus {
                    if pane_is_general {
                        self.transfer_pane_focus(scope.into());
                    } else {
                        self.transfer_inspector_focus(FocusTarget::Inspector, inspector_scope);
                    }
                }
                return task;
            }
            EditorViewMessage::Select => {
                if pane_is_general {
                    let tab_id = self.workbench.projects[project_index]
                        .general_at(PaneWorkspaceScope {
                            project_id: scope.project_id,
                            pane_id: scope.pane_id,
                        })
                        .and_then(|workspace| workspace.workspace_tab_id_for_editor(scope.view_id));
                    let Some(tab_id) = tab_id else {
                        return Task::none();
                    };
                    return self.update_pane_workspace(
                        PaneWorkspaceScope {
                            project_id: scope.project_id,
                            pane_id: scope.pane_id,
                        },
                        PaneWorkspaceMessage::SelectWorkspaceTab(tab_id),
                    );
                }
                let inspector = self.workbench.projects[project_index]
                    .inspector_at_mut(inspector_scope)
                    .expect("validated shared editor Inspector must remain live");
                if inspector.select_editor_view(scope.view_id) {
                    self.transfer_editor_focus(scope);
                    self.mark_persistence();
                }
            }
            EditorViewMessage::Close => {
                if pane_is_general {
                    let tab_id = self.workbench.projects[project_index]
                        .general_at(PaneWorkspaceScope {
                            project_id: scope.project_id,
                            pane_id: scope.pane_id,
                        })
                        .and_then(|workspace| workspace.workspace_tab_id_for_editor(scope.view_id));
                    let Some(tab_id) = tab_id else {
                        return Task::none();
                    };
                    return self.update_pane_workspace(
                        PaneWorkspaceScope {
                            project_id: scope.project_id,
                            pane_id: scope.pane_id,
                        },
                        PaneWorkspaceMessage::CloseWorkspaceTab(tab_id),
                    );
                }
                let dirty = self.workbench.projects[project_index]
                    .editor_view_at(scope)
                    .is_some_and(|(_, document)| document.is_modified());
                let project = &mut self.workbench.projects[project_index];
                if dirty && !project.workbench.editor_views.has_other_view(scope.view_id) {
                    project
                        .inspector_at_mut(inspector_scope)
                        .expect("validated shared editor Inspector must remain live")
                        .files
                        .pending_shared_editor_close = Some(scope.view_id);
                    self.close_quick_open();
                    self.close_command_palette();
                    self.capture_focus_target(FocusTarget::Dialog);
                } else if let SaveOutcome::Failed(error) =
                    project.close_inspector_editor(scope.view_id, CloseDecision::Discard, false)
                {
                    self.notify(error, NotificationKind::Error);
                } else if self.focus.is_document(scope) {
                    self.focus_inspector_content(inspector_scope);
                }
            }
            EditorViewMessage::SelectMarkdownPresentation(presentation) => {
                let preview_scroll = {
                    let Some(view) = self.workbench.projects[project_index]
                        .workbench
                        .editor_views
                        .view_mut(scope.view_id)
                    else {
                        return Task::none();
                    };
                    view.markdown_presentation = presentation;
                    view.markdown_preview_scroll.clamp(0.0, 1.0)
                };
                self.transfer_editor_focus(scope);
                if presentation == MarkdownPresentation::Preview {
                    return iced::advanced::widget::operate(
                        iced::advanced::widget::operation::scrollable::snap_to(
                            shared_markdown_preview_id(scope.view_id),
                            iced::widget::scrollable::RelativeOffset {
                                x: Some(0.0),
                                y: Some(preview_scroll),
                            },
                        ),
                    );
                }
            }
            EditorViewMessage::PreviewScrolled(y) => {
                if let Some(view) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_mut(scope.view_id)
                {
                    view.markdown_preview_scroll = if y.is_finite() {
                        y.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            EditorViewMessage::ToggleFrontMatter => {
                if let Some(view) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_mut(scope.view_id)
                {
                    view.front_matter_expanded = !view.front_matter_expanded;
                }
            }
            EditorViewMessage::ToggleLanguageSelector => {
                let Some(view) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_mut(scope.view_id)
                else {
                    return Task::none();
                };
                view.language_popover_open = !view.language_popover_open;
                view.language_query.clear();
                view.language_selected_index = 0;
                if view.language_popover_open {
                    self.change_overlay_focus(|focus| {
                        focus.capture_editor_overlay(FocusTarget::LanguageSelector, scope);
                    });
                    return iced::widget::operation::focus(language_selector_input_id(
                        scope.view_id,
                    ));
                }
                self.dismiss_focus_target(FocusTarget::LanguageSelector);
            }
            EditorViewMessage::DismissLanguageSelector => {
                if let Some(view) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_mut(scope.view_id)
                {
                    view.language_popover_open = false;
                    view.language_query.clear();
                    view.language_selected_index = 0;
                }
                self.dismiss_focus_target(FocusTarget::LanguageSelector);
                return self.focus_editor_surface(scope);
            }
            EditorViewMessage::LanguageQueryChanged(query) => {
                if let Some(view) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_mut(scope.view_id)
                {
                    view.language_query = query;
                    view.language_selected_index = 0;
                }
            }
            EditorViewMessage::MoveLanguageSelection(delta) => {
                let count = self.language_choices(scope).len();
                if count > 0
                    && let Some(view) = self.workbench.projects[project_index]
                        .workbench
                        .editor_views
                        .view_mut(scope.view_id)
                {
                    view.language_selected_index = if delta < 0 {
                        view.language_selected_index
                            .saturating_sub(delta.unsigned_abs() as usize)
                    } else {
                        view.language_selected_index
                            .saturating_add(delta as usize)
                            .min(count - 1)
                    };
                }
            }
            EditorViewMessage::LanguageSelectionBoundary(last) => {
                let count = self.language_choices(scope).len();
                if let Some(view) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_mut(scope.view_id)
                {
                    view.language_selected_index = if last { count.saturating_sub(1) } else { 0 };
                }
            }
            EditorViewMessage::SubmitLanguageSelection => {
                let choices = self.language_choices(scope);
                let selected = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view(scope.view_id)
                    .map(|view| view.language_selected_index)
                    .unwrap_or(0);
                let Some(selection) = choices.get(selected).map(|choice| choice.0.clone()) else {
                    return Task::none();
                };
                return self
                    .update_editor_view(scope, EditorViewMessage::SelectLanguage(selection));
            }
            EditorViewMessage::SelectLanguage(selection) => {
                let Some(document_id) = self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .document_id(scope.view_id)
                else {
                    return Task::none();
                };
                let Ok(effective) = self.workbench.projects[project_index]
                    .services
                    .documents
                    .set_language_selection(document_id, selection)
                else {
                    return Task::none();
                };
                let syntax = self.workbench.projects[project_index]
                    .services
                    .documents
                    .document(document_id)
                    .map(|document| document.editor_syntax())
                    .unwrap_or_else(|| SyntaxId(effective.definition.syntax.clone()));
                self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .set_document_syntax(document_id, syntax);
                if !effective.supports_markdown_preview() {
                    self.workbench.projects[project_index]
                        .workbench
                        .editor_views
                        .leave_markdown_preview(document_id);
                }
                for view_id in self.workbench.projects[project_index]
                    .workbench
                    .editor_views
                    .view_ids_for_documents(&[document_id])
                {
                    if let Some(view) = self.workbench.projects[project_index]
                        .workbench
                        .editor_views
                        .view_mut(view_id)
                    {
                        view.language_popover_open = false;
                        view.language_query.clear();
                        view.language_selected_index = 0;
                    }
                }
                self.dismiss_focus_target(FocusTarget::LanguageSelector);
                self.mark_persistence();
                return self.focus_editor_surface(scope);
            }
        }
        Task::none()
    }

    pub(in crate::app) fn language_choices(
        &self,
        scope: EditorViewScope,
    ) -> Vec<(LanguageSelection, LanguageDefinition)> {
        let project = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id);
        let Some(project) = project else {
            return Vec::new();
        };
        let Some((view, document)) = project.editor_view_at(scope) else {
            return Vec::new();
        };
        let registry = LanguageRegistry::global();
        let detected = registry.detect(&document.path);
        let query = view.language_query.trim();
        let mut definitions = registry
            .definitions()
            .iter()
            .filter_map(|definition| {
                if query.is_empty() {
                    return Some((0_i64, definition.clone()));
                }
                let extension_text = definition.extensions.join(" ");
                let score =
                    crate::agents::fuzzy_subsequence_score(&definition.label, query)
                        .into_iter()
                        .chain(definition.aliases.iter().filter_map(|alias| {
                            crate::agents::fuzzy_subsequence_score(alias, query)
                        }))
                        .chain(std::iter::once(
                            crate::agents::fuzzy_subsequence_score(&extension_text, query)
                                .unwrap_or(i64::MIN),
                        ))
                        .max()?;
                Some((score, definition.clone()))
            })
            .collect::<Vec<_>>();
        if query.is_empty() {
            definitions.sort_by(|left, right| left.1.label.cmp(&right.1.label));
        } else {
            definitions.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then_with(|| left.1.label.cmp(&right.1.label))
            });
        }
        let auto_label = format!("Auto Detect {}", detected.label);
        let mut choices = if query.is_empty()
            || crate::agents::fuzzy_subsequence_score(&auto_label, query).is_some()
        {
            vec![(LanguageSelection::AutoDetect, detected)]
        } else {
            Vec::new()
        };
        choices.extend(definitions.into_iter().map(|(_, definition)| {
            let selection = if definition.id.0 == crate::language::LanguageId::PLAIN_TEXT {
                LanguageSelection::PlainText
            } else {
                LanguageSelection::Explicit(definition.id.clone())
            };
            (selection, definition)
        }));
        choices
    }

    fn focus_editor_surface(&mut self, scope: EditorViewScope) -> Task<Message> {
        self.transfer_editor_focus(scope);
        Task::none()
    }

    pub(in crate::app) fn update_inspector_workspace(
        &mut self,
        scope: InspectorWorkspaceScope,
        message: InspectorWorkspaceMessage,
    ) -> Task<Message> {
        if self.active_project().id != scope.project_id
            || self.active_project().inspector_at(scope).is_none()
        {
            return Task::none();
        }
        self.active_project_mut().workbench.active_pane = scope.pane_id;
        match &message {
            InspectorWorkspaceMessage::ToggleScopeMenu => {
                let inspector = self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live");
                inspector.presentation.scope_menu_open = !inspector.presentation.scope_menu_open;
                return Task::none();
            }
            InspectorWorkspaceMessage::DismissScopeMenu => {
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .presentation
                    .scope_menu_open = false;
                return Task::none();
            }
            InspectorWorkspaceMessage::SelectScope(source) => {
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .presentation
                    .scope_menu_open = false;
                return match source.clone() {
                    InspectorScopeSource::ProjectRoot => {
                        let root = self.active_project().root().to_path_buf();
                        self.prepare_inspector_context(scope, source.clone(), root, None)
                    }
                    InspectorScopeSource::FollowTerminal => self
                        .active_project()
                        .active_terminal_tab_scope()
                        .map(|terminal_scope| self.follow_terminal_context(scope, terminal_scope))
                        .unwrap_or_else(Task::none),
                    InspectorScopeSource::Custom(root) => {
                        self.prepare_inspector_context(scope, source.clone(), root, None)
                    }
                };
            }
            InspectorWorkspaceMessage::ChooseScopeFolder => {
                let initial_directory = inspector_folder_picker_directory(
                    self.active_project().inspector_browse_root(),
                    self.active_project().root(),
                );
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .presentation
                    .scope_menu_open = false;
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_directory(initial_directory)
                            .pick_folder()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    move |path| Message::InspectorContextFolderSelected(scope, path),
                );
            }
            InspectorWorkspaceMessage::ToggleTabNavigator => {
                let inspector = self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live");
                inspector.presentation.tab_navigator_open =
                    !inspector.presentation.tab_navigator_open;
                for (_, workspace) in self.active_project_mut().general_workspaces_mut() {
                    workspace.presentation.tab_navigator_open = false;
                }
                return Task::none();
            }
            InspectorWorkspaceMessage::DismissTabNavigator => {
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .presentation
                    .tab_navigator_open = false;
                return Task::none();
            }
            InspectorWorkspaceMessage::SelectPreview(view_id) => {
                let inspector = self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live");
                if inspector.previews.select(*view_id) {
                    inspector.mode = InspectorMode::Preview;
                    inspector.presentation.tab_navigator_open = false;
                    self.transfer_inspector_focus(FocusTarget::Preview, scope);
                    self.mark_persistence();
                }
                return Task::none();
            }
            InspectorWorkspaceMessage::ClosePreview(view_id) => {
                return self.close_inspector_preview(scope, *view_id);
            }
            InspectorWorkspaceMessage::AgentSessions(message) => {
                return self.update_agent_sessions(scope, message.clone());
            }
            _ => {}
        }
        let pane_scope: PaneScope = scope.into();
        let previous_scope = self.focus.set_dispatch_scope(Some(pane_scope));
        let previous_inspector_scope = self.focus.set_dispatch_inspector_scope(Some(scope));
        let message = match message {
            InspectorWorkspaceMessage::SelectMode(mode) => Message::InspectorSelected(mode),
            InspectorWorkspaceMessage::ToggleScopeMenu
            | InspectorWorkspaceMessage::DismissScopeMenu
            | InspectorWorkspaceMessage::SelectScope(_)
            | InspectorWorkspaceMessage::ChooseScopeFolder => unreachable!(),
            InspectorWorkspaceMessage::ToggleTabNavigator
            | InspectorWorkspaceMessage::DismissTabNavigator => unreachable!(),
            InspectorWorkspaceMessage::SelectPreview(_)
            | InspectorWorkspaceMessage::ClosePreview(_) => unreachable!(),
            InspectorWorkspaceMessage::AgentSessions(_) => unreachable!(),
            InspectorWorkspaceMessage::TogglePane => Message::InspectorToggled,
            InspectorWorkspaceMessage::Utility(message) => match message {
                InspectorUtilityMessage::Toggle => Message::InspectorUtilityToggled,
                InspectorUtilityMessage::TriggerEntered => Message::InspectorUtilityTriggerEntered,
                InspectorUtilityMessage::TriggerExited => Message::InspectorUtilityTriggerExited,
                InspectorUtilityMessage::SurfaceEntered => Message::InspectorUtilityEntered,
                InspectorUtilityMessage::SurfaceExited => Message::InspectorUtilityExited,
                InspectorUtilityMessage::ContextEntered => Message::InspectorUtilityContextEntered,
                InspectorUtilityMessage::ContextExited => Message::InspectorUtilityContextExited,
                InspectorUtilityMessage::RevealTick => Message::InspectorUtilityRevealTick,
            },
            InspectorWorkspaceMessage::Compatibility(message) => *message,
        };
        let task = self.update(message);
        self.focus
            .set_dispatch_inspector_scope(previous_inspector_scope);
        self.focus.set_dispatch_scope(previous_scope);
        task
    }

    pub(in crate::app) fn update_pane_workspace(
        &mut self,
        scope: PaneWorkspaceScope,
        message: PaneWorkspaceMessage,
    ) -> Task<Message> {
        if self.active_project().id != scope.project_id
            || self.active_project().general_at(scope).is_none()
        {
            return Task::none();
        }
        if matches!(
            &message,
            PaneWorkspaceMessage::SelectTab(_)
                | PaneWorkspaceMessage::CloseTab(_)
                | PaneWorkspaceMessage::SelectWorkspaceTab(_)
                | PaneWorkspaceMessage::CloseWorkspaceTab(_)
                | PaneWorkspaceMessage::ConfirmCloseWorkspaceTab(_)
                | PaneWorkspaceMessage::AddTab
                | PaneWorkspaceMessage::ToggleNavigator
                | PaneWorkspaceMessage::Canvas(_, TerminalCanvasMessage::Pressed { .. },)
                | PaneWorkspaceMessage::AgentCanvas(_, TerminalCanvasMessage::Pressed { .. },)
        ) {
            self.active_project_mut().workbench.active_pane = scope.pane_id;
        }
        let agent_close_confirmed =
            matches!(&message, PaneWorkspaceMessage::ConfirmCloseWorkspaceTab(_));
        match message {
            PaneWorkspaceMessage::SelectTab(tab_id) => {
                self.cancel_terminal_pointer_captures_in_workspace(scope);
                let Some(workspace) = self.active_project_mut().general_at_mut(scope) else {
                    return Task::none();
                };
                if !workspace.select_tab(tab_id) {
                    return Task::none();
                }
                workspace.presentation.tab_navigator_open = false;
                let tab_scope = TerminalTabScope {
                    workspace: scope,
                    tab_id,
                };
                self.transfer_terminal_focus(tab_scope);
                self.resize_terminal_workspace(scope);
                self.mark_persistence();
                let offset = {
                    let workspace = self.active_project().general_at(scope).unwrap();
                    ShellLayout::selected_tab_offset(
                        workspace.tabs.len(),
                        workspace.active_index().unwrap_or_default(),
                    )
                };
                return Task::batch([
                    iced::widget::operation::snap_to(
                        pane_tab_scroll_id(scope),
                        iced::widget::operation::RelativeOffset { x: offset, y: 0.0 },
                    ),
                    self.refresh_following_inspector_for_terminal(tab_scope),
                ]);
            }
            PaneWorkspaceMessage::SelectWorkspaceTab(tab_id) => {
                self.cancel_terminal_pointer_captures_in_workspace(scope);
                let target = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| workspace.workspace_tab(tab_id))
                    .map(|entry| PaneFocusTarget::from_tab(scope, entry));
                let Some(target) = target else {
                    return Task::none();
                };
                let Some(workspace) = self.active_project_mut().general_at_mut(scope) else {
                    return Task::none();
                };
                if !workspace.select_workspace_tab(tab_id) {
                    return Task::none();
                }
                workspace.presentation.tab_navigator_open = false;
                match target {
                    PaneFocusTarget::Terminal(tab_scope) => {
                        self.transfer_terminal_focus(tab_scope);
                        self.resize_terminal_workspace(scope);
                        self.mark_persistence();
                        return Task::batch([
                            self.reveal_pane_workspace_tab(scope),
                            self.refresh_following_inspector_for_terminal(tab_scope),
                        ]);
                    }
                    PaneFocusTarget::Editor(editor_scope) => {
                        self.transfer_editor_focus(editor_scope);
                        self.mark_persistence();
                        return self.reveal_pane_workspace_tab(scope);
                    }
                    PaneFocusTarget::Agent(agent_scope) => {
                        self.transfer_agent_focus(agent_scope);
                        self.resize_terminal_workspace(scope);
                        self.mark_persistence();
                        return Task::batch([
                            self.reveal_pane_workspace_tab(scope),
                            self.request_agent_tab_repository_probe(agent_scope),
                        ]);
                    }
                    PaneFocusTarget::Preview(preview_scope, view_id) => {
                        self.transfer_preview_focus(preview_scope, view_id);
                        self.mark_persistence();
                        return self.reveal_pane_workspace_tab(scope);
                    }
                }
            }
            PaneWorkspaceMessage::CloseTab(tab_id) => {
                let workspace_tab_id = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| workspace.workspace_tab_id_for_terminal(tab_id));
                let Some(workspace_tab_id) = workspace_tab_id else {
                    return Task::none();
                };
                return self.update_pane_workspace(
                    scope,
                    PaneWorkspaceMessage::CloseWorkspaceTab(workspace_tab_id),
                );
            }
            PaneWorkspaceMessage::CloseWorkspaceTab(tab_id)
            | PaneWorkspaceMessage::ConfirmCloseWorkspaceTab(tab_id) => {
                self.cancel_terminal_pointer_captures_in_workspace(scope);
                let target = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| workspace.workspace_tab(tab_id))
                    .map(|entry| PaneFocusTarget::from_tab(scope, entry));
                let Some(target) = target else {
                    return Task::none();
                };
                if let PaneFocusTarget::Editor(editor_scope) = target {
                    if self
                        .active_project()
                        .editor_view_at(editor_scope)
                        .is_some_and(|(_, document)| document.is_modified())
                    {
                        self.notify(
                            "Save the modified file before closing this pane tab",
                            NotificationKind::Info,
                        );
                        return Task::none();
                    }
                }
                if let PaneFocusTarget::Agent(agent_scope) = target {
                    let running = self
                        .agent_tab(agent_scope)
                        .is_some_and(workspace::AgentTab::is_running);
                    match resolve_agent_close(
                        running,
                        agent_scope,
                        self.workbench.pending_agent_close,
                        agent_close_confirmed,
                    ) {
                        AgentCloseDisposition::Close => {}
                        AgentCloseDisposition::RequestConfirmation => {
                            self.workbench.pending_agent_close = Some(agent_scope);
                            self.capture_focus_target(FocusTarget::Dialog);
                            return Task::none();
                        }
                        AgentCloseDisposition::AwaitConfirmation
                        | AgentCloseDisposition::Reject => return Task::none(),
                    }
                }
                let removed = self
                    .active_project_mut()
                    .general_at_mut(scope)
                    .and_then(|workspace| workspace.close_workspace_tab(tab_id));
                let Some(removed) = removed else {
                    return Task::none();
                };
                if let workspace::WorkspaceTab::Agent(tab) = &removed.content
                    && let Some(session) = &tab.session
                {
                    self.workbench.live_agent_sessions.remove(session);
                }
                let removed_preview = removed.content.preview_view_id();
                if let workspace::WorkspaceTab::Editor(view_id) = removed.content
                    && self.active_project().editor_view_scope(view_id).is_none()
                {
                    self.active_project_mut().release_editor_view(view_id);
                }
                if let Some(view_id) = removed_preview
                    && !self.preview_is_open(view_id)
                {
                    self.active_project_mut().services.previews.remove(view_id);
                    self.workbench.preview_snapshots.remove(&view_id);
                }
                let active = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| {
                        workspace
                            .active_workspace_tab()
                            .map(|entry| PaneFocusTarget::from_tab(scope, entry))
                    });
                self.mark_persistence();
                let Some(active) = active else {
                    self.transfer_pane_focus(scope.into());
                    return self.reveal_pane_workspace_tab(scope);
                };
                return match active {
                    PaneFocusTarget::Terminal(tab_scope) => {
                        self.transfer_terminal_focus(tab_scope);
                        self.resize_terminal_workspace(scope);
                        Task::batch([
                            self.reveal_pane_workspace_tab(scope),
                            self.refresh_following_inspector_for_terminal(tab_scope),
                        ])
                    }
                    PaneFocusTarget::Editor(editor_scope) => {
                        self.transfer_editor_focus(editor_scope);
                        self.reveal_pane_workspace_tab(scope)
                    }
                    PaneFocusTarget::Agent(agent_scope) => {
                        self.transfer_agent_focus(agent_scope);
                        self.resize_terminal_workspace(scope);
                        Task::batch([
                            self.reveal_pane_workspace_tab(scope),
                            self.request_agent_tab_repository_probe(agent_scope),
                        ])
                    }
                    PaneFocusTarget::Preview(preview_scope, view_id) => {
                        self.transfer_preview_focus(preview_scope, view_id);
                        self.reveal_pane_workspace_tab(scope)
                    }
                };
            }
            PaneWorkspaceMessage::AddTab => {
                let standalone = self.active_project().terminal_workspace;
                let root = if standalone {
                    persistence::default_project_directory(&self.config).0
                } else {
                    self.active_project().root().to_path_buf()
                };
                let config = self.config.clone();
                let mut next_tab_id = self.workbench.next_tab_id;
                let result = self
                    .active_project_mut()
                    .general_at_mut(scope)
                    .ok_or_else(|| anyhow::anyhow!("terminal workspace is unavailable"))
                    .and_then(|workspace| {
                        if standalone {
                            workspace.add_tab_at(&mut next_tab_id, root, &config)
                        } else {
                            workspace.add_tab(&mut next_tab_id, &root, &config)
                        }
                    });
                match result {
                    Ok(tab_id) => {
                        self.workbench.next_tab_id = next_tab_id;
                        self.transfer_terminal_focus(TerminalTabScope {
                            workspace: scope,
                            tab_id,
                        });
                        self.resize_terminal_workspace(scope);
                        self.mark_persistence();
                        return Task::batch([
                            iced::widget::operation::snap_to_end(pane_tab_scroll_id(scope)),
                            self.refresh_following_inspector_for_terminal(TerminalTabScope {
                                workspace: scope,
                                tab_id,
                            }),
                        ]);
                    }
                    Err(error) => self.notify(error.to_string(), NotificationKind::Error),
                }
            }
            PaneWorkspaceMessage::ToggleNavigator => {
                let should_open = self
                    .active_project()
                    .general_at(scope)
                    .is_some_and(|workspace| !workspace.presentation.tab_navigator_open);
                for (candidate, workspace) in self.active_project_mut().general_workspaces_mut() {
                    workspace.presentation.tab_navigator_open = candidate == scope && should_open;
                }
                self.set_inspector_tab_navigator_open(false);
            }
            PaneWorkspaceMessage::DismissNavigator => {
                if let Some(workspace) = self.active_project_mut().general_at_mut(scope) {
                    workspace.presentation.tab_navigator_open = false;
                }
            }
            PaneWorkspaceMessage::Canvas(tab_id, message) => {
                if matches!(message, TerminalCanvasMessage::Pressed { .. }) {
                    self.workbench.terminal_find = None;
                }
                let tab_scope = TerminalTabScope {
                    workspace: scope,
                    tab_id,
                };
                let is_active = self
                    .active_project()
                    .general_at(scope)
                    .is_some_and(|workspace| {
                        workspace.active_terminal_tab().map(|tab| tab.id) == Some(tab_id)
                    });
                if !is_active {
                    return Task::none();
                }
                match message {
                    TerminalCanvasMessage::HyperlinkActivated(id) => {
                        self.activate_pty_hyperlink(PtyTabScope::Terminal(tab_scope), id);
                    }
                    TerminalCanvasMessage::Pressed { button, cell } => {
                        self.flush_terminal_mouse_motion(tab_scope);
                        if let Some(tab) = self.terminal_tab_mut(tab_scope) {
                            tab.view.last_application_motion = None;
                        }
                        if let Some(project) = self
                            .workbench
                            .projects
                            .iter_mut()
                            .find(|project| project.id == scope.project_id)
                        {
                            project.workbench.active_pane = scope.pane_id;
                        }
                        self.transfer_terminal_focus(tab_scope);
                        let policy = self.terminal_mouse_policy(tab_scope);
                        match policy {
                            TerminalMousePolicy::Application(mode) => {
                                if let Some(tab) = self.terminal_tab_mut(tab_scope) {
                                    tab.view.selection = None;
                                    tab.view.pointer_capture = mode
                                        .reports(mouse_event(
                                            cell,
                                            button,
                                            TerminalMouseEventKind::Release,
                                            TerminalModifiers::default(),
                                        ))
                                        .then_some(TerminalPointerCapture {
                                            button,
                                            last_cell: cell,
                                            kind: TerminalPointerCaptureKind::Application,
                                        });
                                }
                                self.send_terminal_mouse(
                                    tab_scope,
                                    cell,
                                    button,
                                    TerminalMouseEventKind::Press,
                                );
                            }
                            TerminalMousePolicy::Local if button == TerminalMouseButton::Left => {
                                if let Some(tab) = self.terminal_tab_mut(tab_scope) {
                                    tab.begin_selection((cell.row, cell.col), (cell.row, cell.col));
                                    tab.view.pointer_capture = Some(TerminalPointerCapture {
                                        button,
                                        last_cell: cell,
                                        kind: TerminalPointerCaptureKind::LocalSelection,
                                    });
                                }
                            }
                            TerminalMousePolicy::Local => {}
                        }
                    }
                    TerminalCanvasMessage::Moved { cell, inside } => {
                        let capture = self
                            .terminal_tab_mut(tab_scope)
                            .and_then(|tab| tab.view.pointer_capture);
                        match capture {
                            Some(TerminalPointerCapture {
                                button,
                                kind: TerminalPointerCaptureKind::Application,
                                last_cell,
                            }) => {
                                if cell == last_cell {
                                    return Task::none();
                                }
                                if let Some(tab) = self.terminal_tab_mut(tab_scope)
                                    && let Some(capture) = &mut tab.view.pointer_capture
                                {
                                    capture.last_cell = cell;
                                }
                                return self.queue_terminal_mouse_motion(tab_scope, cell, button);
                            }
                            Some(TerminalPointerCapture {
                                kind: TerminalPointerCaptureKind::LocalSelection,
                                ..
                            }) => {
                                if let Some(tab) = self.terminal_tab_mut(tab_scope) {
                                    tab.extend_selection(cell.row, cell.col);
                                    if let Some(capture) = &mut tab.view.pointer_capture {
                                        capture.last_cell = cell;
                                    }
                                }
                            }
                            None if inside
                                && matches!(
                                    self.terminal_mouse_policy(tab_scope),
                                    TerminalMousePolicy::Application(TerminalMouseMode::AnyMotion)
                                ) =>
                            {
                                return self.queue_terminal_mouse_motion(
                                    tab_scope,
                                    cell,
                                    TerminalMouseButton::None,
                                );
                            }
                            None => {}
                        }
                    }
                    TerminalCanvasMessage::Released { button, cell } => {
                        self.flush_terminal_mouse_motion(tab_scope);
                        let capture = self
                            .terminal_tab_mut(tab_scope)
                            .and_then(|tab| tab.view.pointer_capture.take());
                        match capture {
                            Some(capture)
                                if capture.kind == TerminalPointerCaptureKind::Application =>
                            {
                                self.send_terminal_mouse(
                                    tab_scope,
                                    cell.unwrap_or(capture.last_cell),
                                    capture.button,
                                    TerminalMouseEventKind::Release,
                                );
                            }
                            Some(capture)
                                if capture.kind == TerminalPointerCaptureKind::LocalSelection =>
                            {
                                if let Some(tab) = self.terminal_tab_mut(tab_scope) {
                                    // Fast drags can end before the last motion event arrives.
                                    if let Some(end) = cell
                                        && end != capture.last_cell
                                    {
                                        tab.extend_selection(end.row, end.col);
                                    }
                                    if tab
                                        .view
                                        .selection
                                        .is_some_and(|span| span.start == span.end)
                                    {
                                        tab.view.selection = None;
                                    }
                                }
                            }
                            Some(_) | None => {
                                let _ = button;
                            }
                        }
                    }
                    TerminalCanvasMessage::Wheel {
                        delta_x,
                        delta_y,
                        cell,
                    } => {
                        self.flush_terminal_mouse_motion(tab_scope);
                        let (delta_x, delta_y) = normalize_terminal_scroll_delta(
                            delta_x,
                            delta_y,
                            self.config.terminal_scroll_direction,
                        );
                        match self.terminal_mouse_policy(tab_scope) {
                            TerminalMousePolicy::Application(_) => {
                                for button in terminal_wheel_buttons(delta_x, delta_y) {
                                    self.send_terminal_mouse(
                                        tab_scope,
                                        cell,
                                        button,
                                        TerminalMouseEventKind::Press,
                                    );
                                }
                            }
                            TerminalMousePolicy::Local => {
                                let lines = terminal_local_scroll_lines(delta_y);
                                if lines != 0 {
                                    self.send_terminal(tab_scope, TerminalInput::Scroll(lines));
                                }
                            }
                        }
                    }
                }
            }
            PaneWorkspaceMessage::FlushMouseMotion(tab_id) => {
                self.flush_terminal_mouse_motion(TerminalTabScope {
                    workspace: scope,
                    tab_id,
                });
            }
            PaneWorkspaceMessage::AgentCanvas(agent_tab_id, message) => {
                if matches!(message, TerminalCanvasMessage::Pressed { .. }) {
                    self.workbench.terminal_find = None;
                }
                let agent_scope = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| {
                        let workspace_tab_id =
                            workspace.workspace_tab_id_for_agent(agent_tab_id)?;
                        (workspace.active_tab_id == Some(workspace_tab_id)).then_some(
                            AgentTabScope {
                                workspace: scope,
                                workspace_tab_id,
                                agent_tab_id,
                            },
                        )
                    });
                let Some(agent_scope) = agent_scope else {
                    return Task::none();
                };
                return self.handle_pty_canvas_message(PtyTabScope::Agent(agent_scope), message);
            }
            PaneWorkspaceMessage::FlushAgentMouseMotion(agent_tab_id) => {
                let agent_scope = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| {
                        Some(AgentTabScope {
                            workspace: scope,
                            workspace_tab_id: workspace.workspace_tab_id_for_agent(agent_tab_id)?,
                            agent_tab_id,
                        })
                    });
                if let Some(scope) = agent_scope {
                    self.flush_pty_mouse_motion(PtyTabScope::Agent(scope));
                }
            }
            PaneWorkspaceMessage::ResumeAgent(agent_tab_id) => {
                let Some(workspace_tab_id) = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| workspace.workspace_tab_id_for_agent(agent_tab_id))
                else {
                    return Task::none();
                };
                return self.request_agent_resume(AgentTabScope {
                    workspace: scope,
                    workspace_tab_id,
                    agent_tab_id,
                });
            }
        }
        Task::none()
    }

    pub(in crate::app) fn request_agent_new(
        &mut self,
        scope: PaneWorkspaceScope,
        provider: AgentProviderId,
    ) -> Task<Message> {
        if self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)
            .and_then(|project| project.general_at(scope))
            .is_none()
        {
            return Task::none();
        }
        let Some(adapter) = self.workbench.agent_providers.get(&provider) else {
            self.notify(
                format!("{provider} is not an installed Agent provider"),
                NotificationKind::Error,
            );
            return Task::none();
        };
        let descriptor = adapter.descriptor();
        if !descriptor.available() {
            self.notify(
                descriptor
                    .unavailable_reason
                    .unwrap_or_else(|| format!("{} is unavailable", descriptor.display_name)),
                NotificationKind::Error,
            );
            return Task::none();
        }
        let cwd = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)
            .and_then(|project| {
                project
                    .general_at(scope)
                    .and_then(|workspace| workspace.active_terminal_tab())
                    .map(|tab| tab.working_directory.clone())
                    .or_else(|| {
                        project
                            .active_terminal_tab_scope()
                            .and_then(|terminal_scope| {
                                project
                                    .general_at(terminal_scope.workspace)
                                    .and_then(|workspace| workspace.tab(terminal_scope.tab_id))
                                    .map(|tab| tab.working_directory.clone())
                            })
                    })
                    .or_else(|| Some(project.root().to_path_buf()))
            })
            .unwrap_or_else(|| {
                descriptor
                    .executable
                    .as_deref()
                    .unwrap_or(Path::new("/"))
                    .into()
            });
        let title = format!("New {}", descriptor.display_name);
        Task::perform(adapter.prepare_new(cwd), move |result| {
            Message::AgentNewPrepared(
                scope,
                provider,
                title,
                result.map_err(|error| error.to_string()),
            )
        })
    }

    pub(in crate::app) fn apply_agent_new_prepared(
        &mut self,
        scope: PaneWorkspaceScope,
        provider: AgentProviderId,
        title: String,
        result: Result<AgentLaunchSpec, String>,
    ) -> Task<Message> {
        let launch = match result {
            Ok(launch) => launch,
            Err(error) => {
                self.notify(error, NotificationKind::Error);
                return Task::none();
            }
        };
        if let Some(session) = launch.pending_session.as_ref()
            && let Some(existing) = self.workbench.live_agent_sessions.get(session).copied()
        {
            self.notify("That Agent session is already open", NotificationKind::Info);
            return self.focus_agent_scope(existing);
        }
        if self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)
            .and_then(|project| project.general_at(scope))
            .is_none()
        {
            return Task::none();
        }
        let scrollback = self.config.scrollback;
        let tab = match workspace::AgentTab::launch(provider, title, launch, scrollback) {
            Ok(tab) => tab,
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                return Task::none();
            }
        };
        let agent_tab_id = tab.id;
        let session = tab.session.clone();
        let Some(workspace) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == scope.project_id)
            .and_then(|project| project.general_at_mut(scope))
        else {
            return Task::none();
        };
        let workspace_tab_id = workspace.add_agent(tab);
        let agent_scope = AgentTabScope {
            workspace: scope,
            workspace_tab_id,
            agent_tab_id,
        };
        if let Some(session) = session {
            self.workbench
                .live_agent_sessions
                .insert(session, agent_scope);
        }
        self.transfer_agent_focus(agent_scope);
        self.resize_terminal_workspace(scope);
        self.mark_persistence();
        Task::batch([
            iced::widget::operation::snap_to_end(pane_tab_scroll_id(scope)),
            self.reveal_pane_workspace_tab(scope),
            self.request_agent_tab_repository_probe(agent_scope),
        ])
    }

    pub(in crate::app) fn request_agent_resume(&mut self, scope: AgentTabScope) -> Task<Message> {
        let Some(tab) = self.agent_tab(scope) else {
            return Task::none();
        };
        if tab.is_running() {
            return self.focus_agent_scope(scope);
        }
        let provider = tab.provider.clone();
        let expected_session = tab.session.clone();
        if let Some(session) = expected_session.as_ref()
            && let Some(existing) = self.workbench.live_agent_sessions.get(session).copied()
            && existing != scope
        {
            self.notify(
                "That Agent session is already running in another tab",
                NotificationKind::Info,
            );
            return self.focus_agent_scope(existing);
        }
        let Some(adapter) = self.workbench.agent_providers.get(&provider) else {
            self.notify(
                format!("{provider} is not an installed Agent provider"),
                NotificationKind::Error,
            );
            return Task::none();
        };
        let descriptor = adapter.descriptor();
        if !descriptor.available() {
            self.notify(
                descriptor
                    .unavailable_reason
                    .unwrap_or_else(|| format!("{} is unavailable", descriptor.display_name)),
                NotificationKind::Error,
            );
            return Task::none();
        }
        let title = tab.title.clone();
        let cwd = tab.cwd.clone();
        let prepared = if let Some(session) = expected_session.clone() {
            let record = self
                .workbench
                .projects
                .iter()
                .find(|project| project.id == scope.workspace.project_id)
                .and_then(|project| project.services.agent_sessions.session(&session))
                .cloned()
                .unwrap_or(AgentSessionRecord {
                    key: session,
                    title,
                    cwd,
                    model: None,
                    created_at_ms: None,
                    updated_at_ms: None,
                    archived: false,
                });
            adapter.prepare_resume(record)
        } else {
            adapter.prepare_new(cwd)
        };
        Task::perform(prepared, move |result| {
            Message::AgentResumePrepared(scope, expected_session, result)
        })
    }

    pub(in crate::app) fn apply_agent_resume_prepared(
        &mut self,
        scope: AgentTabScope,
        expected_session: Option<AgentSessionKey>,
        result: Result<AgentLaunchSpec, AgentProviderError>,
    ) -> Task<Message> {
        let launch = match result {
            Ok(launch) => launch,
            Err(AgentProviderError::SessionUnavailable(error)) => {
                if let Some(tab) = self.agent_tab_mut(scope)
                    && tab.session == expected_session
                {
                    tab.session = None;
                    self.mark_persistence();
                }
                if let Some(session) = expected_session {
                    self.workbench.live_agent_sessions.remove(&session);
                }
                self.notify(error, NotificationKind::Info);
                return Task::none();
            }
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                return Task::none();
            }
        };
        let Some(tab) = self.agent_tab(scope) else {
            return Task::none();
        };
        if tab.session != expected_session || tab.is_running() {
            return Task::none();
        }
        let resolved_session = launch
            .pending_session
            .clone()
            .or_else(|| expected_session.clone());
        if let Some(session) = resolved_session.as_ref()
            && let Some(existing) = self.workbench.live_agent_sessions.get(session).copied()
            && existing != scope
        {
            self.notify(
                "That Agent session is already running in another tab",
                NotificationKind::Info,
            );
            return self.focus_agent_scope(existing);
        }
        let scrollback = self.config.scrollback;
        let Some(tab) = self.agent_tab_mut(scope) else {
            return Task::none();
        };
        if let Err(error) = tab.resume(launch, scrollback) {
            self.notify(error.to_string(), NotificationKind::Error);
            return Task::none();
        }
        if tab.session.is_none() {
            tab.session = resolved_session.clone();
        }
        if let Some(session) = resolved_session {
            self.workbench.live_agent_sessions.insert(session, scope);
        }
        self.transfer_agent_focus(scope);
        self.resize_terminal_workspace(scope.workspace);
        self.mark_persistence();
        Task::batch([
            self.reveal_pane_workspace_tab(scope.workspace),
            self.request_agent_tab_repository_probe(scope),
        ])
    }

    pub(in crate::app) fn focus_agent_scope(&mut self, scope: AgentTabScope) -> Task<Message> {
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == scope.workspace.project_id)
        else {
            return Task::none();
        };
        let can_focus = self.workbench.projects[project_index]
            .general_at(scope.workspace)
            .and_then(|workspace| workspace.workspace_tab(scope.workspace_tab_id))
            .is_some_and(|entry| {
                entry
                    .content
                    .agent()
                    .is_some_and(|tab| tab.id == scope.agent_tab_id)
            });
        if !can_focus {
            return Task::none();
        }
        self.workbench.active_project = project_index;
        let project = &mut self.workbench.projects[project_index];
        project.workbench.active_pane = scope.workspace.pane_id;
        if let Some(workspace) = project.general_at_mut(scope.workspace) {
            workspace.select_workspace_tab(scope.workspace_tab_id);
            workspace.presentation.tab_navigator_open = false;
        }
        self.transfer_agent_focus(scope);
        self.refresh_shell_layout();
        self.resize_terminal_workspace(scope.workspace);
        self.mark_persistence();
        Task::batch([
            self.reveal_pane_workspace_tab(scope.workspace),
            self.request_agent_tab_repository_probe(scope),
        ])
    }

    pub(in crate::app) fn apply_scoped_terminal_event(
        &mut self,
        scope: TerminalTabScope,
        event: TerminalEvent,
    ) -> Task<Message> {
        let Some(tab) = self.terminal_tab_mut(scope) else {
            return Task::none();
        };
        if event == TerminalEvent::OutputReady
            && let Ok(mut engine) = tab.engine.lock()
        {
            engine.drain();
        }
        match event {
            TerminalEvent::DirectoryChanged(cwd) => {
                if let Some(tab) = self.terminal_tab_mut(scope) {
                    tab.working_directory = cwd;
                    self.mark_persistence();
                }
                return self.refresh_following_inspector_for_terminal(scope);
            }
            TerminalEvent::TitleChanged(title) => {
                if let Some(tab) = self.terminal_tab_mut(scope) {
                    tab.set_osc_title(title);
                }
            }
            TerminalEvent::CommandStarted(command) => {
                if let Some(tab) = self.terminal_tab_mut(scope) {
                    tab.command_started(command);
                }
            }
            TerminalEvent::OscCommandStarted(label) => {
                if let Some(tab) = self.terminal_tab_mut(scope) {
                    tab.osc_command_started(label);
                }
            }
            TerminalEvent::CommandFinished {
                osc,
                status,
                elapsed,
                output,
            } => {
                let background = !self.window.focused || !self.focus.is_terminal_tab(scope);
                let state = status.map(|status| {
                    if status == 0 {
                        workspace::Attention::Done
                    } else {
                        workspace::Attention::Failed
                    }
                });
                if let Some(tab) = self.terminal_tab_mut(scope) {
                    if osc {
                        tab.osc_command_finished();
                    } else {
                        tab.command_finished();
                    }
                    let activity = &mut tab.activity;
                    activity.outcome = status.map(|code| (code, elapsed));
                    activity.output = output;
                    activity.index = None;
                    if let Some(span) = output {
                        if activity.previous.len() >= 128 {
                            activity.previous.pop_front();
                        }
                        activity.previous.push_back(span);
                    }
                    if background {
                        activity.unread = state
                    }
                }
                if background
                    && elapsed >= Duration::from_secs(10)
                    && let Some(state) = state
                {
                    self.background_notice(state)
                }
            }
            TerminalEvent::Error(error) => {
                self.notify(error, NotificationKind::Error);
            }
            TerminalEvent::Exited(message) => {
                if let Some(tab) = self.terminal_tab_mut(scope) {
                    tab.mark_process_exited();
                }
                self.notify(message, NotificationKind::Error);
            }
            TerminalEvent::Bell => {
                if !self.window.focused || !self.focus.is_terminal_tab(scope) {
                    if let Some(tab) = self.terminal_tab_mut(scope) {
                        tab.activity.unread = Some(workspace::Attention::Bell);
                    }
                    self.background_notice(workspace::Attention::Bell);
                }
            }
            TerminalEvent::OutputReady => {}
        }
        Task::none()
    }

    pub(in crate::app) fn apply_scoped_agent_event(
        &mut self,
        scope: AgentTabScope,
        event: TerminalEvent,
    ) -> Task<Message> {
        let Some(tab) = self.agent_tab_mut(scope) else {
            return Task::none();
        };
        if event == TerminalEvent::OutputReady
            && let Some(runtime) = tab.running_runtime_mut()
            && let Ok(mut engine) = runtime.engine.lock()
        {
            engine.drain();
        }
        match event {
            TerminalEvent::DirectoryChanged(cwd) => {
                if let Some(tab) = self.agent_tab_mut(scope) {
                    tab.cwd = cwd.clone();
                    if let Some(runtime) = tab.running_runtime_mut() {
                        runtime.working_directory = cwd;
                    }
                    self.mark_persistence();
                }
            }
            TerminalEvent::TitleChanged(_)
            | TerminalEvent::OscCommandStarted(_)
            | TerminalEvent::CommandStarted(_)
            | TerminalEvent::CommandFinished { .. }
            | TerminalEvent::OutputReady => {}
            TerminalEvent::Bell => {
                if !self.window.focused || !self.focus.is_agent_tab(scope) {
                    if let Some(tab) = self.agent_tab_mut(scope) {
                        tab.unread = Some(workspace::Attention::Bell);
                    }
                    self.background_notice(workspace::Attention::Bell);
                }
            }
            TerminalEvent::Error(error) => {
                let session = if let Some(tab) = self.agent_tab_mut(scope) {
                    let session = tab.session.clone();
                    tab.mark_exited(None, Some(error.clone()));
                    session
                } else {
                    None
                };
                if let Some(session) = session {
                    self.workbench.live_agent_sessions.remove(&session);
                }
                self.mark_persistence();
                self.notify(error, NotificationKind::Error);
            }
            TerminalEvent::Exited(message) => {
                let confirmed_session = self.agent_session_from_exit_output(scope);
                let (session, provider, unresolved) = if let Some(tab) = self.agent_tab_mut(scope) {
                    if tab.session.is_none() {
                        tab.session = confirmed_session;
                    }
                    let session = tab.session.clone();
                    let provider = tab.provider.clone();
                    let unresolved = session.is_none();
                    tab.unread = Some(workspace::Attention::Done);
                    tab.mark_exited(None, Some(message));
                    (session, Some(provider), unresolved)
                } else {
                    (None, None, false)
                };
                if let Some(session) = session {
                    self.workbench.live_agent_sessions.remove(&session);
                }
                self.mark_persistence();
                if unresolved && let Some(provider) = provider {
                    return self.refresh_agent_provider(
                        scope.workspace.project_id,
                        provider,
                        true,
                        None,
                    );
                }
            }
        }
        Task::none()
    }

    fn agent_session_from_exit_output(&mut self, scope: AgentTabScope) -> Option<AgentSessionKey> {
        let (provider, cwd, output, not_before_ms) = {
            let tab = self.agent_tab_mut(scope)?;
            let provider = tab.provider.clone();
            let cwd = tab.cwd.clone();
            let not_before_ms = tab.session_discovery_started_at_ms();
            let runtime = tab.running_runtime_mut()?;
            let mut engine = runtime.engine.lock().ok()?;
            engine.drain();
            let output = engine.snapshot_shared().plain_text();
            (provider, cwd, output, not_before_ms)
        };
        self.workbench
            .agent_providers
            .get(&provider)?
            .session_from_exit_output(&output, &cwd, not_before_ms)
    }

    pub(in crate::app) fn terminal_tab_mut(
        &mut self,
        scope: TerminalTabScope,
    ) -> Option<&mut workspace::TerminalTab> {
        self.workbench
            .projects
            .iter_mut()
            .find(|project| project.id == scope.workspace.project_id)?
            .general_at_mut(scope.workspace)?
            .tab_mut(scope.tab_id)
    }

    pub(in crate::app) fn agent_tab_mut(
        &mut self,
        scope: AgentTabScope,
    ) -> Option<&mut workspace::AgentTab> {
        let entry = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == scope.workspace.project_id)?
            .general_at_mut(scope.workspace)?
            .workspace_tab_mut(scope.workspace_tab_id)?;
        let tab = entry.content.agent_mut()?;
        (tab.id == scope.agent_tab_id).then_some(tab)
    }

    pub(in crate::app) fn agent_tab(&self, scope: AgentTabScope) -> Option<&workspace::AgentTab> {
        let entry = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.workspace.project_id)?
            .general_at(scope.workspace)?
            .workspace_tab(scope.workspace_tab_id)?;
        let tab = entry.content.agent()?;
        (tab.id == scope.agent_tab_id).then_some(tab)
    }

    pub(in crate::app) fn pty_runtime(
        &self,
        scope: PtyTabScope,
    ) -> Option<&workspace::PtyTabRuntime> {
        match scope {
            PtyTabScope::Terminal(scope) => {
                let project = self
                    .workbench
                    .projects
                    .iter()
                    .find(|project| project.id == scope.workspace.project_id)?;
                Some(
                    &project
                        .general_at(scope.workspace)?
                        .tab(scope.tab_id)?
                        .runtime,
                )
            }
            PtyTabScope::Agent(scope) => self.agent_tab(scope)?.running_runtime(),
        }
    }

    fn pty_runtime_mut(&mut self, scope: PtyTabScope) -> Option<&mut workspace::PtyTabRuntime> {
        match scope {
            PtyTabScope::Terminal(scope) => Some(&mut self.terminal_tab_mut(scope)?.runtime),
            PtyTabScope::Agent(scope) => self.agent_tab_mut(scope)?.running_runtime_mut(),
        }
    }

    pub(in crate::app) fn release_synchronized_output_timeout(&self, scope: PtyTabScope) {
        if let Some(runtime) = self.pty_runtime(scope)
            && let Ok(mut engine) = runtime.engine.lock()
        {
            let _ = engine.snapshot_shared();
        }
    }

    fn pty_mouse_policy(&self, scope: PtyTabScope) -> TerminalMousePolicy {
        let Some(interaction) = self.pty_runtime(scope).and_then(|runtime| {
            runtime
                .engine
                .lock()
                .ok()
                .map(|engine| engine.interaction_snapshot())
        }) else {
            return TerminalMousePolicy::Local;
        };
        terminal_mouse_policy_for(
            interaction,
            self.config.terminal_mouse_bypass_modifier,
            self.workbench.keyboard_modifiers,
        )
    }

    pub(in crate::app) fn send_pty(&mut self, scope: PtyTabScope, input: TerminalInput) {
        match scope {
            PtyTabScope::Terminal(scope) => self.send_terminal(scope, input),
            PtyTabScope::Agent(scope) => self.send_agent(scope, input),
        }
    }

    fn activate_pty_hyperlink(&mut self, scope: PtyTabScope, id: ultra_terminal_core::HyperlinkId) {
        if !matches!(self.pty_mouse_policy(scope), TerminalMousePolicy::Local) {
            return;
        }
        let uri = self.pty_runtime(scope).and_then(|runtime| {
            runtime
                .engine
                .lock()
                .ok()
                .and_then(|engine| engine.hyperlink_uri(id))
        });
        let Some(uri) = uri else {
            return;
        };
        #[cfg(target_os = "macos")]
        let result = std::process::Command::new("open").arg(&uri).spawn();
        #[cfg(not(target_os = "macos"))]
        let result = std::process::Command::new("xdg-open").arg(&uri).spawn();
        if let Err(error) = result {
            self.notify(
                format!("Could not open terminal hyperlink: {error}"),
                NotificationKind::Error,
            );
        }
    }

    fn focus_pty(&mut self, scope: PtyTabScope) {
        match scope {
            PtyTabScope::Terminal(scope) => self.transfer_terminal_focus(scope),
            PtyTabScope::Agent(scope) => self.transfer_agent_focus(scope),
        }
    }

    fn send_pty_mouse(
        &mut self,
        scope: PtyTabScope,
        cell: TerminalCellPoint,
        button: TerminalMouseButton,
        kind: TerminalMouseEventKind,
    ) {
        if kind == TerminalMouseEventKind::Motion
            && let Some(runtime) = self.pty_runtime_mut(scope)
            && let Ok(engine) = runtime.engine.lock()
        {
            engine.performance_counters().record_motion_write();
        }
        self.send_pty(
            scope,
            TerminalInput::Mouse(mouse_event(
                cell,
                button,
                kind,
                terminal_modifiers(self.workbench.keyboard_modifiers),
            )),
        );
    }

    fn queue_pty_mouse_motion(
        &mut self,
        scope: PtyTabScope,
        cell: TerminalCellPoint,
        button: TerminalMouseButton,
    ) -> Task<Message> {
        let event = mouse_event(
            cell,
            button,
            TerminalMouseEventKind::Motion,
            terminal_modifiers(self.workbench.keyboard_modifiers),
        );
        let Some(runtime) = self.pty_runtime_mut(scope) else {
            return Task::none();
        };
        if let Ok(engine) = runtime.engine.lock() {
            engine.performance_counters().record_motion_message();
        }
        match runtime.view.queue_application_motion(event) {
            TerminalMotionQueueResult::Duplicate | TerminalMotionQueueResult::Pending => {
                return Task::none();
            }
            TerminalMotionQueueResult::ScheduleFlush => {}
        }
        Task::perform(
            async {
                tokio::time::sleep(Duration::from_millis(8)).await;
            },
            move |_| match scope {
                PtyTabScope::Terminal(scope) => Message::PaneWorkspaceScoped(
                    scope.workspace,
                    Box::new(PaneWorkspaceMessage::FlushMouseMotion(scope.tab_id)),
                ),
                PtyTabScope::Agent(scope) => Message::PaneWorkspaceScoped(
                    scope.workspace,
                    Box::new(PaneWorkspaceMessage::FlushAgentMouseMotion(
                        scope.agent_tab_id,
                    )),
                ),
            },
        )
    }

    fn flush_pty_mouse_motion(&mut self, scope: PtyTabScope) {
        let event = self
            .pty_runtime_mut(scope)
            .and_then(|runtime| runtime.view.flush_application_motion());
        if let Some(event) = event {
            if let Some(runtime) = self.pty_runtime_mut(scope)
                && let Ok(engine) = runtime.engine.lock()
            {
                engine.performance_counters().record_motion_write();
            }
            self.send_pty(scope, TerminalInput::Mouse(event));
        }
    }

    fn handle_pty_canvas_message(
        &mut self,
        scope: PtyTabScope,
        message: TerminalCanvasMessage,
    ) -> Task<Message> {
        match message {
            TerminalCanvasMessage::HyperlinkActivated(id) => {
                self.activate_pty_hyperlink(scope, id);
            }
            TerminalCanvasMessage::Pressed { button, cell } => {
                self.flush_pty_mouse_motion(scope);
                if let Some(runtime) = self.pty_runtime_mut(scope) {
                    runtime.view.last_application_motion = None;
                }
                let workspace = scope.workspace();
                if let Some(project) = self
                    .workbench
                    .projects
                    .iter_mut()
                    .find(|project| project.id == workspace.project_id)
                {
                    project.workbench.active_pane = workspace.pane_id;
                }
                self.focus_pty(scope);
                match self.pty_mouse_policy(scope) {
                    TerminalMousePolicy::Application(mode) => {
                        if let Some(runtime) = self.pty_runtime_mut(scope) {
                            runtime.view.selection = None;
                            runtime.view.pointer_capture = mode
                                .reports(mouse_event(
                                    cell,
                                    button,
                                    TerminalMouseEventKind::Release,
                                    TerminalModifiers::default(),
                                ))
                                .then_some(TerminalPointerCapture {
                                    button,
                                    last_cell: cell,
                                    kind: TerminalPointerCaptureKind::Application,
                                });
                        }
                        self.send_pty_mouse(scope, cell, button, TerminalMouseEventKind::Press);
                    }
                    TerminalMousePolicy::Local if button == TerminalMouseButton::Left => {
                        if let Some(runtime) = self.pty_runtime_mut(scope) {
                            runtime.begin_selection((cell.row, cell.col), (cell.row, cell.col));
                            runtime.view.pointer_capture = Some(TerminalPointerCapture {
                                button,
                                last_cell: cell,
                                kind: TerminalPointerCaptureKind::LocalSelection,
                            });
                        }
                    }
                    TerminalMousePolicy::Local => {}
                }
            }
            TerminalCanvasMessage::Moved { cell, inside } => {
                let capture = self
                    .pty_runtime_mut(scope)
                    .and_then(|runtime| runtime.view.pointer_capture);
                match capture {
                    Some(TerminalPointerCapture {
                        button,
                        kind: TerminalPointerCaptureKind::Application,
                        last_cell,
                    }) => {
                        if cell == last_cell {
                            return Task::none();
                        }
                        if let Some(runtime) = self.pty_runtime_mut(scope)
                            && let Some(capture) = &mut runtime.view.pointer_capture
                        {
                            capture.last_cell = cell;
                        }
                        return self.queue_pty_mouse_motion(scope, cell, button);
                    }
                    Some(TerminalPointerCapture {
                        kind: TerminalPointerCaptureKind::LocalSelection,
                        ..
                    }) => {
                        if let Some(runtime) = self.pty_runtime_mut(scope) {
                            runtime.extend_selection(cell.row, cell.col);
                            if let Some(capture) = &mut runtime.view.pointer_capture {
                                capture.last_cell = cell;
                            }
                        }
                    }
                    None if inside
                        && matches!(
                            self.pty_mouse_policy(scope),
                            TerminalMousePolicy::Application(TerminalMouseMode::AnyMotion)
                        ) =>
                    {
                        return self.queue_pty_mouse_motion(scope, cell, TerminalMouseButton::None);
                    }
                    None => {}
                }
            }
            TerminalCanvasMessage::Released { button, cell } => {
                self.flush_pty_mouse_motion(scope);
                let capture = self
                    .pty_runtime_mut(scope)
                    .and_then(|runtime| runtime.view.pointer_capture.take());
                match capture {
                    Some(capture) if capture.kind == TerminalPointerCaptureKind::Application => {
                        self.send_pty_mouse(
                            scope,
                            cell.unwrap_or(capture.last_cell),
                            capture.button,
                            TerminalMouseEventKind::Release,
                        );
                    }
                    Some(capture) if capture.kind == TerminalPointerCaptureKind::LocalSelection => {
                        if let Some(runtime) = self.pty_runtime_mut(scope)
                            && runtime
                                .view
                                .selection
                                .is_some_and(|selection| selection.start == selection.end)
                        {
                            runtime.view.selection = None;
                        }
                    }
                    Some(_) | None => {
                        let _ = button;
                    }
                }
            }
            TerminalCanvasMessage::Wheel {
                delta_x,
                delta_y,
                cell,
            } => {
                self.flush_pty_mouse_motion(scope);
                let (delta_x, delta_y) = normalize_terminal_scroll_delta(
                    delta_x,
                    delta_y,
                    self.config.terminal_scroll_direction,
                );
                match self.pty_mouse_policy(scope) {
                    TerminalMousePolicy::Application(_) => {
                        for button in terminal_wheel_buttons(delta_x, delta_y) {
                            self.send_pty_mouse(scope, cell, button, TerminalMouseEventKind::Press);
                        }
                    }
                    TerminalMousePolicy::Local => {
                        let lines = terminal_local_scroll_lines(delta_y);
                        if lines != 0 {
                            self.send_pty(scope, TerminalInput::Scroll(lines));
                        }
                    }
                }
            }
        }
        Task::none()
    }

    pub(in crate::app) fn transfer_focus(&mut self, address: FocusAddress) {
        let previous_pty = self.focused_pty_scope();
        let previous_editor = self.focus.editor_scope();
        let next_editor = if address.target == FocusTarget::Editor {
            let pane = address.scope;
            match (pane, address.editor_view_id) {
                (Some(pane), Some(view_id)) => Some(EditorViewScope {
                    project_id: pane.project_id,
                    pane_id: pane.pane_id,
                    view_id,
                }),
                _ => None,
            }
        } else {
            None
        };
        if previous_editor != next_editor
            && let Some(scope) = previous_editor
            && let Some(project) = self
                .workbench
                .projects
                .iter_mut()
                .find(|project| project.id == scope.project_id)
            && let Some(view) = project.editor_view_mut_at(scope)
        {
            view.surface.lose_focus();
        }
        self.focus.set_address(address);
        if let Some(scope) = next_editor
            && let Some(project) = self
                .workbench
                .projects
                .iter_mut()
                .find(|project| project.id == scope.project_id)
            && let Some(view) = project.editor_view_mut_at(scope)
        {
            view.surface.gain_focus();
        }
        let next_pty = self.focused_pty_scope();
        if previous_pty != next_pty {
            if let Some(scope) = previous_pty {
                self.send_pty(scope, TerminalInput::Focus(false));
            }
            if self.window.focused
                && let Some(scope) = next_pty
            {
                self.send_pty(scope, TerminalInput::Focus(true));
            }
        }
    }

    // Stack operations determine the new address. Replay that transition through
    // the same editor and PTY handoff used for a direct tab change.
    fn change_overlay_focus(&mut self, change: impl FnOnce(&mut FocusController)) -> FocusAddress {
        let previous = self.focus.address();
        change(&mut self.focus);
        let next = self.focus.address();
        if next != previous {
            self.focus.set_address(previous);
            self.transfer_focus(next);
        }
        next
    }

    pub(in crate::app) fn capture_focus_target(&mut self, target: FocusTarget) {
        self.change_overlay_focus(|focus| focus.capture(target));
    }

    pub(in crate::app) fn capture_inspector_focus_target(
        &mut self,
        target: FocusTarget,
        scope: InspectorWorkspaceScope,
    ) {
        self.change_overlay_focus(|focus| focus.capture_inspector(target, scope));
    }

    pub(in crate::app) fn dismiss_focus_target(&mut self, target: FocusTarget) -> FocusAddress {
        self.change_overlay_focus(|focus| {
            focus.dismiss(target);
        })
    }

    pub(in crate::app) fn focused_pty_scope(&self) -> Option<PtyTabScope> {
        self.focused_terminal_tab_scope()
            .map(PtyTabScope::Terminal)
            .or_else(|| self.focused_agent_tab_scope().map(PtyTabScope::Agent))
    }

    pub(in crate::app) fn transfer_terminal_focus(&mut self, scope: TerminalTabScope) {
        self.transfer_focus(FocusAddress {
            target: FocusTarget::Terminal,
            scope: Some(PaneScope {
                project_id: scope.workspace.project_id,
                pane_id: scope.workspace.pane_id,
            }),
            inspector_instance_id: None,
            terminal_tab_id: Some(scope.tab_id),
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        });
    }

    pub(in crate::app) fn transfer_agent_focus(&mut self, scope: AgentTabScope) {
        let session = self.agent_tab(scope).and_then(|tab| tab.session.clone());
        if let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == scope.workspace.project_id)
        {
            let inspector_scope = project.inspector_scope();
            if let Some(inspector) = project.inspector_at_mut(inspector_scope) {
                inspector.agent_sessions.selected_target = Some(AgentSessionTarget::Open(scope));
                inspector.agent_sessions.selected_session = session;
            }
        }
        self.transfer_focus(FocusAddress {
            target: FocusTarget::Agent,
            scope: Some(scope.workspace.into()),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: Some(scope.agent_tab_id),
            editor_view_id: None,
            preview_view_id: None,
        });
    }

    pub(in crate::app) fn transfer_editor_focus(&mut self, scope: EditorViewScope) {
        // Rendered documents own the tab without giving a hidden editor a caret.
        let project = self.active_project();
        let rendered = project
            .editor_view_at(scope)
            .is_some_and(|(view, document)| {
                document.supports_markdown_preview()
                    && view.markdown_presentation == MarkdownPresentation::Preview
            });
        let inspector = project.inspector_scope();
        let (target, inspector_instance_id) = if !rendered {
            (FocusTarget::Editor, None)
        } else if scope.pane_id == inspector.pane_id {
            (FocusTarget::Inspector, Some(inspector.instance_id))
        } else {
            (FocusTarget::Pane, None)
        };
        self.transfer_focus(FocusAddress {
            target,
            scope: Some(scope.into()),
            inspector_instance_id,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: Some(scope.view_id),
            preview_view_id: None,
        });
    }

    pub(in crate::app) fn transfer_preview_focus(
        &mut self,
        scope: PaneWorkspaceScope,
        view_id: PreviewViewId,
    ) {
        self.transfer_focus(FocusAddress {
            target: FocusTarget::Preview,
            scope: Some(scope.into()),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: Some(view_id),
        });
    }

    pub(in crate::app) fn transfer_preview_location_focus(
        &mut self,
        view_id: PreviewViewId,
    ) -> bool {
        let general_scope = {
            self.active_project()
                .general_workspaces()
                .find_map(|(scope, workspace)| {
                    workspace
                        .workspace_tab_id_for_preview(view_id)
                        .is_some()
                        .then_some(scope)
                })
        };
        if let Some(scope) = general_scope {
            self.transfer_focus(FocusAddress {
                target: FocusTarget::PreviewLocation,
                scope: Some(scope.into()),
                inspector_instance_id: None,
                terminal_tab_id: None,
                agent_tab_id: None,
                editor_view_id: None,
                preview_view_id: Some(view_id),
            });
            return true;
        }

        let scope = self.active_project().inspector_scope();
        if self
            .active_project()
            .inspector_at(scope)
            .is_some_and(|inspector| inspector.previews.views.contains(&view_id))
        {
            self.transfer_focus(FocusAddress {
                target: FocusTarget::PreviewLocation,
                scope: Some(scope.into()),
                inspector_instance_id: Some(scope.instance_id),
                terminal_tab_id: None,
                agent_tab_id: None,
                editor_view_id: None,
                preview_view_id: Some(view_id),
            });
            return true;
        }
        false
    }

    pub(in crate::app) fn focus_inspector_content(&mut self, scope: InspectorWorkspaceScope) {
        let project = self.active_project();
        let Some(inspector) = project.inspector_at(scope) else {
            return;
        };
        match inspector.mode {
            InspectorMode::Files | InspectorMode::SkillsHooks | InspectorMode::Mcp => {
                if let Some(editor) = inspector
                    .files
                    .active_shared_editor_view
                    .and_then(|id| project.editor_view_scope(id))
                {
                    return self.transfer_editor_focus(editor);
                }
            }
            InspectorMode::Preview if inspector.previews.active.is_some() => {
                return self.transfer_inspector_focus(FocusTarget::Preview, scope);
            }
            _ => {}
        }
        self.transfer_inspector_focus(FocusTarget::Inspector, scope);
    }

    pub(in crate::app) fn focus_visible_general_tab(&mut self) {
        let project = self.active_project();
        let scope = project
            .pane_workspace_scope(project.workbench.active_pane)
            .unwrap_or_else(|| project.primary_pane_scope());
        let target = project
            .general_at(scope)
            .and_then(|workspace| workspace.active_workspace_tab())
            .map(|entry| PaneFocusTarget::from_tab(scope, entry));
        self.active_project_mut().workbench.active_pane = scope.pane_id;
        match target {
            Some(PaneFocusTarget::Terminal(tab)) => self.transfer_terminal_focus(tab),
            Some(PaneFocusTarget::Agent(tab)) => self.transfer_agent_focus(tab),
            Some(PaneFocusTarget::Editor(view)) => self.transfer_editor_focus(view),
            Some(PaneFocusTarget::Preview(pane, view)) => self.transfer_preview_focus(pane, view),
            None => self.transfer_pane_focus(scope.into()),
        }
    }

    pub(in crate::app) fn transfer_pane_focus(&mut self, scope: PaneScope) {
        self.transfer_focus(FocusAddress {
            target: FocusTarget::Pane,
            scope: Some(scope),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        });
    }

    pub(in crate::app) fn focus_routed_utility(&mut self) {
        let scope = self.routed_inspector_scope();
        if !self
            .focus
            .is_inspector_target(FocusTarget::InspectorUtility, scope)
        {
            self.transfer_inspector_focus(FocusTarget::InspectorUtility, scope);
        }
    }

    pub(in crate::app) fn transfer_inspector_focus(
        &mut self,
        target: FocusTarget,
        scope: InspectorWorkspaceScope,
    ) {
        let preview_view_id = (target == FocusTarget::Preview)
            .then(|| {
                self.active_project()
                    .inspector_at(scope)
                    .and_then(|inspector| inspector.previews.active)
            })
            .flatten();
        self.transfer_focus(FocusAddress {
            target,
            scope: Some(scope.into()),
            inspector_instance_id: Some(scope.instance_id),
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id,
        });
    }

    pub(in crate::app) fn active_project(&self) -> &Project {
        &self.workbench.projects[self.workbench.active_project]
    }

    pub(in crate::app) fn active_project_mut(&mut self) -> &mut Project {
        &mut self.workbench.projects[self.workbench.active_project]
    }

    pub(in crate::app) fn routed_inspector_scope(&self) -> InspectorWorkspaceScope {
        self.focus
            .dispatch_inspector_scope()
            .filter(|scope| scope.project_id == self.active_project().id)
            .unwrap_or_else(|| self.active_project().inspector_scope())
    }

    pub(in crate::app) fn routed_inspector(&self) -> &InspectorWorkspace {
        let scope = self.routed_inspector_scope();
        self.active_project()
            .inspector_at(scope)
            .expect("routed Inspector scope must remain live")
    }

    pub(in crate::app) fn routed_inspector_mut(&mut self) -> &mut InspectorWorkspace {
        let scope = self.routed_inspector_scope();
        self.active_project_mut()
            .inspector_at_mut(scope)
            .expect("routed Inspector scope must remain live")
    }

    pub(in crate::app) fn focused_terminal_tab_scope(&self) -> Option<TerminalTabScope> {
        let address = self.focus.address();
        if address.target != FocusTarget::Terminal {
            return None;
        }
        let pane = address.scope?;
        let scope = TerminalTabScope {
            workspace: PaneWorkspaceScope {
                project_id: pane.project_id,
                pane_id: pane.pane_id,
            },
            tab_id: address.terminal_tab_id?,
        };
        (scope.workspace.project_id == self.active_project().id
            && self
                .active_project()
                .general_at(scope.workspace)?
                .tab(scope.tab_id)
                .is_some())
        .then_some(scope)
    }

    pub(in crate::app) fn focused_agent_tab_scope(&self) -> Option<AgentTabScope> {
        let address = self.focus.address();
        if address.target != FocusTarget::Agent {
            return None;
        }
        let pane = address.scope?;
        let workspace = PaneWorkspaceScope {
            project_id: pane.project_id,
            pane_id: pane.pane_id,
        };
        let agent_tab_id = address.agent_tab_id?;
        let project = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == workspace.project_id)?;
        let pane = project.general_at(workspace)?;
        let workspace_tab_id = pane.workspace_tab_id_for_agent(agent_tab_id)?;
        let scope = AgentTabScope {
            workspace,
            workspace_tab_id,
            agent_tab_id,
        };
        self.agent_tab(scope)?.is_running().then_some(scope)
    }

    pub(in crate::app) fn agent_interaction(
        &self,
        scope: AgentTabScope,
    ) -> Option<ultra_terminal_core::TerminalInteractionSnapshot> {
        self.agent_tab(scope)?
            .running_runtime()?
            .engine
            .lock()
            .ok()
            .map(|engine| engine.interaction_snapshot())
    }

    pub(in crate::app) fn send_agent(&mut self, scope: AgentTabScope, input: TerminalInput) {
        let result = self
            .agent_tab(scope)
            .and_then(workspace::AgentTab::running_runtime)
            .map(|runtime| {
                runtime
                    .engine
                    .lock()
                    .expect("Agent PTY engine lock")
                    .send(input)
            });
        if let Some(Err(error)) = result {
            let session = self.agent_tab(scope).and_then(|tab| tab.session.clone());
            if let Some(tab) = self.agent_tab_mut(scope) {
                tab.mark_exited(None, Some(format!("Agent process exited: {}", error)));
            }
            if let Some(session) = session {
                self.workbench.live_agent_sessions.remove(&session);
            }
            self.mark_persistence();
        }
    }

    pub(in crate::app) fn resolved_primary_pane_scope(&self) -> PaneWorkspaceScope {
        self.focused_terminal_tab_scope()
            .map(|scope| scope.workspace)
            .or_else(|| {
                self.active_project()
                    .pane_workspace_scope(self.active_project().workbench.active_pane)
            })
            .unwrap_or_else(|| self.active_project().primary_pane_scope())
    }

    pub(in crate::app) fn resolved_terminal_tab_scope(&self) -> Option<TerminalTabScope> {
        self.focused_terminal_tab_scope()
            .or_else(|| self.active_project().active_terminal_tab_scope())
    }

    pub(in crate::app) fn terminal_snapshot(
        &self,
        scope: TerminalTabScope,
    ) -> Option<TerminalSnapshot> {
        self.workbench
            .projects
            .iter()
            .find(|project| project.id == scope.workspace.project_id)?
            .general_at(scope.workspace)?
            .tab(scope.tab_id)?
            .engine
            .lock()
            .ok()
            .map(|engine| engine.snapshot())
    }

    pub(in crate::app) fn agent_snapshot(&self, scope: AgentTabScope) -> Option<TerminalSnapshot> {
        self.agent_tab(scope)?
            .running_runtime()?
            .engine
            .lock()
            .ok()
            .map(|engine| engine.snapshot())
    }

    pub(in crate::app) fn terminal_mouse_policy(
        &self,
        scope: TerminalTabScope,
    ) -> TerminalMousePolicy {
        let Some(interaction) = self.terminal_interaction(scope) else {
            return TerminalMousePolicy::Local;
        };
        terminal_mouse_policy_for(
            interaction,
            self.config.terminal_mouse_bypass_modifier,
            self.workbench.keyboard_modifiers,
        )
    }

    pub(in crate::app) fn terminal_interaction(
        &self,
        scope: TerminalTabScope,
    ) -> Option<ultra_terminal_core::TerminalInteractionSnapshot> {
        self.workbench
            .projects
            .iter()
            .find(|project| project.id == scope.workspace.project_id)
            .and_then(|project| project.general_at(scope.workspace))
            .and_then(|workspace| workspace.tab(scope.tab_id))
            .and_then(|tab| {
                tab.engine
                    .lock()
                    .ok()
                    .map(|engine| engine.interaction_snapshot())
            })
    }

    pub(in crate::app) fn send_terminal_mouse(
        &mut self,
        scope: TerminalTabScope,
        cell: TerminalCellPoint,
        button: TerminalMouseButton,
        kind: TerminalMouseEventKind,
    ) {
        if kind == TerminalMouseEventKind::Motion
            && let Some(tab) = self.terminal_tab_mut(scope)
            && let Ok(engine) = tab.engine.lock()
        {
            engine.performance_counters().record_motion_write();
        }
        let event = ScopedTerminalMouseEvent {
            scope,
            event: mouse_event(
                cell,
                button,
                kind,
                terminal_modifiers(self.workbench.keyboard_modifiers),
            ),
        };
        self.route_terminal_mouse(event);
    }

    pub(in crate::app) fn queue_terminal_mouse_motion(
        &mut self,
        scope: TerminalTabScope,
        cell: TerminalCellPoint,
        button: TerminalMouseButton,
    ) -> Task<Message> {
        let event = mouse_event(
            cell,
            button,
            TerminalMouseEventKind::Motion,
            terminal_modifiers(self.workbench.keyboard_modifiers),
        );
        let Some(tab) = self.terminal_tab_mut(scope) else {
            return Task::none();
        };
        if let Ok(engine) = tab.engine.lock() {
            engine.performance_counters().record_motion_message();
        }
        match tab.view.queue_application_motion(event) {
            TerminalMotionQueueResult::Duplicate | TerminalMotionQueueResult::Pending => {
                return Task::none();
            }
            TerminalMotionQueueResult::ScheduleFlush => {}
        }
        Task::perform(
            async {
                tokio::time::sleep(Duration::from_millis(8)).await;
            },
            move |_| {
                Message::PaneWorkspaceScoped(
                    scope.workspace,
                    Box::new(PaneWorkspaceMessage::FlushMouseMotion(scope.tab_id)),
                )
            },
        )
    }

    pub(in crate::app) fn flush_terminal_mouse_motion(&mut self, scope: TerminalTabScope) {
        let event = {
            let Some(tab) = self.terminal_tab_mut(scope) else {
                return;
            };
            tab.view.flush_application_motion()
        };
        if let Some(event) = event {
            self.route_coalesced_terminal_mouse(scope, event);
        }
    }

    pub(in crate::app) fn route_coalesced_terminal_mouse(
        &mut self,
        scope: TerminalTabScope,
        event: TerminalMouseEvent,
    ) {
        if let Some(tab) = self.terminal_tab_mut(scope)
            && let Ok(engine) = tab.engine.lock()
        {
            engine.performance_counters().record_motion_write();
        }
        self.route_terminal_mouse(ScopedTerminalMouseEvent { scope, event });
    }

    pub(in crate::app) fn route_terminal_mouse(&mut self, event: ScopedTerminalMouseEvent) {
        self.send_terminal(event.scope, TerminalInput::Mouse(event.event));
    }

    pub(in crate::app) fn cancel_terminal_pointer_captures_in_workspace(
        &mut self,
        workspace_scope: PaneWorkspaceScope,
    ) {
        let (motions, captures) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == workspace_scope.project_id)
            .and_then(|project| project.general_at_mut(workspace_scope))
            .map(|workspace| {
                let mut motions = Vec::new();
                let mut captures = Vec::new();
                for tab in workspace.terminal_tabs_mut() {
                    let scope = TerminalTabScope {
                        workspace: workspace_scope,
                        tab_id: tab.id,
                    };
                    if let Some(event) = tab.view.flush_application_motion() {
                        motions.push((scope, event));
                    }
                    tab.view.reset_application_motion();
                    if let Some(capture) = tab.view.pointer_capture.take() {
                        captures.push((scope, capture));
                    }
                }
                (motions, captures)
            })
            .unwrap_or_default();
        for (scope, event) in motions {
            self.route_coalesced_terminal_mouse(scope, event);
        }
        self.release_application_captures(captures);
    }

    pub(in crate::app) fn cancel_terminal_pointer_captures(&mut self) {
        let mut motions = Vec::new();
        let mut captures = Vec::new();
        for project in &mut self.workbench.projects {
            for (workspace_scope, workspace) in project.general_workspaces_mut() {
                for tab in workspace.terminal_tabs_mut() {
                    let scope = TerminalTabScope {
                        workspace: workspace_scope,
                        tab_id: tab.id,
                    };
                    if let Some(event) = tab.view.flush_application_motion() {
                        motions.push((scope, event));
                    }
                    tab.view.reset_application_motion();
                    if let Some(capture) = tab.view.pointer_capture.take() {
                        captures.push((scope, capture));
                    }
                }
            }
        }
        for (scope, event) in motions {
            self.route_coalesced_terminal_mouse(scope, event);
        }
        self.release_application_captures(captures);
    }

    pub(in crate::app) fn release_application_captures(
        &mut self,
        captures: Vec<(TerminalTabScope, TerminalPointerCapture)>,
    ) {
        for (scope, capture) in captures {
            if capture.kind == TerminalPointerCaptureKind::Application {
                self.send_terminal_mouse(
                    scope,
                    capture.last_cell,
                    capture.button,
                    TerminalMouseEventKind::Release,
                );
            }
        }
    }

    pub(in crate::app) fn send_terminal(&mut self, scope: TerminalTabScope, input: TerminalInput) {
        let result = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.workspace.project_id)
            .and_then(|project| project.general_at(scope.workspace))
            .and_then(|workspace| workspace.tab(scope.tab_id))
            .map(|tab| tab.engine.lock().expect("terminal engine lock").send(input));
        if let Some(Err(error)) = result {
            self.notify(error.to_string(), NotificationKind::Error);
        }
    }

    pub(in crate::app) fn resize_visible_general_workspaces(&mut self) {
        let project_id = self.active_project().id;
        let Some(grid) = self.workbench.grids.get(&project_id) else {
            return;
        };
        let scopes = self
            .active_project()
            .general_workspaces()
            .filter_map(|(scope, _)| grid.contains(scope.pane_id).then_some(scope))
            .collect::<Vec<_>>();
        for scope in scopes {
            self.resize_terminal_workspace(scope);
        }
    }

    pub(in crate::app) fn split_general_pane_from(
        &mut self,
        source: PaneWorkspaceScope,
        axis: SplitAxis,
    ) -> Task<Message> {
        if source.project_id != self.active_project().id
            || self.active_project().general_at(source).is_none()
        {
            return Task::none();
        }
        if let Some(workspace) = self.active_project_mut().general_at_mut(source) {
            workspace.presentation.tab_navigator_open = false;
        }
        let config = self.config.clone();
        let mut next_tab_id = self.workbench.next_tab_id;
        let result = self.active_project_mut().split_general_pane(
            source,
            axis,
            SplitPlacement::After,
            &mut next_tab_id,
            &config,
        );
        match result {
            Ok(target) => {
                self.workbench.next_tab_id = next_tab_id;
                self.sync_workspace_grids();
                let tab_id = self
                    .active_project()
                    .general_at(target)
                    .and_then(|workspace| workspace.active_terminal_tab())
                    .map(|tab| tab.id)
                    .expect("a new general pane must begin with a terminal");
                let terminal = TerminalTabScope {
                    workspace: target,
                    tab_id,
                };
                self.transfer_terminal_focus(terminal);
                self.resize_visible_general_workspaces();
                self.mark_persistence();
                Task::batch([
                    self.reveal_pane_workspace_tab(target),
                    self.refresh_following_inspector_for_terminal(terminal),
                ])
            }
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                Task::none()
            }
        }
    }

    pub(in crate::app) fn request_general_pane_close(
        &mut self,
        source: PaneWorkspaceScope,
    ) -> Task<Message> {
        if source.project_id != self.active_project().id
            || self.active_project().general_workspaces().count() <= 1
        {
            return Task::none();
        }
        if let Some(workspace) = self.active_project_mut().general_at_mut(source) {
            workspace.presentation.tab_navigator_open = false;
        }
        let frame = self.workbench_frame_plan(self.window.last_reported_size);
        let project_id = self.active_project().id;
        let general_panes = self
            .active_project()
            .workbench
            .general_pane_ids()
            .collect::<HashSet<_>>();
        let Some(grid) = self.workbench.grids.get(&project_id) else {
            return Task::none();
        };
        let plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let Some(target_id) =
            plan.nearest_adjacent_pane(source.pane_id, |pane_id| general_panes.contains(&pane_id))
        else {
            return Task::none();
        };
        let Some(risk) = self.active_project().pane_close_risk(source) else {
            return Task::none();
        };
        self.workbench.pending_pane_close = Some(PendingPaneClose {
            source,
            target: PaneWorkspaceScope {
                project_id: source.project_id,
                pane_id: target_id,
            },
            risk,
        });
        if self
            .active_project()
            .general_at(source)
            .is_some_and(|workspace| workspace.tabs.is_empty())
        {
            return self.close_pending_pane_contents(false);
        }
        self.capture_focus_target(FocusTarget::Dialog);
        Task::none()
    }

    pub(in crate::app) fn begin_general_tab_drag(
        &mut self,
        source: PaneWorkspaceScope,
        tab_id: WorkspaceTabId,
    ) {
        if source.project_id != self.active_project().id {
            return;
        }
        let Some(tab) = self
            .pane_tab_presentations(source)
            .into_iter()
            .find(|tab| tab.id == tab_id)
        else {
            return;
        };
        let source = PaneTabDragSource::General {
            pane: source,
            tab_id,
        };
        self.workbench.pane_tab_drag = Some(PaneTabDrag {
            source,
            kind: tab.kind,
            width: crate::ui::controls::resolved_tab_width(
                &tab.label,
                primitives::TabLevel::Workspace,
                tab.dirty,
            ),
            label: tab.label,
            dirty: tab.dirty,
            origin: self
                .workbench
                .pane_tab_pointer
                .filter(|(candidate, _)| *candidate == source)
                .map(|(_, position)| position),
            position: None,
            dragging: false,
            target: None,
        });
    }

    pub(in crate::app) fn record_general_tab_pointer(
        &mut self,
        scope: PaneWorkspaceScope,
        tab_id: WorkspaceTabId,
        local: Point,
    ) {
        let frame = self.workbench_frame_plan(self.window.last_reported_size);
        let Some(grid) = self.workbench.grids.get(&scope.project_id) else {
            return;
        };
        let plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let Some(region) = plan.pane(scope.pane_id) else {
            return;
        };
        let tabs = self.pane_tab_presentations(scope);
        let Some(index) = tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        let preceding_width = tabs
            .iter()
            .take(index)
            .map(|tab| {
                crate::ui::controls::resolved_tab_width(
                    &tab.label,
                    primitives::TabLevel::Workspace,
                    tab.dirty,
                )
            })
            .sum::<f32>()
            + Metrics::TAB_GAP * index as f32;
        let is_first_top = region.header_placement == PaneHeaderPlacement::NativeTopEdge
            && plan
                .top_edge_panes()
                .next()
                .is_some_and(|pane| pane.pane_id == region.pane_id);
        let leading = if is_first_top {
            frame.layout.top_chrome_leading_reservation
        } else {
            0.0
        };
        let offset = self
            .workbench
            .pane_tab_viewport_offsets
            .get(&scope)
            .copied()
            .unwrap_or(0.0);
        self.workbench.pane_tab_pointer = Some((
            PaneTabDragSource::General {
                pane: scope,
                tab_id,
            },
            Point::new(
                region.frame.header.x
                    + leading
                    + Metrics::TAB_STRIP_LEADING_INSET
                    + preceding_width
                    - offset
                    + local.x,
                region.frame.header.y + local.y,
            ),
        ));
    }

    pub(in crate::app) fn begin_inspector_editor_tab_drag(
        &mut self,
        inspector: InspectorWorkspaceScope,
        view_id: EditorViewId,
    ) {
        if inspector.project_id != self.active_project().id {
            return;
        }
        let Some((_, document)) = self.active_project().editor_view_at(EditorViewScope {
            project_id: inspector.project_id,
            pane_id: inspector.pane_id,
            view_id,
        }) else {
            return;
        };
        let source = PaneTabDragSource::InspectorEditor { inspector, view_id };
        let label = document.file_name().to_owned();
        let dirty = document.is_modified();
        self.workbench.pane_tab_drag = Some(PaneTabDrag {
            source,
            kind: PaneTabKind::File,
            width: crate::ui::controls::resolved_tab_width(
                &label,
                primitives::TabLevel::Content,
                dirty,
            ),
            label,
            dirty,
            origin: self
                .workbench
                .pane_tab_pointer
                .filter(|(candidate, _)| *candidate == source)
                .map(|(_, position)| position),
            position: None,
            dragging: false,
            target: None,
        });
    }

    pub(in crate::app) fn record_inspector_editor_tab_pointer(
        &mut self,
        inspector: InspectorWorkspaceScope,
        view_id: EditorViewId,
        local: Point,
    ) {
        let frame = self.workbench_frame_plan(self.window.last_reported_size);
        let Some(grid) = self.workbench.grids.get(&inspector.project_id) else {
            return;
        };
        let plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let Some(region) = plan.pane(inspector.pane_id) else {
            return;
        };
        let Some(state) = self
            .active_project()
            .inspector_at(inspector)
            .map(|workspace| &workspace.files)
        else {
            return;
        };
        let Some(index) = state
            .shared_editor_views
            .iter()
            .position(|candidate| *candidate == view_id)
        else {
            return;
        };
        let preceding_width = state
            .shared_editor_views
            .iter()
            .take(index)
            .filter_map(|candidate| {
                self.active_project()
                    .editor_view_scope(*candidate)
                    .and_then(|scope| self.active_project().editor_view_at(scope))
                    .map(|(_, document)| {
                        crate::ui::controls::resolved_tab_width(
                            document.file_name(),
                            primitives::TabLevel::Content,
                            document.is_modified(),
                        )
                    })
            })
            .sum::<f32>()
            + Metrics::TAB_GAP * index as f32;
        let offset = self
            .workbench
            .inspector_tab_viewport_offsets
            .get(&inspector)
            .copied()
            .unwrap_or(0.0);
        self.workbench.pane_tab_pointer = Some((
            PaneTabDragSource::InspectorEditor { inspector, view_id },
            Point::new(
                region.frame.header.x + Metrics::TAB_STRIP_LEADING_INSET + preceding_width - offset
                    + local.x,
                region.frame.header.y + local.y,
            ),
        ));
    }

    pub(in crate::app) fn begin_inspector_preview_tab_drag(
        &mut self,
        inspector: InspectorWorkspaceScope,
        view_id: PreviewViewId,
    ) {
        if inspector.project_id != self.active_project().id
            || !self
                .active_project()
                .inspector_at(inspector)
                .is_some_and(|workspace| workspace.previews.views.contains(&view_id))
        {
            return;
        }
        let Some(preview) = self.active_project().services.previews.get(view_id) else {
            return;
        };
        let source = PaneTabDragSource::InspectorPreview { inspector, view_id };
        self.workbench.pane_tab_drag = Some(PaneTabDrag {
            source,
            kind: PaneTabKind::Preview,
            width: crate::ui::controls::resolved_tab_width(
                &preview.title,
                primitives::TabLevel::Content,
                false,
            ),
            label: preview.title.clone(),
            dirty: false,
            origin: self
                .workbench
                .pane_tab_pointer
                .filter(|(candidate, _)| *candidate == source)
                .map(|(_, position)| position),
            position: None,
            dragging: false,
            target: None,
        });
    }

    pub(in crate::app) fn record_inspector_preview_tab_pointer(
        &mut self,
        inspector: InspectorWorkspaceScope,
        view_id: PreviewViewId,
        local: Point,
    ) {
        let frame = self.workbench_frame_plan(self.window.last_reported_size);
        let Some(grid) = self.workbench.grids.get(&inspector.project_id) else {
            return;
        };
        let plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let Some(region) = plan.pane(inspector.pane_id) else {
            return;
        };
        let Some(workspace) = self.active_project().inspector_at(inspector) else {
            return;
        };
        let Some(index) = workspace
            .previews
            .views
            .iter()
            .position(|candidate| *candidate == view_id)
        else {
            return;
        };
        let editor_width = workspace
            .files
            .shared_editor_views
            .iter()
            .filter_map(|candidate| {
                self.active_project()
                    .editor_view_scope(*candidate)
                    .and_then(|scope| self.active_project().editor_view_at(scope))
                    .map(|(_, document)| {
                        crate::ui::controls::resolved_tab_width(
                            document.file_name(),
                            primitives::TabLevel::Content,
                            document.is_modified(),
                        )
                    })
            })
            .sum::<f32>();
        let preview_width = workspace
            .previews
            .views
            .iter()
            .take(index)
            .filter_map(|candidate| self.active_project().services.previews.get(*candidate))
            .map(|preview| {
                crate::ui::controls::resolved_tab_width(
                    &preview.title,
                    primitives::TabLevel::Content,
                    false,
                )
            })
            .sum::<f32>();
        let preceding_tabs = workspace.files.shared_editor_views.len() + index;
        let offset = self
            .workbench
            .inspector_tab_viewport_offsets
            .get(&inspector)
            .copied()
            .unwrap_or(0.0);
        self.workbench.pane_tab_pointer = Some((
            PaneTabDragSource::InspectorPreview { inspector, view_id },
            Point::new(
                region.frame.header.x
                    + Metrics::TAB_STRIP_LEADING_INSET
                    + editor_width
                    + preview_width
                    + Metrics::TAB_GAP * preceding_tabs as f32
                    - offset
                    + local.x,
                region.frame.header.y + local.y,
            ),
        ));
    }

    fn transfer_inspector_preview_to_general(
        &mut self,
        inspector: InspectorWorkspaceScope,
        view_id: PreviewViewId,
        target: PaneWorkspaceScope,
        target_index: usize,
    ) -> anyhow::Result<workspace::WorkspaceTabScope> {
        if inspector.project_id != target.project_id
            || inspector.project_id != self.active_project().id
        {
            anyhow::bail!("Preview tabs cannot move between projects");
        }
        let project = self.active_project_mut();
        let source = project
            .inspector_at_mut(inspector)
            .ok_or_else(|| anyhow::anyhow!("Preview source Inspector is unavailable"))?;
        if !source.previews.remove(view_id) {
            anyhow::bail!("Preview source tab is unavailable");
        }
        if source.previews.active.is_none() {
            source.mode = InspectorMode::Files;
        }
        let tab_id = WorkspaceTabId::allocate();
        let target_workspace = project
            .general_at_mut(target)
            .ok_or_else(|| anyhow::anyhow!("Preview destination pane is unavailable"))?;
        let index = target_index.min(target_workspace.tabs.len());
        target_workspace.tabs.insert(
            index,
            workspace::WorkspaceTabEntry {
                id: tab_id,
                content: workspace::WorkspaceTab::Preview(view_id),
            },
        );
        target_workspace.active_tab_id = Some(tab_id);
        project.workbench.active_pane = target.pane_id;
        Ok(workspace::WorkspaceTabScope {
            workspace: target,
            tab_id,
        })
    }

    fn transfer_general_preview_to_inspector(
        &mut self,
        source: PaneWorkspaceScope,
        tab_id: WorkspaceTabId,
        inspector: InspectorWorkspaceScope,
        target_index: usize,
    ) -> anyhow::Result<PreviewViewId> {
        if source.project_id != inspector.project_id
            || source.project_id != self.active_project().id
        {
            anyhow::bail!("Preview tabs cannot move between projects");
        }
        let view_id = self
            .active_project()
            .general_at(source)
            .and_then(|workspace| workspace.workspace_tab(tab_id))
            .and_then(|tab| tab.content.preview_view_id())
            .ok_or_else(|| {
                anyhow::anyhow!("Only Preview tabs can move into the Preview Inspector")
            })?;
        if self.active_project().inspector_at(inspector).is_none() {
            anyhow::bail!("Preview destination Inspector is unavailable");
        }
        let project = self.active_project_mut();
        let removed = project
            .general_at_mut(source)
            .and_then(|workspace| workspace.close_workspace_tab(tab_id))
            .ok_or_else(|| anyhow::anyhow!("Preview source tab is unavailable"))?;
        if removed.content.preview_view_id() != Some(view_id) {
            anyhow::bail!("Preview source changed during transfer");
        }
        let destination = project
            .inspector_at_mut(inspector)
            .expect("validated Inspector must remain live");
        destination.previews.insert(target_index, view_id);
        destination.mode = InspectorMode::Preview;
        project.set_inspector_intent(InspectorIntent::Open);
        self.collapse_empty_source_pane(source)?;
        Ok(view_id)
    }

    fn collapse_empty_source_pane(&mut self, source: PaneWorkspaceScope) -> anyhow::Result<()> {
        if !self.config.collapse_empty_pane_after_tab_move {
            return Ok(());
        }
        let project = self.active_project_mut();
        let source_is_empty = project
            .general_at(source)
            .is_some_and(|workspace| workspace.tabs.is_empty());
        if source_is_empty && project.general_workspaces().count() > 1 {
            project.workbench.take_general_pane(source.pane_id)?;
            self.workbench.pane_tab_viewport_offsets.remove(&source);
        }
        Ok(())
    }

    fn reorder_inspector_preview(
        &mut self,
        source: InspectorWorkspaceScope,
        view_id: PreviewViewId,
        target: InspectorWorkspaceScope,
        target_index: usize,
    ) -> anyhow::Result<PreviewViewId> {
        if source != target || source.project_id != self.active_project().id {
            anyhow::bail!("Preview tabs cannot move between Inspector instances or projects");
        }
        let inspector = self
            .active_project_mut()
            .inspector_at_mut(source)
            .ok_or_else(|| anyhow::anyhow!("Preview Inspector is unavailable"))?;
        if !inspector.previews.views.contains(&view_id) {
            anyhow::bail!("Preview source tab is unavailable");
        }
        inspector.previews.insert(target_index, view_id);
        inspector.mode = InspectorMode::Preview;
        Ok(view_id)
    }

    pub(in crate::app) fn drag_general_tab(&mut self, position: Point) -> Task<Message> {
        let Some(mut drag) = self.workbench.pane_tab_drag.take() else {
            return Task::none();
        };
        let source_is_live = match drag.source {
            PaneTabDragSource::General { pane, tab_id } => self
                .active_project()
                .general_at(pane)
                .and_then(|workspace| workspace.workspace_tab(tab_id))
                .is_some(),
            PaneTabDragSource::InspectorEditor { inspector, view_id } => self
                .active_project()
                .inspector_at(inspector)
                .is_some_and(|workspace| workspace.files.shared_editor_views.contains(&view_id)),
            PaneTabDragSource::InspectorPreview { inspector, view_id } => self
                .active_project()
                .inspector_at(inspector)
                .is_some_and(|workspace| workspace.previews.views.contains(&view_id)),
        };
        if drag.source.project_id() != self.active_project().id || !source_is_live {
            return Task::none();
        }
        let origin = *drag.origin.get_or_insert(position);
        drag.position = Some(position);
        drag.dragging |= tab_drag_threshold_crossed(origin, position);
        if !drag.dragging {
            self.workbench.pane_tab_drag = Some(drag);
            return Task::none();
        }

        let frame = self.workbench_frame_plan(self.window.last_reported_size);
        let project_id = self.active_project().id;
        let general_panes = self
            .active_project()
            .workbench
            .general_pane_ids()
            .collect::<HashSet<_>>();
        let Some(grid) = self.workbench.grids.get(&project_id) else {
            return Task::none();
        };
        let plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let target_region = plan
            .panes
            .iter()
            .find(|pane| {
                pane.frame.header.contains(position) && general_panes.contains(&pane.pane_id)
            })
            .copied();
        let mut scroll_task = Task::none();
        drag.target = target_region.and_then(|region| {
            let scope = PaneWorkspaceScope {
                project_id,
                pane_id: region.pane_id,
            };
            let tabs = self.pane_tab_presentations(scope);
            let widths = tabs
                .iter()
                .map(|tab| {
                    crate::ui::controls::resolved_tab_width(
                        &tab.label,
                        primitives::TabLevel::Workspace,
                        tab.dirty,
                    )
                })
                .collect::<Vec<_>>();
            let total_width = widths.iter().sum::<f32>()
                + Metrics::TAB_GAP * widths.len().saturating_sub(1) as f32;
            let is_first_top = region.header_placement == PaneHeaderPlacement::NativeTopEdge
                && plan
                    .top_edge_panes()
                    .next()
                    .is_some_and(|pane| pane.pane_id == region.pane_id);
            let leading = if is_first_top {
                frame.layout.top_chrome_leading_reservation
            } else {
                0.0
            };
            let available = (region.frame.header.width - leading).max(0.0);
            let tab_plan = AdaptiveTabBarPlan::resolve(available, total_width, true);
            let viewport_start = region.frame.header.x + leading + Metrics::TAB_STRIP_LEADING_INSET;
            let viewport_end = viewport_start + tab_plan.viewport_width;
            let max_offset = (total_width - tab_plan.viewport_width).max(0.0);
            let offset = self
                .workbench
                .pane_tab_viewport_offsets
                .entry(scope)
                .or_default();
            let edge = 28.0;
            if position.x < viewport_start + edge {
                *offset = (*offset - 20.0).max(0.0);
            } else if position.x > viewport_end - edge {
                *offset = (*offset + 20.0).min(max_offset);
            }
            scroll_task = iced::widget::operation::scroll_to(
                pane_tab_scroll_id(scope),
                iced::widget::operation::AbsoluteOffset { x: *offset, y: 0.0 },
            );
            let content_x = (position.x - viewport_start + *offset).max(0.0);
            let mut boundary = 0.0;
            let mut index = widths.len();
            for (candidate, width) in widths.iter().enumerate() {
                if content_x < boundary + width / 2.0 {
                    index = candidate;
                    break;
                }
                boundary += *width + Metrics::TAB_GAP;
            }
            let marker_content_x =
                widths.iter().take(index).sum::<f32>() + Metrics::TAB_GAP * index as f32;
            let marker_x = (viewport_start + marker_content_x - *offset)
                .clamp(viewport_start, viewport_end.max(viewport_start));
            Some(PaneTabDropTarget {
                destination: PaneTabDropDestination::General(scope),
                index,
                marker: Rectangle {
                    x: marker_x,
                    y: region.frame.header.y + 4.0,
                    width: 2.0,
                    height: (region.frame.header.height - 8.0).max(0.0),
                },
            })
        });
        if drag.target.is_none() && drag.kind == PaneTabKind::Preview {
            let inspector_scope = self.active_project().inspector_scope();
            drag.target = plan
                .pane(inspector_scope.pane_id)
                .filter(|region| region.frame.header.contains(position))
                .and_then(|region| {
                    let inspector = self.active_project().inspector_at(inspector_scope)?;
                    let mut widths = inspector
                        .files
                        .shared_editor_views
                        .iter()
                        .filter_map(|view_id| {
                            self.active_project()
                                .editor_view_scope(*view_id)
                                .and_then(|scope| self.active_project().editor_view_at(scope))
                                .map(|(_, document)| {
                                    crate::ui::controls::resolved_tab_width(
                                        document.file_name(),
                                        primitives::TabLevel::Content,
                                        document.is_modified(),
                                    )
                                })
                        })
                        .collect::<Vec<_>>();
                    let editor_count = widths.len();
                    widths.extend(inspector.previews.views.iter().filter_map(|view_id| {
                        self.active_project()
                            .services
                            .previews
                            .get(*view_id)
                            .map(|preview| {
                                crate::ui::controls::resolved_tab_width(
                                    &preview.title,
                                    primitives::TabLevel::Content,
                                    false,
                                )
                            })
                    }));
                    let total_width = widths.iter().sum::<f32>()
                        + Metrics::TAB_GAP * widths.len().saturating_sub(1) as f32;
                    let available = (region.frame.header.width
                        - Metrics::INSPECTOR_ACTION_CLUSTER_WIDTH
                        - Metrics::SPACE_2
                        - Metrics::CONTROL_INLINE_GAP)
                        .max(0.0);
                    let tab_plan = AdaptiveTabBarPlan::resolve(available, total_width, false);
                    let viewport_start = region.frame.header.x + Metrics::TAB_STRIP_LEADING_INSET;
                    let viewport_end = viewport_start + tab_plan.viewport_width;
                    let max_offset = (total_width - tab_plan.viewport_width).max(0.0);
                    let offset = self
                        .workbench
                        .inspector_tab_viewport_offsets
                        .entry(inspector_scope)
                        .or_default();
                    let edge = 28.0;
                    if position.x < viewport_start + edge {
                        *offset = (*offset - 20.0).max(0.0);
                    } else if position.x > viewport_end - edge {
                        *offset = (*offset + 20.0).min(max_offset);
                    }
                    scroll_task = iced::widget::operation::scroll_to(
                        "shared-inspector-content-tabs",
                        iced::widget::operation::AbsoluteOffset { x: *offset, y: 0.0 },
                    );
                    let content_x = (position.x - viewport_start + *offset).max(0.0);
                    let mut boundary = 0.0;
                    let mut global_index = widths.len();
                    for (candidate, width) in widths.iter().enumerate() {
                        if content_x < boundary + width / 2.0 {
                            global_index = candidate;
                            break;
                        }
                        boundary += *width + Metrics::TAB_GAP;
                    }
                    let marker_content_x = widths.iter().take(global_index).sum::<f32>()
                        + Metrics::TAB_GAP * global_index as f32;
                    let marker_x = (viewport_start + marker_content_x - *offset)
                        .clamp(viewport_start, viewport_end.max(viewport_start));
                    Some(PaneTabDropTarget {
                        destination: PaneTabDropDestination::Inspector(inspector_scope),
                        index: global_index.saturating_sub(editor_count),
                        marker: Rectangle {
                            x: marker_x,
                            y: region.frame.header.y + 4.0,
                            width: 2.0,
                            height: (region.frame.header.height - 8.0).max(0.0),
                        },
                    })
                });
        }
        self.workbench.pane_tab_drag = Some(drag);
        scroll_task
    }

    pub(in crate::app) fn finish_general_tab_drag(&mut self) -> Task<Message> {
        let Some(drag) = self.workbench.pane_tab_drag.take() else {
            return Task::none();
        };
        if !drag.dragging {
            return match drag.source {
                PaneTabDragSource::General { pane, tab_id } => {
                    Task::done(Message::PaneWorkspaceScoped(
                        pane,
                        Box::new(PaneWorkspaceMessage::SelectWorkspaceTab(tab_id)),
                    ))
                }
                PaneTabDragSource::InspectorEditor { inspector, view_id } => {
                    Task::done(Message::EditorViewScoped(
                        EditorViewScope {
                            project_id: inspector.project_id,
                            pane_id: inspector.pane_id,
                            view_id,
                        },
                        Box::new(EditorViewMessage::Select),
                    ))
                }
                PaneTabDragSource::InspectorPreview { inspector, view_id } => {
                    Task::done(Message::InspectorWorkspaceScoped(
                        inspector,
                        Box::new(InspectorWorkspaceMessage::SelectPreview(view_id)),
                    ))
                }
            };
        }
        let Some(target) = drag.target else {
            return Task::none();
        };
        match target.destination {
            PaneTabDropDestination::General(target_pane) => {
                let result = match drag.source {
                    PaneTabDragSource::General { pane, tab_id } => {
                        let request = TabTransferRequest {
                            source: pane,
                            target: target_pane,
                            tab_id,
                            target_index: target.index,
                        };
                        if self.config.collapse_empty_pane_after_tab_move {
                            self.active_project_mut()
                                .transfer_tab_collapsing_source(request)
                        } else {
                            self.active_project_mut().transfer_tab(request)
                        }
                        .map(|scope| (scope, Some(pane)))
                    }
                    PaneTabDragSource::InspectorEditor { inspector, view_id } => self
                        .active_project_mut()
                        .transfer_inspector_editor_to_general(
                            inspector,
                            view_id,
                            target_pane,
                            target.index,
                        )
                        .map(|scope| (scope, None)),
                    PaneTabDragSource::InspectorPreview { inspector, view_id } => self
                        .transfer_inspector_preview_to_general(
                            inspector,
                            view_id,
                            target_pane,
                            target.index,
                        )
                        .map(|scope| (scope, None)),
                };
                match result {
                    Ok((_, general_source)) => {
                        if let Some(source) = general_source
                            && self.active_project().general_at(source).is_none()
                        {
                            self.workbench.pane_tab_viewport_offsets.remove(&source);
                        }
                        self.sync_workspace_grids();
                        self.resize_visible_general_workspaces();
                        self.mark_persistence();
                        Task::done(Message::WorkspacePaneActivated(target_pane.into()))
                    }
                    Err(error) => {
                        self.notify(error.to_string(), NotificationKind::Error);
                        Task::none()
                    }
                }
            }
            PaneTabDropDestination::Inspector(inspector) => {
                let result = match drag.source {
                    PaneTabDragSource::General { pane, tab_id } => self
                        .transfer_general_preview_to_inspector(
                            pane,
                            tab_id,
                            inspector,
                            target.index,
                        ),
                    PaneTabDragSource::InspectorPreview {
                        inspector: source,
                        view_id,
                    } => self.reorder_inspector_preview(source, view_id, inspector, target.index),
                    PaneTabDragSource::InspectorEditor { .. } => Err(anyhow::anyhow!(
                        "Only Preview tabs can move into the Preview Inspector"
                    )),
                };
                match result {
                    Ok(view_id) => {
                        self.sync_workspace_grids();
                        self.resize_visible_general_workspaces();
                        self.mark_persistence();
                        Task::done(Message::InspectorWorkspaceScoped(
                            inspector,
                            Box::new(InspectorWorkspaceMessage::SelectPreview(view_id)),
                        ))
                    }
                    Err(error) => {
                        self.notify(error.to_string(), NotificationKind::Error);
                        Task::none()
                    }
                }
            }
        }
    }

    pub(in crate::app) fn cancel_general_tab_drag(&mut self) {
        self.workbench.pane_tab_drag = None;
    }

    pub(in crate::app) fn move_tabs_and_close_pending_pane(&mut self) -> Task<Message> {
        let Some(pending) = self.workbench.pending_pane_close.take() else {
            return Task::none();
        };
        let result = self
            .active_project_mut()
            .workbench
            .merge_general_pane(pending.source.pane_id, pending.target.pane_id);
        match result {
            Ok(_) => {
                self.dismiss_focus_target(FocusTarget::Dialog);
                self.sync_workspace_grids();
                self.resize_visible_general_workspaces();
                self.mark_persistence();
                Task::done(Message::WorkspacePaneActivated(pending.target.into()))
            }
            Err(error) => {
                self.workbench.pending_pane_close = Some(pending);
                self.notify(error.to_string(), NotificationKind::Error);
                Task::none()
            }
        }
    }

    pub(in crate::app) fn close_pending_pane_contents(
        &mut self,
        save_modified: bool,
    ) -> Task<Message> {
        let Some(pending) = self.workbench.pending_pane_close.take() else {
            return Task::none();
        };
        let result = self
            .active_project_mut()
            .close_general_pane_contents(pending.source, save_modified);
        match result {
            Ok(removed) => {
                for agent in removed.agent_tabs() {
                    if let Some(session) = &agent.session {
                        self.workbench.live_agent_sessions.remove(session);
                    }
                }
                self.dismiss_focus_target(FocusTarget::Dialog);
                self.sync_workspace_grids();
                self.resize_visible_general_workspaces();
                self.mark_persistence();
                Task::done(Message::WorkspacePaneActivated(pending.target.into()))
            }
            Err(error) => {
                self.workbench.pending_pane_close = Some(pending);
                self.notify(error.to_string(), NotificationKind::Error);
                Task::none()
            }
        }
    }

    pub(in crate::app) fn start_general_pane_resize(
        &mut self,
        project_id: ProjectId,
        address: WorkspaceSplitAddress,
        axis: SplitAxis,
        parent_bounds: Rectangle,
    ) {
        if project_id != self.active_project().id {
            return;
        }
        let Some(starting_ratio) = self.active_project().workbench.split_ratio(&address) else {
            return;
        };
        self.dismiss_open_overlay();
        self.workbench.pane_split_drag = Some(PaneSplitDrag {
            project_id,
            address,
            axis,
            parent_bounds,
            starting_ratio,
        });
    }

    pub(in crate::app) fn drag_general_pane_resize(&mut self, position: Point) {
        let Some(drag) = self.workbench.pane_split_drag.clone() else {
            return;
        };
        if drag.project_id != self.active_project().id {
            self.cancel_general_pane_resize();
            return;
        }
        let ratio = match drag.axis {
            SplitAxis::Vertical => {
                (position.x - drag.parent_bounds.x) / drag.parent_bounds.width.max(1.0)
            }
            SplitAxis::Horizontal => {
                (position.y - drag.parent_bounds.y) / drag.parent_bounds.height.max(1.0)
            }
        }
        .clamp(0.05, 0.95);
        if self
            .active_project_mut()
            .workbench
            .set_split_ratio(&drag.address, ratio)
            .is_ok()
        {
            self.sync_workspace_grids();
            self.resize_visible_general_workspaces();
        }
    }

    pub(in crate::app) fn finish_general_pane_resize(&mut self) {
        if self.workbench.pane_split_drag.take().is_some() {
            self.mark_persistence();
        }
    }

    pub(in crate::app) fn cancel_general_pane_resize(&mut self) {
        let Some(drag) = self.workbench.pane_split_drag.take() else {
            return;
        };
        if let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == drag.project_id)
        {
            let _ = project
                .workbench
                .set_split_ratio(&drag.address, drag.starting_ratio);
        }
        self.sync_workspace_grids();
        self.resize_visible_general_workspaces();
    }

    pub(in crate::app) fn resize_terminal_workspace(&mut self, scope: PaneWorkspaceScope) {
        let Some(project) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)
        else {
            return;
        };
        let Some(workspace) = project.general_at(scope) else {
            return;
        };
        let Some(active_tab) = workspace.active_workspace_tab() else {
            return;
        };
        let pty_scope = match &active_tab.content {
            workspace::WorkspaceTab::Terminal(tab) => PtyTabScope::Terminal(TerminalTabScope {
                workspace: scope,
                tab_id: tab.id,
            }),
            workspace::WorkspaceTab::Agent(tab) if tab.is_running() => {
                PtyTabScope::Agent(AgentTabScope {
                    workspace: scope,
                    workspace_tab_id: active_tab.id,
                    agent_tab_id: tab.id,
                })
            }
            workspace::WorkspaceTab::Editor(_)
            | workspace::WorkspaceTab::Agent(_)
            | workspace::WorkspaceTab::Preview(_) => return,
        };
        let frame = self.workbench_frame_plan(self.window.last_reported_size);
        let Some(grid) = self.workbench.grids.get(&scope.project_id) else {
            return;
        };
        let region_plan = WorkspaceRegionPlan::resolve_for_frame(
            grid.layout(),
            &frame,
            self.window.backing_scale,
            |pane_id| self.production_workspace_minimum(pane_id),
        );
        let Some(body) = region_plan
            .panes
            .iter()
            .find(|pane| pane.pane_id == scope.pane_id)
            .map(|pane| pane.frame.body)
        else {
            return;
        };
        let width = Metrics::content_extent(body.width).max(self.workbench.cell_width);
        let height = Metrics::content_extent(body.height).max(self.workbench.row_height);
        let geometry = TerminalGeometry {
            rows: (height / self.workbench.row_height).floor() as u16,
            cols: (width / self.workbench.cell_width).floor() as u16,
            pixel_width: width.min(u16::MAX as f32) as u16,
            pixel_height: height.min(u16::MAX as f32) as u16,
        };
        if self
            .pty_runtime_mut(pty_scope)
            .is_some_and(|runtime| runtime.view.last_geometry == Some(geometry))
        {
            return;
        }
        if let Some(runtime) = self.pty_runtime_mut(pty_scope) {
            runtime.view.last_geometry = Some(geometry);
        }
        self.send_pty(
            pty_scope,
            TerminalInput::Resize {
                rows: geometry.rows,
                cols: geometry.cols,
                pixel_width: geometry.pixel_width,
                pixel_height: geometry.pixel_height,
            },
        );
    }

    pub(in crate::app) fn select_all_terminal(&mut self, scope: TerminalTabScope) {
        let Some(snapshot) = self.terminal_snapshot(scope) else {
            return;
        };
        let end = (
            snapshot.rows.saturating_sub(1),
            snapshot.cols.saturating_sub(1),
        );
        if let Some(tab) = self.terminal_tab_mut(scope) {
            tab.begin_selection((0, 0), end);
        }
    }

    pub(in crate::app) fn select_all_agent(&mut self, scope: AgentTabScope) {
        let Some(snapshot) = self.agent_snapshot(scope) else {
            return;
        };
        let end = (
            snapshot.rows.saturating_sub(1),
            snapshot.cols.saturating_sub(1),
        );
        if let Some(runtime) = self
            .agent_tab_mut(scope)
            .and_then(workspace::AgentTab::running_runtime_mut)
        {
            runtime.begin_selection((0, 0), end);
        }
    }

    pub(in crate::app) fn selected_text(&self, scope: TerminalTabScope) -> Option<String> {
        self.pty_runtime(PtyTabScope::Terminal(scope))?
            .selected_text()
    }
    pub(in crate::app) fn agent_selected_text(&self, scope: AgentTabScope) -> Option<String> {
        self.pty_runtime(PtyTabScope::Agent(scope))?.selected_text()
    }
}
