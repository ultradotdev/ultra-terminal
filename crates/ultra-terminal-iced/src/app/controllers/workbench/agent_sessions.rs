use super::super::super::*;
use std::collections::{HashMap, HashSet};

use crate::agents::{
    AgentDiscoveryContext, AgentDiscoveryPage, AgentRefreshDecision, AgentRefreshDeferred,
    canonical_or_original, probe_repository_context,
};
use crate::app::messages::AgentSessionsMessage;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingAgentIdentity {
    scope: AgentTabScope,
    cwd: PathBuf,
    discovery_started_at_ms: u64,
}

fn match_pending_agent_identities(
    mut pending: Vec<PendingAgentIdentity>,
    sessions: &[AgentSessionRecord],
    claimed: &HashSet<AgentSessionKey>,
) -> Vec<(AgentTabScope, AgentSessionRecord)> {
    pending.sort_by_key(|candidate| candidate.discovery_started_at_ms);
    let mut sessions = sessions
        .iter()
        .filter(|session| !claimed.contains(&session.key))
        .filter_map(|session| Some((session.created_at_ms?, session.clone())))
        .collect::<Vec<_>>();
    sessions.sort_by_key(|(created_at_ms, _)| *created_at_ms);

    let mut matches = Vec::new();
    let mut assigned_keys = HashSet::new();
    for (created_at_ms, session) in sessions {
        if !assigned_keys.insert(session.key.clone()) {
            continue;
        }
        let session_cwd = canonical_or_original(&session.cwd);
        let Some(index) = pending.iter().rposition(|candidate| {
            candidate.discovery_started_at_ms <= created_at_ms && candidate.cwd == session_cwd
        }) else {
            continue;
        };
        let candidate = pending.remove(index);
        matches.push((candidate.scope, session));
    }
    matches
}

impl App {
    pub(in crate::app) fn update_agent_sessions(
        &mut self,
        scope: InspectorWorkspaceScope,
        message: AgentSessionsMessage,
    ) -> Task<Message> {
        if self.active_project().id != scope.project_id
            || self.active_project().inspector_at(scope).is_none()
        {
            return Task::none();
        }
        match message {
            AgentSessionsMessage::Refresh => self.refresh_agent_sessions(scope),
            AgentSessionsMessage::RepositoryLoaded(generation, cwd, result) => {
                self.active_project_mut()
                    .services
                    .agent_sessions
                    .apply_repository_probe(&cwd, generation, result);
                Task::none()
            }
            AgentSessionsMessage::QueryChanged(query) => {
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .agent_sessions
                    .query = query;
                self.mark_persistence();
                Task::none()
            }
            AgentSessionsMessage::Select(target) => {
                let focus_target = selected_open_agent_scope(&target);
                let select = self.select_agent_session_target(scope, target);
                let focus = focus_target
                    .filter(|agent_scope| self.agent_tab(*agent_scope).is_some())
                    .map(|agent_scope| self.focus_agent_scope(agent_scope))
                    .unwrap_or_else(Task::none);
                Task::batch([select, focus])
            }
            AgentSessionsMessage::FocusOpen(agent_scope) => {
                self.dismiss_agent_session_action_menu(scope);
                let select =
                    self.select_agent_session_target(scope, AgentSessionTarget::Open(agent_scope));
                let focus = self
                    .agent_tab(agent_scope)
                    .is_some()
                    .then(|| self.focus_agent_scope(agent_scope))
                    .unwrap_or_else(Task::none);
                Task::batch([select, focus])
            }
            AgentSessionsMessage::Activate(session) => {
                self.dismiss_agent_session_action_menu(scope);
                let select = self.select_agent_session_target(
                    scope,
                    AgentSessionTarget::Catalog(session.clone()),
                );
                if let Some(existing) = self.workbench.live_agent_sessions.get(&session).copied() {
                    return Task::batch([select, self.focus_agent_scope(existing)]);
                }
                Task::batch([select, self.request_agent_session_open(scope, session)])
            }
            AgentSessionsMessage::LaunchOpen(agent_scope) => {
                self.dismiss_agent_session_action_menu(scope);
                Task::done(Message::PaneWorkspaceScoped(
                    agent_scope.workspace,
                    Box::new(PaneWorkspaceMessage::ResumeAgent(agent_scope.agent_tab_id)),
                ))
            }
            AgentSessionsMessage::CloseOpen(agent_scope) => {
                self.dismiss_agent_session_action_menu(scope);
                Task::done(Message::PaneWorkspaceScoped(
                    agent_scope.workspace,
                    Box::new(PaneWorkspaceMessage::CloseWorkspaceTab(
                        agent_scope.workspace_tab_id,
                    )),
                ))
            }
            AgentSessionsMessage::ToggleProvider(provider) => {
                let presentation = &mut self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .agent_sessions;
                if !presentation.expanded_providers.remove(&provider) {
                    presentation.expanded_providers.insert(provider);
                }
                presentation.provider_expansion_initialized = true;
                self.mark_persistence();
                Task::none()
            }
            AgentSessionsMessage::ToggleActionMenu(target) => {
                let presentation = &mut self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .agent_sessions;
                presentation.toggle_action_menu(target);
                Task::none()
            }
            AgentSessionsMessage::DismissActionMenu => {
                self.dismiss_agent_session_action_menu(scope);
                Task::none()
            }
            AgentSessionsMessage::ToggleNewMenu => {
                let presentation = &mut self
                    .active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .agent_sessions;
                presentation.action_menu_target = None;
                presentation.new_session_menu_open = !presentation.new_session_menu_open;
                Task::none()
            }
            AgentSessionsMessage::DismissNewMenu => {
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .agent_sessions
                    .new_session_menu_open = false;
                Task::none()
            }
            AgentSessionsMessage::New(provider) => {
                self.active_project_mut()
                    .inspector_at_mut(scope)
                    .expect("validated Inspector scope must remain live")
                    .agent_sessions
                    .new_session_menu_open = false;
                self.request_inspector_agent_new(scope, provider)
            }
        }
    }

    fn dismiss_agent_session_action_menu(&mut self, scope: InspectorWorkspaceScope) {
        self.active_project_mut()
            .inspector_at_mut(scope)
            .expect("validated Inspector scope must remain live")
            .agent_sessions
            .dismiss_action_menu();
    }

    fn reconcile_pending_agent_identities(
        &mut self,
        project_id: ProjectId,
        provider: &AgentProviderId,
    ) {
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == project_id)
        else {
            return;
        };
        let inspector_scope = self.workbench.projects[project_index].inspector_scope();
        let Some(sessions) = self
            .workbench
            .projects
            .get(project_index)
            .expect("located project must remain live")
            .services
            .agent_sessions
            .catalog(provider)
            .map(|catalog| catalog.sessions.clone())
        else {
            return;
        };
        let session_titles = sessions
            .iter()
            .map(|session| (session.key.clone(), session.title.clone()))
            .collect::<HashMap<_, _>>();
        let title_updates = self
            .workbench
            .projects
            .get(project_index)
            .expect("located project must remain live")
            .general_workspaces()
            .flat_map(|(workspace_scope, workspace)| {
                let session_titles = &session_titles;
                workspace.tabs.iter().filter_map(move |entry| {
                    let tab = entry.content.agent()?;
                    let key = tab.session.as_ref()?;
                    let title = session_titles.get(key)?;
                    (tab.title != *title && !title.trim().is_empty()).then(|| {
                        (
                            AgentTabScope {
                                workspace: workspace_scope,
                                workspace_tab_id: entry.id,
                                agent_tab_id: tab.id,
                            },
                            key.clone(),
                            title.clone(),
                        )
                    })
                })
            })
            .collect::<Vec<_>>();
        let mut did_reconcile = false;
        for (agent_scope, key, title) in title_updates {
            did_reconcile |= self
                .agent_tab_mut(agent_scope)
                .is_some_and(|tab| tab.refresh_session_title(&key, &title));
        }
        let claimed = self
            .workbench
            .projects
            .iter()
            .flat_map(Project::general_workspaces)
            .flat_map(|(_, workspace)| workspace.agent_tabs())
            .filter_map(|tab| tab.session.clone())
            .chain(self.workbench.live_agent_sessions.keys().cloned())
            .collect::<HashSet<_>>();
        let pending = self
            .workbench
            .projects
            .get(project_index)
            .expect("located project must remain live")
            .general_workspaces()
            .flat_map(|(workspace_scope, workspace)| {
                workspace.tabs.iter().filter_map(move |entry| {
                    let tab = entry.content.agent()?;
                    if tab.provider != *provider || tab.session.is_some() || !tab.is_running() {
                        return None;
                    }
                    Some(PendingAgentIdentity {
                        scope: AgentTabScope {
                            workspace: workspace_scope,
                            workspace_tab_id: entry.id,
                            agent_tab_id: tab.id,
                        },
                        cwd: canonical_or_original(&tab.cwd),
                        discovery_started_at_ms: tab.session_discovery_started_at_ms()?,
                    })
                })
            })
            .collect::<Vec<_>>();

        let matches = match_pending_agent_identities(pending, &sessions, &claimed);
        if matches.is_empty() {
            if did_reconcile {
                self.mark_persistence();
            }
            return;
        }
        for (agent_scope, session) in matches {
            let adopted = self.agent_tab_mut(agent_scope).is_some_and(|tab| {
                tab.adopt_session_identity(session.key.clone(), session.title.clone())
            });
            if !adopted {
                continue;
            }
            did_reconcile = true;
            self.workbench
                .live_agent_sessions
                .insert(session.key.clone(), agent_scope);
            let Some(presentation) = self
                .workbench
                .projects
                .get_mut(project_index)
                .expect("located project must remain live")
                .inspector_at_mut(inspector_scope)
                .map(|inspector| &mut inspector.agent_sessions)
            else {
                continue;
            };
            if presentation.selected_target == Some(AgentSessionTarget::Open(agent_scope)) {
                presentation.selected_session = Some(session.key);
            }
        }
        if did_reconcile {
            self.mark_persistence();
        }
    }

    pub(in crate::app) fn refresh_agent_sessions(
        &mut self,
        scope: InspectorWorkspaceScope,
    ) -> Task<Message> {
        let descriptors = self.workbench.agent_providers.descriptors();
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == scope.project_id)
        else {
            return Task::none();
        };
        {
            let presentation = &mut self
                .workbench
                .projects
                .get_mut(project_index)
                .expect("located project must remain live")
                .inspector_at_mut(scope)
                .expect("validated Inspector scope must remain live")
                .agent_sessions;
            if !presentation.provider_expansion_initialized {
                presentation
                    .expanded_providers
                    .extend(descriptors.iter().map(|descriptor| descriptor.id.clone()));
                presentation.provider_expansion_initialized = true;
            }
        }
        let tasks = descriptors
            .into_iter()
            .map(|descriptor| {
                self.refresh_agent_provider(scope.project_id, descriptor.id, false, None)
            })
            .collect::<Vec<_>>();
        Task::batch(tasks)
    }

    pub(in crate::app) fn refresh_agent_provider(
        &mut self,
        project_id: ProjectId,
        provider: AgentProviderId,
        automatic: bool,
        scheduled_token: Option<u64>,
    ) -> Task<Message> {
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == project_id)
        else {
            return Task::none();
        };
        let Some(adapter) = self.workbench.agent_providers.get(&provider) else {
            return Task::none();
        };
        let descriptor = adapter.descriptor();
        let refresh_policy = adapter.refresh_policy();
        let project_root = self.workbench.projects[project_index].root().to_path_buf();
        let browse_root = self.workbench.projects[project_index]
            .inspector_browse_root()
            .to_path_buf();
        let watch_roots = adapter
            .watch_roots(&project_root)
            .into_iter()
            .map(|root| (provider.clone(), root));
        let registry = &mut self.workbench.projects[project_index]
            .services
            .agent_sessions;
        registry.ensure_metadata_watchers(watch_roots);
        let decision = if let Some(token) = scheduled_token {
            registry.begin_scheduled_provider_refresh(descriptor, refresh_policy, token)
        } else {
            registry.begin_provider_refresh(descriptor, refresh_policy, automatic)
        };
        match decision {
            AgentRefreshDecision::Started { generation } => {
                let context = AgentDiscoveryContext {
                    project_root,
                    browse_root,
                    query: None,
                    cursor: None,
                };
                Task::perform(adapter.discover(context), move |result| {
                    Message::AgentProviderLoaded(project_id, provider, generation, result)
                })
            }
            AgentRefreshDecision::Deferred(deferred) => {
                Self::schedule_agent_provider_refresh(project_id, provider, deferred)
            }
            AgentRefreshDecision::Coalesced => Task::none(),
        }
    }

    fn schedule_agent_provider_refresh(
        project_id: ProjectId,
        provider: AgentProviderId,
        deferred: AgentRefreshDeferred,
    ) -> Task<Message> {
        Task::perform(
            async move { tokio::time::sleep(deferred.delay).await },
            move |_| Message::AgentProviderRefreshDue(project_id, provider, deferred.token),
        )
    }

    pub(in crate::app) fn apply_agent_provider_loaded(
        &mut self,
        project_id: ProjectId,
        provider: AgentProviderId,
        generation: u64,
        result: Result<AgentDiscoveryPage, AgentProviderError>,
    ) -> Task<Message> {
        let Some(project_index) = self
            .workbench
            .projects
            .iter()
            .position(|project| project.id == project_id)
        else {
            return Task::none();
        };
        let applied = self.workbench.projects[project_index]
            .services
            .agent_sessions
            .apply_provider_result(&provider, generation, result);
        if !applied.accepted {
            return Task::none();
        }
        self.reconcile_pending_agent_identities(project_id, &provider);

        let inspector_scope = self.workbench.projects[project_index].inspector_scope();
        let selected = self.workbench.projects[project_index]
            .inspector_at(inspector_scope)
            .and_then(|inspector| inspector.agent_sessions.selected_session.clone());
        if let Some(selected) = selected
            && self.workbench.projects[project_index]
                .services
                .agent_sessions
                .session(&selected)
                .is_none()
            && !self.workbench.live_agent_sessions.contains_key(&selected)
            && let Some(presentation) = self.workbench.projects[project_index]
                .inspector_at_mut(inspector_scope)
                .map(|inspector| &mut inspector.agent_sessions)
        {
            presentation.selected_session = None;
            if matches!(
                presentation.selected_target,
                Some(AgentSessionTarget::Catalog(_))
            ) {
                presentation.selected_target = None;
            }
        }

        applied
            .deferred
            .map(|deferred| Self::schedule_agent_provider_refresh(project_id, provider, deferred))
            .unwrap_or_else(Task::none)
    }

    fn select_agent_session_target(
        &mut self,
        scope: InspectorWorkspaceScope,
        target: AgentSessionTarget,
    ) -> Task<Message> {
        let (persisted_key, cwd) = match &target {
            AgentSessionTarget::Open(agent_scope) => {
                let Some(tab) = self.agent_tab(*agent_scope) else {
                    return Task::none();
                };
                (tab.session.clone(), tab.cwd.clone())
            }
            AgentSessionTarget::Catalog(key) => {
                let Some(session) = self.active_project().services.agent_sessions.session(key)
                else {
                    return Task::none();
                };
                (Some(key.clone()), session.cwd.clone())
            }
        };
        let presentation = &mut self
            .active_project_mut()
            .inspector_at_mut(scope)
            .expect("validated Inspector scope must remain live")
            .agent_sessions;
        presentation.selected_target = Some(target);
        presentation.selected_session = persisted_key;
        self.active_project_mut()
            .set_inspector_intent(InspectorIntent::Open);
        self.mark_persistence();
        self.request_agent_repository_probe(scope, cwd)
    }

    pub(in crate::app) fn request_agent_repository_probe(
        &mut self,
        scope: InspectorWorkspaceScope,
        cwd: PathBuf,
    ) -> Task<Message> {
        let Some(generation) = self
            .active_project_mut()
            .services
            .agent_sessions
            .begin_repository_probe(cwd.clone())
        else {
            return Task::none();
        };
        Task::perform(probe_repository_context(cwd.clone()), move |result| {
            Message::InspectorWorkspaceScoped(
                scope,
                Box::new(InspectorWorkspaceMessage::AgentSessions(
                    AgentSessionsMessage::RepositoryLoaded(generation, cwd, result),
                )),
            )
        })
    }

    pub(in crate::app) fn request_agent_tab_repository_probe(
        &mut self,
        agent_scope: AgentTabScope,
    ) -> Task<Message> {
        let Some(cwd) = self.agent_tab(agent_scope).map(|tab| tab.cwd.clone()) else {
            return Task::none();
        };
        let Some(inspector_scope) = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == agent_scope.workspace.project_id)
            .map(Project::inspector_scope)
        else {
            return Task::none();
        };
        self.request_agent_repository_probe(inspector_scope, cwd)
    }

    fn general_pane_for_inspector(
        &self,
        scope: InspectorWorkspaceScope,
    ) -> Option<PaneWorkspaceScope> {
        let project = self
            .workbench
            .projects
            .iter()
            .find(|project| project.id == scope.project_id)?;
        let active = PaneWorkspaceScope {
            project_id: scope.project_id,
            pane_id: project.workbench.active_pane,
        };
        project.general_at(active).map(|_| active).or_else(|| {
            let primary = PaneWorkspaceScope {
                project_id: scope.project_id,
                pane_id: project.workbench.primary_general_id(),
            };
            project.general_at(primary).map(|_| primary)
        })
    }

    fn request_agent_session_open(
        &mut self,
        scope: InspectorWorkspaceScope,
        key: AgentSessionKey,
    ) -> Task<Message> {
        let Some(target) = self.general_pane_for_inspector(scope) else {
            return Task::none();
        };
        let Some(record) = self
            .active_project()
            .services
            .agent_sessions
            .session(&key)
            .cloned()
        else {
            self.notify(
                "That Agent session is no longer available",
                NotificationKind::Error,
            );
            return Task::none();
        };
        let Some(adapter) = self.workbench.agent_providers.get(&key.provider) else {
            self.notify(
                "That Agent provider is unavailable",
                NotificationKind::Error,
            );
            return Task::none();
        };
        Task::perform(adapter.prepare_resume(record.clone()), move |result| {
            Message::AgentSessionOpenPrepared(scope, target, record, result)
        })
    }

    fn request_inspector_agent_new(
        &mut self,
        scope: InspectorWorkspaceScope,
        provider: AgentProviderId,
    ) -> Task<Message> {
        let Some(target) = self.general_pane_for_inspector(scope) else {
            return Task::none();
        };
        let Some(adapter) = self.workbench.agent_providers.get(&provider) else {
            self.notify(
                "That Agent provider is unavailable",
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
        let cwd = self.active_project().inspector_browse_root().to_path_buf();
        let title = format!("New {}", descriptor.display_name);
        Task::perform(adapter.prepare_new(cwd), move |result| {
            Message::AgentNewPrepared(
                target,
                provider,
                title,
                result.map_err(|error| error.to_string()),
            )
        })
    }

    pub(in crate::app) fn apply_agent_session_open_prepared(
        &mut self,
        inspector_scope: InspectorWorkspaceScope,
        pane_scope: PaneWorkspaceScope,
        record: AgentSessionRecord,
        result: Result<AgentLaunchSpec, AgentProviderError>,
    ) -> Task<Message> {
        if self
            .active_project()
            .inspector_at(inspector_scope)
            .is_none()
            || self.active_project().general_at(pane_scope).is_none()
        {
            return Task::none();
        }
        if let Some(existing) = self.workbench.live_agent_sessions.get(&record.key).copied() {
            return self.focus_agent_scope(existing);
        }
        let launch = match result {
            Ok(launch) => launch,
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                return Task::none();
            }
        };
        let tab = match workspace::AgentTab::launch(
            record.key.provider.clone(),
            record.title.clone(),
            launch,
            self.config.scrollback,
        ) {
            Ok(tab) => tab,
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                return Task::none();
            }
        };
        let agent_tab_id = tab.id;
        let Some(workspace) = self.active_project_mut().general_at_mut(pane_scope) else {
            return Task::none();
        };
        let workspace_tab_id = workspace.add_agent(tab);
        let agent_scope = AgentTabScope {
            workspace: pane_scope,
            workspace_tab_id,
            agent_tab_id,
        };
        self.workbench
            .live_agent_sessions
            .insert(record.key.clone(), agent_scope);
        self.active_project_mut()
            .inspector_at_mut(inspector_scope)
            .expect("validated Inspector scope must remain live")
            .agent_sessions
            .selected_session = Some(record.key.clone());
        self.active_project_mut()
            .inspector_at_mut(inspector_scope)
            .expect("validated Inspector scope must remain live")
            .agent_sessions
            .selected_target = Some(AgentSessionTarget::Open(agent_scope));
        self.transfer_agent_focus(agent_scope);
        self.resize_terminal_workspace(pane_scope);
        self.mark_persistence();
        Task::batch([
            iced::widget::operation::snap_to_end(pane_tab_scroll_id(pane_scope)),
            self.reveal_pane_workspace_tab(pane_scope),
            self.request_agent_repository_probe(inspector_scope, record.cwd),
        ])
    }
}

fn selected_open_agent_scope(target: &AgentSessionTarget) -> Option<AgentTabScope> {
    match target {
        AgentSessionTarget::Open(scope) => Some(*scope),
        AgentSessionTarget::Catalog(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(tab: u64) -> AgentTabScope {
        AgentTabScope {
            workspace: PaneWorkspaceScope {
                project_id: 7,
                pane_id: WorkspacePaneId(11),
            },
            workspace_tab_id: WorkspaceTabId(tab),
            agent_tab_id: tab,
        }
    }

    fn session(native_id: &str, cwd: &str, created_at_ms: u64) -> AgentSessionRecord {
        AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new("opencode"),
                native_id: native_id.to_owned(),
            },
            title: format!("Session {native_id}"),
            cwd: PathBuf::from(cwd),
            model: None,
            created_at_ms: Some(created_at_ms),
            updated_at_ms: Some(created_at_ms),
            archived: false,
        }
    }

    #[test]
    fn selecting_an_open_session_requests_exact_tab_focus() {
        let scope = AgentTabScope {
            workspace: PaneWorkspaceScope {
                project_id: 7,
                pane_id: WorkspacePaneId(11),
            },
            workspace_tab_id: WorkspaceTabId(13),
            agent_tab_id: 17,
        };
        assert_eq!(
            selected_open_agent_scope(&AgentSessionTarget::Open(scope)),
            Some(scope)
        );
    }

    #[test]
    fn selecting_a_catalog_session_does_not_implicitly_launch_it() {
        let key = AgentSessionKey {
            provider: crate::agents::AgentProviderId::new("fixture"),
            native_id: "session-1".to_owned(),
        };
        assert_eq!(
            selected_open_agent_scope(&AgentSessionTarget::Catalog(key)),
            None
        );
    }

    #[test]
    fn native_sessions_match_the_most_recent_eligible_pending_tab() {
        let matches = match_pending_agent_identities(
            vec![
                PendingAgentIdentity {
                    scope: scope(1),
                    cwd: canonical_or_original(Path::new("/tmp/repo")),
                    discovery_started_at_ms: 100,
                },
                PendingAgentIdentity {
                    scope: scope(2),
                    cwd: canonical_or_original(Path::new("/tmp/repo")),
                    discovery_started_at_ms: 200,
                },
            ],
            &[
                session("first", "/tmp/repo", 150),
                session("second", "/tmp/repo", 250),
            ],
            &HashSet::new(),
        );
        assert_eq!(
            matches
                .iter()
                .map(|(scope, session)| (scope.agent_tab_id, session.key.native_id.as_str()))
                .collect::<Vec<_>>(),
            vec![(1, "first"), (2, "second")]
        );
    }

    #[test]
    fn native_sessions_reject_old_wrong_cwd_and_claimed_candidates() {
        let claimed_session = session("claimed", "/tmp/repo", 140);
        let claimed = HashSet::from([claimed_session.key.clone()]);
        let matches = match_pending_agent_identities(
            vec![PendingAgentIdentity {
                scope: scope(1),
                cwd: canonical_or_original(Path::new("/tmp/repo")),
                discovery_started_at_ms: 100,
            }],
            &[
                session("old", "/tmp/repo", 99),
                session("other-cwd", "/tmp/other", 130),
                claimed_session,
                session("match", "/tmp/repo", 150),
            ],
            &claimed,
        );
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].1.key.native_id, "match");
    }
}
