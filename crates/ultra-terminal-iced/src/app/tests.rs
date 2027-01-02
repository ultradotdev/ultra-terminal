use super::*;

#[test]
fn project_launch_persists_before_background_root_preparation_finishes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let project = root.join("project");
    std::fs::create_dir(&project).unwrap();
    let paths = persistence::CandidatePaths::for_config_dir(root.join("state"));
    let mut startup = persistence::load_startup_from(paths.clone());
    startup.config.default_directory = root;
    startup.config.shell = "/bin/sh".into();

    // Leave the startup tasks unpolled, as if Git discovery were still waiting.
    let (mut app, _tasks) = App::boot_from(startup, LaunchMode::Project(project.clone()), true);
    assert_eq!(app.active_project().root(), project);
    assert!(app.workbench.persistence_due.is_some());
    app.workbench.persistence_due = Some(Instant::now());
    app.persist_if_due();
    drop(app);

    let saved = persistence::load_startup_from(paths);
    assert!(saved.workspace.is_some());
    let (restored, _) = App::boot_from(saved, LaunchMode::Normal, true);
    assert_eq!(restored.active_project().root(), project);
    assert!(
        restored
            .workbench
            .projects
            .iter()
            .any(|p| p.terminal_workspace)
    );
}

#[test]
fn standalone_terminal_survives_close_and_restore_alongside_same_root_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let paths = persistence::CandidatePaths::for_config_dir(root.join("state"));
    let mut startup = persistence::load_startup_from(paths);
    startup.config.default_directory = root.clone();
    startup.config.shell = "/bin/sh".into();
    startup.config.new_project_inspector_open = true;
    let (mut app, _) = App::boot_from(startup.clone(), LaunchMode::Normal, true);
    let project = app.active_project();
    assert!(project.terminal_workspace);
    assert_eq!(project.name(), "Terminal");
    assert_eq!(
        project.inspector_placement().intent,
        InspectorIntent::Closed
    );
    assert!(project.file_watcher().is_none());
    let id = project.id;
    let first = project.active_terminal_tab_scope().unwrap();
    assert_eq!(project.active_working_directory().unwrap(), root);
    let _ = app.close_project(id);
    let _ = app.retarget_active_project(root.join("state"), false);
    assert_eq!(app.active_project().root(), root);
    let _ = app.split_general_pane_from(first.workspace, SplitAxis::Horizontal);
    let second = app.active_project().active_terminal_tab_scope().unwrap();
    assert_ne!(first.workspace, second.workspace);
    let nested = root.join("nested");
    std::fs::create_dir(&nested).unwrap();
    app.terminal_tab_mut(second).unwrap().working_directory = nested.clone();
    let _ = app.open_project(root.clone(), true);
    assert_eq!(app.workbench.projects.len(), 2);
    assert_ne!(app.active_project().id, id);
    let state = app.workspace_state().unwrap();
    state.validate().unwrap();
    startup.workspace = Some(serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap());
    drop(app);
    let (mut app, _) = App::boot_from(startup.clone(), LaunchMode::Normal, true);
    assert_eq!(app.workbench.projects.len(), 2);
    assert!(!app.active_project().terminal_workspace);
    app.activate_project(id);
    assert_eq!(
        app.active_project().active_terminal_tab_scope(),
        Some(second)
    );
    assert_eq!(
        app.active_project().active_working_directory().unwrap(),
        nested
    );
    let _ = app.sync_terminal_inspector();
    assert!(
        app.active_project()
            .requested_inspector_context_generation()
            .is_none()
    );
    assert!(
        app.active_project_mut()
            .general_at_mut(second.workspace)
            .unwrap()
            .close_tab(second.tab_id)
    );
    assert!(
        app.active_project_mut()
            .general_at_mut(first.workspace)
            .unwrap()
            .close_tab(first.tab_id)
    );
    startup.workspace = app.workspace_state();
    startup.workspace.as_ref().unwrap().validate().unwrap();
    drop(app);
    let (mut app, _) = App::boot_from(startup, LaunchMode::Normal, true);
    assert_eq!(app.active_project().id, id);
    assert!(app.active_project().active_terminal_tab_scope().is_none());
    let _ = app.update_pane_workspace(first.workspace, PaneWorkspaceMessage::AddTab);
    assert_eq!(
        app.active_project().active_working_directory().unwrap(),
        root
    );
}

#[test]
fn background_project_commands_preserve_the_exact_requested_project() {
    let mut fresh = CommandTarget {
        project_id: Some(1),
        ..CommandTarget::default()
    };
    let requested = CommandTarget {
        project_id: Some(9),
        ..CommandTarget::default()
    };
    controllers::workbench::runtime::preserve_requested_project_target(&mut fresh, &requested);
    assert_eq!(fresh.project_id, Some(9));

    controllers::workbench::runtime::preserve_requested_project_target(
        &mut fresh,
        &CommandTarget::default(),
    );
    assert_eq!(fresh.project_id, Some(9));
}

#[test]
fn heterogeneous_review_moves_only_to_an_existing_adjacent_pane() {
    assert_eq!(compatibility::adjacent_pane_index(0, -1, 3), None);
    assert_eq!(compatibility::adjacent_pane_index(0, 1, 3), Some(1));
    assert_eq!(compatibility::adjacent_pane_index(1, -1, 3), Some(0));
    assert_eq!(compatibility::adjacent_pane_index(1, 1, 3), Some(2));
    assert_eq!(compatibility::adjacent_pane_index(2, 1, 3), None);
}

#[test]
fn pane_tab_drag_requires_four_pixels_of_pointer_travel() {
    assert!(!controllers::workbench::tab_drag_threshold_crossed(
        Point::new(10.0, 10.0),
        Point::new(13.0, 10.0),
    ));
    assert!(controllers::workbench::tab_drag_threshold_crossed(
        Point::new(10.0, 10.0),
        Point::new(14.0, 10.0),
    ));
}

#[test]
fn quick_open_destination_follows_exact_originating_pane() {
    use controllers::workbench::{QuickOpenDestination, resolve_quick_open_destination};

    let project_id = 7;
    let active_pane = PaneWorkspaceScope {
        project_id,
        pane_id: WorkspacePaneId(3),
    };
    let focused_pane = PaneWorkspaceScope {
        project_id,
        pane_id: WorkspacePaneId(4),
    };
    let inspector = InspectorWorkspaceScope {
        project_id,
        pane_id: WorkspacePaneId(9),
        instance_id: workspace::InspectorInstanceId(2),
    };
    let pane_exists = |pane: PaneWorkspaceScope| pane == active_pane || pane == focused_pane;
    let general_origin = FocusAddress {
        target: FocusTarget::Editor,
        scope: Some(focused_pane.into()),
        editor_view_id: Some(EditorViewId(12)),
        ..FocusAddress::default()
    };
    assert_eq!(
        resolve_quick_open_destination(
            general_origin,
            project_id,
            active_pane,
            inspector,
            pane_exists,
        ),
        Some(QuickOpenDestination::Pane(focused_pane))
    );

    let inspector_origin = FocusAddress {
        target: FocusTarget::Editor,
        scope: Some(inspector.into()),
        editor_view_id: Some(EditorViewId(13)),
        ..FocusAddress::default()
    };
    assert_eq!(
        resolve_quick_open_destination(
            inspector_origin,
            project_id,
            active_pane,
            inspector,
            pane_exists,
        ),
        Some(QuickOpenDestination::Inspector(inspector))
    );

    assert_eq!(
        resolve_quick_open_destination(
            FocusAddress::default(),
            project_id,
            active_pane,
            inspector,
            pane_exists,
        ),
        Some(QuickOpenDestination::Pane(active_pane))
    );

    let stale_origin = FocusAddress {
        target: FocusTarget::Pane,
        scope: Some(PaneScope {
            project_id: 8,
            pane_id: focused_pane.pane_id,
        }),
        ..FocusAddress::default()
    };
    assert_eq!(
        resolve_quick_open_destination(
            stale_origin,
            project_id,
            active_pane,
            inspector,
            pane_exists,
        ),
        None
    );

    let stale_inspector_origin = FocusAddress {
        target: FocusTarget::Editor,
        scope: Some(inspector.into()),
        inspector_instance_id: Some(workspace::InspectorInstanceId(99)),
        editor_view_id: Some(EditorViewId(14)),
        ..FocusAddress::default()
    };
    assert_eq!(
        resolve_quick_open_destination(
            stale_inspector_origin,
            project_id,
            active_pane,
            inspector,
            pane_exists,
        ),
        None
    );
}

#[test]
fn close_active_inspector_editor_accepts_its_exact_live_target_after_focus_moves() {
    use controllers::workbench::command_focus_context_is_live;

    assert!(command_focus_context_is_live(
        CommandRoute::CloseActiveTab,
        CommandFocusKind::Editor,
        CommandFocusKind::Other,
        true,
    ));
    assert!(!command_focus_context_is_live(
        CommandRoute::CloseActiveTab,
        CommandFocusKind::Editor,
        CommandFocusKind::Other,
        false,
    ));
    assert!(command_focus_context_is_live(
        CommandRoute::CloseActiveTab,
        CommandFocusKind::PaneTab,
        CommandFocusKind::Other,
        false,
    ));
    assert!(command_focus_context_is_live(
        CommandRoute::QuickOpen,
        CommandFocusKind::Pane,
        CommandFocusKind::Other,
        false,
    ));
}

#[test]
fn inspector_folder_picker_starts_at_the_current_inspector_directory() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let custom = root.path().join("custom-inspector");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&custom).unwrap();

    assert_eq!(
        controllers::workbench::inspector_folder_picker_directory(&custom, &project),
        custom
    );

    let missing = root.path().join("removed-inspector");
    assert_eq!(
        controllers::workbench::inspector_folder_picker_directory(&missing, &project),
        project
    );
}

#[test]
fn command_palette_keyboard_scroll_accounts_for_group_headers() {
    use controllers::workbench::command_palette_selection_offset;

    let categories = [
        CommandCategory::Application,
        CommandCategory::Application,
        CommandCategory::Project,
        CommandCategory::Pane,
    ];
    let row_stride = Metrics::COMMAND_PALETTE_ROW + Metrics::SPACE_1;
    let header_stride = Metrics::CONTROL + Metrics::SPACE_1;

    assert_eq!(
        command_palette_selection_offset(&categories, 0, true),
        header_stride
    );
    assert_eq!(
        command_palette_selection_offset(&categories, 1, true),
        header_stride + row_stride
    );
    assert_eq!(
        command_palette_selection_offset(&categories, 2, true),
        header_stride * 2.0 + row_stride * 2.0
    );
    assert_eq!(
        command_palette_selection_offset(&categories, 2, false),
        row_stride * 2.0
    );
}

#[test]
fn pane_tab_close_emits_an_exact_registry_request() {
    let scope = PaneWorkspaceScope {
        project_id: 7,
        pane_id: WorkspacePaneId(3),
    };
    let tab_id = WorkspaceTabId(11);
    assert!(matches!(
        map_scoped_pane_tab_action(scope, PaneTabStripAction::Close(tab_id)),
        Message::Workbench(WorkbenchMessage::CommandRequested(CommandRequest {
            id: CommandId("pane.tab.close"),
            target: CommandTarget {
                project_id: Some(7),
                pane: Some(target_scope),
                tab_id: Some(WorkspaceTabId(11)),
                focus_kind: CommandFocusKind::PaneTab,
                ..
            },
        })) if target_scope == scope
    ));
}

#[test]
fn first_window_scoped_left_release_finishes_a_tab_drag() {
    assert!(matches!(
        pane_tab_drag_event(
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            event::Status::Captured,
            window::Id::unique(),
        ),
        Some(Message::Workbench(WorkbenchMessage::PaneTabDragReleased))
    ));
}

#[test]
fn window_scoped_left_release_ends_inspector_split_drag() {
    assert!(matches!(
        inspector_split_release_event(
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            event::Status::Captured,
            window::Id::unique(),
        ),
        Some(message)
            if matches!(message, Message::Shell(ShellMessage::InspectorSplitEnded))
    ));
    assert!(
        inspector_split_release_event(
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
            event::Status::Ignored,
            window::Id::unique(),
        )
        .is_none()
    );
}

#[test]
fn file_watcher_subscription_identity_includes_root_generation() {
    let (_, receiver) = crossbeam_channel::bounded(1);
    let source = FileEventSource {
        id: 7,
        generation: RootGeneration(1),
        receiver: receiver.clone(),
    };
    let replacement = FileEventSource {
        id: 7,
        generation: RootGeneration(2),
        receiver,
    };
    let mut first = DefaultHasher::new();
    source.hash(&mut first);
    let mut second = DefaultHasher::new();
    replacement.hash(&mut second);
    assert_ne!(first.finish(), second.finish());
}

#[test]
fn adaptive_panel_contract_preserves_canvas_minimum() {
    let utility = ShellLayout::resolve_utility(
        1200.0,
        Some(960.0),
        InspectorUtilityIntent::FollowInspector,
        crate::ui::layout::InspectorUtilityReveal::Closed,
        None,
    );
    assert_eq!(
        utility.presentation,
        InspectorUtilityPresentation::DockedInInspector
    );
    assert!(utility.primary_width >= Metrics::PRIMARY_CANVAS_MIN);
}

#[test]
fn tab_target_widths_are_disjoint_by_construction() {
    let label_width = 148.0;
    let close_width = Metrics::TAB_CLOSE;
    let first = 0.0..label_width;
    let close = label_width..label_width + close_width;
    let next = close.end + Metrics::TAB_TRAILING_INSET
        ..close.end + Metrics::TAB_TRAILING_INSET + label_width;
    assert_eq!(first.end, close.start);
    assert_eq!(close.end + Metrics::TAB_TRAILING_INSET, next.start);
}

#[test]
fn confirmation_router_keeps_one_modal_in_priority_order() {
    assert_eq!(
        ConfirmationSurface::resolve(ConfirmationAvailability {
            window_close: true,
            project_action: true,
            file_delete: true,
            git: true,
            ..ConfirmationAvailability::default()
        }),
        Some(ConfirmationSurface::WindowClose)
    );
    assert_eq!(
        ConfirmationSurface::resolve(ConfirmationAvailability {
            dirty_delete: true,
            file_delete: true,
            git: true,
            ..ConfirmationAvailability::default()
        }),
        Some(ConfirmationSurface::DirtyDelete)
    );
    assert_eq!(
        ConfirmationSurface::resolve(ConfirmationAvailability {
            git: true,
            ..ConfirmationAvailability::default()
        }),
        Some(ConfirmationSurface::Git)
    );
    assert_eq!(
        ConfirmationSurface::resolve(ConfirmationAvailability::default()),
        None
    );
}

#[test]
fn event_source_identity_uses_stable_terminal_runtime_not_receiver_or_pane() {
    let (_tx, rx) = crossbeam_channel::unbounded();
    let scope = TerminalTabScope {
        workspace: PaneWorkspaceScope {
            project_id: 7,
            pane_id: WorkspacePaneId(3),
        },
        tab_id: 11,
    };
    let left = EventSource {
        runtime: scope.into(),
        receiver: rx.clone(),
    };
    let right = EventSource {
        runtime: scope.into(),
        receiver: rx,
    };
    let hash = |source: &EventSource| {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        hasher.finish()
    };
    assert_eq!(hash(&left), hash(&right));

    let (_, receiver) = crossbeam_channel::unbounded();
    let other_project = EventSource {
        runtime: TerminalRuntimeScope {
            project_id: 8,
            tab_id: scope.tab_id,
        },
        receiver: receiver.clone(),
    };
    let other_pane = EventSource {
        runtime: scope.into(),
        receiver,
    };
    let (_sender, receiver) = crossbeam_channel::unbounded();
    let other_tab = EventSource {
        runtime: TerminalRuntimeScope {
            project_id: scope.workspace.project_id,
            tab_id: scope.tab_id + 1,
        },
        receiver,
    };
    assert_ne!(hash(&left), hash(&other_project));
    assert_eq!(hash(&left), hash(&other_pane));
    assert_ne!(hash(&left), hash(&other_tab));
}

#[test]
fn agent_event_source_identity_uses_runtime_generation_not_session_identity() {
    let (_tx, receiver) = crossbeam_channel::unbounded();
    let source = AgentEventSource {
        runtime: AgentRuntimeScope {
            project_id: 7,
            agent_tab_id: 13,
            generation: 1,
        },
        receiver: receiver.clone(),
    };
    let same_runtime_after_session_adoption = AgentEventSource {
        runtime: source.runtime,
        receiver: receiver.clone(),
    };
    let resumed_runtime = AgentEventSource {
        runtime: AgentRuntimeScope {
            generation: 2,
            ..source.runtime
        },
        receiver,
    };
    let hash = |source: &AgentEventSource| {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        hasher.finish()
    };

    assert_eq!(hash(&source), hash(&same_runtime_after_session_adoption));
    assert_ne!(hash(&source), hash(&resumed_runtime));
}

#[test]
fn idle_redraw_subscription_is_visible_terminal_blink_gated() {
    assert!(!should_subscribe_terminal_blink(true, false, false));
    assert!(!should_subscribe_terminal_blink(false, true, true));
    assert!(should_subscribe_terminal_blink(true, true, false));
    assert!(should_subscribe_terminal_blink(true, false, true));
    assert!(!cursor_blink_should_rest(Duration::ZERO));
    assert!(!cursor_blink_should_rest(
        CURSOR_BLINK_REST_AFTER - Duration::from_millis(1)
    ));
    assert!(cursor_blink_should_rest(CURSOR_BLINK_REST_AFTER));
}

#[test]
fn terminal_mouse_bypass_matches_only_the_configured_modifier() {
    assert!(terminal_mouse_bypassed(
        TerminalMouseBypassModifier::Shift,
        keyboard::Modifiers::SHIFT,
    ));
    assert!(!terminal_mouse_bypassed(
        TerminalMouseBypassModifier::Shift,
        keyboard::Modifiers::ALT,
    ));
    assert!(terminal_mouse_bypassed(
        TerminalMouseBypassModifier::Alt,
        keyboard::Modifiers::ALT,
    ));
    assert!(terminal_mouse_bypassed(
        TerminalMouseBypassModifier::Logo,
        keyboard::Modifiers::LOGO,
    ));
    assert!(!terminal_mouse_bypassed(
        TerminalMouseBypassModifier::Disabled,
        keyboard::Modifiers::SHIFT | keyboard::Modifiers::ALT | keyboard::Modifiers::LOGO,
    ));
}

#[test]
fn terminal_wheel_translation_preserves_axes_and_local_direction() {
    let (delta_x, delta_y) =
        normalize_terminal_scroll_delta(0.0, 2.0, TerminalScrollDirection::Natural);
    assert_eq!(
        terminal_wheel_buttons(delta_x, delta_y),
        vec![TerminalMouseButton::WheelUp, TerminalMouseButton::WheelUp]
    );
    let (delta_x, delta_y) =
        normalize_terminal_scroll_delta(-1.0, -1.0, TerminalScrollDirection::Natural);
    assert_eq!(
        terminal_wheel_buttons(delta_x, delta_y),
        vec![
            TerminalMouseButton::WheelDown,
            TerminalMouseButton::WheelRight
        ]
    );
    let (_, natural_y) =
        normalize_terminal_scroll_delta(0.0, 2.0, TerminalScrollDirection::Natural);
    let (_, inverted_y) =
        normalize_terminal_scroll_delta(0.0, 2.0, TerminalScrollDirection::Inverted);
    assert_eq!(terminal_local_scroll_lines(natural_y), 2);
    assert_eq!(terminal_local_scroll_lines(inverted_y), -2);
    assert_eq!(
        terminal_wheel_buttons(0.0, natural_y),
        vec![TerminalMouseButton::WheelUp, TerminalMouseButton::WheelUp]
    );
    assert_eq!(
        terminal_wheel_buttons(0.0, inverted_y),
        vec![
            TerminalMouseButton::WheelDown,
            TerminalMouseButton::WheelDown
        ]
    );
    assert_eq!(terminal_local_scroll_lines(0.0), 0);
}

#[test]
fn long_chrome_paths_preserve_the_meaningful_tail() {
    let path = Path::new("/private/tmp/ultra-iced-acceptance/fixture/iced-alpha");
    assert_eq!(compact_path(path), "…/fixture/iced-alpha");
}

#[test]
fn worktree_paths_use_one_compact_nonwrapping_tail() {
    let path =
        Path::new("/private/tmp/ultra-iced-8b3-review/fixture/git-repository-linked-detached");
    assert_eq!(
        compact_worktree_path(path),
        "…/git-repository-linked-detached"
    );
}

#[test]
fn project_rail_paths_truncate_the_middle_and_preserve_both_ends() {
    let path = "~/Development/clients/very-long-project-name/ultra-terminal";
    let truncated = middle_truncate(path, 28);
    assert_eq!(truncated.chars().count(), 28);
    assert!(truncated.starts_with("~/Develop"));
    assert!(truncated.ends_with("/ultra-terminal"));
    assert_eq!(
        middle_truncate("~/Development/ultra-terminal", 44),
        "~/Development/ultra-terminal"
    );
}

#[test]
fn project_row_summary_combines_language_and_git_line_counts() {
    assert_eq!(
        format_project_row_summary(
            Some("Rust"),
            Some((18, 4, 3)),
            &FileIndexStatus::Ready {
                files: 20,
                partial: false
            },
        ),
        controls::ProjectRowMetadata::GitChanges {
            language: Some("Rust".to_owned()),
            added: 18,
            removed: 4,
        }
    );
    assert_eq!(
        format_project_row_summary(
            Some("Rust"),
            Some((0, 0, 0)),
            &FileIndexStatus::Ready {
                files: 20,
                partial: false
            },
        ),
        controls::ProjectRowMetadata::plain("Rust · clean")
    );
    assert_eq!(
        format_project_row_summary(
            Some("Rust"),
            Some((0, 0, 1)),
            &FileIndexStatus::Ready {
                files: 20,
                partial: false
            },
        ),
        controls::ProjectRowMetadata::plain("Rust · 1 change")
    );
    assert_eq!(
        format_project_row_summary(
            None,
            None,
            &FileIndexStatus::Ready {
                files: 1,
                partial: false
            }
        ),
        controls::ProjectRowMetadata::plain("1 file")
    );
}

#[test]
fn structured_diff_hunks_map_to_editor_gutter_annotations() {
    use crate::git::{DiffHunk, DiffLine, DiffLineKind, GitDiff, LineRange};

    let diff = GitDiff {
        path: PathBuf::from("src/main.rs"),
        source: DiffSource::Unstaged,
        file_header: Vec::new(),
        hunks: vec![
            DiffHunk {
                old_range: LineRange { start: 4, count: 1 },
                new_range: LineRange { start: 4, count: 1 },
                lines: vec![
                    DiffLine {
                        old_line: Some(4),
                        new_line: None,
                        kind: DiffLineKind::Removed,
                        text: "old".into(),
                    },
                    DiffLine {
                        old_line: None,
                        new_line: Some(4),
                        kind: DiffLineKind::Added,
                        text: "new".into(),
                    },
                ],
                raw: Vec::new(),
                fingerprint: crate::git::GitHunkFingerprint([0; 32]),
            },
            DiffHunk {
                old_range: LineRange {
                    start: 10,
                    count: 1,
                },
                new_range: LineRange {
                    start: 10,
                    count: 0,
                },
                lines: vec![DiffLine {
                    old_line: Some(10),
                    new_line: None,
                    kind: DiffLineKind::Removed,
                    text: "deleted".into(),
                }],
                raw: Vec::new(),
                fingerprint: crate::git::GitHunkFingerprint([1; 32]),
            },
        ],
    };
    assert_eq!(
        annotations_for_diff(&diff),
        vec![
            CodeAnnotation::GutterChange {
                line: 3,
                kind: GitChangeKind::Modified,
            },
            CodeAnnotation::GutterChange {
                line: 9,
                kind: GitChangeKind::Deleted,
            },
        ]
    );
}

#[test]
fn conflict_markers_map_to_semantic_editor_line_bands() {
    use crate::ui::code_surface::ConflictLineKind;

    let annotations = annotations_for_conflict_content(
        "<<<<<<< HEAD\nmain\n||||||| base\nbase\n=======\nside\n>>>>>>> incoming\n",
    );
    let bands = annotations
        .iter()
        .filter_map(|annotation| {
            let CodeAnnotation::ConflictLine { line, kind } = annotation else {
                return None;
            };
            Some((*line, *kind))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        bands,
        vec![
            (0, ConflictLineKind::Marker),
            (1, ConflictLineKind::Target),
            (2, ConflictLineKind::Marker),
            (3, ConflictLineKind::Base),
            (4, ConflictLineKind::Marker),
            (5, ConflictLineKind::Incoming),
            (6, ConflictLineKind::Marker),
        ]
    );
}

#[test]
fn fixture_git_mode_remains_available_before_root_preparation() {
    assert_eq!(
        fixture_inspector_mode(FixtureInspector::Git, false),
        InspectorMode::Git
    );
    assert_eq!(
        fixture_inspector_mode(FixtureInspector::Git, true),
        InspectorMode::Git
    );
}

#[test]
fn normal_geometry_replaces_restored_bounds_and_preserves_negative_coordinates() {
    let state = merge_window_geometry(
        PersistedWindowState::default(),
        CompletedGeometrySample {
            purpose: GeometrySamplePurpose::Debounced,
            size: Size::new(1728.0, 980.0),
            position: Some(Point::new(-1680.0, 40.0)),
            maximized: false,
            mode: window::Mode::Windowed,
        },
    );
    assert_eq!(
        state.normal_size,
        LogicalSize {
            width: 1728.0,
            height: 980.0
        }
    );
    assert_eq!(
        state.normal_position,
        Some(LogicalPoint {
            x: -1680.0,
            y: 40.0
        })
    );
}

#[test]
fn maximized_and_fullscreen_samples_do_not_replace_normal_bounds() {
    let original = PersistedWindowState {
        normal_size: LogicalSize {
            width: 1440.0,
            height: 900.0,
        },
        normal_position: Some(LogicalPoint { x: 80.0, y: 60.0 }),
        maximized: false,
        fullscreen: false,
    };
    let maximized = merge_window_geometry(
        original,
        CompletedGeometrySample {
            purpose: GeometrySamplePurpose::Debounced,
            size: Size::new(2560.0, 1415.0),
            position: Some(Point::ORIGIN),
            maximized: true,
            mode: window::Mode::Windowed,
        },
    );
    assert_eq!(maximized.normal_size, original.normal_size);
    assert_eq!(maximized.normal_position, original.normal_position);
    assert!(maximized.maximized);

    let fullscreen = merge_window_geometry(
        maximized,
        CompletedGeometrySample {
            purpose: GeometrySamplePurpose::Close,
            size: Size::new(2560.0, 1440.0),
            position: None,
            maximized: false,
            mode: window::Mode::Fullscreen,
        },
    );
    assert_eq!(fullscreen.normal_size, original.normal_size);
    assert_eq!(fullscreen.normal_position, original.normal_position);
    assert!(fullscreen.fullscreen);
}

#[test]
fn fixture_launches_ignore_saved_position() {
    let state = PersistedWindowState {
        normal_position: Some(LogicalPoint { x: 120.0, y: 80.0 }),
        ..PersistedWindowState::default()
    };
    assert!(matches!(
        initial_window_position(
            state,
            &LaunchMode::UiFixture {
                root: PathBuf::from("/tmp/fixture"),
                workbench_scenario: None
            }
        ),
        window::Position::Default
    ));
}

#[test]
fn workspace_preview_editor_activates_on_click_but_not_hover() {
    assert!(!workspace_preview_editor_activates(
        &iced_code_editor::Message::MouseHover(Point::ORIGIN)
    ));
    assert!(workspace_preview_editor_activates(
        &iced_code_editor::Message::MouseClick(
            Point::ORIGIN,
            iced::advanced::mouse::click::Kind::Single,
        )
    ));
    assert!(workspace_preview_editor_activates(
        &iced_code_editor::Message::CanvasFocusGained
    ));
}

#[test]
fn pane_activation_preserves_exact_child_focus_but_not_generic_pane_focus() {
    let scope = PaneScope {
        project_id: 7,
        pane_id: WorkspacePaneId(3),
    };
    let terminal = FocusAddress {
        target: FocusTarget::Terminal,
        scope: Some(scope),
        terminal_tab_id: Some(20),
        ..FocusAddress::default()
    };
    assert!(pane_activation_preserves_child_focus(terminal, scope));

    let agent = FocusAddress {
        target: FocusTarget::Agent,
        scope: Some(scope),
        agent_tab_id: Some(21),
        ..FocusAddress::default()
    };
    assert!(pane_activation_preserves_child_focus(agent, scope));

    let editor = FocusAddress {
        target: FocusTarget::Editor,
        scope: Some(scope),
        editor_view_id: Some(EditorViewId(12)),
        ..FocusAddress::default()
    };
    assert!(pane_activation_preserves_child_focus(editor, scope));

    let preview = FocusAddress {
        target: FocusTarget::Preview,
        scope: Some(scope),
        preview_view_id: Some(PreviewViewId(3)),
        ..FocusAddress::default()
    };
    assert!(pane_activation_preserves_child_focus(preview, scope));

    let preview_location = FocusAddress {
        target: FocusTarget::PreviewLocation,
        scope: Some(scope),
        preview_view_id: Some(PreviewViewId(4)),
        ..FocusAddress::default()
    };
    assert!(pane_activation_preserves_child_focus(
        preview_location,
        scope
    ));

    for target in [FocusTarget::Inspector, FocusTarget::InspectorUtility] {
        assert!(pane_activation_preserves_child_focus(
            FocusAddress {
                target,
                scope: Some(scope),
                ..FocusAddress::default()
            },
            scope
        ));
    }

    let generic = FocusAddress {
        target: FocusTarget::Pane,
        scope: Some(scope),
        ..FocusAddress::default()
    };
    assert!(!pane_activation_preserves_child_focus(generic, scope));

    assert!(!pane_activation_preserves_child_focus(
        editor,
        PaneScope {
            project_id: 7,
            pane_id: WorkspacePaneId(4),
        }
    ));
}

#[test]
fn visible_tab_resolves_its_own_focus_in_a_mixed_pane() {
    let scope = PaneWorkspaceScope {
        project_id: 7,
        pane_id: WorkspacePaneId(3),
    };
    let mut pane = workspace::PaneWorkspace {
        tabs: Vec::new(),
        active_tab_id: None,
        presentation: Default::default(),
    };
    let editor = pane.open_editor(EditorViewId(11));
    pane.open_preview(PreviewViewId(12));
    let target = |pane: &workspace::PaneWorkspace| {
        PaneFocusTarget::from_tab(scope, pane.active_workspace_tab().unwrap())
    };
    assert!(
        matches!(target(&pane), PaneFocusTarget::Preview(owner, PreviewViewId(12)) if owner == scope)
    );
    assert!(pane.select_workspace_tab(editor));
    assert!(
        matches!(target(&pane), PaneFocusTarget::Editor(view) if view.view_id == EditorViewId(11) && view.pane_id == scope.pane_id)
    );
}

#[test]
fn rendered_document_has_a_focus_cue_without_source_keyboard_ownership() {
    let view = EditorViewScope {
        project_id: 7,
        pane_id: WorkspacePaneId(3),
        view_id: EditorViewId(11),
    };
    let mut focus = FocusController::default();
    for target in [FocusTarget::Pane, FocusTarget::Inspector] {
        focus.set_address(FocusAddress {
            target,
            scope: Some(view.into()),
            editor_view_id: Some(view.view_id),
            ..FocusAddress::default()
        });
        assert!(focus.is_document(view));
        assert!(pane_activation_preserves_child_focus(
            focus.address(),
            view.into()
        ));
        assert!(focus.editor_scope().is_none());
        focus.capture_editor_overlay(FocusTarget::LanguageSelector, view);
        assert!(!focus.is_document(view));
        focus.dismiss(FocusTarget::LanguageSelector);
        assert!(focus.is_document(view));
    }
}

#[test]
fn move_terminal_to_project_preserves_session_and_original_event_stream() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut startup = persistence::load_startup_from(persistence::CandidatePaths::for_config_dir(
        root.join("state"),
    ));
    startup.config.default_directory = root.clone();
    startup.config.shell = "/bin/sh".into();
    let (mut app, _) = App::boot_from(startup.clone(), LaunchMode::Normal, true);
    app.shell.tour = None;
    let first = app.active_project().active_terminal_tab_scope().unwrap();
    let runtime = first.into();
    let engine = app.terminal_tab_mut(first).unwrap().engine.clone();
    let nested = root.join("nested");
    app.terminal_tab_mut(first).unwrap().working_directory = nested.clone();
    let id = app
        .active_project()
        .general_at(first.workspace)
        .unwrap()
        .active_workspace_tab()
        .unwrap()
        .id;
    let request =
        || map_scoped_pane_tab_action(first.workspace, PaneTabStripAction::MoveToNewProject(id));
    let _ = app.update(request());
    assert!(
        app.shell.state.status.contains("unavailable"),
        "{}",
        app.shell.state.status
    );
    assert_eq!(app.workbench.projects.len(), 1);
    assert_eq!(
        app.active_project().active_terminal_tab_scope(),
        Some(first)
    );
    std::fs::create_dir(&nested).unwrap();
    let _ = app.update(request());
    assert_eq!(app.workbench.projects.len(), 2);
    assert!(app.workbench.projects[0].terminal_workspace);
    assert!(
        app.workbench.projects[0]
            .active_terminal_tab_scope()
            .is_none()
    );
    assert_eq!(app.active_project().root(), nested);
    let moved = app.active_project().active_terminal_tab_scope().unwrap();
    assert_eq!(moved.tab_id, first.tab_id);
    assert_eq!(
        app.active_project().terminal_scope_for_runtime(runtime),
        Some(moved)
    );
    let _ = app.update(Message::Workbench(WorkbenchMessage::TerminalRuntimeEvent(
        runtime,
        TerminalEvent::DirectoryChanged(root.clone()),
    )));
    assert_eq!(
        app.active_project().active_working_directory().unwrap(),
        root
    );
    assert!(std::sync::Arc::ptr_eq(
        &engine,
        &app.terminal_tab_mut(moved).unwrap().engine
    ));
    let _ = app.update(request());
    assert_eq!(app.workbench.projects.len(), 2);
    let state = app.workspace_state().unwrap();
    state.validate().unwrap();
    startup.workspace = Some(state);
    drop(app);
    let (restored, _) = App::boot_from(startup, LaunchMode::Normal, true);
    assert_eq!(restored.active_project().root(), nested);
    assert!(
        restored.workbench.projects[0]
            .active_terminal_tab_scope()
            .is_none()
    );
}

#[test]
fn move_terminal_again_from_split_keeps_sibling_and_routes_after_source_closes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut startup = persistence::load_startup_from(persistence::CandidatePaths::for_config_dir(
        root.join("state"),
    ));
    startup.config.default_directory = root.clone();
    startup.config.shell = "/bin/sh".into();
    let (mut app, _) = App::boot_from(startup, LaunchMode::Normal, true);
    app.shell.tour = None;
    app.config.collapse_empty_pane_after_tab_move = true;
    let sibling = app.active_project().active_terminal_tab_scope().unwrap();
    let _ = app.split_general_pane_from(sibling.workspace, SplitAxis::Horizontal);
    let second = app.active_project().active_terminal_tab_scope().unwrap();
    let runtime = second.into();
    let _ = app.update(app.command_message("project.move-terminal"));
    assert_eq!(app.workbench.projects.len(), 2);
    assert!(app.terminal_tab_mut(sibling).is_some());
    assert!(
        app.workbench.projects[0]
            .general_at(second.workspace)
            .is_none()
    );
    let intermediate = app.active_project().id;
    let _ = app.update(app.command_message("project.move-terminal"));
    assert_eq!(app.workbench.projects.len(), 3);
    let _ = app.close_project(intermediate);
    assert_eq!(app.workbench.projects.len(), 2);
    let moved = app.active_project().active_terminal_tab_scope().unwrap();
    assert_eq!(moved.tab_id, second.tab_id);
    assert_eq!(
        app.active_project().terminal_scope_for_runtime(runtime),
        Some(moved)
    );
    app.workspace_state().unwrap().validate().unwrap();
}

#[test]
fn project_picker_keeps_search_on_cancel_and_accepts_another_folder() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let projects = root.join("projects");
    let other = root.join("elsewhere");
    std::fs::create_dir(&projects).unwrap();
    std::fs::create_dir(&other).unwrap();
    let mut startup = persistence::load_startup_from(persistence::CandidatePaths::for_config_dir(
        root.join("state"),
    ));
    startup.config.default_directory = projects.clone();
    startup.config.shell = "/bin/sh".into();
    let (mut app, _) = App::boot_from(startup, LaunchMode::Normal, true);
    app.shell.tour = None;
    let _ = app.update(app.command_message("project.open"));
    assert!(app.shell.state.project_picker.open);
    assert_eq!(app.shell.state.project_picker.root, projects);
    let _ = app.update(Message::ProjectPickerChanged("sample".into()));
    // Leave the native dialog task unpolled and supply its result directly.
    let _ = app.update(Message::ChooseProjectFolderRequested);
    let _ = app.update(Message::ProjectFolderSelected(None));
    assert!(app.shell.state.project_picker.open);
    assert_eq!(app.shell.state.project_picker.query, "sample");
    assert!(app.active_project().terminal_workspace);
    let _ = app.update(Message::ChooseProjectFolderRequested);
    let _ = app.update(Message::ProjectFolderSelected(Some(other.clone())));
    assert!(!app.shell.state.project_picker.open);
    assert_eq!(app.active_project().root(), other);
    assert_eq!(app.config.default_directory, projects);
}

#[test]
fn terminal_find_command_and_attention_stay_with_the_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut startup = persistence::load_startup_from(persistence::CandidatePaths::for_config_dir(
        dir.path().join("states"),
    ));
    startup.config.shell = "/bin/sh".into();
    startup.config.default_directory = dir.path().to_owned();
    assert!(!startup.config.activity_notifications);
    let (mut app, _) = App::boot_from(startup, LaunchMode::Normal, true);
    app.shell.tour = None;
    let scope = app.active_project().active_terminal_tab_scope().unwrap();
    app.transfer_terminal_focus(scope);
    let _ = app.update(app.command_message("editor.find"));
    assert_eq!(
        app.workbench.terminal_find.as_ref().map(|s| s.scope),
        Some(PtyTabScope::Terminal(scope))
    );
    let _ = app.update(Message::TerminalFind(terminal_tools::Action::Close));
    assert!(app.workbench.terminal_find.is_none());
    app.window.focused = false;
    let _ = app.apply_scoped_terminal_event(scope, TerminalEvent::CommandStarted("false".into()));
    assert_eq!(
        app.active_project().attention(),
        Some(workspace::Attention::Running)
    );
    let _ = app.apply_scoped_terminal_event(
        scope,
        TerminalEvent::CommandFinished {
            osc: false,
            status: Some(1),
            elapsed: Duration::from_secs(2),
            output: None,
        },
    );
    assert_eq!(
        app.active_project().attention(),
        Some(workspace::Attention::Failed)
    );
    let _ = app.apply_scoped_terminal_event(scope, TerminalEvent::Bell);
    assert_eq!(
        app.active_project().attention(),
        Some(workspace::Attention::Bell)
    );
    app.window.focused = true;
    let _ = app.update(Message::TerminalFind(terminal_tools::Action::Close));
    assert_eq!(app.active_project().attention(), None);
}

// Run the real Zsh bootstrap with an isolated HOME without mutating process-wide
// environment variables in the parallel test runner.
#[cfg(target_os = "macos")]
#[test]
fn mouse_selection_leaves_zle_cursor_and_input_alone() {
    use keyboard::key::{Code, Named, Physical};
    const CHILD: &str = "UT_PROMPT_DRAG_FIXTURE";
    let dir = tempfile::tempdir().unwrap();
    if std::env::var_os(CHILD).is_none() {
        std::fs::write(dir.path().join(".zshrc"), "bindkey -e\nPROMPT='test> '\n").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::tests::mouse_selection_leaves_zle_cursor_and_input_alone",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HOME", dir.path())
            .env("ZDOTDIR", dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let mut startup = persistence::load_startup_from(persistence::CandidatePaths::for_config_dir(
        dir.path().join("state"),
    ));
    startup.config.shell = "/bin/zsh".into();
    startup.config.prompt_editing = true;
    startup.config.default_directory = dir.path().into();
    let (mut app, _) = App::boot_from(startup, LaunchMode::Normal, true);
    app.shell.tour = None;
    let scope = app.active_project().active_terminal_tab_scope().unwrap();
    app.transfer_terminal_focus(scope);
    let engine = app.terminal_tab_mut(scope).unwrap().engine.clone();
    let wait = |line: &str| {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            let mut e = engine.lock().unwrap();
            e.drain();
            let screen = e.snapshot();
            if (line == "test>" || e.editing_prompt())
                && screen.plain_text().lines().any(|s| s.trim_end() == line)
            {
                break screen.cursor;
            }
            assert!(
                Instant::now() < until,
                "Expected {line:?}, got {:?}",
                screen.plain_text()
            );
            drop(e);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let (row, x) = wait("test>");
    app.send_terminal(scope, TerminalInput::Text("echo cake pie".into()));
    wait("test> echo cake pie");
    for (start, end, selected) in [(5, 5, None), (5, 8, Some("cake")), (8, 5, Some("cake"))] {
        let canvas = {
            let mut e = engine.lock().unwrap();
            TerminalCanvas {
                cache_identity: 1,
                snapshot: e.snapshot_shared(),
                interaction: e.interaction_snapshot(),
                theme: palette::terminal_theme_with_focus(true),
                performance: e.performance_counters(),
                font_size: 14.,
                cell_width: 8.,
                row_height: 18.,
                focused: true,
                cursor_visible: true,
                native_caret: false,
                selection: None,
                matches: vec![],
                pointer_captured: false,
                application_mouse_reporting: false,
                report_any_motion: false,
                command_modifier: false,
                font: font::terminal_font(),
                font_metrics: font::terminal_metrics(),
            }
        };
        let mut state = crate::terminal_canvas::CanvasState::default();
        let bounds = iced::Rectangle {
            x: 80.,
            y: 60.,
            width: 960.,
            height: 700.,
        };
        for (index, offset) in [start, end, end].into_iter().enumerate() {
            let pos = iced::Point::new(
                bounds.x + (f32::from(x + offset) + 0.5) * 8.,
                bounds.y + (f32::from(row) + 0.5) * 18.,
            );
            let event = iced::Event::Mouse(match index {
                0 => mouse::Event::ButtonPressed(mouse::Button::Left),
                1 => mouse::Event::CursorMoved { position: pos },
                _ => mouse::Event::ButtonReleased(mouse::Button::Left),
            });
            let msg = iced::widget::canvas::Program::update(
                &canvas,
                &mut state,
                &event,
                bounds,
                mouse::Cursor::Available(pos),
            )
            .unwrap()
            .into_inner()
            .0
            .unwrap();
            let _ = app.update(Message::PaneWorkspaceScoped(
                scope.workspace,
                Box::new(PaneWorkspaceMessage::Canvas(scope.tab_id, msg)),
            ));
        }
        assert_eq!(app.selected_text(scope).as_deref(), selected);
    }
    // The drag is for copying. All edits must still land at the shell cursor.
    for (key, code, text, expected) in [
        (
            keyboard::Key::Named(Named::Backspace),
            Code::Backspace,
            None,
            "test> echo cake pi",
        ),
        (
            keyboard::Key::Character("e".into()),
            Code::KeyE,
            Some("e".into()),
            "test> echo cake pie",
        ),
    ] {
        let _ = app.update(Message::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text,
            repeat: false,
        }));
        wait(expected);
    }
    let _ = app.update(Message::PasteLoaded(scope, Some(" now".into())));
    wait("test> echo cake pie now");
}
