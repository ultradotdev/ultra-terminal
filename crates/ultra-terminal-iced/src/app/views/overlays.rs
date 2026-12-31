use super::*;
use crate::app::controllers::workbench::command_palette_results_height;
use iced::widget::{
    checkbox, column, container, float, mouse_area, opaque, row, scrollable, space, stack, text,
};

fn git_repository_branch_selector<'a>(
    git: &'a crate::git::GitWorkspaceState,
    snapshot: &'a crate::git::GitSnapshot,
    kind: crate::git::GitRepositoryDialogKind,
) -> Element<'a, Message> {
    let matches = &git.branch_filter_matches;
    let plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(
        matches.len(),
        36.0,
        0.0,
        git.branch_scroll_y,
        216.0,
    );
    let mut rows = column![].spacing(0);
    let mut has_detached_matches = false;
    let source_selector = matches!(kind, crate::git::GitRepositoryDialogKind::MergeBranch)
        && git.repository_selector_role == crate::git::GitBranchSelectorRole::Source;
    if source_selector {
        let query = git.branch_filter_query.trim().to_lowercase();
        let detached = snapshot
            .worktrees
            .iter()
            .filter(|worktree| worktree.branch.is_none())
            .filter(|worktree| {
                query.is_empty()
                    || worktree
                        .path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query)
                    || worktree.head.to_lowercase().contains(&query)
                    || "detached worktree".contains(&query)
            })
            .collect::<Vec<_>>();
        if !detached.is_empty() {
            has_detached_matches = true;
            rows = rows.push(controls::menu_empty_row(format!(
                "Detached worktrees · {}",
                detached.len()
            )));
            for worktree in detached {
                let short_oid = worktree.head.chars().take(8).collect::<String>();
                let label = format!(
                    "Detached {short_oid} · {}",
                    compact_worktree_path(&worktree.path)
                );
                let selected = git.repository_selected_source_worktree.as_deref()
                    == Some(worktree.path.as_path());
                rows = rows.push(controls::menu_icon_row(
                    Icon::Folder,
                    label,
                    Message::GitRepositoryDetachedWorktreeChosen(
                        worktree.path.clone(),
                        worktree.head.clone(),
                    ),
                    selected,
                ));
            }
        }
    }
    if plan.leading_space > 0.0 {
        rows = rows.push(space().height(plan.leading_space));
    }
    if matches.is_empty() && !has_detached_matches {
        rows = rows.push(controls::menu_empty_row(if git.branch_filter_pending {
            "Searching branches…"
        } else {
            "No matching local branches"
        }));
    } else {
        for matched in &matches[plan.range.clone()] {
            if let Some(section) = matched.section.as_ref() {
                let label = match section {
                    crate::git::GitBranchCatalogSection::Local => {
                        format!("Local branches · {}", matched.count)
                    }
                    crate::git::GitBranchCatalogSection::Remote => {
                        format!("Remote branches · {}", matched.count)
                    }
                };
                rows = rows.push(controls::menu_empty_row(label));
                continue;
            }
            let current = !matched.remote && matched.name == snapshot.branch;
            let checked_out_worktree = (!matched.remote)
                .then(|| {
                    snapshot.worktrees.iter().find(|worktree| {
                        !worktree.current
                            && worktree.branch.as_deref() == Some(matched.name.as_str())
                    })
                })
                .flatten();
            let checked_out_elsewhere = checked_out_worktree.is_some();
            let merge_target = matches!(kind, crate::git::GitRepositoryDialogKind::MergeBranch)
                && git.repository_selector_role == crate::git::GitBranchSelectorRole::Target;
            let unavailable = matched.remote
                || (current && !matches!(kind, crate::git::GitRepositoryDialogKind::MergeBranch))
                || (checked_out_elsewhere
                    && matches!(
                        kind,
                        crate::git::GitRepositoryDialogKind::CreateWorktree
                            | crate::git::GitRepositoryDialogKind::DeleteMergedBranch
                    ))
                || (checked_out_elsewhere && merge_target);
            if checked_out_elsewhere && !merge_target && !source_selector && !matched.remote {
                let worktree = checked_out_worktree.expect("checked-out worktree");
                rows = rows.push(controls::menu_icon_row(
                    Icon::Folder,
                    format!("{} · Open worktree", matched.name),
                    Message::GitWorktreeOpenRequested(worktree.path.clone()),
                    false,
                ));
            } else if unavailable {
                let reason = if matched.remote {
                    "remote only; create a local tracking branch first"
                } else if current {
                    "current branch"
                } else {
                    "checked out in another worktree"
                };
                rows = rows.push(controls::menu_empty_row(format!(
                    "{} · {reason}",
                    matched.name
                )));
            } else {
                let selected = match kind {
                    crate::git::GitRepositoryDialogKind::MergeBranch => match git
                        .repository_selector_role
                    {
                        crate::git::GitBranchSelectorRole::Source => {
                            git.repository_selected_source.as_deref() == Some(matched.name.as_str())
                        }
                        crate::git::GitBranchSelectorRole::Target => {
                            git.repository_selected_target.as_deref() == Some(matched.name.as_str())
                        }
                    },
                    crate::git::GitRepositoryDialogKind::DeleteMergedBranch => {
                        git.repository_selected_source.as_deref() == Some(matched.name.as_str())
                    }
                    _ => {
                        git.repository_primary_input.trim() == matched.name
                            || git.repository_secondary_input.trim() == matched.name
                    }
                };
                rows = rows.push(controls::menu_icon_row(
                    Icon::Git,
                    matched.name.clone(),
                    Message::GitRepositoryBranchChosen(matched.name.clone()),
                    selected,
                ));
            }
        }
    }
    if plan.trailing_space > 0.0 {
        rows = rows.push(space().height(plan.trailing_space));
    }
    scrollable(rows)
        .style(palette::scrollable)
        .height(Length::Fixed(216.0))
        .on_scroll(|viewport| {
            Message::GitBranchViewportChanged(
                viewport.absolute_offset().y,
                viewport.bounds().height,
            )
        })
        .into()
}

fn git_repository_worktree_selector<'a>(
    git: &'a crate::git::GitWorkspaceState,
    snapshot: &'a crate::git::GitSnapshot,
) -> Element<'a, Message> {
    let plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(
        snapshot.worktrees.len(),
        44.0,
        0.0,
        git.branch_scroll_y,
        220.0,
    );
    let mut rows = column![].spacing(0);
    if plan.leading_space > 0.0 {
        rows = rows.push(space().height(plan.leading_space));
    }
    for worktree in &snapshot.worktrees[plan.range.clone()] {
        let label = worktree.branch.as_ref().map_or_else(
            || format!("Detached · {}", compact_worktree_path(&worktree.path)),
            |branch| format!("{branch} · {}", compact_worktree_path(&worktree.path)),
        );
        if worktree.current {
            rows = rows.push(controls::menu_empty_row(format!(
                "{label} · current project cannot remove itself"
            )));
        } else if worktree.locked {
            rows = rows.push(controls::menu_empty_row(format!("{label} · locked")));
        } else {
            rows = rows.push(controls::menu_icon_row(
                Icon::Folder,
                label,
                Message::GitRepositoryWorktreeChosen(worktree.path.clone()),
                git.repository_primary_input.trim() == worktree.path.to_string_lossy(),
            ));
        }
    }
    if plan.trailing_space > 0.0 {
        rows = rows.push(space().height(plan.trailing_space));
    }
    scrollable(rows)
        .style(palette::scrollable)
        .height(Length::Fixed(220.0))
        .on_scroll(|viewport| {
            Message::GitBranchViewportChanged(
                viewport.absolute_offset().y,
                viewport.bounds().height,
            )
        })
        .into()
}

impl App {
    pub(in crate::app) fn shell_overlay_view_at_size(
        &self,
        live_size: Size,
    ) -> Option<Element<'_, Message>> {
        if !self.shell.state.project_rail_reveal.reveal().is_open()
            && !self.shell.state.motion.project_drawer.is_rendered()
        {
            return None;
        }
        let width = ShellLayout::expanded_project_rail_width(
            self.config.project_rail_width_px,
            live_size.width,
        );
        let offset = -self.shell.state.motion.project_drawer.offset(width);
        let rail = mouse_area(opaque(controls::DrawerSurface::view(
            self.project_overlay_panel(width),
            width,
            DrawerEdge::Trailing,
        )))
        .on_enter(Message::ProjectRailEntered)
        .on_exit(Message::ProjectRailExited);
        let panel = float(
            column![
                space().height(primitives::StructuralRowRole::WindowTitlebar.height()),
                container(rail).width(width).height(Length::Fill),
            ]
            .spacing(0)
            .width(width)
            .height(Length::Fill),
        )
        .translate(move |_, _| Vector::new(offset, 0.0));
        Some(panel.into())
    }

    pub(in crate::app) fn overlay_view(&self) -> Option<Element<'_, Message>> {
        None
    }

    pub(in crate::app) fn modal_overlay_view(&self) -> Option<Element<'_, Message>> {
        self.product_migration_recovery_overlay_view()
            .or_else(|| self.confirmation_overlay_view())
            .or_else(|| self.git_branch_create_overlay_view())
            .or_else(|| self.git_repository_dialog_overlay_view())
            .or_else(|| self.git_commit_overlay_view())
            .or_else(|| self.project_picker_overlay_view())
            .or_else(|| self.quick_open_overlay_view())
            .or_else(|| self.command_palette_overlay_view())
    }

    fn product_migration_recovery_overlay_view(&self) -> Option<Element<'_, Message>> {
        let failure = self.shell.product_migration_failure.as_ref()?;
        let (title, body, actions): (&str, String, Element<'_, Message>) = if self
            .shell
            .product_migration_start_fresh_confirmation
        {
            (
                concat!("Start with fresh ", env!("ULTRA_PRODUCT_NAME"), " state?"),
                format!(
                    "Current stable state will be moved into a timestamped backup. Preview and legacy source data will remain untouched.\n\nData folder: {}",
                    self.paths.config_dir.display()
                ),
                row![
                    controls::action_button(
                        "Cancel",
                        Message::ProductMigrationStartFreshCancelled,
                        ActionKind::Neutral,
                    ),
                    controls::action_button(
                        "Preserve and Start Fresh",
                        Message::ProductMigrationStartFreshConfirmed,
                        ActionKind::Danger,
                    ),
                ]
                .spacing(Metrics::SPACE_2)
                .into(),
            )
        } else {
            (
                concat!(env!("ULTRA_PRODUCT_NAME"), " could not migrate its data"),
                format!(
                    "Your existing data has not been discarded. Persistence is paused until this is resolved.\n\n{}\n\nData folder: {}",
                    failure.message,
                    self.paths.config_dir.display()
                ),
                column![
                    row![
                        controls::action_button(
                            "Retry Migration",
                            Message::ProductMigrationRetry,
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Reveal Data Folder",
                            Message::ProductMigrationRevealDataFolder,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2),
                    row![
                        controls::action_button(
                            "Start Fresh",
                            Message::ProductMigrationStartFreshRequested,
                            ActionKind::Danger,
                        ),
                        controls::action_button(
                            "Quit",
                            Message::ProductMigrationQuit,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2),
                ]
                .spacing(Metrics::SPACE_2)
                .into(),
            )
        };
        let content = column![text(body).size(Typography::PRIMARY)].spacing(Metrics::SPACE_3);
        let dialog = controls::form_dialog(title, content, actions);
        let scrim = container("")
            .width(Length::Fill)
            .height(Length::Fill)
            .style(palette::scrim);
        let positioned = container(opaque(dialog))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill);
        Some(stack![scrim, positioned].into())
    }

    pub(in crate::app) fn git_commit_overlay_view(&self) -> Option<Element<'_, Message>> {
        let scope = self.active_project().inspector_scope();
        let git = &self.active_project().inspector_at(scope)?.git;
        if !git.commit_modal_open {
            return None;
        }
        let catalog = &self.active_project().git_repository().catalog;
        let staged_count = catalog.staged_indices().len();
        let enabled = !git.commit_draft.subject.trim().is_empty() && staged_count > 0;
        let request = crate::git::GitCommitRequest {
            subject: git.commit_draft.subject.clone(),
            body: git.commit_draft.body.clone(),
            staged_fingerprint: self
                .active_project()
                .git_repository()
                .mutation_fingerprint(),
        };
        let commit: Element<'_, Message> = if enabled {
            controls::action_button(
                "Commit",
                Message::GitMutationRequested(crate::git::GitMutation::Commit(request)),
                ActionKind::Primary,
            )
            .into()
        } else {
            controls::disabled_action_button("Commit").into()
        };
        let content = column![
            controls::text_field(
                "Commit subject",
                &git.commit_draft.subject,
                "git-commit-modal-subject",
                Message::GitCommitMessageChanged,
            ),
            controls::multiline_field(
                &self.shell.git_commit_body_editor,
                "Commit body",
                Message::GitCommitBodyEdited,
            ),
            text(format!(
                "{staged_count} staged file{}",
                if staged_count == 1 { "" } else { "s" }
            ))
            .size(Typography::METADATA)
            .color(palette::text_muted()),
        ]
        .spacing(Metrics::SPACE_2);
        let actions = row![
            controls::action_button(
                "Cancel",
                Message::GitCommitModalCancelled,
                ActionKind::Neutral,
            ),
            commit,
        ]
        .spacing(Metrics::SPACE_2)
        .into();
        let dialog = controls::form_dialog("Commit staged changes", content, actions);
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(Message::GitCommitModalCancelled);
        let positioned = container(opaque(dialog))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill);
        let overlay: Element<'_, Message> = stack![catcher, positioned].into();
        Some(overlay.map(move |message| map_scoped_inspector_compatibility(scope, message)))
    }

    pub(in crate::app) fn git_branch_create_overlay_view(&self) -> Option<Element<'_, Message>> {
        let scope = self.active_project().inspector_scope();
        let project = self.active_project();
        let git = &project.inspector_at(scope)?.git;
        if !git.branch_dialog_open {
            return None;
        }
        let switch_after_creation = !project
            .git_repository()
            .snapshot
            .as_ref()
            .is_some_and(crate::git::GitSnapshot::has_conflicts);
        let start_point = (!git.branch_start_point.trim().is_empty())
            .then(|| git.branch_start_point.trim().to_owned());
        let create_message = |switch_after_creation| {
            Message::GitMutationRequested(GitMutation::Repository(
                crate::git::GitRepositoryMutation::Branch(crate::git::GitBranchMutation::Create {
                    name: git.branch_input.clone(),
                    start_point: start_point.clone(),
                    switch_after_creation,
                }),
            ))
        };
        let name = controls::text_field(
            "New branch name",
            &git.branch_input,
            "git-branch-create-name",
            Message::GitBranchInputChanged,
        );
        let name = if git.branch_input.trim().is_empty() {
            name
        } else {
            name.on_submit(create_message(switch_after_creation))
        };
        let mut content = column![
            name,
            controls::text_field(
                "Start point (optional, defaults to HEAD)",
                &git.branch_start_point,
                "git-branch-create-start-point",
                Message::GitBranchStartPointChanged,
            ),
        ]
        .spacing(Metrics::SPACE_2);
        if !switch_after_creation {
            content = content.push(
                text("The branch will be created at HEAD without switching while the current merge remains active.")
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            );
        }
        let mut actions = row![controls::action_button(
            "Cancel",
            Message::GitBranchCreateDialogCancelled,
            ActionKind::Neutral,
        )]
        .spacing(Metrics::SPACE_2);
        if git.branch_input.trim().is_empty() {
            actions = actions.push(controls::disabled_action_button("Create"));
            if switch_after_creation {
                actions = actions.push(controls::disabled_action_button("Create & Switch"));
            }
        } else {
            actions = actions.push(controls::action_button(
                "Create",
                create_message(false),
                ActionKind::Neutral,
            ));
            if switch_after_creation {
                actions = actions.push(controls::action_button(
                    "Create & Switch",
                    create_message(true),
                    ActionKind::Primary,
                ));
            }
        }
        let dialog = controls::form_dialog("Create branch", content, actions.into());
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(Message::GitBranchCreateDialogCancelled);
        let positioned = container(opaque(dialog))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill);
        let overlay: Element<'_, Message> = stack![catcher, positioned].into();
        Some(overlay.map(move |message| map_scoped_inspector_compatibility(scope, message)))
    }

    pub(in crate::app) fn git_repository_dialog_overlay_view(
        &self,
    ) -> Option<Element<'_, Message>> {
        let scope = self.active_project().inspector_scope();
        let project = self.active_project();
        let git = &project.inspector_at(scope)?.git;
        let kind = git.repository_dialog?;
        let snapshot = project.git_repository().snapshot.as_ref()?;
        let primary = git.repository_primary_input.clone();
        let secondary = git.repository_secondary_input.clone();
        let (title, confirm_label, message, alternate_action) = match kind {
            crate::git::GitRepositoryDialogKind::CreateWorktree => (
                "Create linked worktree",
                "Use Existing",
                (!primary.trim().is_empty()
                    && snapshot
                        .branches
                        .iter()
                        .any(|branch| branch == secondary.trim()))
                .then(|| {
                    Message::GitMutationRequested(GitMutation::Repository(
                        crate::git::GitRepositoryMutation::Worktree(
                            crate::git::GitWorktreeMutation::Create {
                                path: PathBuf::from(primary.clone()),
                                branch: crate::git::GitWorktreeBranch::Existing(secondary.clone()),
                            },
                        ),
                    ))
                }),
                (!primary.trim().is_empty() && !secondary.trim().is_empty()).then(|| {
                    (
                        "Create New",
                        Message::GitMutationRequested(GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Worktree(
                                crate::git::GitWorktreeMutation::Create {
                                    path: PathBuf::from(primary.clone()),
                                    branch: crate::git::GitWorktreeBranch::New {
                                        name: secondary.clone(),
                                        start_point: (!snapshot.branch.is_empty())
                                            .then(|| snapshot.branch.clone()),
                                    },
                                },
                            ),
                        )),
                    )
                }),
            ),
            crate::git::GitRepositoryDialogKind::RenameCurrentBranch => (
                "Rename current branch",
                "Rename",
                (!primary.trim().is_empty() && snapshot.current_branch().is_some()).then(|| {
                    Message::GitMutationRequested(GitMutation::Repository(
                        crate::git::GitRepositoryMutation::Branch(
                            crate::git::GitBranchMutation::Rename {
                                current_name: snapshot.branch.clone(),
                                new_name: primary.clone(),
                            },
                        ),
                    ))
                }),
                None,
            ),
            crate::git::GitRepositoryDialogKind::MergeBranch => (
                "Merge branches",
                "Merge",
                git.merge_preview
                    .as_ref()
                    .filter(|preview| {
                        git.repository_selected_source.as_deref() == Some(preview.source.as_str())
                            && git.repository_selected_target.as_deref()
                                == Some(preview.target.as_str())
                    })
                    .and_then(|preview| {
                        project.git_root().map(|root| {
                            Message::GitMutationRequested(GitMutation::Repository(
                                crate::git::GitRepositoryMutation::Branch(
                                    crate::git::GitBranchMutation::Merge(
                                        crate::git::GitMergeRequest {
                                            root: root.to_path_buf(),
                                            source: crate::git::GitRevisionRef {
                                                revision: preview.source.clone(),
                                                label: git
                                                    .repository_selected_source_label
                                                    .clone()
                                                    .unwrap_or_else(|| preview.source.clone()),
                                                oid: preview.source_oid.clone(),
                                                worktree: git
                                                    .repository_selected_source_worktree
                                                    .clone(),
                                            },
                                            target: crate::git::GitBranchRef {
                                                name: preview.target.clone(),
                                                oid: preview.target_oid.clone(),
                                            },
                                            repository_fingerprint: project
                                                .git_repository()
                                                .mutation_fingerprint(),
                                            cleanup: if git.repository_merge_cleanup_source {
                                                if git
                                                    .repository_selected_source_worktree
                                                    .is_some()
                                                {
                                                    crate::git::GitMergeCleanup::RemoveSourceWorktree
                                                } else {
                                                    crate::git::GitMergeCleanup::DeleteSourceBranch
                                                }
                                            } else {
                                                crate::git::GitMergeCleanup::KeepSource
                                            },
                                        },
                                    ),
                                ),
                            ))
                        })
                    }),
                None,
            ),
            crate::git::GitRepositoryDialogKind::DeleteMergedBranch => (
                "Delete merged branch",
                "Delete",
                snapshot
                    .branches
                    .iter()
                    .any(|branch| {
                        git.repository_selected_source.as_deref() == Some(branch.as_str())
                            && branch != &snapshot.branch
                    })
                    .then(|| {
                        Message::GitMutationRequested(GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Branch(
                                crate::git::GitBranchMutation::DeleteMerged {
                                    name: git
                                        .repository_selected_source
                                        .clone()
                                        .unwrap_or_default(),
                                },
                            ),
                        ))
                    }),
                None,
            ),
            crate::git::GitRepositoryDialogKind::RemoveWorktree => (
                "Remove clean worktree",
                "Continue",
                snapshot
                    .worktrees
                    .iter()
                    .any(|worktree| {
                        !worktree.current
                            && !worktree.locked
                            && worktree.path.to_string_lossy() == primary.trim()
                    })
                    .then(|| {
                        Message::GitConfirmationRequested(GitConfirmation::RemoveWorktree(
                            PathBuf::from(primary.clone()),
                        ))
                    }),
                None,
            ),
            crate::git::GitRepositoryDialogKind::ConfigureUpstream => {
                let local = snapshot.tracking.local.clone();
                let remote_name = git.repository_selected_source.clone();
                let destination = remote_name.as_ref().map(|remote| {
                    snapshot
                        .remote_branch_catalog
                        .iter()
                        .find(|branch| branch.remote == *remote && branch.branch == primary.trim())
                        .cloned()
                        .unwrap_or_else(|| crate::git::GitRemoteBranchRef {
                            remote: remote.clone(),
                            branch: primary.trim().to_owned(),
                            oid: crate::git::GitObjectId::default(),
                        })
                });
                (
                    "Set upstream and push",
                    "Push",
                    local.zip(destination).filter(|(_, destination)| {
                        !destination.branch.is_empty()
                    }).map(|(local, destination)| {
                        Message::GitMutationRequested(GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Remote(
                                crate::git::GitRemoteMutation::Push(crate::git::GitPushRequest {
                                    local,
                                    destination,
                                    set_upstream: true,
                                }),
                            ),
                        ))
                    }),
                    None,
                )
            }
            crate::git::GitRepositoryDialogKind::CreateTrackingBranch => {
                let remote_branch = git.repository_selected_source.as_ref().and_then(|selected| {
                    snapshot.remote_branch(selected).cloned()
                });
                (
                    "Create local tracking branch",
                    if git.repository_switch_after_creation {
                        "Create and Switch"
                    } else {
                        "Create"
                    },
                    remote_branch.filter(|_| !primary.trim().is_empty()).map(|remote_branch| {
                        Message::GitMutationRequested(GitMutation::Repository(
                            crate::git::GitRepositoryMutation::Remote(
                                crate::git::GitRemoteMutation::CreateTrackingBranch(
                                    crate::git::GitTrackingBranchRequest {
                                        remote_branch,
                                        local_branch: primary.trim().to_owned(),
                                        switch_after_creation: git.repository_switch_after_creation,
                                    },
                                ),
                            ),
                        ))
                    }),
                    None,
                )
            }
        };
        let mut content = column![].spacing(Metrics::SPACE_2);
        match kind {
            crate::git::GitRepositoryDialogKind::CreateWorktree => {
                content = content
                    .push(controls::text_field(
                        "Worktree folder",
                        &git.repository_primary_input,
                        "git-repository-primary-input",
                        Message::GitRepositoryPrimaryInputChanged,
                    ))
                    .push(controls::text_field(
                        "Search or name a branch",
                        &git.repository_secondary_input,
                        "git-repository-secondary-input",
                        Message::GitRepositorySecondaryInputChanged,
                    ))
                    .push(git_repository_branch_selector(git, snapshot, kind));
            }
            crate::git::GitRepositoryDialogKind::RenameCurrentBranch => {
                content = content
                    .push(
                        text(format!("Current branch: {}", snapshot.branch))
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .push(controls::text_field(
                        "New branch name",
                        &git.repository_primary_input,
                        "git-repository-primary-input",
                        Message::GitRepositoryPrimaryInputChanged,
                    ));
            }
            crate::git::GitRepositoryDialogKind::MergeBranch => {
                let source = git
                    .repository_selected_source_label
                    .as_ref()
                    .or(git.repository_selected_source.as_ref())
                    .map(String::as_str)
                    .unwrap_or("Select source");
                let target = git
                    .repository_selected_target
                    .as_deref()
                    .unwrap_or("Select target");
                let source_label = format!("Source: {source}");
                let target_label = format!("Target: {target}");
                let source_active =
                    git.repository_selector_role == crate::git::GitBranchSelectorRole::Source;
                let target_active =
                    git.repository_selector_role == crate::git::GitBranchSelectorRole::Target;
                let source_button = controls::bounded_action_button(
                    source_label,
                    Message::GitRepositoryBranchSelectorActivated(
                        crate::git::GitBranchSelectorRole::Source,
                    ),
                    if source_active {
                        ActionKind::Primary
                    } else {
                        ActionKind::Neutral
                    },
                );
                let target_button = controls::bounded_action_button(
                    target_label,
                    Message::GitRepositoryBranchSelectorActivated(
                        crate::git::GitBranchSelectorRole::Target,
                    ),
                    if target_active {
                        ActionKind::Primary
                    } else {
                        ActionKind::Neutral
                    },
                );
                let swap: Element<'_, Message> =
                    if git.repository_selected_source_worktree.is_some() {
                        controls::disabled_icon_button(
                            Icon::Swap,
                            "A detached worktree can be a merge source, but not a branch target",
                        )
                    } else {
                        controls::icon_button(
                            Icon::Swap,
                            "Swap merge source and target",
                            Message::GitMergeBranchesSwapped,
                        )
                    };
                content = content
                    .push(
                        row![
                            container(source_button)
                                .width(Length::FillPortion(1))
                                .clip(true),
                            swap,
                            container(target_button)
                                .width(Length::FillPortion(1))
                                .clip(true),
                        ]
                        .spacing(Metrics::SPACE_2)
                        .align_y(Alignment::Center),
                    )
                    .push(controls::text_field(
                        if source_active {
                            "Search source branches"
                        } else {
                            "Search target branches"
                        },
                        &git.branch_filter_query,
                        "git-repository-branch-query",
                        Message::GitRepositoryBranchQueryChanged,
                    ))
                    .push(git_repository_branch_selector(git, snapshot, kind));
                if git.repository_selected_source.is_some() {
                    let source_checked_out_elsewhere = git
                        .repository_selected_source
                        .as_deref()
                        .and_then(|source| {
                            snapshot.worktrees.iter().find(|worktree| {
                                !worktree.current && worktree.branch.as_deref() == Some(source)
                            })
                        });
                    let cleanup_label = if git.repository_selected_source_worktree.is_some() {
                        "Remove the clean detached source worktree after merging"
                    } else {
                        "Delete the source branch after merging"
                    };
                    content = if let Some(worktree) = source_checked_out_elsewhere {
                        content.push(
                            text(format!(
                                "Source remains checked out in {}",
                                compact_worktree_path(&worktree.path)
                            ))
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                        )
                    } else {
                        content.push(
                            row![
                                checkbox(git.repository_merge_cleanup_source)
                                    .on_toggle(Message::GitMergeCleanupSourceToggled,)
                                    .style(palette::checkbox_control),
                                text(cleanup_label)
                                    .size(Typography::METADATA)
                                    .color(palette::text_muted()),
                            ]
                            .spacing(Metrics::SPACE_1)
                            .align_y(Alignment::Center),
                        )
                    };
                }
            }
            crate::git::GitRepositoryDialogKind::DeleteMergedBranch => {
                content = content
                    .push(controls::text_field(
                        "Search local branches",
                        &git.branch_filter_query,
                        "git-repository-branch-query",
                        Message::GitRepositoryBranchQueryChanged,
                    ))
                    .push(git_repository_branch_selector(git, snapshot, kind));
            }
            crate::git::GitRepositoryDialogKind::RemoveWorktree => {
                content = content.push(git_repository_worktree_selector(git, snapshot));
                if !primary.trim().is_empty() {
                    content = content.push(
                        text(format!(
                            "Selected: {}",
                            compact_path(Path::new(primary.trim()))
                        ))
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    );
                }
            }
            crate::git::GitRepositoryDialogKind::ConfigureUpstream => {
                let remote = git
                    .repository_selected_source
                    .as_deref()
                    .unwrap_or("remote");
                content = content
                    .push(
                        text(format!("Remote: {remote}"))
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .push(controls::text_field(
                        "Remote branch name",
                        &git.repository_primary_input,
                        "git-upstream-branch-input",
                        Message::GitRepositoryPrimaryInputChanged,
                    ));
            }
            crate::git::GitRepositoryDialogKind::CreateTrackingBranch => {
                let remote_branch = git
                    .repository_selected_source
                    .as_deref()
                    .unwrap_or("remote branch");
                content = content
                    .push(
                        text(format!("Remote branch: {remote_branch}"))
                            .size(Typography::METADATA)
                            .color(palette::text_muted()),
                    )
                    .push(controls::text_field(
                        "Local branch name",
                        &git.repository_primary_input,
                        "git-tracking-branch-input",
                        Message::GitRepositoryPrimaryInputChanged,
                    ))
                    .push(
                        row![
                            checkbox(git.repository_switch_after_creation)
                                .on_toggle(Message::GitTrackingSwitchToggled)
                                .style(palette::checkbox_control),
                            text("Switch to the new branch after creation")
                                .size(Typography::METADATA)
                                .color(palette::text_muted()),
                        ]
                        .spacing(Metrics::SPACE_1)
                        .align_y(Alignment::Center),
                    );
            }
        }
        if matches!(kind, crate::git::GitRepositoryDialogKind::CreateWorktree)
            && !primary.trim().is_empty()
        {
            let destination = if PathBuf::from(primary.trim()).is_absolute() {
                PathBuf::from(primary.trim())
            } else {
                project
                    .git_root()
                    .and_then(Path::parent)
                    .unwrap_or_else(|| project.inspector_browse_root())
                    .join(primary.trim())
            };
            content = content.push(
                text(format!("Destination: {}", destination.display()))
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            );
        }
        if matches!(kind, crate::git::GitRepositoryDialogKind::MergeBranch) {
            let preview = if git.merge_preview_pending {
                "Checking merge relationship…".to_owned()
            } else if let Some(preview) = git.merge_preview.as_ref() {
                let behavior = match preview.kind {
                    crate::git::GitMergeKind::AlreadyIntegrated => {
                        "already integrated; no new commit expected"
                    }
                    crate::git::GitMergeKind::FastForward => "fast-forward expected",
                    crate::git::GitMergeKind::MergeCommit => "merge commit expected",
                };
                format!(
                    "{} → {}\nMerge {} into {}\n{} target-only · {} source-only · {behavior}",
                    preview.source,
                    preview.target,
                    preview.source,
                    preview.target,
                    preview.current_only,
                    preview.source_only,
                )
            } else if let Some(error) = git.merge_preview_error.as_ref() {
                error.clone()
            } else {
                "Select a source and target branch to preview the merge relationship.".to_owned()
            };
            content = content.push(
                container(
                    text(preview)
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                )
                .width(Length::Fill)
                .height(Length::Fixed(48.0))
                .align_y(Alignment::Center)
                .clip(true),
            );
        }
        let confirm: Element<'_, Message> = message.map_or_else(
            || controls::disabled_action_button(confirm_label).into(),
            |message| {
                controls::action_button(
                    confirm_label,
                    message,
                    if matches!(
                        kind,
                        crate::git::GitRepositoryDialogKind::DeleteMergedBranch
                            | crate::git::GitRepositoryDialogKind::RemoveWorktree
                    ) {
                        ActionKind::Danger
                    } else {
                        ActionKind::Primary
                    },
                )
                .into()
            },
        );
        let mut actions = row![
            controls::action_button(
                "Cancel",
                Message::GitRepositoryDialogCancelled,
                ActionKind::Neutral,
            ),
            confirm,
        ]
        .spacing(Metrics::SPACE_2);
        if let Some((label, message)) = alternate_action {
            actions = actions.push(controls::action_button(label, message, ActionKind::Primary));
        }
        let dialog = controls::form_dialog(title, content, actions.into());
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(Message::GitRepositoryDialogCancelled);
        let positioned = container(opaque(dialog))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill);
        let overlay: Element<'_, Message> = stack![catcher, positioned].into();
        Some(overlay.map(move |message| map_scoped_inspector_compatibility(scope, message)))
    }

    pub(in crate::app) fn confirmation_surface(&self) -> Option<ConfirmationSurface> {
        let files = &self.routed_inspector().files;
        if self.workbench.pending_paste.is_some() {
            return Some(ConfirmationSurface::Paste);
        }
        if self.workbench.recovery_notice {
            return Some(ConfirmationSurface::Recovery);
        }
        ConfirmationSurface::resolve(ConfirmationAvailability {
            window_close: self.window.pending_close.is_some(),
            project_action: self.workbench.pending_project_action.is_some(),
            project_close: self.workbench.pending_project_close.is_some(),
            agent_close: self.workbench.pending_agent_close.is_some(),
            pane_close: self.workbench.pending_pane_close.is_some(),
            website_data: self.workbench.pending_website_data_clear,
            legacy_import: self.workbench.pending_legacy_import,
            editor_close: files.pending_shared_editor_close.is_some(),
            file_overwrite: files.pending_overwrite,
            dirty_delete: files.pending_delete_dirty,
            file_delete: matches!(
                files.pending_operation,
                Some(PendingFileOperation::Delete(_))
            ),
            git: self.routed_inspector().git.pending_confirmation.is_some(),
        })
    }

    pub(in crate::app) fn dialog_cancel_message(&self) -> Option<Message> {
        if let Some(surface) = self.confirmation_surface() {
            return Some(match surface {
                ConfirmationSurface::Paste => Message::PasteDecision(false),
                ConfirmationSurface::Recovery => Message::RecoveryDecision(false),
                ConfirmationSurface::WindowClose => Message::WindowCloseCancelled,
                ConfirmationSurface::ProjectAction => Message::ProjectActionCancelled,
                ConfirmationSurface::ProjectClose => Message::ProjectCloseCancelled,
                ConfirmationSurface::AgentClose => Message::AgentCloseCancelled,
                ConfirmationSurface::PaneClose => {
                    Message::Workbench(WorkbenchMessage::PaneCloseCancelled)
                }
                ConfirmationSurface::WebsiteData => {
                    Message::Workbench(WorkbenchMessage::PreviewWebsiteDataClearCancelled)
                }
                ConfirmationSurface::LegacyImport => Message::LegacyImportDeclined,
                ConfirmationSurface::EditorClose => {
                    Message::EditorCloseResolved(CloseDecision::Cancel)
                }
                ConfirmationSurface::FileOverwrite => Message::FileOverwriteCancelled,
                ConfirmationSurface::DirtyDelete => Message::DirtyDeleteCancelled,
                ConfirmationSurface::FileDelete => Message::FileOperationCancelled,
                ConfirmationSurface::Git => Message::GitConfirmationCancelled,
            });
        }
        let git = &self.routed_inspector().git;
        if git.branch_dialog_open {
            Some(Message::GitBranchCreateDialogCancelled)
        } else if git.repository_dialog.is_some() {
            Some(Message::GitRepositoryDialogCancelled)
        } else {
            git.commit_modal_open
                .then_some(Message::GitCommitModalCancelled)
        }
    }

    pub(in crate::app) fn confirmation_overlay_view(&self) -> Option<Element<'_, Message>> {
        let surface = self.confirmation_surface()?;
        let cancel = self.dialog_cancel_message()?;
        let (title, body, actions): (&str, String, Element<'_, Message>) = match surface {
            ConfirmationSurface::Paste => {
                let (scope, text) = self.workbench.pending_paste.as_ref()?;
                let target = match scope {
                    PtyTabScope::Terminal(_) => "terminal",
                    PtyTabScope::Agent(_) => "agent",
                };
                let body = format!("This paste contains line breaks or control characters and could run commands in the {target}. {} characters.", text.chars().count());
                (
                    "Paste into this session?",
                    body.clone(),
                    row![
                        crate::native_caret::accessible("Cancel paste", false, crate::accessibility::Action::Paste(false),
                            controls::action_button("Cancel", Message::PasteDecision(false), ActionKind::Neutral)),
                        crate::native_caret::accessible(format!("Paste. {body}"), false, crate::accessibility::Action::Paste(true),
                            controls::action_button("Paste", Message::PasteDecision(true), ActionKind::Primary)),
                    ].spacing(Metrics::SPACE_2).into(),
                )
            }
            ConfirmationSurface::Recovery => (
                "Unsaved edits found",
                "Each recovery folder contains your text and the original file path. Your project files are unchanged.".to_owned(),
                row![
                    crate::native_caret::accessible("Review recovered edits later",false,crate::accessibility::Action::Recovery(false),
                        controls::action_button("Later", Message::RecoveryDecision(false), ActionKind::Neutral)),
                    crate::native_caret::accessible("Show unsaved edits in Finder",false,crate::accessibility::Action::Recovery(true),
                        controls::action_button("Show in Finder", Message::RecoveryDecision(true), ActionKind::Primary)),
                ].spacing(Metrics::SPACE_2).into(),
            ),
            ConfirmationSurface::WindowClose => {
                let dirty = self.has_dirty_files();
                let running_agents = self.running_agent_count();
                let running_shells = self.running_shell_count();
                let body = window_close_body(dirty, running_agents, running_shells);
                let actions: Element<'_, Message> = if dirty {
                    row![
                        controls::action_button(
                            "Save and Quit",
                            Message::WindowCloseSave,
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Discard and Quit",
                            Message::WindowCloseDiscard,
                            ActionKind::Danger,
                        ),
                        controls::action_button(
                            "Cancel",
                            Message::WindowCloseCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into()
                } else {
                    row![
                        controls::action_button(
                            "Cancel",
                            Message::WindowCloseCancelled,
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Stop Processes and Quit",
                            Message::WindowCloseDiscard,
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into()
                };
                (concat!("Quit ", env!("ULTRA_PRODUCT_NAME"), "?"), body, actions)
            }
            ConfirmationSurface::ProjectAction => {
                let (title, body) = match self.workbench.pending_project_action.as_ref()? {
                    PendingProjectAction::Close(_) => (
                        "Close modified project?",
                        "Save modified files before closing this project?".to_owned(),
                    ),
                    PendingProjectAction::Retarget(root) => (
                        "Change project root?",
                        format!(
                            "Save modified files outside {} before changing the project root?",
                            compact_path(root)
                        ),
                    ),
                };
                (
                    title,
                    body,
                    row![
                        controls::action_button(
                            "Save",
                            Message::ProjectActionSave,
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Discard",
                            Message::ProjectActionDiscard,
                            ActionKind::Danger,
                        ),
                        controls::action_button(
                            "Cancel",
                            Message::ProjectActionCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::ProjectClose => {
                let name = self
                    .workbench.pending_project_close
                    .and_then(|id| {
                        self.workbench.projects
                            .iter()
                            .find(|project| project.id == id)
                            .map(Project::name)
                    })
                    .unwrap_or("this project");
                (
                    "Close project?",
                    format!("Close {name} and end its terminal sessions?"),
                    row![
                        controls::action_button(
                            "Cancel",
                            Message::ProjectCloseCancelled,
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Close",
                            Message::ProjectCloseConfirmed,
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::AgentClose => {
                let title = self
                    .workbench
                    .pending_agent_close
                    .and_then(|scope| self.agent_tab(scope))
                    .map(|tab| tab.title.as_str())
                    .unwrap_or("this Agent session");
                (
                    "Close running Agent?",
                    format!(
                        "Closing {title} will stop its hosted CLI process. The provider session remains resumable."
                    ),
                    row![
                        controls::action_button(
                            "Cancel",
                            Message::AgentCloseCancelled,
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Stop and Close",
                            Message::AgentCloseConfirmed,
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::PaneClose => {
                let pending = self.workbench.pending_pane_close.as_ref()?;
                let dirty = pending.risk.orphaned_modified_documents.len();
                let active_shells = pending.risk.active_shell_processes;
                let running_agents = pending.risk.running_agent_processes;
                let mut notices = vec![
                    "Move Tabs and Close keeps every tab and runtime, then collapses this pane."
                        .to_owned(),
                ];
                if dirty > 0 {
                    notices.push(format!(
                        "{dirty} modified document{} would lose its final view.",
                        if dirty == 1 { "" } else { "s" }
                    ));
                }
                if active_shells > 0 {
                    notices.push(format!(
                        "{active_shells} active shell process{} would be stopped.",
                        if active_shells == 1 { "" } else { "es" }
                    ));
                }
                if running_agents > 0 {
                    notices.push(format!(
                        "{running_agents} running Agent process{} would be stopped.",
                        if running_agents == 1 { "" } else { "es" }
                    ));
                }
                let destructive: Element<'_, Message> = if dirty > 0 {
                    column![
                        controls::action_button(
                            "Save and Close",
                            Message::Workbench(WorkbenchMessage::PaneCloseSaveContents),
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Discard and Close",
                            Message::Workbench(WorkbenchMessage::PaneCloseDiscardContents),
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into()
                } else {
                    controls::action_button(
                        "Close Contents",
                        Message::Workbench(WorkbenchMessage::PaneCloseContents),
                        ActionKind::Danger,
                    )
                    .into()
                };
                (
                    "Close pane?",
                    notices.join("\n\n"),
                    column![
                        controls::action_button(
                            "Move Tabs and Close",
                            Message::Workbench(WorkbenchMessage::PaneCloseMoveTabs),
                            ActionKind::Primary,
                        ),
                        destructive,
                        controls::action_button(
                            "Cancel",
                            Message::Workbench(WorkbenchMessage::PaneCloseCancelled),
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::WebsiteData => (
                "Clear website data?",
                concat!("This signs Preview and web Agent surfaces out of websites by removing ", env!("ULTRA_PRODUCT_NAME"), " cookies, caches, and other WebKit website data. Camera and microphone permissions remain managed by macOS System Settings.")
                    .to_owned(),
                row![
                    controls::action_button(
                        "Cancel",
                        Message::Workbench(
                            WorkbenchMessage::PreviewWebsiteDataClearCancelled,
                        ),
                        ActionKind::Neutral,
                    ),
                    controls::action_button(
                        "Clear Website Data",
                        Message::Workbench(
                            WorkbenchMessage::PreviewWebsiteDataClearConfirmed,
                        ),
                        ActionKind::Danger,
                    ),
                ]
                .spacing(Metrics::SPACE_2)
                .into(),
            ),
            ConfirmationSurface::LegacyImport => (
                "Import existing workspace?",
                concat!("An existing ", env!("ULTRA_PRODUCT_NAME"), " workspace was found. Import its projects, tabs, and settings?")
                    .to_owned(),
                row![
                    controls::action_button(
                        "Start clean",
                        Message::LegacyImportDeclined,
                        ActionKind::Neutral,
                    ),
                    controls::action_button(
                        "Import",
                        Message::LegacyImportAccepted,
                        ActionKind::Primary,
                    ),
                ]
                .spacing(Metrics::SPACE_2)
                .into(),
            ),
            ConfirmationSurface::EditorClose => {
                let view = self.routed_inspector().files.pending_shared_editor_close?;
                let name = self.active_project().inspector_close_document(view)
                    .map(|document|document.file_name()).unwrap_or("this file");
                let button = |label: &'static str, decision, kind| {
                    crate::native_caret::accessible(
                        format!("{label} changes to {name}"),
                        false,
                        crate::accessibility::Action::CloseEditor(view, decision),
                        controls::action_button(label,Message::EditorCloseResolved(decision),kind),
                    )
                };
                (
                    "Close modified file?",
                    format!("Save changes to {name} before closing it?"),
                    row![
                        button("Save", CloseDecision::Save, ActionKind::Primary),
                        button("Discard", CloseDecision::Discard, ActionKind::Danger),
                        button("Cancel", CloseDecision::Cancel, ActionKind::Neutral),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::FileOverwrite => {
                let name = match self.routed_inspector().files.pending_shared_editor_close {
                    Some(view) => self.active_project().inspector_close_document(view),
                    None => self.active_project().active_editor_document(),
                }
                    .map(|document| document.file_name())
                    .unwrap_or("this file");
                (
                    "Overwrite disk changes?",
                    format!("{name} changed on disk. Overwrite the disk version?"),
                    row![
                        controls::action_button(
                            "Cancel",
                            Message::FileOverwriteCancelled,
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Overwrite",
                            Message::FileOverwriteConfirmed,
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::DirtyDelete => {
                let path = match self.routed_inspector().files.pending_operation.as_ref()? {
                    PendingFileOperation::Delete(path) => compact_path(path),
                    _ => return None,
                };
                (
                    "Delete files with unsaved changes?",
                    format!("Save modified files under {path} before deleting them?"),
                    row![
                        controls::action_button(
                            "Save",
                            Message::DirtyDeleteSave,
                            ActionKind::Primary,
                        ),
                        controls::action_button(
                            "Discard",
                            Message::DirtyDeleteDiscard,
                            ActionKind::Danger,
                        ),
                        controls::action_button(
                            "Cancel",
                            Message::DirtyDeleteCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::FileDelete => {
                let path = match self.routed_inspector().files.pending_operation.as_ref()? {
                    PendingFileOperation::Delete(path) => compact_path(path),
                    _ => return None,
                };
                (
                    "Delete from disk?",
                    format!("Delete {path}? This operation cannot be undone."),
                    row![
                        controls::action_button(
                            "Cancel",
                            Message::FileOperationCancelled,
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            "Delete",
                            Message::FileOperationConfirmed,
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
            ConfirmationSurface::Git => {
                let pending = self.routed_inspector().git.pending_confirmation.as_ref()?;
                let confirmation = &pending.confirmation;
                let body = match confirmation {
                    GitConfirmation::DiscardFile(path) => format!(
                        "Revert all staged and unstaged changes in {}? This cannot be undone.",
                        compact_path(path)
                    ),
                    GitConfirmation::DeleteUntrackedFile(path) => format!(
                        "Delete {} from disk? Git cannot restore it.",
                        compact_path(path)
                    ),
                    GitConfirmation::RevertHunk(target) => format!(
                        "Revert the selected working-tree hunk in {}? This cannot be undone.",
                        compact_path(&target.path)
                    ),
                    GitConfirmation::UnstageAll => {
                        "Move every staged change back to the working tree?".to_owned()
                    }
                    GitConfirmation::DiscardAll => {
                        "Discard all tracked staged and working-tree changes? Untracked files are preserved. This cannot be undone.".to_owned()
                    }
                    GitConfirmation::DeleteAllUntracked(paths) => format!(
                        "Permanently delete {} untracked files from disk? Git cannot restore them.",
                        paths.len()
                    ),
                    GitConfirmation::AbortMerge => {
                        "Abort the current merge and remove its in-progress merge state?".to_owned()
                    }
                    GitConfirmation::RemoveWorktree(path) => format!(
                        "Remove the clean linked worktree at {}? Its branch will be retained.",
                        compact_path(path)
                    ),
                };
                (
                    confirmation.title(),
                    body,
                    row![
                        controls::action_button(
                            "Cancel",
                            Message::GitConfirmationCancelled,
                            ActionKind::Neutral,
                        ),
                        controls::action_button(
                            confirmation.confirm_label(),
                            Message::GitConfirmationConfirmed,
                            ActionKind::Danger,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .into(),
                )
            }
        };
        let dialog = controls::dialog(title, body, actions);
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(cancel);
        let positioned = container(opaque(dialog))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill);
        let overlay: Element<'_, Message> = stack![catcher, positioned].into();
        if matches!(
            surface,
            ConfirmationSurface::EditorClose
                | ConfirmationSurface::FileOverwrite
                | ConfirmationSurface::DirtyDelete
                | ConfirmationSurface::FileDelete
                | ConfirmationSurface::Git
        ) {
            let scope = self.active_project().inspector_scope();
            Some(overlay.map(move |message| map_scoped_inspector_compatibility(scope, message)))
        } else {
            Some(overlay)
        }
    }

    pub(in crate::app) fn quick_open_overlay_view(&self) -> Option<Element<'_, Message>> {
        let state = &self.routed_inspector().files;
        if !state.quick_open_visible {
            return None;
        }

        let mut results = column![].spacing(Metrics::SPACE_1);
        for entry in state.quick_open_results.iter().enumerate() {
            let (index, entry) = entry;
            results = results.push(controls::list_row(
                entry.relative_path.display().to_string(),
                index == state.quick_open_selected,
                Message::QuickOpenSelected(entry.path.clone()),
            ));
        }
        let quick_open = container(
            column![
                row![
                    Icon::Search.text(),
                    controls::text_field(
                        "Quick Open",
                        &state.quick_open_query,
                        "quick-open-input",
                        Message::QuickOpenChanged,
                    )
                    .on_submit(Message::QuickOpenSubmitted),
                    controls::icon_button(
                        Icon::Close,
                        "Close Quick Open",
                        Message::QuickOpenClosed,
                    ),
                ]
                .spacing(Metrics::SPACE_2)
                .align_y(Alignment::Center),
                scrollable(results)
                    .style(palette::scrollable)
                    .id("quick-open-results")
                    .height(Metrics::QUICK_OPEN_RESULTS_HEIGHT),
                match self.active_project().file_index().status {
                    crate::files::FileIndexStatus::Idle
                    | crate::files::FileIndexStatus::Loading => text("Indexing project files…")
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    crate::files::FileIndexStatus::Ready {
                        files,
                        partial: true,
                    } => text(format!("Large folder: searching the first {files} files"))
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    crate::files::FileIndexStatus::Error(ref message) => text(message)
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                    crate::files::FileIndexStatus::Ready { partial: false, .. } => {
                        text("").size(1)
                    }
                },
            ]
            .spacing(Metrics::SPACE_2),
        )
        .width(Length::Fill)
        .max_width(Metrics::QUICK_OPEN_WIDTH)
        .padding(Metrics::SPACE_3)
        .style(palette::mantle);
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(Message::QuickOpenClosed);
        let positioned = container(opaque(quick_open))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .align_top(Length::Fill)
            .padding(Padding {
                top: Metrics::HEADER + Metrics::SPACE_4,
                right: Metrics::SPACE_4,
                bottom: 0.0,
                left: Metrics::SPACE_4,
            });
        let scope = self.active_project().inspector_scope();
        Some(
            Element::from(stack![catcher, positioned])
                .map(move |message| map_scoped_inspector_compatibility(scope, message)),
        )
    }

    pub(in crate::app) fn project_picker_overlay_view(&self) -> Option<Element<'_, Message>> {
        let state = &self.shell.state.project_picker;
        if !state.open {
            return None;
        }
        let filtered = state.filtered();
        let open_roots = self
            .workbench
            .projects
            .iter()
            .filter(|project| !project.terminal_workspace)
            .map(|project| project.root())
            .collect::<Vec<_>>();
        let mut results = column![].spacing(Metrics::SPACE_1);
        if state.loading {
            results = results.push(controls::empty_state("Loading projects…"));
        } else if let Some(error) = state.error.as_deref() {
            results = results.push(controls::empty_state(error));
        } else if filtered.is_empty() {
            results = results.push(controls::empty_state(if state.entries.is_empty() {
                "No folders here yet. Choose or create a folder to get started."
            } else {
                "No matching folders. Try another name or browse elsewhere."
            }));
        } else {
            for (index, entry) in filtered.iter().enumerate() {
                let canonical = entry.path.canonicalize().ok();
                let is_open = canonical
                    .as_deref()
                    .is_some_and(|path| open_roots.contains(&path));
                results = results.push(controls::command_palette_row(
                    Icon::Folder,
                    entry.name.clone(),
                    home_relative_path(&entry.path),
                    is_open.then_some("Open").unwrap_or_default().to_owned(),
                    None,
                    index == state.selected,
                    Some(Message::ProjectPickerSelected(entry.path.clone())),
                ));
            }
        }
        let picker = container(
            column![
                row![
                    Icon::Search.text(),
                    controls::text_field(
                        "Find a project",
                        &state.query,
                        "project-picker-input",
                        Message::ProjectPickerChanged,
                    )
                    .on_submit(Message::ProjectPickerSubmitted),
                    controls::icon_button(
                        Icon::Close,
                        "Close Project Picker",
                        Message::ProjectPickerClosed,
                    ),
                ]
                .spacing(Metrics::SPACE_2)
                .align_y(Alignment::Center),
                text(format!("Folders in {}", home_relative_path(&state.root)))
                    .size(Typography::METADATA),
                scrollable(results)
                    .style(palette::scrollable)
                    .id("project-picker-results")
                    .height(Metrics::QUICK_OPEN_RESULTS_HEIGHT),
                row![
                    text("↑↓ Navigate").size(Typography::METADATA),
                    text("↵ Open").size(Typography::METADATA),
                    text("Esc Close").size(Typography::METADATA),
                    space().width(Length::Fill),
                    controls::action_button(
                        "Choose or Create Folder…",
                        Message::ChooseProjectFolderRequested,
                        ActionKind::Primary,
                    ),
                ]
                .spacing(Metrics::SPACE_3)
                .align_y(Alignment::Center),
            ]
            .spacing(Metrics::SPACE_2),
        )
        .width(Length::Fill)
        .max_width(Metrics::QUICK_OPEN_WIDTH)
        .padding(Metrics::SPACE_3)
        .style(palette::mantle);
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(Message::ProjectPickerClosed);
        let positioned = container(opaque(picker))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .align_top(Length::Fill)
            .padding(Padding {
                top: Metrics::HEADER + Metrics::SPACE_4,
                right: Metrics::SPACE_4,
                bottom: 0.0,
                left: Metrics::SPACE_4,
            });
        Some(stack![catcher, positioned].into())
    }

    pub(in crate::app) fn command_palette_overlay_view(&self) -> Option<Element<'_, Message>> {
        if !self.shell.state.command_palette_open {
            return None;
        }
        let commands = self.filtered_palette_commands();
        let mut results = column![].spacing(Metrics::SPACE_1);
        let grouped = self.shell.state.command_palette_query.trim().is_empty();
        let categories = commands
            .iter()
            .map(|command| command.descriptor.category)
            .collect::<Vec<_>>();
        let results_height = command_palette_results_height(
            &categories,
            grouped,
            self.config.command_palette_visible_rows,
        );
        let mut category = None;
        for (index, command) in commands.iter().enumerate() {
            if grouped && category != Some(command.descriptor.category) {
                category = Some(command.descriptor.category);
                results = results.push(controls::menu_section_label(
                    command.descriptor.category.label(),
                ));
            }
            results = results.push(controls::command_palette_row(
                command.descriptor.icon,
                command.descriptor.label.to_owned(),
                command.descriptor.description.to_owned(),
                command
                    .descriptor
                    .effective_shortcut(&self.config)
                    .as_ref()
                    .map(shortcut_display)
                    .unwrap_or_default(),
                command.availability.reason().map(str::to_owned),
                index == self.shell.state.command_palette_selected,
                command
                    .availability
                    .is_enabled()
                    .then(|| Message::CommandPaletteActionSelected(command.request.clone())),
            ));
        }
        if commands.is_empty() {
            results = results.push(controls::empty_state("No matching commands"));
        }
        let palette = container(
            column![
                row![
                    Icon::Search.text(),
                    controls::text_field(
                        "Type a command",
                        &self.shell.state.command_palette_query,
                        "command-palette-input",
                        Message::CommandPaletteChanged,
                    )
                    .on_submit(Message::CommandPaletteSubmitted),
                    controls::icon_button(
                        Icon::Close,
                        "Close command palette",
                        Message::CommandPaletteToggled,
                    ),
                ]
                .spacing(Metrics::SPACE_2)
                .align_y(Alignment::Center),
                scrollable(results)
                    .style(palette::scrollable)
                    .id("command-palette-results")
                    .height(results_height),
                row![
                    text("↑↓ Navigate").size(Typography::METADATA),
                    text("↵ Run").size(Typography::METADATA),
                    text("Esc Close").size(Typography::METADATA),
                    space().width(Length::Fill),
                    text("Disabled commands are skipped").size(Typography::METADATA),
                ]
                .spacing(Metrics::SPACE_3),
            ]
            .spacing(Metrics::SPACE_2),
        )
        .width(Length::Fill)
        .max_width(Metrics::QUICK_OPEN_WIDTH)
        .padding(Metrics::SPACE_3)
        .style(palette::mantle);
        let catcher = mouse_area(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::scrim),
        )
        .on_press(Message::CommandPaletteToggled);
        let positioned = container(opaque(palette))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .align_top(Length::Fill)
            .padding(Padding {
                top: Metrics::HEADER + Metrics::SPACE_4,
                right: Metrics::SPACE_4,
                bottom: 0.0,
                left: Metrics::SPACE_4,
            });
        Some(stack![catcher, positioned].into())
    }

    pub(in crate::app) fn split_drag_overlay_view(&self) -> Option<Element<'_, Message>> {
        self.shell.state.inspector_split_dragging.then(|| {
            mouse_area(
                container("")
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(palette::transparent),
            )
            .on_move(Message::InspectorSplitDragged)
            .interaction(mouse::Interaction::ResizingHorizontally)
            .into()
        })
    }

    pub(in crate::app) fn pane_split_drag_overlay_view(&self) -> Option<Element<'_, Message>> {
        self.workbench.pane_split_drag.as_ref().map(|drag| {
            mouse_area(
                container("")
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(palette::transparent),
            )
            .on_move(|position| {
                Message::Workbench(WorkbenchMessage::PaneSplitResizeDragged(position))
            })
            .interaction(match drag.axis {
                SplitAxis::Vertical => mouse::Interaction::ResizingHorizontally,
                SplitAxis::Horizontal => mouse::Interaction::ResizingVertically,
            })
            .into()
        })
    }

    pub(in crate::app) fn pane_tab_drag_overlay_view(
        &self,
        live_size: Size,
    ) -> Option<Element<'_, Message>> {
        let drag = self
            .workbench
            .pane_tab_drag
            .as_ref()
            .filter(|drag| drag.dragging)?;
        let position = drag.position?;
        let preview_label = crate::ui::controls::resolved_tab_label(
            &drag.label,
            primitives::TabLevel::Workspace,
            drag.dirty,
        );
        let preview_width = drag.width.max(112.0).min(320.0);
        let preview_x = (position.x + 14.0).clamp(0.0, (live_size.width - preview_width).max(0.0));
        let preview_y =
            (position.y + 14.0).clamp(0.0, (live_size.height - Metrics::HEADER).max(0.0));
        let mut layers: Vec<Element<'_, Message>> = vec![opaque(
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::transparent),
        )];
        if let Some(target) = &drag.target {
            layers.push(
                container(
                    container("")
                        .width(target.marker.width)
                        .height(target.marker.height)
                        .style(palette::resize_boundary_dragging),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding {
                    top: target.marker.y,
                    right: (live_size.width - target.marker.x - target.marker.width).max(0.0),
                    bottom: (live_size.height - target.marker.y - target.marker.height).max(0.0),
                    left: target.marker.x,
                })
                .into(),
            );
        }
        layers.push(
            container(
                container(
                    row![
                        drag.kind.icon().text().size(Metrics::ICON),
                        text(preview_label)
                            .size(Typography::PRIMARY)
                            .wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center),
                )
                .width(preview_width)
                .height(Metrics::HEADER)
                .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
                .align_y(Alignment::Center)
                .clip(true)
                .style(palette::tab_drag_preview),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: preview_y,
                right: 0.0,
                bottom: 0.0,
                left: preview_x,
            })
            .into(),
        );
        Some(
            mouse_area(stack(layers).width(Length::Fill).height(Length::Fill))
                .interaction(mouse::Interaction::Grabbing)
                .into(),
        )
    }

    pub(in crate::app) fn workspace_resize_boundary_view(
        &self,
        frame: &WorkbenchFramePlan,
        region_plan: &WorkspaceRegionPlan,
        inspector_region: Option<Rectangle>,
    ) -> Option<Element<'_, Message>> {
        let mut layers: Vec<Element<'_, Message>> = Vec::new();
        let inspector_split_position = inspector_region.map(|bounds| bounds.x);
        let mut boundaries = frame
            .regions
            .structural_boundaries
            .iter()
            .filter(|boundary| {
                !matches!(
                    boundary.role,
                    StructuralBoundaryRole::WorkspaceSplit
                        | StructuralBoundaryRole::InspectorUtility
                )
            })
            .chain(&region_plan.structural_boundaries)
            .cloned()
            .collect::<Vec<_>>();
        if frame.utility.layout.presentation == InspectorUtilityPresentation::DockedInInspector
            && let Some(inspector) = inspector_region
        {
            boundaries.push(StructuralBoundary {
                id: StructuralBoundaryId::INSPECTOR_UTILITY,
                role: StructuralBoundaryRole::InspectorUtility,
                axis: workspace::SplitAxis::Vertical,
                position: inspector.x + inspector.width - frame.utility.layout.width,
                extent: Metrics::HEADER..frame.window.height,
                visual_thickness: Metrics::RESIZE_BOUNDARY_VISUAL,
                interaction: BoundaryInteraction::Static,
            });
        }
        for mut boundary in boundaries {
            let general_split = region_plan
                .splits
                .iter()
                .find(|split| split.boundary_id == boundary.id)
                .filter(|split| {
                    split.pane_ids.iter().all(|pane_id| {
                        self.active_project()
                            .workbench
                            .general_at(*pane_id)
                            .is_some()
                    })
                })
                .cloned();
            if let Some(split) = general_split.as_ref() {
                let project_id = self.active_project().id;
                boundary.interaction = BoundaryInteraction::Resize {
                    hit_thickness: Metrics::RESIZE_BOUNDARY_HIT,
                    state: if self.workbench.pane_split_drag.as_ref().is_some_and(|drag| {
                        drag.project_id == project_id && drag.address == split.address
                    }) {
                        ResizeBoundaryState::Dragging
                    } else if self.workbench.pane_split_hovered.as_ref().is_some_and(
                        |(candidate_project, address)| {
                            *candidate_project == project_id && *address == split.address
                        },
                    ) {
                        ResizeBoundaryState::Hovered
                    } else {
                        ResizeBoundaryState::Idle
                    },
                };
            } else if boundary.role == StructuralBoundaryRole::WorkspaceSplit
                && boundary.axis == workspace::SplitAxis::Vertical
                && inspector_split_position
                    .is_some_and(|position| (boundary.position - position).abs() <= 0.5)
            {
                boundary.interaction = BoundaryInteraction::Resize {
                    hit_thickness: Metrics::RESIZE_BOUNDARY_HIT,
                    state: if self.shell.state.inspector_split_dragging {
                        ResizeBoundaryState::Dragging
                    } else if self.shell.state.inspector_split_hovered {
                        ResizeBoundaryState::Hovered
                    } else {
                        ResizeBoundaryState::Idle
                    },
                };
            }
            let (visual_bounds, hit_bounds) = boundary.bounds_at_scale(self.window.backing_scale);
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
                        right: (frame.window.width - visual_bounds.x - visual_bounds.width)
                            .max(0.0),
                        bottom: (frame.window.height - visual_bounds.y - visual_bounds.height)
                            .max(0.0),
                        left: visual_bounds.x,
                    })
                    .into(),
            );
            if matches!(boundary.interaction, BoundaryInteraction::Resize { .. }) {
                let target = mouse_area(
                    container("")
                        .width(hit_bounds.width)
                        .height(hit_bounds.height)
                        .style(palette::transparent),
                );
                let target = if let Some(split) = general_split {
                    let project_id = self.active_project().id;
                    let enter_address = split.address.clone();
                    let exit_address = split.address.clone();
                    target
                        .on_enter(Message::Workbench(
                            WorkbenchMessage::PaneSplitResizeEntered(project_id, enter_address),
                        ))
                        .on_exit(Message::Workbench(WorkbenchMessage::PaneSplitResizeExited(
                            project_id,
                            exit_address,
                        )))
                        .on_press(Message::Workbench(
                            WorkbenchMessage::PaneSplitResizeStarted(
                                project_id,
                                split.address,
                                split.axis,
                                split.parent_bounds,
                            ),
                        ))
                        .interaction(match split.axis {
                            SplitAxis::Vertical => mouse::Interaction::ResizingHorizontally,
                            SplitAxis::Horizontal => mouse::Interaction::ResizingVertically,
                        })
                } else {
                    target
                        .on_enter(Message::InspectorSplitEntered)
                        .on_exit(Message::InspectorSplitExited)
                        .on_press(Message::InspectorSplitStarted)
                        .interaction(mouse::Interaction::ResizingHorizontally)
                };
                layers.push(
                    container(target)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .padding(Padding {
                            top: hit_bounds.y,
                            right: (frame.window.width - hit_bounds.x - hit_bounds.width).max(0.0),
                            bottom: (frame.window.height - hit_bounds.y - hit_bounds.height)
                                .max(0.0),
                            left: hit_bounds.x,
                        })
                        .into(),
                );
            }
        }
        (!layers.is_empty()).then(|| {
            stack(layers)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        })
    }

    pub(in crate::app) fn notification_stack_view(&self) -> Option<Element<'_, Message>> {
        if self.shell.state.notifications.is_empty() {
            return None;
        }
        let mut toasts = column![].spacing(Metrics::SPACE_2);
        for notification in self.shell.state.notifications.iter().rev().take(4) {
            // Toasts are painted above terminal panes in the base layer.
            toasts = toasts.push(crate::native_caret::occluder(controls::toast(
                notification.message.as_str(),
                notification.kind == NotificationKind::Error,
                Message::NotificationDismissed(notification.id),
            )));
        }
        Some(
            container(toasts)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_right(Length::Fill)
                .align_bottom(Length::Fill)
                .padding(Padding {
                    top: Metrics::SPACE_4,
                    right: Metrics::SPACE_4,
                    bottom: Metrics::TOAST_BOTTOM_INSET,
                    left: Metrics::SPACE_4,
                })
                .into(),
        )
    }
}

fn window_close_body(dirty: bool, running_agents: usize, running_shells: usize) -> String {
    let mut notices = Vec::new();
    if dirty {
        notices.push("Modified editor tabs have unsaved changes.".to_owned());
    }
    match running_shells {
        0 => {}
        1 => notices.push("One shell process is active. Quitting will stop it.".to_owned()),
        count => notices.push(format!(
            "{count} shell processes are active. Quitting will stop them."
        )),
    }
    match running_agents {
        0 => {}
        1 => notices.push(
            "One hosted Agent CLI process is running. Quitting will stop it, while its provider session remains resumable."
                .to_owned(),
        ),
        count => notices.push(format!(
            "{count} hosted Agent CLI processes are running. Quitting will stop them, while their provider sessions remain resumable."
        )),
    }
    notices.join(" ")
}

#[cfg(test)]
mod tests {
    use super::window_close_body;

    #[test]
    fn window_close_body_aggregates_dirty_shell_and_agent_impact() {
        assert_eq!(
            window_close_body(true, 1, 2),
            "Modified editor tabs have unsaved changes. 2 shell processes are active. Quitting will stop them. One hosted Agent CLI process is running. Quitting will stop it, while its provider session remains resumable."
        );
        assert_eq!(
            window_close_body(false, 0, 1),
            "One shell process is active. Quitting will stop it."
        );
    }
}
