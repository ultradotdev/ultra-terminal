use super::*;

#[derive(Clone)]
pub(super) struct EventSource {
    pub(in crate::app) runtime: TerminalRuntimeScope,
    pub(in crate::app) receiver: Receiver<TerminalEvent>,
}

#[derive(Clone)]
pub(super) struct AgentEventSource {
    pub(in crate::app) runtime: AgentRuntimeScope,
    pub(in crate::app) receiver: Receiver<TerminalEvent>,
}

#[derive(Clone)]
pub(super) struct FileEventSource {
    pub(in crate::app) id: ProjectId,
    pub(in crate::app) generation: RootGeneration,
    pub(in crate::app) receiver: Receiver<crate::files::FileChangeBatch>,
}

#[derive(Clone)]
pub(super) struct GitMetadataEventSource {
    pub(in crate::app) id: ProjectId,
    pub(in crate::app) generation: RootGeneration,
    pub(in crate::app) receiver: Receiver<()>,
}

impl Hash for GitMetadataEventSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.generation.hash(state);
    }
}

impl Hash for FileEventSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.generation.hash(state);
    }
}

#[derive(Clone)]
pub(super) struct AgentMetadataEventSource {
    pub(in crate::app) project_id: ProjectId,
    pub(in crate::app) provider: AgentProviderId,
    pub(in crate::app) root: PathBuf,
    pub(in crate::app) receiver: Receiver<()>,
}

impl Hash for AgentMetadataEventSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.project_id.hash(state);
        self.provider.hash(state);
        self.root.hash(state);
    }
}

/// Runs blocking work (process spawns, filesystem walks) on tokio's blocking
/// pool, so it never stalls the few async workers that drive timers and
/// subscription streams.
pub(super) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()))
}

/// Forwards a blocking channel into a subscription stream on a dedicated
/// thread. The thread exits when the channel disconnects *or* within a second
/// of the subscription being dropped, so replaced subscriptions never leave a
/// parked thread behind holding (and competing for) a cloned receiver.
fn forward_until_closed<T: Send + 'static, U: Send + 'static>(
    receiver: Receiver<T>,
    mut output: futures::channel::mpsc::Sender<U>,
    map: impl Fn(T) -> U + Send + 'static,
) {
    std::thread::spawn(move || {
        loop {
            match receiver.recv_timeout(Duration::from_secs(1)) {
                Ok(value) => {
                    if futures::executor::block_on(output.send(map(value))).is_err() {
                        break;
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    if output.is_closed() {
                        break;
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
}

pub(super) fn agent_metadata_event_stream(
    source: &AgentMetadataEventSource,
) -> impl futures::Stream<Item = (ProjectId, AgentProviderId)> + use<> {
    let project_id = source.project_id;
    let provider = source.provider.clone();
    let receiver = source.receiver.clone();
    iced::stream::channel(4, async move |output| {
        forward_until_closed(receiver, output, move |_| (project_id, provider.clone()));
        futures::future::pending::<()>().await;
    })
}

/// One cancellable stream per active Terminal workspace. Sampling metadata
/// off the UI thread avoids recursive home watches and idle file-content reads.
pub(super) fn terminal_file_event_stream(
    source: &(ProjectId, RootGeneration, Vec<PathBuf>),
) -> impl futures::Stream<Item = Message> + use<> {
    let (id, generation, paths) = source.clone();
    iced::stream::channel(1, async move |mut output| {
        let mut probes = paths
            .into_iter()
            .map(|path| (path, None))
            .collect::<Vec<_>>();
        loop {
            let (next, changes) = blocking(move || {
                let batch = crate::files::sample_terminal_paths(&mut probes);
                (probes, batch)
            })
            .await;
            probes = next;
            if !changes.paths.is_empty()
                && output
                    .send(Message::FileSystemChanged(id, generation, changes))
                    .await
                    .is_err()
            {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
}

pub(super) fn file_event_stream(
    source: &FileEventSource,
) -> impl futures::Stream<Item = (ProjectId, RootGeneration, crate::files::FileChangeBatch)> + use<>
{
    let id = source.id;
    let generation = source.generation;
    let receiver = source.receiver.clone();
    iced::stream::channel(4, async move |output| {
        forward_until_closed(receiver, output, move |batch| (id, generation, batch));
        futures::future::pending::<()>().await;
    })
}

pub(super) fn git_metadata_event_stream(
    source: &GitMetadataEventSource,
) -> impl futures::Stream<Item = (ProjectId, RootGeneration)> + use<> {
    let id = source.id;
    let generation = source.generation;
    let receiver = source.receiver.clone();
    iced::stream::channel(4, async move |output| {
        forward_until_closed(receiver, output, move |_| (id, generation));
        futures::future::pending::<()>().await;
    })
}

impl Hash for EventSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime.hash(state);
    }
}

impl Hash for AgentEventSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime.hash(state);
    }
}

pub(super) fn terminal_event_stream(
    source: &EventSource,
) -> impl futures::Stream<Item = (TerminalRuntimeScope, TerminalEvent)> + use<> {
    let runtime = source.runtime;
    let receiver = source.receiver.clone();
    iced::stream::channel(100, async move |output| {
        forward_until_closed(receiver, output, move |event| (runtime, event));
        futures::future::pending::<()>().await;
    })
}

pub(super) fn agent_event_stream(
    source: &AgentEventSource,
) -> impl futures::Stream<Item = (AgentRuntimeScope, TerminalEvent)> + use<> {
    let runtime = source.runtime.clone();
    let receiver = source.receiver.clone();
    iced::stream::channel(100, async move |output| {
        forward_until_closed(receiver, output, move |event| (runtime.clone(), event));
        futures::future::pending::<()>().await;
    })
}

pub(super) fn map_terminal_subscription_event(
    (runtime, event): (TerminalRuntimeScope, TerminalEvent),
) -> Message {
    Message::TerminalRuntimeEvent(runtime, event)
}

pub(super) fn map_agent_subscription_event(
    (runtime, event): (AgentRuntimeScope, TerminalEvent),
) -> Message {
    Message::AgentRuntimeEvent(runtime, event)
}

pub(super) fn map_scoped_pane_tab_action(
    scope: PaneWorkspaceScope,
    action: PaneTabStripAction,
) -> Message {
    let message = match action {
        PaneTabStripAction::Select(tab_id) => PaneWorkspaceMessage::SelectWorkspaceTab(tab_id),
        PaneTabStripAction::Press(tab_id) => {
            return Message::Workbench(WorkbenchMessage::PaneTabPressed(scope, tab_id));
        }
        PaneTabStripAction::PointerMoved(tab_id, position) => {
            return Message::Workbench(WorkbenchMessage::PaneTabPointerMoved(
                scope, tab_id, position,
            ));
        }
        PaneTabStripAction::Close(tab_id) | PaneTabStripAction::MoveToNewProject(tab_id) => {
            return Message::CommandRequested(CommandRequest {
                id: if matches!(action, PaneTabStripAction::MoveToNewProject(_)) {
                    CommandId("project.move-terminal")
                } else {
                    CommandId("pane.tab.close")
                },
                target: CommandTarget {
                    project_id: Some(scope.project_id),
                    pane: Some(scope),
                    tab_id: Some(tab_id),
                    focus_kind: CommandFocusKind::PaneTab,
                    ..CommandTarget::default()
                },
            });
        }
        PaneTabStripAction::Add => {
            return Message::CommandRequested(CommandRequest {
                id: CommandId("pane.terminal.new"),
                target: CommandTarget {
                    project_id: Some(scope.project_id),
                    pane: Some(scope),
                    ..CommandTarget::default()
                },
            });
        }
        PaneTabStripAction::NewPreview => {
            return Message::CommandRequested(CommandRequest {
                id: CommandId("preview.new"),
                target: CommandTarget {
                    project_id: Some(scope.project_id),
                    pane: Some(scope),
                    ..CommandTarget::default()
                },
            });
        }
        PaneTabStripAction::NewAgent(provider) => {
            let id = new_agent_command_id(&provider);
            if let Some(id) = id {
                return Message::CommandRequested(CommandRequest {
                    id,
                    target: CommandTarget {
                        project_id: Some(scope.project_id),
                        pane: Some(scope),
                        ..CommandTarget::default()
                    },
                });
            }
            return Message::Workbench(WorkbenchMessage::AgentNewRequested(scope, provider));
        }
        PaneTabStripAction::ToggleNavigator => PaneWorkspaceMessage::ToggleNavigator,
        PaneTabStripAction::DismissNavigator => PaneWorkspaceMessage::DismissNavigator,
        PaneTabStripAction::SplitRight => {
            return Message::CommandRequested(CommandRequest {
                id: CommandId("pane.split.right"),
                target: CommandTarget {
                    project_id: Some(scope.project_id),
                    pane: Some(scope),
                    ..CommandTarget::default()
                },
            });
        }
        PaneTabStripAction::SplitDown => {
            return Message::CommandRequested(CommandRequest {
                id: CommandId("pane.split.down"),
                target: CommandTarget {
                    project_id: Some(scope.project_id),
                    pane: Some(scope),
                    ..CommandTarget::default()
                },
            });
        }
        PaneTabStripAction::ClosePane => {
            return Message::CommandRequested(CommandRequest {
                id: CommandId("pane.close"),
                target: CommandTarget {
                    project_id: Some(scope.project_id),
                    pane: Some(scope),
                    ..CommandTarget::default()
                },
            });
        }
        PaneTabStripAction::ViewportChanged(offset) => {
            return Message::Workbench(WorkbenchMessage::PaneTabViewportChanged(scope, offset));
        }
        PaneTabStripAction::WindowDragRequested => return Message::WindowDragRequested,
        PaneTabStripAction::DesignLabToggled => return Message::DesignLabToggled,
    };
    Message::PaneWorkspaceScoped(scope, Box::new(message))
}

pub(super) fn map_scoped_inspector_compatibility(
    scope: InspectorWorkspaceScope,
    message: Message,
) -> Message {
    Message::InspectorWorkspaceScoped(
        scope,
        Box::new(InspectorWorkspaceMessage::Compatibility(Box::new(message))),
    )
}

pub(super) fn sync_git_annotations(project: &mut Project) {
    let Some(git_root) = project.git_root().map(Path::to_path_buf) else {
        project.set_editor_annotations(&HashMap::new());
        return;
    };
    let mut by_path: HashMap<PathBuf, Vec<CodeAnnotation>> = HashMap::new();
    {
        for diff in project
            .git_repository()
            .patches
            .values()
            .filter_map(crate::git::GitPatchState::visible_diff)
            .filter(|diff| diff.source == DiffSource::Unstaged)
        {
            let annotations = by_path.entry(git_root.join(&diff.path)).or_default();
            annotations.extend(annotations_for_diff(diff));
        }
    }
    let conflict_paths = project
        .git_repository()
        .merge_state
        .as_ref()
        .map(|merge| {
            merge
                .entries
                .iter()
                .map(|entry| git_root.join(&entry.path))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for path in conflict_paths {
        if let Some(content) = project.open_document_content(&path) {
            by_path
                .entry(path)
                .or_default()
                .extend(annotations_for_conflict_content(content));
        }
    }
    project.set_editor_annotations(&by_path);
}

pub(super) fn annotations_for_conflict_content(content: &str) -> Vec<CodeAnnotation> {
    use crate::ui::code_surface::ConflictLineKind;

    #[derive(Clone, Copy)]
    enum Region {
        None,
        Target,
        Base,
        Incoming,
    }

    let mut region = Region::None;
    let mut annotations = Vec::new();
    for (line, content) in content.lines().enumerate() {
        let marker = if content.starts_with("<<<<<<<") {
            region = Region::Target;
            Some(ConflictLineKind::Marker)
        } else if content.starts_with("|||||||") {
            region = Region::Base;
            Some(ConflictLineKind::Marker)
        } else if content.starts_with("=======") {
            region = Region::Incoming;
            Some(ConflictLineKind::Marker)
        } else if content.starts_with(">>>>>>>") {
            region = Region::None;
            Some(ConflictLineKind::Marker)
        } else {
            match region {
                Region::None => None,
                Region::Target => Some(ConflictLineKind::Target),
                Region::Base => Some(ConflictLineKind::Base),
                Region::Incoming => Some(ConflictLineKind::Incoming),
            }
        };
        if let Some(kind) = marker {
            annotations.push(CodeAnnotation::ConflictLine { line, kind });
            annotations.push(CodeAnnotation::GutterChange {
                line,
                kind: crate::ui::code_surface::GitChangeKind::Modified,
            });
        }
    }
    annotations
}

pub(super) fn annotations_for_diff(diff: &crate::git::GitDiff) -> Vec<CodeAnnotation> {
    let mut annotations = Vec::new();
    for hunk in &diff.hunks {
        let has_added = hunk
            .lines
            .iter()
            .any(|line| line.kind == crate::git::DiffLineKind::Added);
        let has_removed = hunk
            .lines
            .iter()
            .any(|line| line.kind == crate::git::DiffLineKind::Removed);
        for line in &hunk.lines {
            if line.kind == crate::git::DiffLineKind::Added {
                annotations.push(CodeAnnotation::GutterChange {
                    line: line.new_line.unwrap_or(1).saturating_sub(1) as usize,
                    kind: if has_removed {
                        GitChangeKind::Modified
                    } else {
                        GitChangeKind::Added
                    },
                });
            }
        }
        if has_removed && !has_added {
            annotations.push(CodeAnnotation::GutterChange {
                line: hunk.new_range.start.saturating_sub(1) as usize,
                kind: GitChangeKind::Deleted,
            });
        }
    }
    annotations
}

pub(super) fn design_lab_editor() -> CodeSurface {
    CodeSurface::new(
        "use iced::Element;\n\nfn semantic_surface<Message>() -> Element<'static, Message> {\n    // Layout and appearance come from reviewed semantic roles.\n    todo!(\"compose a bounded workbench surface\")\n}\n",
        CodeSurfaceConfig {
            mode: CodeSurfaceMode::Editable,
            wrap_mode: WrapMode::WordOrGlyph,
            line_numbers: LineNumberMode::Logical,
            syntax: SyntaxId::from_extension("rs"),
            annotations: vec![
                CodeAnnotation::GutterChange {
                    line: 0,
                    kind: GitChangeKind::Added,
                },
                CodeAnnotation::GutterChange {
                    line: 2,
                    kind: GitChangeKind::Modified,
                },
                CodeAnnotation::GutterChange {
                    line: 4,
                    kind: GitChangeKind::Deleted,
                },
                CodeAnnotation::InlineAfter {
                    line: 2,
                    text: "Inline annotation API".to_owned(),
                    tone: AnnotationTone::Info,
                },
                CodeAnnotation::InlineAfter {
                    line: 3,
                    text: "Added tone".to_owned(),
                    tone: AnnotationTone::Added,
                },
                CodeAnnotation::BlockBefore {
                    line: 0,
                    content: AnnotationBlock {
                        title: Some("Review note".to_owned()),
                        body: "Block annotations are reserved for future review workflows."
                            .to_owned(),
                        tone: AnnotationTone::Warning,
                    },
                },
                CodeAnnotation::BlockAfter {
                    line: 5,
                    content: AnnotationBlock {
                        title: None,
                        body: "Neutral and removed tones remain available to extensions."
                            .to_owned(),
                        tone: AnnotationTone::Neutral,
                    },
                },
                CodeAnnotation::InlineAfter {
                    line: 5,
                    text: "Removed tone".to_owned(),
                    tone: AnnotationTone::Removed,
                },
            ],
        },
    )
}

pub(super) fn design_lab_diff() -> GitDiff {
    GitDiff {
        path: PathBuf::from("src/ui/primitives.rs"),
        source: DiffSource::Unstaged,
        file_header: Vec::new(),
        hunks: vec![DiffHunk {
            old_range: LineRange {
                start: 12,
                count: 3,
            },
            new_range: LineRange {
                start: 12,
                count: 4,
            },
            raw: Vec::new(),
            fingerprint: crate::git::GitHunkFingerprint([0; 32]),
            lines: vec![
                DiffLine {
                    old_line: Some(12),
                    new_line: Some(12),
                    kind: DiffLineKind::Context,
                    text: "pub struct SurfaceStyle {".to_owned(),
                },
                DiffLine {
                    old_line: Some(13),
                    new_line: None,
                    kind: DiffLineKind::Removed,
                    text: "    pub padding: f32,".to_owned(),
                },
                DiffLine {
                    old_line: None,
                    new_line: Some(13),
                    kind: DiffLineKind::Added,
                    text: "    pub padding: PaddingRole,".to_owned(),
                },
                DiffLine {
                    old_line: None,
                    new_line: Some(14),
                    kind: DiffLineKind::Added,
                    text: "    pub alignment: ContentAlignment,".to_owned(),
                },
                DiffLine {
                    old_line: Some(14),
                    new_line: Some(15),
                    kind: DiffLineKind::Context,
                    text: "}".to_owned(),
                },
            ],
        }],
    }
}

pub(super) fn fixture_inspector_mode(
    inspector: FixtureInspector,
    _git_ready: bool,
) -> InspectorMode {
    match inspector {
        FixtureInspector::Files => InspectorMode::Files,
        FixtureInspector::Git => InspectorMode::Git,
    }
}

pub(super) fn shared_markdown_preview_id(view_id: EditorViewId) -> iced::widget::Id {
    iced::widget::Id::from(format!("shared-markdown-preview-{}", view_id.0))
}

#[cfg(target_os = "macos")]
pub(super) fn traffic_light_safe_width() -> f32 {
    Metrics::TITLEBAR_TRAFFIC_LIGHTS_SAFE
}

#[cfg(not(target_os = "macos"))]
pub(super) fn traffic_light_safe_width() -> f32 {
    Metrics::SPACE_2
}

pub(crate) fn compact_path(path: &Path) -> String {
    let display = home_relative_path(path);
    if display.chars().count() <= Metrics::PATH_DISPLAY_MAX_CHARS {
        return display;
    }
    let tail = path
        .components()
        .rev()
        .take(Metrics::PATH_TAIL_COMPONENTS)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    format!("…/{tail}")
}

pub(crate) fn compact_worktree_path(path: &Path) -> String {
    path.file_name().map_or_else(
        || compact_path(path),
        |name| format!("…/{}", name.to_string_lossy()),
    )
}

pub(super) fn project_rail_path(path: &Path, rail_width: f32) -> String {
    middle_truncate(
        &home_relative_path(path),
        Metrics::project_path_max_chars(rail_width),
    )
}

pub(super) fn home_relative_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home
        && let Ok(relative) = path.strip_prefix(home)
    {
        return format!("~/{}", relative.display());
    }
    path.display().to_string()
}

pub(super) fn middle_truncate(value: &str, max_chars: usize) -> String {
    let character_count = value.chars().count();
    if character_count <= max_chars {
        return value.to_owned();
    }
    if max_chars <= 1 {
        return "…".to_owned();
    }

    let available = max_chars - 1;
    let head_count = available / 3;
    let tail_count = available - head_count;
    let head = value.chars().take(head_count).collect::<String>();
    let tail = value
        .chars()
        .rev()
        .take(tail_count)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    format!("{head}…{tail}")
}

pub(super) fn project_row_summary(project: &Project) -> controls::ProjectRowMetadata {
    let catalog = &project.git_repository().catalog;
    let (added, removed) = project
        .git_repository()
        .stats
        .values()
        .filter_map(|state| match state {
            crate::git::GitStatsState::Loaded(stats) => Some((
                stats.staged.added.saturating_add(stats.unstaged.added),
                stats.staged.removed.saturating_add(stats.unstaged.removed),
            )),
            crate::git::GitStatsState::Loading | crate::git::GitStatsState::Failed(_) => None,
        })
        .fold(
            (0usize, 0usize),
            |(added, removed), (next_added, next_removed)| {
                (
                    added.saturating_add(next_added),
                    removed.saturating_add(next_removed),
                )
            },
        );
    format_project_row_summary(
        project
            .file_index()
            .dominant_language()
            .map(|language| language.label()),
        project
            .git_repository()
            .snapshot
            .as_ref()
            .map(|_| (added, removed, catalog.records.len())),
        &project.file_index().status,
    )
}

pub(super) fn format_project_row_summary(
    language: Option<&str>,
    git: Option<(usize, usize, usize)>,
    index_status: &FileIndexStatus,
) -> controls::ProjectRowMetadata {
    match (language, git) {
        (Some(language), Some((0, 0, 0))) => {
            controls::ProjectRowMetadata::plain(format!("{language} · clean"))
        }
        (Some(language), Some((0, 0, changed_files))) => controls::ProjectRowMetadata::plain(
            format!("{language} · {}", change_count(changed_files)),
        ),
        (Some(language), Some((added, removed, _))) => controls::ProjectRowMetadata::GitChanges {
            language: Some(language.to_owned()),
            added,
            removed,
        },
        (Some(language), None) => controls::ProjectRowMetadata::plain(language),
        (None, Some((0, 0, 0))) => controls::ProjectRowMetadata::plain("Git clean"),
        (None, Some((0, 0, changed_files))) => {
            controls::ProjectRowMetadata::plain(change_count(changed_files))
        }
        (None, Some((added, removed, _))) => controls::ProjectRowMetadata::GitChanges {
            language: None,
            added,
            removed,
        },
        (None, None) => controls::ProjectRowMetadata::plain(match index_status {
            FileIndexStatus::Idle => "Folder".to_owned(),
            FileIndexStatus::Loading => "Indexing…".to_owned(),
            FileIndexStatus::Ready {
                files,
                partial: false,
            } => file_count(*files),
            FileIndexStatus::Ready {
                files,
                partial: true,
            } => format!("{files}+ files"),
            FileIndexStatus::Error(_) => "Index unavailable".to_owned(),
        }),
    }
}

pub(super) fn file_count(files: usize) -> String {
    if files == 1 {
        "1 file".to_owned()
    } else {
        format!("{files} files")
    }
}

pub(super) fn change_count(changes: usize) -> String {
    if changes == 1 {
        "1 change".to_owned()
    } else {
        format!("{changes} changes")
    }
}

pub(super) fn project_initials(name: &str) -> String {
    let mut parts = name
        .split(|character: char| !character.is_alphanumeric())
        .filter(|part| !part.is_empty());
    let first = parts.next().and_then(|part| part.chars().next());
    let second = parts
        .next()
        .and_then(|part| part.chars().next())
        .or_else(|| name.chars().nth(1));
    [first, second]
        .into_iter()
        .flatten()
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}

pub(super) fn should_subscribe_terminal_blink(
    focused: bool,
    cursor_blink: bool,
    text_blink: bool,
) -> bool {
    focused && (cursor_blink || text_blink)
}

/// How long the cursor keeps blinking without keyboard or focus activity.
///
/// Every blink renders a frame, and on Apple GPUs any periodic frame
/// submission keeps a fixed, window-size-independent driver pool of roughly
/// 640 MB resident (released within ~2 s of the GPU going idle). Resting the
/// cursor blink lets an idle window go fully quiet. Matches kitty's
/// `cursor_stop_blinking_after` default.
pub(super) const CURSOR_BLINK_REST_AFTER: Duration = Duration::from_secs(15);

pub(super) fn cursor_blink_should_rest(since_activity: Duration) -> bool {
    since_activity >= CURSOR_BLINK_REST_AFTER
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TerminalMousePolicy {
    Local,
    Application(TerminalMouseMode),
}

pub(super) fn terminal_mouse_policy_for(
    interaction: ultra_terminal_core::TerminalInteractionSnapshot,
    bypass_modifier: TerminalMouseBypassModifier,
    modifiers: keyboard::Modifiers,
) -> TerminalMousePolicy {
    if interaction.scrollback_offset > 0
        || terminal_mouse_bypassed(bypass_modifier, modifiers)
        || interaction.mouse_mode == TerminalMouseMode::Disabled
    {
        TerminalMousePolicy::Local
    } else {
        TerminalMousePolicy::Application(interaction.mouse_mode)
    }
}

pub(super) fn terminal_modifiers(modifiers: keyboard::Modifiers) -> TerminalModifiers {
    TerminalModifiers {
        shift: modifiers.shift(),
        control: modifiers.control(),
        alt: modifiers.alt(),
        logo: modifiers.logo(),
    }
}

pub(super) fn terminal_mouse_bypassed(
    bypass: TerminalMouseBypassModifier,
    modifiers: keyboard::Modifiers,
) -> bool {
    match bypass {
        TerminalMouseBypassModifier::Shift => modifiers.shift(),
        TerminalMouseBypassModifier::Alt => modifiers.alt(),
        TerminalMouseBypassModifier::Logo => modifiers.logo(),
        TerminalMouseBypassModifier::Disabled => false,
    }
}

pub(super) fn mouse_event(
    cell: TerminalCellPoint,
    button: TerminalMouseButton,
    kind: TerminalMouseEventKind,
    modifiers: TerminalModifiers,
) -> TerminalMouseEvent {
    TerminalMouseEvent {
        cell,
        button,
        kind,
        modifiers,
    }
}

pub(super) fn normalize_terminal_scroll_delta(
    delta_x: f32,
    delta_y: f32,
    direction: TerminalScrollDirection,
) -> (f32, f32) {
    let multiplier = match direction {
        TerminalScrollDirection::Natural => -1.0,
        TerminalScrollDirection::Inverted => 1.0,
    };
    (delta_x * multiplier, delta_y * multiplier)
}

pub(super) fn terminal_local_scroll_lines(delta_y: f32) -> i32 {
    if delta_y == 0.0 {
        0
    } else {
        -(delta_y.abs().ceil().clamp(1.0, 32.0) as i32) * delta_y.signum() as i32
    }
}

pub(super) fn terminal_wheel_buttons(delta_x: f32, delta_y: f32) -> Vec<TerminalMouseButton> {
    let mut buttons = Vec::new();
    let mut append = |delta: f32, positive, negative| {
        if delta != 0.0 {
            let button = if delta.is_sign_positive() {
                positive
            } else {
                negative
            };
            buttons.extend(
                std::iter::repeat(button).take(delta.abs().ceil().clamp(1.0, 32.0) as usize),
            );
        }
    };
    let vertical_scroll = terminal_local_scroll_lines(delta_y) as f32;
    append(
        vertical_scroll,
        TerminalMouseButton::WheelUp,
        TerminalMouseButton::WheelDown,
    );
    append(
        delta_x,
        TerminalMouseButton::WheelRight,
        TerminalMouseButton::WheelLeft,
    );
    buttons
}

pub(super) fn configured_font_size() -> Option<f32> {
    std::env::var("ULTRA_TERMINAL_FONT_SIZE")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .map(|size| size.clamp(Metrics::FONT_SIZE_MIN, Metrics::FONT_SIZE_MAX))
}

pub(super) fn initial_window_size(state: PersistedWindowState) -> Size {
    let state = state.validated();
    let width = std::env::var("ULTRA_ICED_WINDOW_WIDTH")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(state.normal_size.width)
        .max(persistence::NORMAL_WINDOW_WIDTH_MIN);
    let height = std::env::var("ULTRA_ICED_WINDOW_HEIGHT")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(state.normal_size.height)
        .max(persistence::NORMAL_WINDOW_HEIGHT_MIN);
    Size::new(width, height)
}

pub(super) fn initial_window_position(
    state: PersistedWindowState,
    launch_mode: &LaunchMode,
) -> window::Position {
    if launch_mode.is_fixture() {
        return window::Position::Default;
    }
    state
        .validated()
        .normal_position
        .map(|position| window::Position::Specific(Point::new(position.x, position.y)))
        .unwrap_or(window::Position::Default)
}

pub(super) fn merge_window_geometry(
    mut state: PersistedWindowState,
    sample: CompletedGeometrySample,
) -> PersistedWindowState {
    state.fullscreen = sample.mode == window::Mode::Fullscreen;
    state.maximized = sample.maximized;
    if sample.mode == window::Mode::Windowed && !sample.maximized {
        state.normal_size = LogicalSize {
            width: sample.size.width,
            height: sample.size.height,
        };
        if let Some(position) = sample.position {
            state.normal_position = Some(LogicalPoint {
                x: position.x,
                y: position.y,
            });
        }
    }
    state.validated()
}

pub(super) fn app_title(_: &App) -> String {
    crate::product::NAME.to_owned()
}

pub(super) fn app_theme(_: &App) -> Theme {
    crate::palette::iced_theme()
}
