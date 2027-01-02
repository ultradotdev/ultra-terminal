use super::*;

fn toggle_git_review_fixture_marker(contents: &str) -> String {
    const STATE_A: &str = "// fixture refresh state: A";
    const STATE_B: &str = "// fixture refresh state: B";
    if contents.contains(STATE_A) {
        contents.replace(STATE_A, STATE_B)
    } else if contents.contains(STATE_B) {
        contents.replace(STATE_B, STATE_A)
    } else {
        format!("{}\n{STATE_A}\n", contents.trim_end())
    }
}

pub(super) fn adjacent_pane_index(
    source_index: usize,
    direction: isize,
    pane_count: usize,
) -> Option<usize> {
    source_index
        .checked_add_signed(direction)
        .filter(|index| *index < pane_count)
}

impl App {
    pub(in crate::app) fn multi_terminal_workspace_candidate(&self) -> bool {
        self.launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_multi_terminal_workspace_candidate)
    }

    pub(in crate::app) fn configure_multi_terminal_workspace_candidate(
        &mut self,
    ) -> anyhow::Result<()> {
        let root = self.active_project().root().to_path_buf();
        let api = root.join("api");
        let tests = root.join("tests");
        let config = self.config.clone();
        let mut next_tab_id = self.workbench.next_tab_id;
        let project = self.active_project_mut();
        project.set_inspector_intent(InspectorIntent::Closed);
        let inspector_scope = project.inspector_scope();
        project
            .inspector_at_mut(inspector_scope)
            .expect("candidate Inspector scope must remain live")
            .utility_intent = InspectorUtilityIntent::Hidden;
        let primary_pane = project.workbench.primary_general_id();
        let primary_scope = PaneWorkspaceScope {
            project_id: project.id,
            pane_id: primary_pane,
        };
        let primary = workspace::PaneWorkspace::spawn_initial(&mut next_tab_id, api, &config)?;
        *project
            .general_at_mut(primary_scope)
            .expect("primary terminal workspace must exist") = primary;
        let secondary_pane =
            project.add_general_workspace_with_terminal(tests, &mut next_tab_id, &config)?;
        project
            .workbench
            .set_layout(workspace::WorkspaceLayoutNode::Split {
                axis: workspace::SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(workspace::WorkspaceLayoutNode::Leaf(primary_pane)),
                second: Box::new(workspace::WorkspaceLayoutNode::Leaf(secondary_pane)),
            })?;
        project.workbench.active_pane = primary_pane;
        project.workbench.validate()?;
        self.workbench.next_tab_id = next_tab_id;
        self.sync_workspace_grids();
        Ok(())
    }

    pub(in crate::app) fn configure_inspector_workspace_ownership_candidate(&mut self) {
        let project_ids = self
            .workbench
            .projects
            .iter()
            .map(|project| project.id)
            .collect::<Vec<_>>();
        for project_id in project_ids {
            self.configure_inspector_workspace_ownership_project(project_id);
        }
        self.sync_workspace_grids();
    }

    pub(in crate::app) fn configure_inspector_context_following_candidate(
        &mut self,
    ) -> anyhow::Result<()> {
        let alpha_index = self
            .workbench
            .projects
            .iter()
            .position(|project| {
                project.root().file_name().and_then(|name| name.to_str()) == Some("iced-alpha")
            })
            .ok_or_else(|| anyhow::anyhow!("Inspector context fixture project is missing"))?;
        self.workbench.active_project = alpha_index;
        let beta_root = self
            .workbench
            .projects
            .iter()
            .find(|project| {
                project.root().file_name().and_then(|name| name.to_str()) == Some("iced-beta")
            })
            .map(|project| project.root().to_path_buf())
            .ok_or_else(|| anyhow::anyhow!("non-Git fixture folder is missing"))?;
        let root = self.workbench.projects[alpha_index].root().to_path_buf();
        let config = self.config.clone();
        let wrap = self.config.wrap_long_lines;
        let mut next_tab_id = self.workbench.next_tab_id;
        let project = &mut self.workbench.projects[alpha_index];
        let primary_pane = project.workbench.primary_general_id();
        let primary_scope = PaneWorkspaceScope {
            project_id: project.id,
            pane_id: primary_pane,
        };
        let mut primary = workspace::PaneWorkspace::spawn_initial(
            &mut next_tab_id,
            root.join("api/src"),
            &config,
        )?;
        primary.add_tab_at(&mut next_tab_id, beta_root.join("scratch/deep"), &config)?;
        let first_terminal = primary
            .terminal_tabs()
            .next()
            .map(|tab| tab.id)
            .expect("fixture primary pane must retain a terminal");
        primary.select_tab(first_terminal);
        *project
            .general_at_mut(primary_scope)
            .expect("primary terminal workspace must exist") = primary;
        let secondary_pane = project.add_general_workspace_with_terminal(
            root.join("tests"),
            &mut next_tab_id,
            &config,
        )?;
        project
            .workbench
            .set_layout(workspace::WorkspaceLayoutNode::Split {
                axis: workspace::SplitAxis::Vertical,
                ratio: 0.52,
                first: Box::new(workspace::WorkspaceLayoutNode::Leaf(primary_pane)),
                second: Box::new(workspace::WorkspaceLayoutNode::Leaf(secondary_pane)),
            })?;
        project.workbench.active_pane = primary_pane;
        project.set_inspector_intent(InspectorIntent::Open);
        project.set_preferred_inspector_fraction(0.42);
        let inspector_scope = project.inspector_scope();
        {
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("singleton Inspector scope must remain live");
            inspector.context.source = InspectorScopeSource::FollowTerminal;
            inspector.mode = InspectorMode::Files;
            inspector.utility_intent = InspectorUtilityIntent::Visible;
        }
        let _ = project.open_editor_path_from(&root, &root.join("README.md"), wrap);
        let _ = project.open_editor_path_from(&beta_root, &beta_root.join("NOTES.md"), wrap);
        self.workbench.next_tab_id = next_tab_id;
        self.sync_workspace_grids();
        Ok(())
    }

    pub(in crate::app) fn configure_editor_document_views_candidate(
        &mut self,
    ) -> anyhow::Result<()> {
        let root = self.active_project().root().to_path_buf();
        let readme_path = root.join("README.md");
        let source_path = root.join("src/main.rs");
        let wrap = self.config.wrap_long_lines;
        let project = self.active_project_mut();
        project.set_inspector_intent(InspectorIntent::Open);
        project.set_preferred_inspector_fraction(0.52);
        let inspector_scope = project.inspector_scope();
        {
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("candidate Inspector scope must remain live");
            inspector.mode = InspectorMode::Files;
            inspector.utility_intent = InspectorUtilityIntent::Visible;
            inspector.files.shared_editor_views.clear();
            inspector.files.active_shared_editor_view = None;
        }

        let readme_document = project
            .services
            .documents
            .open_document(readme_path.clone(), EDITOR_DOCUMENT_VIEWS_README.to_owned());
        let readme_config = CodeSurfaceConfig {
            wrap_mode: WrapMode::from_enabled(wrap),
            syntax: SyntaxId::from_extension("md"),
            ..CodeSurfaceConfig::default()
        };
        let readme_edit = project
            .workbench
            .editor_views
            .open_view(
                &project.services.documents,
                readme_document,
                readme_config.clone(),
            )
            .map_err(|error| anyhow::anyhow!("open README editor view: {error:?}"))?;
        let readme_second = project
            .workbench
            .editor_views
            .open_view(
                &project.services.documents,
                readme_document,
                readme_config.clone(),
            )
            .map_err(|error| anyhow::anyhow!("open second README editor view: {error:?}"))?;
        let readme_preview = project
            .workbench
            .editor_views
            .open_view(&project.services.documents, readme_document, readme_config)
            .map_err(|error| anyhow::anyhow!("open README preview view: {error:?}"))?;
        let source_document = project
            .services
            .documents
            .open_document(source_path, EDITOR_DOCUMENT_VIEWS_SOURCE.to_owned());
        let source_view = project
            .workbench
            .editor_views
            .open_view(
                &project.services.documents,
                source_document,
                CodeSurfaceConfig {
                    wrap_mode: WrapMode::from_enabled(wrap),
                    syntax: SyntaxId::from_extension("rs"),
                    ..CodeSurfaceConfig::default()
                },
            )
            .map_err(|error| anyhow::anyhow!("open source editor view: {error:?}"))?;
        let _ = project.workbench.editor_views.update_view(
            &mut project.services.documents,
            readme_edit,
            &iced_code_editor::Message::GotoPosition(2, 4),
        );
        let _ = project.workbench.editor_views.update_view(
            &mut project.services.documents,
            readme_second,
            &iced_code_editor::Message::GotoPosition(7, 2),
        );
        let _ = project.workbench.editor_views.update_view(
            &mut project.services.documents,
            readme_preview,
            &iced_code_editor::Message::GotoPosition(11, 0),
        );
        project
            .workbench
            .editor_views
            .view_mut(readme_preview)
            .expect("candidate preview view must remain live")
            .markdown_presentation = MarkdownPresentation::Preview;
        let inspector = project
            .inspector_at_mut(inspector_scope)
            .expect("candidate Inspector scope must remain live");
        inspector.files.shared_editor_views =
            vec![readme_edit, readme_second, readme_preview, source_view];
        inspector.files.active_shared_editor_view = Some(readme_edit);
        self.sync_workspace_grids();
        Ok(())
    }

    pub(in crate::app) fn configure_heterogeneous_pane_tabs_candidate(
        &mut self,
    ) -> anyhow::Result<()> {
        let root = self.active_project().root().to_path_buf();
        let readme = root.join("README.md");
        let source = root.join("src/main.rs");
        let config = self.config.clone();
        let wrap = self.config.wrap_long_lines;
        let mut next_tab_id = self.workbench.next_tab_id;
        let project = self.active_project_mut();
        project.set_inspector_intent(InspectorIntent::Open);
        project.set_preferred_inspector_fraction(0.36);
        let inspector_scope = project.inspector_scope();
        {
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("heterogeneous candidate Inspector must remain live");
            inspector.mode = InspectorMode::Files;
            inspector.utility_intent = InspectorUtilityIntent::Visible;
        }
        let primary = project
            .pane_workspace_scope(project.workbench.primary_general_id())
            .expect("heterogeneous candidate primary pane must remain live");
        let secondary = project.split_general_pane(
            primary,
            SplitAxis::Vertical,
            SplitPlacement::After,
            &mut next_tab_id,
            &config,
        )?;
        project
            .open_editor_path_in_pane(primary, &readme, wrap)
            .map_err(|error| anyhow::anyhow!("open primary README view: {error:?}"))?;
        project
            .open_editor_path_in_pane(secondary, &readme, wrap)
            .map_err(|error| anyhow::anyhow!("open secondary README view: {error:?}"))?;
        project
            .open_editor_path_in_pane(secondary, &source, wrap)
            .map_err(|error| anyhow::anyhow!("open secondary source view: {error:?}"))?;
        let _ = project.open_editor_path_from(&root, &readme, wrap);
        project.workbench.active_pane = primary.pane_id;
        project.workbench.validate()?;
        self.workbench.next_tab_id = next_tab_id;
        self.sync_workspace_grids();
        Ok(())
    }

    pub(in crate::app) fn configure_preview_tabs_candidate(&mut self) -> anyhow::Result<()> {
        self.configure_heterogeneous_pane_tabs_candidate()?;
        let root = self.active_project().root().to_path_buf();
        let local =
            crate::preview::resolve_local_preview(&root.join("preview-site/index.html"), &root)?;
        let remote = match crate::preview::resolve_remote_navigation("http://127.0.0.1:46142/")? {
            crate::preview::PreviewNavigation::InApp(location) => location,
            crate::preview::PreviewNavigation::External(_) => {
                anyhow::bail!("fixture HTTP location must remain in-app")
            }
        };
        let project = self.active_project_mut();
        let primary = project.primary_pane_scope();
        let secondary = project
            .workbench
            .general_pane_ids_in_layout()
            .into_iter()
            .find(|pane_id| *pane_id != primary.pane_id)
            .and_then(|pane_id| project.pane_workspace_scope(pane_id))
            .expect("Preview fixture must retain its secondary pane");

        let remote_view = crate::preview::PreviewViewState::new(remote);
        let remote_id = remote_view.id;
        project.services.previews.insert(remote_view);
        project
            .general_at_mut(secondary)
            .expect("Preview fixture secondary pane must remain live")
            .open_preview(remote_id);

        let local_view = crate::preview::PreviewViewState::new(local);
        let local_id = local_view.id;
        project.services.previews.insert(local_view);
        let inspector_scope = project.inspector_scope();
        let inspector = project
            .inspector_at_mut(inspector_scope)
            .expect("Preview fixture Inspector must remain live");
        inspector.previews.open(local_id);
        inspector.mode = InspectorMode::Preview;
        inspector.utility_intent = InspectorUtilityIntent::Visible;
        project.set_inspector_intent(InspectorIntent::Open);
        project.workbench.active_pane = secondary.pane_id;
        project.workbench.validate()?;
        self.sync_workspace_grids();
        Ok(())
    }

    pub(in crate::app) fn configure_comprehensive_command_surfaces_candidate(
        &mut self,
    ) -> anyhow::Result<()> {
        self.configure_heterogeneous_pane_tabs_candidate()?;
        let primary = self.active_project().primary_pane_scope();
        let dirty_view = self
            .active_project()
            .general_at(primary)
            .and_then(|workspace| workspace.editor_view_ids().next());
        if let Some(view_id) = dirty_view {
            let project = self.active_project_mut();
            let _ = project.workbench.editor_views.update_view(
                &mut project.services.documents,
                view_id,
                &iced_code_editor::Message::CharacterInput('!'),
            );
        }
        Ok(())
    }

    pub(in crate::app) fn configure_empty_pane_lifecycle_candidate(
        &mut self,
    ) -> anyhow::Result<()> {
        self.configure_heterogeneous_pane_tabs_candidate()?;
        let empty_scope = {
            let project = self.active_project_mut();
            let primary_pane = project.workbench.primary_general_id();
            let empty_scope = project
                .workbench
                .general_pane_ids_in_layout()
                .into_iter()
                .find(|pane_id| *pane_id != primary_pane)
                .and_then(|pane_id| project.pane_workspace_scope(pane_id))
                .expect("empty-pane fixture must retain a secondary general pane");
            let workspace = project
                .general_at_mut(empty_scope)
                .expect("empty-pane fixture scope must remain live");
            workspace.tabs.clear();
            workspace.active_tab_id = None;
            workspace.presentation.tab_navigator_open = false;
            project.workbench.active_pane = empty_scope.pane_id;

            let inspector_scope = project.inspector_scope();
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("empty-pane fixture Inspector must remain live");
            inspector.files.shared_editor_views.clear();
            inspector.files.active_shared_editor_view = None;
            empty_scope
        };
        self.config.collapse_empty_pane_after_tab_move =
            std::env::var("ULTRA_EMPTY_PANE_MOVE_MODE").as_deref() == Ok("close");
        self.active_project().workbench.validate()?;
        self.focus
            .set_in(FocusTarget::Pane, PaneScope::from(empty_scope));
        self.sync_workspace_grids();
        Ok(())
    }

    pub(in crate::app) fn prepare_command_surface_capture_state(&mut self) {
        let Ok(state) = std::env::var("ULTRA_COMMAND_FIXTURE_STATE") else {
            return;
        };
        if state == "disabled"
            && let Some(index) = self.workbench.projects.iter().position(|project| {
                project.root().file_name().and_then(|name| name.to_str())
                    == Some("command-surfaces-plain")
            })
        {
            self.workbench.active_project = index;
        }
        self.shell.state.command_palette_query = match state.as_str() {
            "filtered" => "git p".to_owned(),
            "disabled" => "git".to_owned(),
            "context" => "pane".to_owned(),
            "theme" => "theme".to_owned(),
            _ => String::new(),
        };
        self.shell.state.command_palette_open = true;
        self.select_first_enabled_palette_command();
        self.capture_focus_target(FocusTarget::CommandPalette);
    }

    pub(in crate::app) fn prepare_preferences_capture_state(&mut self) {
        let state = std::env::var("ULTRA_PREFERENCES_FIXTURE_STATE")
            .unwrap_or_else(|_| "general".to_owned());
        self.shell.state.foreground_view = Some(ForegroundView::Preferences);
        self.preferences.category = match state.as_str() {
            "appearance" | "theme-font" => PreferencesCategory::Appearance,
            "connections" | "ssh-edit" => {
                self.preferences.shell_config.preview(state == "ssh-edit");
                PreferencesCategory::Connections
            }
            "terminal" => PreferencesCategory::Terminal,
            "workspace" => PreferencesCategory::Workspace,
            "keybindings" | "conflict" | "warning" => PreferencesCategory::Keybindings,
            _ => PreferencesCategory::General,
        };
        self.preferences.keybinding_query = match state.as_str() {
            "conflict" => "split".to_owned(),
            "warning" => "quick open".to_owned(),
            _ => String::new(),
        };
        if state == "warning" {
            self.preferences.recording_command = Some(CommandId("files.quick-open"));
            self.preferences.pending_shortcut = Some((
                CommandId("files.quick-open"),
                crate::persistence::ShortcutChordConfig {
                    key: "r".to_owned(),
                    modifiers: crate::persistence::ShortcutModifiersConfig {
                        control: true,
                        ..crate::persistence::ShortcutModifiersConfig::default()
                    },
                },
            ));
        } else {
            self.preferences.recording_command = None;
            self.preferences.pending_shortcut = None;
        }
        self.capture_focus_target(FocusTarget::Preferences);
    }

    pub(in crate::app) fn configure_pane_interaction_lifecycle_candidate(
        &mut self,
    ) -> anyhow::Result<Task<Message>> {
        self.configure_heterogeneous_pane_tabs_candidate()?;
        let root = self.active_project().root().to_path_buf();
        let config = self.config.clone();
        let mut next_tab_id = self.workbench.next_tab_id;
        let project = self.active_project_mut();
        let primary = project.primary_pane_scope();
        let secondary = project
            .workbench
            .general_pane_ids_in_layout()
            .into_iter()
            .find(|pane_id| *pane_id != primary.pane_id)
            .and_then(|pane_id| project.pane_workspace_scope(pane_id))
            .expect("pane interaction fixture must retain its second general pane");
        let dirty_view = project
            .general_at(primary)
            .and_then(|workspace| workspace.editor_view_ids().next());
        if let Some(view_id) = dirty_view {
            let _ = project.workbench.editor_views.update_view(
                &mut project.services.documents,
                view_id,
                &iced_code_editor::Message::CharacterInput('!'),
            );
        }
        for _ in 0..7 {
            project
                .general_at_mut(primary)
                .expect("pane interaction primary must remain live")
                .add_tab(&mut next_tab_id, &root, &config)?;
        }
        let lower = project.split_general_pane(
            secondary,
            SplitAxis::Horizontal,
            SplitPlacement::After,
            &mut next_tab_id,
            &config,
        )?;
        let dormant = workspace::AgentTab::dormant(
            AgentProviderId::new("mock"),
            Some(AgentSessionKey {
                provider: AgentProviderId::new("mock"),
                native_id: "pane-fixture-resumable".to_owned(),
            }),
            "Resumable fixture Agent".to_owned(),
            root.join("src"),
        );
        project
            .general_at_mut(lower)
            .expect("pane interaction lower pane must remain live")
            .add_agent(dormant);
        let running = workspace::AgentTab::launch(
            AgentProviderId::new("mock"),
            "Running fixture Agent".to_owned(),
            AgentLaunchSpec {
                executable: PathBuf::from("/bin/sleep"),
                args: vec![std::ffi::OsString::from("3600")],
                env: Vec::new(),
                cwd: root.join("src"),
                pending_session: Some(AgentSessionKey {
                    provider: AgentProviderId::new("mock"),
                    native_id: "pane-fixture-running".to_owned(),
                }),
            },
            config.scrollback,
        )?;
        project
            .general_at_mut(lower)
            .expect("pane interaction lower pane must remain live")
            .add_agent(running);
        if let Some(terminal) = project
            .general_at_mut(secondary)
            .and_then(|workspace| workspace.terminal_tabs_mut().next())
        {
            let _ = terminal
                .engine
                .lock()
                .expect("fixture terminal engine lock")
                .send(TerminalInput::Text("sleep 3600\n".to_owned()));
            terminal.activity.running_command =
                Some(workspace::CommandLabel::from_raw("sleep 3600"));
        }
        project.workbench.active_pane = primary.pane_id;
        project.workbench.validate()?;
        self.workbench.next_tab_id = next_tab_id;
        self.sync_workspace_grids();
        self.prepare_pane_interaction_capture_state();
        Ok(Task::none())
    }

    pub(in crate::app) fn prepare_pane_interaction_capture_state(&mut self) {
        let Ok(state) = std::env::var("ULTRA_PANE_FIXTURE_STATE") else {
            return;
        };
        let general = self.active_project().workbench.general_pane_ids_in_layout();
        let Some(primary) = general
            .first()
            .and_then(|pane_id| self.active_project().pane_workspace_scope(*pane_id))
        else {
            return;
        };
        match state.as_str() {
            "menu" => {
                if let Some(workspace) = self.active_project_mut().general_at_mut(primary) {
                    workspace.presentation.tab_navigator_open = true;
                }
            }
            "close" => {
                if let Some(source) = general
                    .get(1)
                    .and_then(|pane_id| self.active_project().pane_workspace_scope(*pane_id))
                {
                    let _ = self.request_general_pane_close(source);
                }
            }
            "drag" => {
                let frame = self.workbench_frame_plan(self.window.last_reported_size);
                let Some(grid) = self.workbench.grids.get(&primary.project_id) else {
                    return;
                };
                let plan = WorkspaceRegionPlan::resolve(
                    grid.layout(),
                    frame.regions.project_workbench.bounds,
                    self.window.backing_scale,
                    |pane_id| self.production_workspace_minimum(pane_id),
                );
                let Some(target) = general
                    .get(1)
                    .and_then(|pane_id| plan.pane(*pane_id))
                    .copied()
                else {
                    return;
                };
                let Some(tab) = self.pane_tab_presentations(primary).first().cloned() else {
                    return;
                };
                let marker = Rectangle {
                    x: target.frame.header.x + 42.0,
                    y: target.frame.header.y + 4.0,
                    width: 2.0,
                    height: (target.frame.header.height - 8.0).max(0.0),
                };
                self.workbench.pane_tab_drag = Some(PaneTabDrag {
                    source: PaneTabDragSource::General {
                        pane: primary,
                        tab_id: tab.id,
                    },
                    kind: tab.kind,
                    width: crate::ui::controls::resolved_tab_width(
                        &tab.label,
                        primitives::TabLevel::Workspace,
                        tab.dirty,
                    ),
                    label: tab.label,
                    dirty: tab.dirty,
                    origin: Some(Point::new(marker.x - 100.0, marker.y)),
                    position: Some(Point::new(marker.x + 12.0, marker.y + 16.0)),
                    dragging: true,
                    target: Some(PaneTabDropTarget {
                        destination: PaneTabDropDestination::General(PaneWorkspaceScope {
                            project_id: primary.project_id,
                            pane_id: target.pane_id,
                        }),
                        index: 1,
                        marker,
                    }),
                });
            }
            _ => {}
        }
    }

    pub(in crate::app) fn configure_agent_tabs_candidate(
        &mut self,
    ) -> anyhow::Result<Task<Message>> {
        let root = self.active_project().root().to_path_buf();
        let config = self.config.clone();
        let mut next_tab_id = self.workbench.next_tab_id;
        let project = self.active_project_mut();
        project.set_inspector_intent(InspectorIntent::Closed);
        let inspector_scope = project.inspector_scope();
        project
            .inspector_at_mut(inspector_scope)
            .expect("Agent candidate Inspector must remain live")
            .utility_intent = InspectorUtilityIntent::Hidden;
        let primary = project
            .pane_workspace_scope(project.workbench.primary_general_id())
            .expect("Agent candidate primary pane must remain live");
        let secondary = project.split_general_pane(
            primary,
            SplitAxis::Vertical,
            SplitPlacement::After,
            &mut next_tab_id,
            &config,
        )?;
        let dormant = workspace::AgentTab::dormant(
            AgentProviderId::new("mock"),
            Some(AgentSessionKey {
                provider: AgentProviderId::new("mock"),
                native_id: "fixture-dormant-session".to_owned(),
            }),
            "Resume dormant Agent".to_owned(),
            root.join("src"),
        );
        let dormant_workspace_tab = project
            .general_at_mut(secondary)
            .expect("Agent candidate secondary pane must remain live")
            .add_agent(dormant);
        project
            .general_at_mut(secondary)
            .expect("Agent candidate secondary pane must remain live")
            .select_workspace_tab(dormant_workspace_tab);
        project.workbench.active_pane = primary.pane_id;
        project.workbench.validate()?;
        self.workbench.next_tab_id = next_tab_id;
        self.sync_workspace_grids();
        Ok(self.request_agent_new(primary, AgentProviderId::new("mock")))
    }

    pub(in crate::app) fn heterogeneous_review_split(&mut self, axis: SplitAxis) -> Task<Message> {
        let source = {
            let project = self.active_project();
            project
                .pane_workspace_scope(project.workbench.active_pane)
                .or_else(|| {
                    project
                        .workbench
                        .general_pane_ids_in_layout()
                        .first()
                        .and_then(|pane_id| project.pane_workspace_scope(*pane_id))
                })
        };
        let Some(source) = source else {
            self.notify(
                "No general pane is available to split",
                NotificationKind::Info,
            );
            return Task::none();
        };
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
            Ok(scope) => {
                self.workbench.next_tab_id = next_tab_id;
                self.sync_workspace_grids();
                let terminal_id = self
                    .active_project()
                    .general_at(scope)
                    .and_then(|workspace| workspace.active_terminal_tab())
                    .map(|tab| tab.id)
                    .expect("new split must contain its new terminal");
                let tab_scope = TerminalTabScope {
                    workspace: scope,
                    tab_id: terminal_id,
                };
                self.transfer_terminal_focus(tab_scope);
                self.resize_visible_general_workspaces();
                self.notify(
                    match axis {
                        SplitAxis::Vertical => "Split Right created a live general pane",
                        SplitAxis::Horizontal => "Split Down created a live general pane",
                    },
                    NotificationKind::Info,
                );
                self.mark_persistence();
            }
            Err(error) => self.notify(error.to_string(), NotificationKind::Info),
        }
        Task::none()
    }

    pub(in crate::app) fn heterogeneous_review_move_active(
        &mut self,
        direction: isize,
    ) -> Task<Message> {
        let project = self.active_project();
        let ordered = project.workbench.general_pane_ids_in_layout();
        let Some(source_index) = ordered
            .iter()
            .position(|pane_id| *pane_id == project.workbench.active_pane)
        else {
            self.notify(
                "Focus a general pane before moving its active tab",
                NotificationKind::Info,
            );
            return Task::none();
        };
        if ordered.len() < 2 {
            self.notify(
                "Create another general pane before moving a tab",
                NotificationKind::Info,
            );
            return Task::none();
        }
        let Some(target_index) = adjacent_pane_index(source_index, direction, ordered.len()) else {
            self.notify(
                if direction < 0 {
                    "There is no previous general pane"
                } else {
                    "There is no next general pane"
                },
                NotificationKind::Info,
            );
            return Task::none();
        };
        let source = PaneWorkspaceScope {
            project_id: project.id,
            pane_id: ordered[source_index],
        };
        let target = PaneWorkspaceScope {
            project_id: project.id,
            pane_id: ordered[target_index],
        };
        let tab_id = project
            .general_at(source)
            .and_then(|workspace| workspace.active_tab_id)
            .expect("fixture source pane must retain an active tab");
        let focused_tab_is_moving = self.focus.address().scope == Some(source.into())
            && self
                .active_project()
                .general_at(source)
                .and_then(|workspace| workspace.workspace_tab(tab_id))
                .is_some_and(|entry| match &entry.content {
                    WorkspaceTab::Terminal(tab) => {
                        self.focus.address().terminal_tab_id == Some(tab.id)
                    }
                    WorkspaceTab::Editor(view_id) => {
                        self.focus.address().editor_view_id == Some(*view_id)
                    }
                    WorkspaceTab::Agent(tab) => self.focus.address().agent_tab_id == Some(tab.id),
                    WorkspaceTab::Preview(_) => matches!(
                        self.focus.address().target,
                        FocusTarget::Preview | FocusTarget::PreviewLocation
                    ),
                });
        let insertion_index = project
            .general_at(target)
            .map(|workspace| workspace.tabs.len())
            .expect("target general pane must remain live");
        let request = TabTransferRequest {
            source,
            target,
            tab_id,
            target_index: insertion_index,
        };
        if let Err(error) = self.active_project().validate_tab_transfer(&request) {
            self.notify(error.to_string(), NotificationKind::Info);
            return Task::none();
        }
        if focused_tab_is_moving {
            self.transfer_pane_focus(source.into());
        }
        let result = self.active_project_mut().transfer_tab(request);
        match result {
            Ok(scope) => {
                let target_content = self
                    .active_project()
                    .general_at(scope.workspace)
                    .and_then(|workspace| workspace.workspace_tab(scope.tab_id))
                    .map(|entry| PaneFocusTarget::from_tab(scope.workspace, entry))
                    .expect("transferred tab must remain live in its target");
                self.sync_workspace_grids();
                match target_content {
                    PaneFocusTarget::Terminal(tab_scope) => {
                        self.transfer_terminal_focus(tab_scope);
                        self.resize_terminal_workspace(source);
                        self.resize_terminal_workspace(target);
                    }
                    PaneFocusTarget::Editor(editor_scope) => {
                        self.transfer_editor_focus(editor_scope)
                    }
                    PaneFocusTarget::Agent(agent_scope) => {
                        if let Some(session) = self
                            .agent_tab(agent_scope)
                            .and_then(|tab| tab.session.clone())
                        {
                            self.workbench
                                .live_agent_sessions
                                .insert(session, agent_scope);
                        }
                        self.transfer_agent_focus(agent_scope);
                        self.resize_terminal_workspace(source);
                        self.resize_terminal_workspace(target);
                    }
                    PaneFocusTarget::Preview(preview_scope, view_id) => {
                        self.transfer_preview_focus(preview_scope, view_id)
                    }
                }
                self.notify(
                    "Moved the active tab without recreating it",
                    NotificationKind::Info,
                );
                self.mark_persistence();
                self.reveal_pane_workspace_tab(target)
            }
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Info);
                Task::none()
            }
        }
    }

    pub(in crate::app) fn heterogeneous_review_open_fixture_document(&mut self) -> Task<Message> {
        let root = self.active_project().root().to_path_buf();
        let target = root.join("src/main.rs");
        let pane = self.active_project().workbench.active_pane;
        let wrap = self.config.wrap_long_lines;
        let Some(scope) = self.active_project().pane_workspace_scope(pane) else {
            self.notify(
                "Focus a general pane before opening a fixture file",
                NotificationKind::Info,
            );
            return Task::none();
        };
        match self
            .active_project_mut()
            .open_editor_path_in_pane(scope, &target, wrap)
        {
            Ok(editor_scope) => {
                self.transfer_editor_focus(editor_scope);
                self.notify(
                    "Opened the fixture file in the active pane",
                    NotificationKind::Info,
                );
                self.mark_persistence();
                self.reveal_pane_workspace_tab(scope)
            }
            Err(error) => {
                self.notify(format!("{error:?}"), NotificationKind::Error);
                Task::none()
            }
        }
    }

    pub(in crate::app) fn git_review_refresh_fixture(&mut self) -> Task<Message> {
        if !self
            .launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_git_progressive_catalog_candidate)
        {
            self.notify(
                "The unchanged-refresh control is available only in the large-repository fixture",
                NotificationKind::Info,
            );
            return Task::none();
        }
        self.notify(
            "Refreshing the unchanged 20,000-file catalog",
            NotificationKind::Info,
        );
        self.refresh_git(self.active_project().id)
    }

    pub(in crate::app) fn git_review_mutate_fixture(&mut self) -> Task<Message> {
        let scenario = self.launch_mode.workbench_scenario();
        if !matches!(
            scenario,
            Some(
                WorkbenchPreviewScenario::GitReviewFeed
                    | WorkbenchPreviewScenario::GitProgressiveCatalog
                    | WorkbenchPreviewScenario::GitHunkActions
            )
        ) {
            self.notify(
                "The Git review mutation control is available only in its isolated fixture",
                NotificationKind::Info,
            );
            return Task::none();
        }
        if scenario.is_some_and(WorkbenchPreviewScenario::is_git_hunk_actions_candidate) {
            let scope = self.active_project().inspector_scope();
            let relative = self
                .active_project()
                .inspector_at(scope)
                .and_then(|inspector| inspector.git.selected_path.clone())
                .unwrap_or_else(|| PathBuf::from("working-hunks.txt"));
            let path = self.active_project().root().join(&relative);
            let result = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .and_then(|mut file| {
                    use std::io::Write;
                    file.write_all(b"\nstale fixture edit\n")
                });
            match result {
                Ok(()) => self.notify(
                    format!(
                        "Changed {} without refreshing. Its loaded hunk fingerprint is now stale.",
                        relative.display()
                    ),
                    NotificationKind::Info,
                ),
                Err(error) => self.notify(
                    format!("Could not stale the selected fixture hunk: {error}"),
                    NotificationKind::Error,
                ),
            }
            return Task::none();
        }
        let progressive =
            scenario.is_some_and(WorkbenchPreviewScenario::is_git_progressive_catalog_candidate);
        let relative = if progressive {
            "README.md"
        } else {
            "src/modified.rs"
        };
        let path = self.active_project().root().join(relative);
        let result = std::fs::read_to_string(&path).and_then(|contents| {
            let contents = toggle_git_review_fixture_marker(&contents);
            std::fs::write(&path, contents)
        });
        match result {
            Ok(()) => {
                if progressive {
                    self.notify(
                        format!("Changed {relative}; waiting for the repository watcher"),
                        NotificationKind::Info,
                    );
                } else {
                    self.notify(
                        format!("Changed {relative} and started a catalog refresh"),
                        NotificationKind::Info,
                    );
                    return self.refresh_git(self.active_project().id);
                }
            }
            Err(error) => self.notify(
                format!("Could not change the Git review fixture: {error}"),
                NotificationKind::Error,
            ),
        }
        Task::none()
    }

    pub(in crate::app) fn git_hunk_actions_reset_fixture(&mut self) -> Task<Message> {
        let project_index = self
            .workbench
            .projects
            .iter()
            .position(|project| {
                project
                    .root()
                    .file_name()
                    .is_some_and(|name| name == "git-hunk-actions")
            })
            .unwrap_or(self.workbench.active_project);
        let project_id = self.workbench.projects[project_index].id;
        let root = self.workbench.projects[project_index].root().to_path_buf();
        match crate::fixture::reset_git_hunk_actions_fixture(&root) {
            Ok(()) => {
                self.workbench.active_project = project_index;
                self.notify(
                    "Reset the isolated Git mutation repository",
                    NotificationKind::Info,
                );
                self.refresh_git(project_id)
            }
            Err(error) => {
                self.notify(
                    format!("Could not reset the Git mutation fixture: {error}"),
                    NotificationKind::Error,
                );
                Task::none()
            }
        }
    }

    pub(in crate::app) fn heterogeneous_review_reset(&mut self) -> Task<Message> {
        let index = self.workbench.active_project;
        let id = self.active_project().id;
        let root = self.active_project().root().to_path_buf();
        let mut next_tab_id = self.workbench.next_tab_id;
        let replacement = Project::spawn(
            id,
            root.clone(),
            &mut next_tab_id,
            &self.config,
            InspectorScopeSource::ProjectRoot,
        );
        match replacement {
            Ok(project) => {
                self.workbench
                    .live_agent_sessions
                    .retain(|_, scope| scope.workspace.project_id != id);
                self.workbench.projects[index] = project;
                self.workbench.next_tab_id = next_tab_id;
                let scenario = self.launch_mode.workbench_scenario();
                let candidate_task = if scenario
                    .is_some_and(WorkbenchPreviewScenario::is_pane_interaction_lifecycle_candidate)
                {
                    match self.configure_pane_interaction_lifecycle_candidate() {
                        Ok(task) => task,
                        Err(error) => {
                            self.notify(error.to_string(), NotificationKind::Error);
                            return Task::none();
                        }
                    }
                } else if scenario
                    .is_some_and(WorkbenchPreviewScenario::is_empty_pane_lifecycle_candidate)
                {
                    if let Err(error) = self.configure_empty_pane_lifecycle_candidate() {
                        self.notify(error.to_string(), NotificationKind::Error);
                        return Task::none();
                    }
                    Task::none()
                } else if scenario.is_some_and(WorkbenchPreviewScenario::is_agent_tabs_candidate) {
                    match self.configure_agent_tabs_candidate() {
                        Ok(task) => task,
                        Err(error) => {
                            self.notify(error.to_string(), NotificationKind::Error);
                            return Task::none();
                        }
                    }
                } else {
                    if let Err(error) = self.configure_heterogeneous_pane_tabs_candidate() {
                        self.notify(error.to_string(), NotificationKind::Error);
                        return Task::none();
                    }
                    Task::none()
                };
                self.notify(
                    if scenario.is_some_and(
                        WorkbenchPreviewScenario::is_pane_interaction_lifecycle_candidate,
                    ) {
                        "Reset the pane interaction lifecycle scenario"
                    } else if scenario
                        .is_some_and(WorkbenchPreviewScenario::is_empty_pane_lifecycle_candidate)
                    {
                        "Reset the empty-pane lifecycle scenario"
                    } else if scenario
                        .is_some_and(WorkbenchPreviewScenario::is_agent_tabs_candidate)
                    {
                        "Reset the Agent-tab review scenario"
                    } else {
                        "Reset the heterogeneous-pane review scenario"
                    },
                    NotificationKind::Info,
                );
                Task::batch([self.prepare_project_root(id, root), candidate_task])
            }
            Err(error) => {
                self.notify(error.to_string(), NotificationKind::Error);
                Task::none()
            }
        }
    }

    pub(in crate::app) fn configure_inspector_workspace_ownership_project(
        &mut self,
        project_id: ProjectId,
    ) {
        let wrap = self.config.wrap_long_lines;
        let Some(project) = self
            .workbench
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        else {
            return;
        };
        let root = project.root().to_path_buf();
        let project_name = root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        project.set_inspector_intent(InspectorIntent::Open);
        project.set_preferred_inspector_fraction(0.5);
        let scope = project.inspector_scope();
        match project_name {
            "iced-beta" => {
                {
                    let inspector = project
                        .inspector_at_mut(scope)
                        .expect("ownership fixture Inspector scope must remain live");
                    inspector.mode = InspectorMode::Files;
                    inspector.utility_intent = InspectorUtilityIntent::Visible;
                    inspector.files.filter_query = "inspector".to_owned();
                    inspector
                        .files
                        .expanded_directories
                        .insert(root.join("src"));
                    inspector
                        .files
                        .expanded_directories
                        .insert(root.join("docs"));
                }
                for relative in ["NOTES.md", "docs/ownership.md", "src/inspector_state.rs"] {
                    let _ = project.open_editor_path_from(&root, &root.join(relative), wrap);
                }
            }
            "iced-alpha" => {
                let inspector = project
                    .inspector_at_mut(scope)
                    .expect("ownership fixture Inspector scope must remain live");
                inspector.mode = InspectorMode::Git;
                inspector.utility_intent = InspectorUtilityIntent::Visible;
                inspector.git.selected_path = Some(PathBuf::from("README.md"));
                inspector.git.selected_source = Some(DiffSource::Unstaged);
                inspector.git.commit_draft.subject =
                    "Review Inspector ownership cutover".to_owned();
                inspector.git.branch_input = "review/inspector-ownership".to_owned();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::toggle_git_review_fixture_marker;

    #[test]
    fn git_review_fixture_marker_toggles_without_rewriting_unrelated_content() {
        let original = "fn main() {}\n";
        let first = toggle_git_review_fixture_marker(original);
        assert!(first.starts_with(original));
        assert!(first.contains("// fixture refresh state: A"));
        let second = toggle_git_review_fixture_marker(&first);
        assert!(second.contains("// fixture refresh state: B"));
        assert!(!second.contains("// fixture refresh state: A"));
    }
}
