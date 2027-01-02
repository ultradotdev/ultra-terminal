use super::*;
#[derive(Clone)]
pub(crate) enum InspectorWorkspaceMessage {
    SelectMode(InspectorMode),
    ToggleScopeMenu,
    DismissScopeMenu,
    SelectScope(InspectorScopeSource),
    ChooseScopeFolder,
    ToggleTabNavigator,
    DismissTabNavigator,
    SelectPreview(PreviewViewId),
    ClosePreview(PreviewViewId),
    AgentSessions(AgentSessionsMessage),
    TogglePane,
    Utility(InspectorUtilityMessage),
    Compatibility(Box<Message>),
}

#[derive(Clone)]
pub(crate) enum AgentSessionsMessage {
    Refresh,
    RepositoryLoaded(
        u64,
        PathBuf,
        Result<Option<AgentRepositoryContext>, AgentProviderError>,
    ),
    QueryChanged(String),
    Select(AgentSessionTarget),
    FocusOpen(AgentTabScope),
    Activate(AgentSessionKey),
    LaunchOpen(AgentTabScope),
    CloseOpen(AgentTabScope),
    ToggleProvider(AgentProviderId),
    ToggleActionMenu(AgentSessionTarget),
    DismissActionMenu,
    ToggleNewMenu,
    DismissNewMenu,
    New(AgentProviderId),
}

#[derive(Clone)]
pub(crate) enum EditorViewMessage {
    Editor(iced_code_editor::Message),
    Select,
    Close,
    SelectMarkdownPresentation(MarkdownPresentation),
    PreviewScrolled(f32),
    ToggleFrontMatter,
    ToggleLanguageSelector,
    DismissLanguageSelector,
    LanguageQueryChanged(String),
    MoveLanguageSelection(i32),
    LanguageSelectionBoundary(bool),
    SubmitLanguageSelection,
    SelectLanguage(crate::language::LanguageSelection),
}

#[derive(Clone)]
pub(crate) enum NativeContextMenuTarget {
    Editor(EditorViewScope),
    PreviewLocation(PreviewViewId),
    FileTree {
        scope: InspectorWorkspaceScope,
        path: PathBuf,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum InspectorUtilityMessage {
    Toggle,
    TriggerEntered,
    TriggerExited,
    SurfaceEntered,
    SurfaceExited,
    ContextEntered,
    ContextExited,
    RevealTick,
}

#[derive(Clone)]
pub(crate) enum Message {
    Window(WindowMessage),
    Shell(ShellMessage),
    Workbench(WorkbenchMessage),
    Preferences(PreferencesMessage),
    Capture(CaptureMessage),
    DesignLab(DesignLabMessage),
}

macro_rules! define_controller_message {
    (
        $message:ident => $namespace:ident {
            $(
                $(#[$meta:meta])*
                $variant:ident
                $(($($argument:ident : $field:ty),+ $(,)?))?
            ),* $(,)?
        }
    ) => {
        #[derive(Clone)]
        pub(crate) enum $message {
            $(
                $(#[$meta])*
                $variant $(($($field),+))?,
            )*
        }

        #[allow(non_snake_case, non_upper_case_globals)]
        impl Message {
            $(
                define_controller_message!(
                    @constructor
                    $(#[$meta])*
                    $message => $namespace => $variant
                    $(($($argument : $field),+))?
                );
            )*
        }
    };
    (
        @constructor
        $(#[$meta:meta])*
        $message:ident => $namespace:ident => $variant:ident
    ) => {
        $(#[$meta])*
        pub(crate) const $variant: Self =
            Message::$namespace($message::$variant);
    };
    (
        @constructor
        $(#[$meta:meta])*
        $message:ident => $namespace:ident => $variant:ident
        ($($argument:ident : $field:ty),+)
    ) => {
        $(#[$meta])*
        pub(crate) fn $variant($($argument: $field),+) -> Self {
            Message::$namespace($message::$variant($($argument),+))
        }
    };
}

define_controller_message! {
    WindowMessage => Window {
        WindowDragRequested,
        WindowDragFound(arg0: Option<window::Id>),
        WindowOpened(arg0: window::Id),
        WindowMoved(arg0: window::Id, arg1: Point),
        WindowScaleChanged(arg0: window::Id, arg1: f32),
        WindowFocused,
        WindowGeometryTick,
        WindowGeometrySizeSampled(arg0: u64, arg1: Size),
        WindowGeometryPositionSampled(arg0: u64, arg1: Option<Point>),
        WindowGeometryMaximizedSampled(arg0: u64, arg1: bool),
        WindowGeometryModeSampled(arg0: u64, arg1: window::Mode),
        NormalWindowWidthChanged(arg0: f32),
        NormalWindowHeightChanged(arg0: f32),
        #[cfg(target_os = "macos")]
        NativeWindowChromeApplied(arg0: Result<MacWindowChromeReport, String>),
        #[cfg(target_os = "macos")]
        NativeWindowChromeRefreshTick,
        WindowResized(arg0: window::Id, arg1: Size),
        WindowUnfocused,
        WindowCloseRequested(arg0: window::Id),
        WindowCloseSave,
        WindowCloseDiscard,
        WindowCloseCancelled,
    }
}

define_controller_message! {
    ShellMessage => Shell {
        Tour(action: super::tour::Action),
        UpdateModeSelected(mode: crate::updates::Mode),
        ProjectMenuToggled(arg0: ProjectId),
        OpenOverlayDismissed,
        ProjectRailToggled,
        ProjectRailTriggerEntered,
        ProjectRailTriggerExited,
        ProjectRailEntered,
        ProjectRailExited,
        ProjectRailRevealTick,
        InspectorToggled,
        InspectorUtilityToggled,
        InspectorUtilityTriggerEntered,
        InspectorUtilityTriggerExited,
        InspectorUtilityEntered,
        InspectorUtilityExited,
        InspectorUtilityContextEntered,
        InspectorUtilityContextExited,
        InspectorUtilityRevealTick,
        InspectorSplitStarted,
        InspectorSplitEntered,
        InspectorSplitExited,
        InspectorSplitDragged(arg0: Point),
        InspectorSplitEnded,
        NotificationDismissed(arg0: u64),
        NotificationTick,
        MotionFrame(arg0: Instant),
        QuickOpenToggled,
        QuickOpenChanged(arg0: String),
        QuickOpenSubmitted,
        QuickOpenSelected(arg0: PathBuf),
        QuickOpenClosed,
        CommandPaletteToggled,
        CommandPaletteChanged(arg0: String),
        CommandPaletteSubmitted,
        CommandPaletteActionSelected(arg0: CommandRequest),
        CommandPaletteSelectionBoundary(arg0: bool),
        ProjectPickerChanged(arg0: String),
        ProjectPickerSubmitted,
        ProjectPickerSelected(arg0: PathBuf),
        ProjectPickerClosed,
        ProjectPickerSelectionBoundary(arg0: bool),
        ProjectPickerScanned(
            arg0: ProjectPickerGeneration,
            arg1: PathBuf,
            arg2: Result<Vec<ProjectPickerEntry>, String>
        ),
    }
}

define_controller_message! {
    WorkbenchMessage => Workbench {
        TerminalFind(arg0: terminal_tools::Action),
        PaneWorkspaceScoped(arg0: PaneWorkspaceScope, arg1: Box<PaneWorkspaceMessage>),
        CommandRequested(arg0: CommandRequest),
        NativeMenuCommandRequested(arg0: String),
        NativeContextMenuRequested(arg0: NativeContextMenuTarget),
        PreviewAddressChanged(arg0: PreviewViewId, arg1: String),
        PreviewAddressSubmitted(arg0: PreviewViewId),
        PreviewAddressFocused(arg0: PreviewViewId),
        PreviewAddressBlurred(arg0: PreviewViewId),
        PreviewAddressCursorChanged(
            arg0: PreviewViewId,
            arg1: crate::preview::PreviewAddressCursor
        ),
        PreviewAddressPasteLoaded(arg0: PreviewViewId, arg1: Option<String>),
        PreviewNativeEvent(arg0: PreviewNativeEvent),
        PreviewLoadTimedOut(arg0: PreviewViewId, arg1: PreviewGeneration),
        PreviewNativeCommandApplied(arg0: Result<(), String>),
        PreviewWebsiteDataClearConfirmed,
        PreviewWebsiteDataClearCancelled,
        InspectorWorkspaceScoped(arg0: InspectorWorkspaceScope, arg1: Box<InspectorWorkspaceMessage>),
        EditorViewScoped(arg0: EditorViewScope, arg1: Box<EditorViewMessage>),
        TerminalRuntimeEvent(arg0: TerminalRuntimeScope, arg1: TerminalEvent),
        AgentRuntimeEvent(arg0: AgentRuntimeScope, arg1: TerminalEvent),
        WorkspacePaneActivated(arg0: PaneScope),
        WorkspacePreviewPaneActivated(arg0: WorkspacePaneId),
        PaneCommandRequested(arg0: PaneWorkspaceScope, arg1: PaneCommandRoute),
        PaneCloseMoveTabs,
        PaneCloseContents,
        PaneCloseSaveContents,
        PaneCloseDiscardContents,
        PaneCloseCancelled,
        PaneTabPressed(arg0: PaneWorkspaceScope, arg1: WorkspaceTabId),
        PaneTabPointerMoved(arg0: PaneWorkspaceScope, arg1: WorkspaceTabId, arg2: Point),
        PaneTabViewportChanged(arg0: PaneWorkspaceScope, arg1: f32),
        InspectorEditorTabPressed(arg0: InspectorWorkspaceScope, arg1: EditorViewId),
        InspectorEditorTabPointerMoved(
            arg0: InspectorWorkspaceScope,
            arg1: EditorViewId,
            arg2: Point
        ),
        InspectorEditorTabViewportChanged(arg0: InspectorWorkspaceScope, arg1: f32),
        InspectorPreviewTabPressed(arg0: InspectorWorkspaceScope, arg1: PreviewViewId),
        InspectorPreviewTabPointerMoved(
            arg0: InspectorWorkspaceScope,
            arg1: PreviewViewId,
            arg2: Point
        ),
        PaneTabDragMoved(arg0: Point),
        PaneTabDragReleased,
        PaneTabDragCancelled,
        PaneSplitResizeEntered(arg0: ProjectId, arg1: WorkspaceSplitAddress),
        PaneSplitResizeExited(arg0: ProjectId, arg1: WorkspaceSplitAddress),
        PaneSplitResizeStarted(
            arg0: ProjectId,
            arg1: WorkspaceSplitAddress,
            arg2: SplitAxis,
            arg3: Rectangle
        ),
        PaneSplitResizeDragged(arg0: Point),
        PaneSplitResizeEnded,
        PaneSplitResizeCancelled,
        ReviewSplitRight,
        ReviewSplitDown,
        ReviewMoveActivePrevious,
        ReviewMoveActiveNext,
        ReviewOpenFixtureDocument,
        ReviewRefreshGitFixture,
        ReviewMutateGitFixture,
        ReviewResetScenario,
        ProjectSelected(arg0: ProjectId),
        ProjectCloseConfirmed,
        ProjectCloseCancelled,
        AgentNewRequested(arg0: PaneWorkspaceScope, arg1: AgentProviderId),
        AgentNewPrepared(
            arg0: PaneWorkspaceScope,
            arg1: AgentProviderId,
            arg2: String,
            arg3: Result<AgentLaunchSpec, String>
        ),
        AgentResumePrepared(
            arg0: AgentTabScope,
            arg1: Option<AgentSessionKey>,
            arg2: Result<AgentLaunchSpec, AgentProviderError>
        ),
        AgentSessionOpenPrepared(
            arg0: InspectorWorkspaceScope,
            arg1: PaneWorkspaceScope,
            arg2: AgentSessionRecord,
            arg3: Result<AgentLaunchSpec, AgentProviderError>
        ),
        AgentProviderRefreshTick(arg0: ProjectId, arg1: AgentProviderId),
        AgentProviderRefreshDue(arg0: ProjectId, arg1: AgentProviderId, arg2: u64),
        AgentProviderLoaded(
            arg0: ProjectId,
            arg1: AgentProviderId,
            arg2: u64,
            arg3: Result<crate::agents::AgentDiscoveryPage, AgentProviderError>
        ),
        AgentSessionMetadataChanged(arg0: ProjectId, arg1: AgentProviderId),
        AgentEnvironmentResolved(arg0: Result<AgentRuntimeEnvironmentSnapshot, AgentProviderError>),
        AgentCloseConfirmed,
        AgentCloseCancelled,
        OpenProjectRequested,
        ChooseProjectFolderRequested,
        ProjectFolderSelected(arg0: Option<PathBuf>),
        ProjectActionSave,
        ProjectActionDiscard,
        ProjectActionCancelled,
        LegacyImportAccepted,
        LegacyImportDeclined,
        ProductMigrationRetry,
        ProductMigrationRevealDataFolder,
        ProductMigrationStartFreshRequested,
        ProductMigrationStartFreshConfirmed,
        ProductMigrationStartFreshCancelled,
        ProductMigrationQuit,
        ProjectMenuRetarget(arg0: ProjectId),
        ProjectMenuNewFromCwd(arg0: ProjectId),
        ProjectMenuClose(arg0: ProjectId),
        ProjectRailWidthChanged(arg0: f32),
        ProjectRailAutoHideDelayChanged(arg0: u64),
        InspectorSelected(arg0: InspectorMode),
        Keyboard(arg0: keyboard::Event),
        PasteDecision(arg0: bool),
        RecoveryDecision(arg0: bool),
        RecoveryTick,
        LatencyTick,
        LatencyFrame,
        PasteLoaded(arg0: TerminalTabScope, arg1: Option<String>),
        AgentPasteLoaded(arg0: AgentTabScope, arg1: Option<String>),
        CursorBlink,
        EditorCaretBlink(arg0: EditorViewScope),
        NativeCaretChanged,
        SynchronizedOutputTimeout(arg0: PtyTabScope),
        FilterChanged(arg0: String),
        FileOpened(arg0: PathBuf),
        DirectoryToggled(arg0: PathBuf),
        FileOperationRequested(arg0: PendingFileOperation),
        FileMoreToggled,
        FileOperationInputChanged(arg0: String),
        FileOperationConfirmed,
        FileOperationCancelled,
        FileOperationCompleted(arg0: InspectorWorkspaceScope, arg1: RootGeneration, arg2: Result<FileOperationResult, String>),
        DirtyDeleteSave,
        DirtyDeleteDiscard,
        DirtyDeleteCancelled,
        MarkdownLinkClicked(arg0: iced::widget::markdown::Uri),
        EditorCloseResolved(arg0: CloseDecision),
        FileSaved,
        FileOverwriteConfirmed,
        FileOverwriteCancelled,
        CompareDisk(arg0: EditorViewScope),
        ComparedDisk(arg0: ProjectId, arg1: crate::documents::ComparisonResult),
        ExternalChangeResolved(arg0: EditorViewScope, arg1: ExternalDecision),
        FileTreeViewportChanged(arg0: f32, arg1: f32),
        DirectoryLoaded(arg0: ProjectId, arg1: RootGeneration, arg2: PathBuf, arg3: Result<Vec<crate::files::FileEntry>, String>),
        EditorDiskChecked(arg0: ProjectId, arg1: RootGeneration, arg2: Vec<(crate::documents::DiskCheck, Option<crate::documents::DiskState>)>),
        FileSystemChanged(arg0: ProjectId, arg1: RootGeneration, arg2: crate::files::FileChangeBatch),
        SearchCatalogLoaded(arg0: ProjectId, arg1: RootGeneration, arg2: u64, arg3: Result<crate::files::SearchCatalog, String>),
        QuickOpenResultsLoaded(arg0: ProjectId, arg1: RootGeneration, arg2: u64, arg3: Vec<crate::files::FileEntry>),
        FileFilterResultsLoaded(arg0: ProjectId, arg1: RootGeneration, arg2: u64, arg3: String, arg4: Vec<crate::files::FileEntry>),
        ProjectRootPrepared(arg0: ProjectId, arg1: RootGeneration, arg2: Arc<Mutex<Option<Result<PreparedProjectRoot, String>>>>),
        InspectorContextPrepared(arg0: InspectorWorkspaceScope, arg1: RootGeneration, arg2: Arc<Mutex<Option<Result<InspectorContextRuntime, String>>>>),
        InspectorContextFolderSelected(arg0: InspectorWorkspaceScope, arg1: Option<PathBuf>),
        GitRepositoryInitializationRequested(arg0: InspectorWorkspaceScope),
        GitRepositoryInitializationCompleted(arg0: crate::git::GitRepositoryInitializationResult),
        GitRepositoryDiscoveryCompleted(arg0: crate::git::GitRepositoryDiscoveryResult),
        GitRefreshRequested,
        GitSafetyProbeTick,
        GitMetadataChanged(arg0: ProjectId, arg1: RootGeneration),
        GitRepositoryFingerprintRecorded(
            arg0: ProjectId,
            arg1: RootGeneration,
            arg2: Result<crate::git::GitRepositoryFingerprint, String>
        ),
        GitSafetyFingerprintLoaded(
            arg0: ProjectId,
            arg1: RootGeneration,
            arg2: Result<crate::git::GitRepositoryFingerprint, String>
        ),
        GitLoaded(
            arg0: ProjectId,
            arg1: RootGeneration,
            arg2: u64,
            arg3: Result<GitSnapshot, String>,
        ),
        GitCatalogEvent(
            arg0: ProjectId,
            arg1: RootGeneration,
            arg2: crate::git::GitCatalogEvent,
        ),
        GitFileSelected(arg0: PathBuf, arg1: DiffSource),
        GitReviewFileFocused(arg0: PathBuf, arg1: DiffSource),
        GitFileExpansionToggled(arg0: PathBuf),
        GitFileOpenRequested(arg0: PathBuf),
        GitFeedViewportChanged(arg0: f32, arg1: f32),
        GitUtilityViewportChanged(arg0: f32, arg1: f32),
        GitDiffViewportChanged(
            arg0: PathBuf,
            arg1: DiffSource,
            arg2: f32,
            arg3: f32,
        ),
        GitFileDiffLoaded(
            arg0: ProjectId,
            arg1: RootGeneration,
            arg2: crate::git::GitPatchJob,
            arg3: Result<GitDiff, String>,
        ),
        GitFileStatsLoaded(
            arg0: ProjectId,
            arg1: RootGeneration,
            arg2: PathBuf,
            arg3: Result<crate::git::GitReviewStats, String>,
        ),
        GitCatalogFilterChanged(arg0: String),
        GitCommitMessageChanged(arg0: String),
        GitCommitBodyEdited(arg0: iced::widget::text_editor::Action),
        GitCommitModalOpened,
        GitCommitModalCancelled,
        GitBranchInputChanged(arg0: String),
        GitBranchStartPointChanged(arg0: String),
        GitBranchFilterChanged(arg0: String),
        GitBranchFilterCompleted(
            arg0: u64,
            arg1: String,
            arg2: Vec<crate::git::GitBranchMatch>
        ),
        GitBranchViewportChanged(arg0: f32, arg1: f32),
        GitLocalBranchesToggled,
        GitRemoteBranchesToggled,
        GitBranchSwitcherToggled,
        GitBranchMenuDismissed,
        GitRemoteSelectorToggled(arg0: crate::git::GitRemoteSelectorPurpose),
        GitRemoteSelectorDismissed,
        GitRemoteFilterChanged(arg0: String),
        GitRemoteViewportChanged(arg0: f32, arg1: f32),
        GitRemoteChosen(arg0: String),
        GitRemoteBranchTrackingRequested(arg0: String),
        GitNetworkCancelRequested,
        GitRepositoryMoreToggled,
        GitRepositoryMoreDismissed,
        GitBranchCreateDialogOpened,
        GitBranchCreateDialogCancelled,
        GitWorktreeCreateDialogOpened,
        GitRepositoryDialogOpened(arg0: crate::git::GitRepositoryDialogKind),
        GitRepositoryDialogCancelled,
        GitRepositoryPrimaryInputChanged(arg0: String),
        GitRepositorySecondaryInputChanged(arg0: String),
        GitRepositoryBranchSelectorActivated(arg0: crate::git::GitBranchSelectorRole),
        GitRepositoryBranchQueryChanged(arg0: String),
        GitMergeBranchesSwapped,
        GitMergeCleanupSourceToggled(arg0: bool),
        GitTrackingSwitchToggled(arg0: bool),
        GitRepositoryBranchChosen(arg0: String),
        GitRepositoryDetachedWorktreeChosen(arg0: std::path::PathBuf, arg1: String),
        GitRepositoryWorktreeChosen(arg0: std::path::PathBuf),
        GitMergePreviewCompleted(
            arg0: u64,
            arg1: String,
            arg2: String,
            arg3: Result<crate::git::GitMergePreview, crate::git::GitBackendError>
        ),
        GitWorktreeOpenRequested(arg0: std::path::PathBuf),
        GitCatalogGroupToggled(arg0: crate::git::GitCatalogGroup),
        GitCatalogPathGroupToggled(arg0: crate::git::GitPathGroupKey),
        GitMutationRequested(arg0: GitMutation),
        GitMutationCompleted(arg0: GitMutationResult),
        GitActionRequested(arg0: GitAction),
        GitActionCompleted(arg0: InspectorWorkspaceScope, arg1: RootGeneration, arg2: GitActionResult),
        GitConfirmationRequested(arg0: GitConfirmation),
        GitConfirmationConfirmed,
        GitConfirmationCancelled,
        PersistTick,
    }
}

define_controller_message! {
    PreferencesMessage => Preferences {
        PreferencesOpened,
        PreferencesClosed,
        PreferencesCategorySelected(arg0: PreferencesCategory),
        ShellConfig(arg0: shell_config::Action),
        ConfirmPasteSelected(arg0: bool),
        ActivityNotificationsSelected(arg0: bool),
        PromptEditingSelected(arg0: bool),
        ZshSuggestionsSelected(arg0: bool),
        CrashRecoverySelected(arg0: bool),
        RestoreWorkspaceSelected(arg0: bool),
        WrapLongLinesSelected(arg0: bool),
        WrapLongLinesToggled,
        ThemeSelected(arg0: String),
        ThemeImportRequested,
        ThemeImportPathSelected(arg0: Option<PathBuf>),
        ThemeImportLoaded(arg0: Result<ultra_terminal_theme::ThemeSpec, String>),
        ThemeImportReplaceConfirmed,
        ThemeImportReplaceCancelled,
        ThemeExportRequested,
        ThemeExportPathSelected(arg0: Option<PathBuf>),
        FontSizeChanged(arg0: f32),
        FontSizeDraftChanged(arg0: String),
        FontSizeCommitted,
        FontFamilySelected(arg0: String),
        FontFamilyPrepared(arg0: u64, arg1: String, arg2: Result<crate::font::LoadedFont, String>),
        FontFamilyRegistered(arg0: u64, arg1: String, arg2: crate::font::LoadedFont, arg3: Result<(), String>),
        ShellChanged(arg0: String),
        DefaultDirectoryRequested,
        DefaultDirectorySelected(arg0: Option<PathBuf>),
        ScrollbackChanged(arg0: usize),
        ScrollbackDraftChanged(arg0: String),
        ScrollbackCommitted,
        TerminalMouseBypassSelected(arg0: TerminalMouseBypassModifier),
        TerminalScrollDirectionSelected(arg0: TerminalScrollDirection),
        DensitySelected(arg0: UiDensity),
        ProjectRailWidthDraftChanged(arg0: String),
        ProjectRailWidthCommitted,
        ProjectRailAutoHideDraftChanged(arg0: String),
        ProjectRailAutoHideCommitted,
        InspectorUtilityAutoHideDelayChanged(arg0: u64),
        InspectorUtilityAutoHideDraftChanged(arg0: String),
        InspectorUtilityAutoHideCommitted,
        InspectorUtilityAutoHideWidthChanged(arg0: f32),
        InspectorUtilityAutoHideWidthDraftChanged(arg0: String),
        InspectorUtilityAutoHideWidthCommitted,
        CommandPaletteVisibleRowsChanged(arg0: usize),
        CommandPaletteVisibleRowsDraftChanged(arg0: String),
        CommandPaletteVisibleRowsCommitted,
        NumericDraftCommitDue(arg0: u64),
        CurrentProjectInspectorSelected(arg0: bool),
        NewProjectInspectorDefaultSelected(arg0: bool),
        CollapseEmptyPaneAfterTabMoveSelected(arg0: bool),
        ProjectRailIntentSelected(arg0: ProjectRailIntent),
        KeybindingQueryChanged(arg0: String),
        KeybindingRecordingStarted(arg0: CommandId),
        KeybindingRecordingCancelled,
        KeybindingCleared(arg0: CommandId),
        KeybindingReset(arg0: CommandId),
        KeybindingWarningConfirmed,
        KeybindingWarningCancelled,
        KeybindingResetAllRequested,
        KeybindingResetAllConfirmed,
        KeybindingResetAllCancelled,
    }
}

define_controller_message! {
    CaptureMessage => Capture {
        CaptureTick,
        CaptureWindowFound(arg0: Option<window::Id>),
        CaptureReady(arg0: window::Screenshot),
        CaptureWritten(arg0: Result<PathBuf, String>),
    }
}

define_controller_message! {
    DesignLabMessage => DesignLab {
        DesignLabTextChanged(arg0: String),
        DesignLabEditorEvent(arg0: iced_code_editor::Message),
        DesignLabInspectorModeSelected(arg0: bool),
        DesignLabToggled,
    }
}
