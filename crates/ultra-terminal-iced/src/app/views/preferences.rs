use super::*;
use iced::widget::{column, container, mouse_area, row, scrollable, space, text};

impl App {
    pub(in crate::app) fn preferences_view(&self) -> Element<'_, Message> {
        let header = mouse_area(primitives::window_titlebar(
            row![
                space().width(traffic_light_safe_width()),
                text("Preferences").size(Typography::TITLE),
                space().width(Length::Fill),
                controls::preference_icon_button(
                    Icon::Close,
                    "Close Preferences",
                    self.command_message("application.preferences.open"),
                ),
            ]
            .align_y(Alignment::Center)
            .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
            .clip(true),
        ))
        .on_press(Message::WindowDragRequested);

        let mut navigation = column![].spacing(Metrics::SPACE_1);
        for category in PreferencesCategory::ALL {
            navigation = navigation.push(controls::preference_nav_row(
                category.label(),
                self.preferences.category == category,
                Message::PreferencesCategorySelected(category),
            ));
        }
        let navigation = container(navigation)
            .width(Metrics::PREFERENCES_NAV_WIDTH)
            .height(Length::Fill)
            .padding(Metrics::SPACE_3)
            .style(palette::mantle);
        let readable_content = container(
            container(self.preferences_content_view())
                .max_width(Metrics::PREFERENCES_CONTENT_MAX)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .center_x(Length::Fill);
        let content = container(
            scrollable(readable_content)
                .style(palette::scrollable)
                .height(Length::Fill),
        )
        .padding(Metrics::SPACE_5)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(palette::base);

        column![
            header,
            row![navigation, content]
                .spacing(0)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    pub(in crate::app) fn preferences_content_view(&self) -> Element<'_, Message> {
        let content = match self.preferences.category {
            PreferencesCategory::General => self.preferences_general_view(),
            PreferencesCategory::Appearance => self.preferences_appearance_view(),
            PreferencesCategory::Connections => self.preferences.shell_config.view(),
            PreferencesCategory::Terminal => self.preferences_terminal_view(),
            PreferencesCategory::Workspace => self.preferences_workspace_view(),
            PreferencesCategory::Keybindings => self.preferences_keybindings_view(),
        };
        if self.preferences.category == PreferencesCategory::Keybindings {
            return content;
        }
        let Some(error) = &self.preferences.shortcut_error else {
            return content;
        };
        column![
            container(text(error).size(Typography::SECONDARY))
                .padding(Metrics::SPACE_3)
                .width(Length::Fill)
                .style(palette::inline_error),
            content,
        ]
        .spacing(Metrics::SPACE_2)
        .into()
    }

    fn preferences_general_view(&self) -> Element<'_, Message> {
        use crate::updates::Mode;
        let general = column![
                controls::section_heading(
                    "General",
                    "Startup behavior and the default project location.",
                ),
                controls::setting_row(
                    "Restore workspace",
                    "Reopen projects, terminal tabs, files, and project-scoped Inspector state.",
                    controls::PreferenceSegmentedControl::view([
                        controls::SegmentSpec {
                            label: "On",
                            selected: self.config.restore_workspace,
                            message: Message::RestoreWorkspaceSelected(true),
                        },
                        controls::SegmentSpec {
                            label: "Off",
                            selected: !self.config.restore_workspace,
                            message: Message::RestoreWorkspaceSelected(false),
                        },
                    ]),
                ),
                controls::setting_row(
                    "Activity notifications",
                    "Notify on macOS when background commands finish after 10 seconds or a terminal rings its bell.",
                    controls::PreferenceSegmentedControl::view([
                        controls::SegmentSpec {
                            label: "On",
                            selected: self.config.activity_notifications,
                            message: Message::ActivityNotificationsSelected(true),
                        },
                        controls::SegmentSpec {
                            label: "Off",
                            selected: !self.config.activity_notifications,
                            message: Message::ActivityNotificationsSelected(false),
                        },
                    ]),
                ),
                controls::setting_row(
                    "Recover unsaved edits",
                    "Save unencrypted copies of unsaved edits locally every two seconds.",
                    controls::PreferenceSegmentedControl::view([
                        controls::SegmentSpec {
                            label: "On",
                            selected: self.config.crash_recovery,
                            message: Message::CrashRecoverySelected(true),
                        },
                        controls::SegmentSpec {
                            label: "Off",
                            selected: !self.config.crash_recovery,
                            message: Message::CrashRecoverySelected(false),
                        },
                    ]),
                ),
                controls::setting_row(
                    "Default project directory",
                    self.config.default_directory.to_string_lossy().as_ref(),
                    controls::preference_action_button(
                        "Choose Folder…",
                        Message::DefaultDirectoryRequested,
                        ActionKind::Neutral,
                    )
                    .into(),
                ),
                controls::setting_row(
                    "Website data",
                    "Clear Preview cookies, caches, and local website storage. Camera and microphone permissions remain managed by macOS.",
                    controls::preference_action_button(
                        "Clear Website Data…",
                        self.command_message("preview.clear-website-data"),
                        ActionKind::Danger,
                    )
                    .into(),
                ),
            ].spacing(Metrics::SPACE_2);
        if !crate::updates::AVAILABLE {
            return general.into();
        }
        let mode = crate::updates::mode();
        let choices = [
            ("Manual", Mode::Manual),
            ("Notify", Mode::Notify),
            ("On quit", Mode::OnQuit),
        ]
        .map(|(label, value)| controls::SegmentSpec {
            label,
            selected: mode == value,
            message: Message::UpdateModeSelected(value),
        });
        general
            .push(controls::section_heading(
                "Updates",
                concat!("Ultra Terminal ", env!("CARGO_PKG_VERSION")),
            ))
            .push(controls::setting_row(
                "Automatic updates",
                "Check daily and notify me, or download updates and install when I quit.",
                controls::PreferenceSegmentedControl::view(choices),
            ))
            .push(controls::preference_action_button(
                "Check for Updates…",
                self.command_message("application.updates.check"),
                ActionKind::Neutral,
            ))
            .into()
    }

    fn preferences_appearance_view(&self) -> Element<'_, Message> {
        let mut fonts = column![].spacing(Metrics::SPACE_1);
        for family in &self.preferences.font_family_names {
            let label = if self.preferences.font_loading.as_ref() == Some(family) {
                format!("{family} · Loading…")
            } else if self.config.font_family == *family {
                format!("{family} · Selected")
            } else {
                family.clone()
            };
            fonts = fonts.push(controls::preference_bounded_action_button(
                label,
                Message::FontFamilySelected(family.clone()),
                if self.config.font_family == *family {
                    ActionKind::Primary
                } else {
                    ActionKind::Neutral
                },
            ));
        }
        let fonts = scrollable(fonts).style(palette::scrollable).height(180);
        let size_controls = row![
            controls::preference_action_button(
                "−",
                Message::FontSizeChanged(self.workbench.font_size - Metrics::FONT_SIZE_STEP),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Size",
                &self.preferences.font_size_draft,
                "preferences-font-size-input",
                Message::FontSizeDraftChanged,
            )
            .on_submit(Message::FontSizeCommitted)
            .width(84),
            controls::preference_action_button(
                "+",
                Message::FontSizeChanged(self.workbench.font_size + Metrics::FONT_SIZE_STEP),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        let mut themes = column![].spacing(Metrics::SPACE_1);
        for name in &self.preferences.theme_names {
            if let Some(colors) = palette::theme_swatch(name, &self.paths.themes_dir) {
                themes = themes.push(controls::theme_row(
                    name,
                    self.config.theme == *name,
                    colors,
                    Message::ThemeSelected(name.clone()),
                ));
            }
        }
        let density_controls =
            controls::PreferenceSegmentedControl::view(UiDensity::ALL.into_iter().map(|density| {
                controls::SegmentSpec {
                    label: density.label(),
                    selected: self.config.ui_density == density,
                    message: Message::DensitySelected(density),
                }
            }));
        column![
            controls::section_heading(
                "Appearance",
                "Shared semantic themes and terminal typography.",
            ),
            controls::setting_block(
                "Terminal font",
                "Automatic or an installed monospaced font.",
                fonts.into(),
            ),
            controls::setting_row(
                "Terminal font size",
                "Enter a point size directly or use the step controls.",
                size_controls.into(),
            ),
            controls::setting_row(
                "Interface density",
                "Adjust shared row heights, controls, spacing, and panel padding.",
                density_controls,
            ),
            controls::setting_row(
                "Wrap long lines",
                "Apply bounded line wrapping to file editors and Git diffs.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "On",
                        selected: self.config.wrap_long_lines,
                        message: Message::WrapLongLinesSelected(true),
                    },
                    controls::SegmentSpec {
                        label: "Off",
                        selected: !self.config.wrap_long_lines,
                        message: Message::WrapLongLinesSelected(false),
                    },
                ]),
            ),
            text("Theme")
                .size(Typography::PRIMARY)
                .color(palette::text_muted()),
            row![
                controls::preference_action_button(
                    "Import Theme…",
                    Message::ThemeImportRequested,
                    ActionKind::Neutral,
                ),
                (!ultra_terminal_theme::is_ultra_theme(&self.config.theme)).then(|| {
                    controls::preference_action_button(
                        "Export Current Theme…",
                        Message::ThemeExportRequested,
                        ActionKind::Neutral,
                    )
                }),
            ]
            .spacing(Metrics::SPACE_2),
            if let Some(theme) = &self.preferences.pending_theme_import {
                container(
                    row![
                        text(format!("Replace installed theme {:?}?", theme.name))
                            .width(Length::Fill),
                        controls::preference_action_button(
                            "Replace",
                            Message::ThemeImportReplaceConfirmed,
                            ActionKind::Danger,
                        ),
                        controls::preference_action_button(
                            "Cancel",
                            Message::ThemeImportReplaceCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center),
                )
                .padding(Metrics::SPACE_3)
                .style(palette::inline_info)
            } else {
                container("")
            },
            themes,
        ]
        .spacing(Metrics::SPACE_2)
        .into()
    }

    fn preferences_terminal_view(&self) -> Element<'_, Message> {
        let scrollback_controls = row![
            controls::preference_action_button(
                "−",
                Message::ScrollbackChanged(
                    self.config
                        .scrollback
                        .saturating_sub(Metrics::SCROLLBACK_STEP),
                ),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Lines",
                &self.preferences.scrollback_draft,
                "preferences-scrollback-input",
                Message::ScrollbackDraftChanged,
            )
            .on_submit(Message::ScrollbackCommitted)
            .width(112),
            controls::preference_action_button(
                "+",
                Message::ScrollbackChanged(
                    self.config
                        .scrollback
                        .saturating_add(Metrics::SCROLLBACK_STEP),
                ),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        let mouse_bypass_controls = controls::PreferenceSegmentedControl::view(
            TerminalMouseBypassModifier::ALL
                .into_iter()
                .map(|modifier| controls::SegmentSpec {
                    label: modifier.label(),
                    selected: self.config.terminal_mouse_bypass_modifier == modifier,
                    message: Message::TerminalMouseBypassSelected(modifier),
                }),
        );
        let scroll_direction_controls = controls::PreferenceSegmentedControl::view(
            TerminalScrollDirection::ALL
                .into_iter()
                .map(|direction| controls::SegmentSpec {
                    label: direction.label(),
                    selected: self.config.terminal_scroll_direction == direction,
                    message: Message::TerminalScrollDirectionSelected(direction),
                }),
        );
        column![
            controls::section_heading(
                "Terminal",
                "Defaults used when a new terminal tab is created.",
            ),
            controls::setting_block(
                "Shell",
                "Full executable path. Existing tabs keep their current process.",
                controls::text_field(
                    "/bin/zsh",
                    &self.config.shell,
                    "preferences-shell-input",
                    Message::ShellChanged,
                )
                .width(Length::Fill)
                .into(),
            ),
            controls::setting_row(
                "Enhanced prompt editing",
                "Use Mac editing shortcuts in new Zsh tabs with Emacs bindings.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "On",
                        selected: self.config.prompt_editing,
                        message: Message::PromptEditingSelected(true),
                    },
                    controls::SegmentSpec {
                        label: "Off",
                        selected: !self.config.prompt_editing,
                        message: Message::PromptEditingSelected(false),
                    },
                ]),
            ),
            controls::setting_row(
                "Zsh suggestions",
                "Load Homebrew’s zsh-autosuggestions in new Zsh tabs. Install with brew install zsh-autosuggestions.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "On",
                        selected: self.config.zsh_suggestions,
                        message: Message::ZshSuggestionsSelected(true),
                    },
                    controls::SegmentSpec {
                        label: "Off",
                        selected: !self.config.zsh_suggestions,
                        message: Message::ZshSuggestionsSelected(false),
                    },
                ]),
            ),
            controls::setting_row(
                "Scrollback",
                "Enter retained lines directly or use the step controls.",
                scrollback_controls.into(),
            ),
            controls::setting_row(
                "Application mouse bypass",
                "Hold this modifier to select and scroll locally in mouse-aware TUIs.",
                mouse_bypass_controls,
            ),
            controls::setting_row(
                "Terminal scrolling",
                "Natural follows the platform direction. Inverted reverses it.",
                scroll_direction_controls,
            ),
        ]
        .spacing(Metrics::SPACE_2)
        .into()
    }

    fn preferences_workspace_view(&self) -> Element<'_, Message> {
        let rail_intent = self.shell.state.project_rail_intent;
        let inspector_open =
            self.active_project().inspector_placement().intent == InspectorIntent::Open;
        let width_controls = row![
            controls::preference_action_button(
                "−",
                Message::ProjectRailWidthChanged(
                    self.config.project_rail_width_px - Metrics::PROJECT_RAIL_WIDTH_STEP,
                ),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Width",
                &self.preferences.project_rail_width_draft,
                "preferences-project-rail-width-input",
                Message::ProjectRailWidthDraftChanged,
            )
            .on_submit(Message::ProjectRailWidthCommitted)
            .width(96),
            controls::preference_action_button(
                "+",
                Message::ProjectRailWidthChanged(
                    self.config.project_rail_width_px + Metrics::PROJECT_RAIL_WIDTH_STEP,
                ),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        let delay_controls = row![
            controls::preference_action_button(
                "−",
                Message::ProjectRailAutoHideDelayChanged(
                    self.config
                        .project_rail_auto_hide_delay_ms
                        .saturating_sub(Metrics::PROJECT_RAIL_AUTO_HIDE_STEP_MS),
                ),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Delay",
                &self.preferences.project_rail_auto_hide_draft,
                "preferences-project-rail-delay-input",
                Message::ProjectRailAutoHideDraftChanged,
            )
            .on_submit(Message::ProjectRailAutoHideCommitted)
            .width(96),
            controls::preference_action_button(
                "+",
                Message::ProjectRailAutoHideDelayChanged(
                    self.config
                        .project_rail_auto_hide_delay_ms
                        .saturating_add(Metrics::PROJECT_RAIL_AUTO_HIDE_STEP_MS),
                ),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        let inspector_utility_delay_controls = row![
            controls::preference_action_button(
                "−",
                Message::InspectorUtilityAutoHideDelayChanged(
                    self.config
                        .inspector_utility_auto_hide_delay_ms
                        .saturating_sub(Metrics::PROJECT_RAIL_AUTO_HIDE_STEP_MS),
                ),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Delay",
                &self.preferences.inspector_utility_auto_hide_draft,
                "preferences-inspector-utility-delay-input",
                Message::InspectorUtilityAutoHideDraftChanged,
            )
            .on_submit(Message::InspectorUtilityAutoHideCommitted)
            .width(96),
            controls::preference_action_button(
                "+",
                Message::InspectorUtilityAutoHideDelayChanged(
                    self.config
                        .inspector_utility_auto_hide_delay_ms
                        .saturating_add(Metrics::PROJECT_RAIL_AUTO_HIDE_STEP_MS),
                ),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        let inspector_utility_width_controls = row![
            controls::preference_action_button(
                "−",
                Message::InspectorUtilityAutoHideWidthChanged(
                    self.config.inspector_utility_auto_hide_width_px
                        - Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_STEP,
                ),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Width",
                &self.preferences.inspector_utility_auto_hide_width_draft,
                "preferences-inspector-utility-auto-hide-width-input",
                Message::InspectorUtilityAutoHideWidthDraftChanged,
            )
            .on_submit(Message::InspectorUtilityAutoHideWidthCommitted)
            .width(96),
            controls::preference_action_button(
                "+",
                Message::InspectorUtilityAutoHideWidthChanged(
                    self.config.inspector_utility_auto_hide_width_px
                        + Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_STEP,
                ),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        let command_palette_rows_controls = row![
            controls::preference_action_button(
                "−",
                Message::CommandPaletteVisibleRowsChanged(
                    self.config
                        .command_palette_visible_rows
                        .saturating_sub(Metrics::COMMAND_PALETTE_VISIBLE_ROWS_STEP,),
                ),
                ActionKind::Neutral,
            ),
            controls::text_field(
                "Entries",
                &self.preferences.command_palette_visible_rows_draft,
                "preferences-command-palette-rows-input",
                Message::CommandPaletteVisibleRowsDraftChanged,
            )
            .on_submit(Message::CommandPaletteVisibleRowsCommitted)
            .width(96),
            controls::preference_action_button(
                "+",
                Message::CommandPaletteVisibleRowsChanged(
                    self.config
                        .command_palette_visible_rows
                        .saturating_add(Metrics::COMMAND_PALETTE_VISIBLE_ROWS_STEP,),
                ),
                ActionKind::Neutral,
            ),
        ]
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center);
        column![
            controls::section_heading(
                "Workspace",
                "Project rail, Inspector, and command-surface behavior.",
            ),
            controls::setting_row(
                "Project rail",
                "Pin the project rail or let it collapse into the compact control.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "Pinned",
                        selected: rail_intent == ProjectRailIntent::Pinned,
                        message: Message::ProjectRailIntentSelected(ProjectRailIntent::Pinned),
                    },
                    controls::SegmentSpec {
                        label: "Unpinned",
                        selected: rail_intent == ProjectRailIntent::Unpinned,
                        message: Message::ProjectRailIntentSelected(ProjectRailIntent::Unpinned),
                    },
                ]),
            ),
            controls::setting_row(
                "Expanded project rail width",
                "Enter a pixel width directly or use the step controls.",
                width_controls.into(),
            ),
            controls::setting_row(
                "Project rail auto-hide",
                "Enter the hover-preview delay in milliseconds.",
                delay_controls.into(),
            ),
            controls::setting_row(
                "Inspector utility auto-hide delay",
                "Delay before a hover-revealed utility closes, in milliseconds.",
                inspector_utility_delay_controls.into(),
            ),
            controls::setting_row(
                "Inspector utility auto-hide width",
                "Minimum available canvas width required to show the Inspector utility.",
                inspector_utility_width_controls.into(),
            ),
            controls::setting_row(
                "Command palette visible entries",
                "Choose how many commands are shown before the palette scrolls.",
                command_palette_rows_controls.into(),
            ),
            controls::setting_row(
                "Current project Inspector",
                "Open or close this project's persisted Inspector layout.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "Open",
                        selected: inspector_open,
                        message: Message::CurrentProjectInspectorSelected(true),
                    },
                    controls::SegmentSpec {
                        label: "Closed",
                        selected: !inspector_open,
                        message: Message::CurrentProjectInspectorSelected(false),
                    },
                ]),
            ),
            controls::setting_row(
                "New project Inspector",
                "Choose the initial Inspector state for projects opened later.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "Open",
                        selected: self.config.new_project_inspector_open,
                        message: Message::NewProjectInspectorDefaultSelected(true),
                    },
                    controls::SegmentSpec {
                        label: "Closed",
                        selected: !self.config.new_project_inspector_open,
                        message: Message::NewProjectInspectorDefaultSelected(false),
                    },
                ]),
            ),
            controls::setting_row(
                "When moving the final tab",
                "Choose whether dragging the last tab preserves its source pane.",
                controls::PreferenceSegmentedControl::view([
                    controls::SegmentSpec {
                        label: "Keep Pane",
                        selected: !self.config.collapse_empty_pane_after_tab_move,
                        message: Message::CollapseEmptyPaneAfterTabMoveSelected(false),
                    },
                    controls::SegmentSpec {
                        label: "Close Pane",
                        selected: self.config.collapse_empty_pane_after_tab_move,
                        message: Message::CollapseEmptyPaneAfterTabMoveSelected(true),
                    },
                ]),
            ),
        ]
        .spacing(Metrics::SPACE_2)
        .into()
    }

    fn preferences_keybindings_view(&self) -> Element<'_, Message> {
        let query = self
            .preferences
            .keybinding_query
            .trim()
            .to_ascii_lowercase();
        let conflicts = self
            .workbench
            .command_registry
            .shortcut_conflicts(&self.config);
        let mut rows = column![].spacing(Metrics::SPACE_1);
        let mut category = None;
        for descriptor in self.workbench.command_registry.bindable_descriptors() {
            let shortcut = descriptor.effective_shortcut(&self.config);
            let display = shortcut
                .as_ref()
                .map(shortcut_display)
                .unwrap_or_else(|| "Unbound".into());
            if !query.is_empty()
                && !descriptor.label.to_ascii_lowercase().contains(&query)
                && !descriptor.description.to_ascii_lowercase().contains(&query)
                && !descriptor
                    .category
                    .label()
                    .to_ascii_lowercase()
                    .contains(&query)
                && !display.to_ascii_lowercase().contains(&query)
            {
                continue;
            }
            if category != Some(descriptor.category) {
                category = Some(descriptor.category);
                rows = rows.push(controls::menu_section_label(descriptor.category.label()));
            }
            let recording = self.preferences.recording_command == Some(descriptor.id);
            let conflicted = shortcut
                .as_ref()
                .is_some_and(|shortcut| conflicts.contains_key(shortcut));
            let binding = if recording {
                "Press a shortcut…".to_owned()
            } else if conflicted {
                format!("{display} · conflict")
            } else {
                display
            };
            let mut actions = row![
                controls::preference_action_button(
                    if recording { "Cancel" } else { "Record" },
                    if recording {
                        Message::KeybindingRecordingCancelled
                    } else {
                        Message::KeybindingRecordingStarted(descriptor.id)
                    },
                    if recording {
                        ActionKind::Primary
                    } else {
                        ActionKind::Neutral
                    },
                ),
                controls::preference_action_button(
                    "Clear",
                    Message::KeybindingCleared(descriptor.id),
                    ActionKind::Neutral,
                ),
                controls::preference_action_button(
                    "Reset",
                    Message::KeybindingReset(descriptor.id),
                    ActionKind::Neutral,
                ),
            ]
            .spacing(Metrics::SPACE_1)
            .align_y(Alignment::Center);
            if conflicted {
                actions = actions.push(
                    text("Conflict")
                        .size(Typography::METADATA)
                        .color(palette::git_removed_text()),
                );
            }
            rows = rows.push(controls::setting_row(
                descriptor.label,
                descriptor.description,
                row![controls::metadata_badge(binding), actions]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center)
                    .into(),
            ));
        }
        let mut notices = column![].spacing(Metrics::SPACE_2);
        if let Some((_, shortcut)) = &self.preferences.pending_shortcut {
            notices = notices.push(
                container(
                    row![
                        column![
                            text("Terminal input warning").size(Typography::PRIMARY),
                            text(format!(
                                "{} may intercept input intended for a shell or TUI.",
                                shortcut_display(shortcut)
                            ))
                            .size(Typography::METADATA),
                        ]
                        .spacing(Metrics::SPACE_1)
                        .width(Length::Fill),
                        controls::preference_action_button(
                            "Use Shortcut",
                            Message::KeybindingWarningConfirmed,
                            ActionKind::Primary,
                        ),
                        controls::preference_action_button(
                            "Cancel",
                            Message::KeybindingWarningCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center),
                )
                .padding(Metrics::SPACE_3)
                .width(Length::Fill)
                .style(palette::inline_info),
            );
        }
        if self.preferences.reset_all_requested {
            notices = notices.push(
                container(
                    row![
                        text("Reset every keybinding to its registry default?")
                            .size(Typography::PRIMARY)
                            .width(Length::Fill),
                        controls::preference_action_button(
                            "Reset All",
                            Message::KeybindingResetAllConfirmed,
                            ActionKind::Danger,
                        ),
                        controls::preference_action_button(
                            "Cancel",
                            Message::KeybindingResetAllCancelled,
                            ActionKind::Neutral,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .align_y(Alignment::Center),
                )
                .padding(Metrics::SPACE_3)
                .width(Length::Fill)
                .style(palette::inline_error),
            );
        }
        if let Some(error) = &self.preferences.shortcut_error {
            notices = notices.push(
                container(text(error).size(Typography::SECONDARY))
                    .padding(Metrics::SPACE_3)
                    .width(Length::Fill)
                    .style(palette::inline_error),
            );
        }
        column![
            controls::section_heading(
                "Keybindings",
                "Search and configure every singular command from the shared registry.",
            ),
            row![
                controls::text_field(
                    "Search commands and shortcuts",
                    &self.preferences.keybinding_query,
                    "preferences-keybinding-search",
                    Message::KeybindingQueryChanged,
                )
                .width(Length::Fill),
                controls::preference_action_button(
                    "Reset All…",
                    Message::KeybindingResetAllRequested,
                    ActionKind::Neutral,
                ),
            ]
            .spacing(Metrics::SPACE_2)
            .align_y(Alignment::Center),
            notices,
            rows,
        ]
        .spacing(Metrics::SPACE_2)
        .into()
    }
}
