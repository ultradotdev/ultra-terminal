use std::path::PathBuf;

use iced::keyboard;
use serde::Serialize;

use crate::agents::{AgentProviderId, fuzzy_subsequence_score};
use crate::files::MarkdownPresentation;
use crate::git::GitMutationScope;
use crate::persistence::{
    CandidateConfig, ShortcutChordConfig, ShortcutModifiersConfig, ShortcutOverride,
};
use crate::preview::PreviewViewId;
use crate::ui::icons::Icon;
use crate::workspace::{
    AgentSessionTarget, AgentTabScope, EditorViewScope, InspectorMode, InspectorWorkspaceScope,
    PaneWorkspaceScope, ProjectId, WorkspaceTabId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct CommandId(pub &'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum CommandCategory {
    Application,
    Project,
    Inspector,
    Pane,
    Files,
    Agents,
    Git,
    Preview,
}

impl CommandCategory {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Application => "Application",
            Self::Project => "Project",
            Self::Inspector => "Inspector",
            Self::Pane => "Pane",
            Self::Files => "Files",
            Self::Agents => "Agents",
            Self::Git => "Git",
            Self::Preview => "Preview",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CommandOwner {
    Shell,
    Project,
    Inspector,
    Workbench,
    Files,
    Agents,
    Git,
    Preview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandVisibility {
    Palette,
    Hidden(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum NativeMenu {
    Application,
    File,
    Edit,
    View,
    Terminal,
    Editor,
    Agent,
    SourceControl,
    Preview,
    Window,
    Help,
}

impl NativeMenu {
    pub(crate) const ALL: [Self; 11] = [
        Self::Application,
        Self::File,
        Self::Edit,
        Self::View,
        Self::Terminal,
        Self::Editor,
        Self::Agent,
        Self::SourceControl,
        Self::Preview,
        Self::Window,
        Self::Help,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Application => crate::product::NAME,
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Terminal => "Terminal",
            Self::Editor => "Editor",
            Self::Agent => "Agent",
            Self::SourceControl => "Source Control",
            Self::Preview => "Preview",
            Self::Window => "Window",
            Self::Help => "Help",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NativeMenuPlacement {
    pub menu: NativeMenu,
    pub submenu: Option<&'static str>,
    pub section: u8,
    pub order: u16,
    pub label: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeMenuVisibility {
    Placed(NativeMenuPlacement),
    Hidden(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeCheckProjection {
    None,
    ProjectRail,
    Inspector,
    InspectorUtility,
    InspectorMode(InspectorMode),
    Markdown(MarkdownPresentation),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NativeMenuProjection {
    pub menus: Vec<NativeMenuGroupProjection>,
    pub system_items: Vec<NativeSystemMenuItemProjection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NativeSystemMenuItemProjection {
    pub menu: NativeMenu,
    pub label: String,
    pub key_equivalent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NativeMenuGroupProjection {
    pub menu: NativeMenu,
    pub label: String,
    pub items: Vec<NativeMenuItemProjection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NativeMenuItemProjection {
    pub command_id: String,
    pub label: String,
    pub submenu: Option<String>,
    pub section: u8,
    pub order: u16,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub checked: Option<bool>,
    pub shortcut: Option<ShortcutChordConfig>,
    pub shortcut_conflict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommandAvailability {
    Enabled,
    Disabled(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CommandFocusKind {
    Terminal,
    Agent,
    Editor,
    Pane,
    PaneTab,
    Preview,
    PreviewLocation,
    #[default]
    Other,
}

impl CommandAvailability {
    pub(crate) fn is_enabled(&self) -> bool {
        matches!(self, Self::Enabled)
    }

    pub(crate) fn reason(&self) -> Option<&str> {
        match self {
            Self::Enabled => None,
            Self::Disabled(reason) => Some(reason),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ShortcutModifiers {
    pub command: bool,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShortcutChord {
    pub key: &'static str,
    pub modifiers: ShortcutModifiers,
    pub display: &'static str,
}

impl ShortcutChord {
    pub(crate) const fn command(key: &'static str, display: &'static str) -> Self {
        Self {
            key,
            modifiers: ShortcutModifiers {
                command: true,
                control: false,
                option: false,
                shift: false,
            },
            display,
        }
    }

    pub(crate) const fn command_shift(key: &'static str, display: &'static str) -> Self {
        Self {
            key,
            modifiers: ShortcutModifiers {
                command: true,
                control: false,
                option: false,
                shift: true,
            },
            display,
        }
    }

    pub(crate) const fn command_option(key: &'static str, display: &'static str) -> Self {
        Self {
            key,
            modifiers: ShortcutModifiers {
                command: true,
                control: false,
                option: true,
                shift: false,
            },
            display,
        }
    }

    #[cfg(test)]
    pub(crate) fn matches(self, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
        let key_matches = matches!(key.as_ref(), keyboard::Key::Character(value) if value.eq_ignore_ascii_case(self.key));
        key_matches
            && modifiers.command() == self.modifiers.command
            && modifiers.control() == self.modifiers.control
            && modifiers.alt() == self.modifiers.option
            && modifiers.shift() == self.modifiers.shift
    }

    pub(crate) fn configured(self) -> ShortcutChordConfig {
        ShortcutChordConfig {
            key: self.key.to_ascii_lowercase(),
            modifiers: ShortcutModifiersConfig {
                command: self.modifiers.command,
                control: self.modifiers.control,
                option: self.modifiers.option,
                shift: self.modifiers.shift,
            },
        }
    }
}

pub(crate) fn shortcut_from_event(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
) -> Option<ShortcutChordConfig> {
    let key = match key.as_ref() {
        keyboard::Key::Character(value) => {
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_ascii_lowercase())?
        }
        keyboard::Key::Named(named) => {
            let name = format!("{named:?}");
            if [
                "Alt",
                "AltGraph",
                "CapsLock",
                "Control",
                "Fn",
                "FnLock",
                "Hyper",
                "Meta",
                "NumLock",
                "ScrollLock",
                "Shift",
                "Super",
                "Symbol",
                "SymbolLock",
            ]
            .contains(&name.as_str())
            {
                return None;
            }
            format!("named:{name}")
        }
        keyboard::Key::Unidentified => return None,
    };
    Some(ShortcutChordConfig {
        key,
        modifiers: ShortcutModifiersConfig {
            command: modifiers.command(),
            control: modifiers.control(),
            option: modifiers.alt(),
            shift: modifiers.shift(),
        },
    })
}

pub(crate) fn shortcut_matches(
    shortcut: &ShortcutChordConfig,
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
) -> bool {
    shortcut_from_event(key, modifiers).as_ref() == Some(shortcut)
}

pub(crate) fn shortcut_display(shortcut: &ShortcutChordConfig) -> String {
    let mut display = String::new();
    if shortcut.modifiers.control {
        display.push('⌃');
    }
    if shortcut.modifiers.option {
        display.push('⌥');
    }
    if shortcut.modifiers.shift {
        display.push('⇧');
    }
    if shortcut.modifiers.command {
        display.push('⌘');
    }
    let key = shortcut.key.strip_prefix("named:").unwrap_or(&shortcut.key);
    display.push_str(match key {
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "Backspace" => "⌫",
        "Delete" => "⌦",
        "Enter" => "↩",
        "Escape" => "Esc",
        "Space" => "Space",
        "Tab" => "⇥",
        other => other,
    });
    display
}

pub(crate) fn shortcut_requires_interception_warning(shortcut: &ShortcutChordConfig) -> bool {
    !shortcut.modifiers.command
        && (shortcut.modifiers.control
            || shortcut.modifiers.option
            || (!shortcut.modifiers.shift
                && !shortcut.modifiers.control
                && !shortcut.modifiers.option))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandScopeRequirement {
    Application,
    Project,
    Inspector,
    Pane,
    Editor,
    Agent,
    Git,
    Preview,
    SelectedFile,
    SelectedAgentSession,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandRoute {
    Internal,
    Quit,
    CheckForUpdates,
    OpenHelp,
    StartTour,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    FindAndReplace,
    ToggleCommandPalette,
    OpenPreferences,
    OpenThemePreferences,
    ImportTheme,
    ExportTheme,
    ToggleProjectRail,
    OpenProject,
    ChooseProjectFolder,
    CloseProject,
    RetargetProject,
    NewProjectFromTerminalCwd,
    MoveTerminalToProject,
    ToggleInspector,
    ToggleInspectorUtility,
    ShowFiles,
    ShowGit,
    ShowAgentSessions,
    NewPreview,
    OpenPreviewInInspector,
    PreviewFocusLocation,
    PreviewBack,
    PreviewForward,
    PreviewReload,
    PreviewOpenExternal,
    PreviewCopyLocation,
    PreviewClearWebsiteData,
    PreviewOpenSelectedFile,
    CommandOutput(super::terminal_tools::CommandAction),
    NewTerminal,
    NewAgent(&'static str),
    CloseActiveTab,
    NextTab,
    PreviousTab,
    SplitRight,
    SplitDown,
    ClosePane,
    SaveFile,
    QuickOpen,
    OpenSelectedPath,
    NewFile,
    NewFolder,
    RenameSelectedPath,
    DeleteSelectedPath,
    SelectLanguageMode,
    MarkdownEditor,
    MarkdownPreview,
    RefreshAgentSessions,
    FocusSelectedAgentSession,
    CloseActiveAgentTab,
    GitInitializeRepository,
    GitRefresh,
    GitOpenSelectedFile,
    GitStageSelectedFile,
    GitUnstageSelectedFile,
    GitDiscardSelectedFile,
    GitDeleteSelectedUntracked,
    GitStageAll,
    GitUnstageAll,
    GitDiscardAll,
    GitDeleteAllUntracked,
    GitCommit,
    GitFetch,
    GitPull,
    GitPush,
    GitCancel,
    GitChooseBranch,
    GitCreateBranch,
    GitRenameCurrentBranch,
    GitCreateWorktree,
    GitDeleteMergedBranch,
    GitDeleteWorktree,
    GitMergeBranch,
    GitConfigureUpstream,
    GitContinueMerge,
    GitAbortMerge,
    GitResolveOurs,
    GitResolveTheirs,
    GitMarkResolved,
}

#[derive(Clone)]
pub(crate) struct CommandDescriptor {
    pub id: CommandId,
    pub category: CommandCategory,
    pub label: &'static str,
    pub description: &'static str,
    pub aliases: &'static [&'static str],
    pub icon: Icon,
    pub owner: CommandOwner,
    pub visibility: CommandVisibility,
    pub native_menu: NativeMenuVisibility,
    pub native_check: NativeCheckProjection,
    pub default_shortcut: Option<ShortcutChord>,
    pub scope: CommandScopeRequirement,
    pub route: CommandRoute,
    #[allow(dead_code)] // Consumed by Layer 9B shortcut arbitration.
    pub repeatable: bool,
}

impl CommandDescriptor {
    pub(crate) fn is_bindable(&self) -> bool {
        !matches!(self.route, CommandRoute::Internal)
            && !matches!(
                self.scope,
                CommandScopeRequirement::SelectedFile
                    | CommandScopeRequirement::SelectedAgentSession
            )
    }

    pub(crate) fn effective_shortcut(
        &self,
        config: &CandidateConfig,
    ) -> Option<ShortcutChordConfig> {
        config
            .shortcut_overrides
            .get(self.id.0)
            .map(|shortcut| shortcut.binding.clone())
            .unwrap_or_else(|| self.default_shortcut.map(ShortcutChord::configured))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandTarget {
    pub project_id: Option<ProjectId>,
    pub pane: Option<PaneWorkspaceScope>,
    pub tab_id: Option<WorkspaceTabId>,
    pub inspector: Option<InspectorWorkspaceScope>,
    pub inspector_mode: Option<InspectorMode>,
    pub editor: Option<EditorViewScope>,
    pub agent: Option<AgentTabScope>,
    pub agent_session: Option<AgentSessionTarget>,
    pub preview: Option<PreviewViewId>,
    pub selected_path: Option<PathBuf>,
    pub selected_path_owner: Option<CommandOwner>,
    pub git_scope: Option<GitMutationScope>,
    pub focus_kind: CommandFocusKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandRequest {
    pub id: CommandId,
    pub target: CommandTarget,
}

#[derive(Clone)]
pub(crate) struct ResolvedCommand {
    pub descriptor: CommandDescriptor,
    pub availability: CommandAvailability,
    pub request: CommandRequest,
}

#[derive(Clone)]
pub(crate) struct CommandRegistry {
    descriptors: Vec<CommandDescriptor>,
}

impl Default for CommandRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandRegistry {
    pub(crate) fn new() -> Self {
        Self {
            descriptors: command_descriptors(),
        }
    }

    pub(crate) fn descriptors(&self) -> &[CommandDescriptor] {
        &self.descriptors
    }

    pub(crate) fn descriptor(&self, id: CommandId) -> Option<&CommandDescriptor> {
        self.descriptors
            .iter()
            .find(|descriptor| descriptor.id == id)
    }

    pub(crate) fn matching_descriptors(&self, query: &str) -> Vec<(CommandDescriptor, i64)> {
        let query = query.trim();
        let normalized_query = query.to_ascii_lowercase();
        let mut matches = self
            .descriptors
            .iter()
            .filter(|descriptor| matches!(descriptor.visibility, CommandVisibility::Palette))
            .filter_map(|descriptor| {
                let exact = !query.is_empty()
                    && [
                        descriptor.label,
                        descriptor.description,
                        descriptor.category.label(),
                    ]
                    .into_iter()
                    .chain(descriptor.aliases.iter().copied())
                    .any(|text| text.to_ascii_lowercase().contains(&normalized_query));
                let score = if query.is_empty() {
                    Some(0)
                } else {
                    [
                        fuzzy_subsequence_score(descriptor.label, query),
                        fuzzy_subsequence_score(descriptor.description, query),
                        fuzzy_subsequence_score(descriptor.category.label(), query),
                        descriptor
                            .aliases
                            .iter()
                            .filter_map(|alias| fuzzy_subsequence_score(alias, query))
                            .max(),
                    ]
                    .into_iter()
                    .flatten()
                    .max()
                }?;
                Some((descriptor.clone(), score, exact))
            })
            .collect::<Vec<_>>();
        if !query.is_empty() && matches.iter().any(|(_, _, exact)| *exact) {
            matches.retain(|(_, _, exact)| *exact);
        }
        if query.is_empty() {
            matches.sort_by_key(|(descriptor, _, _)| (descriptor.category, descriptor.label));
        } else {
            matches.sort_by(|left, right| {
                right
                    .1
                    .cmp(&left.1)
                    .then_with(|| left.0.label.cmp(right.0.label))
            });
        }
        matches
            .into_iter()
            .map(|(descriptor, score, _)| (descriptor, score))
            .collect()
    }

    pub(crate) fn bindable_descriptors(&self) -> impl Iterator<Item = &CommandDescriptor> {
        self.descriptors
            .iter()
            .filter(|descriptor| descriptor.is_bindable())
    }

    pub(crate) fn shortcut_conflicts(
        &self,
        config: &CandidateConfig,
    ) -> std::collections::BTreeMap<ShortcutChordConfig, Vec<CommandId>> {
        let mut bindings = std::collections::BTreeMap::<ShortcutChordConfig, Vec<CommandId>>::new();
        for descriptor in self.bindable_descriptors() {
            if let Some(shortcut) = descriptor.effective_shortcut(config) {
                bindings.entry(shortcut).or_default().push(descriptor.id);
            }
        }
        bindings.retain(|_, commands| commands.len() > 1);
        bindings
    }

    pub(crate) fn set_shortcut_override(
        &self,
        config: &mut CandidateConfig,
        id: CommandId,
        binding: Option<ShortcutChordConfig>,
    ) -> Result<(), String> {
        let descriptor = self
            .descriptor(id)
            .filter(|descriptor| descriptor.is_bindable())
            .ok_or_else(|| "This command cannot be assigned a shortcut".to_owned())?;
        if let Some(binding) = binding.as_ref() {
            if !binding.is_valid() {
                return Err("That shortcut cannot be observed by this application".into());
            }
            if let Some(conflict) = self.bindable_descriptors().find(|other| {
                other.id != descriptor.id
                    && other.effective_shortcut(config).as_ref() == Some(binding)
            }) {
                return Err(format!("Already assigned to {}", conflict.label));
            }
        }
        config
            .shortcut_overrides
            .insert(descriptor.id.0.to_owned(), ShortcutOverride { binding });
        Ok(())
    }

    pub(crate) fn reset_shortcut(&self, config: &mut CandidateConfig, id: CommandId) {
        config.shortcut_overrides.remove(id.0);
    }
}

pub(crate) fn next_enabled_index(
    availability: &[CommandAvailability],
    current: usize,
    direction: isize,
) -> Option<usize> {
    if availability.is_empty() {
        return None;
    }
    let mut index = current.min(availability.len() - 1);
    for _ in 0..availability.len() {
        index = if direction < 0 {
            (index + availability.len() - 1) % availability.len()
        } else {
            (index + 1) % availability.len()
        };
        if availability[index].is_enabled() {
            return Some(index);
        }
    }
    None
}

pub(crate) fn new_agent_command_id(provider: &AgentProviderId) -> Option<CommandId> {
    match provider.0.as_str() {
        "claude" => Some(CommandId("pane.agent.claude.new")),
        "codex" => Some(CommandId("pane.agent.codex.new")),
        "gemini" => Some(CommandId("pane.agent.gemini.new")),
        "antigravity" => Some(CommandId("pane.agent.antigravity.new")),
        "opencode" => Some(CommandId("pane.agent.opencode.new")),
        _ => None,
    }
}

fn descriptor(
    id: &'static str,
    category: CommandCategory,
    label: &'static str,
    description: &'static str,
    aliases: &'static [&'static str],
    icon: Icon,
    owner: CommandOwner,
    scope: CommandScopeRequirement,
    route: CommandRoute,
    shortcut: Option<ShortcutChord>,
) -> CommandDescriptor {
    CommandDescriptor {
        id: CommandId(id),
        category,
        label,
        description,
        aliases,
        icon,
        owner,
        visibility: CommandVisibility::Palette,
        native_menu: native_menu_placement(id),
        native_check: native_check_projection(id),
        default_shortcut: shortcut,
        scope,
        route,
        repeatable: false,
    }
}

const fn placement(
    menu: NativeMenu,
    submenu: Option<&'static str>,
    section: u8,
    order: u16,
) -> NativeMenuVisibility {
    NativeMenuVisibility::Placed(NativeMenuPlacement {
        menu,
        submenu,
        section,
        order,
        label: None,
    })
}

const fn labeled_placement(
    menu: NativeMenu,
    submenu: Option<&'static str>,
    section: u8,
    order: u16,
    label: &'static str,
) -> NativeMenuVisibility {
    NativeMenuVisibility::Placed(NativeMenuPlacement {
        menu,
        submenu,
        section,
        order,
        label: Some(label),
    })
}

fn native_menu_placement(id: &'static str) -> NativeMenuVisibility {
    use NativeMenu as M;
    match id {
        "application.updates.check" => placement(M::Application, None, 0, 0),
        "application.quit" => placement(M::Application, None, 3, 0),
        "application.preferences.open" => {
            labeled_placement(M::Application, None, 0, 0, "Preferences…")
        }
        "application.help.open" => placement(M::Help, None, 0, 0),
        "application.tour.start" => placement(M::Help, None, 0, 1),
        "application.command-palette.toggle" => placement(M::View, None, 0, 0),
        "application.project-rail.toggle" => placement(M::View, None, 1, 0),
        "application.theme.preferences" => placement(M::View, Some("Appearance"), 0, 0),
        "application.theme.import" => placement(M::View, Some("Appearance"), 1, 0),
        "application.theme.export" => placement(M::View, Some("Appearance"), 1, 1),
        "project.open" => placement(M::File, None, 0, 0),
        "project.choose-folder" => placement(M::File, None, 0, 1),
        "project.close" => placement(M::File, None, 3, 1),
        "project.retarget" => placement(M::File, None, 3, 2),
        "project.move-terminal" => placement(M::File, None, 3, 4),
        "project.new-from-terminal-cwd" => placement(M::File, None, 3, 3),
        "inspector.toggle" => placement(M::View, None, 1, 1),
        "inspector.utility.toggle" => placement(M::View, None, 1, 2),
        "inspector.files.show" => placement(M::View, None, 2, 0),
        "inspector.git.show" => placement(M::View, None, 2, 1),
        "inspector.agent-sessions.show" => placement(M::View, None, 2, 2),
        "preview.new" => placement(M::Preview, None, 0, 0),
        "preview.open-in-inspector" => placement(M::Preview, None, 0, 1),
        "preview.location.focus" => placement(M::Preview, None, 1, 0),
        "preview.back" => placement(M::Preview, None, 1, 1),
        "preview.forward" => placement(M::Preview, None, 1, 2),
        "preview.reload" => placement(M::Preview, None, 1, 3),
        "preview.open-external" => placement(M::Preview, None, 2, 0),
        "preview.copy-location" => placement(M::Preview, None, 2, 1),
        "preview.clear-website-data" => placement(M::Preview, None, 3, 0),
        "files.open-in-preview" => placement(M::Preview, None, 0, 2),
        "pane.terminal.copy" => placement(M::Terminal, None, 3, 0),
        "pane.terminal.output" => placement(M::Terminal, None, 3, 1),
        "pane.terminal.select" => placement(M::Terminal, None, 3, 2),
        "pane.terminal.recall" => placement(M::Terminal, None, 3, 3),
        "pane.terminal.previous" => placement(M::Terminal, None, 3, 4),
        "pane.terminal.next" => placement(M::Terminal, None, 3, 5),
        "pane.terminal.new" => placement(M::Terminal, None, 0, 0),
        "pane.tab.close" => placement(M::File, None, 3, 0),
        "pane.tab.next" => placement(M::Terminal, None, 1, 0),
        "pane.tab.previous" => placement(M::Terminal, None, 1, 1),
        "pane.split.right" => placement(M::Terminal, None, 2, 0),
        "pane.split.down" => placement(M::Terminal, None, 2, 1),
        "pane.close" => placement(M::Terminal, None, 2, 2),
        "files.save" => placement(M::Editor, None, 0, 0),
        "files.quick-open" => placement(M::Editor, None, 0, 1),
        "files.open-selected" => placement(M::File, None, 0, 2),
        "files.create-file" => placement(M::File, None, 1, 0),
        "files.create-folder" => placement(M::File, None, 1, 1),
        "files.rename-selected" => placement(M::File, None, 2, 0),
        "files.delete-selected" => placement(M::File, None, 2, 1),
        "editor.select-language-mode" => placement(M::Editor, None, 2, 0),
        "files.markdown.editor" => placement(M::Editor, None, 3, 0),
        "files.markdown.preview" => placement(M::Editor, None, 3, 1),
        "edit.undo" => placement(M::Edit, None, 0, 0),
        "edit.redo" => placement(M::Edit, None, 0, 1),
        "edit.cut" => placement(M::Edit, None, 1, 0),
        "edit.copy" => placement(M::Edit, None, 1, 1),
        "edit.paste" => placement(M::Edit, None, 1, 2),
        "edit.select-all" => placement(M::Edit, None, 1, 3),
        "editor.find" => placement(M::Editor, None, 1, 0),
        "editor.find-replace" => placement(M::Editor, None, 1, 1),
        "agents.sessions.refresh" => placement(M::Agent, None, 1, 1),
        "agents.session.focus-or-resume" => placement(M::Agent, None, 2, 0),
        "agents.active-tab.close" => placement(M::Agent, None, 2, 1),
        id if id.starts_with("pane.agent.") => placement(M::Agent, None, 0, 0),
        id if id.starts_with("git.selected.")
            || matches!(id, "git.repository.initialize" | "git.refresh") =>
        {
            placement(M::SourceControl, None, 0, 0)
        }
        id if matches!(
            id,
            "git.stage-all"
                | "git.unstage-all"
                | "git.discard-all"
                | "git.delete-all-untracked"
                | "git.commit"
        ) =>
        {
            placement(M::SourceControl, None, 1, 0)
        }
        id if matches!(id, "git.fetch" | "git.pull" | "git.push" | "git.cancel") => {
            placement(M::SourceControl, None, 2, 0)
        }
        id if id.starts_with("git.branch.")
            || id.starts_with("git.worktree.")
            || id == "git.upstream.configure" =>
        {
            placement(M::SourceControl, None, 3, 0)
        }
        id if id.starts_with("git.merge.") || id.starts_with("git.conflict.") => {
            placement(M::SourceControl, None, 4, 0)
        }
        _ => NativeMenuVisibility::Hidden("Internal command is not a native menu action"),
    }
}

fn native_check_projection(id: &'static str) -> NativeCheckProjection {
    match id {
        "application.project-rail.toggle" => NativeCheckProjection::ProjectRail,
        "inspector.toggle" => NativeCheckProjection::Inspector,
        "inspector.utility.toggle" => NativeCheckProjection::InspectorUtility,
        "inspector.files.show" => NativeCheckProjection::InspectorMode(InspectorMode::Files),
        "inspector.git.show" => NativeCheckProjection::InspectorMode(InspectorMode::Git),
        "inspector.agent-sessions.show" => {
            NativeCheckProjection::InspectorMode(InspectorMode::AgentSessions)
        }
        "files.markdown.editor" => NativeCheckProjection::Markdown(MarkdownPresentation::Raw),
        "files.markdown.preview" => NativeCheckProjection::Markdown(MarkdownPresentation::Preview),
        _ => NativeCheckProjection::None,
    }
}

fn command_descriptors() -> Vec<CommandDescriptor> {
    use CommandCategory as C;
    use CommandOwner as O;
    use CommandRoute as R;
    use CommandScopeRequirement as S;
    let mut commands = vec![
        descriptor(
            "application.quit",
            C::Application,
            concat!("Quit ", env!("ULTRA_PRODUCT_NAME")),
            "Quit through the safe dirty-file and active-process lifecycle",
            &["exit"],
            Icon::Close,
            O::Shell,
            S::Application,
            R::Quit,
            Some(ShortcutChord::command("q", "⌘Q")),
        ),
        descriptor(
            "application.tour.start",
            C::Application,
            "Take the Tour",
            concat!(
                "Walk through the ",
                env!("ULTRA_PRODUCT_NAME"),
                " workspace"
            ),
            &["guide", "welcome", "getting started", "onboarding"],
            Icon::Help,
            O::Shell,
            S::Application,
            R::StartTour,
            None,
        ),
        descriptor(
            "application.help.open",
            C::Application,
            concat!("Open ", env!("ULTRA_PRODUCT_NAME"), " Help"),
            concat!("Open the ", env!("ULTRA_PRODUCT_NAME"), " project homepage"),
            &["documentation", "homepage"],
            Icon::Help,
            O::Shell,
            S::Application,
            R::OpenHelp,
            None,
        ),
        descriptor(
            "application.command-palette.toggle",
            C::Application,
            "Show Command Palette",
            concat!("Search and run ", env!("ULTRA_PRODUCT_NAME"), " commands"),
            &["commands", "actions"],
            Icon::Search,
            O::Shell,
            S::Application,
            R::ToggleCommandPalette,
            Some(ShortcutChord::command_shift("p", "⌘⇧P")),
        ),
        descriptor(
            "application.preferences.open",
            C::Application,
            "Open Preferences",
            concat!("Configure ", env!("ULTRA_PRODUCT_NAME")),
            &["settings"],
            Icon::Settings,
            O::Shell,
            S::Application,
            R::OpenPreferences,
            Some(ShortcutChord::command(",", "⌘,")),
        ),
        descriptor(
            "application.theme.preferences",
            C::Application,
            "Open Theme Preferences",
            "Open Appearance preferences to select a theme",
            &["theme", "appearance", "colors"],
            Icon::Components,
            O::Shell,
            S::Application,
            R::OpenThemePreferences,
            None,
        ),
        descriptor(
            "application.theme.import",
            C::Application,
            "Import Theme",
            concat!(
                "Install a custom ",
                env!("ULTRA_PRODUCT_NAME"),
                " theme from JSON"
            ),
            &["appearance", "colors"],
            Icon::Download,
            O::Shell,
            S::Application,
            R::ImportTheme,
            None,
        ),
        descriptor(
            "application.theme.export",
            C::Application,
            "Export Current Theme",
            "Save the active normalized theme as JSON",
            &["appearance", "colors"],
            Icon::Upload,
            O::Shell,
            S::Application,
            R::ExportTheme,
            None,
        ),
        descriptor(
            "application.project-rail.toggle",
            C::Application,
            "Toggle Project Rail",
            "Show or hide project navigation",
            &["projects", "sidebar"],
            Icon::Projects,
            O::Shell,
            S::Application,
            R::ToggleProjectRail,
            None,
        ),
        descriptor(
            "edit.undo",
            C::Files,
            "Undo",
            "Undo the last edit in the focused editor",
            &["edit"],
            Icon::Undo,
            O::Files,
            S::Application,
            R::Undo,
            Some(ShortcutChord::command("z", "⌘Z")),
        ),
        descriptor(
            "edit.redo",
            C::Files,
            "Redo",
            "Redo the last edit in the focused editor",
            &["edit"],
            Icon::Redo,
            O::Files,
            S::Application,
            R::Redo,
            Some(ShortcutChord::command_shift("z", "⌘⇧Z")),
        ),
        descriptor(
            "edit.cut",
            C::Files,
            "Cut",
            "Cut the focused editor selection",
            &["clipboard"],
            Icon::Scissors,
            O::Files,
            S::Application,
            R::Cut,
            Some(ShortcutChord::command("x", "⌘X")),
        ),
        descriptor(
            "edit.copy",
            C::Files,
            "Copy",
            "Copy the focused editor or terminal selection",
            &["clipboard"],
            Icon::Copy,
            O::Workbench,
            S::Application,
            R::Copy,
            Some(ShortcutChord::command("c", "⌘C")),
        ),
        descriptor(
            "edit.paste",
            C::Files,
            "Paste",
            "Paste into the exact focused editor, terminal, or Agent",
            &["clipboard"],
            Icon::Clipboard,
            O::Workbench,
            S::Application,
            R::Paste,
            Some(ShortcutChord::command("v", "⌘V")),
        ),
        descriptor(
            "edit.select-all",
            C::Files,
            "Select All",
            "Select all text in the focused editor or terminal",
            &["selection"],
            Icon::CheckSquare,
            O::Workbench,
            S::Application,
            R::SelectAll,
            Some(ShortcutChord::command("a", "⌘A")),
        ),
        descriptor(
            "editor.find",
            C::Files,
            "Find",
            "Find text in the focused terminal, agent or editor",
            &["search editor"],
            Icon::Search,
            O::Files,
            S::Application,
            R::Find,
            Some(ShortcutChord::command("f", "⌘F")),
        ),
        descriptor(
            "editor.find-replace",
            C::Files,
            "Find and Replace",
            "Find and replace text in the focused editor",
            &["search replace editor"],
            Icon::Replace,
            O::Files,
            S::Application,
            R::FindAndReplace,
            Some(ShortcutChord::command_option("f", "⌥⌘F")),
        ),
        descriptor(
            "project.open",
            C::Project,
            "Open Project",
            "Find a project in the default directory or choose another folder",
            &["new project", "folder", "workspace", "project picker"],
            Icon::FolderOpen,
            O::Project,
            S::Application,
            R::OpenProject,
            Some(ShortcutChord::command("p", "⌘P")),
        ),
        descriptor(
            "project.choose-folder",
            C::Project,
            "Choose or Create Project Folder…",
            "Browse folders in the macOS folder picker",
            &["choose project folder", "system picker", "browse", "folder"],
            Icon::FolderOpen,
            O::Project,
            S::Application,
            R::ChooseProjectFolder,
            None,
        ),
        descriptor(
            "project.close",
            C::Project,
            "Close Project",
            "Close the active project with safe confirmation",
            &["remove workspace"],
            Icon::Close,
            O::Project,
            S::Project,
            R::CloseProject,
            None,
        ),
        descriptor(
            "project.retarget",
            C::Project,
            "Retarget Project",
            "Choose a different root for the active project",
            &["change folder"],
            Icon::Folder,
            O::Project,
            S::Project,
            R::RetargetProject,
            None,
        ),
        descriptor(
            "project.new-from-terminal-cwd",
            C::Project,
            "New Project from Terminal CWD",
            "Start a separate shell in a project at this terminal’s folder",
            &["working directory"],
            Icon::Add,
            O::Project,
            S::Project,
            R::NewProjectFromTerminalCwd,
            None,
        ),
        descriptor(
            "project.move-terminal",
            C::Project,
            "Move Tab to New Project",
            "Use this tab’s current folder and keep its shell running",
            &["convert terminal", "promote", "project from tab"],
            Icon::Folders,
            O::Project,
            S::Pane,
            R::MoveTerminalToProject,
            None,
        ),
        descriptor(
            "inspector.toggle",
            C::Inspector,
            "Toggle Inspector",
            "Show or hide the project Inspector",
            &["sidebar"],
            Icon::Inspector,
            O::Inspector,
            S::Project,
            R::ToggleInspector,
            Some(ShortcutChord::command("i", "⌘I")),
        ),
        descriptor(
            "inspector.utility.toggle",
            C::Inspector,
            "Toggle Inspector Utility",
            "Show or hide the Inspector utility panel",
            &["utility"],
            Icon::Components,
            O::Inspector,
            S::Inspector,
            R::ToggleInspectorUtility,
            None,
        ),
        descriptor(
            "inspector.files.show",
            C::Inspector,
            "Show Files",
            "Open the Files Inspector",
            &["file tree"],
            Icon::File,
            O::Inspector,
            S::Inspector,
            R::ShowFiles,
            None,
        ),
        descriptor(
            "inspector.git.show",
            C::Inspector,
            "Show Git",
            "Open the Git Inspector",
            &["source control"],
            Icon::Git,
            O::Inspector,
            S::Inspector,
            R::ShowGit,
            None,
        ),
        descriptor(
            "inspector.agent-sessions.show",
            C::Inspector,
            "Show Agent Sessions",
            "Open the Agent Sessions Inspector",
            &["agents", "sessions"],
            Icon::Agent,
            O::Inspector,
            S::Inspector,
            R::ShowAgentSessions,
            None,
        ),
        descriptor(
            "preview.new",
            C::Preview,
            "New Preview",
            "Open a web Preview in the focused pane",
            &["browser", "web", "url"],
            Icon::Preview,
            O::Preview,
            S::Pane,
            R::NewPreview,
            None,
        ),
        descriptor(
            "preview.open-in-inspector",
            C::Preview,
            "Open Preview in Inspector",
            "Open a web Preview in the project Inspector",
            &["browser", "web", "url", "inspector"],
            Icon::Preview,
            O::Preview,
            S::Inspector,
            R::OpenPreviewInInspector,
            None,
        ),
        descriptor(
            "preview.location.focus",
            C::Preview,
            "Preview: Focus Location",
            "Edit the focused Preview address",
            &["address", "url"],
            Icon::Search,
            O::Preview,
            S::Preview,
            R::PreviewFocusLocation,
            Some(ShortcutChord::command("l", "⌘L")),
        ),
        descriptor(
            "preview.back",
            C::Preview,
            "Preview: Back",
            "Navigate the focused Preview backward",
            &["browser", "history"],
            Icon::ChevronDown,
            O::Preview,
            S::Preview,
            R::PreviewBack,
            Some(ShortcutChord::command("[", "⌘[")),
        ),
        descriptor(
            "preview.forward",
            C::Preview,
            "Preview: Forward",
            "Navigate the focused Preview forward",
            &["browser", "history"],
            Icon::ChevronRight,
            O::Preview,
            S::Preview,
            R::PreviewForward,
            Some(ShortcutChord::command("]", "⌘]")),
        ),
        descriptor(
            "preview.reload",
            C::Preview,
            "Preview: Reload",
            "Reload the focused Preview",
            &["browser", "refresh"],
            Icon::Refresh,
            O::Preview,
            S::Preview,
            R::PreviewReload,
            Some(ShortcutChord::command("r", "⌘R")),
        ),
        descriptor(
            "preview.open-external",
            C::Preview,
            "Preview: Open in Default App",
            "Open the focused Preview location in its default macOS application",
            &["browser", "system"],
            Icon::ExternalLink,
            O::Preview,
            S::Preview,
            R::PreviewOpenExternal,
            None,
        ),
        descriptor(
            "preview.copy-location",
            C::Preview,
            "Preview: Copy Location",
            "Copy the focused Preview location",
            &["browser", "url", "path", "clipboard"],
            Icon::Copy,
            O::Preview,
            S::Preview,
            R::PreviewCopyLocation,
            None,
        ),
        descriptor(
            "preview.clear-website-data",
            C::Preview,
            "Clear Website Data",
            "Clear cookies and other website data after confirmation",
            &["cookies", "logout", "privacy"],
            Icon::Trash,
            O::Preview,
            S::Application,
            R::PreviewClearWebsiteData,
            None,
        ),
        descriptor(
            "files.open-in-preview",
            C::Preview,
            "Open Selected File in Preview",
            "Open the selected browser-renderable file in the Inspector Preview",
            &["html", "svg", "pdf", "image", "browser"],
            Icon::Preview,
            O::Preview,
            S::SelectedFile,
            R::PreviewOpenSelectedFile,
            None,
        ),
        descriptor(
            "pane.terminal.copy",
            C::Pane,
            "Copy Last Command",
            "Copy the last completed shell command",
            &["shell", "command", "scrollback"],
            Icon::Terminal,
            O::Workbench,
            S::Pane,
            R::CommandOutput(super::terminal_tools::CommandAction::Copy),
            None,
        ),
        descriptor(
            "pane.terminal.output",
            C::Pane,
            "Copy Last Output",
            "Copy the previous command’s output from scrollback",
            &["shell", "command", "scrollback"],
            Icon::Terminal,
            O::Workbench,
            S::Pane,
            R::CommandOutput(super::terminal_tools::CommandAction::Output),
            None,
        ),
        descriptor(
            "pane.terminal.select",
            C::Pane,
            "Select Last Output",
            "Select the previous command’s output in the buffer",
            &["shell", "command", "scrollback"],
            Icon::Terminal,
            O::Workbench,
            S::Pane,
            R::CommandOutput(super::terminal_tools::CommandAction::Select),
            None,
        ),
        descriptor(
            "pane.terminal.recall",
            C::Pane,
            "Recall Last Command",
            "Review the last command at the prompt before running it again",
            &["shell", "command", "scrollback"],
            Icon::Terminal,
            O::Workbench,
            S::Pane,
            R::CommandOutput(super::terminal_tools::CommandAction::Recall),
            None,
        ),
        descriptor(
            "pane.terminal.previous",
            C::Pane,
            "Previous Command Output",
            "Jump back to an earlier command’s output",
            &["shell", "command", "scrollback"],
            Icon::Terminal,
            O::Workbench,
            S::Pane,
            R::CommandOutput(super::terminal_tools::CommandAction::Previous),
            None,
        ),
        descriptor(
            "pane.terminal.next",
            C::Pane,
            "Next Command Output",
            "Jump forward to a later command’s output",
            &["shell", "command", "scrollback"],
            Icon::Terminal,
            O::Workbench,
            S::Pane,
            R::CommandOutput(super::terminal_tools::CommandAction::Next),
            None,
        ),
        descriptor(
            "pane.terminal.new",
            C::Pane,
            "New Terminal",
            "Open a terminal in the focused pane",
            &["shell", "tab"],
            Icon::Add,
            O::Workbench,
            S::Pane,
            R::NewTerminal,
            Some(ShortcutChord::command("t", "⌘T")),
        ),
        descriptor(
            "pane.tab.close",
            C::Pane,
            "Close Active Tab",
            "Close the focused pane tab safely",
            &["close terminal", "close file"],
            Icon::Close,
            O::Workbench,
            S::Project,
            R::CloseActiveTab,
            Some(ShortcutChord::command("w", "⌘W")),
        ),
        descriptor(
            "pane.tab.next",
            C::Pane,
            "Next Tab",
            "Focus the next tab in the current pane",
            &["cycle tab"],
            Icon::ChevronRight,
            O::Workbench,
            S::Pane,
            R::NextTab,
            None,
        ),
        descriptor(
            "pane.tab.previous",
            C::Pane,
            "Previous Tab",
            "Focus the previous tab in the current pane",
            &["cycle tab"],
            Icon::ChevronDown,
            O::Workbench,
            S::Pane,
            R::PreviousTab,
            None,
        ),
        descriptor(
            "pane.split.right",
            C::Pane,
            "Split Right",
            "Create a shell beside the focused pane",
            &["vertical split"],
            Icon::Components,
            O::Workbench,
            S::Pane,
            R::SplitRight,
            None,
        ),
        descriptor(
            "pane.split.down",
            C::Pane,
            "Split Down",
            "Create a shell below the focused pane",
            &["horizontal split"],
            Icon::Components,
            O::Workbench,
            S::Pane,
            R::SplitDown,
            None,
        ),
        descriptor(
            "pane.close",
            C::Pane,
            "Close Pane",
            "Move or safely close the focused pane contents",
            &["remove split"],
            Icon::Close,
            O::Workbench,
            S::Pane,
            R::ClosePane,
            None,
        ),
        descriptor(
            "files.save",
            C::Files,
            "Save Active File",
            "Save the focused editor document",
            &["write file"],
            Icon::Save,
            O::Files,
            S::Editor,
            R::SaveFile,
            Some(ShortcutChord::command("s", "⌘S")),
        ),
        descriptor(
            "files.quick-open",
            C::Files,
            "Quick Open",
            "Open a file by name",
            &["find file"],
            Icon::Search,
            O::Files,
            S::Project,
            R::QuickOpen,
            Some(ShortcutChord::command("o", "⌘O")),
        ),
        descriptor(
            "files.open-selected",
            C::Files,
            "Open Selected Path",
            "Open the selected file or expand the selected folder",
            &["open file", "expand folder"],
            Icon::FolderOpen,
            O::Files,
            S::SelectedFile,
            R::OpenSelectedPath,
            None,
        ),
        descriptor(
            "files.create-file",
            C::Files,
            "New File",
            "Create a file in the selected folder",
            &["add file"],
            Icon::FilePlus,
            O::Files,
            S::Inspector,
            R::NewFile,
            None,
        ),
        descriptor(
            "files.create-folder",
            C::Files,
            "New Folder",
            "Create a folder in the selected folder",
            &["directory"],
            Icon::FolderPlus,
            O::Files,
            S::Inspector,
            R::NewFolder,
            None,
        ),
        descriptor(
            "files.rename-selected",
            C::Files,
            "Rename Selected Path",
            "Rename the selected file or folder",
            &["move file"],
            Icon::Pencil,
            O::Files,
            S::SelectedFile,
            R::RenameSelectedPath,
            None,
        ),
        descriptor(
            "files.delete-selected",
            C::Files,
            "Delete Selected Path",
            "Delete the selected file or folder with confirmation",
            &["remove file"],
            Icon::Trash,
            O::Files,
            S::SelectedFile,
            R::DeleteSelectedPath,
            None,
        ),
        descriptor(
            "editor.select-language-mode",
            C::Files,
            "Select Language Mode",
            "Choose how the focused file is interpreted",
            &["syntax", "file type", "language"],
            Icon::Code,
            O::Files,
            S::Editor,
            R::SelectLanguageMode,
            None,
        ),
        descriptor(
            "files.markdown.editor",
            C::Files,
            "Markdown: Editor",
            "Show the Markdown source editor",
            &["source"],
            Icon::Code,
            O::Files,
            S::Editor,
            R::MarkdownEditor,
            None,
        ),
        descriptor(
            "files.markdown.preview",
            C::Files,
            "Markdown: Preview",
            "Show the rendered Markdown preview",
            &["render"],
            Icon::Preview,
            O::Files,
            S::Editor,
            R::MarkdownPreview,
            None,
        ),
        descriptor(
            "agents.sessions.refresh",
            C::Agents,
            "Refresh Agent Sessions",
            "Refresh all available Agent providers",
            &["reload agents"],
            Icon::Refresh,
            O::Agents,
            S::Inspector,
            R::RefreshAgentSessions,
            None,
        ),
        descriptor(
            "agents.session.focus-or-resume",
            C::Agents,
            "Focus or Resume Selected Agent Session",
            "Focus an open Agent or resume the selected session",
            &["open session"],
            Icon::Agent,
            O::Agents,
            S::SelectedAgentSession,
            R::FocusSelectedAgentSession,
            None,
        ),
        descriptor(
            "agents.active-tab.close",
            C::Agents,
            "Close Active Agent Tab",
            "Close the focused Agent runtime safely",
            &["stop agent"],
            Icon::Close,
            O::Agents,
            S::Agent,
            R::CloseActiveAgentTab,
            None,
        ),
    ];
    for (id, label, provider) in [
        ("pane.agent.claude.new", "New Claude Code", "claude"),
        ("pane.agent.codex.new", "New Codex", "codex"),
        ("pane.agent.gemini.new", "New Gemini", "gemini"),
        (
            "pane.agent.antigravity.new",
            "New Antigravity",
            "antigravity",
        ),
        ("pane.agent.opencode.new", "New OpenCode", "opencode"),
    ] {
        commands.push(descriptor(
            id,
            C::Pane,
            label,
            "Launch a new Agent session in the focused pane",
            &["agent", "ai"],
            Icon::Agent,
            O::Agents,
            S::Pane,
            R::NewAgent(provider),
            None,
        ));
    }
    commands.extend([
        descriptor(
            "git.repository.initialize",
            C::Git,
            "Git: Initialize Repository",
            "Initialize the exact folder shown in the Git Inspector",
            &["git init", "create repository"],
            Icon::Git,
            O::Git,
            S::Inspector,
            R::GitInitializeRepository,
            None,
        ),
        descriptor(
            "git.refresh",
            C::Git,
            "Git: Refresh",
            "Refresh repository status and changes",
            &["reload source control"],
            Icon::Refresh,
            O::Git,
            S::Inspector,
            R::GitRefresh,
            None,
        ),
        descriptor(
            "git.selected.open",
            C::Git,
            "Git: Open Selected File",
            "Open the selected changed file",
            &["view file"],
            Icon::FolderOpen,
            O::Git,
            S::SelectedFile,
            R::GitOpenSelectedFile,
            None,
        ),
        descriptor(
            "git.selected.stage",
            C::Git,
            "Git: Stage Selected File",
            "Stage the selected working-tree file",
            &["git add"],
            Icon::Stage,
            O::Git,
            S::SelectedFile,
            R::GitStageSelectedFile,
            None,
        ),
        descriptor(
            "git.selected.unstage",
            C::Git,
            "Git: Unstage Selected File",
            "Remove the selected file from the index",
            &["git reset"],
            Icon::Unstage,
            O::Git,
            S::SelectedFile,
            R::GitUnstageSelectedFile,
            None,
        ),
        descriptor(
            "git.selected.discard",
            C::Git,
            "Git: Discard Selected File",
            "Discard changes from the selected file with confirmation",
            &["revert file"],
            Icon::Discard,
            O::Git,
            S::SelectedFile,
            R::GitDiscardSelectedFile,
            None,
        ),
        descriptor(
            "git.selected.delete-untracked",
            C::Git,
            "Git: Delete Selected Untracked File",
            "Delete the selected untracked file with confirmation",
            &["remove untracked"],
            Icon::Trash,
            O::Git,
            S::SelectedFile,
            R::GitDeleteSelectedUntracked,
            None,
        ),
        descriptor(
            "git.stage-all",
            C::Git,
            "Git: Stage All",
            "Stage every working-tree change",
            &["git add all"],
            Icon::Stage,
            O::Git,
            S::Git,
            R::GitStageAll,
            None,
        ),
        descriptor(
            "git.unstage-all",
            C::Git,
            "Git: Unstage All",
            "Remove every staged change from the index",
            &["reset index"],
            Icon::Unstage,
            O::Git,
            S::Git,
            R::GitUnstageAll,
            None,
        ),
        descriptor(
            "git.discard-all",
            C::Git,
            "Git: Discard All",
            "Discard every working-tree change with confirmation",
            &["reset working tree"],
            Icon::Discard,
            O::Git,
            S::Git,
            R::GitDiscardAll,
            None,
        ),
        descriptor(
            "git.delete-all-untracked",
            C::Git,
            "Git: Delete All Untracked",
            "Delete every untracked path with confirmation",
            &["clean repository"],
            Icon::Trash,
            O::Git,
            S::Git,
            R::GitDeleteAllUntracked,
            None,
        ),
        descriptor(
            "git.commit",
            C::Git,
            "Git: Commit",
            "Commit the staged changes",
            &["create commit"],
            Icon::Commit,
            O::Git,
            S::Git,
            R::GitCommit,
            None,
        ),
        descriptor(
            "git.fetch",
            C::Git,
            "Git: Fetch",
            "Fetch updates from a remote",
            &["download remote"],
            Icon::Download,
            O::Git,
            S::Git,
            R::GitFetch,
            None,
        ),
        descriptor(
            "git.pull",
            C::Git,
            "Git: Pull",
            "Fast-forward the current branch from its upstream",
            &["update branch", "ff pull"],
            Icon::Download,
            O::Git,
            S::Git,
            R::GitPull,
            None,
        ),
        descriptor(
            "git.push",
            C::Git,
            "Git: Push",
            "Push the current branch to its upstream",
            &["upload branch"],
            Icon::Upload,
            O::Git,
            S::Git,
            R::GitPush,
            None,
        ),
        descriptor(
            "git.cancel",
            C::Git,
            "Git: Cancel Operation",
            "Cancel the active Git network operation",
            &["stop fetch pull push"],
            Icon::Close,
            O::Git,
            S::Git,
            R::GitCancel,
            None,
        ),
        descriptor(
            "git.branch.choose",
            C::Git,
            "Git: Choose Branch",
            "Open the searchable branch and worktree menu",
            &["switch branch", "checkout"],
            Icon::Git,
            O::Git,
            S::Git,
            R::GitChooseBranch,
            None,
        ),
        descriptor(
            "git.branch.create",
            C::Git,
            "Git: Create Branch",
            "Create and check out a local branch",
            &["new branch"],
            Icon::Git,
            O::Git,
            S::Git,
            R::GitCreateBranch,
            None,
        ),
        descriptor(
            "git.branch.rename-current",
            C::Git,
            "Git: Rename Current Branch",
            "Rename the checked-out local branch",
            &["change branch name"],
            Icon::Pencil,
            O::Git,
            S::Git,
            R::GitRenameCurrentBranch,
            None,
        ),
        descriptor(
            "git.worktree.create",
            C::Git,
            "Git: Create Worktree",
            "Create a linked worktree",
            &["new worktree"],
            Icon::FolderPlus,
            O::Git,
            S::Git,
            R::GitCreateWorktree,
            None,
        ),
        descriptor(
            "git.branch.delete-merged",
            C::Git,
            "Git: Delete Merged Branch",
            "Delete a safely merged local branch",
            &["remove branch"],
            Icon::Trash,
            O::Git,
            S::Git,
            R::GitDeleteMergedBranch,
            None,
        ),
        descriptor(
            "git.worktree.delete",
            C::Git,
            "Git: Delete Worktree",
            "Delete a clean linked worktree",
            &["remove worktree"],
            Icon::Trash,
            O::Git,
            S::Git,
            R::GitDeleteWorktree,
            None,
        ),
        descriptor(
            "git.branch.merge",
            C::Git,
            "Git: Merge Branch",
            "Merge a local branch into the selected target",
            &["combine branch"],
            Icon::Swap,
            O::Git,
            S::Git,
            R::GitMergeBranch,
            None,
        ),
        descriptor(
            "git.upstream.configure",
            C::Git,
            "Git: Configure Upstream",
            "Choose the tracking branch for the current branch",
            &["set upstream"],
            Icon::Git,
            O::Git,
            S::Git,
            R::GitConfigureUpstream,
            None,
        ),
        descriptor(
            "git.merge.continue",
            C::Git,
            "Git: Continue Merge",
            "Commit the resolved merge",
            &["finish merge"],
            Icon::Check,
            O::Git,
            S::Git,
            R::GitContinueMerge,
            None,
        ),
        descriptor(
            "git.merge.abort",
            C::Git,
            "Git: Abort Merge",
            "Abort the current merge with confirmation",
            &["cancel merge"],
            Icon::Close,
            O::Git,
            S::Git,
            R::GitAbortMerge,
            None,
        ),
        descriptor(
            "git.conflict.use-ours",
            C::Git,
            "Git: Resolve Selected Conflict with Ours",
            "Use our version of the selected conflict",
            &["checkout ours"],
            Icon::Check,
            O::Git,
            S::SelectedFile,
            R::GitResolveOurs,
            None,
        ),
        descriptor(
            "git.conflict.use-theirs",
            C::Git,
            "Git: Resolve Selected Conflict with Theirs",
            "Use their version of the selected conflict",
            &["checkout theirs"],
            Icon::Check,
            O::Git,
            S::SelectedFile,
            R::GitResolveTheirs,
            None,
        ),
        descriptor(
            "git.conflict.mark-resolved",
            C::Git,
            "Git: Mark Selected Conflict Resolved",
            "Stage the selected conflict as resolved",
            &["add resolved"],
            Icon::Stage,
            O::Git,
            S::SelectedFile,
            R::GitMarkResolved,
            None,
        ),
    ]);
    for (id, reason) in [
        (
            "internal.resource-row.select",
            "Resource selection belongs to its dedicated list surface",
        ),
        (
            "internal.pointer.drag",
            "Pointer dragging is direct manipulation",
        ),
        (
            "internal.divider.resize",
            "Divider resizing is direct manipulation",
        ),
        (
            "internal.text.edit",
            "Text editing is owned by the focused editor or terminal",
        ),
        (
            "internal.dialog.respond",
            "Dialog responses require the visible confirmation context",
        ),
        (
            "internal.async.complete",
            "Asynchronous completions are internal routed events",
        ),
        (
            "internal.terminal.protocol",
            "Terminal protocol events are owned by terminal core",
        ),
        (
            "internal.fixture.control",
            "Fixture controls are not production commands",
        ),
        (
            "internal.git.hunk",
            "Hunk actions require an exact selected hunk",
        ),
    ] {
        commands.push(CommandDescriptor {
            id: CommandId(id),
            category: C::Application,
            label: "Internal action",
            description: reason,
            aliases: &[],
            icon: Icon::Code,
            owner: O::Shell,
            visibility: CommandVisibility::Hidden(reason),
            native_menu: NativeMenuVisibility::Hidden(reason),
            native_check: NativeCheckProjection::None,
            default_shortcut: None,
            scope: S::Application,
            route: R::Internal,
            repeatable: false,
        });
    }
    if crate::updates::AVAILABLE {
        commands.push(descriptor(
            "application.updates.check",
            C::Application,
            "Check for Updates…",
            "Check for a newer signed release of Ultra Terminal",
            &["upgrade", "version"],
            Icon::Download,
            O::Shell,
            S::Application,
            R::CheckForUpdates,
            None,
        ));
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn command_ids_are_unique_and_stable_namespaced_strings() {
        let registry = CommandRegistry::new();
        let mut ids = HashSet::new();
        for descriptor in registry.descriptors() {
            assert!(descriptor.id.0.contains('.'));
            assert!(ids.insert(descriptor.id));
        }
        assert!(registry.descriptors().len() >= 55);
    }

    #[test]
    fn fuzzy_search_uses_labels_descriptions_aliases_and_categories() {
        let registry = CommandRegistry::new();
        assert_eq!(
            registry.matching_descriptors("ff pull")[0].0.id.0,
            "git.pull"
        );
        assert_eq!(
            registry.matching_descriptors("source control")[0].0.id.0,
            "inspector.git.show"
        );
        assert_eq!(
            registry.matching_descriptors("settings")[0].0.id.0,
            "application.preferences.open"
        );
        assert!(
            registry
                .matching_descriptors("Agents")
                .iter()
                .any(|(item, _)| item.category == CommandCategory::Agents)
        );
    }

    #[test]
    fn exact_theme_matches_suppress_unrelated_fuzzy_results() {
        let matches = CommandRegistry::new().matching_descriptors("theme");
        let ids = matches
            .iter()
            .map(|(descriptor, _)| descriptor.id.0)
            .collect::<Vec<_>>();
        assert!(ids.contains(&"application.theme.preferences"));
        assert!(ids.contains(&"application.theme.import"));
        assert!(ids.contains(&"application.theme.export"));
        assert!(!ids.contains(&"git.branch.choose"));
        assert!(matches.iter().all(|(descriptor, _)| {
            [
                descriptor.label,
                descriptor.description,
                descriptor.category.label(),
            ]
            .into_iter()
            .chain(descriptor.aliases.iter().copied())
            .any(|text| text.to_ascii_lowercase().contains("theme"))
        }));
    }

    #[test]
    fn every_palette_command_has_owner_scope_route_and_description() {
        for descriptor in CommandRegistry::new().descriptors() {
            assert!(!descriptor.description.is_empty());
            if let CommandVisibility::Hidden(reason) = descriptor.visibility {
                assert!(!reason.is_empty());
                assert!(matches!(
                    descriptor.native_menu,
                    NativeMenuVisibility::Hidden(_)
                ));
            } else {
                assert!(matches!(
                    descriptor.native_menu,
                    NativeMenuVisibility::Placed(_)
                ));
            }
            let _ = (descriptor.owner, descriptor.scope, descriptor.route);
        }
    }

    #[test]
    fn native_menu_metadata_covers_required_groups_and_checked_routes() {
        let registry = CommandRegistry::new();
        let placements = registry
            .descriptors()
            .iter()
            .filter_map(|descriptor| match descriptor.native_menu {
                NativeMenuVisibility::Placed(placement) => {
                    Some((descriptor.id.0, placement.menu, placement.submenu))
                }
                NativeMenuVisibility::Hidden(_) => None,
            })
            .collect::<Vec<_>>();
        for menu in NativeMenu::ALL {
            if menu != NativeMenu::Window {
                assert!(placements.iter().any(|(_, placed, _)| *placed == menu));
            }
        }
        assert!(placements.contains(&(
            "application.theme.preferences",
            NativeMenu::View,
            Some("Appearance")
        )));
        assert!(matches!(
            registry
                .descriptor(CommandId("inspector.files.show"))
                .unwrap()
                .native_check,
            NativeCheckProjection::InspectorMode(InspectorMode::Files)
        ));
    }

    #[test]
    fn repository_onboarding_commands_are_inspector_scoped_source_control_actions() {
        let registry = CommandRegistry::new();
        for id in ["git.repository.initialize", "git.refresh"] {
            let descriptor = registry.descriptor(CommandId(id)).unwrap();
            assert_eq!(descriptor.scope, CommandScopeRequirement::Inspector);
            assert!(matches!(
                descriptor.native_menu,
                NativeMenuVisibility::Placed(NativeMenuPlacement {
                    menu: NativeMenu::SourceControl,
                    section: 0,
                    ..
                })
            ));
        }
        assert_eq!(
            registry
                .descriptor(CommandId("git.repository.initialize"))
                .unwrap()
                .route,
            CommandRoute::GitInitializeRepository
        );
    }

    #[test]
    fn language_mode_command_targets_the_exact_editor_without_owning_a_shortcut() {
        let registry = CommandRegistry::new();
        let descriptor = registry
            .descriptor(CommandId("editor.select-language-mode"))
            .unwrap();

        assert_eq!(descriptor.scope, CommandScopeRequirement::Editor);
        assert_eq!(descriptor.route, CommandRoute::SelectLanguageMode);
        assert_eq!(descriptor.default_shortcut, None);
        assert!(matches!(
            descriptor.native_menu,
            NativeMenuVisibility::Placed(NativeMenuPlacement {
                menu: NativeMenu::Editor,
                ..
            })
        ));
    }

    #[test]
    fn preview_commands_have_exact_scopes_routes_menus_and_shortcuts() {
        let registry = CommandRegistry::new();
        let cases = [
            (
                "preview.new",
                CommandScopeRequirement::Pane,
                CommandRoute::NewPreview,
                None,
            ),
            (
                "preview.open-in-inspector",
                CommandScopeRequirement::Inspector,
                CommandRoute::OpenPreviewInInspector,
                None,
            ),
            (
                "preview.location.focus",
                CommandScopeRequirement::Preview,
                CommandRoute::PreviewFocusLocation,
                Some("⌘L"),
            ),
            (
                "preview.back",
                CommandScopeRequirement::Preview,
                CommandRoute::PreviewBack,
                Some("⌘["),
            ),
            (
                "preview.forward",
                CommandScopeRequirement::Preview,
                CommandRoute::PreviewForward,
                Some("⌘]"),
            ),
            (
                "preview.reload",
                CommandScopeRequirement::Preview,
                CommandRoute::PreviewReload,
                Some("⌘R"),
            ),
            (
                "preview.clear-website-data",
                CommandScopeRequirement::Application,
                CommandRoute::PreviewClearWebsiteData,
                None,
            ),
            (
                "files.open-in-preview",
                CommandScopeRequirement::SelectedFile,
                CommandRoute::PreviewOpenSelectedFile,
                None,
            ),
        ];

        for (id, scope, route, shortcut) in cases {
            let descriptor = registry.descriptor(CommandId(id)).unwrap();
            assert_eq!(descriptor.owner, CommandOwner::Preview);
            assert_eq!(descriptor.scope, scope);
            assert_eq!(descriptor.route, route);
            assert!(matches!(
                descriptor.native_menu,
                NativeMenuVisibility::Placed(NativeMenuPlacement {
                    menu: NativeMenu::Preview,
                    ..
                })
            ));
            assert_eq!(
                descriptor.default_shortcut.map(|binding| binding.display),
                shortcut
            );
        }
    }

    #[test]
    fn edit_shortcuts_are_owned_only_by_registry_descriptors() {
        let registry = CommandRegistry::new();
        for (id, display) in [
            ("edit.undo", "⌘Z"),
            ("edit.redo", "⌘⇧Z"),
            ("edit.copy", "⌘C"),
            ("edit.paste", "⌘V"),
            ("edit.select-all", "⌘A"),
            ("editor.find", "⌘F"),
        ] {
            assert_eq!(
                registry
                    .descriptor(CommandId(id))
                    .and_then(|descriptor| descriptor.default_shortcut)
                    .map(|shortcut| shortcut.display),
                Some(display)
            );
        }
    }

    #[test]
    fn production_command_catalog_covers_every_feature_owner() {
        let registry = CommandRegistry::new();
        for id in [
            "application.preferences.open",
            "project.retarget",
            "inspector.agent-sessions.show",
            "pane.split.right",
            "pane.agent.opencode.new",
            "files.markdown.preview",
            "agents.session.focus-or-resume",
            "git.selected.stage",
            "git.branch.choose",
            "git.delete-all-untracked",
            "git.merge.continue",
            "git.upstream.configure",
        ] {
            assert!(registry.descriptor(CommandId(id)).is_some(), "missing {id}");
        }
        let owners = registry
            .descriptors()
            .iter()
            .map(|descriptor| descriptor.owner)
            .collect::<HashSet<_>>();
        for owner in [
            CommandOwner::Shell,
            CommandOwner::Project,
            CommandOwner::Inspector,
            CommandOwner::Workbench,
            CommandOwner::Files,
            CommandOwner::Agents,
            CommandOwner::Git,
        ] {
            assert!(owners.contains(&owner));
        }
    }

    #[test]
    fn file_context_commands_are_registry_owned_and_exact_scope_aware() {
        let registry = CommandRegistry::new();
        let open = registry
            .descriptor(CommandId("files.open-selected"))
            .expect("file context menu must use a registered open command");
        assert_eq!(open.owner, CommandOwner::Files);
        assert_eq!(open.scope, CommandScopeRequirement::SelectedFile);
        assert_eq!(open.route, CommandRoute::OpenSelectedPath);
        assert!(matches!(
            open.native_menu,
            NativeMenuVisibility::Placed(NativeMenuPlacement {
                menu: NativeMenu::File,
                ..
            })
        ));

        for id in [
            "files.open-in-preview",
            "files.create-file",
            "files.create-folder",
            "files.rename-selected",
            "files.delete-selected",
        ] {
            assert!(
                registry.descriptor(CommandId(id)).is_some(),
                "file context command {id} must remain registry-owned"
            );
        }
    }

    #[test]
    fn default_shortcuts_are_unique_and_match_exact_modifiers() {
        let registry = CommandRegistry::new();
        let mut shortcuts = HashSet::new();
        for descriptor in registry.descriptors() {
            if let Some(shortcut) = descriptor.default_shortcut {
                assert!(shortcuts.insert((shortcut.key, shortcut.modifiers)));
            }
        }
        let palette = registry
            .descriptor(CommandId("application.command-palette.toggle"))
            .unwrap()
            .default_shortcut
            .unwrap();
        let key = keyboard::Key::Character("p".into());
        assert!(palette.matches(
            &key,
            keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT,
        ));
        assert!(!palette.matches(&key, keyboard::Modifiers::COMMAND));

        let preferences = registry
            .descriptor(CommandId("application.preferences.open"))
            .unwrap()
            .default_shortcut
            .unwrap();
        let comma = keyboard::Key::Character(",".into());
        assert_eq!(preferences.display, "⌘,");
        assert!(preferences.matches(&comma, keyboard::Modifiers::COMMAND));
        assert!(!preferences.matches(&comma, keyboard::Modifiers::empty()));
    }

    #[test]
    fn configured_shortcuts_support_override_unbind_reset_and_conflict_detection() {
        let registry = CommandRegistry::new();
        let mut config = CandidateConfig::default();
        let palette = CommandId("application.command-palette.toggle");
        let split_right = CommandId("pane.split.right");
        let split_down = CommandId("pane.split.down");
        let binding = ShortcutChordConfig {
            key: "d".into(),
            modifiers: ShortcutModifiersConfig {
                control: true,
                ..ShortcutModifiersConfig::default()
            },
        };

        registry
            .set_shortcut_override(&mut config, palette, None)
            .unwrap();
        assert!(
            registry
                .descriptor(palette)
                .unwrap()
                .effective_shortcut(&config)
                .is_none()
        );
        registry
            .set_shortcut_override(&mut config, split_right, Some(binding.clone()))
            .unwrap();
        assert!(
            registry
                .set_shortcut_override(&mut config, split_down, Some(binding.clone()))
                .unwrap_err()
                .contains("Split Right")
        );

        config.shortcut_overrides.insert(
            split_down.0.into(),
            ShortcutOverride {
                binding: Some(binding),
            },
        );
        assert_eq!(registry.shortcut_conflicts(&config).len(), 1);
        registry.reset_shortcut(&mut config, palette);
        assert!(
            registry
                .descriptor(palette)
                .unwrap()
                .effective_shortcut(&config)
                .is_some()
        );
    }

    #[test]
    fn shortcut_capture_rejects_modifier_only_keys_and_formats_named_keys() {
        let modifier = keyboard::Key::Named(keyboard::key::Named::Shift);
        assert!(shortcut_from_event(&modifier, keyboard::Modifiers::SHIFT).is_none());
        let arrow = shortcut_from_event(
            &keyboard::Key::Named(keyboard::key::Named::ArrowUp),
            keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT,
        )
        .unwrap();
        assert_eq!(shortcut_display(&arrow), "⌃⇧↑");
        assert!(shortcut_requires_interception_warning(&arrow));
        assert!(shortcut_matches(
            &arrow,
            &keyboard::Key::Named(keyboard::key::Named::ArrowUp),
            keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT,
        ));
    }

    #[test]
    fn empty_palette_query_is_grouped_then_alphabetical() {
        let matches = CommandRegistry::new().matching_descriptors("");
        assert!(matches.windows(2).all(|pair| {
            let left = &pair[0].0;
            let right = &pair[1].0;
            left.category < right.category
                || (left.category == right.category && left.label <= right.label)
        }));
    }

    #[test]
    fn keyboard_navigation_skips_disabled_commands_and_wraps() {
        let commands = [
            CommandAvailability::Enabled,
            CommandAvailability::Disabled("unavailable".to_owned()),
            CommandAvailability::Enabled,
        ];
        assert_eq!(next_enabled_index(&commands, 0, 1), Some(2));
        assert_eq!(next_enabled_index(&commands, 2, 1), Some(0));
        assert_eq!(next_enabled_index(&commands, 0, -1), Some(2));
        assert_eq!(
            next_enabled_index(
                &[CommandAvailability::Disabled("unavailable".to_owned())],
                0,
                1,
            ),
            None
        );
    }
}
