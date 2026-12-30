use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::documents::{DocumentId, EditorViewId};
use crate::files::MarkdownPresentation;
use crate::persistence::{
    CandidateConfig, PersistedAgentSessionsPresentation, PersistedAgentTab, PersistedEditorView,
    PersistedFiles, PersistedGeneralPane, PersistedGit, PersistedInspectorContext,
    PersistedInspectorPreviews, PersistedLayoutNode, PersistedProject, PersistedProjectWorkbench,
    PersistedTerminalTab, PersistedWorkspace, PersistedWorkspaceTab, PersistedWorkspaceTabEntry,
    ShortcutChordConfig, ShortcutModifiersConfig, ShortcutOverride, WORKSPACE_SCHEMA_VERSION,
};
use crate::ui::layout::{InspectorIntent, InspectorUtilityIntent};
use crate::workspace::{InspectorMode, InspectorScopeSource, WorkspaceTabId};
use crate::workspace::{SplitAxis, WorkspaceLayoutNode, WorkspacePaneId};

const LONG_TAB_FIXTURE_PATH: &str =
    "src/workbench_inspector_navigation_and_responsive_layout_contract.rs";
pub const EDITOR_DOCUMENT_VIEWS_README: &str = "# Iced Alpha\n\nRepository-backed terminal, Files, and Git fixture.\n\nThis line is modified.\n";
pub const EDITOR_DOCUMENT_VIEWS_SOURCE: &str = r#"fn main() {
    let scenarios = [
        "shared document",
        "independent cursor",
        "exact focus transfer",
    ];

    for scenario in scenarios {
        println!("reviewing {scenario}");
    }
}
"#;

pub const LAYER_4_TERMINAL_A: WorkspacePaneId = WorkspacePaneId(101);
pub const LAYER_4_TERMINAL_B: WorkspacePaneId = WorkspacePaneId(102);
pub const LAYER_4_FILES_A: WorkspacePaneId = WorkspacePaneId(201);
pub const LAYER_4_FILES_B: WorkspacePaneId = WorkspacePaneId(202);
pub const LAYER_4_GIT: WorkspacePaneId = WorkspacePaneId(203);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Normal,
    Project(PathBuf),
    UiFixture {
        root: PathBuf,
        workbench_scenario: Option<WorkbenchPreviewScenario>,
    },
    DesignLab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkbenchPreviewScenario {
    CurrentSingleTerminal,
    TerminalWorkspaceOwnership,
    TerminalWorkspacesTwoLive,
    TerminalMouseProtocol,
    TerminalPerformance,
    TerminalTuiCompatibility,
    ZshCommandHistoryContinuity,
    InspectorWorkspaceOwnership,
    InspectorContextFollowing,
    EditorDocumentViews,
    HeterogeneousPaneTabs,
    PaneInteractionLifecycle,
    EmptyPaneLifecycle,
    ComprehensiveCommandSurfaces,
    PreferencesCommandConfiguration,
    FinalCommandAccess,
    GitRepositoryOnboarding,
    FinalUxStabilizationGateC,
    ScalableProjectFiles,
    StableReleaseProductization,
    PreviewTabsAndWebSurfaces,
    UltraDuskThemeSystem,
    MarkdownLanguageModes,
    MarkdownLanguageOverridePersistence,
    AgentTabs,
    AgentSessions,
    NativeWindowSystem,
    WorkbenchShellTerminal,
    WorkbenchShellFilesEmpty,
    WorkbenchShellFilesOne,
    WorkbenchShellFilesMany,
    WorkbenchShellFilesOverflow,
    WorkbenchShellFilesReview,
    WorkbenchShellGit,
    GitReviewFeed,
    GitProgressiveCatalog,
    GitHunkActions,
    GitRepositoryOperations,
    GitRemoteSynchronization,
    WorkbenchShellNoGit,
    WorkspaceGridTwoTerminals,
    WorkspaceGridTerminalFilesGit,
    WorkspaceGridTwoFiles,
}

impl WorkbenchPreviewScenario {
    #[cfg(test)]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CurrentSingleTerminal => "current-single-terminal",
            Self::TerminalWorkspaceOwnership => "terminal-workspace-ownership",
            Self::TerminalWorkspacesTwoLive => "terminal-workspaces-two-live",
            Self::TerminalMouseProtocol => "terminal-mouse-protocol",
            Self::TerminalPerformance => "terminal-performance",
            Self::TerminalTuiCompatibility => "terminal-tui-compatibility",
            Self::ZshCommandHistoryContinuity => "zsh-command-history-continuity",
            Self::InspectorWorkspaceOwnership => "inspector-workspace-ownership",
            Self::InspectorContextFollowing => "inspector-context-following",
            Self::EditorDocumentViews => "editor-document-views",
            Self::HeterogeneousPaneTabs => "heterogeneous-pane-tabs",
            Self::PaneInteractionLifecycle => "pane-interaction-lifecycle",
            Self::EmptyPaneLifecycle => "empty-pane-lifecycle",
            Self::ComprehensiveCommandSurfaces => "comprehensive-command-surfaces",
            Self::PreferencesCommandConfiguration => "preferences-command-configuration",
            Self::FinalCommandAccess => "final-command-access",
            Self::GitRepositoryOnboarding => "git-repository-onboarding",
            Self::FinalUxStabilizationGateC => "final-ux-stabilization-gate-c",
            Self::ScalableProjectFiles => "scalable-project-files",
            Self::StableReleaseProductization => "stable-release-productization",
            Self::PreviewTabsAndWebSurfaces => "release-0-4a-preview-tabs-and-web-surfaces",
            Self::UltraDuskThemeSystem => "release-0-4-ultra-dusk-theme-system",
            Self::MarkdownLanguageModes => "release-0-4-markdown-language-modes",
            Self::MarkdownLanguageOverridePersistence => {
                "release-0-4-markdown-language-override-persistence"
            }
            Self::AgentTabs => "agent-tabs",
            Self::AgentSessions => "agent-sessions",
            Self::NativeWindowSystem => "native-window-system",
            Self::WorkbenchShellTerminal => "workbench-shell-terminal",
            Self::WorkbenchShellFilesEmpty => "workbench-shell-files-empty",
            Self::WorkbenchShellFilesOne => "workbench-shell-files-one",
            Self::WorkbenchShellFilesMany => "workbench-shell-files-many",
            Self::WorkbenchShellFilesOverflow => "workbench-shell-files-overflow",
            Self::WorkbenchShellFilesReview => "workbench-shell-files-review",
            Self::WorkbenchShellGit => "workbench-shell-git",
            Self::GitReviewFeed => "git-review-feed",
            Self::GitProgressiveCatalog => "git-progressive-catalog",
            Self::GitHunkActions => "git-hunk-actions",
            Self::GitRepositoryOperations => "git-repository-operations",
            Self::GitRemoteSynchronization => "git-remote-synchronization",
            Self::WorkbenchShellNoGit => "workbench-shell-no-git",
            Self::WorkspaceGridTwoTerminals => "workspace-grid-two-terminals",
            Self::WorkspaceGridTerminalFilesGit => "workspace-grid-terminal-files-git",
            Self::WorkspaceGridTwoFiles => "workspace-grid-two-files",
        }
    }

    pub const fn inspector(self) -> Option<FixtureInspector> {
        match self {
            Self::WorkbenchShellFilesEmpty
            | Self::WorkbenchShellFilesOne
            | Self::WorkbenchShellFilesMany
            | Self::WorkbenchShellFilesOverflow
            | Self::WorkbenchShellFilesReview => Some(FixtureInspector::Files),
            Self::ScalableProjectFiles => Some(FixtureInspector::Files),
            Self::MarkdownLanguageModes | Self::MarkdownLanguageOverridePersistence => {
                Some(FixtureInspector::Files)
            }
            Self::WorkbenchShellGit
            | Self::GitReviewFeed
            | Self::GitProgressiveCatalog
            | Self::GitHunkActions
            | Self::GitRepositoryOperations
            | Self::GitRemoteSynchronization
            | Self::GitRepositoryOnboarding
            | Self::FinalUxStabilizationGateC
            | Self::StableReleaseProductization
            | Self::WorkbenchShellNoGit => Some(FixtureInspector::Git),
            Self::CurrentSingleTerminal
            | Self::TerminalWorkspaceOwnership
            | Self::TerminalWorkspacesTwoLive
            | Self::TerminalMouseProtocol
            | Self::TerminalPerformance
            | Self::TerminalTuiCompatibility
            | Self::ZshCommandHistoryContinuity
            | Self::InspectorWorkspaceOwnership
            | Self::InspectorContextFollowing
            | Self::EditorDocumentViews
            | Self::HeterogeneousPaneTabs
            | Self::PaneInteractionLifecycle
            | Self::EmptyPaneLifecycle
            | Self::PreviewTabsAndWebSurfaces
            | Self::UltraDuskThemeSystem
            | Self::ComprehensiveCommandSurfaces
            | Self::PreferencesCommandConfiguration
            | Self::FinalCommandAccess
            | Self::AgentTabs
            | Self::AgentSessions
            | Self::NativeWindowSystem
            | Self::WorkbenchShellTerminal
            | Self::WorkspaceGridTwoTerminals
            | Self::WorkspaceGridTerminalFilesGit
            | Self::WorkspaceGridTwoFiles => None,
        }
    }

    pub const fn project_directory(self) -> Option<&'static str> {
        match self {
            Self::WorkbenchShellNoGit => Some("iced-beta"),
            Self::TerminalWorkspacesTwoLive => Some("iced-alpha"),
            Self::TerminalMouseProtocol => Some("iced-alpha"),
            Self::TerminalPerformance => Some("iced-alpha"),
            Self::TerminalTuiCompatibility => Some("terminal-tui-compatibility"),
            Self::ZshCommandHistoryContinuity => Some("zsh-command-history-continuity"),
            Self::InspectorWorkspaceOwnership => Some("iced-alpha"),
            Self::InspectorContextFollowing => Some("iced-alpha"),
            Self::EditorDocumentViews => Some("iced-alpha"),
            Self::HeterogeneousPaneTabs => Some("iced-alpha"),
            Self::PaneInteractionLifecycle => Some("iced-alpha"),
            Self::EmptyPaneLifecycle => Some("iced-alpha"),
            Self::ComprehensiveCommandSurfaces => Some("command-surfaces-git"),
            Self::PreferencesCommandConfiguration => Some("preferences-command-configuration"),
            Self::FinalCommandAccess => Some("final-command-access-open"),
            Self::GitRepositoryOnboarding => Some("git-onboarding-plain"),
            Self::FinalUxStabilizationGateC => Some("final-ux-stabilization-gate-c"),
            Self::ScalableProjectFiles => Some("scalable-project-files"),
            Self::StableReleaseProductization => Some("stable-release-productization"),
            Self::PreviewTabsAndWebSurfaces => Some("preview-tabs-and-web-surfaces"),
            Self::UltraDuskThemeSystem => Some("ultra-dusk-theme-system"),
            Self::MarkdownLanguageModes => Some("markdown-language-modes"),
            Self::MarkdownLanguageOverridePersistence => {
                Some("markdown-language-override-persistence")
            }
            Self::AgentTabs => Some("iced-alpha"),
            Self::AgentSessions => Some("iced-alpha"),
            Self::WorkbenchShellFilesEmpty
            | Self::WorkbenchShellFilesOne
            | Self::WorkbenchShellFilesMany
            | Self::WorkbenchShellFilesOverflow
            | Self::WorkbenchShellGit => Some("iced-alpha"),
            Self::GitReviewFeed => Some("git-review-main"),
            Self::GitProgressiveCatalog => Some("git-progressive-catalog"),
            Self::GitHunkActions => Some("git-hunk-actions"),
            Self::GitRepositoryOperations => Some("git-repository-operations"),
            Self::GitRemoteSynchronization => Some("git-remote-behind"),
            Self::WorkbenchShellFilesReview => Some("files-empty"),
            Self::CurrentSingleTerminal
            | Self::TerminalWorkspaceOwnership
            | Self::NativeWindowSystem
            | Self::WorkbenchShellTerminal
            | Self::WorkspaceGridTwoTerminals
            | Self::WorkspaceGridTerminalFilesGit
            | Self::WorkspaceGridTwoFiles => None,
        }
    }

    pub const fn files_to_open(self) -> &'static [&'static str] {
        match self {
            Self::WorkbenchShellFilesOne => &["README.md"],
            Self::WorkbenchShellFilesMany => &[
                "README.md",
                "src/main.rs",
                "src/lib.rs",
                LONG_TAB_FIXTURE_PATH,
            ],
            Self::WorkbenchShellFilesOverflow => &[
                "README.md",
                "src/main.rs",
                "src/lib.rs",
                "src/workspace.rs",
                "src/inspector.rs",
                "src/git.rs",
                "src/files.rs",
                "src/theme.rs",
            ],
            Self::WorkspaceGridTerminalFilesGit => &["README.md"],
            Self::WorkspaceGridTwoFiles => &["README.md", "src/workspace.rs"],
            Self::FinalUxStabilizationGateC => &["selection-contract.md"],
            Self::ScalableProjectFiles => &["README.md", "src/main.rs"],
            Self::StableReleaseProductization => &["README.md"],
            Self::PreviewTabsAndWebSurfaces => &["README.md"],
            Self::UltraDuskThemeSystem => &["README.md", "src/theme.rs"],
            Self::MarkdownLanguageModes => &[
                "README.md",
                "rules.mdc",
                "toml-front-matter.md",
                "non-leading.md",
                "unclosed.md",
                "unknown.notes",
                "boundary.mdx",
                "src/main.rs",
                "plain.txt",
            ],
            Self::MarkdownLanguageOverridePersistence => &["unknown.notes"],
            Self::WorkbenchShellFilesReview => &[],
            Self::CurrentSingleTerminal
            | Self::TerminalWorkspaceOwnership
            | Self::TerminalWorkspacesTwoLive
            | Self::TerminalMouseProtocol
            | Self::TerminalPerformance
            | Self::TerminalTuiCompatibility
            | Self::ZshCommandHistoryContinuity
            | Self::InspectorWorkspaceOwnership
            | Self::InspectorContextFollowing
            | Self::EditorDocumentViews
            | Self::HeterogeneousPaneTabs
            | Self::PaneInteractionLifecycle
            | Self::EmptyPaneLifecycle
            | Self::ComprehensiveCommandSurfaces
            | Self::PreferencesCommandConfiguration
            | Self::FinalCommandAccess
            | Self::GitRepositoryOnboarding
            | Self::AgentTabs
            | Self::AgentSessions
            | Self::NativeWindowSystem
            | Self::WorkbenchShellTerminal
            | Self::WorkbenchShellFilesEmpty
            | Self::WorkbenchShellGit
            | Self::GitReviewFeed
            | Self::GitProgressiveCatalog
            | Self::GitHunkActions
            | Self::GitRepositoryOperations
            | Self::GitRemoteSynchronization
            | Self::WorkbenchShellNoGit
            | Self::WorkspaceGridTwoTerminals => &[],
        }
    }

    pub const fn uses_native_chrome(self) -> bool {
        !matches!(self, Self::CurrentSingleTerminal)
    }

    pub const fn is_terminal_workspace_candidate(self) -> bool {
        matches!(
            self,
            Self::TerminalWorkspaceOwnership
                | Self::TerminalWorkspacesTwoLive
                | Self::TerminalMouseProtocol
                | Self::TerminalPerformance
                | Self::TerminalTuiCompatibility
                | Self::ZshCommandHistoryContinuity
                | Self::GitRepositoryOnboarding
                | Self::FinalUxStabilizationGateC
                | Self::PreviewTabsAndWebSurfaces
                | Self::UltraDuskThemeSystem
                | Self::MarkdownLanguageModes
                | Self::MarkdownLanguageOverridePersistence
        )
    }

    pub const fn is_multi_terminal_workspace_candidate(self) -> bool {
        matches!(self, Self::TerminalWorkspacesTwoLive)
    }

    pub const fn is_inspector_workspace_ownership_candidate(self) -> bool {
        matches!(self, Self::InspectorWorkspaceOwnership)
    }

    pub const fn is_inspector_context_following_candidate(self) -> bool {
        matches!(self, Self::InspectorContextFollowing)
    }

    pub const fn is_editor_document_views_candidate(self) -> bool {
        matches!(
            self,
            Self::EditorDocumentViews | Self::FinalUxStabilizationGateC
        )
    }

    pub const fn is_heterogeneous_pane_tabs_candidate(self) -> bool {
        matches!(
            self,
            Self::HeterogeneousPaneTabs
                | Self::PaneInteractionLifecycle
                | Self::EmptyPaneLifecycle
                | Self::ComprehensiveCommandSurfaces
                | Self::FinalCommandAccess
                | Self::FinalUxStabilizationGateC
                | Self::MarkdownLanguageModes
        )
    }

    pub const fn is_empty_pane_lifecycle_candidate(self) -> bool {
        matches!(self, Self::EmptyPaneLifecycle)
    }

    pub const fn is_pane_interaction_lifecycle_candidate(self) -> bool {
        matches!(
            self,
            Self::PaneInteractionLifecycle | Self::FinalUxStabilizationGateC
        )
    }

    pub const fn is_comprehensive_command_surfaces_candidate(self) -> bool {
        matches!(self, Self::ComprehensiveCommandSurfaces)
    }

    pub const fn is_agent_tabs_candidate(self) -> bool {
        matches!(
            self,
            Self::AgentTabs
                | Self::AgentSessions
                | Self::ComprehensiveCommandSurfaces
                | Self::UltraDuskThemeSystem
        )
    }

    pub const fn is_preview_tabs_candidate(self) -> bool {
        matches!(
            self,
            Self::PreviewTabsAndWebSurfaces | Self::UltraDuskThemeSystem
        )
    }

    pub const fn is_agent_sessions_candidate(self) -> bool {
        matches!(self, Self::AgentSessions)
    }

    pub const fn is_git_progressive_catalog_candidate(self) -> bool {
        matches!(self, Self::GitProgressiveCatalog)
    }

    pub const fn is_git_hunk_actions_candidate(self) -> bool {
        matches!(self, Self::GitHunkActions)
    }

    pub const fn is_git_repository_operations_candidate(self) -> bool {
        matches!(self, Self::GitRepositoryOperations)
    }

    pub const fn is_git_remote_synchronization_candidate(self) -> bool {
        matches!(self, Self::GitRemoteSynchronization)
    }

    pub const fn is_workspace_grid(self) -> bool {
        matches!(
            self,
            Self::WorkspaceGridTwoTerminals
                | Self::WorkspaceGridTerminalFilesGit
                | Self::WorkspaceGridTwoFiles
        )
    }

    pub fn files_for_project(self, project: &str) -> Option<&'static [&'static str]> {
        if !matches!(self, Self::WorkbenchShellFilesReview) {
            return None;
        }
        match project {
            "files-empty" => Some(&[]),
            "files-one" => Some(&["README.md"]),
            "files-many" => Some(&[
                "README.md",
                "docs/architecture.md",
                "src/main.rs",
                "src/lib.rs",
                "CHANGELOG.md",
            ]),
            "files-overflow" => Some(&[
                "README.md",
                "docs/architecture.md",
                "notes/review.md",
                "CHANGELOG.md",
                "src/main.rs",
                "src/lib.rs",
                "src/workspace.rs",
                "src/inspector.rs",
                "src/git.rs",
                "src/files.rs",
                "src/theme.rs",
                "src/persistence.rs",
            ]),
            _ => None,
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value {
            "current-single-terminal" => Ok(Self::CurrentSingleTerminal),
            "terminal-workspace-ownership" => Ok(Self::TerminalWorkspaceOwnership),
            "terminal-workspaces-two-live" => Ok(Self::TerminalWorkspacesTwoLive),
            "terminal-mouse-protocol" => Ok(Self::TerminalMouseProtocol),
            "terminal-performance" => Ok(Self::TerminalPerformance),
            "terminal-tui-compatibility" => Ok(Self::TerminalTuiCompatibility),
            "zsh-command-history-continuity" => Ok(Self::ZshCommandHistoryContinuity),
            "inspector-workspace-ownership" => Ok(Self::InspectorWorkspaceOwnership),
            "inspector-context-following" => Ok(Self::InspectorContextFollowing),
            "editor-document-views" => Ok(Self::EditorDocumentViews),
            "heterogeneous-pane-tabs" => Ok(Self::HeterogeneousPaneTabs),
            "pane-interaction-lifecycle" => Ok(Self::PaneInteractionLifecycle),
            "empty-pane-lifecycle" => Ok(Self::EmptyPaneLifecycle),
            "comprehensive-command-surfaces" => Ok(Self::ComprehensiveCommandSurfaces),
            "preferences-command-configuration" => Ok(Self::PreferencesCommandConfiguration),
            "final-command-access" => Ok(Self::FinalCommandAccess),
            "git-repository-onboarding" => Ok(Self::GitRepositoryOnboarding),
            "final-ux-stabilization-gate-c" => Ok(Self::FinalUxStabilizationGateC),
            "scalable-project-files" => Ok(Self::ScalableProjectFiles),
            "stable-release-productization" => Ok(Self::StableReleaseProductization),
            "release-0-4a-preview-tabs-and-web-surfaces" => Ok(Self::PreviewTabsAndWebSurfaces),
            "release-0-4-ultra-dusk-theme-system" => Ok(Self::UltraDuskThemeSystem),
            "release-0-4-markdown-language-modes" => Ok(Self::MarkdownLanguageModes),
            "release-0-4-markdown-language-override-persistence" => {
                Ok(Self::MarkdownLanguageOverridePersistence)
            }
            "agent-tabs" => Ok(Self::AgentTabs),
            "agent-sessions" => Ok(Self::AgentSessions),
            "native-window-system" => Ok(Self::NativeWindowSystem),
            "workbench-shell-terminal" => Ok(Self::WorkbenchShellTerminal),
            "workbench-shell-inspector" | "workbench-shell-files-one" => {
                Ok(Self::WorkbenchShellFilesOne)
            }
            "workbench-shell-files-empty" => Ok(Self::WorkbenchShellFilesEmpty),
            "workbench-shell-files-many" => Ok(Self::WorkbenchShellFilesMany),
            "workbench-shell-files-overflow" => Ok(Self::WorkbenchShellFilesOverflow),
            "workbench-shell-files-review" => Ok(Self::WorkbenchShellFilesReview),
            "workbench-shell-git" => Ok(Self::WorkbenchShellGit),
            "git-review-feed" => Ok(Self::GitReviewFeed),
            "git-progressive-catalog" => Ok(Self::GitProgressiveCatalog),
            "git-hunk-actions" => Ok(Self::GitHunkActions),
            "git-repository-operations" => Ok(Self::GitRepositoryOperations),
            "git-remote-synchronization" => Ok(Self::GitRemoteSynchronization),
            "workbench-shell-no-git" => Ok(Self::WorkbenchShellNoGit),
            "workspace-grid-two-terminals" => Ok(Self::WorkspaceGridTwoTerminals),
            "workspace-grid-terminal-files-git" => Ok(Self::WorkspaceGridTerminalFilesGit),
            "workspace-grid-two-files" => Ok(Self::WorkspaceGridTwoFiles),
            _ => bail!(
                "unknown workbench preview scenario {value:?}; expected one of: \
                 current-single-terminal, terminal-workspace-ownership, \
                 terminal-workspaces-two-live, terminal-mouse-protocol, terminal-performance, terminal-tui-compatibility, zsh-command-history-continuity, \
                 inspector-workspace-ownership, inspector-context-following, \
                 editor-document-views, heterogeneous-pane-tabs, pane-interaction-lifecycle, empty-pane-lifecycle, comprehensive-command-surfaces, preferences-command-configuration, final-command-access, git-repository-onboarding, agent-tabs, agent-sessions, native-window-system, \
                 final-ux-stabilization-gate-c, release-0-4a-preview-tabs-and-web-surfaces, release-0-4-markdown-language-modes, release-0-4-markdown-language-override-persistence, \
                 workbench-shell-files-empty, workbench-shell-files-one, \
                 workbench-shell-files-many, workbench-shell-files-overflow, \
                 workbench-shell-files-review, \
                 workbench-shell-git, git-review-feed, git-progressive-catalog, git-hunk-actions, git-repository-operations, git-remote-synchronization, workbench-shell-no-git, \
                 workspace-grid-two-terminals, workspace-grid-terminal-files-git, \
                 workspace-grid-two-files"
            ),
        }
    }

    pub fn workspace_grid_layout(self) -> Option<WorkspaceLayoutNode> {
        match self {
            Self::WorkspaceGridTwoTerminals => Some(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_TERMINAL_A)),
                second: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_TERMINAL_B)),
            }),
            Self::WorkspaceGridTerminalFilesGit => Some(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_TERMINAL_A)),
                second: Box::new(WorkspaceLayoutNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratio: 0.5,
                    first: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_FILES_A)),
                    second: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_GIT)),
                }),
            }),
            Self::WorkspaceGridTwoFiles => Some(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_FILES_A)),
                second: Box::new(WorkspaceLayoutNode::Leaf(LAYER_4_FILES_B)),
            }),
            _ => None,
        }
    }

    pub const fn workspace_pane_kind(
        self,
        pane_id: WorkspacePaneId,
    ) -> Option<FixtureWorkspacePaneKind> {
        match (self, pane_id) {
            (
                Self::WorkspaceGridTwoTerminals | Self::WorkspaceGridTerminalFilesGit,
                LAYER_4_TERMINAL_A,
            ) => Some(FixtureWorkspacePaneKind::TerminalA),
            (Self::WorkspaceGridTwoTerminals, LAYER_4_TERMINAL_B) => {
                Some(FixtureWorkspacePaneKind::TerminalB)
            }
            (
                Self::WorkspaceGridTerminalFilesGit | Self::WorkspaceGridTwoFiles,
                LAYER_4_FILES_A,
            ) => Some(FixtureWorkspacePaneKind::FilesA),
            (Self::WorkspaceGridTwoFiles, LAYER_4_FILES_B) => {
                Some(FixtureWorkspacePaneKind::FilesB)
            }
            (Self::WorkspaceGridTerminalFilesGit, LAYER_4_GIT) => {
                Some(FixtureWorkspacePaneKind::Git)
            }
            _ => None,
        }
    }

    pub const fn workspace_grid_initial_pane(self) -> Option<WorkspacePaneId> {
        match self {
            Self::WorkspaceGridTwoTerminals | Self::WorkspaceGridTerminalFilesGit => {
                Some(LAYER_4_TERMINAL_A)
            }
            Self::WorkspaceGridTwoFiles => Some(LAYER_4_FILES_A),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureWorkspacePaneKind {
    TerminalA,
    TerminalB,
    FilesA,
    FilesB,
    Git,
}

impl FixtureWorkspacePaneKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::TerminalA => "shell · api",
            Self::TerminalB => "shell · tests",
            Self::FilesA => "README.md",
            Self::FilesB => "workspace.rs",
            Self::Git => "Working Tree",
        }
    }

    pub const fn status(self) -> &'static str {
        match self {
            Self::TerminalA => "~/Development/fixture/api",
            Self::TerminalB => "~/Development/fixture/tests",
            Self::FilesA => "Ln 18, Col 7   UTF-8   LF",
            Self::FilesB => "Ln 42, Col 12   UTF-8   LF",
            Self::Git => "main   4 changes",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureInspector {
    Files,
    Git,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureSurface {
    InspectorUtility,
    CommandPalette,
    Confirmation,
    Preferences,
    Projects,
    QuickOpen,
    ProjectPicker,
}

impl LaunchMode {
    pub fn from_args() -> Result<Self> {
        Self::from_arguments(std::env::args().skip(1))
    }

    fn from_arguments(arguments: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut args = arguments.into_iter();
        let mut mode = Self::Normal;
        let mut workbench_scenario = None;
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--project" => {
                    let path = args.next().context("--project requires a directory")?;
                    mode = Self::Project(canonical_directory(Path::new(&path))?);
                }
                "--ui-test-fixture" => {
                    let path = args
                        .next()
                        .context("--ui-test-fixture requires an isolated directory")?;
                    mode = Self::UiFixture {
                        root: PathBuf::from(path),
                        workbench_scenario: None,
                    };
                }
                "--ui-workbench-scenario" => {
                    let scenario = args
                        .next()
                        .context("--ui-workbench-scenario requires a scenario name")?;
                    workbench_scenario = Some(WorkbenchPreviewScenario::parse(&scenario)?);
                }
                "--design-lab" | "--ui-component-gallery" => mode = Self::DesignLab,
                "--theme" => {
                    let _ = args.next();
                }
                _ => {}
            }
        }
        if let Some(workbench_scenario) = workbench_scenario {
            match &mut mode {
                Self::UiFixture {
                    workbench_scenario: configured,
                    ..
                } => *configured = Some(workbench_scenario),
                _ => {
                    bail!(
                        "--ui-workbench-scenario requires --ui-test-fixture so preview state is isolated"
                    );
                }
            }
        }
        Ok(mode)
    }

    pub fn initial_projects(&self) -> Result<Vec<PathBuf>> {
        match self {
            Self::Normal => Ok(Vec::new()),
            Self::Project(path) => Ok(vec![path.clone()]),
            Self::UiFixture {
                root,
                workbench_scenario,
            } => create_fixture(root, *workbench_scenario),
            Self::DesignLab => Ok(vec![std::env::current_dir()?]),
        }
    }

    pub fn is_fixture(&self) -> bool {
        matches!(self, Self::UiFixture { .. } | Self::DesignLab)
    }

    /// Most fixtures are intentionally stateless. This one fixture exercises the
    /// production workspace writer against an explicitly isolated config root.
    pub fn allows_fixture_workspace_persistence(&self) -> bool {
        matches!(
            self,
            Self::UiFixture {
                workbench_scenario: Some(
                    WorkbenchPreviewScenario::MarkdownLanguageOverridePersistence
                ),
                ..
            }
        )
    }

    pub fn fixture_shell(&self) -> Option<PathBuf> {
        match self {
            Self::UiFixture {
                root,
                workbench_scenario: Some(WorkbenchPreviewScenario::TerminalMouseProtocol),
            } => Some(root.join(".mouse-probe")),
            Self::UiFixture {
                root,
                workbench_scenario: Some(WorkbenchPreviewScenario::TerminalPerformance),
            } => Some(root.join(".performance-probe")),
            Self::UiFixture {
                root,
                workbench_scenario: Some(WorkbenchPreviewScenario::TerminalTuiCompatibility),
            } => Some(root.join(".terminal-tui-compatibility")),
            Self::UiFixture {
                root,
                workbench_scenario: Some(WorkbenchPreviewScenario::FinalUxStabilizationGateC),
            } => Some(root.join(".gate-c-terminal-probe")),
            Self::UiFixture {
                workbench_scenario: Some(WorkbenchPreviewScenario::StableReleaseProductization),
                ..
            } => None,
            Self::UiFixture {
                workbench_scenario: Some(scenario),
                ..
            } if scenario.is_terminal_workspace_candidate() => None,
            Self::UiFixture {
                workbench_scenario: Some(WorkbenchPreviewScenario::EditorDocumentViews),
                ..
            } => None,
            Self::UiFixture { root, .. } => Some(root.join(".fixture-shell")),
            _ => None,
        }
    }

    pub fn workbench_scenario(&self) -> Option<WorkbenchPreviewScenario> {
        match self {
            Self::UiFixture {
                workbench_scenario, ..
            } => *workbench_scenario,
            _ => None,
        }
    }
}

pub fn requested_inspector() -> Option<FixtureInspector> {
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--ui-inspector" {
            return match args.next()?.to_ascii_lowercase().as_str() {
                "files" => Some(FixtureInspector::Files),
                "git" => Some(FixtureInspector::Git),
                _ => None,
            };
        }
    }
    None
}

pub fn requested_surface() -> Option<FixtureSurface> {
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--ui-surface" {
            return match args.next()?.to_ascii_lowercase().as_str() {
                "inspector-utility" => Some(FixtureSurface::InspectorUtility),
                "command-palette" => Some(FixtureSurface::CommandPalette),
                "confirmation" => Some(FixtureSurface::Confirmation),
                "preferences" => Some(FixtureSurface::Preferences),
                "projects" => Some(FixtureSurface::Projects),
                "quick-open" => Some(FixtureSurface::QuickOpen),
                "project-picker" => Some(FixtureSurface::ProjectPicker),
                _ => None,
            };
        }
    }
    None
}

pub fn requested_theme() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--theme" {
            return args.next();
        }
    }
    None
}

pub fn requested_inspector_fraction() -> Option<f32> {
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--ui-inspector-fraction" {
            return args
                .next()?
                .parse::<f32>()
                .ok()
                .filter(|fraction| fraction.is_finite());
        }
    }
    None
}

fn create_fixture(
    root: &Path,
    workbench_scenario: Option<WorkbenchPreviewScenario>,
) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(root)
        .with_context(|| format!("failed to create fixture root {}", root.display()))?;
    write_fixture_shell(root)?;
    write_mouse_probe(root)?;
    write_performance_probe(root)?;
    write_terminal_tui_compatibility_probe(root)?;
    write_gate_c_terminal_probe(root)?;
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::TerminalTuiCompatibility)
    ) {
        let project = root.join("terminal-tui-compatibility");
        write_project(
            &project,
            "README.md",
            "# Terminal TUI Compatibility\n\nProduction-backed real-PTY acceptance fixture for Layer 5H.\n",
        )?;
        return Ok(vec![project]);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::ZshCommandHistoryContinuity)
    ) {
        let project = root.join("zsh-command-history-continuity");
        write_project(
            &project,
            "README.md",
            "# Zsh Command History Continuity\n\nProduction-backed interactive Zsh acceptance fixture for Layer 5D. The launch adapter supplies an isolated home and reuses it across two signed-app launches.\n",
        )?;
        let report = serde_json::json!({
            "schema_version": 1,
            "fixture": "zsh-command-history-continuity",
            "transport": "production-real-pty",
            "shell": "interactive-zsh",
            "home_policy": "isolated-and-reused-across-two-launches",
            "content_policy": "no command text, credentials, terminal output, or shell history contents",
            "checks": {
                "first_launch_append": "not-run",
                "second_launch_up_arrow": "not-run",
                "second_launch_ctrl_r": "not-run",
                "concurrent_tab_isolation": "not-run",
                "future_tab_import": "not-run"
            }
        });
        fs::write(
            root.join("zsh-command-history-continuity-report.json"),
            serde_json::to_vec_pretty(&report)?,
        )?;
        return Ok(vec![project]);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::WorkbenchShellFilesReview)
    ) {
        return create_files_review_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::GitReviewFeed)
    ) {
        return create_git_review_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::GitProgressiveCatalog)
    ) {
        return create_git_progressive_catalog_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::GitHunkActions)
    ) {
        return create_git_hunk_actions_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::GitRepositoryOperations)
    ) {
        return create_git_repository_operations_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::GitRemoteSynchronization)
    ) {
        return create_git_remote_synchronization_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::ComprehensiveCommandSurfaces)
    ) {
        return create_comprehensive_command_surfaces_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::PreferencesCommandConfiguration)
    ) {
        return create_preferences_command_configuration_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::FinalCommandAccess)
    ) {
        return create_final_command_access_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::GitRepositoryOnboarding)
    ) {
        return create_git_repository_onboarding_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::FinalUxStabilizationGateC)
    ) {
        return create_final_ux_stabilization_gate_c_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::ScalableProjectFiles)
    ) {
        return create_scalable_project_files_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::StableReleaseProductization)
    ) {
        return prepare_stable_release_productization(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::PreviewTabsAndWebSurfaces)
    ) {
        return create_preview_tabs_and_web_surfaces_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::UltraDuskThemeSystem)
    ) {
        return create_ultra_dusk_theme_system_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::MarkdownLanguageModes)
    ) {
        return create_markdown_language_modes_fixture(root);
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::MarkdownLanguageOverridePersistence)
    ) {
        return create_markdown_language_override_persistence_fixture(root);
    }
    let alpha = root.join("iced-alpha");
    let beta = root.join("iced-beta");
    write_project(
        &alpha,
        "README.md",
        "# Iced Alpha\n\nRepository-backed terminal and Files fixture.\n",
    )?;
    write_project(
        &beta,
        "NOTES.md",
        "# Iced Beta\n\nThis project intentionally has no Git repository.\n",
    )?;
    fs::create_dir_all(beta.join("docs"))?;
    fs::create_dir_all(beta.join("src"))?;
    fs::write(
        beta.join("docs/ownership.md"),
        "# Inspector ownership\n\nFiles presentation remains local to this Inspector.\n",
    )?;
    fs::write(
        beta.join("src/inspector_state.rs"),
        "pub struct InspectorWorkspaceState;\n",
    )?;
    fs::create_dir_all(alpha.join("src"))?;
    fs::create_dir_all(alpha.join("api"))?;
    fs::create_dir_all(alpha.join("tests"))?;
    for (path, contents) in [
        ("src/main.rs", EDITOR_DOCUMENT_VIEWS_SOURCE),
        ("src/lib.rs", "pub mod workspace;\npub mod inspector;\n"),
        ("src/workspace.rs", "pub struct Workspace;\n"),
        (
            "src/inspector.rs",
            "pub enum InspectorMode { Files, Git }\n",
        ),
        ("src/git.rs", "pub struct WorkingTree;\n"),
        ("src/files.rs", "pub struct EditorBuffer;\n"),
        ("src/theme.rs", "pub struct WorkbenchPalette;\n"),
        (
            LONG_TAB_FIXTURE_PATH,
            "pub struct WorkbenchInspectorNavigationAndResponsiveLayoutContract;\n",
        ),
    ] {
        fs::write(alpha.join(path), contents)?;
    }
    if !alpha.join(".git").exists() {
        run_git(&alpha, &["init", "-q"])?;
        run_git(&alpha, &["config", "user.email", "fixture@example.com"])?;
        run_git(&alpha, &["config", "user.name", "Iced Fixture"])?;
        run_git(&alpha, &["add", "-A"])?;
        run_git(&alpha, &["commit", "-q", "-m", "Initial fixture"])?;
    }
    fs::write(alpha.join("README.md"), EDITOR_DOCUMENT_VIEWS_README)?;
    fs::write(alpha.join("UNTRACKED.md"), "# Untracked fixture\n")?;
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::InspectorContextFollowing)
    ) {
        fs::write(
            alpha.join("tests/context_following.rs"),
            "#[test]\nfn inspector_follows_the_active_terminal() {\n    assert!(true);\n}\n",
        )?;
        fs::create_dir_all(alpha.join("api/src"))?;
        fs::write(
            alpha.join("api/README.md"),
            "# API workspace\n\nNested repository used by Inspector Follow Terminal.\n",
        )?;
        fs::write(
            alpha.join("api/src/server.rs"),
            "pub fn serve() { println!(\"api\"); }\n",
        )?;
        if !alpha.join("api/.git").exists() {
            run_git(&alpha.join("api"), &["init", "-q"])?;
            run_git(
                &alpha.join("api"),
                &["config", "user.email", "fixture@example.com"],
            )?;
            run_git(&alpha.join("api"), &["config", "user.name", "Iced Fixture"])?;
            run_git(&alpha.join("api"), &["add", "-A"])?;
            run_git(
                &alpha.join("api"),
                &["commit", "-q", "-m", "Initial API fixture"],
            )?;
        }
        fs::write(
            alpha.join("api/src/server.rs"),
            "pub fn serve() { println!(\"api context changed\"); }\n",
        )?;
        fs::create_dir_all(beta.join("scratch/deep"))?;
        fs::write(
            beta.join("scratch/deep/notes.txt"),
            "This folder intentionally has no Git repository.\n",
        )?;
    }
    if matches!(
        workbench_scenario,
        Some(WorkbenchPreviewScenario::AgentTabs | WorkbenchPreviewScenario::AgentSessions)
    ) {
        write_mock_agent_fixture(root, &alpha)?;
    }
    Ok(vec![beta, alpha])
}

fn create_preview_tabs_and_web_surfaces_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("preview-tabs-and-web-surfaces");
    let site = project.join("preview-site");
    fs::create_dir_all(site.join("assets"))?;
    write_project(
        &project,
        "README.md",
        "# Preview Tabs and Web Surfaces\n\nProduction-backed 0.4A fixture. Run the generated `.preview-server` before reviewing remote navigation.\n",
    )?;
    fs::create_dir_all(project.join("src"))?;
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"Preview fixture companion source\"); }\n",
    )?;
    fs::write(
        site.join("index.html"),
        r#"<!doctype html>
<html><head><meta charset="utf-8"><title>Preview fixture home</title>
<link rel="stylesheet" href="assets/fixture.css"></head>
<body><div class="viewport"><i class="edge edge-nw"></i><i class="edge edge-ne"></i><i class="edge edge-sw"></i><i class="edge edge-se"></i>
<main><h1>Preview fixture</h1><p id="script-state">JavaScript pending</p>
<section class="geometry-diagnostics" aria-label="Live resize geometry markers">
<div class="geometry-square">square</div><div class="geometry-circle">circle</div>
<p class="geometry-copy">Responsive text must reflow without stretching.</p>
</section>
<img src="assets/fixture.svg" alt="fixture image">
<nav><a href="second.html">Navigate in tab</a> · <a href="popup.html" target="_blank">Open related popup</a> · <a href="redirect">Redirect</a></nav>
<p><a href="scrollbar-contrast.html">Contrasting scrollbar gutter</a></p>
<p><a href="download.txt" download>Download with Save As</a> · <a href="http://127.0.0.1:1/">Failed load</a></p>
<button onclick="document.cookie='ultra_preview_fixture=present; SameSite=Lax'; document.querySelector('#cookie').textContent=document.cookie">Set cookie</button>
<output id="cookie"></output>
<p><button onclick="requestMedia('audio')">Request microphone</button> <button onclick="requestMedia('video')">Request camera</button> <output id="permission">No permission requested</output></p>
<script>
document.querySelector('#script-state').textContent='JavaScript active';
document.querySelector('#cookie').textContent=document.cookie || 'No fixture cookie';
async function requestMedia(kind) {
  try {
    const stream=await navigator.mediaDevices.getUserMedia({[kind]:true});
    stream.getTracks().forEach(track=>track.stop());
    document.querySelector('#permission').textContent=kind+' granted by macOS';
  } catch (error) {
    document.querySelector('#permission').textContent=kind+' not granted: '+error.name;
  }
}
</script>
</main></div></body></html>"#,
    )?;
    fs::write(
        site.join("second.html"),
        "<!doctype html><title>Preview fixture second page</title><h1>Back and forward target</h1>",
    )?;
    fs::write(
        site.join("scrollbar-contrast.html"),
        "<!doctype html><title>Scrollbar contrast fixture</title><style>html{background:#fff;overflow-y:scroll}body{min-height:180vh;margin:0;background:#fff;color:#111;font:16px system-ui;padding:2rem;box-sizing:border-box}</style><h1>White page canvas</h1><p>The scrollbar gutter must remain white rather than revealing the Ultra Terminal theme.</p>",
    )?;
    fs::write(
        site.join("popup.html"),
        "<!doctype html><title>Related authentication popup</title><h1>Related popup</h1><p>Shares the app-owned WebKit profile.</p>",
    )?;
    fs::write(
        site.join("assets/fixture.css"),
        "html,body{min-height:100%;margin:0}body{font:16px system-ui;background:#303446;color:#c6d0f5}.viewport{box-sizing:border-box;min-height:100vh;padding:3rem;position:relative}.edge{position:fixed;width:10px;height:10px;background:#ef9f76;z-index:10}.edge-nw{left:0;top:0}.edge-ne{right:0;top:0}.edge-sw{left:0;bottom:0}.edge-se{right:0;bottom:0}main{max-width:52rem}.geometry-diagnostics{display:grid;grid-template-columns:repeat(auto-fit,minmax(112px,1fr));align-items:center;gap:1rem;padding:1rem;border:3px solid #e78284;background:#292c3c}.geometry-square,.geometry-circle{box-sizing:border-box;width:min(22vw,112px);aspect-ratio:1;display:grid;place-items:center;background:#a6d189;color:#292c3c;font-weight:700}.geometry-circle{border-radius:50%;background:#e5c890}.geometry-copy{min-width:10rem}a{color:#8caaee}img{display:block;width:128px;margin:2rem 0}",
    )?;
    fs::write(
        site.join("assets/fixture.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="96"><rect width="128" height="96" rx="12" fill="#ca9ee6"/><path d="M24 52h80M64 20v64" stroke="#303446" stroke-width="8"/></svg>"##,
    )?;
    fs::write(
        site.join("download.txt"),
        "Ultra Terminal Preview download fixture\n",
    )?;
    fs::write(site.join("fixture.pdf"), minimal_fixture_pdf())?;
    fs::create_dir_all(project.join("nested-outside"))?;
    fs::write(
        project.join("nested-outside/blocked.html"),
        "<!doctype html><title>Outside bounded site root</title>",
    )?;
    #[cfg(unix)]
    {
        let escape = site.join("escape.html");
        if fs::symlink_metadata(&escape).is_err() {
            std::os::unix::fs::symlink(project.join("nested-outside/blocked.html"), escape)?;
        }
    }
    let server = root.join(".preview-server");
    // Serve only the generated demo assets. The symlink used to test local
    // preview boundaries must never become an HTTP resource.
    fs::write(
        &server,
        r#"#!/usr/bin/env python3
import http.server
from pathlib import Path

ROOT = Path(__file__).resolve().parent / "preview-tabs-and-web-surfaces" / "preview-site"
FILES = {
    "index.html", "second.html", "popup.html", "scrollbar-contrast.html",
    "assets/fixture.css", "assets/fixture.svg", "download.txt", "fixture.pdf",
}

def asset_for(path):
    name = path.partition("?")[0].lstrip("/") or "index.html"
    if name in FILES and (ROOT / name).resolve() == ROOT / name:
        return ROOT / name

class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/second.html")
            self.end_headers()
            return
        super().do_GET()

    def send_head(self):
        self.asset = asset_for(self.path)
        if self.asset is None:
            self.send_error(404)
            return None
        return super().send_head()

    def translate_path(self, path):
        return str(self.asset)

if __name__ == "__main__":
    http.server.ThreadingHTTPServer(("127.0.0.1", 46142), Handler).serve_forever()
"#,
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&server)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&server, permissions)?;
    }
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "release-0-4a-preview-tabs-and-web-surfaces",
        "server": "http://127.0.0.1:46142",
        "webkit_profile": "persistent-isolated-bundle-identity",
        "content": ["css", "javascript", "svg", "pdf", "cookies", "redirect", "popup", "failure", "download", "permissions", "symlink-escape", "responsive-square", "responsive-circle", "edge-markers", "contrasting-scrollbar-gutter"],
        "evidence_policy": "no cookies, credentials, browsing contents, or downloaded file contents"
    });
    fs::write(
        root.join("release-0-4a-preview-tabs-and-web-surfaces-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project])
}

fn create_ultra_dusk_theme_system_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("ultra-dusk-theme-system");
    let site = project.join("preview-site");
    write_project(
        &project,
        "README.md",
        "# Ultra Dusk Theme System\n\nProduction-backed 0.4 theme fixture with editor, Git, Agent, Preview, pane, dialog, and notification states.\n",
    )?;
    fs::create_dir_all(project.join("src"))?;
    fs::create_dir_all(&site)?;
    fs::write(
        project.join("src/theme.rs"),
        "pub struct UltraDusk;\n\npub fn semantic_role() -> &'static str { \"orchid-primary fern-confirm\" }\n",
    )?;
    fs::write(
        site.join("index.html"),
        r#"<!doctype html><meta charset="utf-8"><title>Ultra Dusk Preview</title>
<style>html,body{height:100%;margin:0}body{box-sizing:border-box;padding:3rem;background:#393a47;color:#e6dbd1;font:16px system-ui}section{padding:1rem;border:1px solid #91848d;background:#30313d}a{color:#92d3da}</style>
<h1>Ultra Dusk Preview</h1><section>Preview surface and <a href="https://example.com">link state</a></section>"#,
    )?;
    run_git(&project, &["init", "-q"])?;
    run_git(&project, &["config", "user.email", "fixture@example.com"])?;
    run_git(&project, &["config", "user.name", "Ultra Dusk Fixture"])?;
    run_git(&project, &["add", "."])?;
    run_git(&project, &["commit", "-qm", "baseline"])?;
    fs::write(
        project.join("src/theme.rs"),
        "pub struct UltraDusk;\n\npub fn semantic_role() -> &'static str { \"orchid-primary fern-confirm agent-orchid\" }\n",
    )?;
    fs::write(project.join("untracked-theme-note.md"), "# Theme review\n")?;
    write_mock_agent_fixture(root, &project)?;
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "release-0-4-ultra-dusk-theme-system",
        "theme": "Ultra Dusk",
        "surfaces": ["terminal", "editor", "git", "agent", "preview", "panes", "inspector", "preferences", "palette", "dialog", "tooltip", "toast"],
        "evidence_policy": "deterministic production-backed state without credentials or transcripts"
    });
    fs::write(
        root.join("release-0-4-ultra-dusk-theme-system-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project])
}

fn create_markdown_language_modes_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("markdown-language-modes");
    write_project(
        &project,
        "README.md",
        r#"---
title: Markdown Language Modes
reviewers:
  - editor
  - inspector
draft: false
---

# Markdown language modes

This **shared document** is open in a general pane and the Inspector.

- Lists retain Markdown syntax roles.
- `inline code` remains distinct.
- [Links](https://example.com) remain recognizable.

> Front matter is hidden from the rendered body but can be disclosed exactly.

```rust
fn highlighted_fence() -> &'static str {
    "fenced code"
}
```
"#,
    )?;
    fs::create_dir_all(project.join("src"))?;
    for (path, contents) in [
        (
            "rules.mdc",
            r#"---
description: "Agent rules with preserved formatting"
alwaysApply: true
globs:
  - "**/*.rs"
---

# Agent rules

An `.mdc` file starts in Source and remains eligible for Preview.
"#,
        ),
        (
            "toml-front-matter.md",
            r#"+++
title = "TOML metadata"
draft = false
tags = ["markdown", "fixture"]
+++

# TOML front matter

The exact metadata source remains available above the rendered body.
"#,
        ),
        (
            "non-leading.md",
            r#"# Ordinary delimiter

This delimiter is not leading and must remain Markdown text.

---

It is a thematic break, not front matter.
"#,
        ),
        (
            "unclosed.md",
            r#"---
title: This block never closes

# Still ordinary Markdown

The opening delimiter must not become metadata without a closing delimiter.
"#,
        ),
        (
            "unknown.notes",
            r#"---
title: Manual Markdown override
---

# Unknown extension

Choose Markdown manually to gain highlighting and Preview without changing this file.
"#,
        ),
        (
            "boundary.mdx",
            r#"export const Component = () => <strong>MDX stays source-only</strong>;

# Existing MDX behavior
"#,
        ),
        (
            "src/main.rs",
            "fn main() {\n    println!(\"Rust control\");\n}\n",
        ),
        (
            "plain.txt",
            "Plain text control. No Markdown Preview capability.\n",
        ),
    ] {
        fs::write(project.join(path), contents)?;
    }

    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "release-0-4-markdown-language-modes",
        "project": "markdown-language-modes",
        "home_policy": "isolated-never-user-home",
        "shared_document": "README.md",
        "documents": {
            "markdown": ["README.md", "non-leading.md", "unclosed.md"],
            "mdc": ["rules.mdc"],
            "yaml_front_matter": ["README.md", "rules.mdc"],
            "toml_front_matter": ["toml-front-matter.md"],
            "manual_override": ["unknown.notes"],
            "mdx_boundary": ["boundary.mdx"],
            "controls": ["src/main.rs", "plain.txt"]
        },
        "evidence_policy": "deterministic project files only; no home directory inspection, credentials, history, or transcripts"
    });
    fs::write(
        root.join("release-0-4-markdown-language-modes-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project])
}

fn create_markdown_language_override_persistence_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("markdown-language-override-persistence");
    write_project(
        &project,
        "unknown.notes",
        r#"---
title: Persisted manual Markdown override
---

# Unknown extension

Select **Markdown** manually, quit Ultra Terminal, then relaunch this exact fixture root.

The language status must still say Markdown and Preview must remain available.
"#,
    )?;
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "release-0-4-markdown-language-override-persistence",
        "project": "markdown-language-override-persistence",
        "home_policy": "isolated-never-user-home",
        "only_document": "unknown.notes",
        "review_sequence": [
            "select Markdown manually",
            "quit the fixture app",
            "relaunch with the same persistent review root",
            "verify Markdown remains selected and Preview remains available"
        ],
        "evidence_policy": "isolated workspace persistence only; no home directory inspection, credentials, history, or transcripts"
    });
    fs::write(
        root.join("release-0-4-markdown-language-override-persistence-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project])
}

fn minimal_fixture_pdf() -> Vec<u8> {
    let stream = "BT /F1 18 Tf 28 90 Td (Ultra Terminal Preview PDF) Tj ET\n";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 160]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".to_owned(),
        format!("<</Length {}>>stream\n{stream}endstream", stream.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer<</Root 1 0 R/Size 6>>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn create_comprehensive_command_surfaces_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let plain = root.join("command-surfaces-plain");
    let git = root.join("command-surfaces-git");
    let conflict = root.join("command-surfaces-conflict");
    let remote = root.join("command-surfaces-remote.git");

    write_project(
        &plain,
        "NOTES.md",
        "# Non-Git command context\n\nGit commands are deliberately unavailable here.\n",
    )?;
    fs::create_dir_all(plain.join("src"))?;
    fs::write(plain.join("src/scratch.rs"), "pub fn scratch() {}\n")?;

    write_project(
        &git,
        "README.md",
        "# Comprehensive Command Surfaces\n\nProduction-backed Layer 9A fixture.\n",
    )?;
    fs::create_dir_all(git.join("src"))?;
    fs::write(git.join("src/commands.rs"), "pub struct CommandRegistry;\n")?;
    fs::write(git.join("src/main.rs"), "fn main() {}\n")?;
    run_git(&git, &["init", "-q", "-b", "main"])?;
    run_git(&git, &["config", "user.email", "fixture@example.com"])?;
    run_git(&git, &["config", "user.name", "Command Fixture"])?;
    run_git(&git, &["add", "-A"])?;
    run_git(&git, &["commit", "-q", "-m", "Initial command fixture"])?;

    run_git(
        root,
        &["init", "--bare", "-q", remote.to_string_lossy().as_ref()],
    )?;
    run_git(
        &git,
        &["remote", "add", "origin", remote.to_string_lossy().as_ref()],
    )?;
    run_git(&git, &["push", "-q", "-u", "origin", "HEAD"])?;
    fs::write(
        git.join("README.md"),
        "# Comprehensive Command Surfaces\n\nDirty editor and working-tree context.\n",
    )?;
    fs::write(git.join("UNTRACKED.md"), "# Untracked command fixture\n")?;
    fs::write(
        git.join("src/commands.rs"),
        "pub struct CommandRegistry;\npub struct CommandDescriptor;\n",
    )?;
    run_git(&git, &["add", "src/commands.rs"])?;

    run_git(
        root,
        &[
            "clone",
            "-q",
            git.to_string_lossy().as_ref(),
            conflict.to_string_lossy().as_ref(),
        ],
    )?;
    run_git(&conflict, &["config", "user.email", "fixture@example.com"])?;
    run_git(&conflict, &["config", "user.name", "Conflict Fixture"])?;
    run_git(&conflict, &["switch", "-q", "-c", "fixture-conflict"])?;
    fs::write(conflict.join("README.md"), "fixture branch\n")?;
    run_git(&conflict, &["add", "README.md"])?;
    run_git(&conflict, &["commit", "-q", "-m", "Fixture branch change"])?;
    run_git(&conflict, &["switch", "-q", "main"])?;
    fs::write(conflict.join("README.md"), "main branch\n")?;
    run_git(&conflict, &["add", "README.md"])?;
    run_git(&conflict, &["commit", "-q", "-m", "Main branch change"])?;
    let status = Command::new("git")
        .current_dir(&conflict)
        .args(["merge", "fixture-conflict"])
        .status()
        .context("failed to create deterministic merge conflict")?;
    if status.success() {
        bail!("command fixture merge unexpectedly succeeded");
    }

    write_mock_agent_fixture(root, &git)?;
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "comprehensive-command-surfaces",
        "production_path": true,
        "projects": {
            "git": "command-surfaces-git",
            "non_git": "command-surfaces-plain",
            "merge_conflict": "command-surfaces-conflict"
        },
        "states": [
            "dirty-editor",
            "staged-and-unstaged-files",
            "untracked-file",
            "tracking-remote",
            "merge-conflict",
            "mock-agent-catalog",
            "disabled-command-contexts"
        ]
    });
    fs::write(
        root.join("comprehensive-command-surfaces-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![plain, conflict, git])
}

fn create_preferences_command_configuration_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("preferences-command-configuration");
    prepare_preferences_command_configuration(root, None)?;

    write_project(
        &project,
        "README.md",
        "# Preferences Command Configuration\n\nProduction-backed Layer 9B fixture for fonts, themes, and keybindings.\n",
    )?;
    fs::create_dir_all(project.join("src"))?;
    fs::write(
        project.join("src/preferences.rs"),
        "pub struct RegistryGeneratedPreferences;\n",
    )?;

    Ok(vec![project])
}

fn create_final_command_access_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let projects = root.join("default-projects");
    let open = projects.join("final-command-access-open");
    let unopened = projects.join("final-command-access-unopened");
    let similar = projects.join("final-command-access-tools");
    let target = projects.join("linked-project-target");
    let linked = projects.join("final-command-access-link");
    let hidden = projects.join(".hidden-project");
    let nested = open.join("nested-project-must-not-appear");
    let config_home = root.join("config-home");

    for directory in [&open, &unopened, &similar, &target, &hidden, &nested] {
        fs::create_dir_all(directory)?;
    }
    fs::write(
        open.join("README.md"),
        "# Final Command Access\n\nOpen project with dirty editor and Git state.\n",
    )?;
    fs::create_dir_all(open.join("src"))?;
    fs::write(
        open.join("src/menu.rs"),
        "pub struct NativeMenuProjection;\n",
    )?;
    let review_tree = open.join("release-stabilization-tree");
    fs::create_dir_all(review_tree.join("nested"))?;
    for index in 0..64 {
        fs::write(
            review_tree.join(format!("context-menu-entry-{index:02}.txt")),
            format!("File tree stabilization entry {index}.\n"),
        )?;
    }
    fs::write(
        review_tree.join("nested/right-click-target.txt"),
        "Right-click this entry to verify the native File menu.\n",
    )?;
    fs::write(unopened.join("README.md"), "# Unopened project\n")?;
    fs::write(similar.join("README.md"), "# Similar project\n")?;
    fs::write(target.join("README.md"), "# Symlink target\n")?;
    fs::write(hidden.join("README.md"), "# Hidden project\n")?;
    fs::write(nested.join("README.md"), "# Nested project\n")?;

    if !linked.exists() {
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &linked)?;
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&target, &linked)?;
    }

    run_git(&open, &["init", "-q", "-b", "main"])?;
    run_git(&open, &["config", "user.email", "fixture@example.com"])?;
    run_git(&open, &["config", "user.name", "Command Access Fixture"])?;
    run_git(&open, &["add", "-A"])?;
    run_git(
        &open,
        &["commit", "-q", "-m", "Initial command access fixture"],
    )?;
    run_git(
        &open,
        &["update-ref", "refs/remotes/removed/standalone", "HEAD"],
    )?;
    fs::write(
        open.join("README.md"),
        "# Final Command Access\n\nDirty editor and working tree context.\n",
    )?;
    fs::write(open.join("UNTRACKED.md"), "# Untracked fixture\n")?;
    write_mock_agent_fixture(root, &open)?;

    fs::create_dir_all(&config_home)?;
    let config = serde_json::json!({
        "schema_version": 3,
        "default_directory": projects,
        "project_rail_intent": "Unpinned",
        "new_project_inspector_open": true,
        "inspector_utility_auto_hide_width_px": 1000.0,
        "shortcut_overrides": {}
    });
    fs::write(
        config_home.join("config.json"),
        serde_json::to_vec_pretty(&config)?,
    )?;
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "final-command-access",
        "production_path": true,
        "default_directory": "default-projects",
        "open_project": "final-command-access-open",
        "unopened_project": "final-command-access-unopened",
        "entries": {
            "similar": "final-command-access-tools",
            "hidden_excluded": ".hidden-project",
            "directory_symlink": "final-command-access-link",
            "nested_excluded": "final-command-access-open/nested-project-must-not-appear"
        },
        "contexts": [
            "terminal",
            "dirty-editor",
            "mock-agent",
            "git-working-tree",
            "orphaned-remote-tracking-ref",
            "pinned-files-controls-with-scrollable-tree",
            "native-file-tree-context-menu",
            "capitalized-shared-agent-provider-rows",
            "exact-background-project-row-actions",
            "hidden-project-rail",
            "constraint-hidden-inspector-utility",
            "active-process"
        ]
    });
    fs::write(
        root.join("final-command-access-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![open])
}

fn create_git_repository_onboarding_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let plain = root.join("git-onboarding-plain");
    let custom = root.join("git-onboarding-custom");
    let parent = root.join("git-onboarding-parent");
    let child = parent.join("nested-project");
    let worktree = root.join("git-onboarding-worktree");
    let read_only = root.join("git-onboarding-read-only");
    let linked = root.join("git-onboarding-linked");

    let read_only_is_new = !read_only.exists();
    for directory in [&plain, &custom, &child, &read_only] {
        fs::create_dir_all(directory)?;
    }
    fs::write(
        plain.join("README.md"),
        "# Plain project\n\nReady for Git initialization.\n",
    )?;
    fs::write(custom.join("NOTES.md"), "# Custom Inspector folder\n")?;
    fs::write(child.join("README.md"), "# Child of a parent repository\n")?;
    if read_only_is_new {
        fs::write(
            read_only.join("README.md"),
            "# Read-only project\n\nInitialization is expected to fail until this folder is made writable.\n",
        )?;
    }

    if !parent.join(".git").exists() {
        run_git(&parent, &["init", "-q", "-b", "main"])?;
        run_git(&parent, &["config", "user.email", "fixture@example.com"])?;
        run_git(&parent, &["config", "user.name", "Git Onboarding Fixture"])?;
        run_git(&parent, &["add", "-A"])?;
        run_git(
            &parent,
            &["commit", "-q", "-m", "Parent repository fixture"],
        )?;
    }
    if !worktree.exists() {
        run_git(
            &parent,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "fixture-worktree",
                worktree.to_string_lossy().as_ref(),
            ],
        )?;
    }

    #[cfg(unix)]
    if read_only_is_new {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&read_only)?.permissions();
        permissions.set_mode(0o555);
        fs::set_permissions(&read_only, permissions)?;
    }

    if !linked.exists() {
        #[cfg(unix)]
        std::os::unix::fs::symlink(&plain, &linked)?;
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&plain, &linked)?;
    }

    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "git-repository-onboarding",
        "production_path": true,
        "projects": {
            "standalone": "git-onboarding-plain",
            "custom_inspector": "git-onboarding-custom",
            "parent_repository": "git-onboarding-parent",
            "parent_child": "git-onboarding-parent/nested-project",
            "linked_worktree": "git-onboarding-worktree",
            "initialization_failure": "git-onboarding-read-only",
            "directory_symlink": "git-onboarding-linked"
        },
        "contracts": [
            "real-interactive-zsh-ptys",
            "persistent-non-repository-state",
            "exact-inspector-target",
            "parent-repository-adoption",
            "worktree-git-file-detection",
            "no-nested-initialization",
            "initialization-failure-retry",
            "same-root-relaunch"
        ]
    });
    fs::write(
        root.join("git-repository-onboarding-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![plain, child, worktree, custom, read_only])
}

fn create_final_ux_stabilization_gate_c_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("final-ux-stabilization-gate-c");
    let team_remote = root.join("gate-c-team.git");
    let team_origin_remote = root.join("gate-c-team-origin.git");
    fs::create_dir_all(project.join("src"))?;
    fs::create_dir_all(&team_remote)?;
    fs::create_dir_all(&team_origin_remote)?;
    fs::write(
        project.join("README.md"),
        "# Gate C\n\nEditor, terminal, Git, pane, and Inspector stabilization fixture.\n",
    )?;
    fs::write(
        project.join("selection-contract.md"),
        "single caret\nUnicode_word42 punctuation...   whitespace\nwrapped line: alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu\nlogical line with terminator\n最后一行 café e\u{301} emoji 👩🏽 flags 🇺🇸\n",
    )?;
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"Gate C selection and resize fixture\"); }\n",
    )?;

    if !project.join(".git").exists() {
        run_git(&project, &["init", "-q", "-b", "main"])?;
        run_git(&project, &["config", "user.email", "fixture@example.com"])?;
        run_git(&project, &["config", "user.name", "Gate C Fixture"])?;
        run_git(&project, &["add", "-A"])?;
        run_git(&project, &["commit", "-q", "-m", "Initial Gate C fixture"])?;
        run_git(&team_remote, &["init", "-q", "--bare"])?;
        run_git(&team_origin_remote, &["init", "-q", "--bare"])?;
        let team = team_remote.to_string_lossy();
        let team_origin = team_origin_remote.to_string_lossy();
        run_git(&project, &["remote", "add", "team", team.as_ref()])?;
        // Git 2.54+ refuses `git remote add team/origin` next to `team`, but
        // repositories configured earlier still contain that pair and fetch
        // and push normally. Write the config directly to keep covering it.
        run_git(
            &project,
            &["config", "remote.team/origin.url", team_origin.as_ref()],
        )?;
        run_git(
            &project,
            &[
                "config",
                "remote.team/origin.fetch",
                "+refs/heads/*:refs/remotes/team/origin/*",
            ],
        )?;
        run_git(&project, &["branch", "feature/selection"])?;
        run_git(&project, &["branch", "release/gate-c"])?;
        run_git(
            &project,
            &["push", "-q", "team", "feature/selection:feature/selection"],
        )?;
        run_git(
            &project,
            &["push", "-q", "team/origin", "release/gate-c:release/gate-c"],
        )?;
        run_git(&project, &["fetch", "-q", "--all"])?;
    }

    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "final-ux-stabilization-gate-c",
        "production_path": true,
        "terminal": {
            "transport": "real-pty",
            "palette_cells": ["normal", "inverse", "ansi", "custom", "dark", "light"]
        },
        "editor": {
            "document": "selection-contract.md",
            "classes": ["unicode-word", "underscore", "punctuation", "whitespace", "wrapped-line", "logical-line", "outside-drag"]
        },
        "git": {
            "remotes": ["team", "team/origin"],
            "tracking_refs": ["team/feature/selection", "team/origin/release/gate-c"]
        },
        "layout": ["nested-panes", "inspector", "long-header", "narrow", "ultrawide"]
    });
    fs::write(
        root.join("final-ux-stabilization-gate-c-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project])
}

fn create_scalable_project_files_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    const CORPUS_FILES: usize = 20_050;
    let project = root.join("scalable-project-files");
    let linked_worktree = root.join("scalable-project-files-worktree");
    let corpus = project.join("corpus");
    fs::create_dir_all(project.join("src"))?;
    fs::create_dir_all(project.join("docs/Unicode-資料"))?;
    fs::create_dir_all(project.join("zzzz-late"))?;
    fs::create_dir_all(&corpus)?;
    fs::write(
        project.join("README.md"),
        "# Scalable Project Files\n\nLazy tree, progressive search, and independent Git fixture.\n",
    )?;
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"scalable project files\"); }\n",
    )?;
    fs::write(project.join("docs/Unicode-資料/café.md"), "# Unicode\n")?;
    fs::write(
        project.join("zzzz-late/needle-after-old-limit.rs"),
        "pub const INDEX_HAS_NO_FIXED_CEILING: bool = true;\n",
    )?;
    fs::write(
        project.join(".gitignore"),
        "ignored-output/\nnode_modules/\ntarget/\n",
    )?;
    fs::write(project.join(".hidden-review-file"), "visible in Files\n")?;
    for index in 0..CORPUS_FILES {
        fs::write(
            corpus.join(format!("searchable-entry-{index:05}.txt")),
            "fixture\n",
        )?;
    }

    run_git(&project, &["init", "-q", "-b", "main"])?;
    run_git(&project, &["config", "user.email", "fixture@example.com"])?;
    run_git(&project, &["config", "user.name", "Scalable Files Fixture"])?;
    run_git(&project, &["add", "-A"])?;
    run_git(
        &project,
        &["commit", "-q", "-m", "Initial scalable files fixture"],
    )?;
    let linked = linked_worktree.to_string_lossy();
    run_git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "fixture-linked",
            linked.as_ref(),
        ],
    )?;

    fs::create_dir_all(project.join("ignored-output/cache"))?;
    fs::create_dir_all(project.join("node_modules/example"))?;
    fs::create_dir_all(project.join("target/debug"))?;
    fs::write(
        project.join("ignored-output/cache/generated.json"),
        "{\"tree\":\"visible\",\"search\":\"excluded\"}\n",
    )?;
    fs::write(
        project.join("node_modules/example/index.js"),
        "module.exports = 'tree only';\n",
    )?;
    fs::write(project.join("target/debug/build.log"), "tree only\n")?;
    fs::write(
        project.join("README.md"),
        "# Scalable Project Files\n\nThis tracked file is intentionally modified for Git review.\n",
    )?;
    fs::write(project.join("untracked-note.md"), "# Untracked\n")?;

    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "scalable-project-files",
        "production_path": true,
        "searchable_files": CORPUS_FILES + 7,
        "old_limit": 20_000,
        "late_search_target": "zzzz-late/needle-after-old-limit.rs",
        "tree_only": [
            ".git/config",
            "ignored-output/cache/generated.json",
            "node_modules/example/index.js",
            "target/debug/build.log"
        ],
        "unicode": "docs/Unicode-資料/café.md",
        "linked_worktree": "scalable-project-files-worktree",
        "git": {
            "branch": "main",
            "modified": "README.md",
            "untracked": "untracked-note.md"
        }
    });
    fs::write(
        root.join("scalable-project-files-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project])
}

pub fn prepare_stable_release_productization(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("stable-release-productization");
    let companion = root.join("migrated-companion");
    write_project(
        &project,
        "README.md",
        "# Ultra Terminal 0.3.0\n\nMigrated Preview workspace used for stable product review.\n",
    )?;
    fs::create_dir_all(project.join("src"))?;
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"stable product fixture\"); }\n",
    )?;
    write_project(
        &companion,
        "NOTES.md",
        "# Migrated companion project\n\nThis project proves multi-project restoration.\n",
    )?;

    let migration_root = root.join("migration");
    let preview_only = migration_root.join("preview-only");
    let stable_wins = migration_root.join("stable-wins");
    let legacy_only = migration_root.join("legacy-only");
    let conflicting = migration_root.join("conflicting");
    let corrupt = migration_root.join("corrupt");
    let interrupted = migration_root.join("interrupted");
    for directory in [
        &preview_only,
        &stable_wins,
        &legacy_only,
        &conflicting,
        &corrupt,
        &interrupted,
    ] {
        fs::create_dir_all(directory)?;
    }

    let preview_home = preview_only.join("preview");
    let stable_home = preview_only.join("stable");
    fs::create_dir_all(preview_home.join("themes"))?;
    fs::create_dir_all(&stable_home)?;
    let mut preview_config = CandidateConfig {
        shell: "/bin/sh".into(),
        theme: "Gate E Aurora".into(),
        font_size: 14.0,
        command_palette_visible_rows: 8,
        default_directory: root.to_path_buf(),
        new_project_inspector_open: true,
        ..CandidateConfig::default()
    };
    preview_config.shortcut_overrides.insert(
        "application.preferences.open".into(),
        ShortcutOverride {
            binding: Some(ShortcutChordConfig {
                key: ",".into(),
                modifiers: ShortcutModifiersConfig {
                    command: true,
                    ..ShortcutModifiersConfig::default()
                },
            }),
        },
    );
    fs::write(
        preview_home.join("config.json"),
        serde_json::to_vec_pretty(&preview_config)?,
    )?;
    let mut custom_theme = ultra_terminal_theme::builtin_themes()
        .into_iter()
        .next()
        .context("built-in theme catalog is empty")?;
    custom_theme.name = "Gate E Aurora".into();
    fs::write(
        preview_home.join("themes/Gate E Aurora.json"),
        serde_json::to_vec_pretty(&custom_theme)?,
    )?;

    let terminal = PersistedTerminalTab {
        id: 11,
        title: "Migrated Shell".into(),
        working_directory: project.clone(),
    };
    let editor = PersistedEditorView {
        view_id: EditorViewId(21),
        document_id: DocumentId(21),
        document_path: project.join("README.md"),
        cursor_line: 2,
        cursor_column: 0,
        viewport_scroll: 0.0,
        wrap: true,
        markdown_presentation: MarkdownPresentation::Raw,
        markdown_preview_scroll: 0.0,
        language_override: None,
    };
    let agent = PersistedAgentTab {
        provider: "codex".into(),
        native_session_id: Some("gate-e-migrated-session".into()),
        title: "Gate E release review".into(),
        working_directory: project.clone(),
    };
    let first_pane = PersistedGeneralPane {
        id: WorkspacePaneId(1),
        active_tab_id: Some(WorkspaceTabId(12)),
        tabs: vec![
            PersistedWorkspaceTabEntry {
                id: WorkspaceTabId(11),
                content: PersistedWorkspaceTab::Terminal(terminal.clone()),
            },
            PersistedWorkspaceTabEntry {
                id: WorkspaceTabId(12),
                content: PersistedWorkspaceTab::Editor(editor),
            },
        ],
    };
    let second_pane = PersistedGeneralPane {
        id: WorkspacePaneId(3),
        active_tab_id: Some(WorkspaceTabId(13)),
        tabs: vec![PersistedWorkspaceTabEntry {
            id: WorkspaceTabId(13),
            content: PersistedWorkspaceTab::Agent(agent),
        }],
    };
    let workspace = PersistedWorkspace {
        schema_version: WORKSPACE_SCHEMA_VERSION,
        active_project_id: 1,
        inspector_visible: true,
        projects: vec![
            PersistedProject {
                terminal_workspace: false,
                id: 1,
                name: "stable-release-productization".into(),
                root: project.clone(),
                git_root: None,
                active_tab_id: terminal.id,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: 0.5,
                inspector_utility_intent: InspectorUtilityIntent::Visible,
                inspector_context: PersistedInspectorContext {
                    source: InspectorScopeSource::ProjectRoot,
                    ..PersistedInspectorContext::default()
                },
                files: PersistedFiles {
                    open_files: vec![project.join("README.md")],
                    active_file: Some(project.join("README.md")),
                    ..PersistedFiles::default()
                },
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: Some(PersistedProjectWorkbench {
                    primary_general_pane_id: WorkspacePaneId(1),
                    general_layout: PersistedLayoutNode::Split {
                        axis: SplitAxis::Vertical,
                        ratio: 0.58,
                        first: Box::new(PersistedLayoutNode::Leaf(WorkspacePaneId(1))),
                        second: Box::new(PersistedLayoutNode::Leaf(WorkspacePaneId(3))),
                    },
                    active_pane_id: WorkspacePaneId(1),
                    panes: vec![first_pane, second_pane],
                }),
                tabs: vec![terminal],
            },
            fixture_terminal_project(2, &companion, 31, "Companion Shell"),
        ],
    };
    workspace.validate()?;
    fs::write(
        preview_home.join("workspace.json"),
        serde_json::to_vec_pretty(&workspace)?,
    )?;

    let stable_wins_stable = stable_wins.join("stable");
    let stable_wins_preview = stable_wins.join("preview");
    fs::create_dir_all(&stable_wins_stable)?;
    fs::create_dir_all(&stable_wins_preview)?;
    fs::write(
        stable_wins_stable.join("config.json"),
        serde_json::to_vec_pretty(&CandidateConfig {
            theme: "Catppuccin Frappe".into(),
            ..CandidateConfig::default()
        })?,
    )?;
    fs::write(
        stable_wins_preview.join("config.json"),
        serde_json::to_vec_pretty(&CandidateConfig {
            theme: "Catppuccin Latte".into(),
            ..CandidateConfig::default()
        })?,
    )?;
    fs::write(legacy_only.join("config.json"), r#"{"theme":"Frappe"}"#)?;
    fs::write(legacy_only.join("session.json"), r#"{"projects":[]}"#)?;
    fs::write(conflicting.join("config.json"), r#"{"theme":"Legacy"}"#)?;
    fs::create_dir_all(conflicting.join("preview"))?;
    fs::write(
        conflicting.join("preview/config.json"),
        serde_json::to_vec_pretty(&preview_config)?,
    )?;
    fs::create_dir_all(corrupt.join("preview"))?;
    fs::write(corrupt.join("preview/config.json"), "{corrupt")?;
    fs::create_dir_all(interrupted.join("preview"))?;
    fs::write(
        interrupted.join("preview/config.json"),
        serde_json::to_vec_pretty(&preview_config)?,
    )?;
    fs::create_dir_all(interrupted.join("stable"))?;
    fs::write(
        interrupted.join("stable/.product-state-migration.json"),
        r#"{"schema_version":1,"source":"iced-preview"}"#,
    )?;
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "stable-release-productization",
        "candidate": {
            "stable_home": stable_home,
            "preview_home": preview_home,
            "expected_source": "iced-preview"
        },
        "scenarios": ["preview-only", "stable-wins", "legacy-only", "conflicting", "corrupt", "interrupted"],
        "content_policy": "no PTY contents, processes, credentials, Agent transcripts, shell history, or diagnostic logs"
    });
    fs::write(
        root.join("stable-release-productization-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(vec![project, companion])
}

fn fixture_terminal_project(id: u64, root: &Path, tab_id: u64, title: &str) -> PersistedProject {
    let terminal = PersistedTerminalTab {
        id: tab_id,
        title: title.into(),
        working_directory: root.to_path_buf(),
    };
    PersistedProject {
        terminal_workspace: false,
        id,
        name: root
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("project")
            .into(),
        root: root.to_path_buf(),
        git_root: None,
        active_tab_id: tab_id,
        inspector_mode: InspectorMode::Files,
        inspector_intent: Some(InspectorIntent::Open),
        preferred_inspector_fraction: 0.5,
        inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
        inspector_context: PersistedInspectorContext::default(),
        files: PersistedFiles::default(),
        git: PersistedGit::default(),
        agent_sessions: PersistedAgentSessionsPresentation::default(),
        inspector_previews: PersistedInspectorPreviews::default(),
        workbench: Some(PersistedProjectWorkbench {
            primary_general_pane_id: WorkspacePaneId(1),
            general_layout: PersistedLayoutNode::Leaf(WorkspacePaneId(1)),
            active_pane_id: WorkspacePaneId(1),
            panes: vec![PersistedGeneralPane {
                id: WorkspacePaneId(1),
                active_tab_id: Some(WorkspaceTabId(tab_id)),
                tabs: vec![PersistedWorkspaceTabEntry {
                    id: WorkspaceTabId(tab_id),
                    content: PersistedWorkspaceTab::Terminal(terminal.clone()),
                }],
            }],
        }),
        tabs: vec![terminal],
    }
}

pub fn prepare_preferences_command_configuration(
    root: &Path,
    theme_override: Option<&str>,
) -> Result<()> {
    let config_home = root.join("config-home");
    let themes = config_home.join("themes");

    fs::create_dir_all(&themes)?;

    let theme = serde_json::json!({
        "name": "Fixture Twilight",
        "background": "#24283b",
        "foreground": "#c0caf5",
        "cursor": "#bb9af7",
        "selection": "#414868",
        "ansi": [
            "#15161e", "#f7768e", "#9ece6a", "#e0af68",
            "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6"
        ],
        "brights": [
            "#414868", "#f7768e", "#9ece6a", "#e0af68",
            "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5"
        ],
        "syntax_keyword": "#bb9af7",
        "syntax_string": "#9ece6a",
        "syntax_comment": "#565f89",
        "syntax_function": "#7aa2f7",
        "syntax_type": "#e0af68",
        "syntax_number": "#ff9e64",
        "syntax_punctuation": "#a9b1d6"
    });
    let fixture_theme = themes.join("Fixture Twilight.json");
    if !fixture_theme.exists() {
        fs::write(&fixture_theme, serde_json::to_vec_pretty(&theme)?)?;
    }

    let config = serde_json::json!({
        "schema_version": 3,
        "theme": theme_override.unwrap_or("Fixture Twilight"),
        "font_family": "Automatic",
        "new_project_inspector_open": false,
        "inspector_utility_auto_hide_delay_ms": 700,
        "inspector_utility_auto_hide_width_px": 640.0,
        "command_palette_visible_rows": 7,
        "shortcut_overrides": {
            "files.quick-open": { "binding": null },
            "pane.split.right": {
                "binding": { "key": "d", "control": true }
            },
            "pane.split.down": {
                "binding": { "key": "d", "control": true }
            }
        }
    });
    let config_file = config_home.join("config.json");
    if !config_file.exists() {
        fs::write(&config_file, serde_json::to_vec_pretty(&config)?)?;
    }

    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "preferences-command-configuration",
        "production_path": true,
        "config_home": "config-home",
        "project": "preferences-command-configuration",
        "custom_theme": "Fixture Twilight",
        "font_states": ["automatic", "installed-monospaced", "failed-load-rollback"],
        "workspace_states": ["independent-inspector-auto-hide", "seven-palette-entries"],
        "shortcut_states": ["default", "custom", "unbound", "conflict", "interception-warning"],
        "launches": ["initial", "persistence-review"]
    });
    fs::write(
        root.join("preferences-command-configuration-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(())
}

fn create_files_review_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let projects = [
        root.join("files-empty"),
        root.join("files-one"),
        root.join("files-many"),
        root.join("files-overflow"),
    ];
    for project in &projects {
        write_files_corpus(project)?;
    }
    Ok(projects.into_iter().collect())
}

fn create_git_review_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let main = root.join("git-review-main");
    let linked = root.join("git-review-linked");
    let detached = root.join("git-review-detached");
    fs::create_dir_all(main.join("src"))?;
    fs::create_dir_all(main.join("docs"))?;
    fs::create_dir_all(main.join("assets"))?;
    fs::create_dir_all(main.join("deeply/nested/review/contracts"))?;

    fs::write(
        main.join("README.md"),
        "# Layer 8 Git Review\n\nOne continuous Working Tree feed.\n",
    )?;
    fs::write(
        main.join("src/shared.rs"),
        "pub fn staged_and_unstaged() {\n    println!(\"baseline\");\n}\n",
    )?;
    fs::write(
        main.join("src/modified.rs"),
        "pub fn modified() {\n    println!(\"before\");\n}\n",
    )?;
    fs::write(main.join("src/deleted.rs"), "pub fn deleted() {}\n")?;
    fs::write(main.join("src/renamed.rs"), "pub fn renamed() {}\n")?;
    fs::write(
        main.join("docs/wrapped.md"),
        "This baseline line is intentionally replaced during the review fixture.\n",
    )?;
    fs::write(
        main.join("deeply/nested/review/contracts/extraordinarily-long-file-name-for-leading-truncation-and-feed-navigation.rs"),
        "pub const LONG_PATH: &str = \"baseline\";\n",
    )?;
    fs::write(main.join("conflict.txt"), "base\n")?;
    fs::write(main.join("assets/logo.bin"), [0_u8, 1, 2, 3, 4, 5])?;
    let large_baseline = (0..180)
        .map(|line| format!("baseline line {line:03}\n"))
        .collect::<String>();
    fs::write(main.join("docs/large-diff.txt"), large_baseline)?;

    run_git(&main, &["init", "-q", "-b", "main"])?;
    run_git(&main, &["config", "user.email", "fixture@example.com"])?;
    run_git(&main, &["config", "user.name", "Iced Fixture"])?;
    run_git(&main, &["add", "-A"])?;
    run_git(&main, &["commit", "-q", "-m", "Initial Layer 8 fixture"])?;

    run_git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked-review",
            linked.to_string_lossy().as_ref(),
        ],
    )?;
    run_git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            detached.to_string_lossy().as_ref(),
            "HEAD",
        ],
    )?;
    fs::write(
        linked.join("README.md"),
        "# Linked worktree\n\nThis change belongs to a linked worktree project.\n",
    )?;
    fs::write(
        detached.join("README.md"),
        "# Detached worktree\n\nThis project has a detached HEAD.\n",
    )?;

    run_git(&main, &["switch", "-q", "-c", "conflict-side"])?;
    fs::write(main.join("conflict.txt"), "change from conflict-side\n")?;
    run_git(&main, &["add", "conflict.txt"])?;
    run_git(&main, &["commit", "-q", "-m", "Conflict side"])?;
    run_git(&main, &["switch", "-q", "main"])?;
    fs::write(main.join("conflict.txt"), "change from main\n")?;
    run_git(&main, &["add", "conflict.txt"])?;
    run_git(&main, &["commit", "-q", "-m", "Conflict main"])?;
    let _ = run_git(&main, &["merge", "--no-edit", "conflict-side"]);

    fs::write(
        main.join("src/shared.rs"),
        "pub fn staged_and_unstaged() {\n    println!(\"staged revision\");\n}\n",
    )?;
    run_git(&main, &["add", "src/shared.rs"])?;
    fs::write(
        main.join("src/shared.rs"),
        "pub fn staged_and_unstaged() {\n    println!(\"staged revision\");\n    println!(\"working tree revision\");\n}\n",
    )?;
    fs::write(
        main.join("src/added.rs"),
        "pub fn added_for_review() {\n    println!(\"staged addition\");\n}\n",
    )?;
    run_git(&main, &["add", "src/added.rs"])?;
    fs::write(
        main.join("src/modified.rs"),
        "pub fn modified() {\n    println!(\"after\");\n    println!(\"working tree\");\n}\n",
    )?;
    fs::remove_file(main.join("src/deleted.rs"))?;
    run_git(
        &main,
        &["mv", "src/renamed.rs", "src/renamed_for_review.rs"],
    )?;
    fs::write(
        main.join("docs/wrapped.md"),
        "This replacement line is deliberately long enough to wrap in a narrow unified diff while the line number and code baselines remain vertically centered across every visual row.\n",
    )?;
    fs::write(
        main.join("deeply/nested/review/contracts/extraordinarily-long-file-name-for-leading-truncation-and-feed-navigation.rs"),
        "pub const LONG_PATH: &str = \"changed for the continuous working tree feed\";\n",
    )?;
    fs::write(
        main.join("notes-untracked.md"),
        "# Untracked\n\nThis file proves untracked content renders progressively.\n",
    )?;
    fs::create_dir_all(main.join(".agents/hooks"))?;
    fs::create_dir_all(main.join(".claude"))?;
    fs::create_dir_all(main.join("notes with spaces/日本語"))?;
    fs::write(main.join(".agents/hooks/on-save.sh"), "#!/bin/sh\nexit 0\n")?;
    fs::write(main.join(".claude/settings.json"), "{}\n")?;
    fs::write(
        main.join("notes with spaces/日本語/review.md"),
        "# Nested untracked leaf\n",
    )?;
    fs::write(main.join("empty-untracked.txt"), "")?;
    fs::write(main.join("assets/logo.bin"), [0_u8, 9, 8, 7, 6, 5, 4, 3])?;
    let large_changed = (0..180)
        .map(|line| format!("changed line {line:03} for progressive loading\n"))
        .collect::<String>();
    fs::write(main.join("docs/large-diff.txt"), large_changed)?;

    Ok(vec![linked, detached, main])
}

fn create_git_progressive_catalog_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("git-progressive-catalog");
    let submodule_source = root.join("git-progressive-submodule-source");
    fs::create_dir_all(&submodule_source)?;
    fs::write(
        submodule_source.join("README.md"),
        "# Progressive catalog Gitlink\n",
    )?;
    run_git(&submodule_source, &["init", "-q", "-b", "main"])?;
    run_git(
        &submodule_source,
        &["config", "user.email", "fixture@example.com"],
    )?;
    run_git(&submodule_source, &["config", "user.name", "Iced Fixture"])?;
    run_git(&submodule_source, &["add", "README.md"])?;
    run_git(
        &submodule_source,
        &["commit", "-q", "-m", "Initial Gitlink fixture"],
    )?;

    fs::create_dir_all(&project)?;
    fs::create_dir_all(project.join("00-semantic"))?;
    fs::write(
        project.join("README.md"),
        "# Progressive Git Catalog\n\nThe fixture contains 20,000 changed leaf files.\n",
    )?;
    fs::write(
        project.join("00-semantic/binary-logo.bin"),
        [0_u8, 1, 2, 3, 4, 5, 6, 7],
    )?;
    fs::write(
        project.join("00-semantic/mode-only.sh"),
        "#!/bin/sh\nprintf 'semantic metadata fixture\\n'\n",
    )?;
    run_git(&project, &["init", "-q", "-b", "main"])?;
    run_git(&project, &["config", "user.email", "fixture@example.com"])?;
    run_git(&project, &["config", "user.name", "Iced Fixture"])?;
    let submodule_source = submodule_source.to_string_lossy();
    run_git(
        &project,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            submodule_source.as_ref(),
            "00-semantic/gitlink",
        ],
    )?;
    run_git(&project, &["add", "-A"])?;
    run_git(
        &project,
        &["commit", "-q", "-m", "Initial progressive catalog fixture"],
    )?;
    fs::write(
        project.join("README.md"),
        "# Progressive Git Catalog\n\nThe first batch appears while 20,000 leaf changes continue indexing.\n",
    )?;
    fs::write(
        project.join("00-semantic/binary-logo.bin"),
        [0_u8, 9, 8, 7, 6, 5, 4, 3],
    )?;
    run_git(
        &project,
        &["update-index", "--chmod=+x", "00-semantic/mode-only.sh"],
    )?;
    let submodule_checkout = project.join("00-semantic/gitlink");
    run_git(
        &submodule_checkout,
        &["config", "user.email", "fixture@example.com"],
    )?;
    run_git(
        &submodule_checkout,
        &["config", "user.name", "Iced Fixture"],
    )?;
    fs::write(
        submodule_checkout.join("README.md"),
        "# Progressive catalog Gitlink\n\nChanged Gitlink commit.\n",
    )?;
    run_git(&submodule_checkout, &["add", "README.md"])?;
    run_git(
        &submodule_checkout,
        &["commit", "-q", "-m", "Advance Gitlink fixture"],
    )?;
    for index in 0..20_000 {
        let directory = project.join(format!("generated/{:04}", index / 100));
        fs::create_dir_all(&directory)?;
        fs::write(
            directory.join(format!("leaf-{index:05}.txt")),
            format!("progressive leaf {index}\n"),
        )?;
    }
    Ok(vec![project])
}

fn create_git_hunk_actions_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("git-hunk-actions");
    let conflict = root.join("git-hunk-conflict");
    fs::create_dir_all(&project)?;
    fs::create_dir_all(&conflict)?;

    let baseline = (1..=24)
        .map(|line| format!("baseline line {line:02}\n"))
        .collect::<String>();
    for path in [
        "mixed-sources.txt",
        "working-hunks.txt",
        "rename-before.txt",
        "deleted.txt",
        "whitespace.txt",
        "no-final-newline.txt",
    ] {
        fs::write(project.join(path), &baseline)?;
    }
    fs::write(
        project.join("00-wrapped-code.rs"),
        r#"pub struct ReviewRequest {
    pub repository: String,
    pub requested_paths: Vec<String>,
}

pub fn describe_review(request: &ReviewRequest) -> String {
    format!("Review {} paths from {} while preserving the complete stable projection until every replacement patch is ready.", request.requested_paths.len(), request.repository)
}
"#,
    )?;
    fs::write(
        project.join("01-wrapped-markdown.md"),
        r#"---
title: Wrapped diff review
audience: maintainers
---

# Atomic presentation

The stable review remains visible while the replacement catalog and every required patch are prepared outside the visible projection.

```rust
let publication = prepare_replacement(&stable_catalog, &replacement_patches)?;
```
"#,
    )?;
    fs::write(project.join("binary.bin"), [0_u8, 1, 2, 3, 4, 5])?;
    fs::write(
        project.join("README.md"),
        "# Layer 8B.2 Git Mutations\n\nThis isolated repository exercises exact file, hunk, bulk, and commit operations.\n",
    )?;
    run_git(&project, &["init", "-q", "-b", "main"])?;
    run_git(&project, &["config", "user.email", "fixture@example.com"])?;
    run_git(&project, &["config", "user.name", "Iced Fixture"])?;
    run_git(&project, &["add", "-A"])?;
    run_git(
        &project,
        &["commit", "-q", "-m", "Initial hunk mutation fixture"],
    )?;
    seed_git_hunk_action_changes(&project)?;

    fs::write(conflict.join("conflict.txt"), "baseline\n")?;
    run_git(&conflict, &["init", "-q", "-b", "main"])?;
    run_git(&conflict, &["config", "user.email", "fixture@example.com"])?;
    run_git(&conflict, &["config", "user.name", "Iced Fixture"])?;
    run_git(&conflict, &["add", "conflict.txt"])?;
    run_git(&conflict, &["commit", "-q", "-m", "Conflict baseline"])?;
    run_git(&conflict, &["switch", "-q", "-c", "conflict-side"])?;
    fs::write(conflict.join("conflict.txt"), "side\n")?;
    run_git(&conflict, &["add", "conflict.txt"])?;
    run_git(&conflict, &["commit", "-q", "-m", "Conflict side"])?;
    run_git(&conflict, &["switch", "-q", "main"])?;
    fs::write(conflict.join("conflict.txt"), "main\n")?;
    run_git(&conflict, &["add", "conflict.txt"])?;
    run_git(&conflict, &["commit", "-q", "-m", "Conflict main"])?;
    let _ = run_git(&conflict, &["merge", "--no-edit", "conflict-side"]);
    let failing_hook = conflict.join(".git/hooks/pre-commit");
    fs::write(
        &failing_hook,
        "#!/bin/sh\n\
         printf '%s\\n' 'Fixture pre-commit hook intentionally rejects this commit.' >&2\n\
         exit 1\n",
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&failing_hook)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&failing_hook, permissions)?;
    }

    Ok(vec![conflict, project])
}

fn create_git_repository_operations_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let project = root.join("git-repository-operations");
    let origin = root.join("git-repository-origin.git");
    let linked_review = root.join("git-repository-linked-review");
    let linked_tests = root.join("git-repository-linked-tests");
    let linked_detached = root.join("git-repository-linked-detached");
    fs::create_dir_all(&project)?;
    fs::create_dir_all(&origin)?;
    fs::write(
        project.join("README.md"),
        "# Layer 8B.3 Repository Operations\n\nThis fixture exercises bounded branch navigation, linked worktrees, safe merges, and synchronization.\n",
    )?;
    fs::write(project.join("src.txt"), "baseline\n")?;
    run_git(&project, &["init", "-q", "-b", "main"])?;
    run_git(&project, &["config", "user.email", "fixture@example.com"])?;
    run_git(&project, &["config", "user.name", "Iced Fixture"])?;
    run_git(&project, &["add", "-A"])?;
    run_git(
        &project,
        &[
            "commit",
            "-q",
            "-m",
            "Initial repository operations fixture",
        ],
    )?;
    run_git(&origin, &["init", "-q", "--bare"])?;
    let origin_path = origin.to_string_lossy();
    run_git(&project, &["remote", "add", "origin", origin_path.as_ref()])?;
    run_git(&project, &["push", "-q", "-u", "origin", "main"])?;
    run_git(&project, &["branch", "merged-ready"])?;

    run_git(&project, &["switch", "-q", "-c", "clean-merge"])?;
    fs::write(
        project.join("clean-merge.txt"),
        "This branch merges cleanly into main.\n",
    )?;
    run_git(&project, &["add", "clean-merge.txt"])?;
    run_git(&project, &["commit", "-q", "-m", "Add clean merge fixture"])?;
    run_git(&project, &["switch", "-q", "main"])?;

    run_git(&project, &["switch", "-q", "-c", "conflict-side"])?;
    fs::write(project.join("conflict.txt"), "conflict from side branch\n")?;
    run_git(&project, &["add", "conflict.txt"])?;
    run_git(&project, &["commit", "-q", "-m", "Conflict side"])?;
    run_git(&project, &["switch", "-q", "main"])?;
    fs::write(project.join("conflict.txt"), "conflict from main branch\n")?;
    run_git(&project, &["add", "conflict.txt"])?;
    run_git(&project, &["commit", "-q", "-m", "Conflict main"])?;

    run_git(&project, &["switch", "-q", "-c", "binary-side"])?;
    fs::write(
        project.join("binary-conflict.bin"),
        [0_u8, 1, 2, 3, 0, 4, 5, 6],
    )?;
    run_git(&project, &["add", "binary-conflict.bin"])?;
    run_git(&project, &["commit", "-q", "-m", "Binary conflict side"])?;
    run_git(&project, &["switch", "-q", "main"])?;
    fs::write(
        project.join("binary-conflict.bin"),
        [0_u8, 9, 8, 7, 0, 6, 5, 4],
    )?;
    run_git(&project, &["add", "binary-conflict.bin"])?;
    run_git(&project, &["commit", "-q", "-m", "Binary conflict main"])?;
    run_git(&project, &["push", "-q", "origin", "main"])?;

    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&project)
        .output()
        .context("failed to resolve repository fixture HEAD")?;
    if !head.status.success() {
        bail!("failed to resolve repository fixture HEAD");
    }
    let head = String::from_utf8(head.stdout)?.trim().to_owned();
    for (namespace, count) in [
        (project.join(".git/refs/heads/review"), 240_usize),
        (project.join(".git/refs/remotes/origin/archive"), 240_usize),
    ] {
        fs::create_dir_all(&namespace)?;
        for index in 0..count {
            fs::write(
                namespace.join(format!("branch-{index:04}")),
                format!("{head}\n"),
            )?;
        }
    }

    run_git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked-review",
            linked_review.to_string_lossy().as_ref(),
            "main",
        ],
    )?;
    run_git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked_detached.to_string_lossy().as_ref(),
            "main",
        ],
    )?;
    fs::write(
        linked_detached.join("detached-worktree.txt"),
        "This commit exists only at the detached worktree HEAD and can be merged explicitly.\n",
    )?;
    run_git(&linked_detached, &["add", "detached-worktree.txt"])?;
    run_git(
        &linked_detached,
        &["commit", "-q", "-m", "Detached worktree review"],
    )?;
    run_git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked-tests",
            linked_tests.to_string_lossy().as_ref(),
            "main",
        ],
    )?;
    fs::write(
        linked_tests.join("dirty-worktree.txt"),
        "This linked worktree is intentionally dirty.\n",
    )?;
    fs::write(
        project.join("README.md"),
        "# Layer 8B.3 Repository Operations\n\nThe current working tree has an intentional review change while hundreds of local and remote refs remain searchable.\n",
    )?;
    fs::write(project.join("untracked.txt"), "safe mutation fixture\n")?;
    Ok(vec![project])
}

fn create_git_remote_synchronization_fixture(root: &Path) -> Result<Vec<PathBuf>> {
    let (behind, behind_remote) = initialize_remote_sync_project(
        root,
        "git-remote-behind",
        "upstream",
        true,
        "Behind: fetch metadata is current and a fast-forward-only pull is available.",
    )?;
    commit_to_remote_peer(
        root,
        &behind_remote,
        "behind",
        "remote-change.txt",
        "This change exists on the selected upstream and is ready to pull.\n",
        "Remote change for fast-forward pull",
    )?;
    run_git(&behind, &["fetch", "-q", "upstream"])?;

    let (ahead, ahead_remote) = initialize_remote_sync_project(
        root,
        "git-remote-ahead",
        "team",
        true,
        "Ahead: the local branch has one commit ready to push. The remote hook is deliberately slow so cancellation can be reviewed.",
    )?;
    fs::write(
        ahead.join("local-change.txt"),
        "This local commit is ready to push to the exact configured upstream.\n",
    )?;
    run_git(&ahead, &["add", "local-change.txt"])?;
    run_git(
        &ahead,
        &["commit", "-q", "-m", "Local change ready to push"],
    )?;
    write_slow_receive_hook(&ahead_remote)?;

    let (diverged, diverged_remote) = initialize_remote_sync_project(
        root,
        "git-remote-diverged",
        "upstream",
        true,
        "Diverged: Pull and Push must stay disabled with an explicit remediation message.",
    )?;
    fs::write(
        diverged.join("local-divergence.txt"),
        "This commit exists only on the local branch.\n",
    )?;
    run_git(&diverged, &["add", "local-divergence.txt"])?;
    run_git(&diverged, &["commit", "-q", "-m", "Local divergent change"])?;
    commit_to_remote_peer(
        root,
        &diverged_remote,
        "diverged",
        "remote-divergence.txt",
        "This commit exists only on the remote branch.\n",
        "Remote divergent change",
    )?;
    run_git(&diverged, &["fetch", "-q", "upstream"])?;

    let (no_upstream, no_upstream_remote) = initialize_remote_sync_project(
        root,
        "git-remote-no-upstream",
        "upstream",
        false,
        "No upstream: choose between multiple remotes, configure an exact upstream, or create a local branch from a remote-only ref.",
    )?;
    let mirror = root.join("git-remote-no-upstream-mirror.git");
    fs::create_dir_all(&mirror)?;
    run_git(&mirror, &["init", "-q", "--bare"])?;
    run_git(&mirror, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
    run_git(
        &no_upstream,
        &["remote", "add", "mirror", mirror.to_string_lossy().as_ref()],
    )?;
    run_git(&no_upstream, &["push", "-q", "mirror", "main"])?;
    run_git(
        &no_upstream,
        &["push", "-q", "upstream", "main:review/remote-only"],
    )?;
    run_git(&no_upstream, &["fetch", "-q", "upstream"])?;
    run_git(&no_upstream, &["fetch", "-q", "mirror"])?;
    debug_assert!(no_upstream_remote.exists());

    let (up_to_date, _) = initialize_remote_sync_project(
        root,
        "git-remote-up-to-date",
        "origin",
        true,
        "Up to date: Fetch remains available while Pull and Push explain their no-op state.",
    )?;

    let (missing_upstream, missing_upstream_remote) = initialize_remote_sync_project(
        root,
        "git-remote-missing-upstream",
        "upstream",
        true,
        "Missing upstream: the configured remote branch was deleted after tracking was established. Use Push to choose a replacement remote and recreate the upstream.",
    )?;
    run_git(
        &missing_upstream_remote,
        &["update-ref", "-d", "refs/heads/main"],
    )?;
    run_git(&missing_upstream, &["fetch", "-q", "--prune", "upstream"])?;

    let (unavailable_remote, unavailable_remote_path) = initialize_remote_sync_project(
        root,
        "git-remote-unavailable",
        "offline",
        false,
        "Unavailable remote: the cached remote branch remains visible, but Fetch must fail semantically while the last-good repository projection remains usable.",
    )?;
    let unavailable_storage = root.join(".git-remote-unavailable-offline.git");
    fs::rename(&unavailable_remote_path, &unavailable_storage)?;

    Ok(vec![
        behind,
        ahead,
        diverged,
        no_upstream,
        up_to_date,
        missing_upstream,
        unavailable_remote,
    ])
}

fn initialize_remote_sync_project(
    root: &Path,
    project_name: &str,
    remote_name: &str,
    set_upstream: bool,
    description: &str,
) -> Result<(PathBuf, PathBuf)> {
    let project = root.join(project_name);
    let remote = root.join(format!("{project_name}-remote.git"));
    fs::create_dir_all(&project)?;
    fs::create_dir_all(&remote)?;
    fs::write(
        project.join("README.md"),
        format!("# Layer 8B.3B Remote Synchronization\n\n{description}\n"),
    )?;
    run_git(&project, &["init", "-q", "-b", "main"])?;
    run_git(&project, &["config", "user.email", "fixture@example.com"])?;
    run_git(&project, &["config", "user.name", "Iced Fixture"])?;
    run_git(&project, &["add", "README.md"])?;
    run_git(
        &project,
        &["commit", "-q", "-m", "Remote synchronization baseline"],
    )?;
    run_git(&remote, &["init", "-q", "--bare"])?;
    run_git(&remote, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
    run_git(
        &project,
        &[
            "remote",
            "add",
            remote_name,
            remote.to_string_lossy().as_ref(),
        ],
    )?;
    if set_upstream {
        run_git(&project, &["push", "-q", "-u", remote_name, "main"])?;
    } else {
        run_git(&project, &["push", "-q", remote_name, "main"])?;
    }
    Ok((project, remote))
}

fn commit_to_remote_peer(
    root: &Path,
    remote: &Path,
    peer_suffix: &str,
    file_name: &str,
    contents: &str,
    message: &str,
) -> Result<()> {
    let peer = root.join(format!(".git-remote-peer-{peer_suffix}"));
    run_git(
        root,
        &[
            "clone",
            "-q",
            remote.to_string_lossy().as_ref(),
            peer.to_string_lossy().as_ref(),
        ],
    )?;
    run_git(&peer, &["config", "user.email", "peer@example.com"])?;
    run_git(&peer, &["config", "user.name", "Remote Fixture Peer"])?;
    fs::write(peer.join(file_name), contents)?;
    run_git(&peer, &["add", file_name])?;
    run_git(&peer, &["commit", "-q", "-m", message])?;
    run_git(&peer, &["push", "-q", "origin", "main"])
}

fn write_slow_receive_hook(remote: &Path) -> Result<()> {
    let hook = remote.join("hooks/pre-receive");
    fs::write(
        &hook,
        "#!/bin/sh\n# Deliberately slow, local-only hook for cancellation review.\nsleep 8\ncat >/dev/null\nexit 0\n",
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&hook)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&hook, permissions)?;
    }
    Ok(())
}

fn seed_git_hunk_action_changes(project: &Path) -> Result<()> {
    let lines = |first: &str, last: &str| {
        (1..=24)
            .map(|line| match line {
                2 => format!("{first}\n"),
                23 => format!("{last}\n"),
                _ => format!("baseline line {line:02}\n"),
            })
            .collect::<String>()
    };

    fs::write(
        project.join("mixed-sources.txt"),
        lines("staged first hunk", "baseline line 23"),
    )?;
    run_git(project, &["add", "mixed-sources.txt"])?;
    fs::write(
        project.join("mixed-sources.txt"),
        lines("staged first hunk", "working tree second hunk"),
    )?;
    fs::write(
        project.join("working-hunks.txt"),
        lines("working first hunk", "working second hunk"),
    )?;
    run_git(project, &["mv", "rename-before.txt", "rename-after.txt"])?;
    fs::remove_file(project.join("deleted.txt"))?;
    fs::write(
        project.join("untracked with spaces 日本語.txt"),
        "untracked fixture leaf\n",
    )?;
    fs::write(project.join("binary.bin"), [0_u8, 9, 8, 7, 6, 5, 4])?;
    fs::write(
        project.join("whitespace.txt"),
        "baseline line 01\n  whitespace-only change  \nbaseline line 03\n",
    )?;
    fs::write(
        project.join("no-final-newline.txt"),
        b"replacement without final newline",
    )?;
    fs::write(
        project.join("00-wrapped-code.rs"),
        r#"pub struct ReviewRequest {
    pub repository: String,
    pub requested_paths: Vec<String>,
}

pub fn describe_review(request: &ReviewRequest) -> String {
    format!("Review {} paths from {} while keeping line numbers aligned to the first visual line in both unified and side-by-side diff layouts.", request.requested_paths.len(), request.repository)
}
"#,
    )?;
    fs::write(
        project.join("01-wrapped-markdown.md"),
        r#"---
title: Wrapped diff review
audience: maintainers
---

# Atomic presentation

The stable review remains visible while the replacement catalog, source ownership, syntax-highlighted code, Markdown prose, and every required patch are prepared outside the visible projection.

```rust
let publication = commit_complete_projection(stable_catalog, replacement_patches)?;
```
"#,
    )?;
    Ok(())
}

pub fn reset_git_hunk_actions_fixture(project: &Path) -> Result<()> {
    run_git(project, &["reset", "--hard", "-q", "HEAD"])?;
    run_git(project, &["clean", "-q", "-f", "-d"])?;
    seed_git_hunk_action_changes(project)
}

fn write_files_corpus(root: &Path) -> Result<()> {
    write_project(root, "README.md", FILES_REVIEW_README_BASELINE)?;
    fs::write(root.join("CHANGELOG.md"), FILES_REVIEW_CHANGELOG)?;
    fs::create_dir_all(root.join("src"))?;
    fs::create_dir_all(root.join("docs"))?;
    fs::create_dir_all(root.join("notes"))?;
    fs::write(
        root.join("docs/architecture.md"),
        FILES_REVIEW_ARCHITECTURE_BASELINE,
    )?;
    for (path, contents) in [
        ("src/main.rs", FILES_REVIEW_MAIN_BASELINE),
        ("src/lib.rs", FILES_REVIEW_LIB_BASELINE),
        ("src/workspace.rs", FILES_REVIEW_WORKSPACE),
        ("src/inspector.rs", FILES_REVIEW_PANE_SOURCE),
        ("src/git.rs", FILES_REVIEW_GIT),
        ("src/files.rs", FILES_REVIEW_FILES),
        ("src/theme.rs", FILES_REVIEW_THEME),
        ("src/persistence.rs", FILES_REVIEW_PERSISTENCE),
    ] {
        fs::write(root.join(path), contents)?;
    }
    if !root.join(".git").exists() {
        run_git(root, &["init", "-q"])?;
        run_git(root, &["config", "user.email", "fixture@example.com"])?;
        run_git(root, &["config", "user.name", "Iced Fixture"])?;
        run_git(root, &["add", "-A"])?;
        run_git(root, &["commit", "-q", "-m", "Initial fixture"])?;
    }

    fs::write(root.join("src/lib.rs"), FILES_REVIEW_LIB_STAGED)?;
    fs::write(
        root.join("docs/architecture.md"),
        FILES_REVIEW_ARCHITECTURE_STAGED,
    )?;
    run_git(root, &["add", "src/lib.rs", "docs/architecture.md"])?;

    fs::write(root.join("README.md"), FILES_REVIEW_README_UNSTAGED)?;
    fs::write(root.join("src/main.rs"), FILES_REVIEW_MAIN_UNSTAGED)?;
    fs::write(root.join("notes/review.md"), FILES_REVIEW_NOTES_UNTRACKED)?;
    Ok(())
}

const FILES_REVIEW_README_BASELINE: &str = r#"---
title: Files Review Workbench
description: Deterministic content for editor, Markdown, and Git review.
status: active
tags:
  - iced
  - terminal
  - ux
---

# Files Review Workbench

This fixture exercises the complete Files surface with realistic content,
long lines, Markdown structures, syntax highlighting, and repository changes.

> The fixture is deterministic: every launch begins with the same documents,
> Git state, and Inspector presentation.

## What this covers

- [x] YAML front matter
- [x] Prose, emphasis, and inline `code`
- [x] Fenced code blocks with language tags
- [x] Tables, links, quotes, and nested lists
- [ ] Final visual approval

| Surface | Purpose | Expected behavior |
| --- | --- | --- |
| Raw | Edit source | Wrapped code editor with line numbers |
| Preview | Read rendered Markdown | Proportional prose and highlighted code |
| Git | Review changes | Staged and unstaged state remain distinct |

## Rust example

```rust
#[derive(Clone, Debug)]
pub struct PaneContract {
    pub minimum_width: f32,
    pub resizable: bool,
}

impl PaneContract {
    pub fn accepts(&self, width: f32) -> bool {
        width >= self.minimum_width
    }
}
```

## Configuration example

```yaml
workbench:
  project_rail:
    pinned: true
    width: 280
  inspector:
    open: true
    mode: files
```

## Review workflow

1. Switch between the fixture projects.
2. Compare empty, single, many, and overflow tab states.
3. Toggle this document between Raw and Preview.
4. Inspect staged, unstaged, and untracked repository entries.

See [the architecture notes](docs/architecture.md) for the containment model.
"#;

const FILES_REVIEW_README_UNSTAGED: &str = r#"---
title: Files Review Workbench
description: Deterministic content for editor, Markdown, and Git review.
status: review
tags:
  - iced
  - terminal
  - ux
---

# Files Review Workbench

This fixture exercises the complete Files surface with realistic content,
long lines, Markdown structures, syntax highlighting, and repository changes.

> The fixture is deterministic: every launch begins with the same documents,
> Git state, and Inspector presentation.

## What this covers

- [x] YAML front matter
- [x] Prose, emphasis, and inline `code`
- [x] Fenced code blocks with language tags
- [x] Tables, links, quotes, and nested lists
- [ ] Final visual approval

| Surface | Purpose | Expected behavior |
| --- | --- | --- |
| Raw | Edit source | Wrapped code editor with line numbers |
| Preview | Read rendered Markdown | Proportional prose and highlighted code |
| Git | Review changes | Staged and unstaged state remain distinct |

## Rust example

```rust
#[derive(Clone, Debug)]
pub struct PaneContract {
    pub minimum_width: f32,
    pub resizable: bool,
}

impl PaneContract {
    pub fn accepts(&self, width: f32) -> bool {
        width >= self.minimum_width
    }
}
```

## Configuration example

```yaml
workbench:
  project_rail:
    pinned: true
    width: 280
  inspector:
    open: true
    mode: files
```

## Review workflow

1. Switch between the fixture projects.
2. Compare empty, single, many, and overflow tab states.
3. Toggle this document between Raw and Preview.
4. Inspect staged, unstaged, and untracked repository entries.

### Unstaged review note

The production review added this paragraph after the baseline commit so the
editor and Git surfaces have a substantial unstaged Markdown hunk to display.

See [the architecture notes](docs/architecture.md) for the containment model.
"#;

const FILES_REVIEW_ARCHITECTURE_BASELINE: &str = r#"---
title: Workbench Architecture
audience: contributors
---

# Workbench Architecture

The workbench separates semantic ownership from visible placement.

```text
WindowWorkspace
└── WorkbenchShell
    ├── ProjectNavigation
    └── ProjectWorkbench
        ├── PaneWorkspace
        └── InspectorWorkspace
```

## Invariants

1. Parents own outer geometry and separators.
2. Children render only inside assigned slots.
3. Pane state is scoped by project and stable identity.

```rust
pub enum WorkspacePane {
    Terminal(PaneWorkspace),
    Inspector(InspectorWorkspace),
}
```
"#;

const FILES_REVIEW_ARCHITECTURE_STAGED: &str = r#"---
title: Workbench Architecture
audience: contributors
reviewed: false
---

# Workbench Architecture

The workbench separates semantic ownership from visible placement.

```text
WindowWorkspace
└── WorkbenchShell
    ├── ProjectNavigation
    └── ProjectWorkbench
        ├── PaneWorkspace
        └── InspectorWorkspace
```

## Invariants

1. Parents own outer geometry and separators.
2. Children render only inside assigned slots.
3. Pane state is scoped by project and stable identity.
4. Temporary overlays never resize their base workbench.

```rust
pub enum WorkspacePane {
    Terminal(PaneWorkspace),
    Inspector(InspectorWorkspace),
}

pub struct PaneRegion {
    pub bounds: Rectangle,
    pub edge_ownership: EdgeMask,
}
```

> This staged revision adds the explicit overlay and edge-ownership contracts.
"#;

const FILES_REVIEW_NOTES_UNTRACKED: &str = r#"---
title: Review Notes
draft: true
reviewers:
  - design
  - engineering
---

# Review Notes

This file is intentionally untracked.

## Questions

- Does the active tab remain obvious in every density?
  - Check hover independently.
  - Check the embedded close action independently.
- Does Markdown Preview preserve readable measure?
- Are staged and unstaged colors semantic but restrained?

```json
{
  "scenario": "files-overflow",
  "expected_tabs": 12,
  "wrap": true
}
```

> Do not treat this draft as an approved contract.
"#;

const FILES_REVIEW_CHANGELOG: &str = r#"# Changelog

## Unreleased

### Added

- Project-scoped Files review fixtures.
- Exclusive mode controls for Files/Git and Raw/Preview.
- Deterministic staged, unstaged, and untracked changes.

### Changed

- Tab overflow preserves a stable trailing action cluster.
- Resize boundaries use independent visual and interaction geometry.

## 0.1.0

- Initial fixture baseline.
"#;

const FILES_REVIEW_MAIN_BASELINE: &str = r#"use std::path::PathBuf;

#[derive(Clone, Debug)]
struct LaunchOptions {
    project: PathBuf,
    inspector_open: bool,
    wrap_long_lines: bool,
}

impl LaunchOptions {
    fn fixture(project: impl Into<PathBuf>) -> Self {
        Self {
            project: project.into(),
            inspector_open: true,
            wrap_long_lines: true,
        }
    }
}

fn describe(options: &LaunchOptions) -> String {
    format!(
        "project={} inspector={} wrap={}",
        options.project.display(),
        options.inspector_open,
        options.wrap_long_lines
    )
}

fn main() {
    let options = LaunchOptions::fixture("files-review");
    println!("{}", describe(&options));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_defaults_to_an_open_inspector() {
        let options = LaunchOptions::fixture("workspace");
        assert!(options.inspector_open);
        assert!(options.wrap_long_lines);
    }
}
"#;

const FILES_REVIEW_MAIN_UNSTAGED: &str = r#"use std::path::PathBuf;

#[derive(Clone, Debug)]
struct LaunchOptions {
    project: PathBuf,
    inspector_open: bool,
    wrap_long_lines: bool,
    density: &'static str,
}

impl LaunchOptions {
    fn fixture(project: impl Into<PathBuf>) -> Self {
        Self {
            project: project.into(),
            inspector_open: true,
            wrap_long_lines: true,
            density: "standard",
        }
    }
}

fn describe(options: &LaunchOptions) -> String {
    format!(
        "project={} inspector={} wrap={} density={}",
        options.project.display(),
        options.inspector_open,
        options.wrap_long_lines,
        options.density
    )
}

fn main() {
    let options = LaunchOptions::fixture("files-review");
    println!("{}", describe(&options));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_defaults_to_an_open_inspector() {
        let options = LaunchOptions::fixture("workspace");
        assert!(options.inspector_open);
        assert!(options.wrap_long_lines);
        assert_eq!(options.density, "standard");
    }
}
"#;

const FILES_REVIEW_LIB_BASELINE: &str = r#"pub mod files;
pub mod git;
pub mod inspector;
pub mod persistence;
pub mod theme;
pub mod workspace;

pub const APPLICATION_NAME: &str = "Ultra Terminal";

pub fn supported_surfaces() -> &'static [&'static str] {
    &["terminal", "files", "git"]
}
"#;

const FILES_REVIEW_LIB_STAGED: &str = r#"pub mod files;
pub mod git;
pub mod inspector;
pub mod persistence;
pub mod theme;
pub mod workspace;

pub const APPLICATION_NAME: &str = "Ultra Terminal";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkbenchSurface {
    Terminal,
    Files,
    Git,
}

pub fn supported_surfaces() -> &'static [WorkbenchSurface] {
    &[
        WorkbenchSurface::Terminal,
        WorkbenchSurface::Files,
        WorkbenchSurface::Git,
    ]
}
"#;

const FILES_REVIEW_WORKSPACE: &str = r#"#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkspacePaneId(pub u64);

#[derive(Clone, Debug)]
pub enum WorkspaceLayoutNode {
    Leaf(WorkspacePaneId),
    Split {
        ratio: f32,
        first: Box<WorkspaceLayoutNode>,
        second: Box<WorkspaceLayoutNode>,
    },
}

impl WorkspaceLayoutNode {
    pub fn leaf(id: u64) -> Self {
        Self::Leaf(WorkspacePaneId(id))
    }

    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }
}
"#;

const FILES_REVIEW_PANE_SOURCE: &str = r#"#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorMode {
    Files,
    Git,
}

#[derive(Clone, Debug)]
pub struct InspectorWorkspace {
    pub mode: InspectorMode,
    pub utility_pinned: bool,
    pub selected_path: Option<String>,
}

impl Default for InspectorWorkspace {
    fn default() -> Self {
        Self {
            mode: InspectorMode::Files,
            utility_pinned: true,
            selected_path: None,
        }
    }
}
"#;

const FILES_REVIEW_GIT: &str = r#"#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Clone, Debug)]
pub struct WorkingTreeEntry {
    pub path: String,
    pub kind: ChangeKind,
    pub staged: bool,
    pub added_lines: usize,
    pub removed_lines: usize,
}

pub fn summarize(entries: &[WorkingTreeEntry]) -> (usize, usize) {
    entries.iter().fold((0, 0), |(added, removed), entry| {
        (added + entry.added_lines, removed + entry.removed_lines)
    })
}
"#;

const FILES_REVIEW_FILES: &str = r#"use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct EditorBuffer {
    pub path: PathBuf,
    pub dirty: bool,
    pub wrap_enabled: bool,
}

impl EditorBuffer {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            dirty: false,
            wrap_enabled: true,
        }
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}
"#;

const FILES_REVIEW_THEME: &str = r#"#[derive(Clone, Copy, Debug)]
pub struct WorkbenchPalette {
    pub surface_base: [f32; 4],
    pub surface_panel: [f32; 4],
    pub surface_hover: [f32; 4],
    pub accent_primary: [f32; 4],
    pub git_added: [f32; 4],
    pub git_removed: [f32; 4],
}

impl WorkbenchPalette {
    pub fn dark_fixture() -> Self {
        Self {
            surface_base: [0.19, 0.20, 0.27, 1.0],
            surface_panel: [0.16, 0.17, 0.23, 1.0],
            surface_hover: [0.32, 0.34, 0.44, 1.0],
            accent_primary: [0.79, 0.62, 0.90, 1.0],
            git_added: [0.65, 0.89, 0.63, 1.0],
            git_removed: [0.91, 0.51, 0.52, 1.0],
        }
    }
}
"#;

const FILES_REVIEW_PERSISTENCE: &str = r#"use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct PersistedBuffer {
    pub path: PathBuf,
    pub cursor_line: usize,
    pub scroll_offset: f32,
    pub markdown_preview: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PersistedInspector {
    pub open_buffers: Vec<PersistedBuffer>,
    pub active_buffer: Option<PathBuf>,
}

impl PersistedInspector {
    pub fn restore_active_index(&self) -> Option<usize> {
        let active = self.active_buffer.as_ref()?;
        self.open_buffers
            .iter()
            .position(|buffer| &buffer.path == active)
    }
}
"#;

fn write_fixture_shell(root: &Path) -> Result<()> {
    let path = root.join(".fixture-shell");
    fs::write(
        &path,
        "#!/bin/sh\n\
         printf '\\033[1;38;5;231;48;5;60m ultra-terminal \\033[0m \\033[38;5;114mfixture\\033[0m\\n'\n\
         printf '\\033[38;5;114m❯\\033[0m '\n\
         while IFS= read -r line; do\n\
           printf '%s\\n' \"$line\"\n\
           printf '\\033[38;5;114m❯\\033[0m '\n\
         done\n",
    )
    .with_context(|| format!("failed to write fixture shell {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

fn write_mouse_probe(root: &Path) -> Result<()> {
    let path = root.join(".mouse-probe");
    fs::write(
        &path,
        r#"#!/usr/bin/env python3
import os
import re
import sys
import termios
import tty

fd = sys.stdin.fileno()
previous = termios.tcgetattr(fd)
pattern = re.compile(rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])")

def describe(code, x, y, final):
    modifiers = []
    if code & 4:
        modifiers.append("shift")
    if code & 8:
        modifiers.append("alt")
    if code & 16:
        modifiers.append("ctrl")
    if code & 64:
        names = ["wheel-up", "wheel-down", "wheel-left", "wheel-right"]
        button = names[code & 3]
        kind = "scroll"
    else:
        names = ["left", "middle", "right", "none"]
        button = names[code & 3]
        kind = "release" if final == b"m" else ("motion" if code & 32 else "press")
    suffix = "+".join(modifiers) if modifiers else "none"
    return f"{kind:7} button={button:11} cell=({x:3},{y:3}) modifiers={suffix}"

try:
    tty.setraw(fd)
    sys.stdout.write("\x1b[?1049h\x1b[2J\x1b[H\x1b[?1003h\x1b[?1006h")
    sys.stdout.write("Ultra Terminal mouse probe (SGR + any-motion)\r\n")
    sys.stdout.write("Click, right-click, middle-click, drag, and wheel. Hold Shift for local selection/scrolling. Press q to quit.\r\n\r\n")
    sys.stdout.flush()
    pending = b""
    while True:
        pending += os.read(fd, 128)
        if b"\x03" in pending or b"q" in pending:
            break
        consumed = 0
        for match in pattern.finditer(pending):
            code, x, y = (int(match.group(index)) for index in (1, 2, 3))
            sys.stdout.write(describe(code, x, y, match.group(4)) + "\r\n")
            sys.stdout.flush()
            consumed = match.end()
        if consumed:
            pending = pending[consumed:]
        elif len(pending) > 64:
            pending = pending[-32:]
finally:
    sys.stdout.write("\x1b[?1006l\x1b[?1003l\x1b[?1049l\x1b[0m\r\n")
    sys.stdout.flush()
    termios.tcsetattr(fd, termios.TCSADRAIN, previous)
"#,
    )
    .with_context(|| format!("failed to write mouse probe {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

fn write_performance_probe(root: &Path) -> Result<()> {
    let path = root.join(".performance-probe");
    fs::write(
        &path,
        r#"#!/usr/bin/env python3
import os
import re
import sys
import termios
import time
import tty

fd = sys.stdin.fileno()
previous = termios.tcgetattr(fd)
pattern = re.compile(rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])")
motion_count = 0

def line(message):
    sys.stdout.write(message + "\r\n")
    sys.stdout.flush()

try:
    tty.setraw(fd)
    sys.stdout.write("\x1b[?1049h\x1b[2J\x1b[H\x1b[?1003h\x1b[?1006h")
    line("Ultra Terminal performance probe (real PTY, SGR + any-motion)")
    line("Type to measure echo. Move/click/drag/wheel to exercise TUI input.")
    line("Press b for a 400-line output burst. Hold Shift for local selection. Press q to quit.")
    line("")
    pending = b""
    latency_id = 0
    while True:
        pending += os.read(fd, 256)
        if b"\x03" in pending or pending == b"q":
            break
        if pending == b"z" and os.getenv("ULTRA_LATENCY_SAMPLES"):
            latency_id += 1
            if latency_id % 5 == 0:
                for index in range(400):
                    line(f"stream {index:03} generation-driven terminal rendering")
            line(f"echo-{latency_id:06}")
            pending = b""
            continue
        if pending == b"b":
            started = time.perf_counter_ns()
            for index in range(400):
                line(f"burst {index:03} generation-driven terminal rendering")
            elapsed = (time.perf_counter_ns() - started) / 1_000_000
            line(f"burst-written {elapsed:.2f}ms")
            pending = b""
            continue
        consumed = 0
        for match in pattern.finditer(pending):
            motion_count += 1
            code, x, y = (int(match.group(index)) for index in (1, 2, 3))
            final = match.group(4).decode()
            sys.stdout.write(
                f"\x1b[5;1Hmouse {motion_count:06} code={code:03} cell=({x:03},{y:03}) final={final}      "
            )
            sys.stdout.flush()
            consumed = match.end()
        if consumed:
            pending = pending[consumed:]
            continue
        if pending:
            for byte in pending:
                line(f"echo {chr(byte)!r} at {time.perf_counter_ns()}")
            pending = b""
finally:
    sys.stdout.write("\x1b[?1006l\x1b[?1003l\x1b[?1049l\x1b[0m\r\n")
    sys.stdout.flush()
    termios.tcsetattr(fd, termios.TCSADRAIN, previous)
"#,
    )
    .with_context(|| format!("failed to write performance probe {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

fn write_terminal_tui_compatibility_probe(root: &Path) -> Result<()> {
    let path = root.join(".terminal-tui-compatibility");
    let report_path = root.join("terminal-tui-compatibility-report.json");
    let report = serde_json::json!({
        "schema_version": 1,
        "fixture": "terminal-tui-compatibility",
        "transport": "production-real-pty",
        "content_policy": "no credentials or transcript contents",
        "stages": [
            "color-and-attributes",
            "glyphs-and-unicode",
            "screen-and-cursor",
            "keyboard-focus-and-queries",
            "mouse-gui",
            "synchronized-output-and-hyperlinks"
        ],
        "protocol_inventory": {
            "keyboard": ["kitty-csi-u", "xterm-modifyOtherKeys", "legacy"],
            "focus": ["DECSET-1004"],
            "mouse": ["DECSET-1003", "DECSET-1006"],
            "state": ["DECSET-1049", "DECSET-2026", "OSC-8"],
            "queries": ["DA1", "DA2", "DSR-5", "DSR-6", "DECRQM", "XTQMODKEYS", "kitty-flags"]
        },
        "cell_report": {"status": "not-run", "rows": 0, "cols": 0},
        "protocol_counters": {},
        "acceptance_applications": [
            {"name": "Claude Code", "version": null, "status": "not-run"},
            {"name": "Codex", "version": null, "status": "not-run"},
            {"name": "OpenCode", "version": null, "status": "not-run"},
            {"name": "Ultra IDE", "version": null, "status": "not-run"}
        ]
    });
    fs::write(&report_path, serde_json::to_vec_pretty(&report)?).with_context(|| {
        format!(
            "failed to write compatibility report {}",
            report_path.display()
        )
    })?;

    let script = r##"#!/usr/bin/env python3
import json
import os
import re
import select
import shutil
import sys
import termios
import time
import tty

REPORT_PATH = "__REPORT_PATH__"
fd = sys.stdin.fileno()
previous = termios.tcgetattr(fd)
mouse_pattern = re.compile(rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])")
csi_pattern = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]")
stage = max(1, min(6, int(os.environ.get("ULTRA_TUI_COMPAT_STAGE", "1"))))
auto_force_release = os.environ.get("ULTRA_TUI_COMPAT_AUTO_FORCE_RELEASE") == "1"
hover = None
dialog_open = False
modal = False
caret = 0
text = "click here, then type"
caret_focused = False
drag_kind = None
selection_start = None
selection_end = None
boundary_col = 56
scrollbar_pos = 10
cursor_shape = "block"
cursor_blink_enabled = True
counters = {
    "key_bytes": 0,
    "mouse_press": 0,
    "mouse_release": 0,
    "mouse_motion": 0,
    "mouse_wheel": 0,
    "outside_release": 0,
    "focus_events": 0,
    "query_responses": 0,
    "query_rounds": 0,
    "paste_markers": 0,
    "synchronized_batches": 0,
    "forced_release_probes": 0,
    "dialog_opened": 0,
    "modal_opened": 0,
    "modal_blocked_clicks": 0,
    "caret_clicks": 0,
    "text_insertions": 0,
    "selection_drags": 0,
    "boundary_drags": 0,
    "scrollbar_drags": 0,
}

def out(value):
    sys.stdout.write(value)

def flush():
    sys.stdout.flush()

def at(row, col, value):
    out(f"\x1b[{row};{col}H{value}")

def frame(title):
    cols, rows = shutil.get_terminal_size((120, 32))
    out("\x1b[2J\x1b[H")
    out("\x1b[38;2;137;180;250m╭" + "─" * max(1, cols - 2) + "╮")
    at(2, 1, "│\x1b[1;38;2;245;194;231m Ultra Terminal · Layer 5H compatibility ")
    at(2, max(2, cols - len(title) - 2), f"\x1b[2m{title}\x1b[22m │")
    for row in range(3, max(4, rows)):
        at(row, 1, "\x1b[38;2;137;180;250m│")
        at(row, cols, "│")
    at(rows, 1, "╰" + "─" * max(1, cols - 2) + "╯")
    at(rows - 1, 3, "\x1b[2m1-6 stage · ←/→ navigate · q exit\x1b[0m")
    return cols, rows

def render_colors():
    frame("1 / colors + attributes")
    at(4, 4, "\x1b[1mANSI\x1b[22m  ")
    for index in range(8):
        out(f"\x1b[3{index};4{index}m {index} Aa \x1b[0m ")
    at(6, 4, "indexed   ")
    for index in (16, 33, 60, 114, 141, 196, 231):
        out(f"\x1b[38;5;{index}m{index:>3}\x1b[0m ")
    at(8, 4, "truecolor ")
    for red, green, blue in ((245,194,231),(137,180,250),(166,227,161),(249,226,175)):
        out(f"\x1b[38;2;{red};{green};{blue}m█▓▒░\x1b[0m ")
    at(10, 4, "\x1b[1mbold\x1b[22m  \x1b[2mfaint\x1b[22m  \x1b[3mitalic\x1b[23m  \x1b[4munderline\x1b[24m  \x1b[9mstrike\x1b[29m")
    at(12, 4, "\x1b[4:2mdouble\x1b[4:0m  \x1b[4:3mcurly\x1b[4:0m  \x1b[4:4mdotted\x1b[4:0m  \x1b[4:5mdashed\x1b[4:0m")
    at(14, 4, "\x1b[58;2;245;194;231m\x1b[4munderline color\x1b[59m\x1b[24m  inverse: \x1b[7m Aa \x1b[27m  hidden:[\x1b[8msecret\x1b[28m]")
    at(16, 4, "blinking text: [\x1b[5mthis text must alternate visible and hidden\x1b[25m]")
    at(18, 4, "resets: \x1b[1;2;3;4;7;9mcombined\x1b[0m → normal")
    flush()

def render_glyphs():
    frame("2 / glyphs + Unicode")
    at(4, 4, "DEC ACS  \x1b(0lqqqqk x mqqqqj tqqnqu\x1b(B")
    at(6, 4, "box      ╭────╮ ┌─┬─┐ ╔═╦═╗ ├─┼─┤ ╰────╯")
    at(8, 4, "block    █▉▊▋▌▍▎▏ ▀▄ ░▒▓█")
    at(10, 4, "braille  ⠁⠃⠇⡇⣇⣧⣷⣿")
    at(12, 4, "Starship reference from context/starship.toml:")
    at(14, 4, "\x1b[38;2;243;139;168m\x1b[38;2;30;30;46;48;2;243;139;168m 󰀵 keith \x1b[38;2;243;139;168;48;2;250;179;135m\x1b[38;2;30;30;46m …/ultra-terminal \x1b[38;2;250;179;135;48;2;249;226;175m\x1b[38;2;30;30;46m 󰏗 v0.2.0   main \x1b[38;2;249;226;175;48;2;166;227;161m\x1b[38;2;30;30;46m  v1.97.1   v24.15.0 \x1b[38;2;166;227;161;48;2;116;199;236m\x1b[38;2;30;30;46m  18:04 \x1b[38;2;116;199;236;48;2;180;190;254m\x1b[38;2;30;30;46m 󰍛 54% \x1b[0;38;2;180;190;254m\x1b[0m")
    at(15, 4, "╰─❯")
    at(18, 4, "Occupancy: every glyph must stay between │ boundaries and fill the └──┘ guide.")
    samples = [(4, "CJK", "界"), (18, "modifier", "👍🏽"), (34, "flag", "🇺🇸"), (48, "VS16", "✈️"), (62, "ZWJ", "👩‍💻"), (76, "family", "👨‍👩‍👧")]
    for col, label, sample in samples:
        at(20, col, "│\x1b[48;2;81;87;109m" + sample + "\x1b[0m│")
        at(21, col, "└──┘")
        at(22, col, label)
    at(25, 4, "combining marks must stay in one cell: │e\u0301│ │a\u0308│ │Z\u0351│")
    at(27, 4, "wide text: 日本語  漢字  한글  中文")
    flush()

def render_screen():
    global cursor_shape, cursor_blink_enabled
    frame("3 / screen + cursor")
    at(4, 4, "Alternate screen, origin mode, margins, scroll regions, erase, insert/delete, and resize")
    at(7, 4, "The live application cursor below is the test. Press b=block, u=underline, v=bar, t=blink/steady.")
    mode = "blinking" if cursor_blink_enabled else "steady"
    at(9, 4, f"current application cursor: {cursor_shape} · {mode}")
    at(11, 4, "watch this cell for at least one second: [ ]")
    at(12, 4, "insert/delete: ABCDE")
    at(12, 23, "\x1b[2@++\x1b[1P")
    out("\x1b[14;18r\x1b[?6h")
    at(1, 4, "origin row 1 maps to scroll margin 14")
    at(5, 4, "scroll region bottom")
    out("\nnext line scrolls only the bounded region")
    out("\x1b[?6l\x1b[r")
    at(20, 4, "erase semantics: stale text")
    at(20, 21, "\x1b[K")
    at(22, 4, "resize state is reported from the live PTY dimensions")
    shape_codes = {"block": (1, 2), "underline": (3, 4), "bar": (5, 6)}
    blinking_code, steady_code = shape_codes[cursor_shape]
    out(f"\x1b[{blinking_code if cursor_blink_enabled else steady_code} q")
    at(11, 46, "")
    out("\x1b[?25h")
    flush()

def render_protocols(send_queries=False):
    if send_queries:
        counters["query_rounds"] += 1
    frame("4 / keyboard + focus + queries")
    at(4, 4, "Kitty CSI-u: query, set, push/pop, progressive flags, repeat/release, alternate keys, text")
    at(6, 4, "xterm modifyOtherKeys: level 2 with truthful legacy fallback")
    at(8, 4, "Focus: DECSET 1004 reports semantic focus changes only")
    at(10, 4, "Queries: DA1 · DSR 5/6 · DECRQM · keyboard flags")
    at(13, 4, "Press modified keys, function keys, paste, switch tabs/windows, then return.")
    at(15, 4, "Sanitized input bytes received: ")
    out(str(counters["key_bytes"]))
    at(17, 4, f"Bounded query rounds sent: {counters['query_rounds']} (exactly one new round per visit)")
    if send_queries:
        out("\x1b[?1004h\x1b[?u\x1b[>31u\x1b[?u\x1b[<u\x1b[>4;2m\x1b[?4m\x1b[>4;0m")
        out("\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?25$p\x1b[?2026$p")
    flush()

def render_mouse():
    cols, rows = frame("5 / mouse GUI")
    at(4, 4, "Every target below has visible state. Complete each interaction and watch the counters.")
    buttons = [("dialog", 4, " Open dialog "), ("modal", 22, " Open modal "), ("clear", 42, " Clear input ")]
    for target, col, label in buttons:
        active = hover == target
        style = "\x1b[1;30;48;2;166;227;161m" if active else "\x1b[1;38;2;245;245;245;48;2;60;64;82m"
        at(6, col, style + "[" + label + "]\x1b[0m")

    focus_label = "FOCUSED" if caret_focused else "click to focus"
    field = text[:42] + " " * max(0, 42 - len(text))
    at(9, 4, "Editable field: [" + field + f"]  {focus_label}")
    if caret_focused:
        at(9, 21 + min(caret, 42), "\x1b[5 q")

    selection_text = "drag across this text to select"
    at(12, 4, "Selection lane: [" + selection_text + "]")
    if selection_start is not None and selection_end is not None:
        left, right = sorted((selection_start, selection_end))
        at(12, 21 + left, "\x1b[7m" + selection_text[left:right + 1] + "\x1b[27m")
        at(13, 4, f"selection cells: {left} → {right}                                      ")
    else:
        at(13, 4, "selection cells: none")

    at(15, 4, "Split boundary: drag the highlighted divider horizontally")
    for row in range(16, 20):
        at(row, 4, "left pane")
        at(row, boundary_col, "\x1b[1;38;2;249;226;175m┃\x1b[0m")
        at(row, boundary_col + 3, "right pane")
    at(20, 4, f"boundary column: {boundary_col}")

    track = ["─"] * 40
    track[scrollbar_pos] = "█"
    at(22, 4, "Scrollbar: [" + "".join(track) + f"] position={scrollbar_pos:02d}")
    capture = drag_kind or "none"
    at(24, 4, f"capture={capture:<10} press={counters['mouse_press']} release={counters['mouse_release']} outside={counters['outside_release']}")
    at(25, 4, f"completed drags: selection={counters['selection_drags']} boundary={counters['boundary_drags']} scrollbar={counters['scrollbar_drags']}")

    if dialog_open:
        left = max(64, cols - 50)
        at(6, left, "\x1b[1;38;2;30;30;46;48;2;249;226;175m╭─ Non-modal dialog ─────────────────────╮")
        at(7, left, "│ Other controls remain interactive.        │")
        at(8, left, "│ Click outside: this dialog stays open.     │")
        at(9, left, "│                         [ Close dialog ]   │")
        at(10, left, "╰────────────────────────────────────────────╯\x1b[0m")
    if modal:
        left = max(8, cols // 2 - 22)
        at(8, left, "\x1b[1;38;2;245;245;245;48;2;48;52;70m╭─ Modal owns all input ──────────────────╮")
        at(9, left, "│ Clicking controls behind this does nothing.│")
        at(10, left, "│ Blocked clicks increment visibly.          │")
        at(11, left, f"│ blocked={counters['modal_blocked_clicks']:<3}       [ Dismiss modal ] │")
        at(12, left, "╰────────────────────────────────────────────╯\x1b[0m")
    out("\x1b[?1003h\x1b[?1006h")
    flush()

def render_sync():
    frame("6 / synchronized output + OSC 8")
    out("\x1b[?2026h")
    at(5, 4, "Synchronized batch frame A")
    at(6, 4, "Intermediate frame must remain hidden while parsing continues.")
    flush()
    time.sleep(0.05)
    at(5, 4, "Synchronized batch frame B")
    at(6, 4, "Only this completed frame may publish after mode reset.        ")
    at(8, 4, "Safe OSC 8 target: ")
    out("\x1b]8;;https://example.com/ultra-terminal\x1b\\\x1b[1;4;38;2;137;180;250m[ Command-click: https://example.com/ultra-terminal ]\x1b[0m\x1b]8;;\x1b\\")
    at(10, 4, "Unsafe target: \x1b]8;;javascript:blocked\x1b\\\x1b[9;38;2;243;139;168m[ blocked javascript: URI ]\x1b[0m\x1b]8;;\x1b\\")
    at(12, 4, "Press f to start a deliberately unclosed synchronized batch.")
    at(13, 4, "Its forced-release frame must become visible after one second without a reset sequence.")
    flush()
    time.sleep(0.05)
    out("\x1b[?2026l")
    counters["synchronized_batches"] += 1
    flush()

def render_forced_sync():
    counters["forced_release_probes"] += 1
    out("\x1b[?2026h")
    at(16, 4, "FORCED RELEASE FRAME: visible only after the one-second safety timeout.")
    flush()

def render():
    out("\x1b[?2026l\x1b[?1006l\x1b[?1003l\x1b[?1004l\x1b[?25l\x1b[0m")
    if stage == 4:
        render_protocols(True)
    else:
        [render_colors, render_glyphs, render_screen, render_mouse, render_sync][stage - 1 if stage < 4 else stage - 2]()

def write_report(status="running"):
    cols, rows = shutil.get_terminal_size((120, 32))
    payload = {
        "schema_version": 1,
        "fixture": "terminal-tui-compatibility",
        "transport": "production-real-pty",
        "content_policy": "no credentials or transcript contents",
        "status": status,
        "stage": stage,
        "stage_inventory": [
            "color-and-attributes",
            "glyphs-and-unicode",
            "screen-and-cursor",
            "keyboard-focus-and-queries",
            "mouse-gui",
            "synchronized-output-and-hyperlinks",
        ],
        "cell_report": {
            "status": status,
            "rows": rows,
            "cols": cols,
            "fixed_font": "Menlo",
            "coverage": [
                "ansi-indexed-truecolor",
                "advanced-sgr-and-resets",
                "dec-special-graphics",
                "box-block-braille-powerline",
                "wide-combining-variation-emoji",
                "alternate-screen-cursor-origin-scroll-region-resize",
            ],
        },
        "protocol_state": {
            "keyboard": ["kitty-csi-u", "xterm-modifyOtherKeys", "legacy"],
            "focus": "DECSET-1004",
            "mouse": ["DECSET-1003", "DECSET-1006"],
            "synchronized_output": "DECSET-2026",
            "hyperlinks": "OSC-8-bounded-safe-policy",
            "queries": ["DA1", "DA2", "DSR-5", "DSR-6", "DECRQM", "XTQMODKEYS", "kitty-flags"],
        },
        "interaction_state": {
            "buttons": True,
            "hover": True,
            "dialogs_and_modals": True,
            "caret_placement": True,
            "drag_and_outside_release": True,
        },
        "acceptance_applications": [
            {"name": "Claude Code", "version": "2.1.224", "status": "pending-live-review"},
            {"name": "Codex CLI", "version": "0.146.0", "status": "pending-live-review"},
            {"name": "OpenCode", "version": "1.18.11", "status": "pending-live-review"},
            {"name": "Ultra Terminal IDE", "version": "0.8.0+746b0f9638ed", "status": "pending-live-review"},
        ],
        "protocol_counters": counters,
    }
    with open(REPORT_PATH, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, indent=2, sort_keys=True)

def stage5_hover_target(x, y):
    if y == 6 and 4 <= x <= 18:
        return "dialog"
    if y == 6 and 22 <= x <= 38:
        return "modal"
    if y == 6 and 42 <= x <= 58:
        return "clear"
    if y == 9 and 21 <= x <= 62:
        return "caret"
    if y == 12 and 21 <= x <= 51:
        return "selection"
    if 16 <= y <= 19 and abs(x - boundary_col) <= 1:
        return "boundary"
    if y == 22 and 16 <= x <= 55:
        return "scrollbar"
    return None

def handle_mouse(code, x, y, final):
    global hover, dialog_open, modal, caret, text, caret_focused
    global drag_kind, selection_start, selection_end, boundary_col, scrollbar_pos
    if code & 64:
        counters["mouse_wheel"] += 1
        return
    motion = bool(code & 32)
    if motion:
        counters["mouse_motion"] += 1
        next_hover = stage5_hover_target(x, y)
        if next_hover != hover:
            hover = next_hover
        if drag_kind == "selection":
            selection_end = min(30, max(0, x - 21))
        elif drag_kind == "boundary":
            boundary_col = min(76, max(28, x))
        elif drag_kind == "scrollbar":
            scrollbar_pos = min(39, max(0, x - 16))
        render_mouse()
        return
    if final == b"m":
        counters["mouse_release"] += 1
        if drag_kind and stage5_hover_target(x, y) != drag_kind:
            counters["outside_release"] += 1
        if drag_kind:
            counters[drag_kind + "_drags"] += 1
        drag_kind = None
        render_mouse()
        return
    counters["mouse_press"] += 1
    if modal:
        left = max(8, shutil.get_terminal_size((120, 32)).columns // 2 - 22)
        if y == 11 and left + 25 <= x <= left + 43:
            modal = False
        else:
            counters["modal_blocked_clicks"] += 1
        render_mouse()
        return
    if dialog_open:
        left = max(64, shutil.get_terminal_size((120, 32)).columns - 50)
        if y == 9 and left + 26 <= x <= left + 43:
            dialog_open = False
            render_mouse()
            return
    target = stage5_hover_target(x, y)
    caret_focused = False
    if target == "dialog":
        dialog_open = True
        counters["dialog_opened"] += 1
    elif target == "modal":
        modal = True
        counters["modal_opened"] += 1
    elif target == "clear":
        text = ""
        caret = 0
    elif target == "caret":
        caret_focused = True
        caret = min(len(text), max(0, x - 21))
        counters["caret_clicks"] += 1
    elif target == "selection":
        drag_kind = "selection"
        selection_start = min(30, max(0, x - 21))
        selection_end = selection_start
    elif target == "boundary":
        drag_kind = "boundary"
    elif target == "scrollbar":
        drag_kind = "scrollbar"
        scrollbar_pos = min(39, max(0, x - 16))
    render_mouse()

try:
    tty.setraw(fd)
    out("\x1b[?1049h\x1b[?25l")
    render()
    write_report()
    if stage == 6 and auto_force_release:
        time.sleep(0.25)
        render_forced_sync()
        write_report()
    pending = b""
    while True:
        readable, _, _ = select.select([fd], [], [], 0.25)
        if not readable:
            continue
        pending += os.read(fd, 1024)
        consumed = 0
        for match in mouse_pattern.finditer(pending):
            if match.start() > consumed:
                counters["key_bytes"] += match.start() - consumed
            code, x, y = (int(match.group(index)) for index in (1, 2, 3))
            handle_mouse(code, x, y, match.group(4))
            consumed = match.end()
        if consumed:
            pending = pending[consumed:]
            write_report()
            continue
        if pending in (b"q", b"\x03"):
            break
        if pending in (b"\x1b[C", b"n"):
            stage = 1 if stage == 6 else stage + 1
            pending = b""
            render()
        elif pending in (b"\x1b[D", b"p"):
            stage = 6 if stage == 1 else stage - 1
            pending = b""
            render()
        elif len(pending) == 1 and pending in b"123456":
            stage = int(pending)
            pending = b""
            render()
        elif stage == 3 and len(pending) == 1 and pending in b"buvt":
            if pending == b"b":
                cursor_shape = "block"
            elif pending == b"u":
                cursor_shape = "underline"
            elif pending == b"v":
                cursor_shape = "bar"
            else:
                cursor_blink_enabled = not cursor_blink_enabled
            pending = b""
            render_screen()
        elif stage == 6 and pending == b"f":
            pending = b""
            render_forced_sync()
        elif stage == 5 and caret_focused and pending and all(32 <= byte < 127 for byte in pending):
            insertion = pending.decode("ascii")
            text = text[:caret] + insertion + text[caret:]
            caret += len(insertion)
            counters["key_bytes"] += len(pending)
            counters["text_insertions"] += len(insertion)
            pending = b""
            render_mouse()
        elif stage == 5 and caret_focused and pending == b"\x7f":
            if caret > 0:
                text = text[:caret - 1] + text[caret:]
                caret -= 1
            pending = b""
            render_mouse()
        elif stage == 4 and pending:
            counters["key_bytes"] += len(pending)
            counters["focus_events"] += pending.count(b"\x1b[I") + pending.count(b"\x1b[O")
            counters["paste_markers"] += pending.count(b"\x1b[200~") + pending.count(b"\x1b[201~")
            counters["query_responses"] += len(csi_pattern.findall(pending))
            pending = b""
            render_protocols(False)
        elif len(pending) > 64 or (pending and not pending.startswith(b"\x1b")):
            counters["key_bytes"] += len(pending)
            counters["focus_events"] += pending.count(b"\x1b[I") + pending.count(b"\x1b[O")
            counters["paste_markers"] += pending.count(b"\x1b[200~") + pending.count(b"\x1b[201~")
            counters["query_responses"] += pending.count(b"\x1b[")
            pending = b""
        write_report()
finally:
    write_report("completed")
    out("\x1b[?2026l\x1b[?1006l\x1b[?1003l\x1b[?1004l\x1b[?25h\x1b[0m\x1b[?1049l")
    flush()
    termios.tcsetattr(fd, termios.TCSADRAIN, previous)
"##.replace("__REPORT_PATH__", &report_path.to_string_lossy().replace('"', "\\\""));
    fs::write(&path, script)
        .with_context(|| format!("failed to write compatibility probe {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

fn write_gate_c_terminal_probe(root: &Path) -> Result<()> {
    let path = root.join(".gate-c-terminal-probe");
    let script = r#"#!/bin/zsh
printf '\033[2J\033[H'
printf '\033[1;38;2;186;187;241mUltra Terminal · Gate C terminal selection\033[0m\n\n'
printf 'Select each label and verify that text remains legible:\n\n'
printf '  normal background   \033[38;2;198;208;245mplain selection sample\033[0m\n'
printf '  inverse cell        \033[7m inverse selection sample \033[27m\n'
printf '  ANSI blue           \033[44;97m ANSI selection sample \033[0m\n'
printf '  custom RGB          \033[48;2;117;79;117;38;2;255;255;255m custom selection sample \033[0m\n'
printf '  dark cell           \033[48;2;20;24;35;38;2;225;229;245m dark selection sample \033[0m\n'
printf '  light cell          \033[48;2;225;229;245;38;2;32;35;48m light selection sample \033[0m\n\n'
printf 'Unicode occupancy: café e\u0301 你好 👩🏽 🇺🇸\n'
exec /bin/zsh -df
"#;
    fs::write(&path, script)
        .with_context(|| format!("failed to write Gate C terminal probe {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

fn write_mock_agent_fixture(root: &Path, project_root: &Path) -> Result<()> {
    let executable = root.join(".mock-agent-cli");
    fs::write(&executable, include_str!("../scripts/mock_agent_cli.sh"))
        .with_context(|| format!("failed to write mock Agent CLI {}", executable.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(&executable)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&executable, permissions)?;
    }

    let metadata_root = root.join(".mock-agent-metadata");
    fs::create_dir_all(&metadata_root)?;
    let sessions = serde_json::json!([
        {
            "key": {
                "provider": "mock",
                "native_id": "fixture-live-session"
            },
            "title": "Review Agent tab runtime",
            "cwd": project_root,
            "model": "fixture-model",
            "created_at_ms": 1_754_195_200_000_u64,
            "updated_at_ms": 1_754_195_260_000_u64,
            "archived": false
        },
        {
            "key": {
                "provider": "mock",
                "native_id": "fixture-dormant-session"
            },
            "title": "Resume dormant Agent",
            "cwd": project_root.join("src"),
            "model": "fixture-model",
            "created_at_ms": 1_754_108_800_000_u64,
            "updated_at_ms": 1_754_109_100_000_u64,
            "archived": false
        },
        {
            "key": {
                "provider": "mock",
                "native_id": "fixture-available-session"
            },
            "title": "Audit context filtering",
            "cwd": project_root.join("docs"),
            "model": "fixture-model",
            "created_at_ms": 1_754_022_400_000_u64,
            "updated_at_ms": 1_754_022_700_000_u64,
            "archived": false
        },
        {
            "key": {
                "provider": "mock",
                "native_id": "fixture-outside-context"
            },
            "title": "Outside Inspector context",
            "cwd": root.join("outside-context"),
            "model": "fixture-model",
            "created_at_ms": 1_753_936_000_000_u64,
            "updated_at_ms": 1_753_936_300_000_u64,
            "archived": false
        }
    ]);
    fs::create_dir_all(root.join("outside-context"))?;
    fs::write(
        metadata_root.join("sessions.json"),
        serde_json::to_vec_pretty(&sessions)?,
    )?;
    let review_metadata_root = root.join(".mock-review-metadata");
    fs::create_dir_all(&review_metadata_root)?;
    let review_sessions = serde_json::json!([
        {
            "key": {
                "provider": "mock-review",
                "native_id": "fixture-review-session"
            },
            "title": "Review worktree dashboard",
            "cwd": project_root.join("src"),
            "model": "fixture-review-model",
            "created_at_ms": 1_754_281_600_000_u64,
            "updated_at_ms": 1_754_282_500_000_u64,
            "archived": false
        }
    ]);
    fs::write(
        review_metadata_root.join("sessions.json"),
        serde_json::to_vec_pretty(&review_sessions)?,
    )?;
    Ok(())
}

fn canonical_directory(path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("invalid project path {}", path.display()))?;
    if !path.is_dir() {
        bail!("project path is not a directory: {}", path.display());
    }
    Ok(path)
}

fn write_project(root: &Path, name: &str, contents: &str) -> Result<()> {
    fs::create_dir_all(root)?;
    fs::write(root.join(name), contents)?;
    Ok(())
}

fn run_git(root: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| format!("failed to run git {}", args.join(" ")))?;
    if output.status.success() {
        Ok(())
    } else {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_mode_has_no_implicit_fixture_projects() {
        assert!(LaunchMode::Normal.initial_projects().unwrap().is_empty());
    }

    #[test]
    fn explicit_fixture_is_created_under_requested_root() {
        let root = tempfile::tempdir().unwrap();
        let projects = LaunchMode::UiFixture {
            root: root.path().join("fixture"),
            workbench_scenario: None,
        }
        .initial_projects()
        .unwrap();
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().all(|path| path.starts_with(root.path())));
        assert!(root.path().join("fixture/.fixture-shell").is_file());
        assert!(root.path().join("fixture/.mouse-probe").is_file());
        assert!(
            root.path()
                .join("fixture/.terminal-tui-compatibility")
                .is_file()
        );
    }

    #[test]
    fn terminal_tui_compatibility_fixture_uses_a_real_pty_probe_and_report() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::TerminalTuiCompatibility),
        }
        .initial_projects()
        .unwrap();

        assert_eq!(
            projects,
            vec![fixture_root.join("terminal-tui-compatibility")]
        );
        let probe = fixture_root.join(".terminal-tui-compatibility");
        assert!(probe.is_file());
        let script = fs::read_to_string(&probe).unwrap();
        for sequence in [
            "?1049h", "?1003h", "?1006h", "?1004h", "?2026h", "]8;;", ">31u", "?4m", "14;18r",
            "2@", "1P",
        ] {
            assert!(script.contains(sequence), "probe must cover {sequence}");
        }
        for review_contract in [
            "blinking text: [",
            "Starship reference from context/starship.toml",
            "fill the └──┘ guide",
            "cursor_blink_enabled",
            "query_rounds",
            "render_protocols(False)",
            "Safe OSC 8 target:",
            "FORCED RELEASE FRAME:",
            "forced_release_probes",
            "ULTRA_TUI_COMPAT_AUTO_FORCE_RELEASE",
            "?1006l\\x1b[?1003l",
            "Every target below has visible state",
            "Non-modal dialog",
            "Modal owns all input",
            "completed drags: selection=",
            "boundary column:",
            "Scrollbar: [",
        ] {
            assert!(
                script.contains(review_contract),
                "probe must expose review contract {review_contract}"
            );
        }
        let syntax = Command::new("python3")
            .args([
                "-c",
                "import ast, pathlib, sys; ast.parse(pathlib.Path(sys.argv[1]).read_text())",
            ])
            .arg(&probe)
            .status()
            .unwrap();
        assert!(syntax.success(), "generated compatibility probe must parse");
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("terminal-tui-compatibility-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["transport"], "production-real-pty");
        assert_eq!(report["cell_report"]["status"], "not-run");
        assert_eq!(
            report["acceptance_applications"].as_array().unwrap().len(),
            4
        );
    }

    #[test]
    fn zsh_history_continuity_fixture_is_isolated_and_contains_no_commands() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::ZshCommandHistoryContinuity),
        }
        .initial_projects()
        .unwrap();

        assert_eq!(
            projects,
            vec![fixture_root.join("zsh-command-history-continuity")]
        );
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("zsh-command-history-continuity-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["transport"], "production-real-pty");
        assert_eq!(
            report["home_policy"],
            "isolated-and-reused-across-two-launches"
        );
        assert_eq!(report["checks"]["second_launch_up_arrow"], "not-run");
        assert!(report.get("commands").is_none());
        assert!(report.get("terminal_output").is_none());
    }

    #[test]
    fn git_review_feed_fixture_contains_the_complete_review_matrix() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::GitReviewFeed),
        }
        .initial_projects()
        .unwrap();

        assert_eq!(projects.len(), 3);
        let main = fixture_root.join("git-review-main");
        assert!(projects.contains(&main));
        let status = Command::new("git")
            .args(["status", "--porcelain=v2"])
            .current_dir(&main)
            .output()
            .unwrap();
        let status = String::from_utf8(status.stdout).unwrap();
        assert!(status.lines().any(|line| line.starts_with("u ")));
        assert!(status.contains("src/shared.rs"));
        assert!(status.contains("src/added.rs"));
        assert!(status.contains("src/renamed_for_review.rs"));
        assert!(status.contains("notes-untracked.md"));
        let snapshot = crate::git::load_snapshot(&main).unwrap();
        let paths = snapshot
            .reviews
            .iter()
            .map(|review| review.path.clone())
            .collect::<Vec<_>>();
        assert!(paths.contains(&PathBuf::from(".agents/hooks/on-save.sh")));
        assert!(paths.contains(&PathBuf::from(".claude/settings.json")));
        assert!(paths.contains(&PathBuf::from("notes with spaces/日本語/review.md")));
        assert!(!paths.iter().any(|path| path == Path::new(".agents")));
        assert!(!paths.iter().any(|path| path == Path::new(".claude")));
        assert!(
            snapshot
                .files
                .iter()
                .filter(|status| status.kind == crate::git::FileChangeKind::Untracked)
                .all(|status| main.join(&status.path).is_file())
        );
        assert!(fixture_root.join("git-review-linked/.git").is_file());
        assert!(fixture_root.join("git-review-detached/.git").is_file());
    }

    #[test]
    fn git_hunk_actions_fixture_has_real_mixed_sources_and_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::GitHunkActions),
        }
        .initial_projects()
        .unwrap();

        let main = fixture_root.join("git-hunk-actions");
        let conflict = fixture_root.join("git-hunk-conflict");
        assert_eq!(projects, vec![conflict.clone(), main.clone()]);
        let snapshot = crate::git::load_snapshot(&main).unwrap();
        let mixed = snapshot
            .reviews
            .iter()
            .find(|review| review.path == Path::new("mixed-sources.txt"))
            .unwrap();
        assert!(mixed.staged_kind.is_some());
        assert!(mixed.unstaged_kind.is_some());
        assert!(
            snapshot
                .reviews
                .iter()
                .any(|review| review.path == Path::new("untracked with spaces 日本語.txt"))
        );
        for path in ["00-wrapped-code.rs", "01-wrapped-markdown.md"] {
            assert!(
                snapshot
                    .reviews
                    .iter()
                    .any(|review| review.path == Path::new(path)),
                "wrapped review fixture must include {path}"
            );
            let diff = crate::git::load_file_diff(
                &main,
                Path::new(path),
                crate::git::DiffSource::Unstaged,
            )
            .unwrap();
            assert!(
                diff.hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .any(|line| line.text.chars().count() > 120),
                "{path} must contain a deterministic wrapped diff line"
            );
        }
        let markdown = fs::read_to_string(main.join("01-wrapped-markdown.md")).unwrap();
        assert!(markdown.starts_with("---\n"));
        assert!(markdown.contains("```rust"));
        assert!(
            crate::git::load_snapshot(&conflict)
                .unwrap()
                .has_conflicts()
        );
        run_git(&conflict, &["add", "conflict.txt"]).unwrap();
        let failed_commit = run_git(
            &conflict,
            &["commit", "-q", "-m", "Fixture commit must fail"],
        );
        assert!(
            failed_commit.is_err(),
            "the conflict fixture must retain a deterministic failed-commit path after resolution"
        );

        reset_git_hunk_actions_fixture(&main).unwrap();
        let reset = crate::git::load_snapshot(&main).unwrap();
        let mixed = reset
            .reviews
            .iter()
            .find(|review| review.path == Path::new("mixed-sources.txt"))
            .unwrap();
        assert!(mixed.staged_kind.is_some());
        assert!(mixed.unstaged_kind.is_some());
    }

    #[test]
    fn git_repository_operations_fixture_has_bounded_catalog_and_linked_worktrees() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::GitRepositoryOperations),
        }
        .initial_projects()
        .unwrap();

        let project = fixture_root.join("git-repository-operations");
        assert_eq!(projects, vec![project.clone()]);
        let snapshot = crate::git::load_snapshot(&project).unwrap();
        assert!(snapshot.branches.len() >= 243);
        assert!(snapshot.remote_branches.len() >= 241);
        assert_eq!(
            snapshot
                .worktrees
                .iter()
                .filter(|worktree| !worktree.current)
                .count(),
            3
        );
        assert!(
            snapshot
                .branches
                .iter()
                .any(|branch| branch == "clean-merge")
        );
        assert!(
            snapshot
                .branches
                .iter()
                .any(|branch| branch == "conflict-side")
        );
        assert!(
            snapshot
                .branches
                .iter()
                .any(|branch| branch == "merged-ready")
        );
        assert!(
            snapshot
                .worktrees
                .iter()
                .any(|worktree| !worktree.current && worktree.branch.is_none())
        );
        assert!(
            fixture_root
                .join("git-repository-linked-tests/dirty-worktree.txt")
                .exists()
        );
        assert!(snapshot.remotes.iter().any(|remote| remote == "origin"));
        assert!(
            snapshot
                .reviews
                .iter()
                .any(|review| review.path == Path::new("README.md"))
        );
        assert!(
            snapshot
                .reviews
                .iter()
                .any(|review| review.path == Path::new("untracked.txt"))
        );
    }

    #[test]
    fn git_remote_synchronization_fixture_covers_exact_tracking_states() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::GitRemoteSynchronization),
        }
        .initial_projects()
        .unwrap();

        let names = projects
            .iter()
            .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "git-remote-behind",
                "git-remote-ahead",
                "git-remote-diverged",
                "git-remote-no-upstream",
                "git-remote-up-to-date",
                "git-remote-missing-upstream",
                "git-remote-unavailable",
            ]
        );

        let snapshot = |name: &str| crate::git::load_snapshot(&fixture_root.join(name)).unwrap();
        assert_eq!(
            snapshot("git-remote-behind").tracking.relationship,
            crate::git::GitTrackingRelationship::Behind { commits: 1 }
        );
        assert_eq!(
            snapshot("git-remote-ahead").tracking.relationship,
            crate::git::GitTrackingRelationship::Ahead { commits: 1 }
        );
        assert_eq!(
            snapshot("git-remote-diverged").tracking.relationship,
            crate::git::GitTrackingRelationship::Diverged {
                ahead: 1,
                behind: 1,
            }
        );
        let no_upstream = snapshot("git-remote-no-upstream");
        assert_eq!(
            no_upstream.tracking.relationship,
            crate::git::GitTrackingRelationship::NoUpstream
        );
        assert_eq!(no_upstream.remote_catalog.len(), 2);
        assert!(
            no_upstream
                .remote_branch_catalog
                .iter()
                .any(|branch| branch.short_name() == "upstream/review/remote-only")
        );
        assert_eq!(
            snapshot("git-remote-up-to-date").tracking.relationship,
            crate::git::GitTrackingRelationship::InSync
        );
        assert_eq!(
            snapshot("git-remote-missing-upstream")
                .tracking
                .relationship,
            crate::git::GitTrackingRelationship::UpstreamMissing
        );
        assert_eq!(
            snapshot("git-remote-unavailable").tracking.relationship,
            crate::git::GitTrackingRelationship::NoUpstream
        );
        assert!(
            fixture_root
                .join("git-remote-ahead-remote.git/hooks/pre-receive")
                .is_file(),
            "the ahead fixture must keep a deterministic cancellation window"
        );
    }

    #[test]
    fn requested_surface_is_absent_without_an_explicit_argument() {
        assert_eq!(requested_surface(), None);
    }

    #[test]
    fn workbench_scenario_requires_isolated_fixture_state() {
        let result = LaunchMode::from_arguments([
            "--ui-workbench-scenario".to_owned(),
            "current-single-terminal".to_owned(),
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn workbench_scenario_is_parsed_into_fixture_mode() {
        let result = LaunchMode::from_arguments([
            "--ui-test-fixture".to_owned(),
            "/tmp/ultra-terminal-workbench-preview".to_owned(),
            "--ui-workbench-scenario".to_owned(),
            "native-window-system".to_owned(),
        ])
        .unwrap();
        assert_eq!(
            result.workbench_scenario(),
            Some(WorkbenchPreviewScenario::NativeWindowSystem)
        );
    }

    #[test]
    fn unknown_workbench_scenario_is_rejected() {
        let result = LaunchMode::from_arguments([
            "--ui-test-fixture".to_owned(),
            "/tmp/ultra-terminal-workbench-preview".to_owned(),
            "--ui-workbench-scenario".to_owned(),
            "invented-layout".to_owned(),
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn workbench_scenario_names_are_stable() {
        assert_eq!(
            WorkbenchPreviewScenario::CurrentSingleTerminal.name(),
            "current-single-terminal"
        );
        assert_eq!(
            WorkbenchPreviewScenario::TerminalWorkspaceOwnership.name(),
            "terminal-workspace-ownership"
        );
        assert_eq!(
            WorkbenchPreviewScenario::TerminalWorkspacesTwoLive.name(),
            "terminal-workspaces-two-live"
        );
        assert_eq!(
            WorkbenchPreviewScenario::TerminalMouseProtocol.name(),
            "terminal-mouse-protocol"
        );
        assert_eq!(
            WorkbenchPreviewScenario::TerminalPerformance.name(),
            "terminal-performance"
        );
        assert_eq!(
            WorkbenchPreviewScenario::InspectorWorkspaceOwnership.name(),
            "inspector-workspace-ownership"
        );
        assert_eq!(
            WorkbenchPreviewScenario::NativeWindowSystem.name(),
            "native-window-system"
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellTerminal.name(),
            "workbench-shell-terminal"
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellFilesOne.name(),
            "workbench-shell-files-one"
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellGit.name(),
            "workbench-shell-git"
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkspaceGridTwoTerminals.name(),
            "workspace-grid-two-terminals"
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkspaceGridTerminalFilesGit.name(),
            "workspace-grid-terminal-files-git"
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkspaceGridTwoFiles.name(),
            "workspace-grid-two-files"
        );
        assert_eq!(
            WorkbenchPreviewScenario::StableReleaseProductization.name(),
            "stable-release-productization"
        );
        assert_eq!(
            WorkbenchPreviewScenario::EmptyPaneLifecycle.name(),
            "empty-pane-lifecycle"
        );
        assert!(WorkbenchPreviewScenario::EmptyPaneLifecycle.is_empty_pane_lifecycle_candidate());
        assert!(
            WorkbenchPreviewScenario::EmptyPaneLifecycle.is_heterogeneous_pane_tabs_candidate()
        );
        assert!(
            WorkbenchPreviewScenario::TerminalWorkspaceOwnership.is_terminal_workspace_candidate()
        );
        assert!(
            WorkbenchPreviewScenario::TerminalWorkspacesTwoLive
                .is_multi_terminal_workspace_candidate()
        );
        assert!(
            WorkbenchPreviewScenario::InspectorWorkspaceOwnership
                .is_inspector_workspace_ownership_candidate()
        );
    }

    #[test]
    fn empty_pane_lifecycle_scenario_parses_with_an_isolated_project() {
        let root = tempfile::tempdir().unwrap();
        let mode = LaunchMode::from_arguments([
            "--ui-test-fixture".to_owned(),
            root.path().display().to_string(),
            "--ui-workbench-scenario".to_owned(),
            "empty-pane-lifecycle".to_owned(),
        ])
        .unwrap();
        assert_eq!(
            mode.workbench_scenario(),
            Some(WorkbenchPreviewScenario::EmptyPaneLifecycle)
        );
        assert_eq!(
            mode.workbench_scenario()
                .and_then(WorkbenchPreviewScenario::project_directory),
            Some("iced-alpha")
        );
    }

    #[test]
    fn stable_release_productization_fixture_contains_migration_matrix() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = prepare_stable_release_productization(&fixture_root).unwrap();
        assert_eq!(projects.len(), 2);
        let preview = fixture_root.join("migration/preview-only/preview");
        let config: CandidateConfig =
            serde_json::from_slice(&fs::read(preview.join("config.json")).unwrap()).unwrap();
        assert_eq!(config.theme, "Gate E Aurora");
        assert_eq!(config.shell, "/bin/sh");
        let workspace: PersistedWorkspace =
            serde_json::from_slice(&fs::read(preview.join("workspace.json")).unwrap()).unwrap();
        workspace.validate().unwrap();
        assert_eq!(workspace.projects.len(), 2);
        assert_eq!(
            workspace.projects[0]
                .workbench
                .as_ref()
                .unwrap()
                .panes
                .len(),
            2
        );
        assert!(preview.join("themes/Gate E Aurora.json").is_file());
        assert!(
            fixture_root
                .join("migration/corrupt/preview/config.json")
                .is_file()
        );
        assert!(
            fixture_root
                .join("migration/interrupted/stable/.product-state-migration.json")
                .is_file()
        );
        assert!(
            fixture_root
                .join("stable-release-productization-report.json")
                .is_file()
        );
    }

    #[test]
    fn stable_release_productization_uses_the_migrated_shell_setting() {
        let mode = LaunchMode::UiFixture {
            root: PathBuf::from("/tmp/ultra-terminal-stable-productization"),
            workbench_scenario: Some(WorkbenchPreviewScenario::StableReleaseProductization),
        };
        assert_eq!(mode.fixture_shell(), None);
    }

    #[test]
    fn migrated_productization_workspace_restores_with_live_fixture_terminals() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        prepare_stable_release_productization(&fixture_root).unwrap();
        let migration_root = fixture_root.join("migration/preview-only");
        let startup = crate::persistence::load_startup_from(
            crate::persistence::CandidatePaths::with_migration_sources(
                migration_root.join("stable"),
                Some(migration_root.join("preview")),
                None,
            ),
        );
        assert!(startup.migration_failure.is_none());
        let mut next_tab_id = 1;
        let mut warnings = startup.warnings;
        for persisted in startup.workspace.unwrap().projects {
            crate::workspace::Project::restore(
                &persisted,
                true,
                &mut next_tab_id,
                &startup.config,
                &mut warnings,
            )
            .unwrap();
        }
        assert_eq!(
            warnings,
            vec!["Imported settings and workspace from Ultra Terminal Iced Preview."]
        );
    }

    #[test]
    fn terminal_workspace_candidate_uses_the_configured_interactive_shell() {
        let mode = LaunchMode::UiFixture {
            root: PathBuf::from("/tmp/ultra-terminal-workspace-ownership"),
            workbench_scenario: Some(WorkbenchPreviewScenario::TerminalWorkspaceOwnership),
        };
        assert_eq!(mode.fixture_shell(), None);

        let multi = LaunchMode::UiFixture {
            root: PathBuf::from("/tmp/ultra-terminal-workspaces-two-live"),
            workbench_scenario: Some(WorkbenchPreviewScenario::TerminalWorkspacesTwoLive),
        };
        assert_eq!(multi.fixture_shell(), None);

        let probe_root = PathBuf::from("/tmp/ultra-terminal-mouse-protocol");
        let probe = LaunchMode::UiFixture {
            root: probe_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::TerminalMouseProtocol),
        };
        assert_eq!(probe.fixture_shell(), Some(probe_root.join(".mouse-probe")));

        let performance_root = PathBuf::from("/tmp/ultra-terminal-performance");
        let performance = LaunchMode::UiFixture {
            root: performance_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::TerminalPerformance),
        };
        assert_eq!(
            performance.fixture_shell(),
            Some(performance_root.join(".performance-probe"))
        );

        let compatibility_root = PathBuf::from("/tmp/terminal-tui-compatibility");
        let compatibility = LaunchMode::UiFixture {
            root: compatibility_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::TerminalTuiCompatibility),
        };
        assert_eq!(
            compatibility.fixture_shell(),
            Some(compatibility_root.join(".terminal-tui-compatibility"))
        );

        let history_root = PathBuf::from("/tmp/zsh-command-history-continuity");
        let history = LaunchMode::UiFixture {
            root: history_root,
            workbench_scenario: Some(WorkbenchPreviewScenario::ZshCommandHistoryContinuity),
        };
        assert_eq!(history.fixture_shell(), None);

        let editor = LaunchMode::UiFixture {
            root: PathBuf::from("/tmp/ultra-editor-document-views"),
            workbench_scenario: Some(WorkbenchPreviewScenario::EditorDocumentViews),
        };
        assert_eq!(editor.fixture_shell(), None);
    }

    #[test]
    fn layer_four_scenarios_use_stable_pane_identities_and_layouts() {
        let two_terminals = WorkbenchPreviewScenario::WorkspaceGridTwoTerminals;
        assert_eq!(
            two_terminals.workspace_grid_initial_pane(),
            Some(LAYER_4_TERMINAL_A)
        );
        assert_eq!(
            two_terminals.workspace_pane_kind(LAYER_4_TERMINAL_A),
            Some(FixtureWorkspacePaneKind::TerminalA)
        );
        assert_eq!(
            two_terminals.workspace_pane_kind(LAYER_4_TERMINAL_B),
            Some(FixtureWorkspacePaneKind::TerminalB)
        );

        let terminal_files_git = WorkbenchPreviewScenario::WorkspaceGridTerminalFilesGit;
        let Some(WorkspaceLayoutNode::Split {
            axis,
            ratio,
            first,
            second,
        }) = terminal_files_git.workspace_grid_layout()
        else {
            panic!("terminal/files/git fixture must be a split");
        };
        assert_eq!(axis, SplitAxis::Vertical);
        assert_eq!(ratio, 0.5);
        assert_eq!(*first, WorkspaceLayoutNode::Leaf(LAYER_4_TERMINAL_A));
        assert!(matches!(
            *second,
            WorkspaceLayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ..
            }
        ));
        assert_eq!(
            terminal_files_git.workspace_pane_kind(LAYER_4_FILES_A),
            Some(FixtureWorkspacePaneKind::FilesA)
        );
        assert_eq!(
            terminal_files_git.workspace_pane_kind(LAYER_4_GIT),
            Some(FixtureWorkspacePaneKind::Git)
        );

        let two_files = WorkbenchPreviewScenario::WorkspaceGridTwoFiles;
        assert_eq!(
            two_files.workspace_grid_initial_pane(),
            Some(LAYER_4_FILES_A)
        );
        assert_eq!(
            two_files.workspace_pane_kind(LAYER_4_FILES_B),
            Some(FixtureWorkspacePaneKind::FilesB)
        );
        assert_eq!(terminal_files_git.files_to_open(), ["README.md"]);
        assert_eq!(two_files.files_to_open(), ["README.md", "src/workspace.rs"]);
        assert!(two_terminals.is_workspace_grid());
        assert!(terminal_files_git.is_workspace_grid());
        assert!(two_files.is_workspace_grid());
        assert!(!WorkbenchPreviewScenario::WorkbenchShellFilesOne.is_workspace_grid());
    }

    #[test]
    fn shell_scenarios_define_their_inspector_state() {
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellTerminal.inspector(),
            None
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellFilesOne.inspector(),
            Some(FixtureInspector::Files)
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellGit.inspector(),
            Some(FixtureInspector::Git)
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellNoGit.project_directory(),
            Some("iced-beta")
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellFilesOverflow
                .files_to_open()
                .len(),
            8
        );
        assert!(
            WorkbenchPreviewScenario::WorkbenchShellFilesMany
                .files_to_open()
                .iter()
                .any(|path| path.len() > 48)
        );
        assert!(WorkbenchPreviewScenario::WorkbenchShellTerminal.uses_native_chrome());
        assert!(WorkbenchPreviewScenario::WorkbenchShellFilesOne.uses_native_chrome());
    }

    #[test]
    fn files_review_fixture_creates_one_project_per_tab_state() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::WorkbenchShellFilesReview),
        }
        .initial_projects()
        .unwrap();
        let names = projects
            .iter()
            .filter_map(|path| path.file_name()?.to_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            ["files-empty", "files-one", "files-many", "files-overflow"]
        );
        assert_eq!(
            WorkbenchPreviewScenario::WorkbenchShellFilesReview
                .files_for_project("files-overflow")
                .unwrap()
                .len(),
            12
        );
        assert!(projects.iter().all(|path| path.join("README.md").is_file()));
        assert!(projects.iter().all(|path| path.join(".git").is_dir()));
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&projects[0])
            .output()
            .unwrap();
        let status = String::from_utf8(status.stdout).unwrap();
        assert!(status.lines().any(|line| line.starts_with("M ")));
        assert!(status.lines().any(|line| line.starts_with(" M")));
        assert!(status.lines().any(|line| line.starts_with("??")));
    }

    #[test]
    fn comprehensive_command_fixture_covers_git_plain_conflict_and_agent_states() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::ComprehensiveCommandSurfaces),
        }
        .initial_projects()
        .unwrap();

        let names = projects
            .iter()
            .filter_map(|path| path.file_name()?.to_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "command-surfaces-plain",
                "command-surfaces-conflict",
                "command-surfaces-git",
            ]
        );
        assert!(!projects[0].join(".git").exists());
        assert!(projects[1].join(".git/MERGE_HEAD").is_file());

        let status = Command::new("git")
            .args(["status", "--porcelain", "--branch"])
            .current_dir(&projects[2])
            .output()
            .unwrap();
        let status = String::from_utf8(status.stdout).unwrap();
        assert!(status.lines().next().unwrap().contains("origin/main"));
        assert!(status.lines().any(|line| line.starts_with("M ")));
        assert!(status.lines().any(|line| line.starts_with(" M")));
        assert!(status.lines().any(|line| line.starts_with("??")));
        assert!(fixture_root.join(".mock-agent-cli").is_file());
        assert!(
            fixture_root
                .join(".mock-agent-metadata/sessions.json")
                .is_file()
        );

        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("comprehensive-command-surfaces-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["fixture"], "comprehensive-command-surfaces");
        assert!(
            report["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|state| state == "disabled-command-contexts")
        );
    }

    #[test]
    fn final_command_access_fixture_bounds_project_discovery() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::FinalCommandAccess),
        }
        .initial_projects()
        .unwrap();

        assert_eq!(
            projects,
            vec![fixture_root.join("default-projects/final-command-access-open")]
        );
        let configured: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("config-home/config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            configured["default_directory"],
            fixture_root
                .join("default-projects")
                .to_string_lossy()
                .as_ref()
        );
        assert_eq!(configured["project_rail_intent"], "Unpinned");
        assert_eq!(configured["new_project_inspector_open"], true);
        assert_eq!(configured["inspector_utility_auto_hide_width_px"], 1000.0);
        let discovery_root = fixture_root.join("default-projects");
        assert!(discovery_root.join("final-command-access-link").is_dir());
        assert!(discovery_root.join(".hidden-project").is_dir());
        assert!(projects[0].join("nested-project-must-not-appear").is_dir());
        assert_eq!(
            fs::read_dir(projects[0].join("release-stabilization-tree"))
                .unwrap()
                .count(),
            65
        );
        assert!(projects[0].join(".git").is_dir());
        let orphaned_ref = Command::new("git")
            .args([
                "for-each-ref",
                "--format=%(refname)",
                "refs/remotes/removed",
            ])
            .current_dir(&projects[0])
            .output()
            .unwrap();
        assert!(orphaned_ref.status.success());
        assert_eq!(
            String::from_utf8_lossy(&orphaned_ref.stdout).trim(),
            "refs/remotes/removed/standalone"
        );
        assert!(fixture_root.join(".mock-agent-cli").is_file());

        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("final-command-access-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["fixture"], "final-command-access");
        assert_eq!(report["open_project"], "final-command-access-open");
        assert_eq!(report["entries"]["hidden_excluded"], ".hidden-project");
        assert!(
            report["contexts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|context| context == "native-file-tree-context-menu")
        );
    }

    #[test]
    fn git_repository_onboarding_fixture_covers_standalone_parent_and_worktree_states() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::GitRepositoryOnboarding),
        }
        .initial_projects()
        .unwrap();

        let plain = fixture_root.join("git-onboarding-plain");
        let parent = fixture_root.join("git-onboarding-parent");
        let child = parent.join("nested-project");
        let worktree = fixture_root.join("git-onboarding-worktree");
        let custom = fixture_root.join("git-onboarding-custom");
        let read_only = fixture_root.join("git-onboarding-read-only");
        assert_eq!(
            projects,
            vec![
                plain.clone(),
                child.clone(),
                worktree.clone(),
                custom,
                read_only.clone(),
            ]
        );
        assert!(!plain.join(".git").exists());
        assert!(!child.join(".git").exists());
        assert!(parent.join(".git").is_dir());
        assert!(worktree.join(".git").is_file());
        assert!(fixture_root.join("git-onboarding-linked").is_dir());
        assert_eq!(
            LaunchMode::UiFixture {
                root: fixture_root.clone(),
                workbench_scenario: Some(WorkbenchPreviewScenario::GitRepositoryOnboarding),
            }
            .initial_projects()
            .unwrap(),
            projects
        );

        let child_root = Command::new("git")
            .current_dir(&child)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .unwrap();
        assert!(child_root.status.success());
        assert_eq!(
            String::from_utf8_lossy(&child_root.stdout).trim(),
            parent.canonicalize().unwrap().to_string_lossy()
        );

        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("git-repository-onboarding-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["fixture"], "git-repository-onboarding");
        assert_eq!(report["production_path"], true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mut permissions = fs::metadata(&read_only).unwrap().permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(read_only, permissions).unwrap();
        }
    }

    #[test]
    fn gate_c_fixture_covers_editor_terminal_git_and_layout_states() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::FinalUxStabilizationGateC),
        }
        .initial_projects()
        .unwrap();

        let project = fixture_root.join("final-ux-stabilization-gate-c");
        assert_eq!(projects, vec![project.clone()]);
        assert!(project.join("selection-contract.md").is_file());
        assert!(fixture_root.join(".gate-c-terminal-probe").is_file());
        let remotes = Command::new("git")
            .current_dir(&project)
            .args(["remote"])
            .output()
            .unwrap();
        assert!(remotes.status.success());
        assert_eq!(
            String::from_utf8(remotes.stdout).unwrap(),
            "team\nteam/origin\n"
        );
        let refs = Command::new("git")
            .current_dir(&project)
            .args(["for-each-ref", "--format=%(refname:short)", "refs/remotes"])
            .output()
            .unwrap();
        let refs = String::from_utf8(refs.stdout).unwrap();
        assert!(refs.lines().any(|line| line == "team/feature/selection"));
        assert!(
            refs.lines()
                .any(|line| line == "team/origin/release/gate-c")
        );
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("final-ux-stabilization-gate-c-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["fixture"], "final-ux-stabilization-gate-c");
        assert_eq!(report["terminal"]["transport"], "real-pty");
        assert!(
            WorkbenchPreviewScenario::FinalUxStabilizationGateC
                .is_pane_interaction_lifecycle_candidate()
        );
    }

    #[test]
    fn preferences_command_configuration_fixture_is_isolated_and_complete() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::PreferencesCommandConfiguration),
        }
        .initial_projects()
        .unwrap();

        assert_eq!(
            projects,
            vec![fixture_root.join("preferences-command-configuration")]
        );
        let config: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("config-home/config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(config["schema_version"], 3);
        assert_eq!(config["theme"], "Fixture Twilight");
        assert_eq!(config["new_project_inspector_open"], false);
        assert_eq!(config["inspector_utility_auto_hide_delay_ms"], 700);
        assert_eq!(config["inspector_utility_auto_hide_width_px"], 640.0);
        assert_eq!(config["command_palette_visible_rows"], 7);
        assert!(
            config["shortcut_overrides"]
                .get("application.preferences.open")
                .is_none()
        );
        assert_eq!(
            config["shortcut_overrides"]["files.quick-open"]["binding"],
            serde_json::Value::Null
        );
        assert_eq!(
            config["shortcut_overrides"]["pane.split.right"]["binding"],
            config["shortcut_overrides"]["pane.split.down"]["binding"]
        );

        let theme = ultra_terminal_theme::ThemeLibrary::read_file(
            &fixture_root.join("config-home/themes/Fixture Twilight.json"),
        )
        .unwrap();
        assert_eq!(theme.name, "Fixture Twilight");

        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("preferences-command-configuration-report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["fixture"], "preferences-command-configuration");
        assert_eq!(report["launches"].as_array().unwrap().len(), 2);
        assert!(
            report["shortcut_states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|state| state == "interception-warning")
        );

        let config_path = fixture_root.join("config-home/config.json");
        let mut persisted = config;
        persisted["font_size"] = serde_json::json!(17.0);
        fs::write(&config_path, serde_json::to_vec_pretty(&persisted).unwrap()).unwrap();
        prepare_preferences_command_configuration(&fixture_root, None).unwrap();
        let second_launch: serde_json::Value =
            serde_json::from_slice(&fs::read(config_path).unwrap()).unwrap();
        assert_eq!(second_launch["font_size"], 17.0);
    }

    #[test]
    fn preview_tabs_fixture_contains_bounded_web_matrix_and_server() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::PreviewTabsAndWebSurfaces),
        }
        .initial_projects()
        .unwrap();

        let second_launch_projects = LaunchMode::UiFixture {
            root: fixture_root.clone(),
            workbench_scenario: Some(WorkbenchPreviewScenario::PreviewTabsAndWebSurfaces),
        }
        .initial_projects()
        .unwrap();

        let project = fixture_root.join("preview-tabs-and-web-surfaces");
        assert_eq!(projects, vec![project.clone()]);
        assert_eq!(second_launch_projects, vec![project.clone()]);
        for path in [
            "preview-site/index.html",
            "preview-site/assets/fixture.css",
            "preview-site/assets/fixture.svg",
            "preview-site/fixture.pdf",
            "preview-site/download.txt",
            "preview-site/scrollbar-contrast.html",
            "preview-site/escape.html",
            "src/main.rs",
        ] {
            assert!(project.join(path).exists(), "missing {path}");
        }
        assert!(fixture_root.join(".preview-server").is_file());
        let check = std::process::Command::new("python3")
            .current_dir(&fixture_root)
            .args([
                "-I",
                "-c",
                r#"
import runpy
asset = runpy.run_path(".preview-server")["asset_for"]
assert asset("/").name == "index.html"
assert asset("/assets/fixture.css?v=1").is_file()
assert asset("/escape.html") is None
assert asset("/README.md") is None
"#,
            ])
            .status()
            .unwrap();
        assert!(check.success());
        let page = fs::read_to_string(project.join("preview-site/index.html")).unwrap();
        let styles = fs::read_to_string(project.join("preview-site/assets/fixture.css")).unwrap();
        assert!(page.contains("geometry-square"));
        assert!(page.contains("geometry-circle"));
        assert!(page.contains("edge-nw"));
        assert!(page.contains("scrollbar-contrast.html"));
        assert!(styles.contains("aspect-ratio:1"));
        assert!(styles.contains("position:fixed"));
        let pdf = fs::read(project.join("preview-site/fixture.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("release-0-4a-preview-tabs-and-web-surfaces-report.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            report["fixture"],
            "release-0-4a-preview-tabs-and-web-surfaces"
        );
        assert_eq!(report["server"], "http://127.0.0.1:46142");
    }

    #[test]
    fn markdown_language_modes_fixture_is_isolated_and_covers_the_review_matrix() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let mode = LaunchMode::from_arguments([
            "--ui-test-fixture".to_owned(),
            fixture_root.display().to_string(),
            "--ui-workbench-scenario".to_owned(),
            "release-0-4-markdown-language-modes".to_owned(),
        ])
        .unwrap();
        assert_eq!(
            mode.workbench_scenario(),
            Some(WorkbenchPreviewScenario::MarkdownLanguageModes)
        );
        assert!(
            WorkbenchPreviewScenario::MarkdownLanguageModes.is_heterogeneous_pane_tabs_candidate()
        );
        let projects = mode.initial_projects().unwrap();

        let project = fixture_root.join("markdown-language-modes");
        assert_eq!(projects, vec![project.clone()]);
        for path in [
            "README.md",
            "rules.mdc",
            "toml-front-matter.md",
            "non-leading.md",
            "unclosed.md",
            "unknown.notes",
            "boundary.mdx",
            "src/main.rs",
            "plain.txt",
        ] {
            assert!(project.join(path).is_file(), "missing {path}");
        }
        assert!(
            fs::read_to_string(project.join("README.md"))
                .unwrap()
                .starts_with("---\n")
        );
        assert!(
            fs::read_to_string(project.join("toml-front-matter.md"))
                .unwrap()
                .starts_with("+++\n")
        );
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture_root.join("release-0-4-markdown-language-modes-report.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(report["fixture"], "release-0-4-markdown-language-modes");
        assert_eq!(report["home_policy"], "isolated-never-user-home");
        assert_eq!(report["shared_document"], "README.md");
    }

    #[test]
    fn markdown_language_override_fixture_is_single_document_and_persistence_enabled() {
        let root = tempfile::tempdir().unwrap();
        let fixture_root = root.path().join("fixture");
        let mode = LaunchMode::from_arguments([
            "--ui-test-fixture".to_owned(),
            fixture_root.display().to_string(),
            "--ui-workbench-scenario".to_owned(),
            "release-0-4-markdown-language-override-persistence".to_owned(),
        ])
        .unwrap();
        assert!(mode.allows_fixture_workspace_persistence());
        assert_eq!(
            mode.workbench_scenario(),
            Some(WorkbenchPreviewScenario::MarkdownLanguageOverridePersistence)
        );
        let projects = mode.initial_projects().unwrap();
        let project = fixture_root.join("markdown-language-override-persistence");
        assert_eq!(projects, vec![project.clone()]);
        assert_eq!(
            WorkbenchPreviewScenario::MarkdownLanguageOverridePersistence.files_to_open(),
            ["unknown.notes"]
        );
        assert!(project.join("unknown.notes").is_file());
        assert_eq!(
            fs::read_dir(&project).unwrap().count(),
            1,
            "the project must contain only the unknown-extension review document"
        );
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(
                fixture_root.join("release-0-4-markdown-language-override-persistence-report.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            report["fixture"],
            "release-0-4-markdown-language-override-persistence"
        );
        assert_eq!(report["only_document"], "unknown.notes");

        let ordinary = LaunchMode::from_arguments([
            "--ui-test-fixture".to_owned(),
            root.path().join("ordinary").display().to_string(),
            "--ui-workbench-scenario".to_owned(),
            "release-0-4-markdown-language-modes".to_owned(),
        ])
        .unwrap();
        assert!(!ordinary.allows_fixture_workspace_persistence());
    }
}
