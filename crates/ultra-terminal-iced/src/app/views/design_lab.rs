use super::*;
use iced::widget::{column, container, mouse_area, row, scrollable, space, text};

impl App {
    pub(in crate::app) fn design_lab_view(&self) -> Element<'_, Message> {
        let ui = UiContext::current(system_reduced_motion());
        let _semantic_palette = ui.palette;
        let _typography = ui.typography;
        let surfaces = controls::design_lab_section(
            "Foundations · semantic surfaces and containment",
            column![
                row![
                    primitives::surface(
                        primitives::bounded_label(
                            "Base surface with a deliberately long label that must remain clipped",
                            TextTone::Primary,
                        ),
                        SurfaceStyle::default()
                            .tone(SurfaceTone::Base)
                            .border(BorderRole::Subtle)
                            .radius(RadiusRole::Control)
                            .padding(PaddingRole::Control)
                            .alignment(ContentAlignment::CenterLeading),
                    ),
                    primitives::surface(
                        primitives::bounded_label("Panel surface", TextTone::Secondary),
                        SurfaceStyle::default()
                            .tone(SurfaceTone::Panel)
                            .border(BorderRole::Strong)
                            .radius(RadiusRole::Overlay)
                            .padding(PaddingRole::Panel)
                            .alignment(ContentAlignment::Center),
                    ),
                    primitives::surface(
                        primitives::bounded_label("Raised surface", TextTone::Muted),
                        SurfaceStyle::default()
                            .tone(SurfaceTone::Raised)
                            .padding(PaddingRole::Panel),
                    ),
                ]
                .spacing(ui.metrics.control_gap),
                primitives::bounded_region(primitives::centered_group([
                    controls::metadata_badge("Semantic palette".to_owned()),
                    controls::metadata_badge(format!("{} density", self.config.ui_density.label())),
                    controls::metadata_badge(if ui.motion.reduced {
                        "Reduced motion".to_owned()
                    } else {
                        "Full motion".to_owned()
                    }),
                ])),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let structural_rows = controls::design_lab_section(
            "Foundations · typed structural rows and parent-owned separators",
            column![
                primitives::window_titlebar(primitives::bounded_label(
                    "Window titlebar · 46 px",
                    TextTone::Primary,
                )),
                primitives::structural_separator(
                    primitives::StructuralSeparatorAxis::Horizontal,
                ),
                primitives::pane_tab_bar(primitives::bounded_label(
                    "Pane tab bar · 46 px",
                    TextTone::Secondary,
                )),
                primitives::structural_separator(
                    primitives::StructuralSeparatorAxis::Horizontal,
                ),
                primitives::content_tab_bar(primitives::bounded_label(
                    "Content navigation · 46 px",
                    TextTone::Secondary,
                )),
                primitives::structural_separator(
                    primitives::StructuralSeparatorAxis::Horizontal,
                ),
                primitives::document_bar(primitives::bounded_label(
                    "Document bar · 42 px",
                    TextTone::Secondary,
                )),
                primitives::structural_separator(
                    primitives::StructuralSeparatorAxis::Horizontal,
                ),
                primitives::utility_header(primitives::bounded_label(
                    "Utility header · density row",
                    TextTone::Muted,
                )),
                primitives::structural_separator(
                    primitives::StructuralSeparatorAxis::Horizontal,
                ),
                row![
                    container(primitives::dense_row(primitives::bounded_label(
                        "Dense row · left cell",
                        TextTone::Muted,
                    )))
                    .width(Length::FillPortion(1)),
                    primitives::structural_separator(
                        primitives::StructuralSeparatorAxis::Vertical,
                    ),
                    container(primitives::dense_row(primitives::bounded_label(
                        "Dense row · right cell",
                        TextTone::Muted,
                    )))
                    .width(Length::FillPortion(1)),
                ]
                .spacing(0),
                primitives::structural_separator(
                    primitives::StructuralSeparatorAxis::Horizontal,
                ),
                primitives::status_bar_cell(
                    primitives::bounded_label("Pane status bar · 32 px", TextTone::Muted),
                    Length::Fill,
                ),
            ]
            .spacing(0),
        );
        let actions = controls::design_lab_section(
            "Controls · buttons",
            row![
                controls::action_button("Primary", Message::NotificationTick, ActionKind::Primary,),
                controls::action_button("Neutral", Message::NotificationTick, ActionKind::Neutral,),
                controls::action_button("Danger", Message::NotificationTick, ActionKind::Danger,),
                controls::disabled_action_button("Disabled"),
                controls::disabled_action_button("Loading..."),
            ]
            .spacing(Metrics::SPACE_2)
            .wrap(),
        );
        let icon_buttons = controls::design_lab_section(
            "Controls · momentary, toggle, and selection states",
            row![
                controls::chrome_icon_button(
                    "design-lab-momentary",
                    Icon::FolderOpen,
                    "Momentary",
                    controls::ControlBehavior::Momentary,
                    true,
                    Message::NotificationTick,
                ),
                controls::animated_chrome_toggle_button(
                    "design-lab-toggle-off",
                    Icon::Projects,
                    "Toggle off",
                    false,
                    controls::AnimatedToggleVisual::new(0.0),
                    true,
                    Message::NotificationTick,
                ),
                controls::animated_chrome_toggle_button(
                    "design-lab-toggle-transition",
                    Icon::Projects,
                    "Toggle transition",
                    true,
                    controls::AnimatedToggleVisual::new(0.5),
                    true,
                    Message::NotificationTick,
                ),
                controls::animated_chrome_toggle_button(
                    "design-lab-toggle-on",
                    Icon::Projects,
                    "Toggle on",
                    true,
                    controls::AnimatedToggleVisual::new(1.0),
                    true,
                    Message::NotificationTick,
                ),
                controls::chrome_icon_button(
                    "design-lab-selection-off",
                    Icon::Inspector,
                    "Selection off",
                    controls::ControlBehavior::Selection { selected: false },
                    true,
                    Message::NotificationTick,
                ),
                controls::chrome_icon_button(
                    "design-lab-selection-on",
                    Icon::Inspector,
                    "Selection on",
                    controls::ControlBehavior::Selection { selected: true },
                    true,
                    Message::NotificationTick,
                ),
                controls::chrome_icon_button(
                    "design-lab-disabled",
                    Icon::Settings,
                    "Disabled",
                    controls::ControlBehavior::Momentary,
                    false,
                    Message::NotificationTick,
                ),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let fields = controls::design_lab_section(
            "Controls · text fields",
            column![
                controls::text_field(
                    "Placeholder",
                    self.design_lab.text.as_str(),
                    "design-lab-text-input",
                    Message::DesignLabTextChanged,
                ),
                controls::text_field(
                    "Empty value",
                    "",
                    "design-lab-empty-input",
                    Message::DesignLabTextChanged,
                ),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let rows = controls::design_lab_section(
            "Navigation · rows and shared tabs",
            column![
                controls::list_row(
                    "Normal list row".to_owned(),
                    false,
                    Message::NotificationTick
                ),
                controls::list_row(
                    "Selected list row".to_owned(),
                    true,
                    Message::NotificationTick
                ),
                row![
                    controls::WorkspaceTab::view(
                        "Active workspace",
                        "Active workspace",
                        true,
                        false,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                    controls::WorkspaceTab::view(
                        "Dirty workspace",
                        "Dirty workspace",
                        false,
                        true,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                ],
                row![
                    controls::ContentTab::view(
                        "AGENTS.md",
                        true,
                        false,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                    controls::ContentTab::view(
                        "a/very/long/content/tab/that/truncates.rs",
                        false,
                        true,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                ],
            ]
            .spacing(Metrics::SPACE_2),
        );
        let navigation = controls::design_lab_section(
            "Controls · mode, document context, and feedback",
            column![
                column![
                    text("Semantic menu buttons")
                        .size(Typography::SECONDARY)
                        .color(palette::text_muted()),
                    row![
                        controls::menu_button(
                            controls::MenuButtonRole::Status,
                            Icon::FollowTerminal,
                            None,
                            "Closed status menu",
                            controls::MenuButtonState::enabled(false),
                            Message::NotificationTick,
                        ),
                        controls::menu_button(
                            controls::MenuButtonRole::Status,
                            Icon::ProjectRoot,
                            Some("…/a/very/long/project/context/path".to_owned()),
                            "Open status menu",
                            controls::MenuButtonState::enabled(true),
                            Message::NotificationTick,
                        ),
                        controls::menu_button(
                            controls::MenuButtonRole::Status,
                            Icon::CustomFolder,
                            Some("Focused".to_owned()),
                            "Focused status menu",
                            controls::MenuButtonState {
                                open: false,
                                focused: true,
                                enabled: true,
                            },
                            Message::NotificationTick,
                        ),
                        controls::menu_button(
                            controls::MenuButtonRole::Status,
                            Icon::CustomFolder,
                            Some("Disabled".to_owned()),
                            "Disabled status menu",
                            controls::MenuButtonState::default(),
                            Message::NotificationTick,
                        ),
                    ]
                    .spacing(Metrics::SPACE_2)
                    .wrap(),
                ]
                .spacing(Metrics::SPACE_2),
                column![
                    text("Candidate · exclusive Inspector mode control")
                        .size(Typography::SECONDARY)
                        .color(palette::text_muted()),
                    controls::ExclusiveModeControl::view([
                        controls::ExclusiveModeSpec {
                            action: None,
                            icon: Icon::Code,
                            label: "Files",
                            selected: self.design_lab.files_mode_selected,
                            message: Message::DesignLabInspectorModeSelected(true),
                        },
                        controls::ExclusiveModeSpec {
                            action: None,
                            icon: Icon::Git,
                            label: "Git",
                            selected: !self.design_lab.files_mode_selected,
                            message: Message::DesignLabInspectorModeSelected(false),
                        },
                    ]),
                ]
                .spacing(Metrics::SPACE_2),
                controls::PaneContentNavigation::view(row![
                    controls::ContentTab::view(
                        "AGENTS.md",
                        true,
                        false,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                    controls::ContentTab::view(
                        "theme.rs",
                        false,
                        false,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                ]),
                controls::PaneContentNavigation::view(controls::ReviewContext::view(
                    "Working Tree",
                )),
                controls::DocumentRow::view(
                    Path::new("artifacts/ux-refresh/design-system-spec.md"),
                    Metrics::GALLERY_MAX_WIDTH,
                    true,
                    [controls::MarkdownPresentationControl::view(
                        None,
                        true,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    )],
                ),
                controls::setting_row(
                    "Wrap long lines",
                    "One persisted preference for file editors and Git diffs.",
                    controls::action_button(
                        if self.config.wrap_long_lines {
                            "On"
                        } else {
                            "Off"
                        },
                        Message::WrapLongLinesToggled,
                        ActionKind::Neutral,
                    )
                    .into(),
                ),
                controls::toolbar(
                    row![
                        controls::icon_button(
                            Icon::FilePlus,
                            "New file",
                            Message::NotificationTick,
                        ),
                        controls::icon_button(
                            Icon::FolderPlus,
                            "New folder",
                            Message::NotificationTick,
                        ),
                        controls::icon_button(Icon::Save, "Save", Message::NotificationTick),
                    ]
                    .spacing(Metrics::SPACE_1)
                    .into(),
                ),
                controls::toast(
                    "Informational notification",
                    false,
                    Message::NotificationTick
                ),
                controls::toast("Failure notification", true, Message::NotificationTick),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let collapsed_rail = controls::ProjectRail::view(
            column![
                controls::CollapsedProjectButton::view(
                    "UL".to_owned(),
                    "ultra-terminal",
                    true,
                    Message::NotificationTick,
                ),
                controls::CollapsedProjectButton::view(
                    "CW".to_owned(),
                    "client-workbench",
                    false,
                    Message::NotificationTick,
                ),
                controls::CollapsedProjectButton::view(
                    "RN".to_owned(),
                    "research-notes",
                    false,
                    Message::NotificationTick,
                ),
            ]
            .spacing(Metrics::SPACE_2)
            .align_x(Alignment::Center),
            controls::ProjectRailFooter::view(Message::NotificationTick),
            true,
        );
        let docked_rail = controls::ProjectRail::view(
            column![
                controls::project_row(
                    "ultra-terminal",
                    "~/Development/ultra-terminal".to_owned(),
                    controls::ProjectRowMetadata::GitChanges {
                        language: Some("Rust".to_owned()),
                        added: 18,
                        removed: 4,
                    },
                    true,
                    false,
                    false,
                    Message::NotificationTick,
                    controls::embedded_icon_button(
                        EmbeddedActionRole::ItemTrailing,
                        Icon::More,
                        "Project actions",
                        false,
                        Message::NotificationTick,
                    ),
                ),
                controls::project_row(
                    "client-workbench",
                    "~/Development/client-workbench".to_owned(),
                    controls::ProjectRowMetadata::plain("2 tabs · clean"),
                    false,
                    false,
                    false,
                    Message::NotificationTick,
                    controls::embedded_icon_button(
                        EmbeddedActionRole::ItemTrailing,
                        Icon::More,
                        "Project actions",
                        false,
                        Message::NotificationTick,
                    ),
                ),
            ]
            .spacing(0),
            controls::ProjectRailFooter::view(Message::NotificationTick),
            false,
        );
        let project_navigation = controls::design_lab_section(
            "Navigation · collapsed and docked project rails",
            row![
                container(collapsed_rail)
                    .height(Metrics::GALLERY_EMPTY_HEIGHT)
                    .width(Metrics::RAIL_COLLAPSED),
                container(docked_rail)
                    .height(Metrics::GALLERY_EMPTY_HEIGHT)
                    .width(Metrics::PROJECT_RAIL_WIDTH_DEFAULT),
            ]
            .spacing(Metrics::SPACE_4),
        );
        let density = controls::design_lab_section(
            "Foundations · density",
            controls::SegmentedControl::view(UiDensity::ALL.into_iter().map(|density| {
                controls::SegmentSpec {
                    label: density.label(),
                    selected: self.config.ui_density == density,
                    message: Message::DensitySelected(density),
                }
            })),
        );
        let empty = controls::design_lab_section(
            "States · empty",
            container(controls::empty_state("No files match this filter"))
                .height(Metrics::GALLERY_EMPTY_HEIGHT)
                .style(palette::base),
        );
        let diff_rows = controls::design_lab_section(
            "Content · diff semantics",
            column![
                controls::diff_line("+ added line", controls::DiffTone::Added),
                controls::diff_line("- removed line", controls::DiffTone::Removed),
                controls::diff_line("  context line", controls::DiffTone::Context),
                controls::diff_line("@@ -1,2 +1,3 @@", controls::DiffTone::Hunk),
            ]
            .spacing(0),
        );
        let editor_metadata = row![
            controls::metadata_badge(format!("{:?}", self.design_lab.editor.mode())),
            controls::metadata_badge(format!(
                "{} annotations",
                self.design_lab.editor.annotations().len()
            )),
            controls::metadata_badge(format!(
                "scroll {:.0}",
                self.design_lab.editor.viewport_scroll()
            )),
        ]
        .spacing(Metrics::SPACE_1);
        let code_editor = controls::design_lab_section(
            "Content · code editor and annotations",
            column![
                editor_metadata,
                container(
                    self.design_lab
                        .editor
                        .view()
                        .map(Message::DesignLabEditorEvent)
                )
                .height(Metrics::GALLERY_CODE_HEIGHT)
                .width(Length::Fill)
                .clip(true)
                .style(palette::panel),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let markdown_settings = palette::markdown_settings();
        let markdown_preview = controls::design_lab_section(
            "Content · Markdown preview",
            container(scrollable(
                container(
                    self.design_lab
                        .markdown
                        .view(markdown_settings)
                        .map(Message::MarkdownLinkClicked),
                )
                .padding(Metrics::SPACE_3)
                .max_width(Metrics::DOCUMENT_MAX),
            ))
            .height(Metrics::GALLERY_CODE_HEIGHT)
            .width(Length::Fill)
            .clip(true)
            .style(palette::panel),
        );
        let diff_viewer = DiffViewer::new(&self.design_lab.diff, self.config.wrap_long_lines);
        let structured_diff = controls::design_lab_section(
            "Content · structured diff viewer",
            column![
                row![
                    controls::metadata_badge("Dual line-number gutters".to_owned()),
                    controls::metadata_badge(if self.config.wrap_long_lines {
                        "Wrap on in Preferences".to_owned()
                    } else {
                        "Wrap off in Preferences".to_owned()
                    }),
                ]
                .spacing(Metrics::SPACE_1)
                .align_y(Alignment::Center),
                container(diff_viewer.view(&self.design_lab.diff, false))
                    .height(Metrics::GALLERY_CODE_HEIGHT)
                    .width(Length::Fill)
                    .clip(true)
                    .style(palette::panel),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let system_states = controls::design_lab_section(
            "States · loading, errors, and truncation",
            row![
                primitives::surface(
                    primitives::bounded_label("Loading project files…", TextTone::Secondary),
                    SurfaceStyle::default()
                        .tone(SurfaceTone::Panel)
                        .border(BorderRole::Subtle)
                        .radius(RadiusRole::Overlay)
                        .padding(PaddingRole::Panel)
                        .alignment(ContentAlignment::Center),
                ),
                primitives::surface(
                    primitives::bounded_label(
                        "File index unavailable. Choose another folder.",
                        TextTone::Primary,
                    ),
                    SurfaceStyle::default()
                        .tone(SurfaceTone::Raised)
                        .border(BorderRole::Strong)
                        .radius(RadiusRole::Overlay)
                        .padding(PaddingRole::Panel)
                        .alignment(ContentAlignment::Center),
                ),
                primitives::surface(
                    primitives::bounded_label(
                        "10,000 files indexed · limit reached",
                        TextTone::Muted,
                    ),
                    SurfaceStyle::default()
                        .tone(SurfaceTone::Panel)
                        .border(BorderRole::Subtle)
                        .radius(RadiusRole::Overlay)
                        .padding(PaddingRole::Panel)
                        .alignment(ContentAlignment::Center),
                ),
            ]
            .spacing(ui.metrics.control_gap),
        );
        let preferences = controls::design_lab_section(
            "Controls · Preferences and commands",
            column![
                controls::section_heading(
                    "Appearance",
                    "Shared semantic tokens keep every surface coherent.",
                ),
                controls::setting_row(
                    "Terminal font size",
                    "Applies to the terminal canvas only.",
                    controls::metadata_badge("13 pt".to_owned()),
                ),
                controls::preference_nav_row("Selected category", true, Message::NotificationTick,),
                controls::command_row("Quick Open", "⌘O", true, Message::NotificationTick,),
                palette::builtin_theme_swatch("Catppuccin Frappe")
                    .map(|colors| {
                        controls::theme_row(
                            "Catppuccin Frappe",
                            true,
                            colors,
                            Message::NotificationTick,
                        )
                    })
                    .unwrap_or_else(|| controls::empty_state("Theme swatch unavailable")),
            ]
            .spacing(Metrics::SPACE_2),
        );
        let utility_sections = controls::design_lab_section(
            "Content · flat utility sections",
            column![
                controls::UtilitySection::view(
                    "BRANCH",
                    column![
                        controls::metadata_badge("codex/iced-stabilization".to_owned()),
                        row![
                            controls::action_button(
                                "Pull",
                                Message::NotificationTick,
                                ActionKind::Neutral,
                            ),
                            controls::action_button(
                                "Push",
                                Message::NotificationTick,
                                ActionKind::Neutral,
                            ),
                        ]
                        .spacing(Metrics::SPACE_2),
                    ]
                    .spacing(Metrics::SPACE_2),
                ),
                controls::UtilitySection::view(
                    "CHANGES",
                    column![
                        controls::list_row(
                            "M  src/ui/primitives.rs".to_owned(),
                            true,
                            Message::NotificationTick,
                        ),
                        controls::list_row(
                            "A  artifacts/ux-refresh".to_owned(),
                            false,
                            Message::NotificationTick,
                        ),
                    ]
                    .spacing(0),
                ),
            ]
            .spacing(0),
        );
        let shell_terminal: Element<'_, Message> = primitives::surface(
            primitives::bounded_label(
                "keith  ~/Development/ultra-terminal\n$ cargo test",
                TextTone::Primary,
            ),
            SurfaceStyle::default()
                .tone(SurfaceTone::Base)
                .padding(PaddingRole::Panel)
                .alignment(ContentAlignment::TopLeading),
        );
        let shell_inspector: Element<'_, Message> = primitives::surface(
            column![
                row![
                    controls::ContentTab::view(
                        "AGENTS.md",
                        true,
                        false,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                    controls::ContentTab::view(
                        "theme.rs",
                        false,
                        false,
                        Message::NotificationTick,
                        Message::NotificationTick,
                    ),
                ],
                primitives::bounded_label(
                    "1  pub struct CodeSurface {\n2      wrap: bool,\n3  }",
                    TextTone::Secondary,
                ),
            ]
            .spacing(0),
            SurfaceStyle::default()
                .tone(SurfaceTone::Panel)
                .border(BorderRole::Subtle)
                .radius(RadiusRole::Structural)
                .alignment(ContentAlignment::TopLeading),
        );
        let shell = controls::design_lab_section(
            "Shell · collapsed rail, terminal, and structural Inspector",
            container(
                row![
                        controls::ProjectRail::view(
                            column![controls::CollapsedProjectButton::view(
                                "UL".to_owned(),
                                "ultra-terminal",
                                true,
                                Message::NotificationTick,
                            ),]
                            .spacing(Metrics::SPACE_2)
                            .align_x(Alignment::Center),
                            controls::ProjectRailFooter::view(Message::NotificationTick),
                            true,
                        ),
                        column![
                            primitives::pane_tab_bar(row![
                                controls::WorkspaceTab::view(
                                    "shell",
                                    "shell",
                                    true,
                                    false,
                                    Message::NotificationTick,
                                    Message::NotificationTick,
                                ),
                                controls::icon_button(
                                    Icon::Add,
                                    "New terminal tab",
                                    Message::NotificationTick,
                                ),
                            ]),
                            shell_terminal,
                            primitives::status_bar_cell(
                                primitives::bounded_label(
                                    "~/Development/ultra-terminal",
                                    TextTone::Muted,
                                ),
                                Length::Fill,
                            ),
                        ]
                        .spacing(0)
                        .width(Length::FillPortion(3)),
                        column![
                            primitives::pane_tab_bar(controls::TitlebarActionCluster::view([
                                controls::InspectorFeatureSwitcher::view(
                                    0,
                                    Message::NotificationTick,
                                    Message::NotificationTick,
                                    Message::NotificationTick,
                                ),
                                controls::icon_button(
                                    Icon::UtilityRail,
                                    "Toggle Inspector utility rail",
                                    Message::NotificationTick,
                                ),
                                controls::icon_button(
                                    Icon::Inspector,
                                    "Hide Inspector",
                                    Message::NotificationTick,
                                ),
                            ])),
                            shell_inspector,
                            primitives::status_bar_cell(
                                primitives::bounded_label(
                                    "Ln 18, Col 4 · UTF-8 · LF",
                                    TextTone::Muted,
                                ),
                                Length::Fill,
                            ),
                        ]
                        .spacing(0)
                        .width(Length::FillPortion(2)),
                    ]
                .spacing(0),
            )
            .height(Metrics::DESIGN_LAB_SHELL_HEIGHT)
            .width(Length::Fill)
            .clip(true),
        );

        let design_lab = container(
            column![
                column![
                    text(concat!(env!("ULTRA_PRODUCT_NAME"), " Design Lab"))
                        .size(Typography::DISPLAY),
                    text("Deterministic semantic primitives and shell compositions")
                        .size(Typography::SECONDARY)
                        .color(palette::text_muted()),
                ]
                .spacing(Metrics::SPACE_1),
                scrollable(
                    column![
                        surfaces,
                        structural_rows,
                        actions,
                        icon_buttons,
                        fields,
                        rows,
                        navigation,
                        project_navigation,
                        density,
                        diff_rows,
                        code_editor,
                        markdown_preview,
                        structured_diff,
                        utility_sections,
                        system_states,
                        preferences,
                        empty,
                        shell
                    ]
                    .spacing(Metrics::SPACE_4)
                )
                .height(Length::Fill),
            ]
            .spacing(Metrics::SPACE_5),
        )
        .padding(Metrics::SPACE_6)
        .max_width(Metrics::GALLERY_MAX_WIDTH)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(palette::base);
        let header = mouse_area(primitives::window_titlebar(
            row![
                space().width(traffic_light_safe_width()),
                text("Design Lab").size(Typography::PRIMARY),
                space().width(Length::Fill),
                controls::icon_button(Icon::Close, "Close Design Lab", Message::DesignLabToggled,),
            ]
            .spacing(Metrics::SPACE_2)
            .align_y(Alignment::Center)
            .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
            .clip(true),
        ))
        .on_press(Message::WindowDragRequested);
        column![
            header,
            container(design_lab)
                .center_x(Length::Fill)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(palette::base),
        ]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}
