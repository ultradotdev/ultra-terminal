use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};
use syn::{
    Expr, ExprCall, ExprLit, ExprMethodCall, ExprPath, ExprStruct, File, ItemConst, ItemEnum,
    ItemFn, ItemStruct, Lit, Macro,
};

const REQUIRED_PRIMITIVES: &[&str] = &[
    "action_button",
    "animated_chrome_toggle_button",
    "chrome_icon_button",
    "command_row",
    "dialog",
    "diff_line",
    "form_dialog",
    "git_utility_file_row",
    "selected_icon_button",
    "disabled_action_button",
    "embedded_icon_button",
    "empty_state",
    "expandable_tree_row",
    "file_tree_row",
    "workspace_body",
    "git_review_file_header",
    "design_lab_section",
    "icon_button",
    "inspector_scope_control",
    "list_row",
    "menu_button",
    "multiline_field",
    "metadata_badge",
    "pinned_panel",
    "overlay_menu_items_at_width",
    "preference_nav_row",
    "project_row",
    "project_rail_header",
    "segment",
    "section_heading",
    "setting_row",
    "text_field",
    "theme_row",
    "toast",
    "toolbar",
    "bounded_label",
    "bounded_region",
    "bordered_card_surface",
    "centered_group",
    "content_tab_bar",
    "dense_row",
    "document_bar",
    "pane_tab_bar",
    "status_bar_cell",
    "structural_row",
    "structural_separator",
    "surface",
    "titlebar_slot",
    "utility_header",
    "window_titlebar",
];

const REQUIRED_TYPES: &[&str] = &[
    "AdaptiveTabBarPlan",
    "AdaptiveTabStrip",
    "AnimatedToggleVisual",
    "CanvasToolbar",
    "CodeSurface",
    "CollapsedProjectButton",
    "ControlBehavior",
    "ContentTab",
    "DrawerSurface",
    "DiffViewer",
    "DocumentRow",
    "EmbeddedActionRole",
    "ExclusiveModeControl",
    "HoverRevealController",
    "HoverRevealRegion",
    "HoverRevealTransition",
    "InteractionState",
    "InteractiveItemSurface",
    "InspectorModeControl",
    "InspectorFeatureSwitcher",
    "InspectorUtilityIntent",
    "InspectorUtilityPresentation",
    "InspectorUtilityReveal",
    "InspectorUtilityRevealState",
    "MarkdownPresentationControl",
    "MenuButtonRole",
    "MenuButtonState",
    "MotionValue",
    "TopEdgePaneHeader",
    "PaneFrame",
    "PaneFrameContent",
    "PaneHeaderPlacement",
    "PaneMinimum",
    "PaneRegion",
    "PaneContentNavigation",
    "ProjectRail",
    "ProjectRailFooter",
    "ProjectRailHeader",
    "ProjectRailPresentation",
    "ProjectRailReveal",
    "ProjectRailRevealState",
    "RadiusRole",
    "BoundaryInteraction",
    "ResizeBoundaryState",
    "ReviewContext",
    "TabBarPresentation",
    "TabBarTrailingClusterPlan",
    "TabNavigator",
    "TabNavigatorItem",
    "TabNavigatorSection",
    "SegmentedControl",
    "SelectionRole",
    "SurfaceStyle",
    "StructuralRowRole",
    "StructuralBoundary",
    "StructuralBoundaryRole",
    "StructuralSeparatorAxis",
    "TabLevel",
    "TitlebarActionCluster",
    "ToggleMotion",
    "UtilitySection",
    "WorkspaceTab",
    "WorkspaceGrid",
    "WorkspaceRegionPlan",
    "EdgeMask",
    "WorkbenchTopChromeSlots",
    "ShellPolicy",
    "ShellPresentationSnapshot",
    "PaneFramePlan",
    "UtilityFramePlan",
    "WorkbenchFramePlan",
];

const REQUIRED_ARCHITECTURE_TYPES: &[&str] = &[
    "DocumentStore",
    "EditorDocument",
    "EditorViewRegistry",
    "EditorViewState",
    "GitFileReview",
    "GitCommitDraft",
    "GitStatusCatalog",
    "GitCatalogPhase",
    "GitCatalogEvent",
    "GitPatchState",
    "GitRepositoryService",
    "GitWorkspaceState",
    "InspectorInstanceId",
    "InspectorContextRuntime",
    "InspectorContextState",
    "AgentSessionsPresentation",
    "AgentSessionRegistry",
    "InspectorFeature",
    "InspectorPanePlacement",
    "InspectorScopeSource",
    "InspectorWorkspace",
    "InspectorWorkspacePresentation",
    "InspectorWorkspaceScope",
    "PaneScope",
    "PrimaryInspectorPersistenceAdapter",
    "ProjectServices",
    "ProjectWorkbench",
    "WorkbenchShell",
    "WorkspaceLayoutNode",
    "WorkspacePaneId",
    "CommandLabel",
    "CommandRegistry",
    "CommandId",
    "CommandDescriptor",
    "CommandRequest",
    "CommandTarget",
    "CommandRoute",
    "CommandAvailability",
    "TerminalTab",
    "TerminalTabActivity",
    "TerminalRenderState",
    "TerminalVisualKey",
    "TerminalPointerCapture",
    "TerminalPointerCaptureKind",
    "ScopedTerminalMouseEvent",
    "TerminalTabScope",
    "TerminalTabViewState",
    "WorkspaceTabId",
    "WorkspaceTabEntry",
    "WorkspaceTab",
    "PaneWorkspace",
    "PaneWorkspacePresentation",
    "PaneWorkspaceScope",
    "PrimaryPanePersistenceAdapter",
    "WindowStateController",
    "PersistedWindowState",
];

fn main() {
    let source_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rust_files(&source_root, &mut files);
    let app_module_root = source_root.join("app");
    let app_chrome_source =
        fs::read_to_string(app_module_root.join("views/chrome.rs")).unwrap_or_default();
    let app_panes_source =
        fs::read_to_string(app_module_root.join("views/panes.rs")).unwrap_or_default();
    let app_overlays_source =
        fs::read_to_string(app_module_root.join("views/overlays.rs")).unwrap_or_default();
    let app_workbench_view_source =
        fs::read_to_string(app_module_root.join("views/workbench.rs")).unwrap_or_default();
    let app_runtime_source =
        fs::read_to_string(app_module_root.join("controllers/workbench/runtime.rs"))
            .unwrap_or_default();
    let workbench_controller_source =
        fs::read_to_string(app_module_root.join("controllers/workbench/mod.rs"))
            .unwrap_or_default();
    let app_subscriptions_source =
        fs::read_to_string(app_module_root.join("subscriptions.rs")).unwrap_or_default();
    let app_helpers_source =
        fs::read_to_string(app_module_root.join("helpers.rs")).unwrap_or_default();
    let shell_controller_source =
        fs::read_to_string(app_module_root.join("controllers/shell.rs")).unwrap_or_default();
    let agent_sessions_controller_source =
        fs::read_to_string(app_module_root.join("controllers/workbench/agent_sessions.rs"))
            .unwrap_or_default();
    let mock_agent_provider_source =
        fs::read_to_string(source_root.join("agents/providers/mock.rs")).unwrap_or_default();
    let codex_provider_source =
        fs::read_to_string(source_root.join("agents/providers/codex.rs")).unwrap_or_default();
    let claude_provider_source =
        fs::read_to_string(source_root.join("agents/providers/claude.rs")).unwrap_or_default();
    let antigravity_provider_source =
        fs::read_to_string(source_root.join("agents/providers/antigravity.rs")).unwrap_or_default();
    let gemini_provider_source =
        fs::read_to_string(source_root.join("agents/providers/gemini.rs")).unwrap_or_default();
    let opencode_provider_source =
        fs::read_to_string(source_root.join("agents/providers/opencode.rs")).unwrap_or_default();
    let agent_process_source =
        fs::read_to_string(source_root.join("agents/process.rs")).unwrap_or_default();
    let app_root_source = fs::read_to_string(source_root.join("app.rs")).unwrap_or_default();
    let controls_source =
        fs::read_to_string(source_root.join("ui/controls.rs")).unwrap_or_default();
    let icons_source = fs::read_to_string(source_root.join("ui/icons.rs")).unwrap_or_default();
    let ui_primitives_source =
        fs::read_to_string(source_root.join("ui/primitives.rs")).unwrap_or_default();
    let ui_metrics_source =
        fs::read_to_string(source_root.join("ui/metrics.rs")).unwrap_or_default();
    let palette_source = fs::read_to_string(source_root.join("palette.rs")).unwrap_or_default();
    let code_surface_source =
        fs::read_to_string(source_root.join("ui/code_surface.rs")).unwrap_or_default();
    let virtual_list_source =
        fs::read_to_string(source_root.join("ui/virtual_list.rs")).unwrap_or_default();
    let workspace_source = fs::read_to_string(source_root.join("workspace.rs")).unwrap_or_default();
    let files_source = fs::read_to_string(source_root.join("files.rs")).unwrap_or_default();
    let git_source = fs::read_to_string(source_root.join("git.rs")).unwrap_or_default();
    let fixture_source = fs::read_to_string(source_root.join("fixture.rs")).unwrap_or_default();
    let folder_watcher_source =
        fs::read_to_string(source_root.join("folder_watcher.rs")).unwrap_or_default();
    let terminal_canvas_source =
        fs::read_to_string(source_root.join("terminal_canvas.rs")).unwrap_or_default();
    let crate_root = source_root.parent().unwrap_or(source_root.as_path());
    let workspace_root = crate_root
        .parent()
        .and_then(Path::parent)
        .unwrap_or(crate_root);
    let vendored_editor_root = crate_root.join("vendor/iced-code-editor/src/canvas_editor");
    let editor_canvas_source =
        fs::read_to_string(vendored_editor_root.join("canvas_impl.rs")).unwrap_or_default();
    let editor_selection_source =
        fs::read_to_string(vendored_editor_root.join("selection.rs")).unwrap_or_default();
    let editor_update_source =
        fs::read_to_string(vendored_editor_root.join("update.rs")).unwrap_or_default();
    let warning_check_source =
        fs::read_to_string(workspace_root.join("scripts/check_cargo_warnings.py"))
            .unwrap_or_default();
    let warning_baseline_source = fs::read_to_string(
        workspace_root.join("artifacts/ui-delivery/reports/gate-c-cargo-warning-baseline.json"),
    )
    .unwrap_or_default();
    let iced_manifest_source = fs::read_to_string(
        source_root
            .parent()
            .unwrap_or(source_root.as_path())
            .join("Cargo.toml"),
    )
    .unwrap_or_default();
    let workspace_manifest_source =
        fs::read_to_string(workspace_root.join("Cargo.toml")).unwrap_or_default();
    let vendored_scrollable_source =
        fs::read_to_string(crate_root.join("vendor/iced_widget/src/scrollable.rs"))
            .unwrap_or_default();
    let persistence_source =
        fs::read_to_string(source_root.join("persistence.rs")).unwrap_or_default();
    let language_source = fs::read_to_string(source_root.join("language.rs")).unwrap_or_default();
    let documents_source = fs::read_to_string(source_root.join("documents.rs")).unwrap_or_default();
    let syntax_source = fs::read_to_string(source_root.join("syntax.rs")).unwrap_or_default();
    let preview_source = fs::read_to_string(source_root.join("preview.rs")).unwrap_or_default();
    let preview_bridge_source =
        fs::read_to_string(source_root.join("preview_bridge.rs")).unwrap_or_default();
    let focus_source = fs::read_to_string(source_root.join("ui/focus.rs")).unwrap_or_default();
    let vendored_text_input_source =
        fs::read_to_string(crate_root.join("vendor/iced_widget/src/text_input.rs"))
            .unwrap_or_default();
    let vendored_editor_theme_source =
        fs::read_to_string(crate_root.join("vendor/iced-code-editor/src/theme.rs"))
            .unwrap_or_default();
    let ultra_markdown_syntax_source = fs::read_to_string(
        crate_root.join("vendor/iced-code-editor/src/canvas_editor/ultra_markdown.sublime-syntax"),
    )
    .unwrap_or_default();
    let preview_live_geometry_source = preview_bridge_source
        .split("pub fn try_sync_preview_surface_geometry")
        .nth(1)
        .and_then(|source| source.split("fn sync_preview_surfaces_with_parent").next())
        .unwrap_or_default();
    let app_routing_source =
        fs::read_to_string(app_module_root.join("routing.rs")).unwrap_or_default();
    let app_shell_compatibility_source =
        fs::read_to_string(app_module_root.join("shell_compatibility.rs")).unwrap_or_default();
    let app_compatibility_source =
        fs::read_to_string(app_module_root.join("compatibility.rs")).unwrap_or_default();
    let app_messages_source =
        fs::read_to_string(app_module_root.join("messages.rs")).unwrap_or_default();
    let app_commands_source =
        fs::read_to_string(app_module_root.join("commands.rs")).unwrap_or_default();
    let app_preferences_controller_source =
        fs::read_to_string(app_module_root.join("controllers/preferences.rs")).unwrap_or_default();
    let app_preferences_view_source =
        fs::read_to_string(app_module_root.join("views/preferences.rs")).unwrap_or_default();
    let font_source = fs::read_to_string(source_root.join("font.rs")).unwrap_or_default();
    let theme_source = fs::read_to_string(
        source_root
            .parent()
            .and_then(Path::parent)
            .unwrap_or(source_root.as_path())
            .join("ultra-terminal-theme/src/lib.rs"),
    )
    .unwrap_or_default();
    let theme_crate_root = source_root
        .parent()
        .and_then(Path::parent)
        .unwrap_or(source_root.as_path())
        .join("ultra-terminal-theme");
    let ultra_theme_source =
        fs::read_to_string(theme_crate_root.join("src/ultra.rs")).unwrap_or_default();
    let ultra_theme_tests_source =
        fs::read_to_string(theme_crate_root.join("tests/ultra_themes.rs")).unwrap_or_default();
    let color_provenance_source =
        fs::read_to_string(crate_root.join("tests/color_provenance.rs")).unwrap_or_default();
    let app_menus_source = fs::read_to_string(source_root.join("ui/menus.rs")).unwrap_or_default();
    let macos_window_source =
        fs::read_to_string(source_root.join("macos_window.rs")).unwrap_or_default();
    let final_command_access_capture_source = fs::read_to_string(
        source_root
            .parent()
            .unwrap_or(source_root.as_path())
            .join("capture_final_command_access.sh"),
    )
    .unwrap_or_default();
    let scalable_project_files_capture_source = fs::read_to_string(
        source_root
            .parent()
            .unwrap_or(source_root.as_path())
            .join("capture_scalable_project_files.sh"),
    )
    .unwrap_or_default();
    let tab_strip_source =
        fs::read_to_string(source_root.join("ui/tab_strip.rs")).unwrap_or_default();
    let inspector_empty_chrome_owns_window_drag = app_chrome_source
        .contains("WorkspacePane::Inspector(inspector)")
        && app_chrome_source.contains("let empty_chrome = mouse_area(")
        && app_chrome_source.contains(".on_press(Message::WindowDragRequested)")
        && app_chrome_source.contains("stack![\n                                empty_chrome,");
    let inspector_editor_tabs_join_pane_drag_lifecycle = app_chrome_source
        .contains("ContentTab::view_pointer_owned(")
        && controls_source.contains("selected: bool,\n        focused: bool,")
        && controls_source
            .contains("TabLevel::Content,\n            selected,\n            focused,")
        && app_chrome_source.contains("self.focus.is_document(scope)")
        && app_chrome_source.matches("self.focus.is_preview(").count() == 2
        && focus_source.contains("FocusTarget::Preview | FocusTarget::PreviewLocation")
        && focus_source.contains("self.current.preview_view_id == Some(view_id)")
        && app_chrome_source.contains("InspectorEditorTabPressed")
        && app_chrome_source.contains("InspectorEditorTabPointerMoved")
        && workbench_controller_source.contains("InspectorEditor {")
        && app_runtime_source.contains("begin_inspector_editor_tab_drag")
        && app_routing_source.contains("EditorViewMessage::Select")
        && app_routing_source.contains("InspectorWorkspaceMessage::SelectPreview(view_id)")
        && app_runtime_source.contains("transfer_inspector_editor_to_general(")
        && !app_runtime_source.contains("transfer_general_tab_to_inspector");
    let shared_command_registry_is_comprehensive_and_controller_owned = app_commands_source
        .contains("pub(crate) struct CommandRegistry")
        && app_commands_source.contains("pub(crate) struct CommandDescriptor")
        && app_commands_source.contains("pub(crate) enum CommandAvailability")
        && app_commands_source.contains("pub(crate) struct CommandRequest")
        && app_commands_source.contains("pub git_scope: Option<GitMutationScope>")
        && app_commands_source.matches("descriptor(").count() >= 50
        && app_commands_source.contains("CommandVisibility::Hidden(reason)")
        && workbench_controller_source.contains("pub command_registry: CommandRegistry")
        && app_runtime_source.contains("fn command_availability(")
        && app_runtime_source.contains("fn perform_command_request(")
        && app_runtime_source.contains("Command context changed; reopen the palette and try again")
        && !app_commands_source.contains("Message::")
        && !app_root_source.contains("PaletteAction")
        && !shell_controller_source.contains("PaletteAction");
    let command_surfaces_share_exact_registry_requests = app_overlays_source
        .contains("self.filtered_palette_commands()")
        && app_overlays_source
            .contains("Message::CommandPaletteActionSelected(command.request.clone())")
        && app_subscriptions_source.contains(".command_registry")
        && app_subscriptions_source.contains(".bindable_descriptors()")
        && app_subscriptions_source.contains(".effective_shortcut(&self.config)")
        && app_subscriptions_source.contains("shortcut_matches(&shortcut, &key, modifiers)")
        && app_subscriptions_source.contains("shortcut_conflicts(&self.config)")
        && app_subscriptions_source.contains("host_owned_key_presses.remove(&key_id)")
        && app_helpers_source.contains("Message::CommandRequested(CommandRequest")
        && app_menus_source.contains("Message::CommandRequested(CommandRequest")
        && app_chrome_source.contains("self.command_message(\"inspector.toggle\")")
        && app_panes_source.contains("self.command_message(\"git.fetch\")")
        && app_panes_source.contains("self.command_message_for_path(\"git.selected.stage\"")
        && app_runtime_source.contains("fresh.git_scope == Some(scope)")
        && app_runtime_source.contains("project.services.agent_sessions.session(key).is_some()")
        && !persistence_source.contains("command_palette_query")
        && !persistence_source.contains("command_palette_selected")
        && !persistence_source.contains("CommandAvailability");
    let global_control_button_source = source_between(
        &palette_source,
        "pub fn control_button(",
        "pub fn selected_control_button(",
    )
    .unwrap_or_default();
    let global_menu_button_source = source_between(
        &palette_source,
        "pub fn menu_button(",
        "pub fn toggled_control_button(",
    )
    .unwrap_or_default();
    let global_toggled_button_source = source_between(
        &palette_source,
        "pub fn toggled_control_button(",
        "pub fn animated_toggle_button(",
    )
    .unwrap_or_default();
    let preferences_button_affordance_is_scoped = app_preferences_view_source
        .contains("controls::preference_action_button(")
        && app_preferences_view_source.contains("controls::PreferenceSegmentedControl::view")
        && controls_source.contains("pub fn preference_action_button")
        && controls_source.contains("pub struct PreferenceSegmentedControl")
        && palette_source.contains("pub fn preference_control_button")
        && palette_source.contains("fn preference_segment_style(")
        && palette_source.contains("pub fn preference_segment_button")
        && palette_source.contains("pub fn selected_preference_segment_button")
        && palette_source.contains("MIN_PREFERENCE_SEGMENT_STATE_CONTRAST")
        && palette_source.contains("MIN_PREFERENCE_SEGMENT_TEXT_CONTRAST")
        && controls_source.contains("palette::preference_segment_button")
        && controls_source.contains("palette::selected_preference_segment_button")
        && global_control_button_source
            .contains("button_surface(status, false, Metrics::RADIUS_CONTROL, false)")
        && !global_control_button_source.contains("border_subtle")
        && !global_menu_button_source.contains("border_strong")
        && !global_toggled_button_source.contains("border_strong");
    let primary_actions_are_distinct_from_selected_controls = controls_source
        .contains("ActionKind::Primary => palette::primary_action_button")
        && controls_source
            .contains("ActionKind::Primary => palette::primary_preference_action_button")
        && palette_source.contains("pub fn primary_action_button(")
        && theme_source.contains("pub button_primary_background: Option<String>")
        && theme_source.contains("pub button_selected_background: Option<String>")
        && !controls_source.contains("ActionKind::Primary => palette::selected_control_button");
    let danger_actions_use_dedicated_schema_roles = controls_source
        .contains("ActionKind::Danger => palette::danger_control_button")
        && palette_source.contains("pub fn danger_action_button(")
        && palette_source.contains("roles.button_danger_hover_background")
        && theme_source.contains("pub button_danger_background: Option<String>")
        && !palette_source.contains(
            "pub fn danger_control_button(_: &Theme, status: button::Status) -> button::Style {\n    button_surface",
        );
    let preferences_configuration_is_functional_and_registry_generated = persistence_source
        .contains("pub const CONFIG_SCHEMA_VERSION: u32 = 4")
        && persistence_source
            .contains("pub shortcut_overrides: BTreeMap<String, ShortcutOverride>")
        && persistence_source.contains("pub new_project_inspector_open: bool")
        && persistence_source.contains("pub inspector_utility_auto_hide_delay_ms: u64")
        && persistence_source.contains("pub inspector_utility_auto_hide_width_px: f32")
        && persistence_source.contains("pub command_palette_visible_rows: usize")
        && persistence_source.contains("pub collapse_empty_pane_after_tab_move: bool")
        && app_preferences_view_source.contains("text(\"Preferences\").size(Typography::TITLE)")
        && !app_preferences_view_source.contains("text(\"Ultra Terminal\")")
        && preferences_button_affordance_is_scoped
        && app_preferences_view_source
            .contains("controls::text_field(\n                    \"/bin/zsh\"")
        && app_preferences_view_source.contains("Current project Inspector")
        && app_preferences_view_source.contains("New project Inspector")
        && app_preferences_view_source.contains("Inspector utility auto-hide delay")
        && app_preferences_view_source.contains("Inspector utility auto-hide width")
        && app_preferences_view_source.contains("Command palette visible entries")
        && app_preferences_view_source.contains("When moving the final tab")
        && app_preferences_view_source.contains("Keep Pane")
        && app_preferences_view_source.contains("Close Pane")
        && app_preferences_view_source.contains(".bindable_descriptors()")
        && app_preferences_view_source.contains("KeybindingRecordingStarted")
        && app_preferences_view_source.contains("ThemeImportRequested")
        && app_preferences_view_source.contains("ThemeExportRequested")
        && app_preferences_controller_source.contains("FontFamilyPrepared")
        && app_preferences_controller_source.contains("KeybindingWarningConfirmed")
        && app_preferences_controller_source.contains("KeybindingResetAllConfirmed")
        && app_routing_source.contains("self.config.inspector_utility_auto_hide_delay_ms")
        && app_routing_source.contains("self.config.inspector_utility_auto_hide_width_px")
        && app_overlays_source.contains("self.config.command_palette_visible_rows")
        && app_commands_source.contains("application.theme.preferences")
        && app_commands_source.contains("Open Theme Preferences")
        && app_commands_source.contains("matches.retain(|(_, _, exact)| *exact)")
        && font_source.contains("installed_monospaced_families")
        && font_source.contains("prepare_family")
        && font_source.contains("pub fn activate")
        && theme_source.contains("cannot shadow an existing theme")
        && !persistence_source.contains("recording_command")
        && !persistence_source.contains("pending_shortcut")
        && !persistence_source.contains("keybinding_query");
    let numeric_preferences_debounce_is_controller_owned = app_preferences_controller_source
        .contains("numeric_draft_generation")
        && app_preferences_controller_source.contains("dirty_numeric_drafts")
        && app_preferences_controller_source.contains("NumericDraftCommitDue")
        && app_preferences_controller_source
            .contains("Metrics::PREFERENCES_NUMERIC_SAVE_DEBOUNCE_MS")
        && app_preferences_controller_source.contains("commit_numeric_drafts(ALL_NUMERIC_DRAFTS)")
        && app_routing_source.contains("SettingsPatch::NumericPreferences(patch)")
        && app_routing_source.contains("self.save_config_silently();")
        && !persistence_source.contains("numeric_draft_generation")
        && !persistence_source.contains("dirty_numeric_drafts");
    let command_palette_keyboard_selection_owns_highlight_and_scroll = controls_source
        .contains("palette::command_palette_row(theme, status, selected)")
        && palette_source.contains("pub fn command_palette_row(")
        && palette_source.contains("if keyboard_selected")
        && palette_source.contains("roles.accent_primary")
        && workbench_controller_source.contains("fn command_palette_selection_offset(")
        && workbench_controller_source.contains("Metrics::CONTROL + Metrics::SPACE_1")
        && app_runtime_source.contains("command_palette_selection_offset(")
        && app_runtime_source.contains("self.shell.state.command_palette_selected");
    let quick_open_keyboard_navigation_remains_modal_and_transient = app_subscriptions_source
        .contains("if self.routed_inspector().files.quick_open_visible")
        && app_subscriptions_source.contains("match quick_open_key_action(&key)")
        && app_subscriptions_source.contains("captured_semantic_keyboard_event")
        && app_subscriptions_source.contains("| FocusTarget::QuickOpen")
        && app_subscriptions_source.contains("QuickOpenKeyAction::Next")
        && app_subscriptions_source.contains("QuickOpenKeyAction::Previous")
        && app_subscriptions_source.contains("QuickOpenKeyAction::First")
        && app_subscriptions_source.contains("QuickOpenKeyAction::Last")
        && app_subscriptions_source.contains("QuickOpenKeyAction::Open")
        && app_overlays_source.contains("index == state.quick_open_selected")
        && app_overlays_source.contains(".id(\"quick-open-results\")")
        && app_routing_source.contains(".get(selected)")
        && app_routing_source.contains("capture_inspector_focus_target(FocusTarget::QuickOpen")
        && app_routing_source.contains("dismiss_focus_target(FocusTarget::QuickOpen)")
        && app_routing_source
            .matches("open_file_from_quick_open(path, destination)")
            .count()
            >= 2
        && workbench_controller_source.contains("fn resolve_quick_open_destination(")
        && workbench_controller_source.contains("QuickOpenDestination::Pane")
        && workbench_controller_source.contains("QuickOpenDestination::Inspector")
        && app_shell_compatibility_source.contains("fn open_file_from_quick_open(")
        && app_shell_compatibility_source.contains("open_editor_path_in_pane(pane, &path, wrap)")
        && app_runtime_source.contains("fn capture_inspector_focus_target(")
        && app_runtime_source.contains("view.surface.lose_focus()")
        && app_runtime_source.contains("view.surface.gain_focus()")
        && app_runtime_source.contains("target.focus_kind == CommandFocusKind::Pane")
        && app_runtime_source.contains("self.transfer_pane_focus(pane.into())")
        && app_runtime_source.contains("command_focus_context_is_live(")
        && !persistence_source.contains("quick_open_selected");
    let comprehensive_command_fixture_is_production_backed = fixture_source
        .contains("ComprehensiveCommandSurfaces")
        && fixture_source.contains("\"comprehensive-command-surfaces\"")
        && fixture_source.contains("create_comprehensive_command_surfaces_fixture")
        && fixture_source.contains("command-surfaces-conflict")
        && fixture_source.contains("disabled-command-contexts")
        && fixture_source
            .contains("comprehensive_command_fixture_covers_git_plain_conflict_and_agent_states");
    let interactive_item_source =
        fs::read_to_string(source_root.join("ui/interactive_item.rs")).unwrap_or_default();
    let agent_new_allocates_independent_identity = mock_agent_provider_source
        .contains("Uuid::new_v4()")
        && mock_agent_provider_source
            .contains("assert_ne!(\n            new_launch.pending_session");
    let agent_new_dismisses_the_originating_menu = source_between(
        &app_routing_source,
        "WorkbenchMessage::AgentNewRequested",
        "WorkbenchMessage::AgentNewPrepared",
    )
    .is_some_and(|source| {
        source
            .find("self.dismiss_open_overlay()")
            .zip(source.find("self.request_agent_new(scope, provider)"))
            .is_some_and(|(dismiss, request)| dismiss < request)
    });
    let pending_agent_identity_reconciles_to_native_session = agent_sessions_controller_source
        .contains("fn reconcile_pending_agent_identities")
        && agent_sessions_controller_source.contains("match_pending_agent_identities")
        && agent_sessions_controller_source.contains("created_at_ms")
        && agent_sessions_controller_source.contains("canonical_or_original")
        && agent_sessions_controller_source.contains("live_agent_sessions")
        && workspace_source.contains("pub fn adopt_session_identity");
    let native_agent_metadata_supports_current_provider_shapes = codex_provider_source
        .contains("fn uuid_v7_timestamp_ms")
        && codex_provider_source.contains("fn unix_timestamp_ms")
        && antigravity_provider_source.contains("metadata.created().or_else")
        && claude_provider_source.contains("find_map(|record| string_field(record, \"cwd\"))")
        && workspace_source.contains("pub fn refresh_session_title")
        && agent_sessions_controller_source.contains("tab.refresh_session_title(&key, &title)");
    let agent_subscription_identity_uses_runtime_generation = source_between(
        &workspace_source,
        "pub struct AgentRuntimeScope",
        "pub enum PtyTabScope",
    )
    .is_some_and(|source| {
        source.contains("pub project_id: ProjectId")
            && source.contains("pub agent_tab_id: AgentTabId")
            && source.contains("pub generation: u64")
            && !source.contains("session")
            && !source.contains("AgentTabScope")
    }) && workbench_controller_source
        .contains("generation: tab.runtime_generation()")
        && workspace_source.contains("pub fn agent_scope_for_runtime")
        && app_routing_source.contains("project.agent_scope_for_runtime(runtime)");
    let agent_dashboard_resolves_open_runtime_first = app_panes_source
        .contains("AgentSessionTarget::Open(agent_scope)")
        && app_panes_source.contains("agent_tab_status(tab)")
        && app_panes_source.contains("\"Focus\"")
        && app_panes_source.contains("\"Resume\"");
    let paused_agent_dashboard_resumes_exact_open_tab = app_panes_source
        .contains("open_agent_session_action(details.status, details.native_id.is_some())")
        && app_panes_source.contains("AgentSessionStatus::Exited | AgentSessionStatus::Dormant")
        && app_panes_source.contains("PaneWorkspaceMessage::ResumeAgent(agent_scope.agent_tab_id)");
    let focused_tab_uses_exact_scope_and_semantic_cue = app_chrome_source
        .contains("self.focus.is_terminal_tab(TerminalTabScope")
        && app_chrome_source.contains("self.focus.is_document(editor_scope)")
        && app_chrome_source.contains("self.focus.is_agent_tab(AgentTabScope")
        && !app_routing_source.contains("self.focus.set(FocusTarget::Editor)")
        && !app_routing_source.contains("self.focus.capture(FocusTarget::Dialog)")
        && !app_routing_source.contains("self.focus.dismiss(FocusTarget::Dialog)")
        && tab_strip_source.contains("pub focused: bool")
        && interactive_item_source
            .contains("Some(palette::controls().button_selected_hover_background)")
        && interactive_item_source.contains("Metrics::SELECTION_INDICATOR");
    let focused_pane_body_uses_exact_scope_and_semantic_surface = palette_source
        .contains("pub fn pane_body(focused: bool)")
        && palette_source.contains("palette.background_focused")
        && code_surface_source.contains("focused: bool")
        && code_surface_source.contains("editor.background_focused")
        && code_surface_source.contains("editor.gutter_background_focused")
        && app_panes_source
            .matches("palette::pane_body(focused)")
            .count()
            >= 4
        && app_panes_source
            .matches("palette::terminal_theme_with_focus(focused)")
            .count()
            >= 2
        && app_panes_source.contains("self.focus.is_document(scope)")
        && app_panes_source.contains("self.focus.is_preview(")
        && !app_panes_source.contains("palette::pane_body(false)");
    let agent_sessions_focus_and_selection_are_independent = app_panes_source
        .contains("fn focused_agent_tab")
        && workspace_source.contains("pub enum AgentSessionTarget")
        && workspace_source.contains("pub selected_target: Option<AgentSessionTarget>")
        && app_panes_source.contains("let selected = selected_target == Some(&row.target)")
        && app_panes_source.contains("let focused_scope = self.focused_agent_tab(project)")
        && controls_source.contains("pub fn agent_session_row")
        && controls_source.contains("if focused { \"●\" } else { \"○\" }")
        && app_panes_source.contains("agent_session_details_projection")
        && app_panes_source.contains("agent_sessions_utility_view")
        && app_panes_source.contains("AgentSessionsMessage::ToggleProvider")
        && !app_panes_source.contains("probe_repository_context(")
        && !app_runtime_source.contains("select_agent_session_for_focus");
    let agent_sessions_use_shared_item_and_popover_primitives = app_panes_source
        .contains("controls::agent_session_row(")
        && controls_source.contains("InteractiveItemStyle::AGENT_SESSION_ROW")
        && controls_source.contains("InteractiveListItem::view(")
        && app_panes_source.contains("controls::overlay_menu_items_at_width(")
        && app_panes_source.contains("controls::menu_button(")
        && app_panes_source.contains("Icon::More")
        && app_panes_source.contains("AgentSessionsMessage::ToggleActionMenu")
        && app_panes_source.contains("AgentSessionsMessage::DismissActionMenu")
        && app_panes_source.contains("AgentSessionsMessage::CloseOpen")
        && app_panes_source.contains(".filter(|descriptor| descriptor.available())")
        && ui_primitives_source.contains(
            "pub const AGENT_SESSION_ROW: Self = Self {\n        selection_inset: InsetRole::Flush,\n        content_inset: InsetRole::Standard,\n        corners: CornerStyle::all(RadiusRole::Structural),\n        indicator: SelectionIndicatorRole::LeadingAccent,"
        )
        && !app_panes_source.contains("content_row: Element<'_, Message>");
    let selecting_open_agent_sessions_focuses_exact_tab = agent_sessions_controller_source
        .contains("selected_open_agent_scope(&target)")
        && agent_sessions_controller_source.contains("self.focus_agent_scope(agent_scope)")
        && agent_sessions_controller_source.contains("AgentSessionTarget::Catalog(_) => None");
    let agent_sessions_sort_by_creation_and_double_click_activates = app_panes_source
        .contains("fn sort_agent_navigator_rows")
        && app_panes_source
            .contains("right\n            .created_at_ms\n            .cmp(&left.created_at_ms)")
        && app_panes_source.contains("row.activation_message(scope)")
        && !app_panes_source.contains("right.focused.cmp(&left.focused)")
        && controls_source.contains("pub fn view_with_activation")
        && controls_source.contains(".on_double_click(activate)");
    let window_quit_confirms_dirty_editors_and_live_processes = app_routing_source
        .contains("self.has_dirty_files()")
        && app_routing_source.contains("self.running_agent_count() > 0")
        && app_routing_source.contains("self.running_shell_count() > 0")
        && app_runtime_source.contains("pub(in crate::app) fn running_shell_count")
        && app_runtime_source.contains(".filter(|tab| tab.has_active_process())")
        && workspace_source.contains("pub fn has_active_process(&self) -> bool")
        && workspace_source.contains("self.activity.running_command.is_some()")
        && app_runtime_source.contains("tab.mark_process_exited()")
        && app_overlays_source.contains("window_close_body(dirty, running_agents, running_shells)")
        && app_overlays_source.contains("Stop Processes and Quit");
    let final_command_access_surfaces_preserve_registry_ownership = app_commands_source
        .contains("pub(crate) struct NativeMenuProjection")
        && app_commands_source.contains("pub(crate) struct NativeMenuPlacement")
        && app_commands_source.contains("pub(crate) enum NativeCheckProjection")
        && app_runtime_source.contains("fn native_menu_projection(&self)")
        && app_runtime_source.contains("CommandRoute::Quit =>")
        && app_runtime_source.contains("self.update(Message::WindowCloseRequested(id))")
        && app_runtime_source.contains("CommandRoute::ToggleInspectorUtility")
        && app_runtime_source
            .contains("Inspector utility is unavailable below its auto-hide width")
        && app_runtime_source.contains("inspector_utility_is_available_at_size")
        && app_chrome_source.contains(
            "let utility_available = self.inspector_utility_is_available_at_size(live_size)",
        )
        && app_chrome_source
            .contains("!self.multi_terminal_workspace_candidate() && utility_available")
        && app_routing_source.contains("WorkbenchMessage::NativeMenuCommandRequested(id)")
        && app_routing_source.contains(".find(|descriptor| descriptor.id.0 == id)")
        && app_routing_source.contains("target: self.current_command_target()")
        && app_subscriptions_source.contains("macos_window::native_menu_command_subscription()")
        && app_messages_source.contains("NativeMenuCommandRequested(arg0: String)")
        && macos_window_source
            .contains("pub fn sync_native_menu(projection: &NativeMenuProjection)")
        && macos_window_source.contains("performUltraTerminalCommand:")
        && macos_window_source.contains("try_send(command_id)")
        && macos_window_source.contains("state.projection == *projection")
        && app_messages_source
            .contains("NativeContextMenuRequested(arg0: NativeContextMenuTarget)")
        && app_routing_source.contains("NativeContextMenuTarget::Editor(scope)")
        && app_routing_source.contains("NativeContextMenuTarget::PreviewLocation(id)")
        && app_routing_source.contains("NativeContextMenuTarget::FileTree { scope, path }")
        && app_routing_source.contains("\"files.open-selected\"")
        && app_routing_source.contains("\"files.open-in-preview\"")
        && app_routing_source.contains("group.menu == NativeMenu::Edit")
        && app_panes_source.contains(".on_right_press(Message::NativeContextMenuRequested(")
        && macos_window_source.contains("pub fn show_native_context_menu(")
        && macos_window_source.contains("menu.setAllowsContextMenuPlugIns(false)")
        && macos_window_source.contains("NSMenu::popUpContextMenu_withEvent_forView")
        && macos_window_source.contains("add_projected_sections(")
        && !macos_window_source.contains("CommandDescriptor")
        && !macos_window_source.contains("CommandRequest")
        && !macos_window_source.contains("Message::")
        && !macos_window_source.contains("PaneScope")
        && !macos_window_source.contains("TerminalTabId");
    let post_0_4a_release_stabilization_preserves_shared_rows_and_exact_targets = app_panes_source
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .contains("let mut pinned_controls = column![filter, toolbar]")
        && app_panes_source
            .contains("let mut file_rows = column![].spacing(0).width(Length::Fill)")
        && app_panes_source.contains("scrollable(file_rows)")
        && app_panes_source.contains("primitives::structural_separator(")
        && app_panes_source.contains("controls::expandable_tree_row(")
        && app_panes_source.contains("descriptor.display_name.to_owned()")
        && !app_panes_source.contains("descriptor.display_name.to_uppercase()")
        && controls_source.contains("pub fn expandable_tree_row")
        && app_runtime_source
            .contains("preserve_requested_project_target(&mut fresh, &request.target)")
        && app_routing_source.contains("NativeContextMenuTarget::FileTree { scope, path }")
        && app_routing_source.contains("inspector_at_mut(scope)")
        && app_commands_source.contains("\"files.open-selected\"")
        && app_commands_source.contains("R::OpenSelectedPath")
        && fixture_source.contains("release-stabilization-tree")
        && fixture_source.contains("native-file-tree-context-menu")
        && fixture_source.contains("exact-background-project-row-actions");
    let git_repository_onboarding_is_guarded_and_transient = git_source
        .contains("pub enum GitRepositoryDiscovery")
        && git_source.contains("Found { root: PathBuf }")
        && git_source.contains("NotRepository")
        && git_source.contains("Unavailable { error: String }")
        && git_source.contains("args([\"init\", \"--quiet\", \".\"])")
        && git_source.contains("discover_git_repository_with_environment(&target, environment)")
        && workspace_source.contains("pub git_discovery: GitRepositoryDiscovery")
        && workspace_source.contains("pub fn apply_git_repository_discovery(")
        && !workspace_source.contains("InspectorMode::Git if git_root.is_none()")
        && app_commands_source.contains("\"git.repository.initialize\"")
        && app_commands_source.contains("R::GitInitializeRepository")
        && app_runtime_source.contains("GitRepositoryInitializationScope {")
        && app_runtime_source
            .contains("inspected_path: project.inspector_browse_root().to_path_buf()")
        && app_routing_source.contains("WorkbenchMessage::GitRepositoryInitializationCompleted")
        && app_panes_source.contains("This folder is not a Git repository")
        && app_panes_source.contains("Repositories in parent folders are detected automatically.")
        && app_panes_source.contains("git_repository_onboarding_utility_view")
        && !app_panes_source.contains("Command::new(\"git\")")
        && !app_panes_source.contains("git init")
        && !persistence_source.contains("GitRepositoryInitializationScope")
        && !persistence_source.contains("initialization_error");
    let project_picker_is_bounded_transient_shell_state = shell_controller_source
        .contains("pub(crate) struct ProjectPickerState")
        && shell_controller_source.contains("pub(crate) struct ProjectPickerGeneration")
        && shell_controller_source.contains("std::fs::read_dir(root)")
        && shell_controller_source.contains("name.starts_with('.')")
        && shell_controller_source.contains("entry.path().is_dir()")
        && !shell_controller_source.contains("WalkDir")
        && !shell_controller_source.contains("read_dir(entry.path())")
        && !persistence_source.contains("ProjectPickerState")
        && !persistence_source.contains("project_picker_query")
        && app_chrome_source.contains("top-chrome-command-palette")
        && app_chrome_source.contains("Command Palette · {}")
        && controls_source.contains("static HANDLE: OnceLock<iced::widget::image::Handle>")
        && controls_source.contains("iced::widget::image(brand_mark_handle())")
        && fixture_source.contains("FinalCommandAccess")
        && fixture_source.contains("create_final_command_access_fixture")
        && fixture_source.contains("final-command-access-link")
        && fixture_source.contains("nested-project-must-not-appear")
        && final_command_access_capture_source
            .contains("--ui-workbench-scenario final-command-access")
        && final_command_access_capture_source.contains("ULTRA_ICED_NATIVE_MENU_REPORT_PATH")
        && macos_window_source.contains("disable_automatic_titlebar_drag(content_view)?");
    let agent_runtime_environment_is_application_owned = agent_process_source
        .contains("pub struct AgentRuntimeEnvironment")
        && agent_process_source.contains("resolve_login_shell_environment")
        && agent_process_source.contains("LOGIN_ENVIRONMENT_TIMEOUT")
        && agent_process_source.contains("ULTRA_AGENT_ENV_BEGIN")
        && agent_process_source.contains("run_command_bounded_in_environment")
        && app_root_source.contains("Message::AgentEnvironmentResolved")
        && app_routing_source.contains("environment.apply(snapshot)")
        && [
            &antigravity_provider_source,
            &claude_provider_source,
            &codex_provider_source,
            &gemini_provider_source,
            &opencode_provider_source,
        ]
        .into_iter()
        .all(|source| {
            source.contains("environment.resolve_executable(&self.executable_name)")
                && source.contains("environment.launch_environment()")
                && !source.contains("std::env::var_os(\"PATH\")")
        })
        && codex_provider_source.contains("environment.apply_to_command(&mut command)")
        && opencode_provider_source.contains("environment.apply_to_command(&mut command)")
        && gemini_provider_source.contains("run_command_bounded_in_environment")
        && !app_panes_source.contains("AgentRuntimeEnvironment")
        && !app_workbench_view_source.contains("AgentRuntimeEnvironment");
    let git_review_is_status_first_and_progressive = git_source
        .contains("pub struct GitStatusCatalog")
        && git_source.contains("pub records: Vec<GitReviewRecord>")
        && git_source.contains("pub fn record(&self, path: &Path)")
        && git_source.contains("pub patches: HashMap<GitPatchKey, GitPatchState>")
        && git_source.contains("pub fn load_snapshot(")
        && git_source.contains("pub fn load_file_diff(")
        && git_source.contains("fn load_numstat(")
        && git_source.contains("\"--numstat\".to_owned()")
        && git_source.contains("DEFAULT_EXPANDED_REVIEW_LIMIT");
    let git_catalog_is_progressive_and_shared = git_source
        .contains("pub const GIT_STATUS_BATCH_SIZE: usize = 100")
        && git_source.contains("pub const GIT_STATUS_STREAM_CHUNK_SIZE: usize = 200")
        && git_source.contains("pub struct GitStatusCatalog")
        && git_source.contains("pub enum GitCatalogPhase")
        && git_source.contains("pub fn progressive_catalog_stream(")
        && git_source.contains("let (sender, receiver) = mpsc::channel(1)")
        && !git_source.contains("mpsc::unbounded")
        && git_source.contains("pub struct GitCatalogCancellation")
        && git_source.contains("cancellation.cancel()")
        && git_source.contains("if cancellation.is_cancelled()")
        && git_source.contains("shadow_catalog: Option<GitStatusCatalog>")
        && git_source.contains("index_by_path: GitPathIndex")
        && git_source.contains("const GIT_PATH_INDEX_SHARDS: usize = 256")
        && git_source.contains("pub fn record(&self, path: &Path)")
        && git_source.contains("pub fn record_mut(&mut self, path: &Path)")
        && git_source.contains("catalog_batches_never_duplicate_records_into_the_snapshot")
        && git_source.contains("pub catalog_filter_record_count: usize")
        && git_source.contains("pub fn sync_catalog_filter(")
        && app_runtime_source
            .contains("progressive_catalog_stream(root, refresh_generation, cancellation)")
        && !app_runtime_source.contains("is_git_progressive_catalog_candidate")
        && app_messages_source.contains("GitCatalogEvent(")
        && app_messages_source.contains("ReviewRefreshGitFixture")
        && app_routing_source.contains("WorkbenchMessage::GitCatalogEvent")
        && app_workbench_view_source.contains("\"Refresh unchanged\"")
        && app_workbench_view_source.contains("\"Change one file (watcher)\"")
        && app_compatibility_source.contains("waiting for the repository watcher")
        && fixture_source.contains("GitProgressiveCatalog")
        && fixture_source.contains("\"git-progressive-catalog\"")
        && fixture_source.contains("\"00-semantic/binary-logo.bin\"")
        && fixture_source.contains("\"00-semantic/mode-only.sh\"")
        && fixture_source.contains("\"00-semantic/gitlink\"");
    let git_catalog_ingestion_is_budgeted = git_source
        .contains("pub const GIT_CATALOG_RECORD_BUDGET: usize = 1_000")
        && git_source.contains("pub const GIT_CATALOG_TIME_BUDGET_MS: u64 = 4")
        && git_source.contains("pub struct GitCatalogIngestionMetrics")
        && git_source.contains("records.len() <= GIT_CATALOG_RECORD_BUDGET")
        && git_source.contains("drain_pending_catalog_records_with_clock")
        && git_source
            .contains("catalog_ingestion_uses_injected_work_budget_and_schedules_continuation")
        && !git_source.contains("self.last_elapsed <= Duration::from_millis");
    let git_bulk_groups_and_stats_are_semantic = git_source.contains("pub enum GitLineStatsState")
        && git_source.contains("pub enum GitCatalogSectionEntry")
        && git_source.contains("pub struct GitPathGroupKey")
        && git_source.contains("GIT_COLLAPSED_DIRECTORY_THRESHOLD")
        && git_source.contains("flatten_catalog_directory(")
        && app_panes_source.contains("GitLineStatsState::Pending")
        && app_panes_source.contains("GitLineStatsState::Binary")
        && app_panes_source.contains("GitLineStatsState::MetadataOnly")
        && app_panes_source.contains("Message::GitCatalogPathGroupToggled");
    let terminal_scroll_is_normalized_once = persistence_source
        .contains("pub enum TerminalScrollDirection")
        && persistence_source
            .contains("terminal_scroll_direction: TerminalScrollDirection::Natural")
        && app_runtime_source
            .matches("normalize_terminal_scroll_delta(")
            .count()
            == 2
        && app_runtime_source.contains("self.config.terminal_scroll_direction")
        && app_runtime_source.contains("terminal_local_scroll_lines(delta_y)")
        && app_runtime_source.contains("terminal_wheel_buttons(delta_x, delta_y)")
        && app_helpers_source
            .contains("let vertical_scroll = terminal_local_scroll_lines(delta_y) as f32")
        && app_panes_source
            .matches("normalize_terminal_scroll_delta(")
            .count()
            == 0;
    let preview_native_ownership_and_safety_are_enforced = preview_bridge_source
        .contains("thread_local!")
        && preview_bridge_source.contains("build_as_child")
        && preview_bridge_source.contains("try_sync_preview_surfaces")
        && preview_bridge_source.contains("try_sync_preview_surface_geometry")
        && preview_bridge_source.contains("preview_owns_first_responder")
        && preview_bridge_source.contains("host: Retained<NSView>")
        && preview_bridge_source.contains("set_host_frame(&surface.host")
        && preview_bridge_source.contains("NSAutoresizingMaskOptions::ViewWidthSizable")
        && preview_bridge_source.contains("NSAutoresizingMaskOptions::ViewHeightSizable")
        && preview_bridge_source.contains("host.setFrame(ns_rect(frame))")
        && preview_bridge_source.contains("view.setWantsLayer(true)")
        && preview_bridge_source.contains("apply_view_backing_background(&surface.host")
        && preview_bridge_source.contains("apply_view_backing_background(&webview_view")
        && preview_bridge_source.contains("PAGE_CANVAS_COLOR_SCRIPT")
        && preview_bridge_source.contains("apply_under_page_background")
        && !preview_bridge_source.contains("document.documentElement.style")
        && preview_bridge_source.contains("setBackgroundColor: cg_color")
        && preview_bridge_source.contains("preview_resize_exposure")
        && preview_bridge_source.contains("resize_right_cover: Retained<CALayer>")
        && preview_bridge_source.contains("resize_bottom_cover: Retained<CALayer>")
        && preview_bridge_source.contains("cover.setZPosition(10_000.0)")
        && preview_bridge_source.contains("CATransaction::setDisableActions(true)")
        && preview_bridge_source.contains("host_layer.addSublayer(cover)")
        && !preview_bridge_source.contains("resize_right_fill: Retained<NSView>")
        && !preview_bridge_source.contains("resize_bottom_fill: Retained<NSView>")
        && preview_bridge_source.contains("clear_resize_exposure(surface, bounds.logical_size())")
        && !preview_bridge_source.contains(".with_background_color(")
        && preview_bridge_source.contains("NSViewLayerContentsRedrawPolicy::DuringViewResize")
        && preview_bridge_source.contains("host.layoutSubtreeIfNeeded()")
        && preview_bridge_source.contains("view.layoutSubtreeIfNeeded()")
        && preview_bridge_source.contains("PreviewNativeEvent::SnapshotReady")
        && preview_bridge_source.contains("snapshot_in_flight: Option<PreviewSnapshotEpoch>")
        && preview_bridge_source.contains("snapshot_request_epoch")
        && preview_bridge_source.contains("snapshot_published_epoch")
        && preview_bridge_source.contains("require_fresh_snapshot")
        && preview_bridge_source.contains("snapshot_requested_bounds")
        && preview_bridge_source.contains("published_snapshot")
        && preview_bridge_source.contains("geometry_dirty")
        && preview_bridge_source.contains("snapshot_settle_channel")
        && preview_bridge_source.contains("schedule_settled_surface_snapshots")
        && preview_bridge_source.contains("PreviewNativeCommand::CommitExactOcclusion")
        && preview_bridge_source.contains("host_is_visible")
        && preview_bridge_source.contains("hide_native_surface")
        && preview_bridge_source.contains("with_visible(true)")
        && preview_bridge_source.contains("schedule_surface_snapshot")
        && preview_bridge_source
            .contains("with_permission_handler(|_| PermissionResponse::Default)")
        && preview_bridge_source.contains("loadFileURL_allowingReadAccessToURL")
        && preview_source.contains("pub struct PreviewSurfaceProjection")
        && preview_source.contains("pub enum PreviewSurfacePresentation")
        && preview_source.contains("pub struct PreviewSurfaceOcclusion")
        && preview_source.contains("pub fn preview_snapshot_matches")
        && preview_source.contains("pub struct PreviewSnapshotEpoch")
        && preview_source.contains("pub fn preview_occlusion_commit_matches")
        && preview_source.contains("pub fn resolve_preview_surface_bounds")
        && preview_source.contains("pub fn appkit_frame")
        && preview_source.contains("pub fn inset_content_box")
        && preview_source.contains("pub const fn uses_native_surface")
        && preview_source.contains("native_navigation_allowed")
        && preview_source.contains("OutsideReadRoot")
        && persistence_source.contains("pub const WORKSPACE_SCHEMA_VERSION: u32 = 7")
        && fixture_source.contains("release-0-4a-preview-tabs-and-web-surfaces")
        && !workspace_source.contains("WKWebView")
        && !workspace_source.contains("wry::")
        && !persistence_source.contains("WKWebView")
        && !persistence_source.contains("wry::")
        && !app_commands_source.contains("WKWebView")
        && !app_commands_source.contains("wry::")
        && app_runtime_source.contains("preview_surface_projections_at_size")
        && app_runtime_source.contains("locally_occluded")
        && app_runtime_source.contains("global_iced_overlay_open")
        && app_runtime_source.contains(".is_some_and(|drag| drag.dragging)")
        && !app_runtime_source.contains("|| self.workbench.pane_tab_drag.is_some()")
        && app_runtime_source.contains("PreviewSurfacePresentation::Inactive")
        && app_runtime_source.contains("PreviewSurfacePresentation::Live")
        && app_runtime_source.contains("PreviewSurfacePresentation::Occluded")
        && app_runtime_source.contains("Event::SnapshotFramePresented")
        && app_runtime_source.contains("Duration::from_millis(16)")
        && app_runtime_source.contains("owned_bounds")
        && app_runtime_source.contains("resolve_preview_surface_bounds")
        && app_runtime_source.contains("Metrics::HAIRLINE as f64")
        && !app_runtime_source.contains("let iced_owns_foreground = !self.window.focused")
        && app_runtime_source.contains("preview_snapshots")
        && workspace_source.contains("pub fn select_editor_view")
        && app_runtime_source.contains("inspector.select_editor_view(scope.view_id)")
        && app_panes_source.contains("PreviewLocation::Blank")
        && app_panes_source.contains("icon_button_above(")
        && app_panes_source.contains("disabled_icon_button_above::<Message>(")
        && app_panes_source.contains("Open in Default App")
        && preview_bridge_source.contains("NSWorkspace::sharedWorkspace()")
        && preview_bridge_source
            .contains("openURLs_withApplicationAtURL_configuration_completionHandler")
        && preview_bridge_source.contains("configuration.setActivates(true)")
        && preview_bridge_source.contains("configuration.setPromptsUserIfNeeded(true)")
        && preview_bridge_source.contains("ExternalOpenCompleted")
        && app_runtime_source.contains("Semantic workbench focus is authoritative")
        && app_runtime_source
            .contains("FocusTarget::PreviewLocation => CommandFocusKind::PreviewLocation")
        && app_runtime_source.contains("transfer_preview_location_focus")
        && app_runtime_source.contains("reveal_inspector_preview_tab")
        && app_runtime_source.contains("reveal_pane_workspace_tab(scope)")
        && app_panes_source.contains(".on_focus(Message::PreviewAddressFocused")
        && app_panes_source.contains(".on_blur(Message::PreviewAddressBlurred")
        && app_panes_source.contains(".on_cursor_change(move |cursor|")
        && focus_source.contains("PreviewLocation")
        && focus_source.contains("preview_view_id: Option<PreviewViewId>")
        && vendored_text_input_source.contains("pub fn on_focus")
        && vendored_text_input_source.contains("pub fn on_cursor_change")
        && !app_panes_source.contains("ContentFit::Fill")
        && !app_panes_source.contains("preview_snapshot_can_stage")
        && !preview_source.contains("Occluded if has_exact_snapshot")
        && !preview_bridge_source.contains("webview.set_bounds")
        && !preview_bridge_source
            .contains("PreviewSurfacePresentation::Occluded => hide_native_surface")
        && !preview_live_geometry_source.contains("hide_native_surface")
        && !preview_live_geometry_source.contains("schedule_surface_snapshot")
        && app_panes_source.contains("StructuralSeparatorAxis::Horizontal")
        && app_workbench_view_source.contains("live_frame_size.set(live_size)")
        && !app_panes_source.contains("WKWebView")
        && !app_panes_source.contains("wry::");
    let git_review_surfaces_are_virtualized = virtual_list_source
        .contains("pub struct VirtualListPlan")
        && virtual_list_source.contains("let overscan = viewport_height")
        && virtual_list_source.contains("pub fn resolve_uniform(")
        && virtual_list_source.contains("pub fn resolve_uniform_with_overrides(")
        && app_panes_source.contains("VirtualListPlan::resolve_uniform_with_overrides(")
        && app_panes_source.contains("VirtualListPlan::resolve_uniform(")
        && app_panes_source.contains("virtual_plan.leading_space")
        && app_panes_source.contains("virtual_plan.trailing_space")
        && !app_panes_source.contains("let filtered_reviews =")
        && !app_panes_source.contains("let row_heights =")
        && code_surface_source.contains("pub fn view_embedded_windowed")
        && code_surface_source.contains("DIFF_WINDOW_THRESHOLD")
        && code_surface_source.contains("DiffDocumentRow")
        && app_messages_source.contains("GitDiffViewportChanged(");
    let git_enrichment_is_demand_driven_and_bounded = git_source
        .contains("pub const MAX_GIT_STAT_JOBS: usize = 4")
        && git_source.contains("pub const MAX_GIT_PATCH_JOBS: usize = 2")
        && git_source.contains("pub fn queue_stats(")
        && git_source.contains("pub fn take_stat_jobs(")
        && git_source.contains("pub fn queue_patches(")
        && git_source.contains("pub fn take_patch_jobs(")
        && app_runtime_source.contains("pub(in crate::app) fn schedule_git_enrichment(")
        && app_panes_source.contains("GitFeedViewportChanged(")
        && app_panes_source.contains("GitUtilityViewportChanged(");
    let git_utility_uses_sticky_commands_and_compact_virtual_rows = app_panes_source
        .contains("let mut command_deck = column![")
        && app_panes_source.contains("let navigator = scrollable(")
        && app_panes_source.contains("primitives::structural_separator(")
        && app_panes_source.contains("controls::git_utility_file_row(")
        && app_panes_source.contains("Metrics::GIT_UTILITY_ROW")
        && app_panes_source.contains("controls::collapsible_section_header(")
        && app_panes_source.contains("Message::GitCatalogGroupToggled(catalog_group)")
        && controls_source.contains("pub fn collapsible_section_header")
        && controls_source.contains(".style(palette::section_header_button)")
        && controls_source.contains("pub struct GitUtilityFileActions")
        && controls_source.contains("responsive(move |size|")
        && controls_source.contains(".clip(true)")
        && controls_source.contains("let action_count = 3.0")
        && controls_source.contains("Icon::Stage")
        && controls_source.contains("Icon::Unstage")
        && controls_source.contains("Icon::Discard")
        && controls_source.contains("Icon::Code");
    let git_commit_draft_is_shared_between_compact_and_modal_surfaces = git_source
        .contains("pub struct GitCommitDraft")
        && git_source.contains("format!(\"{subject}\\n\\n{body}\")")
        && app_panes_source.contains("self.command_message(\"git.commit\")")
        && app_commands_source.contains("R::GitCommit")
        && app_overlays_source.contains("git_commit_overlay_view")
        && app_overlays_source.contains("git.commit_draft.subject")
        && app_overlays_source.contains("controls::multiline_field(")
        && app_routing_source.contains("WorkbenchMessage::GitCommitBodyEdited")
        && shell_controller_source.contains("git_commit_body_editor")
        && app_routing_source.contains("WorkbenchMessage::GitCommitModalCancelled");
    let git_branch_selector_uses_anchored_searchable_menu = app_panes_source
        .contains("let branch_menu: Element<'_, Message>")
        && app_panes_source.contains("AnchoredPopover::new(")
        && app_panes_source.contains("\"Search branches…\"")
        && app_panes_source.contains("\"New Branch…\"")
        && app_panes_source.contains("\"New Worktree…\"")
        && app_panes_source.contains("VirtualListPlan::resolve_uniform(")
        && app_panes_source.contains("GitBranchCatalogSection::Local")
        && app_panes_source.contains("GitBranchCatalogSection::Remote")
        && app_panes_source.contains("Message::GitWorktreeOpenRequested")
        && app_runtime_source.contains("pub(in crate::app) fn schedule_git_branch_filter(")
        && git_source.contains("pub fn filter_branch_catalog(")
        && git_source.contains("crate::agents::fuzzy_subsequence_score(&name, query)")
        && app_overlays_source.contains("git_branch_create_overlay_view")
        && !app_panes_source.contains("text(\"Switch branch\")");
    let git_repository_dialogs_use_bounded_selectors_and_fixed_status = app_overlays_source
        .contains("fn git_repository_branch_selector")
        && app_overlays_source.contains("fn git_repository_worktree_selector")
        && app_overlays_source.contains("\"remote only; create a local tracking branch first\"")
        && app_overlays_source.contains("GitBranchSelectorRole::Source")
        && app_overlays_source.contains("GitBranchSelectorRole::Target")
        && app_overlays_source
            .contains("checked_out_elsewhere && !merge_target && !source_selector")
        && app_overlays_source.contains("Icon::Swap")
        && controls_source.contains("Icon::Check")
        && controls_source.contains(".wrapping(Wrapping::None)")
        && app_panes_source.contains("\"Rename unavailable on detached HEAD\"")
        && app_panes_source.contains("fn git_repository_status_view")
        && app_panes_source.contains("self.inspector_utility_status(scope)")
        && app_panes_source.contains("self.inspector_utility_content_for_placement(scope, false)")
        && app_panes_source.contains("self.git_utility_view(scope, include_status)")
        && app_panes_source.contains("fn git_conflict_card")
        && app_panes_source.contains("compare_conflict_text(")
        && app_panes_source.contains("palette::diff_removed")
        && app_panes_source.contains("palette::diff_added")
        && app_panes_source.contains("\"Keep Target\"")
        && app_panes_source.contains("\"Keep Incoming\"")
        && app_panes_source.contains("\"Mark Resolved\"")
        && app_routing_source.contains("GitOperationOutcome::MergeConflicted")
        && !app_overlays_source.contains("\"Branch to merge\"")
        && !app_overlays_source.contains("\"Merged branch name\"");
    let git_uses_typed_backend_and_explicit_merge_direction = git_source
        .contains("pub trait GitBackend: Send + Sync")
        && git_source.contains("pub struct SystemGitBackend")
        && git_source.contains("pub struct GitBackendError")
        && git_source.contains("pub enum GitOperationOutcome")
        && git_source.contains("pub struct GitMergeRequest")
        && git_source.contains("pub struct GitRevisionRef")
        && git_source.contains("pub source: GitRevisionRef")
        && git_source.contains("pub target: GitBranchRef")
        && app_overlays_source.contains("GitRepositoryDetachedWorktreeChosen")
        && app_overlays_source.contains("\"Detached worktrees · {}\"")
        && git_source.contains("GitOperationOutcome::MergeConflicted")
        && app_routing_source.contains("error.user_message()")
        && app_routing_source.contains("let status_summary = error.summary.clone()")
        && app_routing_source.contains("repository.error = (!cancelled).then_some(status_summary)")
        && !app_overlays_source.contains("Command::new(\"git\")")
        && !app_panes_source.contains("Command::new(\"git\")");
    let git_remote_sync_is_exact_bounded_and_cancellable = git_source
        .contains("pub struct GitTrackingProjection")
        && git_source.contains("pub struct GitFetchRequest")
        && git_source.contains("pub struct GitPushRequest")
        && git_source.contains("pub struct GitPullRequest")
        && git_source.contains("pub struct GitTrackingBranchRequest")
        && git_source.contains("GitRemoteMutation::PullFastForwardOnly")
        && git_source.contains("fn run_git_cancellable(")
        && git_source.contains("fn spawn_bounded_pipe_reader(")
        && git_source.contains("const GIT_DIAGNOSTIC_TAIL_BYTES: usize = 1024 * 1024")
        && git_source.contains("shutdown::Owner::spawn(&mut command)")
        && include_str!("../../../ultra-terminal-core/src/shutdown.rs")
            .contains("command.process_group(0)")
        && git_source.contains("terminate_git_process_tree(&mut child)")
        && git_source.contains(".env(\"GIT_TERMINAL_PROMPT\", \"0\")")
        && git_source.contains("\"--no-prune\".to_owned()")
        && git_source.contains("\"pull\".to_owned(),")
        && git_source.contains("\"--ff-only\".to_owned(),")
        && git_source.contains("{}:refs/heads/{}")
        && git_source.contains("fn redact_git_diagnostic(")
        && git_source.contains("fn redact_remote_url(")
        && app_panes_source.contains(
            "let remote_plan = crate::ui::virtual_list::VirtualListPlan::resolve_uniform(",
        )
        && app_panes_source.contains("state.remote_filter_query.trim()")
        && app_routing_source.contains("GitRemoteBranchTrackingRequested")
        && app_routing_source
            .contains("repository.prepare_mutation_refresh(&mutation, feed_scroll_y)")
        && git_source.contains("matches!(self.relationship, GitTrackingRelationship::Behind")
        && git_source.contains("matches!(self.relationship, GitTrackingRelationship::Ahead")
        && git_source.contains("if self.snapshot.is_none() {")
        && git_source.contains("fn parse_remote_branch_catalog(")
        && git_source.contains("std::cmp::Reverse(remote.len())")
        && git_source.contains("let exact_remote_ref = format!(")
        && app_panes_source.contains("Choose a replacement upstream and push")
        && app_panes_source.contains("active as {}")
        && !app_panes_source.contains("remotes.first()")
        && !app_routing_source.contains("remotes.first()")
        && !app_panes_source.contains("\"origin\"")
        && !app_routing_source.contains("\"origin\"")
        && !git_source.contains("\"--force-with-lease\"")
        && !git_source.contains("\"--mirror\"");
    let iced_image_support_is_png_only = iced_manifest_source.contains("\"image-without-codecs\"")
        && iced_manifest_source.contains(
            "image = { version = \"0.25\", default-features = false, features = [\"png\"] }",
        )
        && !iced_manifest_source.contains("\"image\", \"tokio\"");
    let gate_c_editor_gestures_are_native_and_owned = editor_canvas_source
        .contains("iced::advanced::mouse::Click::new(")
        && editor_canvas_source.contains("click.kind()")
        && editor_canvas_source.contains("fn horizontal_arrow_message(")
        && editor_canvas_source.contains("fn clamped_editor_drag_position(")
        && editor_canvas_source.contains("fn should_capture_editor_release(")
        && editor_selection_source.contains("fn select_contiguous_class_at(")
        && editor_selection_source.contains("unicode_ident::is_xid_continue(character)")
        && editor_selection_source.contains("fn select_logical_line_at(")
        && editor_update_source.contains("fn cancel_mouse_drag(")
        && editor_update_source.contains("self.cancel_mouse_drag();");
    let gate_c_terminal_selection_is_per_cell = terminal_canvas_source
        .contains("terminal_selection_color(&self.theme, cell)")
        && terminal_canvas_source.contains("fn resolved_cell_colors(")
        && terminal_canvas_source.contains("theme.selection")
        && terminal_canvas_source.contains("MIN_SELECTED_GLYPH_CONTRAST")
        && terminal_canvas_source.contains("MIN_SELECTION_BACKGROUND_DISTANCE")
        && !terminal_canvas_source.contains("palette::resolved().selection");
    let schema_two_theme_roles_are_resolved_and_backward_compatible = theme_source
        .contains("pub const THEME_SCHEMA_VERSION: u32 = 2;")
        && theme_source.contains("pub const DEFAULT_THEME_NAME")
        && theme_source.contains("pub struct WorkbenchThemeSpec")
        && theme_source.contains("pub struct EditorThemeSpec")
        && theme_source.contains("pub struct ChromeThemeSpec")
        && theme_source.contains("pub struct ControlThemeSpec")
        && theme_source.contains("pub struct StateThemeSpec")
        && theme_source.contains("pub struct DiagnosticThemeSpec")
        && theme_source.contains("pub struct VcsThemeSpec")
        && theme_source.contains("pub struct AgentThemeSpec")
        && theme_source.contains("pub fn normalized(&self) -> Self")
        && persistence_source.contains("atomic_json_write(&path, &theme.normalized())")
        && persistence_source.contains("atomic_json_write(path, &theme.normalized())");
    let builtins = ultra_terminal_theme::builtin_themes();
    let official = cfg!(feature = "ultra-themes");
    let expected_count = if official { 13 } else { 10 };
    let ultra_themes_are_built_from_pinned_tokens_without_identity_branches = builtins.len()
        == expected_count
        && builtins[0].name == ultra_terminal_theme::DEFAULT_THEME_NAME
        && builtins
            .iter()
            .filter(|t| ultra_terminal_theme::is_ultra_theme(&t.name))
            .count()
            == expected_count - 10
        && controls_source.contains("Icon::Terminal.text().size(Metrics::BRAND_MARK)")
        && persistence_source.contains("is_ultra_theme(&theme.name)")
        && ultra_theme_source.contains("vendor/ultra-design-tokens/themes/dusk.json")
        && ultra_theme_source.contains("vendor/ultra-design-tokens/themes/vivid.json")
        && ultra_theme_source.contains("vendor/ultra-design-tokens/themes/broadcast.json")
        && ultra_theme_source.contains("pub const ROLE_MAP: &[(&str, Recipe)]")
        && ultra_theme_source.contains("pub const ULTRA_DESIGN_TOKENS_VERSION")
        && theme_source.contains("UltraPalette::ALL.map(UltraPalette::theme)")
        && !theme_source.contains("fn ultra_dusk_theme()")
        && palette_source.contains("resolved().chrome_palette()")
        && palette_source.contains("resolved().control_palette()")
        && palette_source.contains("resolved().state_palette()")
        && palette_source.contains("resolved().diagnostic_palette()")
        && palette_source.contains("resolved().vcs_palette()")
        && palette_source.contains("resolved().agent_palette()")
        && ["Ultra Dusk", "Ultra Vivid", "Ultra Broadcast"]
            .iter()
            .all(|name| {
                !palette_source.contains(name)
                    && !app_workbench_view_source.contains(name)
                    && !app_panes_source.contains(name)
                    && !app_overlays_source.contains(name)
            });
    let editor_selection_preserves_authored_theme_value = theme_source
        .contains("selection: core.selection")
        && !theme_source.contains("selection: core.selection.with_alpha")
        && !theme_source.contains("selection.with_alpha(96)");
    let product_theme_styling_ignores_iced_renderer_identity = palette_source
        .contains("pub fn iced_theme() -> Theme")
        && palette_source.contains("Theme::custom_with_fn(")
        && app_helpers_source.contains("crate::palette::iced_theme()")
        && !app_helpers_source.contains("Theme::Dark")
        && !app_workbench_view_source.contains("Theme::Dark")
        && !app_panes_source.contains("Theme::Dark")
        && !app_overlays_source.contains("Theme::Dark");
    let theme_color_provenance_is_tested = color_provenance_source
        .contains("fn every_colour_site_comes_from_the_theme_or_is_reviewed()")
        && color_provenance_source.contains("Kind::Gradient")
        && palette_source.contains("fn style_provenance_every_painted_color_is_a_theme_color()")
        && ultra_theme_tests_source
            .contains("fn every_ultra_color_is_its_recipe_over_the_tokens()")
        && ultra_theme_tests_source
            .contains("fn area_rule_keeps_full_accents_off_large_surfaces()")
        && ultra_theme_tests_source
            .contains("fn ultra_themes_meet_their_published_contrast_targets()");
    let gate_c_warning_baseline_is_exact_and_classified = warning_check_source
        .contains("category or \"UNCLASSIFIED\"")
        && warning_check_source.contains("if current != expected:")
        && warning_check_source.contains("added_or_changed")
        && warning_check_source.contains("removed_or_changed")
        && warning_baseline_source.contains("\"schema\": 1")
        && warning_baseline_source.contains("\"warnings\": [")
        && !warning_baseline_source.contains("\"category\": \"UNCLASSIFIED\"");
    // The file tree lists folders lazily; the search catalog is loaded only
    // when Quick Open or the filter needs it, from Git's own index for
    // repositories and from a capped walk otherwise. Nothing walks a whole
    // tree in the background.
    let project_files_are_lazy_and_search_is_on_demand = files_source
        .contains("pub fn initial(root: &Path, generation: u64)")
        && files_source.contains("pub fn read_directory(")
        && files_source.contains("pub fn load_search_catalog(")
        && files_source.contains("\"ls-files\"")
        && files_source.contains("pub const WALK_CATALOG_ENTRY_BUDGET")
        && files_source.contains("pub const GIT_CATALOG_FILE_BUDGET")
        && files_source.contains("const CATALOG_RELOAD_INTERVAL")
        && files_source.contains("pub fn detect_project_language(")
        && !files_source.contains("PathIndexWorker")
        && !files_source.contains("fn stream_path_index")
        && workspace_source.contains("FileIndex::initial(&root, generation.0)")
        && workspace_source.contains("pub fn request_search_catalog(")
        && !workspace_source.contains("PathIndexWorker")
        && app_panes_source.contains("VirtualListPlan::resolve_uniform(")
        && app_panes_source.contains("Message::FileTreeViewportChanged(");
    let project_search_loads_off_thread = files_source.contains("pub fn quick_open_matches(")
        && files_source.contains("pub fn filtered_path_matches(")
        && app_runtime_source.contains("fn ensure_search_catalog(")
        && app_runtime_source.contains("crate::files::load_search_catalog(&request.root)")
        && app_runtime_source.contains("async move { crate::files::quick_open_matches")
        && app_runtime_source.contains("async move { crate::files::filtered_path_matches")
        && app_helpers_source.contains("tokio::task::spawn_blocking(work)")
        && !app_runtime_source.contains("async move { crate::git::")
        && app_overlays_source.contains("quick_open_results.iter().enumerate()")
        && !app_overlays_source.contains("quick_open_results(file_index");
    // Watching is folder-level FSEvents with OS-side coalescing, filtered on
    // the watcher thread, and scoped to the active project. A change marks
    // the catalog stale and reloads only loaded folders; Git is probed for a
    // non-repository only when its root folder changes.
    let project_events_are_folder_level_and_bounded = files_source
        .contains("pub struct ProjectFileWatcher")
        && files_source.contains("pub struct FileChangeBatch")
        && files_source.contains("FolderWatcher::start(")
        && files_source.contains("filter.relevant(folder, true)")
        && files_source.contains("pub fn requires_full_refresh(")
        && files_source.contains("pub fn invalidate_loaded_directories(")
        && folder_watcher_source.contains("fs::kFSEventStreamCreateFlagNoDefer")
        && !folder_watcher_source.contains("fs::kFSEventStreamCreateFlagFileEvents")
        && folder_watcher_source.contains("kFSEventStreamEventFlagMustScanSubDirs")
        && workspace_source.contains("pub fn suspend_watchers(")
        && workspace_source.contains("pub fn resume_watchers(")
        && app_runtime_source.contains("fn sync_project_watchers(")
        && app_routing_source.contains("self.sync_project_watchers()")
        && app_routing_source.contains("project.file_index_mut().mark_catalog_stale();")
        && app_routing_source.contains("invalidate_loaded_directories()")
        && app_routing_source.contains("if git_relevant {")
        && !app_routing_source.contains("restart_path_index")
        && app_routing_source.contains("tasks.push(self.refresh_git_if_idle(project_id));");
    let scalable_project_git_metadata_is_visible_but_root_protected = files_source
        .contains("Self::GitMetadataRootOperation")
        && files_source.contains("if path == root.join(\".git\")")
        && files_source.contains("The top-level .git entry cannot be renamed or deleted")
        && !source_between(
            &files_source,
            "pub fn read_directory",
            "fn search_excluded_name",
        )
        .unwrap_or_default()
        .contains(".git");
    let scalable_project_fixture_is_production_backed = fixture_source
        .contains("ScalableProjectFiles")
        && fixture_source.contains("\"scalable-project-files\"")
        && fixture_source.contains("const CORPUS_FILES: usize = 20_050")
        && fixture_source.contains("needle-after-old-limit.rs")
        && fixture_source.contains("ignored-output/cache/generated.json")
        && fixture_source.contains("docs/Unicode-資料/café.md")
        && fixture_source.contains("\"worktree\"")
        && fixture_source.contains("\"add\"")
        && scalable_project_files_capture_source.contains("scalable-project-files")
        && scalable_project_files_capture_source.contains("--ui-workbench-scenario");
    let scalable_project_scrollbars_keep_a_usable_thumb = workspace_manifest_source
        .contains("iced_widget = { path = \"crates/ultra-terminal-iced/vendor/iced_widget\" }")
        && vendored_scrollable_source.contains("const MIN_SCROLLER_LENGTH: f32 = 24.0")
        && vendored_scrollable_source.contains("fn scroller_length(")
        && vendored_scrollable_source.contains("fn scroller_offset(")
        && vendored_scrollable_source.contains("very_large_content_keeps_a_usable_scroller")
        && vendored_scrollable_source
            .contains("minimum_scroller_stays_inside_the_track_at_every_position");
    let git_excludes_hosted_pull_request_ownership = !app_panes_source
        .contains("Pull requests are enabled")
        && !app_panes_source.contains("Some(\"PR\".to_owned())")
        && !app_panes_source.contains("Open on GitHub")
        && !icons_source.contains("PullRequest")
        && !files.iter().any(|path| {
            path.file_name()
                .is_some_and(|name| name == "hosted_repository.rs")
        })
        && !app_messages_source.contains("HostedPullRequest")
        && !app_routing_source.contains("HostedPullRequest")
        && !app_messages_source.contains("OpenPullRequestOnGitHub")
        && !fixture_source.contains("git-hosted-pull-requests")
        && !git_source.contains("HostedRepositoryProvider")
        && !git_source.contains("ULTRA_TERMINAL_GH_EXECUTABLE");
    let git_merge_cleanup_and_continuation_are_explicit = git_source
        .contains("pub enum GitMergeCleanup")
        && git_source.contains("pub cleanup: GitMergeCleanup")
        && git_source.contains("GitBranchMutation::ContinueMerge")
        && git_source.contains("fn validate_merge_cleanup(")
        && git_source.contains("fn execute_merge_cleanup(")
        && git_source.contains("pub fn mark_merge_path_resolved(")
        && app_overlays_source.contains("repository_merge_cleanup_source")
        && app_overlays_source.contains("Remove the clean detached source worktree after merging")
        && app_overlays_source.contains("Delete the source branch after merging")
        && app_panes_source.contains("\"Continue Merge\"")
        && app_routing_source.contains("mark_merge_path_resolved(path)")
        && app_routing_source.contains("select_and_expand_conflict(path.clone())")
        && app_routing_source.contains("apply_result.visible_changed || reveal_first_conflict")
        && app_routing_source.contains("git.select_and_expand_conflict(path);")
        && app_routing_source.contains("Close the detached worktree project and its live tabs");
    let git_repository_mutations_are_scoped_and_safe = git_source
        .contains("pub enum GitRepositoryMutation")
        && git_source.contains("pub enum GitBranchMutation")
        && git_source.contains("pub enum GitWorktreeMutation")
        && git_source.contains("pub enum GitRemoteMutation")
        && git_source.contains("GitMutation::Repository")
        && git_source.contains("validate_removable_worktree(")
        && git_source.contains("[\"branch\", \"-d\", name]")
        && git_source.contains("\"--ff-only\"")
        && !git_source.contains("[\"branch\", \"-D\"")
        && !git_source.contains("\"--force-with-lease\"")
        && !git_source.contains("[\"clean\"");
    let git_status_normalizes_untracked_directories_to_leaf_files = git_source
        .contains("&[\"status\", \"--porcelain=v2\", \"-z\", \"--untracked-files=no\"]")
        && git_source.contains("&[\"ls-files\", \"--others\", \"--exclude-standard\", \"-z\"]")
        && !git_source.contains("MAX_GIT_STATUS_ENTRIES")
        && git_source.contains("pub status_truncated: bool")
        && git_source.contains("fn run_git_nul_bounded(")
        && git_source.contains("raw.split_terminator('\\0')")
        && git_source.contains("record.strip_prefix(\"? \")")
        && git_source.contains("!path.ends_with('/')")
        && fixture_source.contains(".agents/hooks/on-save.sh")
        && fixture_source.contains(".claude/settings.json")
        && fixture_source.contains("notes with spaces/日本語/review.md");
    let git_refresh_is_event_driven_and_fingerprint_gated = git_source
        .contains("pub struct GitMetadataWatcher")
        && git_source.contains("refresh_requested_while_in_flight: bool")
        && git_source.contains("pub fn begin_catalog_refresh_if_idle(")
        && git_source.contains("pub fn take_followup_refresh(")
        && git_source.contains("pub fn load_git_repository_fingerprint(")
        && app_runtime_source.contains("pub(in crate::app) fn refresh_git_if_idle(")
        && app_runtime_source.contains("pub(in crate::app) fn probe_git_safety_fingerprint(")
        && app_routing_source.contains("WorkbenchMessage::GitMetadataChanged(")
        && app_routing_source.contains("WorkbenchMessage::GitSafetyFingerprintLoaded(")
        && app_routing_source.contains(".take_followup_refresh()")
        && app_subscriptions_source.contains("git_safety_probe")
        && workbench_controller_source.contains("Duration::from_secs(30)")
        && !workbench_controller_source.contains("Message::GitRefreshTick")
        && !app_routing_source.contains("WorkbenchMessage::GitRefreshTick");
    let git_feed_uses_one_path_section_and_shared_diff = app_panes_source
        .contains("for logical_index in virtual_plan.range.clone()")
        && app_panes_source.contains("state.catalog_record_index(logical_index)")
        && app_panes_source.contains("catalog.records.get(record_index)")
        && app_panes_source.contains("for source in [DiffSource::Staged, DiffSource::Unstaged]")
        && (app_panes_source.contains(".view_embedded_windowed(")
            || app_panes_source.contains(".view_embedded_windowed_with_actions("))
        && app_panes_source.contains(".id(\"git-working-tree-feed\")")
        && app_panes_source
            .contains("let side_by_side = feed_content_width >= Metrics::DIFF_SIDE_BY_SIDE_MIN;")
        && !app_panes_source.contains("Metrics::DIFF_SIDE_BY_SIDE_MIN * 2.0");
    let git_feed_reserves_scrollbar_and_uses_consistent_cards = app_panes_source
        .contains("right: Metrics::GIT_REVIEW_SCROLLBAR_GAP")
        && app_panes_source.contains("- Metrics::GIT_REVIEW_SCROLLBAR_GAP")
        && ui_metrics_source.contains("pub const GIT_REVIEW_SCROLLBAR_GAP: f32 = Self::SPACE_2;")
        && app_panes_source.contains(".direction(Direction::Vertical(scrollbar))")
        && app_panes_source.contains("primitives::bordered_card_surface(\n            section,")
        && app_panes_source.contains("primitives::bordered_card_surface(")
        && ui_primitives_source
            .contains("let inner_corners = inset_radius(corners, Metrics::HAIRLINE);")
        && ui_primitives_source.contains(".clip(true)")
        && ui_primitives_source.contains("let outline: Element<'_, Message> = container(space())")
        && ui_primitives_source.contains("stack(vec![base, outline])")
        && controls_source.contains("InteractiveListItem::view_at_height_with_trailing_width(")
        && controls_source.contains("Metrics::GIT_REVIEW_HEADER")
        && controls_source.contains("radius: RadiusRole::Structural")
        && controls_source.contains("mask: CornerMask::ALL")
        && !app_panes_source.contains("\"Side by side\"")
        && !app_panes_source.contains("\"Unified\"");
    let git_file_editor_action_is_explicit = controls_source.contains("\"Open in editor\"")
        && controls_source.contains("EmbeddedActionRole::ItemTrailing")
        && app_messages_source.contains("GitFileOpenRequested(arg0: PathBuf)")
        && source_between(
            &app_routing_source,
            "WorkbenchMessage::GitFileOpenRequested",
            "WorkbenchMessage::GitFileDiffLoaded",
        )
        .is_some_and(|source| source.contains("open_shared_file_in_active_inspector(path)"));
    let git_file_actions_are_semantic_and_scoped = git_source
        .contains("pub fn action_availability(&self) -> GitFileActionAvailability")
        && controls_source.contains("\"Stage file\"")
        && controls_source.contains("\"Unstage file\"")
        && controls_source.contains("\"Revert all file changes\"")
        && controls_source.contains("\"Delete untracked file\"")
        && controls_source.contains("EmbeddedActionRole::ItemDestructive")
        && git_source
            .contains("[\"restore\", \"--source=HEAD\", \"--staged\", \"--worktree\", \"--\"]")
        && controls_source.contains("Metrics::GIT_REVIEW_ACTIONS_WIDTH")
        && controls_source.contains("git_review_header_geometry(")
        && controls_source.contains("Metrics::GIT_REVIEW_METADATA_ACTION_GAP")
        && controls_source.contains("let trailing = row![metadata, trailing]")
        && controls_source.contains("let mut trailing_actions: Vec<Element<'_, Message>>")
        && controls_source.contains(".align_x(Alignment::End)")
        && controls_source.contains("pub mutations_enabled: bool")
        && controls_source.contains("embedded_icon_button_guarded(")
        && !app_panes_source
            .contains("let mutations_enabled = repository.pending_action.is_none()")
        && app_panes_source.contains("command_message_for_path(\"git.selected.stage\"")
        && app_panes_source.contains("command_message_for_path(\"git.selected.unstage\"")
        && app_panes_source.contains("command_message_for_path(\"git.selected.discard\"")
        && app_panes_source.contains("command_message_for_path(\"git.selected.delete-untracked\"");
    let git_legacy_action_is_branch_and_sync_only =
        source_between(&git_source, "pub enum GitAction", "impl GitAction").is_some_and(|source| {
            ["Push", "Pull", "CheckoutBranch", "CreateBranch"]
                .iter()
                .all(|variant| source.contains(variant))
                && [
                    "Stage", "Unstage", "Discard", "Delete", "Commit", "Hunk", "Index",
                ]
                .iter()
                .all(|variant| !source.contains(variant))
        }) && app_messages_source.contains("GitMutationRequested(arg0: GitMutation)")
            && app_messages_source.contains("GitMutationCompleted(arg0: GitMutationResult)");
    let git_navigation_targets_feed_sections = source_between(
        &app_routing_source,
        "WorkbenchMessage::GitFileSelected",
        "WorkbenchMessage::GitFileExpansionToggled",
    )
    .is_some_and(|source| {
        source.contains("git-working-tree-feed")
            && source.contains("snap_to")
            && !source.contains("FileOpened")
            && !source.contains("open_editor")
    });
    let git_refresh_preserves_stable_patches = git_source.contains("pub fn apply_snapshot(")
        && git_source.contains("review_metadata_eq")
        && git_source.contains("Refreshing(GitDiff)")
        && git_source.contains("pub fn visible_diff(&self)")
        && (git_source.contains("pub fn prepare_action_refresh(&mut self, _action: &GitAction)")
            || git_source
                .contains("pub fn prepare_mutation_refresh(&mut self, mutation: &GitMutation,"))
        && git_source.contains("pub fn accepts_refresh(&self, generation: u64)")
        && source_between(
            &app_routing_source,
            "WorkbenchMessage::GitLoaded",
            "WorkbenchMessage::GitFileSelected",
        )
        .is_some_and(|source| {
            source.contains("repository.apply_snapshot(snapshot, &expanded)")
                && source.contains("repository.finish_action_refresh()")
                && !source.contains("patches.clear()")
        });
    let git_mutation_presentation_is_atomic = git_source
        .contains("struct GitPresentationTransaction")
        && git_source.contains("pub struct GitPresentationAnchor")
        && git_source.contains("pub enum GitPatchDestination")
        && git_source.contains("Transaction(GitPresentationGeneration)")
        && git_source.contains("replacement_patches: HashMap<GitPatchKey, GitPatchState>")
        && git_source.contains("superseded_stable_patch_results: HashSet<GitPatchKey>")
        && git_source.contains("fn commit_presentation_transaction(")
        && git_source.contains("fn abort_presentation_transaction(")
        && git_source
            .contains("mutation_refresh_keeps_the_complete_stable_projection_until_atomic_commit")
        && git_source.contains("mutation_refresh_publishes_catalog_and_both_patch_sources_once")
        && git_source
            .contains("superseded_transaction_patch_completion_cannot_publish_stale_projection")
        && git_source.contains("failed_replacement_patch_keeps_stable_projection_and_retries_once")
        && git_source.contains("mutation_refresh_requests_only_the_changed_expanded_card")
        && git_source.contains("pub struct GitPathPresentation")
        && git_source.contains("pub fn apply_path_presentation(")
        && git_source.contains("path_scoped_mutation_publishes_without_catalog_refresh")
        && git_source.contains("consecutive_hunk_mutations_reuse_the_path_local_projection")
        && app_routing_source.contains("repository.apply_path_presentation(presentation)")
        && app_routing_source.contains("probe_git_safety_fingerprint(project_id)")
        && app_workbench_view_source
            .contains("Mutation refreshes replace only the changed card in one atomic swap.")
        && !git_source.contains("fn seed_patch_transition(")
        && !git_source.contains("fn mark_patch_refreshing(")
        && source_between(
            &app_routing_source,
            "WorkbenchMessage::GitFileDiffLoaded",
            "WorkbenchMessage::GitCatalogFilterChanged",
        )
        .is_some_and(|source| {
            source.contains("apply_patch_result(job, result)")
                && source.contains("operation::scroll_to(")
                && source.contains("anchor.absolute_scroll_y")
                && !source.contains("operation::snap_to(")
        });
    let git_diff_rows_anchor_wrapped_content = code_surface_source
        .contains("const DIFF_ROW_ALIGNMENT: Alignment = Alignment::Start;")
        && code_surface_source.contains(".align_y(DIFF_ROW_ALIGNMENT)")
        && code_surface_source
            .matches(".align_y(DIFF_ROW_ALIGNMENT)")
            .count()
            >= 3
        && code_surface_source
            .contains("wrapped_diff_rows_anchor_gutters_to_the_first_visual_line")
        && code_surface_source
            .contains("side_by_side_rows_pair_replacements_in_one_shared_visual_row")
        && code_surface_source
            .contains("diff_gutters_are_compact_and_expand_only_for_line_number_digits")
        && code_surface_source.contains("fn diff_gutter_width(")
        && ui_metrics_source.contains("pub const DIFF_GUTTER_TRAILING_GAP: f32 = 4.0")
        && !ui_metrics_source.contains("pub const DIFF_GUTTER: f32")
        && !ui_metrics_source.contains("pub const DIFF_GUTTER_MIN")
        && code_surface_source.contains("fn side_by_side_rows(")
        && !code_surface_source.contains("fn empty_diff_side")
        && source_between(
            &code_surface_source,
            "fn side_by_side_line",
            "fn diff_document_rows",
        )
        .is_some_and(|source| {
            source.matches(".height(Length::Fill)").count() == 1
                && source.contains(".width(Length::FillPortion(1))")
        })
        && fixture_source.contains("00-wrapped-code.rs")
        && fixture_source.contains("01-wrapped-markdown.md")
        && fixture_source.contains("must contain a deterministic wrapped diff line");
    let fixture_has_complete_git_review_candidate = fixture_source.contains("GitReviewFeed")
        && fixture_source.contains("\"git-review-feed\"")
        && fixture_source.contains("create_git_review_fixture")
        && fixture_source.contains("git_review_feed_fixture_contains_the_complete_review_matrix")
        && app_workbench_view_source.contains("\"Change one file\"")
        && app_messages_source.contains("ReviewMutateGitFixture")
        && app_compatibility_source.contains("git_review_mutate_fixture")
        && app_compatibility_source.contains("\"src/modified.rs\"");
    let app_contract_source = files
        .iter()
        .filter(|path| {
            path.as_path() == source_root.join("app.rs") || path.starts_with(&app_module_root)
        })
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect::<Vec<_>>()
        .join("\n");
    let editor_conflict_reload_is_destructive = app_contract_source.contains(
        "Message::ExternalChangeResolved(scope, ExternalDecision::ReloadDisk),\n                            ActionKind::Danger",
    );
    let language_mode_control_source = function_source(
        &app_panes_source,
        "language_mode_control",
        "inspector_scope_control",
    )
    .unwrap_or_default();
    let markdown_language_modes_respect_ownership_and_primitives = persistence_source
        .contains("pub const WORKSPACE_SCHEMA_VERSION: u32 = 7")
        && persistence_source
            .contains("pub language_override: Option<crate::language::LanguageSelection>")
        && language_source.contains("pub struct LanguageRegistry")
        && language_source.contains("pub enum LanguageSelection")
        && language_source.contains("\"mdc\"")
        && language_source.contains("extensions.retain(|extension| extension != \"mdx\")")
        && documents_source.contains("language_selection: LanguageSelection")
        && documents_source.contains("pub fn editor_syntax(&self) -> SyntaxId")
        && documents_source.contains("extract_front_matter(&self.content)")
        && !documents_source.contains("pub language_selection: LanguageSelection")
        && language_mode_control_source.contains("controls::MenuButtonRole::Status")
        && language_mode_control_source.contains("AnchoredPopover::new(")
        && language_mode_control_source.contains("document.effective_language()")
        && controls_source.contains("pub fn metadata_badge")
        && controls_source.contains(".height(Length::Shrink)")
        && !language_mode_control_source.contains(".extension()")
        && app_commands_source.contains("\"editor.select-language-mode\"")
        && app_commands_source.contains("R::SelectLanguageMode")
        // Previews and the editor canvas resolve tokens through one palette:
        // the theme's scope rules, with the semantic categories as fallback.
        && syntax_source.contains("self.palette.style_for(self.scope_stack.as_slice())")
        && syntax_source.contains("rules: editor.syntax_rules.map(scope_theme)")
        && vendored_editor_theme_source
            .contains("pub fn style_for(&self, stack: &[Scope]) -> ScopeStyle")
        && vendored_editor_theme_source
            .contains("pub fn classify_scope(scope: &str) -> SemanticToken")
        && ultra_markdown_syntax_source.contains("name: Ultra Markdown with Front Matter")
        && ultra_markdown_syntax_source.contains("include: scope:source.yaml")
        && ultra_markdown_syntax_source.contains("include: scope:source.toml")
        && fixture_source.contains("create_markdown_language_modes_fixture")
        && fixture_source.contains("isolated-never-user-home")
        && fixture_source
            .contains("markdown_language_modes_fixture_is_isolated_and_covers_the_review_matrix");
    let app_contract_syntax = File {
        shebang: None,
        attrs: Vec::new(),
        items: files
            .iter()
            .filter(|path| {
                path.as_path() == source_root.join("app.rs") || path.starts_with(&app_module_root)
            })
            .filter_map(|path| fs::read_to_string(path).ok())
            .filter_map(|source| syn::parse_file(&source).ok())
            .flat_map(|syntax| syntax.items)
            .collect(),
    };

    let mut errors = Vec::new();
    if !markdown_language_modes_respect_ownership_and_primitives {
        errors.push(
            "Markdown language modes: document-owned registry and schema-7 overrides must drive syntax/Preview; the selector must use the shared Status menu button and AnchoredPopover; front matter must share one bundled syntax and isolated fixture"
                .to_owned(),
        );
    }
    let mut primitive_names = BTreeSet::new();
    let mut architecture_names = BTreeSet::new();
    let mut app_uses_layout_resolver = false;
    let mut app_uses_utility_resolver = false;
    let mut app_uses_workbench_header = false;
    let mut app_uses_confirmation_router = false;
    let mut app_uses_reduced_motion = false;
    let mut app_uses_directional_motion = false;
    let mut app_uses_overlay_host = false;
    let mut app_uses_diff_viewer = false;
    let mut app_uses_generated_watchers = false;
    let mut app_uses_project_rail = false;
    let mut app_uses_shared_tabs = false;
    let mut app_uses_segmented_control = false;
    let mut app_uses_canvas_toolbar = false;
    let mut app_uses_document_row = false;
    let mut app_uses_shared_wrap_preference = false;
    let mut app_uses_utility_sections = false;
    let mut app_uses_semantic_markdown = false;
    let mut terminal_rows_are_clipped = false;
    let mut app_uses_scoped_routing = false;
    let mut app_guards_async_generations = false;
    let mut app_uses_workbench_shell = false;
    let mut app_uses_stable_top_chrome = false;
    let mut app_uses_project_rail_reveal_controller = false;
    let mut project_rail_owns_resolved_width = false;
    let mut app_uses_shared_expanded_rail_width = false;
    let mut layout_uses_shared_expanded_rail_width = false;
    let mut persistence_uses_configured_project_rail_width = false;
    let mut project_rail_uses_collapsed_composition_contract = false;
    let mut project_rail_has_no_internal_perimeter = false;
    let mut project_rail_header_has_no_separator = false;
    let mut top_chrome_uses_group_gap = false;
    let mut titlebar_action_cluster_uses_inline_gap = false;
    let mut collapsed_project_list_defers_width = false;
    let mut app_uses_pane_header_contribution = false;
    let mut app_has_no_duplicate_inspector_headers = false;
    let mut app_uses_stable_inspector_action_order = false;
    let mut app_uses_one_tab_strip_leading_inset = false;
    let mut top_chrome_separates_window_and_tab_drag = false;
    let mut tab_drag_owns_press_through_release = false;
    let mut tab_drag_feedback_is_explicit = false;
    let mut inspector_mode_uses_icon_controls = false;
    let mut markdown_presentation_uses_exclusive_control = false;
    let mut adaptive_tab_strip_hides_scrollbars = false;
    let mut adaptive_tab_bar_owns_trailing_cluster = false;
    let mut app_uses_anchored_tab_navigators = false;
    let mut tab_navigators_group_live_kinds_and_provider_actions = false;
    let mut pane_navigator_compacts_shell_paths = false;
    let mut preference_setting_rows_center_fixed_height_content = false;
    let mut app_uses_utility_context_keep_alive = false;
    let mut app_separates_utility_state = false;
    let mut app_projects_independent_utility = false;
    let mut app_supports_constrained_utility_hover = false;
    let mut app_cascades_utility_off_with_inspector = false;
    let mut layout_preserves_constrained_utility_hover = false;
    let mut layout_uses_stable_utility_width = false;
    let mut shell_orders_drawers_above_boundaries = false;
    let mut foreground_filters_structural_overlays = false;
    let mut drawer_surface_matches_docked_surface = false;
    let mut app_uses_resize_boundary = false;
    let mut app_uses_window_scoped_resize_release = false;
    let mut layout_reserves_no_resize_gutter = false;
    let mut shell_owns_workspace_boundary = false;
    let mut layout_uses_shared_hover_reveal_controller = false;
    let mut app_resets_hover_reveal_on_context_teardown = false;
    let mut app_uses_live_frame_geometry = false;
    let mut app_visual_geometry_ignores_reported_window_size = false;
    let mut tabs_use_measured_leading_truncation = false;
    let mut tabs_use_width_aware_overflow = false;
    let mut tabs_use_semantic_idle_tone = false;
    let mut shell_owns_top_plane_edge = false;
    let mut utility_uses_complete_vertical_extent = false;
    let mut inspector_status_ends_before_docked_utility = false;
    let mut terminal_titles_use_activity_resolver = false;
    let mut terminal_tab_view_uses_title_resolver = false;
    let mut app_uses_window_state_sampling = false;
    let mut app_closes_after_geometry_sampling = false;
    let mut persistence_has_additive_window_state = false;
    let mut native_window_clamps_restored_frame = cfg!(not(target_os = "macos"));
    let mut native_window_disables_automatic_titlebar_drag = cfg!(not(target_os = "macos"));
    let mut tooltips_use_semantic_surface = false;
    let mut app_uses_frame_synchronized_motion = false;
    let mut app_uses_animated_shell_toggles = false;
    let mut motion_uses_shared_normalized_value = false;
    let mut palette_owns_toggle_interpolation = false;
    let mut status_bar_uses_authored_foreground = false;
    let mut editor_conflict_uses_diagnostic_warning_roles = false;
    let mut workspace_grid_owns_stable_pane_mapping = false;
    let mut workspace_grid_owns_region_and_boundary_resolution = false;
    let mut pane_frame_owns_pane_slots = false;
    let mut app_uses_workspace_grid_preview_harness = false;
    let mut shell_has_no_compatibility_composer = false;
    let mut app_uses_scoped_terminal_routing = false;
    let mut terminal_subscriptions_use_stable_runtime = false;
    let mut terminal_rendering_uses_grid_pane = false;
    let mut app_has_no_terminal_view_state = false;
    let mut project_has_no_terminal_mutators = false;
    let mut terminal_workspace_owns_view_state = false;
    let mut app_keeps_terminal_persistence_adapter_out_of_runtime = false;
    let mut workspace_has_terminal_persistence_adapter = false;
    let mut terminal_tab_strip_uses_scoped_actions = false;
    let mut app_enumerates_general_workspaces = false;
    let mut app_projects_top_edge_panes = false;
    let mut app_confines_primary_terminal_compatibility = false;
    let mut fixture_does_not_duplicate_terminal_ui = false;
    let mut workspace_has_heterogeneous_pane_model = false;
    let mut workspace_has_no_terminal_parent_aliases = false;
    let mut workbench_owns_atomic_tab_transfer = false;
    let mut general_pane_invariants_are_enforced = false;
    let mut fixture_uses_production_heterogeneous_harness = false;
    let mut empty_pane_view_is_production_owned = false;
    let mut terminal_workspace_owns_mouse_capture = false;
    let mut app_routes_scoped_terminal_mouse = false;
    let mut terminal_canvas_has_no_protocol_encoding = false;
    let mut terminal_canvas_has_no_application_protocol_state = false;
    let mut iced_feature_state_has_no_application_protocol_state = true;
    let mut terminal_drag_survives_pane_activation = false;
    let mut pane_activation_preserves_exact_child_focus = false;
    let mut terminal_canvas_bridges_initial_drag_motion = false;
    let mut persistence_has_mouse_bypass_policy = false;
    let mut fixture_uses_production_mouse_probe = false;
    let mut inspector_workspace_owns_pane_local_state = false;
    let mut app_uses_scoped_inspector_routing = false;
    let mut inspector_rendering_uses_grid_scope = false;
    let mut app_has_no_implicit_inspector_access = false;
    let mut app_fans_out_shared_inspector_updates = false;
    let mut app_keeps_inspector_persistence_adapter_out_of_runtime = false;
    let mut workspace_has_inspector_persistence_adapter = false;
    let mut focus_uses_exact_inspector_scope = false;
    let mut fixture_does_not_duplicate_inspector_ui = false;
    let mut inspector_workbench_is_singleton = false;
    let mut workspace_separates_project_and_inspector_context = false;
    let mut inspector_context_preserves_documents = false;
    let mut app_routes_follow_terminal_context = false;
    let mut app_uses_inspector_scope_control = false;
    let mut inspector_scope_control_owns_leading_status_slot = false;
    let mut notifications_clear_status_bar = false;
    let mut shared_menu_button_contract = false;
    let mut inspector_scope_uses_menu_button = false;
    let mut persistence_has_additive_inspector_context = false;
    let mut fixture_has_inspector_context_candidate = false;
    let mut terminal_render_is_generation_driven = false;
    let mut terminal_view_is_generation_driven = false;
    let mut terminal_canvas_is_generation_driven = false;
    let mut terminal_mouse_policy_is_lightweight = false;
    let mut terminal_motion_is_coalesced = false;
    let mut fixture_has_terminal_performance_candidate = false;
    let mut fixture_has_terminal_tui_compatibility_candidate = false;
    let mut fixture_has_zsh_history_continuity_candidate = false;
    let mut synchronized_output_has_bounded_wake = false;
    let mut file_index_metadata_is_cached = false;
    let mut file_index_visibility_is_cached = false;
    let mut file_watcher_filters_ignored_traffic = false;
    let mut files_state_owns_only_editor_view_ids = false;
    let mut document_store_owns_shared_editor_state = false;
    let mut workspace_owns_shared_editor_registries = false;
    let mut app_routes_exact_editor_views = false;
    let mut focus_uses_exact_editor_scope = false;
    let mut agent_sessions_uses_scoped_controller = false;
    let mut agent_sessions_uses_singleton_inspector = false;
    let mut agent_sessions_refresh_is_visibility_scoped = false;
    let mut agent_sessions_refresh_is_provider_targeted = false;
    let mut agent_sessions_refresh_lifecycle_is_per_catalog = false;
    let mut opencode_refresh_avoids_metadata_watching = false;
    let mut agent_sessions_presentation_is_persisted = false;
    let mut fixture_has_isolated_agent_sessions_candidate = false;
    let iced_sources_avoid_zsh_history_ownership = files.iter().all(|path| {
        let relative = path.strip_prefix(&source_root).unwrap_or(path);
        if relative == Path::new("bin/ui-contracts.rs") {
            return true;
        }
        let source = fs::read_to_string(path).unwrap_or_default();
        ["HISTFILE", ".zsh_history", "INC_APPEND_HISTORY", "SAVEHIST"]
            .iter()
            .all(|forbidden| !source.contains(forbidden))
    });

    for path in files {
        if path.ends_with("src/bin/ui-contracts.rs") {
            continue;
        }
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) => {
                errors.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        let syntax = match syn::parse_file(&source) {
            Ok(syntax) => syntax,
            Err(error) => {
                errors.push(format!("{}: Rust parser failed: {error}", path.display()));
                continue;
            }
        };
        let relative = path.strip_prefix(&source_root).unwrap_or(&path);
        if relative.starts_with(Path::new("app"))
            && [
                "KittyKeyboardFlags",
                "KeyboardProtocolStack",
                "TerminalProtocolState",
                "safe_hyperlink_uri",
                "modifyOtherKeys",
                "\\x1b[?2026",
            ]
            .iter()
            .any(|forbidden| source.contains(forbidden))
        {
            iced_feature_state_has_no_application_protocol_state = false;
        }
        if relative == Path::new("app/controllers/workbench/mod.rs") {
            synchronized_output_has_bounded_wake = source.contains("interaction_snapshot()")
                && source.contains("capability")
                && source.contains("synchronized_output")
                && source.contains("Duration::from_secs(1)")
                && source.contains("SynchronizedOutputTimeout(scope)");
        }
        let mut visitor = ContractVisitor {
            relative,
            errors: &mut errors,
            primitive_names: &mut primitive_names,
            architecture_names: &mut architecture_names,
        };
        visitor.visit_file(&syntax);

        if relative == Path::new("app.rs") {
            let source = app_contract_source.as_str();
            let syntax = &app_contract_syntax;
            app_uses_layout_resolver = contains_path(&syntax, &["ShellLayout", "resolve"]);
            app_uses_utility_resolver = contains_path(
                &syntax,
                &["ShellLayout", "resolve_utility_with_auto_hide_width"],
            );
            app_uses_workbench_header =
                contains_path(&syntax, &["WorkbenchHeader", "view_pane_actions"]);
            app_uses_confirmation_router =
                contains_method_call(&syntax, "confirmation_overlay_view")
                    && contains_method_call(&syntax, "dialog_cancel_message");
            app_uses_reduced_motion = contains_path(&syntax, &["system_reduced_motion"]);
            app_uses_directional_motion = contains_method_call(&syntax, "offset")
                && contains_method_call(&syntax, "translate");
            app_uses_frame_synchronized_motion = source.contains("window::frames()")
                && source.contains("Message::MotionFrame(frame_time)")
                && source.contains("self.shell.state.motion.tick(frame_time)")
                && source.contains("project_drawer.tick(frame_time)")
                && source.contains("utility_drawer.tick(frame_time)")
                && source.contains("project_toggle.tick(frame_time)")
                && source.contains("inspector_toggle.tick(frame_time)")
                && source.contains("utility_toggle.tick(frame_time)")
                && !source.contains("Message::MotionTick");
            app_uses_animated_shell_toggles = source
                .matches("controls::animated_chrome_toggle_button")
                .count()
                >= 6
                && source.contains("self.shell.state.motion.project_toggle.value()")
                && source.contains("self.shell.state.motion.inspector_toggle.value()")
                && source.contains("self.shell.state.motion.utility_toggle.value()")
                && source.contains("utility.toggle_is_on(")
                && source.contains("self.shell.state.motion.set_toggles(");
            app_uses_workspace_grid_preview_harness = source.contains("preview_grid: None")
                && source.contains("WorkspaceRegionPlan::resolve(")
                && source.contains("ProjectWorkbenchSlots {")
                && source.contains("Message::WorkspacePreviewPaneActivated");
            app_uses_overlay_host = contains_path(&syntax, &["OverlayHost", "new"]);
            app_uses_diff_viewer = contains_path(&syntax, &["DiffViewer", "new"]);
            app_uses_generated_watchers = contains_path(&syntax, &["RootGeneration"])
                && contains_path(&syntax, &["FileEventSource"]);
            app_uses_project_rail = contains_path(&syntax, &["ProjectRail", "view_at_width"])
                && contains_path(&syntax, &["CollapsedProjectButton", "view"]);
            app_uses_shared_tabs = contains_path(&syntax, &["ContentTab", "view"])
                && contains_path(&syntax, &["PaneContentNavigation", "view"])
                && contains_path(&syntax, &["ReviewContext", "view"]);
            app_routes_exact_editor_views = source.contains("EditorViewScoped(")
                && source.contains("EditorViewScope")
                && !source.contains("\n    EditorEvent(")
                && !source.contains("\n    EditorTabSelected(")
                && !source.contains("\n    EditorTabCloseRequested(")
                && !source.contains("\n    MarkdownPresentationSelected(")
                && !source.contains("\n    MarkdownPreviewScrolled(");
            app_uses_anchored_tab_navigators = source
                .contains("InspectorWorkspaceMessage::ToggleTabNavigator")
                && source.contains("scrollable::Scrollbar::hidden()")
                && source.contains("TabNavigator::menu")
                && source.contains("\"Files\"")
                && source.contains("\"Previews\"")
                && source.contains("\"No previews open\"")
                && source.contains("items: Vec::new()");
            app_uses_utility_context_keep_alive = source.contains("InspectorUtilityContextEntered")
                && source.contains("InspectorUtilityContextExited")
                && source.contains("InspectorUtilityMessage::ContextEntered")
                && source.contains("InspectorUtilityMessage::ContextExited")
                && source.contains("inspector_mode_visible")
                && source.contains("context_focus_changed")
                && source.contains(".on_enter(Message::InspectorWorkspaceScoped")
                && source.contains(".on_exit(Message::InspectorWorkspaceScoped");
            app_separates_utility_state = source.contains("inspector_utility_reveal_state")
                && source.contains("utility_intent")
                && !source.contains("utility_open");
            let utility_overlay_source = function_source(
                &source,
                "inspector_utility_overlay_view_at_size",
                "inspector_mode_control",
            )
            .unwrap_or_default();
            app_projects_independent_utility = source
                .contains("InspectorUtilityPresentation::WorkspaceOverlay")
                && source.contains("InspectorUtilityPresentation::DockedInInspector")
                && utility_overlay_source.contains("DrawerSurface::view")
                && utility_overlay_source.contains("Metrics::HEADER")
                && !utility_overlay_source.contains("Metrics::STATUS")
                && !utility_overlay_source.contains(".on_press(")
                && source
                    .contains("inspector_utility: self.inspector_utility_overlay_view_at_size(");
            let utility_toggle_source = function_source(
                &source,
                "toggle_inspector_utility",
                "hide_inspector_utility",
            )
            .unwrap_or_default();
            app_supports_constrained_utility_hover = source
                .contains("fn inspector_utility_hover_eligible")
                && source.contains("InspectorUtilityReveal::Closed")
                && source.contains("if !utility.overlay_available")
                && source.contains("inspector_utility_reveal_state_mut().close()")
                && utility_toggle_source.contains("InspectorUtilityIntent::Hidden")
                && utility_toggle_source.contains("InspectorUtilityIntent::Visible")
                && utility_toggle_source
                    .contains("InspectorUtilityPresentation::DockedInInspector")
                && utility_toggle_source.contains("layout.dock_available")
                && utility_toggle_source
                    .contains("inspector_utility_reveal_state_mut().interact()")
                && utility_toggle_source.contains("dismiss_inspector_utility(true)")
                && utility_toggle_source.contains("refresh_shell_layout()")
                && utility_toggle_source
                    .matches("utility_intent = InspectorUtilityIntent::Visible")
                    .count()
                    == 1;
            app_cascades_utility_off_with_inspector = source.contains("inspector_closed()")
                && source.contains("dismiss_inspector_utility(false)")
                && source.contains("Message::InspectorToggled");
            let top_chrome_source =
                function_source(&source, "compose_top_chrome", "compose_workbench")
                    .unwrap_or_default();
            app_uses_one_tab_strip_leading_inset =
                !top_chrome_source.contains("TAB_STRIP_LEADING_INSET");
            top_chrome_separates_window_and_tab_drag = app_workbench_view_source
                .contains("let chrome = primitives::window_titlebar(headers.clip(true));")
                && !app_workbench_view_source.contains("let drag_surface = mouse_area(")
                && app_workbench_view_source.contains(
                    "project-rail slot and each top-edge header. Controls remain above them.",
                )
                && app_workbench_view_source.contains(".on_press(Message::WindowDragRequested)")
                && tab_strip_source.contains("let empty_chrome:")
                && tab_strip_source.contains(".on_press(PaneTabStripAction::WindowDragRequested)");
            tab_drag_owns_press_through_release = tab_strip_source
                .contains("WorkspaceTab::view_with_close_enabled_pointer_owned(")
                && tab_strip_source.contains(".on_press(PaneTabStripAction::Press(tab.id))")
                && controls_source.contains("view_with_close_enabled_pointer_owned")
                && controls_source.contains("None,\n            close_enabled,")
                && app_root_source.contains("WorkbenchMessage::PaneTabDragReleased")
                && app_root_source.contains("ButtonReleased(mouse::Button::Left)");
            tab_drag_feedback_is_explicit = app_overlays_source
                .contains(".style(palette::tab_drag_preview)")
                && app_overlays_source.contains("mouse::Interaction::Grabbing")
                && tab_strip_source.contains("if tab.dragging")
                && tab_strip_source.contains(".style(crate::palette::tab_drag_origin)")
                && app_chrome_source.contains("dragged_tab == Some(entry.id)");
            let resize_boundary_source = function_source(
                &source,
                "workspace_resize_boundary_view",
                "notification_stack_view",
            )
            .unwrap_or_default();
            app_uses_resize_boundary = resize_boundary_source
                .contains("StructuralBoundaryRole::WorkspaceSplit")
                && resize_boundary_source.contains("BoundaryInteraction::Resize")
                && resize_boundary_source.contains("ResizeBoundaryState::Hovered")
                && resize_boundary_source.contains("ResizeBoundaryState::Dragging")
                && resize_boundary_source.contains("Message::InspectorSplitEntered")
                && resize_boundary_source.contains("Message::InspectorSplitExited")
                && resize_boundary_source.contains("inspector_split_position")
                && resize_boundary_source.contains("StructuralBoundaryRole::InspectorUtility")
                && resize_boundary_source.contains(".filter(|boundary|")
                && resize_boundary_source.contains("stack(layers)")
                && resize_boundary_source.contains(".width(Length::Fill)")
                && resize_boundary_source.contains(".height(Length::Fill)")
                && !resize_boundary_source.contains("float(")
                && !source.contains("controls::split_handle")
                && !source.contains("Metrics::SPLIT_HANDLE");
            let split_drag_overlay_source = function_source(
                &source,
                "split_drag_overlay_view",
                "workspace_resize_boundary_view",
            )
            .unwrap_or_default();
            app_uses_window_scoped_resize_release = source
                .contains("event::listen_with(inspector_split_release_event)")
                && source.contains("mouse::Event::ButtonReleased(mouse::Button::Left)")
                && !split_drag_overlay_source.contains(".on_release(");
            app_uses_segmented_control =
                contains_path(&syntax, &["InspectorFeatureSwitcher", "view"]);
            app_uses_canvas_toolbar = contains_path(&syntax, &["CanvasToolbar", "view"]);
            app_uses_document_row = contains_path(&syntax, &["DocumentRow", "view"])
                && contains_path(&syntax, &["MarkdownPresentationControl", "view"]);
            app_uses_shared_wrap_preference = source.contains("config.wrap_long_lines")
                && source.contains("Message::WrapLongLinesToggled");
            app_uses_utility_sections = contains_path(&syntax, &["UtilitySection", "view"]);
            app_uses_semantic_markdown = contains_path(&syntax, &["palette", "markdown_settings"]);
            app_uses_scoped_routing = source.contains("Message::PaneWorkspaceScoped")
                && source.contains("Message::InspectorWorkspaceScoped")
                && source.contains("inspector_at(scope)")
                && source.contains("general_at(scope)");
            app_uses_scoped_inspector_routing = source
                .contains("InspectorWorkspaceScoped(scope, message)")
                && source.contains("fn update_inspector_workspace(")
                && source.contains("inspector_at(scope).is_none()")
                && source.contains("set_dispatch_inspector_scope(Some(scope))")
                && !source.contains("Message::InspectorTabNavigatorToggled")
                && !source.contains("Message::InspectorTabNavigatorDismissed");
            inspector_rendering_uses_grid_scope = source.contains(
                "fn inspector(\n        &self,\n        scope: InspectorWorkspaceScope,",
            ) && source.contains(
                "fn files_primary_view(\n        &self,\n        scope: InspectorWorkspaceScope,",
            ) && source.contains(
                "fn git_primary_workspace_view(\n        &self,\n        scope: InspectorWorkspaceScope,",
            ) && source.contains(
                "fn files_utility_view(\n        &self,\n        scope: InspectorWorkspaceScope,",
            ) && source.contains(
                "fn git_utility_view(\n        &self,\n        scope: InspectorWorkspaceScope,\n        include_status: bool,",
            )
                && source.contains("inspector_at(scope)");
            app_has_no_implicit_inspector_access =
                !source.contains(".inspector()") && !source.contains(".inspector_mut()");
            app_fans_out_shared_inspector_updates =
                source.matches("inspector_workspaces_mut()").count() >= 2
                    && source.contains("Message::GitLoaded")
                    && source_between(
                        &source,
                        "WorkbenchMessage::SearchCatalogLoaded(",
                        "WorkbenchMessage::QuickOpenResultsLoaded(",
                    )
                    .is_some_and(|handler| handler.contains("inspector_workspaces_mut()"));
            app_routes_follow_terminal_context = source.contains("fn follow_terminal_context(")
                && source.contains("fn refresh_following_inspector_for_terminal(")
                && source.contains("InspectorScopeSource::FollowTerminal")
                && source.contains("active_terminal_tab_scope()")
                && source.contains("TerminalEvent::DirectoryChanged")
                && source.contains("prepare_inspector_context(");
            let scope_control_source =
                function_source(&app_panes_source, "inspector_scope_control", "sidebar")
                    .unwrap_or_default();
            app_uses_inspector_scope_control = scope_control_source
                .contains("controls::inspector_scope_control")
                && scope_control_source.contains("AnchoredPopover::new")
                && scope_control_source.contains("InspectorScopeSource::ProjectRoot")
                && scope_control_source.contains("InspectorScopeSource::FollowTerminal")
                && scope_control_source.contains("InspectorScopeSource::Custom")
                && scope_control_source.contains("Icon::FolderOpen")
                && scope_control_source.contains("\"Custom Folder\"")
                && !scope_control_source.contains("\"Choose Folder\"");
            let inspector_status_source = function_source(
                &app_panes_source,
                "inspector_workspace_status",
                "inspector_scope_control",
            )
            .unwrap_or_default();
            inspector_scope_control_owns_leading_status_slot = inspector_status_source
                .find("self.inspector_scope_control(scope)")
                .zip(inspector_status_source.find("controls::status_context_label"))
                .is_some_and(|(scope_control, path)| scope_control < path)
                && !inspector_status_source.contains("\"Files\".to_owned()")
                && !inspector_status_source.contains("\"Git\".to_owned()");
            let notification_source = function_source(
                &app_overlays_source,
                "notification_stack_view",
                "inspector_content_navigation",
            )
            .unwrap_or_default();
            notifications_clear_status_bar =
                notification_source.contains("Metrics::TOAST_BOTTOM_INSET");
            let workspace_state_source =
                function_source(&source, "workspace_state", "persist_now").unwrap_or_default();
            let inspector_update_source =
                function_source(&source, "update_inspector_workspace", "update_editor_view")
                    .unwrap_or_default();
            let inspector_render_source = function_source(
                &source,
                "production_workspace_pane",
                "workspace_grid_preview_view_at_size",
            )
            .unwrap_or_default();
            app_keeps_inspector_persistence_adapter_out_of_runtime = workspace_state_source
                .contains("PrimaryInspectorPersistenceAdapter")
                && !inspector_render_source.contains("PrimaryInspectorPersistenceAdapter")
                && !inspector_update_source.contains("PrimaryInspectorPersistenceAdapter");
            app_guards_async_generations =
                source.contains("accepts_generation") && source.contains("RootGeneration");
            app_uses_workbench_shell = source.contains("struct WorkbenchShell")
                && source.contains("compose_workbench")
                && source.contains("compose_top_chrome")
                && source.contains("compose_overlays");
            let live_view_source =
                function_source(&source, "workbench_view_at_size", "preferences_view")
                    .unwrap_or_default();
            app_uses_live_frame_geometry = source.contains("responsive(move |live_size|")
                && live_view_source.contains("workbench_frame_plan(live_size)")
                && live_view_source.contains("workspace_resize_boundary_view")
                && live_view_source.contains("&frame")
                && live_view_source.contains("&region_plan,")
                && live_view_source.contains("workbench_top_chrome_slots")
                && live_view_source.contains("&region_plan")
                && source.contains("WorkbenchFramePlan::resolve(");
            app_visual_geometry_ignores_reported_window_size = !live_view_source
                .contains("last_reported_window_size")
                && !source.contains("layout: Option<ShellLayout>")
                && !function_source(
                    &source,
                    "workspace_resize_boundary_view",
                    "notification_stack_view",
                )
                .unwrap_or_default()
                .contains("last_reported_window_size")
                && !function_source(
                    &source,
                    "inspector_content_navigation",
                    "workbench_top_chrome_slots",
                )
                .unwrap_or_default()
                .contains("workbench_layout()");
            app_uses_window_state_sampling = source.contains("WindowStateController")
                && source.contains("GeometrySamplePurpose::Debounced")
                && source.contains("window::size(id)")
                && source.contains("window::position(id)")
                && source.contains("window::is_maximized(id)")
                && source.contains("window::mode(id)")
                && (source.contains("self.window.state.schedule(Instant::now())")
                    || source.contains("self.state.schedule(Instant::now())"));
            let close_source = function_source(
                &source,
                "begin_window_close",
                "begin_window_geometry_sample",
            )
            .unwrap_or_default();
            app_closes_after_geometry_sampling = close_source
                .contains("GeometrySamplePurpose::Close")
                && source.contains("finish_window_close_with_last_valid_state")
                && source.contains("self.persist_now();")
                && source.contains("self.launch_mode.is_fixture()");
            terminal_titles_use_activity_resolver = source
                .contains("TerminalEvent::CommandStarted")
                && source.contains("TerminalEvent::CommandFinished")
                && !source.contains("WorkspaceTab::view(\n                &tab.title");
            app_uses_scoped_terminal_routing = source.contains("Message::PaneWorkspaceScoped")
                && source.contains("Message::TerminalRuntimeEvent")
                && source.contains("fn update_pane_workspace")
                && source.contains("fn apply_scoped_terminal_event")
                && source.contains("fn terminal_tab_mut")
                && source.contains("fn focused_terminal_tab_scope")
                && (source.contains("PasteLoaded(TerminalTabScope")
                    || source.contains("PasteLoaded(arg0: TerminalTabScope"))
                && !source.contains("fn send_active")
                && !source.contains("fn resize_active_terminal")
                && !source.contains("fn active_snapshot");
            let terminal_mouse_source = function_source(
                &source,
                "send_terminal_mouse",
                "cancel_terminal_pointer_captures_in_workspace",
            )
            .unwrap_or_default();
            let terminal_update_source = function_source(
                &source,
                "update_pane_workspace",
                "apply_scoped_terminal_event",
            )
            .unwrap_or_default();
            app_routes_scoped_terminal_mouse = terminal_mouse_source
                .contains("ScopedTerminalMouseEvent")
                && terminal_mouse_source.contains("route_terminal_mouse")
                && terminal_mouse_source.contains("TerminalInput::Mouse(event.event)")
                && terminal_update_source.contains("TerminalCanvasMessage::Pressed")
                && terminal_update_source.contains("TerminalCanvasMessage::Released")
                && terminal_update_source.contains("TerminalCanvasMessage::Moved")
                && terminal_update_source.contains("TerminalCanvasMessage::Wheel")
                && terminal_update_source.contains("TerminalPointerCaptureKind::Application")
                && terminal_update_source.contains("TerminalPointerCaptureKind::LocalSelection")
                && !terminal_update_source.contains("resolved_terminal_tab_scope()");
            let terminal_view_source =
                function_source(&source, "terminal_workspace", "inspector").unwrap_or_default();
            terminal_view_is_generation_driven = terminal_view_source.contains("snapshot_shared()")
                && terminal_view_source.contains("interaction_snapshot()")
                && terminal_view_source.contains("TerminalCanvas {")
                && terminal_view_source.contains("cache_identity:")
                && !terminal_view_source.contains("build_scene(")
                && !terminal_view_source.contains(".snapshot()");
            terminal_render_is_generation_driven = terminal_view_is_generation_driven;
            let terminal_policy_source =
                function_source(&source, "terminal_mouse_policy", "send_terminal_mouse")
                    .unwrap_or_default();
            terminal_mouse_policy_is_lightweight = terminal_policy_source
                .contains("terminal_interaction(scope)")
                && terminal_policy_source.contains("interaction_snapshot()")
                && !terminal_policy_source.contains("terminal_snapshot(scope)");
            let terminal_motion_source = function_source(
                &source,
                "queue_terminal_mouse_motion",
                "route_terminal_mouse",
            )
            .unwrap_or_default();
            terminal_motion_is_coalesced = terminal_motion_source
                .contains("queue_application_motion(event)")
                && terminal_motion_source.contains("FlushMouseMotion")
                && terminal_motion_source.contains("flush_application_motion()")
                && terminal_update_source.contains("flush_terminal_mouse_motion(tab_scope)")
                && terminal_update_source.contains("TerminalCanvasMessage::Released");
            let pane_activation_source = source_between(
                &source,
                "Message::WorkspacePaneActivated(scope) => {",
                "Message::WorkspacePreviewPaneActivated",
            )
            .unwrap_or_default();
            terminal_drag_survives_pane_activation =
                !pane_activation_source.contains("cancel_terminal_pointer_captures");
            pane_activation_preserves_exact_child_focus = pane_activation_source
                .contains("pane_activation_preserves_child_focus(child_focus, scope)")
                && pane_activation_source.contains("accepted_scope && preserve_child_focus")
                && pane_activation_source.contains("return Task::none()");
            let terminal_subscription_source = source_between(
                &source,
                "for (workspace, terminal) in project.general_workspaces()",
                "Subscription::batch(subscriptions)",
            )
            .unwrap_or_default();
            terminal_subscriptions_use_stable_runtime = terminal_subscription_source
                .contains("TerminalTabScope {")
                && terminal_subscription_source.contains("EventSource {")
                && terminal_subscription_source
                    .contains("runtime: project.terminal_runtime_scope(tab.id)")
                && terminal_subscription_source.contains(".map(map_terminal_subscription_event)")
                && source.contains("TerminalRuntimeEvent(runtime, event)")
                && source.contains("terminal_scope_for_runtime(runtime)")
                && !terminal_subscription_source.contains(".with(scope)");
            let production_pane_source = function_source(
                &source,
                "production_workspace_pane",
                "workspace_grid_preview_view_at_size",
            )
            .unwrap_or_default();
            terminal_rendering_uses_grid_pane = production_pane_source
                .contains("WorkspacePane::General(workspace)")
                && production_pane_source.contains("PaneWorkspaceScope {")
                && production_pane_source.contains("pane_id,")
                && production_pane_source.contains("pane_workspace(scope, primary_width)")
                && production_pane_source.contains("pane_workspace_status_for(scope)");
            let app_struct_source =
                source_between(&source, "pub(crate) struct App", "struct WorkbenchShell")
                    .unwrap_or_default();
            let shell_struct_source =
                source_between(&source, "struct WorkbenchShell", "enum OverlayState")
                    .unwrap_or_default();
            app_has_no_terminal_view_state = !app_struct_source.contains("selection:")
                && !app_struct_source.contains("last_terminal_geometry")
                && !app_struct_source.contains("terminal_tab_navigator_open")
                && !shell_struct_source.contains("terminal_tab_navigator_open");
            app_keeps_terminal_persistence_adapter_out_of_runtime = !production_pane_source
                .contains("PrimaryPanePersistenceAdapter")
                && !terminal_update_source.contains("PrimaryPanePersistenceAdapter");
            let top_chrome_composition_source = function_source(
                &app_workbench_view_source,
                "compose_top_chrome",
                "compose_workbench",
            )
            .unwrap_or_default();
            let top_chrome_slots_source = function_source(
                &app_chrome_source,
                "workbench_top_chrome_slots",
                "workbench_top_chrome_actions",
            )
            .unwrap_or_default();
            let top_chrome_actions_source = function_source(
                &app_chrome_source,
                "workbench_top_chrome_actions",
                "shell_overlay_view_at_size",
            )
            .unwrap_or_default();
            let titlebar_source = format!(
                "{top_chrome_composition_source}\n{top_chrome_slots_source}\n{top_chrome_actions_source}"
            );
            let top_chrome_has_stable_ids = [
                "top-chrome-project-rail",
                "top-chrome-open-project",
                "top-chrome-inspector",
            ]
            .iter()
            .all(|id| {
                let quoted = format!("\"{id}\"");
                source.matches(&quoted).count() == 1 && titlebar_source.contains(&quoted)
            });
            let top_chrome_has_toggle_controls = titlebar_source
                .matches("controls::animated_chrome_toggle_button")
                .count()
                == 3;
            let top_chrome_has_open_project_control = titlebar_source
                .matches("controls::chrome_icon_button")
                .count()
                == 1;
            app_uses_stable_top_chrome = top_chrome_has_stable_ids
                && top_chrome_has_toggle_controls
                && top_chrome_has_open_project_control
                && titlebar_source.contains("Icon::Inspector")
                && !titlebar_source.contains("Icon::Close")
                && !titlebar_source.contains("text(\"Projects\")");
            top_chrome_uses_group_gap = titlebar_source.contains("TitlebarActionCluster::view")
                && titlebar_source.contains("Metrics::CONTROL_GROUP_GAP");
            let collapsed_sidebar_source =
                function_source(&source, "collapsed_sidebar", "project_overlay_panel")
                    .unwrap_or_default();
            collapsed_project_list_defers_width = collapsed_sidebar_source
                .contains("scrollable(projects)")
                && !collapsed_sidebar_source.contains(".width(Metrics::RAIL_COLLAPSED)");
            app_uses_project_rail_reveal_controller = source
                .contains("project_rail_reveal: ProjectRailRevealState")
                && source.contains("Message::ProjectRailTriggerEntered")
                && source.contains("Message::ProjectRailTriggerExited")
                && source.contains("Message::ProjectRailEntered")
                && source.contains("Message::ProjectRailExited")
                && source.contains("Message::ProjectRailRevealTick")
                && source.contains("suppress_until_trigger_exit")
                && source.contains("project_rail_can_pin")
                && titlebar_source.contains("project_rail_pinned,")
                && titlebar_source.contains("motion.project_toggle.value()")
                && !titlebar_source.contains("project_rail_reveal");
            let project_switch_source = source_between(
                &source,
                "Message::ProjectSelected",
                "Message::ProjectCloseConfirmed",
            )
            .unwrap_or_default();
            let window_unfocused_source =
                source_between(&source, "Message::WindowUnfocused", "Message::CaptureTick")
                    .unwrap_or_default();
            app_resets_hover_reveal_on_context_teardown = project_switch_source
                .contains("dismiss_projects_overlay")
                && project_switch_source.contains("dismiss_inspector_utility")
                && window_unfocused_source.contains("dismiss_projects_overlay")
                && window_unfocused_source.contains("dismiss_inspector_utility");
            let files_view_source =
                function_source(&source, "files_primary_view", "files_utility_view")
                    .unwrap_or_default();
            let git_view_source =
                function_source(&source, "git_primary_workspace_view", "git_primary_view")
                    .unwrap_or_default();
            let inspector_mode_source = function_source(
                &app_panes_source,
                "inspector_mode_control",
                "files_primary_view",
            )
            .unwrap_or_default();
            app_uses_pane_header_contribution = top_chrome_slots_source
                .contains("region_plan.top_edge_panes()")
                && top_chrome_slots_source.contains("TopEdgePaneHeader")
                && top_chrome_slots_source.contains("pane.bounds.width")
                && top_chrome_slots_source.contains("WorkbenchHeader::view_pane_actions")
                && source.contains("ReviewContext::view");
            app_enumerates_general_workspaces = source
                .contains("for (workspace, terminal) in project.general_workspaces()")
                && source.contains("fn resize_visible_general_workspaces")
                && source.contains(".general_workspaces()")
                && source.contains("resolved_primary_pane_scope")
                && source.contains("resolved_terminal_tab_scope");
            app_projects_top_edge_panes = top_chrome_slots_source
                .contains("region_plan.top_edge_panes()")
                && top_chrome_slots_source.contains("pane_headers")
                && top_chrome_slots_source.contains("pane_id: pane.pane_id")
                && top_chrome_slots_source.contains("width: pane.bounds.width");
            let workspace_state_source =
                function_source(&source, "workspace_state", "persist_now").unwrap_or_default();
            app_confines_primary_terminal_compatibility =
                source.matches("PrimaryPanePersistenceAdapter").count()
                    == workspace_state_source
                        .matches("PrimaryPanePersistenceAdapter")
                        .count()
                    && workspace_state_source.contains("PrimaryPanePersistenceAdapter");
            app_has_no_duplicate_inspector_headers = !files_view_source
                .contains("ContentTab::view")
                && !files_view_source.contains("content_tab_bar")
                && !git_view_source.contains("ContentHeader")
                && !git_view_source.contains("content_tab_bar")
                && !source.contains("ContentHeader::view");
            let mode_position = top_chrome_actions_source.find("inspector_action_items.push(mode)");
            let utility_position =
                top_chrome_actions_source.find("inspector_action_items.push(utility)");
            let visibility_position =
                top_chrome_actions_source.find("inspector_action_items.push(inspector_visibility)");
            app_uses_stable_inspector_action_order = matches!(
                (mode_position, utility_position, visibility_position),
                (Some(mode), Some(utility), Some(visibility))
                    if mode < visibility && visibility < utility
            ) && inspector_mode_source
                .contains("InspectorFeatureSwitcher::view")
                && !inspector_mode_source.contains("git_root")
                && top_chrome_actions_source.contains("utility_visible,")
                && top_chrome_actions_source.contains("motion.utility_toggle.value()");
            app_uses_shared_expanded_rail_width = source
                .contains("ShellLayout::expanded_project_rail_width(")
                && source.contains("self.config.project_rail_width_px")
                && source.contains("Message::ProjectRailWidthChanged")
                && source.contains("\"Expanded project rail width\"");
            if source.contains("controls::segment(") {
                errors.push(
                    "app.rs: raw segment composition; use SegmentedControl or InspectorModeControl"
                        .to_owned(),
                );
            }
            if source.contains("footer_button(\"Preferences\"") {
                errors.push(
                    "app.rs: Preferences belongs to ProjectRailFooter, not the global footer"
                        .to_owned(),
                );
            }
            if source.contains("launcher(") {
                errors.push("app.rs: visible launcher composition is prohibited".to_owned());
            }
            if source.contains("Icon::Wrap") {
                errors.push(
                    "app.rs: Wrap belongs to the shared Preferences setting, not canvas chrome"
                        .to_owned(),
                );
            }
            for superseded in [
                "compact_project_switcher",
                "ProjectIdentityPresentation",
                "ProjectRailPresentation::Overlay",
                "ProjectRailReveal::Latched",
                "ProjectRailInteracted",
            ] {
                if source.contains(superseded) {
                    errors.push(format!(
                        "app.rs: superseded Layer 1 composition `{superseded}` is prohibited"
                    ));
                }
            }
        } else if relative == Path::new("ui/workspace_grid.rs") {
            workspace_grid_owns_stable_pane_mapping = source
                .contains("layout: WorkspaceLayoutNode")
                && source.contains("fn layout_contains(")
                && source.contains("pub fn contains(")
                && source.contains("WorkspaceLayoutNode");
            workspace_grid_owns_region_and_boundary_resolution = source
                .contains("pub struct WorkspaceRegionPlan")
                && source.contains("pub struct PaneRegion")
                && source.contains("PaneHeaderPlacement::NativeTopEdge")
                && source.contains("PaneHeaderPlacement::Interior")
                && source.contains("StructuralBoundaryRole::WorkspaceSplit")
                && source.contains("BoundaryInteraction::Static")
                && source.contains("fn compose_node")
                && source.contains("plan.pane(*pane_id)")
                && source.contains("PaneFrame::view(")
                && source.contains("Length::Fixed(region.bounds.width)")
                && source.contains("Length::Fixed(region.bounds.height)")
                && source.contains(".spacing(0)");
        } else if relative == Path::new("ui/pane_frame.rs") {
            pane_frame_owns_pane_slots = source.contains("pub struct PaneFrameContent")
                && source.contains("pub struct PaneFrame")
                && source.contains("PaneHeaderPlacement::Interior")
                && source.contains("container(body)")
                && source.contains(".clip(true)")
                && source.contains("if let Some(status)")
                && source.contains("if let Some(local_overlay)");
        } else if relative == Path::new("ui/controls.rs") {
            let setting_row_source =
                source_between(&source, "pub fn setting_row", "pub fn setting_block")
                    .unwrap_or_default();
            preference_setting_rows_center_fixed_height_content = setting_row_source
                .contains(".height(Metrics::SETTING_ROW)")
                && setting_row_source.contains(".align_y(Alignment::Center)");
            tooltips_use_semantic_surface = source.matches("tooltip(").count()
                == source.matches("primitives::tooltip_surface(").count();
            let menu_button_source = source_between(
                &source,
                "pub fn menu_button",
                "#[derive(Clone, Copy)]\npub enum ActionKind",
            )
            .unwrap_or_default();
            shared_menu_button_contract = source.contains("pub enum MenuButtonRole")
                && source.contains("pub struct MenuButtonState")
                && menu_button_source.contains("Icon::ChevronDown")
                && menu_button_source.contains("Option<String>")
                && menu_button_source.contains("leading_ellipsize")
                && menu_button_source.contains("LineHeight::Relative(1.0)")
                && menu_button_source.matches(".height(role.height())").count() >= 2
                && menu_button_source
                    .matches(".align_x(Alignment::Center)")
                    .count()
                    == 1
                && menu_button_source
                    .matches(".align_y(Alignment::Center)")
                    .count()
                    >= 2
                && menu_button_source.contains("state.open")
                && menu_button_source.contains("state.focused")
                && menu_button_source.contains("state.enabled")
                && menu_button_source.contains("menu_button_shows_hover_label(state)")
                && menu_button_source.matches(".on_press(message)").count() == 1;
            let inspector_scope_source = source_between(
                &source,
                "pub fn inspector_scope_control",
                "pub fn menu_button",
            )
            .unwrap_or_default();
            inspector_scope_uses_menu_button = inspector_scope_source
                .contains("MenuButtonRole::Status")
                && inspector_scope_source.contains("None")
                && inspector_scope_source.contains("MenuButtonState::enabled(open)")
                && !inspector_scope_source.contains("selected_structural_button")
                && !inspector_scope_source.contains("structural_button");
            tabs_use_measured_leading_truncation = source.contains("fn measure_ux_text")
                && source.contains("fn leading_ellipsize")
                && source.contains("UnicodeSegmentation::graphemes")
                && source.contains("tooltip_label")
                && source.contains("pub fn resolved_tab_width");
            titlebar_action_cluster_uses_inline_gap =
                source.contains(".spacing(Metrics::CONTROL_INLINE_GAP)");
            let inspector_mode_source = source
                .find("impl InspectorModeControl")
                .and_then(|start| {
                    source[start..]
                        .find("pub struct InspectorFeatureSwitcher")
                        .map(|end| &source[start..start + end])
                })
                .unwrap_or_default();
            inspector_mode_uses_icon_controls = inspector_mode_source
                .contains("ExclusiveModeControl::view")
                && inspector_mode_source.matches("ExclusiveModeSpec").count() == 2
                && inspector_mode_source.contains("Icon::Code")
                && inspector_mode_source.contains("Icon::Git")
                && !inspector_mode_source.contains("selected_icon_button")
                && !inspector_mode_source.contains("SegmentedControl::view");
            inspector_mode_uses_icon_controls = inspector_mode_uses_icon_controls
                && source.contains("pub struct InspectorFeatureSwitcher")
                && source.contains("label: \"Agent Sessions\"")
                && source.contains("selected: selected_index == 2")
                && source.contains("Icon::Agent");
            let markdown_presentation_source = source
                .find("impl MarkdownPresentationControl")
                .and_then(|start| {
                    source[start..]
                        .find("pub struct TitlebarActionCluster")
                        .map(|end| &source[start..start + end])
                })
                .unwrap_or_default();
            markdown_presentation_uses_exclusive_control = markdown_presentation_source
                .contains("ExclusiveModeControl::view")
                && markdown_presentation_source
                    .matches("ExclusiveModeSpec")
                    .count()
                    == 2
                && markdown_presentation_source.contains("Icon::Code")
                && markdown_presentation_source.contains("Icon::Preview")
                && !markdown_presentation_source.contains("selected_icon_button");
            project_rail_owns_resolved_width = source.contains("container(primitives::surface(")
                && source.contains(".width(width)\n        .height(Length::Fill)");
            let rail_source = source
                .find("impl ProjectRail {")
                .and_then(|start| {
                    source[start..]
                        .find("pub fn list_row")
                        .map(|end| &source[start..start + end])
                })
                .unwrap_or_default();
            project_rail_has_no_internal_perimeter = rail_source
                .contains(".border(BorderRole::None)")
                && !rail_source.contains(".border(BorderRole::Subtle)")
                && !rail_source.contains(".border(BorderRole::Strong)");
            let header_source =
                source_between(&source, "impl ProjectRailHeader", "pub struct ProjectRail;")
                    .unwrap_or_default();
            project_rail_uses_collapsed_composition_contract = source.contains("if !collapsed")
                && source.contains("ProjectRailHeader::view(add)")
                && !source.contains("ProjectRailHeader::view(collapsed)")
                && !header_source.contains("Icon::Projects")
                && source.contains("Metrics::RAIL_COLLAPSED_INSET")
                && rail_source.contains(".align_x(Alignment::Center)")
                && source.contains("Icon::Settings")
                && source.contains("icon_button_above(Icon::Settings, \"Preferences\"")
                && source.contains("Action::Command(\"application.preferences.open\")");
        } else if relative == Path::new("ui/layout.rs") {
            layout_uses_shared_expanded_rail_width = source
                .contains("Self::expanded_project_rail_width(preferred_project_rail_width, width)")
                && source.contains("pub fn expanded_project_rail_width")
                && source.contains("Metrics::clamp_project_rail_width_px(preferred_width)")
                && !source.contains("RAIL_EXPANDED_RATIO");
            layout_reserves_no_resize_gutter = !source.contains("SPLIT_HANDLE")
                && source.contains("workbench_width - inspector_width")
                && source.contains("project_rail_width + terminal_width");
            layout_uses_shared_hover_reveal_controller = source
                .contains("pub struct HoverRevealController")
                && source.contains("pub enum HoverRevealRegion")
                && source.contains("pub enum HoverRevealTransition")
                && source.matches("hover: HoverRevealController").count() == 2
                && source.matches("hovered_regions: u8").count() == 1
                && source.matches("focused_regions: u8").count() == 1
                && source.contains("HoverRevealRegion::ContextControl")
                && source.matches("open_due: Option<Instant>").count() == 1
                && source.matches("hide_due: Option<Instant>").count() == 1
                && source.contains("let was_focused = self.focused_regions & bit != 0")
                && source.contains("if was_focused == focused")
                && !source.contains("trigger_hovered: bool")
                && !source.contains("surface_hovered: bool")
                && !source.contains("rail_hovered: bool")
                && !source.contains("utility_hovered: bool");
            let utility_resolver_source = function_source(
                &source,
                "resolve_utility_with_fraction",
                "preferred_inspector_width",
            )
            .unwrap_or_default();
            layout_preserves_constrained_utility_hover = utility_resolver_source
                .contains("let available = primary_width >= pin_threshold")
                && utility_resolver_source.contains("let dock_available")
                && utility_resolver_source.contains("let overlay_available")
                && utility_resolver_source.contains("persistently_visible && dock_available")
                && utility_resolver_source.contains("reveal.is_open() && overlay_available")
                && !utility_resolver_source.contains(
                    "!inspector_open && matches!(intent, InspectorUtilityIntent::Visible)",
                )
                && source.contains("InspectorUtilityReveal::InteractivePreview")
                && !utility_resolver_source.contains("else if persistently_visible {");
            layout_uses_stable_utility_width = utility_resolver_source
                .contains("inspector_width.unwrap_or_else")
                && utility_resolver_source.contains("Self::preferred_inspector_width")
                && utility_resolver_source.contains("preferred_inspector_fraction")
                && utility_resolver_source.contains("auto_hide_width")
                && utility_resolver_source.contains("clamp_inspector_utility_auto_hide_width_px");
        } else if relative == Path::new("ui/workbench_shell.rs") {
            shell_has_no_compatibility_composer = source
                .contains("pub struct ProjectWorkbenchSlots")
                && !source.contains("ProjectWorkbenchSlots::Compatibility")
                && !source.contains("Compatibility {");
            shell_owns_workspace_boundary = source.contains("pub struct StructuralBoundary")
                && source.contains("pub structural_boundaries: Vec<StructuralBoundary>")
                && source.contains("BoundaryInteraction::Static")
                && source.contains("BoundaryInteraction::Resize")
                && source.contains("extent: 0.0..height")
                && source.contains("Metrics::RESIZE_BOUNDARY_VISUAL")
                && source.contains("Metrics::RESIZE_BOUNDARY_HIT")
                && source.contains("pub resize_boundary: Option<Element")
                && !source.contains("pub split_handle:");
            let overlay_order =
                function_source(&source, "into_z_order", "WorkbenchShellSlots").unwrap_or_default();
            let boundary = overlay_order.find("self.resize_boundary");
            let project = overlay_order.find("self.project_navigation");
            let utility = overlay_order.find("self.inspector_utility");
            let modal = overlay_order.find("self.modal");
            shell_orders_drawers_above_boundaries = matches!(
                (boundary, project, utility, modal),
                (Some(boundary), Some(project), Some(utility), Some(modal))
                    if boundary < project && project < utility && utility < modal
            );
            let foreground_order =
                function_source(&source, "into_foreground_z_order", "WorkbenchShellSlots")
                    .unwrap_or_default();
            foreground_filters_structural_overlays = foreground_order.contains("self.modal")
                && foreground_order.contains("self.notifications")
                && !foreground_order.contains("self.resize_boundary")
                && !foreground_order.contains("self.project_navigation")
                && !foreground_order.contains("self.inspector_utility")
                && !foreground_order.contains("self.anchored");
            shell_owns_top_plane_edge = source.contains("StructuralBoundaryId::TOP_PLANE")
                && source.contains("StructuralBoundaryRole::TopPlane")
                && source.contains("axis: SplitAxis::Horizontal")
                && source.contains("position: snap(top_height, backing_scale)")
                && source.contains("extent: 0.0..width");
            utility_uses_complete_vertical_extent = source
                .matches("height: (live_size.height - header_height).max(0.0)")
                .count()
                >= 2
                && source.contains("extent: top_height..height");
            inspector_status_ends_before_docked_utility =
                source.contains("plan.status.width = utility_layout.primary_width");
        } else if relative == Path::new("palette.rs") {
            palette_owns_toggle_interpolation = source.contains("pub fn animated_toggle_button")
                && source.contains("fn blend_background")
                && source.contains("fn blend_color")
                && source.contains("return control_button(theme, status)")
                && source.contains("return toggled_control_button(theme, status)");
            tabs_use_semantic_idle_tone = source.contains("SurfaceTone::TabInactive")
                && source.contains("pub fn surface_tone");
            let status_source =
                function_source(&source, "crust", "diagnostic_warning_banner").unwrap_or_default();
            status_bar_uses_authored_foreground = status_source
                .contains("chrome.status_background")
                && status_source.contains("chrome.status_foreground")
                && !source.contains("pub fn status_bar_separator(")
                && source.contains("pub fn status_text()")
                && source.contains("pub fn status_menu_button(")
                && source.contains("chrome.status_item_hover_background")
                && source.contains("chrome.status_mode_background")
                && controls_source.contains("palette::status_menu_button")
                && app_contract_source.contains("palette::status_text()");
            let warning_source =
                function_source(&source, "diagnostic_warning_banner", "panel").unwrap_or_default();
            editor_conflict_uses_diagnostic_warning_roles = warning_source
                .contains("diagnostics.warning_background")
                && warning_source.contains("diagnostics.warning_foreground")
                && app_contract_source.contains(".style(palette::diagnostic_warning_banner)");
            let drawer_source =
                function_source(&source, "drawer_surface", "elevation_shadow").unwrap_or_default();
            drawer_surface_matches_docked_surface = drawer_source
                .contains("surface(chrome.drawer_background)")
                && drawer_source.contains("chrome.drawer_foreground")
                && drawer_source.contains("chrome.drawer_border")
                && drawer_source.contains("chrome.shadow_drawer")
                && !drawer_source.contains("surface_raised")
                && !drawer_source.contains("border_strong")
                && drawer_source.contains("blur_radius: 8.0");
        } else if relative == Path::new("ui/motion.rs") {
            motion_uses_shared_normalized_value = source.contains("pub struct MotionValue")
                && source.contains("pub struct SlideMotion")
                && source.contains("pub struct ToggleMotion")
                && source.contains("progress: MotionValue")
                && source.contains("pub const SHELL_MOTION_DURATION")
                && source.contains("awaiting_first_frame: bool")
                && source.contains("if self.awaiting_first_frame")
                && source.contains("self.started_at = Some(now)")
                && !source.contains("time::every");
        } else if relative == Path::new("ui/tab_strip.rs") {
            adaptive_tab_strip_hides_scrollbars = source.contains("pub struct AdaptiveTabBarPlan")
                && source.contains("pub struct AdaptiveTabStrip")
                && source.contains("scrollable::Scrollbar::hidden()")
                && source.contains("AnchoredPopover::new")
                && source.contains("Metrics::TAB_STRIP_LEADING_INSET")
                && source.contains("Metrics::TAB_NAVIGATOR_SLOT");
            tabs_use_width_aware_overflow = source.contains("controls::resolved_tab_width")
                && source.contains("Metrics::TAB_GAP")
                && source.contains("available_width: f32")
                && source.contains("AdaptiveTabBarPlan::resolve(available_width")
                && !source.contains("tab_count as f32 *");
            adaptive_tab_bar_owns_trailing_cluster = source
                .contains("pub struct TabBarTrailingClusterPlan")
                && source.contains("primary_action_slot: Option<Rectangle>")
                && source.contains("navigator_slot: Rectangle")
                && source.contains("has_primary_action: bool")
                && source.contains("PaneTabStripAction::Add")
                && source.contains("PaneTabStripAction::ToggleNavigator")
                && source.contains("Metrics::TAB_GAP")
                && !source.contains("if plan.overflow");
            tab_navigators_group_live_kinds_and_provider_actions = source
                .contains("TabNavigator::menu")
                && source.contains("\"Shells\"")
                && source.contains("\"Files\"")
                && source.contains("\"Agent sessions\"")
                && source.contains("\"No agent sessions open\"")
                && source.contains("\"New Agent session\"")
                && source.contains("PaneTabKind::Agent")
                && source.contains("PaneTabStripAction::NewAgent");
            pane_navigator_compacts_shell_paths = source.contains("pub navigator_label: String")
                && source.contains("label: tab.navigator_label.clone()")
                && app_contract_source
                    .contains("navigator_label: compact_path(&tab.working_directory)");
            terminal_tab_view_uses_title_resolver = terminal_tab_view_uses_title_resolver
                || (app_contract_source.contains("fn pane_tab_presentations")
                    && app_contract_source.contains("tab.display_title()")
                    && app_contract_source.contains("tab.title_tooltip()"));
            app_uses_anchored_tab_navigators = app_uses_anchored_tab_navigators
                && source.contains("AnchoredPopover::new")
                && source.contains("\"Shells\"")
                && source.contains("\"Agent sessions\"");
            terminal_tab_strip_uses_scoped_actions = source.contains("pub enum PaneTabStripAction")
                && source.contains("pub fn pane_actions")
                && source.contains("scope: PaneWorkspaceScope")
                && !source.contains("use crate::app::Message")
                && !source.contains("pub fn terminal<");
        } else if relative == Path::new("fixture.rs") {
            fixture_does_not_duplicate_terminal_ui = !source.contains("WorkbenchHeader")
                && !source.contains("TerminalCanvas")
                && !source.contains("status_bar_cell");
            fixture_does_not_duplicate_inspector_ui = !source.contains("InspectorModeControl")
                && !source.contains("files_primary_view")
                && !source.contains("git_primary_workspace_view")
                && !source.contains("inspector_utility_content");
            fixture_uses_production_mouse_probe = source.contains("TerminalMouseProtocol")
                && source.contains("root.join(\".mouse-probe\")")
                && source.contains("write_mouse_probe(root)?")
                && source.contains("?1003h")
                && source.contains("?1006h");
            fixture_has_terminal_performance_candidate = source.contains("TerminalPerformance")
                && source.contains("\"terminal-performance\"")
                && source.contains("write_performance_probe")
                && source.contains(".performance-probe");
            fixture_has_terminal_tui_compatibility_candidate = source
                .contains("TerminalTuiCompatibility")
                && source.contains("\"terminal-tui-compatibility\"")
                && source.contains("write_terminal_tui_compatibility_probe")
                && source.contains(".terminal-tui-compatibility")
                && source.contains("terminal-tui-compatibility-report.json");
            fixture_has_zsh_history_continuity_candidate = source
                .contains("ZshCommandHistoryContinuity")
                && source.contains("\"zsh-command-history-continuity\"")
                && source.contains("zsh-command-history-continuity-report.json")
                && source.contains("isolated-and-reused-across-two-launches")
                && source.contains("no command text")
                && !source.contains("\"commands\":")
                && !source.contains("\"terminal_output\":");
            fixture_has_inspector_context_candidate = source.contains("InspectorContextFollowing")
                && source.contains("\"inspector-context-following\"")
                && source.contains("is_inspector_context_following_candidate");
            fixture_uses_production_heterogeneous_harness = source
                .contains("HeterogeneousPaneTabs")
                && source.contains("\"heterogeneous-pane-tabs\"")
                && source.contains("is_heterogeneous_pane_tabs_candidate")
                && source.contains("EmptyPaneLifecycle")
                && source.contains("\"empty-pane-lifecycle\"")
                && source.contains("is_empty_pane_lifecycle_candidate");
            fixture_has_isolated_agent_sessions_candidate = source.contains("AgentSessions")
                && source.contains("\"agent-sessions\"")
                && source.contains("is_agent_sessions_candidate")
                && !source.contains("agent_sessions_primary_view")
                && !source.contains("agent_sessions_utility_view");
        } else if relative == Path::new("app/views/panes.rs") {
            empty_pane_view_is_production_owned = source.contains("No tabs open")
                && source.contains("New Terminal")
                && source.contains("Quick Open")
                && source.contains("Drag a tab here")
                && source.contains("Message::CommandRequested(CommandRequest")
                && source.contains("CommandId(\"pane.terminal.new\")")
                && source.contains("CommandId(\"files.quick-open\")")
                && source.contains("focus_kind: CommandFocusKind::Pane")
                && !source.contains("TerminalTab::spawn");
        } else if relative == Path::new("ui/interactive_item.rs") {
            tabs_use_semantic_idle_tone = tabs_use_semantic_idle_tone
                && source.contains("self.contract.idle_tone")
                && source.contains("palette::surface_tone");
        } else if relative == Path::new("ui/primitives.rs") {
            let header_source = source
                .find("pub fn project_rail_header")
                .and_then(|start| {
                    source[start..]
                        .find("pub fn pane_tab_bar")
                        .map(|end| &source[start..start + end])
                })
                .unwrap_or_default();
            project_rail_header_has_no_separator = !header_source.contains("structural_separator")
                && !header_source.contains("BorderRole::Subtle")
                && !header_source.contains("BorderRole::Strong");
            let tooltip =
                source_between(&source, "pub fn tooltip_surface", "pub fn centered_group")
                    .unwrap_or_default();
            tooltips_use_semantic_surface = tooltips_use_semantic_surface
                && tooltip.contains(".tone(SurfaceTone::Tooltip)")
                && tooltip.contains(".border(BorderRole::Subtle)")
                && tooltip.contains(".radius(RadiusRole::Overlay)")
                && tooltip.contains(".elevation(ElevationRole::Tooltip)")
                && tooltip.contains(".padding(PaddingRole::Tooltip)")
                && tooltip.contains("palette::chrome().tooltip_foreground");
        } else if relative == Path::new("persistence.rs") {
            persistence_uses_configured_project_rail_width = source
                .contains("pub project_rail_width_px: f32")
                && source.contains("Metrics::PROJECT_RAIL_WIDTH_DEFAULT")
                && source.contains("Metrics::clamp_project_rail_width_px");
            persistence_has_additive_window_state = source
                .contains("pub window: PersistedWindowState")
                && source.contains("#[serde(default)]")
                && source.contains("pub struct PersistedWindowState")
                && source.contains("normal_position: Option<LogicalPoint>")
                && source.contains("pub fn validated");
            persistence_has_mouse_bypass_policy = source
                .contains("pub enum TerminalMouseBypassModifier")
                && source
                    .contains("pub terminal_mouse_bypass_modifier: TerminalMouseBypassModifier")
                && source
                    .contains("terminal_mouse_bypass_modifier: TerminalMouseBypassModifier::Shift");
            persistence_has_additive_inspector_context = source
                .contains("pub inspector_context: PersistedInspectorContext")
                && source.contains("pub struct PersistedInspectorContext")
                && source.contains("pub source: InspectorScopeSource")
                && source.contains("pub browse_contexts: Vec<PersistedFilesContext>")
                && source.contains("pub repository_contexts: Vec<PersistedGitContext>")
                && source.contains("#[serde(default)]");
            agent_sessions_presentation_is_persisted = source
                .contains("pub struct PersistedAgentSessionsPresentation")
                && source.contains("pub agent_sessions: PersistedAgentSessionsPresentation")
                && source.contains("pub query: String")
                && source.contains("pub selected_session: Option<AgentSessionKey>")
                && source.contains("pub expanded_providers: Vec<AgentProviderId>");
            if source.contains("iced::widget::pane_grid") || source.contains("pane_grid::Pane") {
                errors.push(
                    "persistence.rs: persist stable workspace identities, never Iced pane handles"
                        .to_owned(),
                );
            }
        } else if relative == Path::new("files.rs") {
            file_index_metadata_is_cached = source.contains("dominant_language: Option<ProjectLanguage>")
                && source.contains("language_counts: HashMap<ProjectLanguage, usize>")
                && source.contains("dominant_language_from_counts(&self.language_counts)")
                && source.contains("pub fn dominant_language(&self) -> Option<ProjectLanguage> {\n        self.dominant_language")
                && source.contains("search_entries: std::sync::Arc<Vec<FileEntry>>")
                && !source_between(&source, "pub struct FileIndex {", "\n}")
                    .unwrap_or_default()
                    .contains("pub entries: Vec<FileEntry>");
            file_index_visibility_is_cached = source.contains("visible_entries: Vec<FileEntry>")
                && source.contains("pub fn visible(&self) -> impl Iterator<Item = &FileEntry>")
                && source.contains("fn refresh_visible_entries")
                && source.contains("pub fn set_visible_query")
                && source.contains("pub fn set_view_state");
            file_watcher_filters_ignored_traffic = source.contains("struct WatchFilter")
                && source.contains("GitignoreBuilder::new")
                && source.contains("fn home_churn_name(")
                && source.contains("filter.relevant(folder, true)")
                && source.contains("sender.try_send(())");
            files_state_owns_only_editor_view_ids = source
                .contains("pub shared_editor_views: Vec<EditorViewId>")
                && source.contains("pub active_shared_editor_view: Option<EditorViewId>")
                && source.contains("pub pending_shared_editor_close: Option<EditorViewId>")
                && !source.contains("pub struct EditorBuffer")
                && !source.contains("pub active_buffer:")
                && !source.contains("pub pending_close:");
        } else if relative == Path::new("terminal_canvas.rs") {
            let production_source = source
                .split("#[cfg(test)]")
                .next()
                .unwrap_or(source.as_str());
            terminal_rows_are_clipped = contains_method_call(&syntax, "with_clip");
            terminal_canvas_has_no_protocol_encoding = !production_source.contains("encode_mouse")
                && !production_source.contains("TerminalMouseEncoding")
                && !production_source.contains("\\x1b[<");
            terminal_canvas_has_no_application_protocol_state = [
                "KittyKeyboardFlags",
                "KeyboardProtocolStack",
                "TerminalProtocolState",
                "safe_hyperlink_uri",
                "modifyOtherKeys",
                "\\x1b[?2026",
            ]
            .iter()
            .all(|forbidden| !production_source.contains(forbidden));
            terminal_canvas_bridges_initial_drag_motion = source
                .contains("pressed_button: Option<TerminalMouseButton>")
                && source.contains("state.pressed_button = Some(button)")
                && source.contains("state.pressed_button.is_some()");
            terminal_canvas_is_generation_driven = source.contains("struct TerminalRenderState")
                && source.contains("struct TerminalVisualKey")
                && source.contains("background_cache: canvas::Cache")
                && source.contains("text_cache: canvas::Cache")
                && source.contains("record_scene_build()")
                && source.contains("record_base_geometry_build()");
            terminal_render_is_generation_driven =
                terminal_render_is_generation_driven && terminal_canvas_is_generation_driven;
        } else if relative == Path::new("macos_window.rs") {
            native_window_clamps_restored_frame = source.contains("constrain_to_active_screen")
                && source.contains("constrainFrameRect_toScreen")
                && source.contains("NSWindowDidExitFullScreenNotification");
            native_window_disables_automatic_titlebar_drag = source
                .contains("UltraTerminalNonDraggableWinitView")
                && source.contains("mouseDownCanMoveWindow")
                && source.contains("disable_automatic_titlebar_drag(content_view)?")
                && source.contains("AnyObject::set_class(content_view, subclass)");
        } else if relative == Path::new("ui/focus.rs") {
            focus_uses_exact_inspector_scope = source
                .contains("dispatch_inspector_scope: Option<InspectorWorkspaceScope>")
                && source.contains("inspector_instance_id: Option<InspectorInstanceId>")
                && source.contains("pub fn set_inspector")
                && source.contains("pub fn capture_inspector");
            focus_uses_exact_editor_scope = source.contains("editor_view_id: Option<EditorViewId>")
                && source.contains("pub fn set_editor")
                && source.contains("pub fn editor_scope");
        } else if relative == Path::new("documents.rs") {
            document_store_owns_shared_editor_state = source
                .contains("pub struct EditorDocument {")
                && source.contains("pub struct DocumentStore {")
                && source.contains("pub struct EditorViewState {")
                && source.contains("pub struct EditorViewRegistry {")
                && source.contains("history: CommandHistory")
                && source.contains("pub fn update_view(")
                && source.contains("pub fn synchronize_document(");
        } else if relative == Path::new("workspace.rs") {
            terminal_titles_use_activity_resolver = terminal_titles_use_activity_resolver
                && source.contains("pub struct TerminalTabActivity")
                && source.contains("pub struct CommandLabel")
                && source.contains("pub fn display_title")
                && source.contains("running_command")
                && source.contains("last_command")
                && source.contains("compact_terminal_path");
            let project_impl =
                source_between(&source, "impl Project {", "#[cfg(test)]").unwrap_or_default();
            project_has_no_terminal_mutators = !project_impl.contains("pub fn add_tab(")
                && !project_impl.contains("pub fn add_tab_at(")
                && !project_impl.contains("pub fn close_tab(")
                && !project_impl.contains("pub fn select_tab(");
            terminal_workspace_owns_view_state = source.contains("pub struct PaneWorkspace {")
                && source.contains("pub active_tab_id: Option<WorkspaceTabId>")
                && source.contains("pub presentation: PaneWorkspacePresentation")
                && source.contains("pub struct TerminalTabViewState {")
                && source.contains("pub selection: Option<TerminalSelection>")
                && source.contains("pub last_geometry: Option<TerminalGeometry>")
                && source.contains("pub view: TerminalTabViewState");
            terminal_workspace_owns_mouse_capture = source
                .contains("pub struct ScopedTerminalMouseEvent")
                && source.contains("pub pointer_capture: Option<TerminalPointerCapture>")
                && source.contains("pub struct TerminalPointerCapture")
                && source.contains("pub kind: TerminalPointerCaptureKind");
            terminal_motion_is_coalesced = terminal_motion_is_coalesced
                && source.contains("pending_application_motion: Option<TerminalMouseEvent>")
                && source.contains("last_application_motion: Option<TerminalMouseEvent>")
                && source.contains("queue_application_motion")
                && source.contains("reset_application_motion");
            workspace_has_terminal_persistence_adapter = source
                .contains("pub struct PrimaryPanePersistenceAdapter")
                && source.contains("PrimaryPanePersistenceAdapter::restore(");
            workspace_has_heterogeneous_pane_model = source
                .contains("pub struct WorkspaceTabEntry")
                && source.contains("pub enum WorkspaceTab")
                && source.contains("Terminal(TerminalTab)")
                && source.contains("Editor(EditorViewId)")
                && source.contains("pub struct PaneWorkspace")
                && source.contains("General(PaneWorkspace)");
            workspace_has_no_terminal_parent_aliases = !source
                .contains("pub type TerminalWorkspace")
                && !source.contains("pub type TerminalWorkspaceScope")
                && !source.contains("pub type TerminalWorkspaceMessage")
                && !source.contains("pub fn terminal_at(")
                && !source.contains("pub fn terminal_workspaces(");
            let transfer_source =
                function_source(&source, "transfer_tab", "split_general_pane").unwrap_or_default();
            let split_source =
                function_source(&source, "split_general_pane", "open_editor_in_pane")
                    .unwrap_or_default();
            workbench_owns_atomic_tab_transfer = transfer_source.contains("TabTransferRequest")
                && transfer_source.contains("remove_workspace_tab")
                && transfer_source.contains("insert_workspace_tab")
                && !transfer_source.contains("TerminalTab::spawn")
                && split_source.contains("split_layout_leaf")
                && split_source.contains("WorkspacePane::General");
            general_pane_invariants_are_enforced = source
                .contains("None if workspace.tabs.is_empty()")
                && source.contains("nonempty general pane has no active tab")
                && source.contains("EmptySourceDisposition::Preserve")
                && source.contains("EmptySourceDisposition::Collapse")
                && !source.contains("tab transfer would empty the source pane")
                && !source.contains("a project workbench requires at least one terminal session")
                && !source.contains("every general pane must retain at least one tab");
            inspector_workspace_owns_pane_local_state = source
                .contains("pub struct InspectorWorkspace {")
                && source.contains("pub mode: InspectorMode")
                && source.contains("pub utility_intent: InspectorUtilityIntent")
                && source.contains("pub presentation: InspectorWorkspacePresentation")
                && source.contains("pub files: FilesState")
                && source.contains("pub git: GitWorkspaceState")
                && source.contains("pub struct InspectorPanePlacement {")
                && source.contains("inspector_placement: InspectorPanePlacement");
            inspector_workbench_is_singleton = source
                .contains("supports exactly one Inspector pane")
                && source.contains("requires exactly one Inspector workspace")
                && source.contains("if self.inspector_workspaces().count() != 1");
            workspace_separates_project_and_inspector_context = source
                .contains("pub struct ProjectRootRuntime {")
                && source.contains("pub struct InspectorContextRuntime {")
                && source.contains("pub inspector_context: InspectorContextRuntimeState")
                && source.contains("pub context: InspectorContextState")
                && source.contains("pub struct ContextCache<K, V>")
                && source.contains("Self::new(16)");
            let context_apply_source = function_source(
                &source,
                "apply_inspector_context_runtime",
                "reject_inspector_context_runtime",
            )
            .unwrap_or_default();
            inspector_context_preserves_documents = context_apply_source
                .contains("requested_inspector_context_generation")
                && context_apply_source.contains("browse_states")
                && context_apply_source.contains("repository_states")
                && !context_apply_source.contains("buffers.retain")
                && !context_apply_source.contains("buffers.clear");
            workspace_has_inspector_persistence_adapter = source
                .contains("pub struct PrimaryInspectorPersistenceAdapter")
                && source.contains("PrimaryInspectorPersistenceAdapter::restore_placement(");
            workspace_owns_shared_editor_registries = source
                .contains("pub documents: DocumentStore")
                && source.contains("pub editor_views: EditorViewRegistry")
                && source.contains("pub fn open_editor_path(")
                && source.contains("pub fn discard_documents_under(")
                && source.contains("pub struct PrimaryEditorPersistenceAdapter")
                && source.contains("PrimaryEditorPersistenceAdapter::restore(");
            agent_sessions_uses_singleton_inspector = source
                .contains("pub agent_sessions: AgentSessionsPresentation")
                && source.contains("pub agent_sessions: AgentSessionRegistry")
                && source.contains("AgentSessions,");
        } else if relative == Path::new("app/controllers/workbench/agent_sessions.rs") {
            agent_sessions_uses_scoped_controller = source
                .contains("scope: InspectorWorkspaceScope")
                && source.contains("refresh_agent_provider")
                && source.contains("apply_agent_provider_loaded")
                && source.contains("begin_provider_refresh")
                && source.contains("apply_provider_result")
                && source.contains("live_agent_sessions")
                && source.contains("AgentSessionOpenPrepared")
                && source.contains("ensure_metadata_watchers")
                && !source.to_lowercase().contains("transcript");
        } else if relative == Path::new("app/controllers/workbench/mod.rs") {
            agent_sessions_refresh_is_provider_targeted = source
                .contains("agent_provider_refresh_interval")
                && source.contains("Message::AgentProviderRefreshTick(project_id, provider)")
                && source.contains("metadata_event_receivers")
                && !source.contains("Duration::from_secs(15)")
                && !source.contains("AgentSessionsMessage::RefreshTick");
        } else if relative == Path::new("app/subscriptions.rs") {
            agent_sessions_refresh_is_visibility_scoped = source
                .contains("self.routed_inspector().mode")
                && source.contains("InspectorMode::AgentSessions")
                && source.contains("agent_sessions_visible");
        } else if relative == Path::new("agents/mod.rs") {
            agent_sessions_refresh_lifecycle_is_per_catalog = source
                .contains("pub struct AgentRefreshPolicy")
                && source.contains("pub last_attempt: Option<Instant>")
                && source.contains("pub last_success: Option<Instant>")
                && source.contains("scheduled_followup: Option<u64>")
                && source.contains("begin_provider_refresh")
                && source.contains("Err(AgentProviderError::Transient(_))")
                && source.contains("catalog.error = None")
                && !source.contains("pub refresh_in_flight: bool")
                && !source.contains("pub metadata_dirty: bool");
        } else if relative == Path::new("agents/providers/opencode.rs") {
            opencode_refresh_avoids_metadata_watching = source
                .contains("running_interval: Duration::from_secs(2)")
                && source.contains("DISCOVERY_RETRY_DELAY")
                && source.contains("discover_sessions_with_retry")
                && source.contains("AgentProviderError::Transient(")
                && !source.contains("fn watch_roots")
                && !source.contains("watch_root:");
        }
        if source.contains("InspectorUtilityIntent::Pinned") {
            errors.push(format!(
                "{}: legacy InspectorUtilityIntent::Pinned must not remain in production composition",
                relative.display()
            ));
        }
        if relative != Path::new("bin/ui-contracts.rs")
            && (source.contains("TabOverflow") || source.contains("TAB_OVERFLOW_SLOT"))
        {
            errors.push(format!(
                "{}: tab navigation is permanent and must not use overflow-only types, messages, or metrics",
                relative.display()
            ));
        }
    }

    let core_source_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("Iced crate must have a workspace parent")
        .join("ultra-terminal-core/src");
    let core_input = fs::read_to_string(core_source_root.join("input.rs")).unwrap_or_default();
    let core_engine = fs::read_to_string(core_source_root.join("engine.rs")).unwrap_or_default();
    let core_protocol =
        fs::read_to_string(core_source_root.join("protocol.rs")).unwrap_or_default();
    let zsh_history_is_core_owned_and_shell_only = core_engine
        .contains("HISTFILE=\"$HOME/.zsh_history\"")
        && core_engine.contains("bootstrap_zdotdir.join(\".zsh_history\")")
        && core_engine.contains("builtin fc -RI")
        && core_engine.contains("setopt INC_APPEND_HISTORY")
        && core_engine.contains("-o SHARE_HISTORY")
        && core_engine.contains("-o INC_APPEND_HISTORY_TIME")
        && core_engine.contains("ShellBootstrap::create(scrollback)")
        && core_engine.contains("restore_zdotdir_script(&root, original_zdotdir)")
        && core_engine.contains("unset ZDOTDIR")
        && core_engine.contains("TerminalSpawnCommand::Program")
        && iced_sources_avoid_zsh_history_ownership;
    let terminal_application_protocols_are_core_owned = core_input
        .contains("pub enum KeyboardProtocolMode")
        && core_input.contains("pub struct KittyKeyboardFlags")
        && core_input.contains("pub enum TerminalKeyEventKind")
        && core_protocol.contains("struct TerminalProtocolState")
        && core_protocol.contains("KEYBOARD_STACK_LIMIT: usize = 32")
        && core_protocol.contains("fn private_mode_status")
        && core_protocol.contains("release_stuck_synchronized_output")
        && core_protocol.contains("struct Osc8Scanner")
        && core_protocol.contains("fn safe_hyperlink_uri")
        && core_engine.contains("TerminalInput::Focus(focused)")
        && core_engine.contains("TERM_PROGRAM\", \"UltraTerminal")
        && core_engine.contains("TERM_PROGRAM\", \"TerminalWorkspace");
    let terminal_output_wakes_are_coalesced = core_engine
        .contains("output_wake_pending: Arc<AtomicBool>")
        && core_engine.contains("fn claim_output_wake")
        && core_engine.contains("snapshot_cache: Option<Arc<TerminalSnapshot>>")
        && core_engine.contains("pub fn snapshot_shared")
        && core_engine.contains("pub fn interaction_snapshot");
    if !core_input.contains("pub fn encode_mouse")
        || !core_input.contains("pub enum TerminalMouseMode")
        || !core_input.contains("pub enum TerminalMouseEncoding")
        || !core_engine.contains("TerminalInput::Mouse(event)")
        || !core_engine.contains("screen.mouse_protocol_mode()")
        || !core_engine.contains("screen.mouse_protocol_encoding()")
    {
        errors.push(
            "terminal core: mouse protocol negotiation and byte encoding must remain owned by ultra-terminal-core"
                .to_owned(),
        );
    }
    if !zsh_history_is_core_owned_and_shell_only {
        errors.push(
            "Zsh history: defaults, startup import, and native append policy must remain in ultra-terminal-core's interactive Zsh bootstrap without entering Iced messages, fixtures, configuration, or persistence"
                .to_owned(),
        );
    }

    for required in REQUIRED_PRIMITIVES.iter().chain(REQUIRED_TYPES.iter()) {
        if !primitive_names.contains(*required) {
            errors.push(format!(
                "ui primitives: missing shared primitive `{required}`"
            ));
        }
    }
    for required in REQUIRED_ARCHITECTURE_TYPES {
        if !architecture_names.contains(*required) {
            errors.push(format!(
                "architecture: missing required ownership type `{required}`"
            ));
        }
    }
    if !app_uses_layout_resolver {
        errors.push("app.rs: top-level composition must call ShellLayout::resolve".to_owned());
    }
    if !app_uses_live_frame_geometry || !app_visual_geometry_ignores_reported_window_size {
        errors.push(
            "live geometry: visible shell composition must resolve WorkbenchFramePlan from Iced responsive bounds and must not read event-reported window size"
                .to_owned(),
        );
    }
    if !app_uses_window_state_sampling
        || !app_closes_after_geometry_sampling
        || !persistence_has_additive_window_state
        || !native_window_clamps_restored_frame
    {
        errors.push(
            "window state: restore normal bounds additively, sample native geometry outside visual layout, clamp restored macOS frames, and persist before close"
                .to_owned(),
        );
    }
    if !native_window_disables_automatic_titlebar_drag {
        errors.push(
            "native window interaction: the AppKit content view must veto automatic titlebar dragging so Iced tabs own press-drag-release gestures"
                .to_owned(),
        );
    }
    if !app_uses_utility_resolver {
        errors.push(
            "app.rs: Inspector utilities must use the configured ShellLayout utility resolver"
                .to_owned(),
        );
    }
    if !app_uses_workbench_header {
        errors
            .push("app.rs: terminal chrome must use WorkbenchHeader::view_pane_actions".to_owned());
    }
    if !app_uses_scoped_terminal_routing
        || !terminal_subscriptions_use_stable_runtime
        || !terminal_rendering_uses_grid_pane
        || !app_has_no_terminal_view_state
        || !project_has_no_terminal_mutators
        || !terminal_workspace_owns_view_state
        || !app_keeps_terminal_persistence_adapter_out_of_runtime
        || !workspace_has_terminal_persistence_adapter
        || !terminal_tab_strip_uses_scoped_actions
        || !app_enumerates_general_workspaces
        || !app_projects_top_edge_panes
        || !app_confines_primary_terminal_compatibility
        || !fixture_does_not_duplicate_terminal_ui
        || !workspace_has_heterogeneous_pane_model
        || !workspace_has_no_terminal_parent_aliases
        || !workbench_owns_atomic_tab_transfer
        || !general_pane_invariants_are_enforced
        || !empty_pane_view_is_production_owned
        || !fixture_uses_production_heterogeneous_harness
    {
        errors.push(format!(
            "pane ownership: scoped_routing={app_uses_scoped_terminal_routing}, \
             subscriptions={terminal_subscriptions_use_stable_runtime}, \
             grid_rendering={terminal_rendering_uses_grid_pane}, \
             no_app_view_state={app_has_no_terminal_view_state}, \
             no_project_mutators={project_has_no_terminal_mutators}, \
             pane_view_state={terminal_workspace_owns_view_state}, \
             adapter_runtime_boundary={app_keeps_terminal_persistence_adapter_out_of_runtime}, \
             adapter_model={workspace_has_terminal_persistence_adapter}, \
             tab_actions={terminal_tab_strip_uses_scoped_actions}, \
             enumeration={app_enumerates_general_workspaces}, \
             top_edge={app_projects_top_edge_panes}, \
             adapter_confined={app_confines_primary_terminal_compatibility}, \
             no_fixture_ui={fixture_does_not_duplicate_terminal_ui}, \
             heterogeneous_model={workspace_has_heterogeneous_pane_model}, \
             no_terminal_parent_aliases={workspace_has_no_terminal_parent_aliases}, \
             atomic_transfer={workbench_owns_atomic_tab_transfer}, \
             invariants={general_pane_invariants_are_enforced}, \
             empty_pane_view={empty_pane_view_is_production_owned}, \
             production_harness={fixture_uses_production_heterogeneous_harness}"
        ));
    }
    if !inspector_workspace_owns_pane_local_state
        || !app_uses_scoped_inspector_routing
        || !inspector_rendering_uses_grid_scope
        || !app_has_no_implicit_inspector_access
        || !app_fans_out_shared_inspector_updates
        || !app_keeps_inspector_persistence_adapter_out_of_runtime
        || !workspace_has_inspector_persistence_adapter
        || !focus_uses_exact_inspector_scope
        || !fixture_does_not_duplicate_inspector_ui
    {
        errors.push(
            "Inspector ownership: InspectorWorkspace must own pane-local Files/Git presentation; rendering, focus, actions, and asynchronous completions must carry exact project/pane/instance scope; shared project services must fan out to every Inspector; only the named primary persistence adapter may bridge legacy flat sessions; fixtures may seed data but may not duplicate Inspector composition"
                .to_owned(),
        );
    }
    if !inspector_workbench_is_singleton
        || !workspace_separates_project_and_inspector_context
        || !inspector_context_preserves_documents
        || !app_routes_follow_terminal_context
        || !app_uses_inspector_scope_control
        || !inspector_scope_control_owns_leading_status_slot
        || !notifications_clear_status_bar
        || !persistence_has_additive_inspector_context
        || !fixture_has_inspector_context_candidate
    {
        errors.push(format!(
            "Inspector context: singleton={inspector_workbench_is_singleton}, \
             separated_runtime={workspace_separates_project_and_inspector_context}, \
             preserves_documents={inspector_context_preserves_documents}, \
             follow_routing={app_routes_follow_terminal_context}, \
             scope_control={app_uses_inspector_scope_control}, \
             leading_status={inspector_scope_control_owns_leading_status_slot}, \
             notification_clearance={notifications_clear_status_bar}, \
             persistence={persistence_has_additive_inspector_context}, \
             fixture={fixture_has_inspector_context_candidate}; each project must own one \
             Inspector; stable project identity must remain separate from a generation-scoped \
             browse/Git runtime; Project Root, Follow Terminal, and Custom Folder must route \
             through the shared scope control without pruning documents; persistence and the \
             production-backed candidate must cover bounded context state"
        ));
    }
    if !files_state_owns_only_editor_view_ids
        || !document_store_owns_shared_editor_state
        || !workspace_owns_shared_editor_registries
        || !app_routes_exact_editor_views
        || !focus_uses_exact_editor_scope
    {
        errors.push(format!(
            "editor ownership: files_view_ids={files_state_owns_only_editor_view_ids}, \
             document_store={document_store_owns_shared_editor_state}, \
             workspace_registries={workspace_owns_shared_editor_registries}, \
             exact_routes={app_routes_exact_editor_views}, \
             exact_focus={focus_uses_exact_editor_scope}; \
             DocumentStore must own shared content and history, EditorViewRegistry must own \
             independent view state, FilesState may store only view identities, and editor \
             routing and focus must carry exact EditorViewScope"
        ));
    }
    if !terminal_workspace_owns_mouse_capture {
        errors.push(
            "terminal mouse: TerminalTabViewState must own pointer capture and scoped mouse events"
                .to_owned(),
        );
    }
    if !app_routes_scoped_terminal_mouse
        || !terminal_drag_survives_pane_activation
        || !terminal_canvas_bridges_initial_drag_motion
    {
        errors.push(
            "terminal mouse: Iced pointer events must route through exact project, pane, and tab scope; pane activation and the first layout pass must preserve drag delivery"
                .to_owned(),
        );
    }
    if !pane_activation_preserves_exact_child_focus {
        errors.push(
            "workspace focus: parent pane activation must preserve exact child focus established by a bubbling editor, terminal, Agent, or Preview press"
                .to_owned(),
        );
    }
    if !terminal_canvas_has_no_protocol_encoding {
        errors.push(
            "terminal_canvas.rs: canvas may project pointer geometry but must not encode terminal mouse protocols"
                .to_owned(),
        );
    }
    if !terminal_canvas_has_no_application_protocol_state
        || !iced_feature_state_has_no_application_protocol_state
        || !terminal_application_protocols_are_core_owned
        || !synchronized_output_has_bounded_wake
    {
        errors.push(format!(
            "terminal application protocols: core_owned={terminal_application_protocols_are_core_owned}, \
             canvas_free={terminal_canvas_has_no_application_protocol_state}, \
             feature_state_free={iced_feature_state_has_no_application_protocol_state}; keyboard negotiation, \
             synchronized_wake={synchronized_output_has_bounded_wake}; terminal queries, synchronized output, \
             mouse encoding, and hyperlink policy must remain in ultra-terminal-core"
        ));
    }
    if !persistence_has_mouse_bypass_policy {
        errors.push(
            "persistence.rs: terminal mouse bypass must be an additive setting defaulting to Shift"
                .to_owned(),
        );
    }
    if !fixture_uses_production_mouse_probe {
        errors.push(
            "fixture.rs: terminal mouse approval must use the production terminal canvas and generated mouse probe"
                .to_owned(),
        );
    }
    if !fixture_has_terminal_tui_compatibility_candidate {
        errors.push(
            "fixture.rs: Layer 5H approval must use the production real-PTY terminal-tui-compatibility fixture and machine-readable report"
                .to_owned(),
        );
    }
    if !fixture_has_zsh_history_continuity_candidate {
        errors.push(
            "fixture.rs: Layer 5D approval must use the production real-PTY Zsh history fixture with an isolated reusable home and command-free report"
                .to_owned(),
        );
    }
    if !terminal_render_is_generation_driven
        || !terminal_output_wakes_are_coalesced
        || !terminal_mouse_policy_is_lightweight
        || !terminal_motion_is_coalesced
        || !fixture_has_terminal_performance_candidate
        || !file_index_metadata_is_cached
        || !file_index_visibility_is_cached
        || !file_watcher_filters_ignored_traffic
    {
        errors.push(format!(
            "terminal performance: rendering={terminal_render_is_generation_driven} \
             (view={terminal_view_is_generation_driven}, canvas={terminal_canvas_is_generation_driven}), \
             output_wakes={terminal_output_wakes_are_coalesced}, \
             lightweight_policy={terminal_mouse_policy_is_lightweight}, \
             motion_coalescing={terminal_motion_is_coalesced}, \
             production_probe={fixture_has_terminal_performance_candidate}, \
             file_metadata_cache={file_index_metadata_is_cached}, \
             file_visibility_cache={file_index_visibility_is_cached}, \
             ignored_watcher_filter={file_watcher_filters_ignored_traffic}"
        ));
    }
    if !app_uses_confirmation_router {
        errors.push(
            "app.rs: confirmations must route through the shared modal and dismissal system"
                .to_owned(),
        );
    }
    if !window_quit_confirms_dirty_editors_and_live_processes {
        errors.push(
            "window quit: the shared confirmation must aggregate dirty editor documents, running Agents, and live shell PTYs"
                .to_owned(),
        );
    }
    if !shared_command_registry_is_comprehensive_and_controller_owned {
        errors.push(
            "Layer 9A must keep one controller-owned typed CommandRegistry with stable IDs, hidden reasons, exact target checks, and no raw Iced messages"
                .to_owned(),
        );
    }
    if !command_surfaces_share_exact_registry_requests {
        errors.push(
            "palette, shortcuts, pane/project menus, and public feature controls must emit exact shared CommandRequest routes without persisting transient command state"
                .to_owned(),
        );
    }
    if !preferences_configuration_is_functional_and_registry_generated {
        errors.push(
            "Layer 9B Preferences must remain registry-generated and functional: schema-4 shortcuts and empty-pane movement policy, real key recording, explicit booleans, editable shell/numerics, Inspector defaults, transactional fonts/themes, and no transient state in persistence"
                .to_owned(),
        );
    }
    if !numeric_preferences_debounce_is_controller_owned {
        errors.push(
            "Layer 9B numeric Preferences drafts must debounce through a stale-safe controller generation, flush on close as one typed patch, persist silently, and remain outside CandidateConfig"
                .to_owned(),
        );
    }
    if !command_palette_keyboard_selection_owns_highlight_and_scroll {
        errors.push(
            "command palette keyboard selection must remain visually primary over pointer hover and drive scrolling from exact grouped-row geometry"
                .to_owned(),
        );
    }
    if !quick_open_keyboard_navigation_remains_modal_and_transient {
        errors.push(
            "Quick Open must revoke editor focus through the shared transfer path, observe captured modal keys, own Arrow Up/Down, Home/End, and Enter before global shortcuts, render the selected resource row, restore exact focus, and keep selection out of persistence"
                .to_owned(),
        );
    }
    if !comprehensive_command_fixture_is_production_backed {
        errors.push(
            "Layer 9A requires the production-backed comprehensive-command-surfaces fixture with Git, non-Git, conflict, Agent, and disabled contexts"
                .to_owned(),
        );
    }
    if !final_command_access_surfaces_preserve_registry_ownership {
        errors.push(
            "final command access: AppKit must project the shared registry, enqueue only stable command IDs, resolve fresh Iced-side targets, and route Quit through the shared window-close lifecycle"
                .to_owned(),
        );
    }
    if !post_0_4a_release_stabilization_preserves_shared_rows_and_exact_targets {
        errors.push(
            "post-0.4A stabilization: Files controls must stay pinned above the independently scrollable shared tree, Agent providers must reuse that expandable-row geometry without uppercase transforms, file context menus must stay registry-backed, and Project Rail actions must preserve their exact requested project"
                .to_owned(),
        );
    }
    if !git_repository_onboarding_is_guarded_and_transient {
        errors.push(
            "Git repository onboarding: discovery must be typed, initialization must target a fresh exact Inspector scope through the registry, missing repositories must remain actionable, and transient initialization state must stay out of persistence"
                .to_owned(),
        );
    }
    if !project_picker_is_bounded_transient_shell_state {
        errors.push(
            "final command access: Project Picker discovery must remain immediate-child-only, generation-guarded transient shell state while the branded header control preserves app-owned window dragging"
                .to_owned(),
        );
    }
    if !preview_native_ownership_and_safety_are_enforced {
        errors.push(
            "Preview surfaces must keep Wry/WebKit objects in the main-thread native bridge, persist only platform-neutral schema-6 state, enforce canonical local read roots and safe schemes, and retain default WebKit permission prompts"
                .to_owned(),
        );
    }
    if !agent_runtime_environment_is_application_owned {
        errors.push(
            "Agent runtime environment: login-shell resolution, executable lookup, metadata commands, and PTY launch environments must remain Agent-owned and outside Iced view state"
                .to_owned(),
        );
    }
    if !app_uses_reduced_motion {
        errors
            .push("app.rs: overlay motion must honor the system reduced-motion setting".to_owned());
    }
    if !app_uses_directional_motion {
        errors.push("app.rs: shell and utility slide-overs must use directional motion".to_owned());
    }
    if !app_uses_overlay_host {
        errors.push("app.rs: window-level overlays must route through OverlayHost".to_owned());
    }
    if !app_uses_diff_viewer {
        errors.push("app.rs: Git patches must render through the shared DiffViewer".to_owned());
    }
    if !git_review_is_status_first_and_progressive {
        errors.push(
            "git.rs: Working Tree review must load status and line statistics first, then cache per-file staged and unstaged patches"
                .to_owned(),
        );
    }
    if !git_catalog_is_progressive_and_shared {
        errors.push(
            "Git catalog: Gate 8B.0 must publish one generation-scoped 100-entry progressive catalog shared by feed and utility"
                .to_owned(),
        );
    }
    if !git_catalog_ingestion_is_budgeted {
        errors.push(
            "Git ingestion: Layer 8B.1a must use one bounded wake path and enforce per-update record and time budgets through the shared catalog"
                .to_owned(),
        );
    }
    if !git_bulk_groups_and_stats_are_semantic {
        errors.push(
            "Git bulk presentation: large sections must use stable expandable path groups, and pending or non-text changes must use semantic statistics states"
                .to_owned(),
        );
    }
    if !terminal_scroll_is_normalized_once {
        errors.push(
            "Terminal scroll: Terminal and Agent PTYs must share one persisted natural/inverted normalization before local or application mouse routing"
                .to_owned(),
        );
    }
    if !git_review_surfaces_are_virtualized {
        errors.push(
            "Git virtualization: feed, utility, and large embedded patches must compose bounded visible ranges with semantic overscan"
                .to_owned(),
        );
    }
    if !git_enrichment_is_demand_driven_and_bounded {
        errors.push(
            "Git enrichment: statistics and patches must be demand-driven with four statistic jobs and two patch jobs per repository"
                .to_owned(),
        );
    }
    if !git_utility_uses_sticky_commands_and_compact_virtual_rows {
        errors.push(
            "Git utility: repository commands and commit controls must remain sticky above a separately scrolling virtualized navigator whose rows use three fixed semantic action slots"
                .to_owned(),
        );
    }
    if !git_commit_draft_is_shared_between_compact_and_modal_surfaces {
        errors.push(
            "Git commit draft: the compact subject field and shell-owned subject/body modal must edit one Inspector-owned draft"
                .to_owned(),
        );
    }
    if !git_branch_selector_uses_anchored_searchable_menu {
        errors.push(
            "Git branch selector: branches must use the shared anchored popover, off-view fuzzy search, bounded virtual rows, and top-pinned New Branch and New Worktree actions"
                .to_owned(),
        );
    }
    if !git_repository_dialogs_use_bounded_selectors_and_fixed_status {
        errors.push(
            "Git repository dialogs: merge, deletion, and worktree choices must use bounded selectors, remote and detached states must explain disabled actions, conflicts must expose recovery, and transient status must stay in the fixed bottom slot"
                .to_owned(),
        );
    }
    if !git_uses_typed_backend_and_explicit_merge_direction {
        errors.push(
            "GIT-BACKEND-01: repository operations must cross the typed SystemGitBackend boundary, merge source and target must be explicit, and views cannot construct Git commands"
                .to_owned(),
        );
    }
    if !git_remote_sync_is_exact_bounded_and_cancellable {
        errors.push(
            "GIT-REMOTE-01/GIT-FETCH-01/GIT-TRACKING-01/GIT-PULL-02/GIT-PUSH-01/GIT-CREDENTIAL-01/GIT-NETWORK-CANCEL-01/GIT-REMOTE-REFRESH-01: remote synchronization must use exact typed identities, bounded selectors, non-pruning Fetch, fast-forward-only Pull, exact non-force Push, redacted system-owned credentials, process-tree cancellation, and one atomic reconciliation"
                .to_owned(),
        );
    }
    if !iced_image_support_is_png_only {
        errors.push(
            "DEPENDENCY-IMAGE-01: Iced image plumbing must disable default codecs and enable PNG only"
                .to_owned(),
        );
    }
    if !gate_c_editor_gestures_are_native_and_owned {
        errors.push(
            "GATE-C-EDITOR-01: editor gestures must retain native Iced click classification, Unicode class and logical-line selection, Command+Shift boundaries, clamped drag ownership, and unconditional owned release cleanup"
                .to_owned(),
        );
    }
    if !gate_c_terminal_selection_is_per_cell {
        errors.push(
            "GATE-C-TERMINAL-SELECTION-01: terminal selection must resolve per cell from terminal colors with deterministic background separation and unchanged glyph ownership"
                .to_owned(),
        );
    }
    if !schema_two_theme_roles_are_resolved_and_backward_compatible {
        errors.push(
            "THEME-SCHEMA-02: schema-2 Workbench, Editor, Chrome, Control, State, Diagnostic, VCS, and Agent roles must resolve centrally and normalize persisted custom themes"
                .to_owned(),
        );
    }
    if !ultra_themes_are_built_from_pinned_tokens_without_identity_branches {
        errors.push(
            "THEME-ULTRA-01: Ultra Dusk, Vivid and Broadcast must be built from the pinned ultra-design-tokens exports through ROLE_MAP and consumed only through resolved palettes without theme-name branches in views"
                .to_owned(),
        );
    }
    if !editor_selection_preserves_authored_theme_value {
        errors.push(
            "THEME-EDITOR-SELECTION-01: editor selection must consume its authored resolved color without a second alpha reduction"
                .to_owned(),
        );
    }
    if !product_theme_styling_ignores_iced_renderer_identity {
        errors.push(
            "THEME-RENDERER-01: product styling must use resolved Ultra Terminal palettes instead of Iced renderer-theme identity"
                .to_owned(),
        );
    }
    if !theme_color_provenance_is_tested {
        errors.push(
            "THEME-PROVENANCE-01: colour provenance (static source scan and runtime style check) and Ultra theme-rule tests must stay in place"
                .to_owned(),
        );
    }
    if !gate_c_warning_baseline_is_exact_and_classified {
        errors.push(
            "GATE-C-WARNINGS-01: compiler warnings must remain exact, categorized, replayable, and free of unclassified entries"
                .to_owned(),
        );
    }
    if !project_files_are_lazy_and_search_is_on_demand
        || !project_search_loads_off_thread
        || !project_events_are_folder_level_and_bounded
        || !scalable_project_git_metadata_is_visible_but_root_protected
        || !scalable_project_fixture_is_production_backed
        || !scalable_project_scrollbars_keep_a_usable_thumb
    {
        errors.push(format!(
            "GATE-D-FILES-01: project files must stay lazy with on-demand, budgeted search catalogs loaded off-thread, folder-level watching scoped to the active project without full-tree re-walks, browse visible Git metadata while protecting its root, keep usable scrollbar thumbs, and ship a production fixture; lazy_on_demand={project_files_are_lazy_and_search_is_on_demand}, off_thread_search={project_search_loads_off_thread}, folder_level_events={project_events_are_folder_level_and_bounded}, git_metadata_boundary={scalable_project_git_metadata_is_visible_but_root_protected}, usable_scrollbar={scalable_project_scrollbars_keep_a_usable_thumb}, fixture={scalable_project_fixture_is_production_backed}"
        ));
    }
    if !git_excludes_hosted_pull_request_ownership {
        errors.push(
            "GIT-HOST-BOUNDARY-01: Ultra Terminal must not expose hosted pull-request controls, provider wiring, GitHub CLI configuration, or hosted PR fixtures"
                .to_owned(),
        );
    }
    if !git_merge_cleanup_and_continuation_are_explicit {
        errors.push(
            "GIT-MERGE-CLEANUP-01/GIT-MERGE-CONTINUE-01: merge source cleanup must be explicit and safe-only, while conflict recovery must reconcile exact resolved paths and expose Continue Merge only after resolution"
                .to_owned(),
        );
    }
    if !git_repository_mutations_are_scoped_and_safe {
        errors.push(
            "GIT-REPOSITORY-MUTATION-01: branch, worktree, and remote writes must use exact GitMutation scopes with safe-only deletion, fast-forward Pull, and no force or git-clean paths"
                .to_owned(),
        );
    }
    if !git_status_normalizes_untracked_directories_to_leaf_files {
        errors.push(
            "git.rs: shared Git status must combine bounded NUL-delimited tracked status with bounded leaf-level untracked discovery before feed or utility projection"
                .to_owned(),
        );
    }
    if !git_refresh_is_event_driven_and_fingerprint_gated {
        errors.push(
            "Git refresh: full status scans must be event-driven and coalesced, while the recurring safety probe remains fingerprint-only"
                .to_owned(),
        );
    }
    if !git_feed_uses_one_path_section_and_shared_diff {
        errors.push(
            "Git review: the Inspector must render one stable feed section per path through the shared embedded DiffViewer and semantic responsive threshold"
                .to_owned(),
        );
    }
    if !git_feed_reserves_scrollbar_and_uses_consistent_cards {
        errors.push(
            "Git review: the feed must reserve its scrollbar lane and let one bordered card surface own clipping plus identical parent-derived corner geometry"
                .to_owned(),
        );
    }
    if !git_file_editor_action_is_explicit {
        errors.push(
            "Git review: every file card must provide a disjoint semantic action that opens or focuses the file in the shared editor"
                .to_owned(),
        );
    }
    if !git_file_actions_are_semantic_and_scoped {
        errors.push(
            "Git review: Stage/Unstage, Revert/Delete, and Open must use stable right-aligned semantic slots with fixed statistics and no pending-action restyle; Revert must restore both index and working tree"
                .to_owned(),
        );
    }
    if !git_legacy_action_is_branch_and_sync_only {
        errors.push(
            "GIT-MUTATION-01: local file, hunk, bulk, and commit operations must route through GitMutation; GitAction may retain only Layer 8B.3 branch and synchronization compatibility"
                .to_owned(),
        );
    }
    if !git_navigation_targets_feed_sections {
        errors.push(
            "Git navigation: selecting a utility file must expand and scroll to its feed section rather than implicitly opening an editor"
                .to_owned(),
        );
    }
    if !git_refresh_preserves_stable_patches {
        errors.push(
            "Git refresh: stale refresh generations must be discarded and visible patches must remain rendered until atomic replacements arrive"
                .to_owned(),
        );
    }
    if !git_mutation_presentation_is_atomic {
        errors.push(
            "Git mutation presentation: catalog, section ownership, and replacement patches must publish as one generation-scoped transaction while the prior complete projection remains visible"
                .to_owned(),
        );
    }
    if !git_diff_rows_anchor_wrapped_content {
        errors.push(
            "DiffViewer: unified and side-by-side wrapped rows must anchor line numbers and both sides to the first visual line, with real code and Markdown fixture coverage"
                .to_owned(),
        );
    }
    if !fixture_has_complete_git_review_candidate {
        errors.push(
            "fixture.rs: Layer 8A requires the production-backed git-review-feed scenario and review-matrix coverage"
                .to_owned(),
        );
    }
    if !app_uses_generated_watchers {
        errors.push(
            "app.rs: filesystem subscriptions must include ProjectId and RootGeneration".to_owned(),
        );
    }
    if !app_uses_project_rail {
        errors.push(
            "app.rs: responsive project navigation must use ProjectRail and CollapsedProjectButton"
                .to_owned(),
        );
    }
    if !app_uses_shared_tabs {
        errors.push(
            "app.rs: Inspector content navigation must use ContentTab, PaneContentNavigation, and ReviewContext primitives"
                .to_owned(),
        );
    }
    if !adaptive_tab_strip_hides_scrollbars || !app_uses_anchored_tab_navigators {
        errors.push(
            "tab strips: Terminal and Files must use hidden scrollbars and permanent runtime-anchored Tab Navigators"
                .to_owned(),
        );
    }
    if !adaptive_tab_bar_owns_trailing_cluster {
        errors.push(
            "tab strips: AdaptiveTabBarPlan must own a permanent trailing cluster with New Tab before the rightmost Tab Navigator"
                .to_owned(),
        );
    }
    if !tab_navigators_group_live_kinds_and_provider_actions {
        errors.push(
            "tab navigators: menus must group live Shell, File, and Agent tabs and route provider actions through NewAgent"
                .to_owned(),
        );
    }
    if !pane_navigator_compacts_shell_paths {
        errors.push(
            "tab navigators: shell rows must use compact single-line paths while preserving full tooltips"
                .to_owned(),
        );
    }
    if !preference_setting_rows_center_fixed_height_content {
        errors.push(
            "Preferences: fixed-height setting rows must vertically center their content"
                .to_owned(),
        );
    }
    if !status_bar_uses_authored_foreground {
        errors.push(
            "status bars: authored status background and foreground roles must be consumed together"
                .to_owned(),
        );
    }
    if !primary_actions_are_distinct_from_selected_controls {
        errors.push(
            "primary actions must use dedicated schema-2 roles rather than selected-control styling"
                .to_owned(),
        );
    }
    if !danger_actions_use_dedicated_schema_roles {
        errors.push(
            "danger actions must use dedicated schema-2 active, hover, and pressed roles rather than neutral button surfaces"
                .to_owned(),
        );
    }
    if !editor_conflict_uses_diagnostic_warning_roles {
        errors.push(
            "editor conflicts: the persistent disk-change banner must consume diagnostic warning roles"
                .to_owned(),
        );
    }
    if !editor_conflict_reload_is_destructive {
        errors.push(
            "editor conflicts: Reload Disk must use the destructive action role because it can replace local work"
                .to_owned(),
        );
    }
    if !tabs_use_measured_leading_truncation
        || !tabs_use_width_aware_overflow
        || !tabs_use_semantic_idle_tone
    {
        errors.push(
            "tab strips: tabs must use measured intrinsic widths, leading ellipsis, semantic gaps and idle tones, live-width overflow, and hidden scrollbars"
                .to_owned(),
        );
    }
    if !terminal_titles_use_activity_resolver {
        errors.push(
            "terminal tabs: visible titles must resolve through structured live activity with complete tooltips and CWD fallback"
                .to_owned(),
        );
    }
    if !terminal_tab_view_uses_title_resolver {
        errors.push(
            "terminal tabs: WorkspaceTab must receive its display label and tooltip from the shared activity resolver"
                .to_owned(),
        );
    }
    if !app_separates_utility_state {
        errors.push(
            "app.rs: Inspector utility intent, presentation, and reveal must remain separate"
                .to_owned(),
        );
    }
    if !app_projects_independent_utility
        || !app_supports_constrained_utility_hover
        || !app_cascades_utility_off_with_inspector
        || !layout_preserves_constrained_utility_hover
        || !layout_uses_stable_utility_width
        || !shell_orders_drawers_above_boundaries
        || !drawer_surface_matches_docked_surface
    {
        errors.push(
            "Inspector utility: persistent visibility must require structural docking, constrained layouts must keep the persistent toggle unavailable while preserving transient hover overlays, all presentations must share one latent Inspector-derived width, and shell projection must retain docked styling above structural boundaries"
                .to_owned(),
        );
    }
    if !app_uses_one_tab_strip_leading_inset {
        errors.push(
            "tab strips: WorkbenchShell must not add a second leading inset around Inspector navigation"
                .to_owned(),
        );
    }
    if !top_chrome_separates_window_and_tab_drag
        || !tab_drag_owns_press_through_release
        || !tab_drag_feedback_is_explicit
        || !inspector_empty_chrome_owns_window_drag
        || !inspector_editor_tabs_join_pane_drag_lifecycle
    {
        errors.push(
            "pane tab dragging: general and Inspector editor tabs must own one pointer-down through first-release lifecycle, native window movement must be limited to non-overlapping empty chrome in every top-edge pane, Inspector tabs may move only into general panes, and active drags must show a source placeholder, cursor-following preview, insertion marker, and grabbing pointer"
                .to_owned(),
        );
    }
    if !app_uses_resize_boundary
        || !app_uses_window_scoped_resize_release
        || !layout_reserves_no_resize_gutter
        || !shell_owns_workspace_boundary
    {
        errors.push(
            "resize boundaries: WorkbenchShell must own one zero-layout, full-height semantic boundary with window-scoped release"
                .to_owned(),
        );
    }
    if !foreground_filters_structural_overlays {
        errors.push(
            "foreground views: structural boundaries and shell drawers must remain below full-workbench foreground surfaces"
                .to_owned(),
        );
    }
    if !shell_owns_top_plane_edge
        || !utility_uses_complete_vertical_extent
        || !inspector_status_ends_before_docked_utility
    {
        errors.push(
            "shell edges: WorkbenchShell must own one continuous top-plane boundary, full-height utility columns, and Inspector status clipped before a docked utility"
                .to_owned(),
        );
    }
    if !app_uses_segmented_control {
        errors.push(
            "app.rs: mode selection must use SegmentedControl and InspectorModeControl".to_owned(),
        );
    }
    if !app_uses_canvas_toolbar {
        errors.push("app.rs: canvas actions must use CanvasToolbar".to_owned());
    }
    if !app_uses_document_row {
        errors.push(
            "app.rs: Files must use DocumentRow with the shared Markdown presentation mode control"
                .to_owned(),
        );
    }
    if !app_uses_shared_wrap_preference {
        errors.push(
            "app.rs: files and diffs must use the shared wrap_long_lines preference".to_owned(),
        );
    }
    if !app_uses_utility_sections {
        errors.push("app.rs: Inspector tools must use flat UtilitySection primitives".to_owned());
    }
    if !app_uses_semantic_markdown {
        errors.push("app.rs: Markdown must use the semantic editor palette settings".to_owned());
    }
    if !terminal_rows_are_clipped {
        errors.push("terminal_canvas.rs: terminal glyph drawing must clip every row".to_owned());
    }
    if !app_uses_scoped_routing {
        errors.push(
            "app.rs: pane-originated events must carry ProjectId and WorkspacePaneId scope"
                .to_owned(),
        );
    }
    if !app_guards_async_generations {
        errors.push(
            "app.rs: asynchronous project-service results must be guarded by RootGeneration"
                .to_owned(),
        );
    }
    if !app_uses_workbench_shell {
        errors.push(
            "app.rs: window-global chrome, overlays, and notifications must be owned by WorkbenchShell"
                .to_owned(),
        );
    }
    if !app_uses_pane_header_contribution {
        errors.push(
            "WorkbenchShell: top-edge pane headers must be projected in region-plan order using each pane's live width and the shared pane-header builder"
                .to_owned(),
        );
    }
    if !app_has_no_duplicate_inspector_headers {
        errors.push(
            "app.rs: Files and Git bodies must not compose subordinate content-tab or selected-diff header rows"
                .to_owned(),
        );
    }
    if !app_uses_stable_inspector_action_order {
        errors.push(
            "top chrome: Inspector actions must remain ordered Files/Git, Inspector pane, then Inspector utility"
                .to_owned(),
        );
    }
    if !inspector_mode_uses_icon_controls {
        errors.push(
            "ui/controls.rs: InspectorModeControl must use the shared exclusive icon-mode control"
                .to_owned(),
        );
    }
    if !markdown_presentation_uses_exclusive_control {
        errors.push(
            "ui/controls.rs: MarkdownPresentationControl must use the shared exclusive icon-mode control"
                .to_owned(),
        );
    }
    if !app_uses_stable_top_chrome {
        errors.push(format!(
            "app.rs: stable_top_chrome={app_uses_stable_top_chrome}; Project Rail, Open Project, \
             and Inspector must be unconditional stable-ID controls in WorkbenchShell top chrome"
        ));
    }
    if !app_uses_project_rail_reveal_controller {
        errors.push(format!(
            "app.rs: project_rail_reveal={app_uses_project_rail_reveal_controller}; project hover \
             reveal must stay transient while the stable toggle represents only pinned state"
        ));
    }
    if !layout_uses_shared_hover_reveal_controller {
        errors.push(
            "ui/layout.rs: Project Rail and Inspector Utility must share HoverRevealController lifecycle state"
                .to_owned(),
        );
    }
    if !app_uses_utility_context_keep_alive {
        errors.push(
            "app.rs: contextual Files/Git controls must participate in Inspector Utility preview keep-alive without owning persistent visibility"
                .to_owned(),
        );
    }
    if !app_resets_hover_reveal_on_context_teardown {
        errors.push(
            "app.rs: project switching and window deactivation must reset both hover-reveal surfaces"
                .to_owned(),
        );
    }
    if !project_rail_owns_resolved_width {
        errors.push(
            "ui/controls.rs: ProjectRail must constrain its outer container to the resolved rail width"
                .to_owned(),
        );
    }
    if !app_uses_shared_expanded_rail_width
        || !layout_uses_shared_expanded_rail_width
        || !persistence_uses_configured_project_rail_width
    {
        errors.push(
            "project rail: pinned and hover-preview presentations must use one persisted fixed-width setting"
                .to_owned(),
        );
    }
    if !project_rail_uses_collapsed_composition_contract || !collapsed_project_list_defers_width {
        errors.push(
            "project rail: collapsed layout must omit the duplicate header, center its shrink-wrapped project list, and share the aligned Settings footer"
                .to_owned(),
        );
    }
    if !project_rail_has_no_internal_perimeter {
        errors.push(
            "ui/controls.rs: ProjectRail must not draw a perimeter around its project list and Preferences footer"
                .to_owned(),
        );
    }
    if !project_rail_header_has_no_separator {
        errors.push(
            "ui/primitives.rs: ProjectRailHeader must rely on typography and spacing without a partial-width separator"
                .to_owned(),
        );
    }
    if !top_chrome_uses_group_gap || !titlebar_action_cluster_uses_inline_gap {
        errors.push(
            "top chrome: controls must use the shared inline gap within action groups and the shared group gap between clusters"
                .to_owned(),
        );
    }
    if !tooltips_use_semantic_surface {
        errors.push(
            "tooltips: every shared tooltip must use the shared, subtly bordered and elevated tooltip surface"
                .to_owned(),
        );
    }
    if !shared_menu_button_contract || !inspector_scope_uses_menu_button {
        errors.push(
            "menu buttons: anchored choice controls must use one shared MenuButton hit target with a fixed down-chevron, semantic open/focus state, leading label truncation, and no structural tab styling"
                .to_owned(),
        );
    }
    if !agent_sessions_uses_scoped_controller
        || !agent_sessions_uses_singleton_inspector
        || !agent_sessions_refresh_is_visibility_scoped
        || !agent_sessions_refresh_is_provider_targeted
        || !agent_sessions_refresh_lifecycle_is_per_catalog
        || !opencode_refresh_avoids_metadata_watching
        || !agent_sessions_presentation_is_persisted
        || !fixture_has_isolated_agent_sessions_candidate
    {
        errors.push(
            "Agent Sessions: discovery, presentation, provider-targeted adaptive refresh, stable per-catalog lifecycle, persistence, and fixture composition must remain scoped to the singleton Inspector and shared provider registry without transcript indexing, OpenCode metadata watching, or duplicate fixture UI"
                .to_owned(),
        );
    }
    if !agent_new_allocates_independent_identity || !agent_dashboard_resolves_open_runtime_first {
        errors.push(
            "Agent Sessions: every New launch must receive an independent provider identity, and dashboard actions must resolve an open tab's live runtime before catalog resumability"
                .to_owned(),
        );
    }
    if !agent_new_dismisses_the_originating_menu
        || !pending_agent_identity_reconciles_to_native_session
    {
        errors.push(
            "Agent Sessions: New Agent actions must dismiss the originating tab menu before launch, and provisional tabs must conservatively adopt newly discovered native session identity"
                .to_owned(),
        );
    }
    if !native_agent_metadata_supports_current_provider_shapes {
        errors.push(
            "Agent Sessions: Codex, Claude Code, and Antigravity metadata must retain launch-time identity timestamps and refresh exact bound-tab titles from native catalogs"
                .to_owned(),
        );
    }
    if !agent_subscription_identity_uses_runtime_generation {
        errors.push(
            "Agent runtime: PTY subscriptions must use an immutable runtime generation rather than mutable provider session identity"
                .to_owned(),
        );
    }
    if !paused_agent_dashboard_resumes_exact_open_tab {
        errors.push(
            "Agent Sessions: paused or exited open Agent tabs must route Resume through their exact pane and tab scope rather than exposing Focus"
                .to_owned(),
        );
    }
    if !focused_tab_uses_exact_scope_and_semantic_cue {
        errors.push(
            "pane tabs: the exact focused terminal, editor, or Agent tab must receive the shared theme-derived focus tint and accent marker without changing other selected tabs"
                .to_owned(),
        );
    }
    if !focused_pane_body_uses_exact_scope_and_semantic_surface {
        errors.push(
            "pane bodies: exact terminal, Agent, editor, and Markdown focus must use one theme-derived semantic body surface without changing content colors or geometry"
                .to_owned(),
        );
    }
    if !agent_sessions_focus_and_selection_are_independent {
        errors.push(
            "Agent Sessions: utility navigation selection and exact Agent keyboard focus must remain independent, with the main Inspector rendering the selected dashboard and repository probes staying outside view composition"
                .to_owned(),
        );
    }
    if !agent_sessions_use_shared_item_and_popover_primitives
        || !selecting_open_agent_sessions_focuses_exact_tab
    {
        errors.push(
            "Agent Sessions: utility rows must use the shared flush InteractiveListItem and leading-accent treatment, actionable rows must use embedded More menus, New Agent must list available providers through MenuButton plus the semantic anchored popover surface, and selecting an open row must focus its exact Agent tab"
                .to_owned(),
        );
    }
    if !agent_sessions_sort_by_creation_and_double_click_activates {
        errors.push(
            "Agent Sessions: provider rows must remain newest-created first regardless of focus, and double-click must activate the exact open or resumable session through the shared row primitive"
                .to_owned(),
        );
    }
    if !app_uses_frame_synchronized_motion {
        errors.push(
            "shell motion: drawers and toggle visuals must advance from one shared Iced window frame timestamp, not interval timers"
                .to_owned(),
        );
    }
    if !motion_uses_shared_normalized_value {
        errors.push(
            "ui/motion.rs: drawers and toggle visuals must share the normalized semantic motion value and 160 ms shell duration"
                .to_owned(),
        );
    }
    if !app_uses_animated_shell_toggles || !palette_owns_toggle_interpolation {
        errors.push(
            "shell toggles: Project Rail, Inspector, and Inspector Utility must use the shared semantic animated-toggle primitive and palette interpolation"
                .to_owned(),
        );
    }
    if !workspace_grid_owns_stable_pane_mapping
        || !workspace_grid_owns_region_and_boundary_resolution
        || !pane_frame_owns_pane_slots
        || !app_uses_workspace_grid_preview_harness
        || !shell_has_no_compatibility_composer
    {
        errors.push(
            "workspace grid: stable pane identities, region and boundary planning, PaneFrame slot ownership, production composition, and the native multi-pane preview must route exclusively through shared adapters without a fixed-split compatibility composer"
                .to_owned(),
        );
    }

    enforce_application_controller_contracts(&source_root, &mut errors);

    if errors.is_empty() {
        println!(
            "Iced UI contracts passed: {} shared primitives, AST policy clean.",
            REQUIRED_PRIMITIVES.len() + REQUIRED_TYPES.len()
        );
        return;
    }

    eprintln!("Iced UI contract violations:");
    for error in errors {
        eprintln!("  - {error}");
    }
    std::process::exit(1);
}

fn collect_rust_files(root: &Path, output: &mut Vec<PathBuf>) {
    let mut entries = match fs::read_dir(root) {
        Ok(entries) => entries.flatten().collect::<Vec<_>>(),
        Err(_) => return,
    };
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, output);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            output.push(path);
        }
    }
}

fn function_source<'a>(source: &'a str, start_name: &str, next_name: &str) -> Option<&'a str> {
    let start = source.find(&format!("fn {start_name}("))?;
    let end = source[start..]
        .find(&format!("fn {next_name}("))
        .map_or(source.len(), |offset| start + offset);
    Some(&source[start..end])
}

fn source_between<'a>(source: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let start = source.find(start)?;
    let end = source[start..]
        .find(end)
        .map_or(source.len(), |offset| start + offset);
    Some(&source[start..end])
}

fn enforce_application_controller_contracts(source_root: &Path, errors: &mut Vec<String>) {
    let app_path = source_root.join("app.rs");
    let app_source = fs::read_to_string(&app_path).unwrap_or_default();
    let app_line_count = app_source.lines().count();
    if app_line_count >= 2_000 {
        errors.push(format!(
            "APP-SIZE-01: app.rs has {app_line_count} lines; keep the application root below 2,000"
        ));
    }

    let app_syntax = syn::parse_file(&app_source).ok();
    let actual_app_fields = app_syntax
        .as_ref()
        .and_then(|syntax| {
            syntax.items.iter().find_map(|item| {
                let syn::Item::Struct(item) = item else {
                    return None;
                };
                (item.ident == "App").then(|| {
                    item.fields
                        .iter()
                        .filter_map(|field| field.ident.as_ref().map(ToString::to_string))
                        .collect::<BTreeSet<_>>()
                })
            })
        })
        .unwrap_or_default();
    let expected_app_fields = [
        "paths",
        "config",
        "launch_mode",
        "window",
        "shell",
        "workbench",
        "focus",
        "preferences",
        "capture",
        "design_lab",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<BTreeSet<_>>();
    if actual_app_fields != expected_app_fields {
        errors.push(format!(
            "APP-ROOT-01/APP-CONTROLLER-01: App fields must be the approved lifecycle and controller owners; found {actual_app_fields:?}"
        ));
    }

    for prohibited_handler in [
        "fn update_window_route(",
        "fn update_shell_route(",
        "fn update_workbench_route(",
        "fn handle_keyboard(",
        "fn route_terminal_mouse(",
        "fn perform_git_action(",
        "fn execute_file_operation(",
    ] {
        if app_source.contains(prohibited_handler) {
            errors.push(format!(
                "APP-ROOT-01: feature mutation handler `{prohibited_handler}` must not live in app.rs"
            ));
        }
    }

    let app_module_root = source_root.join("app");
    let messages_path = app_module_root.join("messages.rs");
    let messages_source = fs::read_to_string(&messages_path).unwrap_or_default();
    let messages_syntax = syn::parse_file(&messages_source).ok();
    let actual_root_namespaces = messages_syntax
        .as_ref()
        .and_then(|syntax| {
            syntax.items.iter().find_map(|item| {
                let syn::Item::Enum(item) = item else {
                    return None;
                };
                (item.ident == "Message").then(|| {
                    item.variants
                        .iter()
                        .map(|variant| variant.ident.to_string())
                        .collect::<BTreeSet<_>>()
                })
            })
        })
        .unwrap_or_default();
    let expected_root_namespaces = [
        "Window",
        "Shell",
        "Workbench",
        "Preferences",
        "Capture",
        "DesignLab",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<BTreeSet<_>>();
    if actual_root_namespaces != expected_root_namespaces {
        errors.push(format!(
            "APP-MESSAGE-01: root Message must expose exactly the six controller namespaces; found {actual_root_namespaces:?}"
        ));
    }

    let effects_source = fs::read_to_string(app_module_root.join("effects.rs")).unwrap_or_default();
    for required_effect in [
        "Route",
        "TransferFocus",
        "Notify",
        "PresentDialog",
        "Persist",
        "ApplySettings",
        "RefreshLayout",
        "CloseWindow",
    ] {
        if !effects_source.contains(&format!("{required_effect}("))
            && !effects_source.contains(&format!("{required_effect},"))
        {
            errors.push(format!(
                "APP-EFFECT-01: AppEffect must retain typed `{required_effect}` cross-owner routing"
            ));
        }
    }

    let mut application_sources = Vec::new();
    collect_rust_files(&app_module_root, &mut application_sources);
    application_sources.push(app_path);
    for path in &application_sources {
        let source = fs::read_to_string(path).unwrap_or_default();
        for legacy_token in [
            "LegacyMessage",
            "AppRoute::Legacy",
            "update_legacy",
            ".legacy()",
            "into_legacy",
        ] {
            if source.contains(legacy_token) {
                errors.push(format!(
                    "APP-MESSAGE-01: {} retains prohibited compatibility routing token `{legacy_token}`",
                    path.strip_prefix(source_root).unwrap_or(path).display()
                ));
            }
        }
    }

    let controllers_root = app_module_root.join("controllers");
    let mut controller_files = Vec::new();
    collect_rust_files(&controllers_root, &mut controller_files);
    for path in controller_files {
        let source = fs::read_to_string(&path).unwrap_or_default();
        if source.contains("Element<")
            || source.contains("-> Element")
            || source.contains("impl Into<Element")
        {
            errors.push(format!(
                "APP-VIEW-01: controller module {} must not compose Iced Element views",
                path.strip_prefix(source_root).unwrap_or(&path).display()
            ));
        }
    }

    let views_root = app_module_root.join("views");
    let mut view_files = Vec::new();
    collect_rust_files(&views_root, &mut view_files);
    for path in view_files {
        let source = fs::read_to_string(&path).unwrap_or_default();
        for prohibited_view_token in [
            "&mut self",
            "ControllerResult<",
            "Task<",
            "std::fs::",
            "persist_now(",
            "save_config",
            "send_terminal(",
            "perform_git_action(",
            "execute_file_operation(",
        ] {
            if source.contains(prohibited_view_token) {
                errors.push(format!(
                    "APP-VIEW-01: immutable view module {} contains prohibited state or service token `{prohibited_view_token}`",
                    path.strip_prefix(source_root).unwrap_or(&path).display()
                ));
            }
        }
        for pane_mutation in [
            "transfer_tab_collapsing_source(",
            "transfer_inspector_editor_to_general(",
            "set_split_ratio(",
            "merge_general_pane(",
            "take_general_pane(",
        ] {
            if source.contains(pane_mutation) {
                errors.push(format!(
                    "PANE-OWNERSHIP-01: immutable view {} must not mutate pane topology via `{pane_mutation}`",
                    path.strip_prefix(source_root).unwrap_or(&path).display()
                ));
            }
        }
    }

    let workbench_controller_source =
        fs::read_to_string(controllers_root.join("workbench/mod.rs")).unwrap_or_default();
    for required in [
        "enum PaneCommandRoute",
        "struct PaneSplitDrag",
        "struct PaneTabDrag",
        "struct PendingPaneClose",
    ] {
        if !workbench_controller_source.contains(required) {
            errors.push(format!(
                "PANE-OWNERSHIP-01: WorkbenchController must own `{required}`"
            ));
        }
    }
    let workspace_source = fs::read_to_string(source_root.join("workspace.rs")).unwrap_or_default();
    for required in [
        "transfer_tab_with_disposition(",
        "transfer_inspector_editor_to_general(",
        "merge_general_pane(",
        "set_split_ratio(",
        "close_general_pane_contents(",
        "tab transfer cannot cross project boundaries",
        "supports exactly one Inspector pane",
    ] {
        if !workspace_source.contains(required) {
            errors.push(format!(
                "PANE-DOMAIN-01: workspace domain must retain `{required}`"
            ));
        }
    }
    let workspace_grid_source =
        fs::read_to_string(source_root.join("ui/workspace_grid.rs")).unwrap_or_default();
    if workspace_grid_source.contains("pane_grid::")
        || workspace_grid_source.contains("iced::widget::pane_grid")
    {
        errors.push(
            "PANE-GRID-01: raw Iced pane identities must not escape WorkspaceGrid".to_owned(),
        );
    }
    let persistence_source =
        fs::read_to_string(source_root.join("persistence.rs")).unwrap_or_default();
    for transient in ["PaneTabDrag", "PaneTabDropTarget", "PaneSplitDrag"] {
        if persistence_source.contains(transient) {
            errors.push(format!(
                "PANE-PERSISTENCE-01: transient interaction state `{transient}` must not enter persistence"
            ));
        }
    }
    let shell_controller_source =
        fs::read_to_string(controllers_root.join("shell.rs")).unwrap_or_default();
    if shell_controller_source.contains("PaneCommandRoute") {
        errors.push(
            "PANE-COMMAND-01: pane command routes must not be duplicated in shell palette state"
                .to_owned(),
        );
    }

    let subscriptions_source =
        fs::read_to_string(app_module_root.join("subscriptions.rs")).unwrap_or_default();
    for owned_subscription in [
        "self.window.subscription()",
        "self.shell.subscription()",
        "self.workbench",
        "self.capture.subscription()",
    ] {
        if !subscriptions_source.contains(owned_subscription) {
            errors.push(format!(
                "APP-SUBSCRIPTION-01: subscription aggregation must retain `{owned_subscription}`"
            ));
        }
    }
}

struct ContractVisitor<'a> {
    relative: &'a Path,
    errors: &'a mut Vec<String>,
    primitive_names: &'a mut BTreeSet<String>,
    architecture_names: &'a mut BTreeSet<String>,
}

impl ContractVisitor<'_> {
    fn allowed_palette_source(&self) -> bool {
        matches!(
            self.relative.to_str(),
            Some("palette.rs" | "terminal_canvas.rs")
        )
    }

    fn allowed_control_source(&self) -> bool {
        matches!(
            self.relative.to_str(),
            Some("ui/controls.rs" | "ui/interactive_item.rs" | "ui/primitives.rs")
        )
    }

    fn allowed_contract_source(&self) -> bool {
        self.allowed_control_source()
            || matches!(
                self.relative.to_str(),
                Some(
                    "ui/layout.rs"
                        | "ui/code_surface.rs"
                        | "ui/motion.rs"
                        | "ui/workbench_shell.rs"
                        | "ui/workspace_grid.rs"
                        | "ui/pane_frame.rs"
                        | "ui/tab_strip.rs"
                )
            )
    }

    fn violation(&mut self, message: impl Into<String>) {
        self.errors
            .push(format!("{}: {}", self.relative.display(), message.into()));
    }
}

impl<'ast> Visit<'ast> for ContractVisitor<'_> {
    fn visit_expr_lit(&mut self, expression: &'ast ExprLit) {
        if is_feature_surface(self.relative)
            && let Lit::Str(value) = &expression.lit
        {
            let value = value.value().to_ascii_lowercase();
            if ["not available yet", "coming soon", "todo:"]
                .iter()
                .any(|marker| value.contains(marker))
            {
                self.violation("enabled UI must not expose placeholder content");
            }
        }
        visit::visit_expr_lit(self, expression);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let syn::Expr::Path(path) = call.func.as_ref() {
            let segments = path_segments(path);
            if !self.allowed_control_source()
                && matches!(
                    segments.last().map(String::as_str),
                    Some("button" | "text_input" | "text_editor")
                )
            {
                self.violation(format!(
                    "raw `{}` control; use ui::controls",
                    segments.last().unwrap()
                ));
            }
            if !self.allowed_palette_source()
                && segments
                    .windows(2)
                    .any(|pair| pair[0] == "Color" && pair[1].starts_with("from_"))
            {
                self.violation("raw Iced color constructor; use semantic palette roles");
            }
            if self.relative != Path::new("ui/icons.rs")
                && segments.iter().any(|segment| segment == "lucide_icons")
            {
                self.violation("Lucide glyph access must stay in ui/icons.rs");
            }
            if is_feature_surface(self.relative)
                && segments
                    .windows(2)
                    .any(|pair| pair[0] == "fs" && is_filesystem_operation(&pair[1]))
            {
                self.violation("filesystem work must run through a domain task");
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_struct(&mut self, structure: &'ast ExprStruct) {
        let segments = structure
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>();
        if !self.allowed_palette_source() && segments.last().is_some_and(|name| name == "Color") {
            self.violation("raw Iced Color literal; use semantic palette roles");
        }
        if !self.allowed_palette_source()
            && !self.allowed_control_source()
            && segments.last().is_some_and(|name| name == "Border")
        {
            self.violation("raw border styling; use BorderRole through a shared primitive");
        }
        if self.relative != Path::new("workspace.rs")
            && segments
                .last()
                .is_some_and(|name| name == "ProjectServices")
        {
            self.violation("ProjectServices construction must stay in workspace.rs");
        }
        visit::visit_expr_struct(self, structure);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        let method = call.method.to_string();
        let numeric_argument = call.args.first().and_then(numeric_literal);
        if method == "size" && numeric_argument.is_some() {
            self.violation("literal typography size; use ui::metrics::Typography");
        }
        if is_feature_surface(self.relative)
            && matches!(
                method.as_str(),
                "width" | "height" | "min_width" | "max_width" | "min_height" | "max_height"
            )
            && numeric_argument.is_some_and(|value| value > 1.0)
        {
            self.violation(format!(
                "literal `{method}` dimension; use ui::metrics::Metrics"
            ));
        }
        if is_feature_surface(self.relative)
            && !self.allowed_contract_source()
            && method == "height"
            && call.args.first().is_some_and(is_raw_structural_metric)
        {
            self.violation("raw structural row height; use StructuralRowRole");
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        if self.relative != Path::new("ui/metrics.rs")
            && ["SIDEBAR", "INSPECTOR", "FILE_TREE", "PANEL_WIDTH"]
                .iter()
                .any(|prefix| item.ident.to_string().contains(prefix))
        {
            self.violation(format!(
                "layout constant `{}` belongs in ui/metrics.rs",
                item.ident
            ));
        }
        visit::visit_item_const(self, item);
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        if self.allowed_contract_source() && matches!(function.vis, syn::Visibility::Public(_)) {
            self.primitive_names.insert(function.sig.ident.to_string());
        }
        visit::visit_item_fn(self, function);
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        self.architecture_names.insert(item.ident.to_string());
        if item.ident == "App" {
            for field in &item.fields {
                if field.ident.as_ref().is_some_and(|name| {
                    matches!(
                        name.to_string().as_str(),
                        "files"
                            | "git"
                            | "tabs"
                            | "active_tab"
                            | "pointer_capture"
                            | "inspector_mode"
                            | "inspector_intent"
                    )
                }) {
                    self.violation(
                        "App must not own pane-local terminal, Files, or Git presentation state",
                    );
                }
            }
        }
        if self.allowed_contract_source() && matches!(item.vis, syn::Visibility::Public(_)) {
            self.primitive_names.insert(item.ident.to_string());
        }
        visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        self.architecture_names.insert(item.ident.to_string());
        if self.allowed_contract_source() && matches!(item.vis, syn::Visibility::Public(_)) {
            self.primitive_names.insert(item.ident.to_string());
        }
        visit::visit_item_enum(self, item);
    }

    fn visit_type_path(&mut self, path: &'ast syn::TypePath) {
        let segments = path
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>();
        if self.relative != Path::new("ui/workspace_grid.rs")
            && segments.iter().any(|segment| segment == "PaneGrid")
        {
            self.violation("raw PaneGrid use; route through ui::WorkspaceGrid");
        }
        visit::visit_type_path(self, path);
    }
}

fn numeric_literal(expression: &Expr) -> Option<f64> {
    let Expr::Lit(literal) = expression else {
        return None;
    };
    match &literal.lit {
        Lit::Int(value) => value.base10_parse().ok(),
        Lit::Float(value) => value.base10_parse().ok(),
        _ => None,
    }
}

fn is_raw_structural_metric(expression: &Expr) -> bool {
    let Expr::Path(path) = expression else {
        return false;
    };
    let segments = path_segments(path);
    matches!(
        segments.as_slice(),
        [metrics, role]
            if metrics == "Metrics"
                && matches!(role.as_str(), "HEADER" | "CONTENT_HEADER" | "STATUS")
    )
}

fn path_segments(path: &ExprPath) -> Vec<String> {
    path.path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

fn is_feature_surface(path: &Path) -> bool {
    path == Path::new("app.rs") || path == Path::new("workbench.rs") || path.starts_with("ui")
}

fn is_filesystem_operation(name: &str) -> bool {
    matches!(
        name,
        "read"
            | "read_to_string"
            | "write"
            | "rename"
            | "remove_file"
            | "remove_dir"
            | "remove_dir_all"
            | "create_dir"
            | "create_dir_all"
            | "metadata"
    )
}

fn contains_path(file: &File, suffix: &[&str]) -> bool {
    struct Finder<'a> {
        suffix: &'a [&'a str],
        found: bool,
    }
    impl<'ast> Visit<'ast> for Finder<'_> {
        fn visit_expr_path(&mut self, path: &'ast ExprPath) {
            let segments = path_segments(path);
            if segments.len() >= self.suffix.len()
                && segments[segments.len() - self.suffix.len()..]
                    .iter()
                    .map(String::as_str)
                    .eq(self.suffix.iter().copied())
            {
                self.found = true;
            }
            visit::visit_expr_path(self, path);
        }

        fn visit_type_path(&mut self, path: &'ast syn::TypePath) {
            let segments = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>();
            if segments.len() >= self.suffix.len()
                && segments[segments.len() - self.suffix.len()..]
                    .iter()
                    .map(String::as_str)
                    .eq(self.suffix.iter().copied())
            {
                self.found = true;
            }
            visit::visit_type_path(self, path);
        }

        fn visit_macro(&mut self, mac: &'ast Macro) {
            let tokens = mac.tokens.to_string().replace(' ', "");
            let expected = self.suffix.join("::");
            if tokens.contains(&expected) {
                self.found = true;
            }
            visit::visit_macro(self, mac);
        }
    }
    let mut finder = Finder {
        suffix,
        found: false,
    };
    finder.visit_file(file);
    finder.found
}

fn contains_method_call(file: &File, expected: &str) -> bool {
    struct Finder<'a> {
        expected: &'a str,
        found: bool,
    }
    impl<'ast> Visit<'ast> for Finder<'_> {
        fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
            if call.method == self.expected {
                self.found = true;
            }
            visit::visit_expr_method_call(self, call);
        }
    }
    let mut finder = Finder {
        expected,
        found: false,
    };
    finder.visit_file(file);
    finder.found
}
