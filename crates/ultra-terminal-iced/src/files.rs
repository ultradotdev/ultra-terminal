use std::collections::{BTreeSet, HashMap, HashSet, hash_map::DefaultHasher};
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::time::{Instant, SystemTime};

use crate::documents::EditorViewId;
use crate::folder_watcher::{FOLDER_WATCH_LATENCY, FolderWatcher};
use crossbeam_channel::{Receiver, Sender, bounded};
use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

pub const QUICK_OPEN_RESULT_LIMIT: usize = 12;
/// Upper bound on entries a non-repository walk collects for search.
pub const WALK_CATALOG_ENTRY_BUDGET: usize = 50_000;
/// Upper bound on wall time a non-repository walk may spend collecting entries.
const WALK_CATALOG_TIME_BUDGET: Duration = Duration::from_secs(2);
/// Upper bound on files taken from `git ls-files` for a repository catalog.
pub const GIT_CATALOG_FILE_BUDGET: usize = 250_000;

/// Signals (coalesced, payload-free) that something relevant changed under a
/// root. Used for agent-session metadata folders.
pub struct FileWatcher {
    _watcher: FolderWatcher,
    receiver: Receiver<()>,
}

impl FileWatcher {
    pub fn start(root: &Path) -> Result<Self, FileError> {
        let (sender, receiver) = Self::coalescing_channel();
        let filter = WatchFilter::new(root);
        let watcher = FolderWatcher::start(
            &[filter.root.clone()],
            FOLDER_WATCH_LATENCY,
            move |events| {
                if events.rescan
                    || events
                        .folders
                        .iter()
                        .any(|folder| filter.relevant(folder, true))
                {
                    let _ = sender.try_send(());
                }
            },
        )
        .map_err(FileError::Watch)?;
        Ok(Self {
            _watcher: watcher,
            receiver,
        })
    }

    pub fn event_receiver(&self) -> Receiver<()> {
        self.receiver.clone()
    }

    fn coalescing_channel() -> (Sender<()>, Receiver<()>) {
        bounded(1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileChangeBatch {
    pub paths: Vec<PathBuf>,
    pub overflowed: bool,
}

impl FileChangeBatch {
    const MAX_PATHS: usize = 4_096;

    pub fn merge(mut self, other: Self) -> Self {
        let mut paths = self.paths.into_iter().collect::<BTreeSet<_>>();
        paths.extend(other.paths);
        self.overflowed |= other.overflowed || paths.len() > Self::MAX_PATHS;
        self.paths = paths.into_iter().take(Self::MAX_PATHS).collect();
        self
    }

    /// True when the batch no longer describes individual paths precisely
    /// (it overflowed, or ignore rules changed). Callers refresh the folders
    /// that are currently loaded and mark the search catalog stale; they never
    /// re-walk the whole tree.
    pub fn requires_full_refresh(&self) -> bool {
        self.overflowed
            || self.paths.iter().any(|path| {
                path.file_name()
                    .is_some_and(|name| name == ".gitignore" || name == ".ignore")
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PathStamp {
    Missing,
    Present {
        inode: u64,
        changed: (i64, i64),
        modified: (i64, i64),
    },
}

/// Reconcile on activation too, including edits made while suspended.
pub fn sample_terminal_paths(probes: &mut [(PathBuf, Option<PathStamp>)]) -> FileChangeBatch {
    use std::os::unix::fs::MetadataExt;
    let mut batch = FileChangeBatch::default();
    for (path, previous) in probes {
        let current =
            fs::symlink_metadata(&*path).map_or(PathStamp::Missing, |meta| PathStamp::Present {
                inode: meta.ino(),
                changed: (meta.ctime(), meta.ctime_nsec()),
                modified: (meta.mtime(), meta.mtime_nsec()),
            });
        if previous.replace(current) != Some(current) {
            if batch.paths.len() == FileChangeBatch::MAX_PATHS {
                batch.overflowed = true;
            } else {
                batch.paths.push(path.clone());
            }
        }
    }
    batch
}

/// Watches a project folder at folder granularity and delivers coalesced
/// batches of changed folders. Ignored, generated, and (for a home-folder
/// root) churn-heavy folders are dropped on the watcher thread, so they never
/// become app messages.
pub struct ProjectFileWatcher {
    _watcher: FolderWatcher,
    receiver: Receiver<FileChangeBatch>,
}

impl ProjectFileWatcher {
    pub fn start(root: &Path) -> Result<Self, FileError> {
        let (sender, receiver): (Sender<FileChangeBatch>, Receiver<FileChangeBatch>) = bounded(1);
        let merge_receiver = receiver.clone();
        let filter = WatchFilter::new(root);
        let watcher = FolderWatcher::start(
            &[filter.root.clone()],
            FOLDER_WATCH_LATENCY,
            move |events| {
                let paths = events
                    .folders
                    .into_iter()
                    .filter(|folder| filter.relevant(folder, true))
                    .collect::<BTreeSet<_>>();
                if paths.is_empty() && !events.rescan {
                    return;
                }
                let mut batch = FileChangeBatch {
                    overflowed: events.rescan || paths.len() > FileChangeBatch::MAX_PATHS,
                    paths: paths.into_iter().take(FileChangeBatch::MAX_PATHS).collect(),
                };
                if let Ok(pending) = merge_receiver.try_recv() {
                    batch = pending.merge(batch);
                }
                let _ = sender.try_send(batch);
            },
        )
        .map_err(FileError::Watch)?;
        Ok(Self {
            _watcher: watcher,
            receiver,
        })
    }

    pub fn event_receiver(&self) -> Receiver<FileChangeBatch> {
        self.receiver.clone()
    }
}

/// Decides, inside a watcher callback, whether a changed path can affect
/// anything the app presents. Rejected paths never reach the UI thread, never
/// count toward a batch's overflow cap, and never trigger Git refreshes.
#[derive(Clone)]
struct WatchFilter {
    root: PathBuf,
    gitignore: Gitignore,
    home_root: bool,
}

impl WatchFilter {
    fn new(root: &Path) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut builder = GitignoreBuilder::new(&root);
        let _ = builder.add(root.join(".gitignore"));
        let _ = builder.add(root.join(".ignore"));
        let _ = builder.add(root.join(".git/info/exclude"));
        let gitignore = builder.build().unwrap_or_else(|_| Gitignore::empty());
        let home_root = std::env::var_os("HOME")
            .map(PathBuf::from)
            .and_then(|home| home.canonicalize().ok())
            .is_some_and(|home| home == root);
        Self {
            root,
            gitignore,
            home_root,
        }
    }

    fn relevant(&self, path: &Path, is_dir: bool) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        if relative.as_os_str().is_empty() {
            return true;
        }
        if let Some(name) = path.file_name() {
            if name == ".gitignore" || name == ".ignore" {
                return true;
            }
            if name == ".DS_Store" {
                return false;
            }
        }
        if relative
            .components()
            .any(|component| search_excluded_name(component.as_os_str()))
        {
            return false;
        }
        if self.home_root
            && relative
                .components()
                .next()
                .is_some_and(|component| home_churn_name(component.as_os_str()))
        {
            return false;
        }
        !self
            .gitignore
            .matched_path_or_any_parents(relative, is_dir)
            .is_ignore()
    }
}

/// Top-level folders of a home directory that churn constantly and are never
/// worth live-refreshing when someone opens `~` as a project. They stay
/// browsable; they are just not watched.
fn home_churn_name(name: &std::ffi::OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(
            "Library"
                | ".Trash"
                | ".npm"
                | ".cargo"
                | ".rustup"
                | ".docker"
                | ".local"
                | ".gradle"
                | ".m2"
                | ".pyenv"
                | ".nvm"
                | ".bun"
                | ".claude"
                | ".codex"
                | ".gemini"
                | ".ollama"
                | ".vscode"
                | ".cursor"
                | ".zsh_sessions"
        )
    ) || name.to_str().is_some_and(|name| name.ends_with("_history"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub relative_path: PathBuf,
    pub depth: usize,
    pub is_directory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectoryLoadState {
    Unloaded,
    Loading,
    Ready,
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DirectoryListing {
    state: DirectoryLoadState,
    children: Vec<FileEntry>,
}

impl Default for DirectoryListing {
    fn default() -> Self {
        Self {
            state: DirectoryLoadState::Unloaded,
            children: Vec::new(),
        }
    }
}

/// A searchable list of project paths, loaded on demand (when Quick Open or
/// the file filter needs it) rather than kept continuously up to date.
#[derive(Clone, Debug, Default)]
pub struct SearchCatalog {
    pub entries: Vec<FileEntry>,
    /// The catalog stopped at a budget and does not contain every path.
    pub partial: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FileIndexStatus {
    /// Browse-only: folders list lazily and no search catalog is loaded yet.
    #[default]
    Idle,
    Loading,
    Ready {
        files: usize,
        partial: bool,
    },
    Error(String),
}

#[derive(Clone, Debug, Default)]
pub struct FileIndex {
    root: PathBuf,
    search_entries: std::sync::Arc<Vec<FileEntry>>,
    directories: HashMap<PathBuf, DirectoryListing>,
    expanded_directories: HashSet<PathBuf>,
    pub generation: u64,
    pub status: FileIndexStatus,
    dominant_language: Option<ProjectLanguage>,
    language_counts: HashMap<ProjectLanguage, usize>,
    visible_query: String,
    visible_entries: Vec<FileEntry>,
    catalog_stale: bool,
    catalog_loading: bool,
    catalog_loaded_at: Option<Instant>,
}

/// Minimum spacing between reloads of a stale catalog, so a folder that keeps
/// changing cannot keep the loader busy while Quick Open stays open.
const CATALOG_RELOAD_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProjectLanguage {
    C,
    Cpp,
    CSharp,
    Css,
    Dart,
    Elixir,
    Erlang,
    Go,
    Haskell,
    Html,
    Java,
    JavaScript,
    Kotlin,
    Lua,
    Markdown,
    Php,
    Python,
    Ruby,
    Rust,
    Scala,
    Shell,
    Sql,
    Svelte,
    Swift,
    TypeScript,
    Vue,
}

impl ProjectLanguage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Css => "CSS",
            Self::Dart => "Dart",
            Self::Elixir => "Elixir",
            Self::Erlang => "Erlang",
            Self::Go => "Go",
            Self::Haskell => "Haskell",
            Self::Html => "HTML",
            Self::Java => "Java",
            Self::JavaScript => "JavaScript",
            Self::Kotlin => "Kotlin",
            Self::Lua => "Lua",
            Self::Markdown => "Markdown",
            Self::Php => "PHP",
            Self::Python => "Python",
            Self::Ruby => "Ruby",
            Self::Rust => "Rust",
            Self::Scala => "Scala",
            Self::Shell => "Shell",
            Self::Sql => "SQL",
            Self::Svelte => "Svelte",
            Self::Swift => "Swift",
            Self::TypeScript => "TypeScript",
            Self::Vue => "Vue",
        }
    }

    fn from_extension(extension: &str) -> Option<Self> {
        Some(match extension.to_ascii_lowercase().as_str() {
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Self::Cpp,
            "cs" => Self::CSharp,
            "css" | "scss" | "sass" | "less" => Self::Css,
            "dart" => Self::Dart,
            "ex" | "exs" => Self::Elixir,
            "erl" | "hrl" => Self::Erlang,
            "go" => Self::Go,
            "hs" | "lhs" => Self::Haskell,
            "html" | "htm" => Self::Html,
            "java" => Self::Java,
            "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "kt" | "kts" => Self::Kotlin,
            "lua" => Self::Lua,
            "md" | "mdx" => Self::Markdown,
            "php" => Self::Php,
            "py" | "pyi" => Self::Python,
            "rb" => Self::Ruby,
            "rs" => Self::Rust,
            "scala" | "sc" => Self::Scala,
            "sh" | "bash" | "zsh" | "fish" => Self::Shell,
            "sql" => Self::Sql,
            "svelte" => Self::Svelte,
            "swift" => Self::Swift,
            "ts" | "tsx" => Self::TypeScript,
            "vue" => Self::Vue,
            _ => return None,
        })
    }
}

impl FileIndex {
    pub fn loading(generation: u64) -> Self {
        Self {
            generation,
            status: FileIndexStatus::Loading,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub fn build(root: &Path, generation: u64) -> Result<Self, FileError> {
        let mut index = Self::initial(root, generation)?;
        let catalog_generation = index.begin_catalog_load();
        let catalog = load_search_catalog(&index.root).map_err(|error| error.to_string());
        index.apply_catalog(catalog_generation, catalog);
        Ok(index)
    }

    pub fn initial(root: &Path, generation: u64) -> Result<Self, FileError> {
        let root = root.canonicalize().map_err(FileError::Io)?;
        let children = read_directory(&root, &root)?;
        let dominant_language = detect_project_language(&children);
        let mut directories = HashMap::new();
        directories.insert(
            root.clone(),
            DirectoryListing {
                state: DirectoryLoadState::Ready,
                children,
            },
        );
        let mut index = Self {
            root,
            search_entries: std::sync::Arc::new(Vec::new()),
            directories,
            expanded_directories: HashSet::new(),
            generation,
            status: FileIndexStatus::Idle,
            dominant_language,
            language_counts: HashMap::new(),
            visible_query: String::new(),
            visible_entries: Vec::new(),
            catalog_stale: false,
            catalog_loading: false,
            catalog_loaded_at: None,
        };
        index.refresh_visible_entries();
        Ok(index)
    }

    pub fn visible(&self) -> impl Iterator<Item = &FileEntry> {
        self.visible_entries.iter()
    }

    fn visible_entries_uncached(&self, query: &str) -> Vec<FileEntry> {
        let tokens = query_tokens(query);
        if tokens.is_empty() {
            let mut visible = Vec::new();
            self.append_visible_directory(&self.root, &mut visible);
            return visible;
        }

        let matches: HashSet<&Path> = self
            .search_entries
            .iter()
            .filter(|entry| ordered_tokens_match_relative(&entry.relative_path, &tokens))
            .flat_map(|entry| {
                let mut paths = vec![entry.relative_path.as_path()];
                let mut ancestor = entry.relative_path.parent();
                while let Some(path) = ancestor {
                    if path.as_os_str().is_empty() {
                        break;
                    }
                    paths.push(path);
                    ancestor = path.parent();
                }
                paths
            })
            .collect();

        self.search_entries
            .iter()
            .filter(|entry| matches.contains(entry.relative_path.as_path()))
            .cloned()
            .collect()
    }

    fn append_visible_directory(&self, directory: &Path, visible: &mut Vec<FileEntry>) {
        let Some(listing) = self.directories.get(directory) else {
            return;
        };
        for entry in &listing.children {
            visible.push(entry.clone());
            if entry.is_directory && self.expanded_directories.contains(&entry.path) {
                self.append_visible_directory(&entry.path, visible);
            }
        }
    }

    pub fn toggle_directory(&mut self, path: &Path) -> bool {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !self.expanded_directories.remove(&path) {
            self.expanded_directories.insert(path.clone());
            let listing = self.directories.entry(path).or_default();
            let needs_load = matches!(
                listing.state,
                DirectoryLoadState::Unloaded | DirectoryLoadState::Error(_)
            );
            if needs_load {
                listing.state = DirectoryLoadState::Loading;
                self.refresh_visible_entries();
                return true;
            }
        }
        self.refresh_visible_entries();
        false
    }

    pub fn apply_directory_loaded(
        &mut self,
        path: PathBuf,
        result: Result<Vec<FileEntry>, String>,
    ) {
        let listing = self.directories.entry(path).or_default();
        match result {
            Ok(children) => {
                listing.children = children;
                listing.state = DirectoryLoadState::Ready;
            }
            Err(error) => listing.state = DirectoryLoadState::Error(error),
        }
        self.refresh_visible_entries();
    }

    /// Marks the loaded folders affected by `paths` for reload and returns
    /// them. Watchers report changed *folders*; a changed folder reloads
    /// itself when it is loaded. A path that is not a folder (a file, or a
    /// folder that no longer exists) reloads its parent instead.
    pub fn invalidate_paths(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut reload = HashSet::new();
        for path in paths {
            let candidate = if self.directories.contains_key(path.as_path()) {
                Some(path.as_path())
            } else if !path.is_dir() {
                path.parent()
            } else {
                None
            };
            if let Some(candidate) = candidate
                && candidate.starts_with(&self.root)
                && self.directories.contains_key(candidate)
            {
                reload.insert(candidate.to_path_buf());
            }
        }
        for directory in &reload {
            self.directories.entry(directory.clone()).or_default().state =
                DirectoryLoadState::Loading;
        }
        reload.into_iter().collect()
    }

    pub fn loaded_directories(&self) -> impl Iterator<Item = &PathBuf> {
        self.directories.keys()
    }

    /// Marks every loaded folder for reload. Used when change events can no
    /// longer be trusted path-by-path (overflow, ignore-rule edits, or a
    /// paused project becoming active again). Cost is bounded by what the
    /// user has expanded, never by the size of the tree.
    pub fn invalidate_loaded_directories(&mut self) -> Vec<PathBuf> {
        let mut reload = Vec::new();
        for (directory, listing) in &mut self.directories {
            if matches!(listing.state, DirectoryLoadState::Ready) {
                listing.state = DirectoryLoadState::Loading;
                reload.push(directory.clone());
            }
        }
        reload
    }

    pub fn search_entries(&self) -> std::sync::Arc<Vec<FileEntry>> {
        self.search_entries.clone()
    }

    /// True when search needs a (re)load: never loaded, failed, or stale and
    /// not already loading.
    pub fn needs_catalog(&self) -> bool {
        match self.status {
            FileIndexStatus::Idle | FileIndexStatus::Error(_) => !self.catalog_loading,
            FileIndexStatus::Loading => false,
            FileIndexStatus::Ready { .. } => {
                self.catalog_stale
                    && !self.catalog_loading
                    && self
                        .catalog_loaded_at
                        .is_none_or(|loaded| loaded.elapsed() >= CATALOG_RELOAD_INTERVAL)
            }
        }
    }

    /// Starts a catalog load and returns its generation. A previously loaded
    /// catalog stays presented until the replacement arrives.
    pub fn begin_catalog_load(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.catalog_loading = true;
        self.catalog_stale = false;
        if !matches!(self.status, FileIndexStatus::Ready { .. }) {
            self.status = FileIndexStatus::Loading;
        }
        self.generation
    }

    /// Applies a finished catalog load. Returns false for superseded loads.
    pub fn apply_catalog(
        &mut self,
        generation: u64,
        result: Result<SearchCatalog, String>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.catalog_loading = false;
        self.catalog_loaded_at = Some(Instant::now());
        match result {
            Ok(catalog) => {
                let files = catalog
                    .entries
                    .iter()
                    .filter(|entry| !entry.is_directory)
                    .count();
                self.language_counts = language_counts(&catalog.entries);
                if let Some(language) = dominant_language_from_counts(&self.language_counts) {
                    self.dominant_language = Some(language);
                }
                self.search_entries = std::sync::Arc::new(catalog.entries);
                self.status = FileIndexStatus::Ready {
                    files,
                    partial: catalog.partial,
                };
            }
            Err(error) => self.status = FileIndexStatus::Error(error),
        }
        true
    }

    /// Records that the files on disk changed since the catalog loaded. This
    /// does no work; the next search reloads the catalog.
    #[cfg(test)]
    pub fn expire_catalog_reload_interval(&mut self) {
        self.catalog_loaded_at = None;
    }

    pub fn mark_catalog_stale(&mut self) {
        if matches!(self.status, FileIndexStatus::Ready { .. }) || self.catalog_loading {
            self.catalog_stale = true;
        }
    }

    pub fn expanded_directories(&self) -> &HashSet<PathBuf> {
        &self.expanded_directories
    }

    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded_directories.contains(path)
    }

    pub fn set_view_state(
        &mut self,
        expanded_directories: HashSet<PathBuf>,
        query: impl Into<String>,
    ) {
        self.expanded_directories = expanded_directories;
        self.visible_query = query.into();
        self.refresh_visible_entries();
    }

    pub fn set_visible_query(&mut self, query: impl Into<String>) {
        self.visible_query = query.into();
        self.refresh_visible_entries();
    }

    pub fn set_filtered_results(&mut self, query: String, entries: Vec<FileEntry>) {
        self.visible_query = query;
        self.visible_entries = entries;
    }

    pub fn dominant_language(&self) -> Option<ProjectLanguage> {
        self.dominant_language
    }

    fn refresh_visible_entries(&mut self) {
        self.visible_entries = self.visible_entries_uncached(&self.visible_query);
    }
}

fn language_counts(entries: &[FileEntry]) -> HashMap<ProjectLanguage, usize> {
    let mut counts = HashMap::new();
    for entry in entries
        .iter()
        .filter(|entry| !entry.is_directory)
        .filter(|entry| !is_generated_path(&entry.relative_path))
    {
        let Some(language) = entry
            .relative_path
            .extension()
            .and_then(|extension| extension.to_str())
            .and_then(ProjectLanguage::from_extension)
        else {
            continue;
        };
        *counts.entry(language).or_insert(0_usize) += 1;
    }
    counts
}

fn dominant_language_from_counts(
    counts: &HashMap<ProjectLanguage, usize>,
) -> Option<ProjectLanguage> {
    counts
        .iter()
        .max_by(
            |(left_language, left_count), (right_language, right_count)| {
                left_count
                    .cmp(right_count)
                    .then_with(|| right_language.cmp(left_language))
            },
        )
        .map(|(language, _)| *language)
}

fn is_generated_path(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some(
                "node_modules"
                    | "vendor"
                    | "dist"
                    | "build"
                    | ".next"
                    | ".cache"
                    | ".venv"
                    | "venv"
                    | "coverage"
            )
        )
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskRevision {
    pub modified: SystemTime,
    pub size: u64,
    pub content_hash: u64,
}

pub(crate) fn read_editor_bytes(path: &Path) -> Result<Vec<u8>, FileError> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    const LIMIT: u64 = 10 * 1024 * 1024;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .map_err(FileError::Io)?;
    let metadata = file.metadata().map_err(FileError::Io)?;
    if !metadata.is_file() {
        return Err(FileError::Io(std::io::Error::other(
            "Expected a regular file",
        )));
    }
    if metadata.len() > LIMIT {
        return Err(FileError::TooLarge(metadata.len()));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(FileError::Io)?;
    if bytes.len() as u64 > LIMIT {
        return Err(FileError::TooLarge(bytes.len() as u64));
    }
    Ok(bytes)
}

impl DiskRevision {
    pub(crate) fn read(path: &Path, bytes: &[u8]) -> Result<Self, FileError> {
        let metadata = fs::metadata(path).map_err(FileError::Io)?;
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Ok(Self {
            modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            size: metadata.len(),
            content_hash: hasher.finish(),
        })
    }

    pub fn from_path(path: &Path) -> Result<Self, FileError> {
        let bytes = read_editor_bytes(path)?;
        Self::read(path, &bytes)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum MarkdownPresentation {
    #[default]
    Raw,
    Preview,
}

#[derive(Default)]
pub struct FilesState {
    pub filter_query: String,
    pub filter_generation: u64,
    pub error: Option<String>,
    pub load_state: LoadState,
    pub expanded_directories: HashSet<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub tree_scroll_y: f32,
    pub tree_viewport_height: f32,
    pub pending_operation: Option<PendingFileOperation>,
    pub operation_input: String,
    pub show_more_actions: bool,
    pub pending_delete_dirty: bool,
    pub pending_overwrite: bool,
    pub quick_open_visible: bool,
    pub quick_open_query: String,
    pub quick_open_generation: u64,
    pub quick_open_selected: usize,
    pub quick_open_results: Vec<FileEntry>,
    pub shared_editor_views: Vec<EditorViewId>,
    pub active_shared_editor_view: Option<EditorViewId>,
    pub pending_shared_editor_close: Option<EditorViewId>,
}

impl FilesState {
    pub fn reset_quick_open_selection(&mut self) {
        self.quick_open_selected = 0;
    }

    pub fn move_quick_open_selection(&mut self, result_count: usize, direction: isize) {
        let result_count = result_count.min(QUICK_OPEN_RESULT_LIMIT);
        if result_count == 0 {
            self.quick_open_selected = 0;
            return;
        }
        let selected = self.quick_open_selected.min(result_count - 1);
        self.quick_open_selected = if direction.is_negative() {
            selected.checked_sub(1).unwrap_or(result_count - 1)
        } else {
            (selected + 1) % result_count
        };
    }

    pub fn move_quick_open_selection_to_boundary(&mut self, result_count: usize, end: bool) {
        let result_count = result_count.min(QUICK_OPEN_RESULT_LIMIT);
        self.quick_open_selected = if end && result_count > 0 {
            result_count - 1
        } else {
            0
        };
    }

    pub fn select_shared_editor_view(&mut self, view_id: EditorViewId) -> bool {
        if self.shared_editor_views.contains(&view_id) {
            self.active_shared_editor_view = Some(view_id);
            true
        } else {
            false
        }
    }

    pub fn close_shared_editor_view(&mut self, view_id: EditorViewId) -> bool {
        let Some(index) = self
            .shared_editor_views
            .iter()
            .position(|candidate| *candidate == view_id)
        else {
            return false;
        };
        self.shared_editor_views.remove(index);
        if self.active_shared_editor_view == Some(view_id) {
            self.active_shared_editor_view = self
                .shared_editor_views
                .get(index)
                .or_else(|| {
                    index
                        .checked_sub(1)
                        .and_then(|index| self.shared_editor_views.get(index))
                })
                .copied();
        }
        self.pending_shared_editor_close = None;
        true
    }

    pub fn apply_operation_result(&mut self, result: &FileOperationResult) {
        match result {
            FileOperationResult::Created(path) => self.selected_path = Some(path.clone()),
            FileOperationResult::Renamed { from, to } => {
                if let Some(path) = self.selected_path.as_ref()
                    && let Some(renamed) = path_after_rename(path, from, to)
                {
                    self.selected_path = Some(renamed);
                }
            }
            FileOperationResult::Deleted(path) => {
                if self
                    .selected_path
                    .as_ref()
                    .is_some_and(|selected| selected.starts_with(path))
                {
                    self.selected_path = None;
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingFileOperation {
    CreateFile,
    CreateDirectory,
    Rename(PathBuf),
    Delete(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOperation {
    CreateFile(PathBuf),
    CreateDirectory(PathBuf),
    Rename { from: PathBuf, to: PathBuf },
    Delete(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOperationResult {
    Created(PathBuf),
    Renamed { from: PathBuf, to: PathBuf },
    Deleted(PathBuf),
}

pub(crate) fn path_after_rename(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let suffix = path.strip_prefix(from).ok()?;
    // Joining an empty suffix adds a trailing separator, breaking regular file I/O.
    Some(if suffix.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(suffix)
    })
}

impl FileOperation {
    pub fn execute(self, root: &Path) -> Result<FileOperationResult, FileError> {
        match self {
            Self::CreateFile(relative) => {
                let path = contained_new_path(root, &relative)?;
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(FileError::Io)?;
                Ok(FileOperationResult::Created(path))
            }
            Self::CreateDirectory(relative) => {
                let path = contained_new_path(root, &relative)?;
                fs::create_dir(&path).map_err(FileError::Io)?;
                Ok(FileOperationResult::Created(path))
            }
            Self::Rename { from, to } => {
                let from = contained_destructive_path(root, &from)?;
                let to = contained_new_path(root, &to)?;
                fs::rename(&from, &to).map_err(FileError::Io)?;
                Ok(FileOperationResult::Renamed { from, to })
            }
            Self::Delete(path) => {
                let path = contained_destructive_path(root, &path)?;
                if path.is_dir() {
                    fs::remove_dir_all(&path).map_err(FileError::Io)?;
                } else {
                    fs::remove_file(&path).map_err(FileError::Io)?;
                }
                Ok(FileOperationResult::Deleted(path))
            }
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LoadState {
    #[default]
    Idle,
    Loading,
    Ready,
    Unsupported,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    Save,
    Discard,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalConflict {
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalDecision {
    KeepLocal,
    ReloadDisk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved,
    NeedsOverwrite,
    Failed(String),
}

#[derive(Debug)]
pub enum FileError {
    OutsideRoot,
    InvalidName,
    RootOperation,
    GitMetadataRootOperation,
    AlreadyExists,
    DiskChanged,
    TooLarge(u64),
    Binary,
    UnsupportedEncoding,
    Watch(std::io::Error),
    Io(std::io::Error),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutsideRoot => formatter.write_str("File is outside the project root"),
            Self::InvalidName => {
                formatter.write_str("Name must be a non-empty relative path without '..'")
            }
            Self::RootOperation => {
                formatter.write_str("The project root cannot be renamed or deleted")
            }
            Self::GitMetadataRootOperation => formatter.write_str(
                "The top-level .git entry cannot be renamed or deleted; its contents remain editable",
            ),
            Self::AlreadyExists => {
                formatter.write_str("A file or folder already exists at that path")
            }
            Self::DiskChanged => {
                formatter.write_str("File changed on disk; confirm overwrite first")
            }
            Self::TooLarge(size) => write!(
                formatter,
                "File too large ({:.1} MB, max 10 MB)",
                *size as f64 / 1_048_576.0
            ),
            Self::Binary => formatter.write_str("Cannot open binary file"),
            Self::UnsupportedEncoding => formatter.write_str(
                "Cannot edit this file safely. Convert a copy to UTF-8 first.",
            ),
            Self::Watch(error) => error.fmt(formatter),
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

pub fn read_directory(root: &Path, directory: &Path) -> Result<Vec<FileEntry>, FileError> {
    let root = root.canonicalize().map_err(FileError::Io)?;
    let directory = directory.canonicalize().map_err(FileError::Io)?;
    if !directory.starts_with(&root) {
        return Err(FileError::OutsideRoot);
    }
    let read_dir = fs::read_dir(&directory).map_err(FileError::Io)?;
    let mut entries: Vec<_> = read_dir
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name() != ".DS_Store")
        .collect();
    entries.sort_by(|left, right| {
        let left_dir = left.file_type().is_ok_and(|kind| kind.is_dir());
        let right_dir = right.file_type().is_ok_and(|kind| kind.is_dir());
        right_dir.cmp(&left_dir).then_with(|| {
            left.file_name()
                .to_string_lossy()
                .to_lowercase()
                .cmp(&right.file_name().to_string_lossy().to_lowercase())
        })
    });
    let depth = directory
        .strip_prefix(&root)
        .map(|path| path.components().count())
        .unwrap_or(0);
    Ok(entries
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path();
            let file_type = entry.file_type().ok()?;
            let is_directory = file_type.is_dir() && !file_type.is_symlink();
            Some(FileEntry {
                relative_path: path.strip_prefix(&root).unwrap_or(&path).to_path_buf(),
                path,
                depth,
                is_directory,
            })
        })
        .collect())
}

fn search_excluded_name(name: &std::ffi::OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(
            ".git"
                | "target"
                | ".DS_Store"
                | "node_modules"
                | "vendor"
                | "dist"
                | "build"
                | ".next"
                | ".cache"
                | ".venv"
                | "venv"
                | "coverage"
        )
    )
}

/// Loads the search catalog for `root`: from Git's own index when `root` is
/// inside a repository (fast; no tree walk), otherwise from a gitignore-aware
/// walk capped by entry count and time.
pub fn load_search_catalog(root: &Path) -> Result<SearchCatalog, FileError> {
    let root = root.canonicalize().map_err(FileError::Io)?;
    if let Some(catalog) = git_search_catalog(&root, GIT_CATALOG_FILE_BUDGET) {
        return Ok(catalog);
    }
    Ok(walk_search_catalog(
        &root,
        WALK_CATALOG_ENTRY_BUDGET,
        WALK_CATALOG_TIME_BUDGET,
    ))
}

fn git_ls_files(root: &Path, arguments: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git")
        .arg("ls-files")
        .arg("-z")
        .args(arguments)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn git_search_catalog(root: &Path, file_budget: usize) -> Option<SearchCatalog> {
    let listed = git_ls_files(root, &["--cached", "--others", "--exclude-standard"])?;
    let deleted = git_ls_files(root, &["--deleted"]).unwrap_or_default();
    let deleted = deleted
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let mut directories = BTreeSet::new();
    let mut entries = Vec::new();
    let mut partial = false;
    for raw in listed.split(|byte| *byte == 0) {
        if raw.is_empty() || deleted.contains(raw) || !seen.insert(raw) {
            continue;
        }
        if entries.len() >= file_budget {
            partial = true;
            break;
        }
        let Ok(relative) = std::str::from_utf8(raw) else {
            continue;
        };
        let relative_path = PathBuf::from(relative);
        if relative_path
            .components()
            .any(|component| search_excluded_name(component.as_os_str()))
        {
            continue;
        }
        let mut ancestor = relative_path.parent();
        while let Some(directory) = ancestor {
            if directory.as_os_str().is_empty() || !directories.insert(directory.to_path_buf()) {
                break;
            }
            ancestor = directory.parent();
        }
        entries.push(FileEntry {
            path: root.join(&relative_path),
            depth: relative_path.components().count().saturating_sub(1),
            relative_path,
            is_directory: false,
        });
    }
    entries.extend(directories.into_iter().map(|relative_path| FileEntry {
        path: root.join(&relative_path),
        depth: relative_path.components().count().saturating_sub(1),
        relative_path,
        is_directory: true,
    }));
    entries.sort_by(file_entry_order);
    Some(SearchCatalog { entries, partial })
}

fn walk_search_catalog(root: &Path, entry_budget: usize, time_budget: Duration) -> SearchCatalog {
    let started = Instant::now();
    let mut entries = Vec::new();
    let mut partial = false;
    for entry in path_index_walker(root, root) {
        if entries.len() >= entry_budget || started.elapsed() >= time_budget {
            partial = true;
            break;
        }
        if let Some(entry) = path_index_entry(root, entry) {
            entries.push(entry);
        }
    }
    entries.sort_by(file_entry_order);
    SearchCatalog { entries, partial }
}

/// Infers a project's language from manifest files at its root, falling back
/// to the extensions of root-level files. Needs no tree walk.
pub fn detect_project_language(root_children: &[FileEntry]) -> Option<ProjectLanguage> {
    let names = root_children
        .iter()
        .filter_map(|entry| entry.relative_path.file_name()?.to_str())
        .collect::<HashSet<_>>();
    let has = |name: &str| names.contains(name);
    let has_suffix = |suffix: &str| names.iter().any(|name| name.ends_with(suffix));
    let manifest = if has("Cargo.toml") {
        Some(ProjectLanguage::Rust)
    } else if has("go.mod") {
        Some(ProjectLanguage::Go)
    } else if has("tsconfig.json") || has("deno.json") {
        Some(ProjectLanguage::TypeScript)
    } else if has("package.json") {
        Some(ProjectLanguage::JavaScript)
    } else if has("pyproject.toml") || has("requirements.txt") || has("setup.py") || has("Pipfile")
    {
        Some(ProjectLanguage::Python)
    } else if has("Package.swift") || has_suffix(".xcodeproj") || has_suffix(".xcworkspace") {
        Some(ProjectLanguage::Swift)
    } else if has("Gemfile") {
        Some(ProjectLanguage::Ruby)
    } else if has("build.gradle.kts") || has("settings.gradle.kts") {
        Some(ProjectLanguage::Kotlin)
    } else if has("pom.xml") || has("build.gradle") {
        Some(ProjectLanguage::Java)
    } else if has("mix.exs") {
        Some(ProjectLanguage::Elixir)
    } else if has("rebar.config") {
        Some(ProjectLanguage::Erlang)
    } else if has("composer.json") {
        Some(ProjectLanguage::Php)
    } else if has("pubspec.yaml") {
        Some(ProjectLanguage::Dart)
    } else if has("build.sbt") {
        Some(ProjectLanguage::Scala)
    } else if has("stack.yaml") || has_suffix(".cabal") {
        Some(ProjectLanguage::Haskell)
    } else if has_suffix(".csproj") || has_suffix(".sln") {
        Some(ProjectLanguage::CSharp)
    } else if has("CMakeLists.txt") {
        Some(ProjectLanguage::Cpp)
    } else {
        None
    };
    manifest.or_else(|| dominant_language_from_counts(&language_counts(root_children)))
}

fn path_index_walker(root: &Path, start: &Path) -> ignore::Walk {
    let mut builder = WalkBuilder::new(start);
    builder
        .current_dir(root)
        .hidden(false)
        .require_git(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .follow_links(false)
        .filter_entry(|entry| entry.depth() == 0 || !search_excluded_name(entry.file_name()));
    let _ = builder.add_ignore(root.join(".gitignore"));
    let _ = builder.add_ignore(root.join(".ignore"));
    builder.build()
}

fn path_index_entry(
    root: &Path,
    entry: Result<ignore::DirEntry, ignore::Error>,
) -> Option<FileEntry> {
    let entry = entry.ok()?;
    let path = entry.into_path();
    if path == root
        || path
            .components()
            .any(|component| search_excluded_name(component.as_os_str()))
    {
        return None;
    }
    let is_directory = path.is_dir() && !path.is_symlink();
    let relative_path = path.strip_prefix(root).ok()?.to_path_buf();
    let depth = relative_path.components().count().saturating_sub(1);
    Some(FileEntry {
        relative_path,
        path,
        depth,
        is_directory,
    })
}

fn file_entry_order(left: &FileEntry, right: &FileEntry) -> std::cmp::Ordering {
    left.relative_path
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .cmp(
            right
                .relative_path
                .components()
                .map(|component| component.as_os_str().to_string_lossy().to_lowercase()),
        )
}

pub fn quick_open_matches(entries: std::sync::Arc<Vec<FileEntry>>, query: &str) -> Vec<FileEntry> {
    let tokens = query_tokens(query);
    entries
        .iter()
        .filter(|entry| {
            !entry.is_directory
                && (tokens.is_empty()
                    || ordered_tokens_match_relative(&entry.relative_path, &tokens))
        })
        .take(QUICK_OPEN_RESULT_LIMIT)
        .cloned()
        .collect()
}

pub fn filtered_path_matches(
    entries: std::sync::Arc<Vec<FileEntry>>,
    query: &str,
) -> Vec<FileEntry> {
    let tokens = query_tokens(query);
    if tokens.is_empty() {
        return Vec::new();
    }
    let matches = entries
        .iter()
        .filter(|entry| ordered_tokens_match_relative(&entry.relative_path, &tokens))
        .flat_map(|entry| {
            let mut paths = vec![entry.relative_path.clone()];
            let mut ancestor = entry.relative_path.parent();
            while let Some(path) = ancestor {
                if path.as_os_str().is_empty() {
                    break;
                }
                paths.push(path.to_path_buf());
                ancestor = path.parent();
            }
            paths
        })
        .collect::<HashSet<_>>();
    entries
        .iter()
        .filter(|entry| matches.contains(&entry.relative_path))
        .cloned()
        .collect()
}

fn query_tokens(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

fn ordered_tokens_match_relative(path: &Path, tokens: &[String]) -> bool {
    let candidate = path.to_string_lossy().to_lowercase();
    let mut offset = 0;
    tokens.iter().all(|token| {
        candidate[offset..].find(token).is_some_and(|index| {
            offset += index + token.len();
            true
        })
    })
}

fn contained_existing_path(root: &Path, path: &Path) -> Result<PathBuf, FileError> {
    let root = root.canonicalize().map_err(FileError::Io)?;
    let path = path.canonicalize().map_err(FileError::Io)?;
    path.starts_with(&root)
        .then_some(path)
        .ok_or(FileError::OutsideRoot)
}

fn contained_destructive_path(root: &Path, path: &Path) -> Result<PathBuf, FileError> {
    let root = root.canonicalize().map_err(FileError::Io)?;
    let path = contained_existing_path(&root, path)?;
    if path == root.join(".git") {
        return Err(FileError::GitMetadataRootOperation);
    }
    if path == root {
        return Err(FileError::RootOperation);
    }
    Ok(path)
}

fn contained_new_path(root: &Path, relative: &Path) -> Result<PathBuf, FileError> {
    if relative.is_absolute() || relative.as_os_str().is_empty() {
        return Err(FileError::InvalidName);
    }
    if relative.components().any(|component| {
        !matches!(component, Component::Normal(_))
            || matches!(component, Component::Normal(name) if name.is_empty())
    }) {
        return Err(FileError::InvalidName);
    }
    let root = root.canonicalize().map_err(FileError::Io)?;
    let path = root.join(relative);
    let parent = path.parent().ok_or(FileError::InvalidName)?;
    let parent = parent.canonicalize().map_err(FileError::Io)?;
    if !parent.starts_with(&root) {
        return Err(FileError::OutsideRoot);
    }
    if path.exists() {
        return Err(FileError::AlreadyExists);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_filter_preserves_path_order_and_directory_context() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("src/ui")).unwrap();
        fs::write(root.path().join("src/ui/terminal_view.rs"), "").unwrap();
        fs::write(root.path().join("src/ui/view_terminal.rs"), "").unwrap();
        let mut index = FileIndex::build(root.path(), 1).unwrap();
        index.set_visible_query("term view");
        let matches = index.visible().collect::<Vec<_>>();
        assert!(
            matches
                .iter()
                .any(|entry| entry.relative_path == Path::new("src"))
        );
        assert!(
            matches
                .iter()
                .any(|entry| entry.relative_path == Path::new("src/ui"))
        );
        assert!(
            matches
                .iter()
                .any(|entry| entry.relative_path == Path::new("src/ui/terminal_view.rs"))
        );
        assert!(
            !matches
                .iter()
                .any(|entry| entry.relative_path == Path::new("src/ui/view_terminal.rs"))
        );

        let filtered_files: Vec<_> = matches
            .iter()
            .filter(|entry| !entry.is_directory)
            .map(|entry| entry.relative_path.clone())
            .collect();
        let quick_open: Vec<_> = quick_open_matches(index.search_entries(), "term view")
            .iter()
            .map(|entry| entry.relative_path.clone())
            .collect();
        assert_eq!(filtered_files, quick_open);
    }

    #[test]
    fn quick_open_selection_wraps_and_clamps_to_the_visible_result_limit() {
        let mut state = FilesState::default();
        state.move_quick_open_selection(3, 1);
        assert_eq!(state.quick_open_selected, 1);
        state.move_quick_open_selection(3, 1);
        state.move_quick_open_selection(3, 1);
        assert_eq!(state.quick_open_selected, 0);
        state.move_quick_open_selection(3, -1);
        assert_eq!(state.quick_open_selected, 2);

        state.move_quick_open_selection_to_boundary(QUICK_OPEN_RESULT_LIMIT + 20, true);
        assert_eq!(state.quick_open_selected, QUICK_OPEN_RESULT_LIMIT - 1);
        state.move_quick_open_selection_to_boundary(0, true);
        assert_eq!(state.quick_open_selected, 0);
        state.reset_quick_open_selection();
        assert_eq!(state.quick_open_selected, 0);
    }

    #[test]
    fn completed_index_reports_the_number_of_files() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("src")).unwrap();
        fs::write(root.path().join("README.md"), "").unwrap();
        fs::write(root.path().join("src/main.rs"), "").unwrap();
        let index = FileIndex::build(root.path(), 7).unwrap();
        assert_eq!(
            index.generation, 8,
            "one catalog load after the initial listing"
        );
        assert_eq!(
            index.status,
            FileIndexStatus::Ready {
                files: 2,
                partial: false
            }
        );
    }

    #[test]
    fn dominant_language_ignores_generated_directories() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("src")).unwrap();
        fs::create_dir_all(root.path().join("node_modules/package")).unwrap();
        fs::write(root.path().join("src/main.rs"), "").unwrap();
        fs::write(root.path().join("src/lib.rs"), "").unwrap();
        fs::write(root.path().join("README.md"), "").unwrap();
        for index in 0..5 {
            fs::write(
                root.path()
                    .join("node_modules/package")
                    .join(format!("generated-{index}.js")),
                "",
            )
            .unwrap();
        }
        let index = FileIndex::build(root.path(), 1).unwrap();
        assert_eq!(index.dominant_language(), Some(ProjectLanguage::Rust));
    }

    #[test]
    fn collapsed_tree_only_reveals_expanded_descendants() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("src/ui")).unwrap();
        fs::write(root.path().join("src/ui/view.rs"), "").unwrap();
        let mut index = FileIndex::build(root.path(), 1).unwrap();
        let initial: Vec<_> = index
            .visible()
            .map(|entry| entry.relative_path.clone())
            .collect();
        assert_eq!(initial, vec![PathBuf::from("src")]);

        let src = root.path().join("src").canonicalize().unwrap();
        assert!(index.toggle_directory(&src));
        index.apply_directory_loaded(
            src.clone(),
            read_directory(root.path(), &src).map_err(|error| error.to_string()),
        );
        let expanded: Vec<_> = index
            .visible()
            .map(|entry| entry.relative_path.clone())
            .collect();
        assert_eq!(
            expanded,
            vec![PathBuf::from("src"), PathBuf::from("src/ui")]
        );

        let ui = root.path().join("src/ui").canonicalize().unwrap();
        assert!(index.toggle_directory(&ui));
        index.apply_directory_loaded(
            ui.clone(),
            read_directory(root.path(), &ui).map_err(|error| error.to_string()),
        );
        assert!(
            index
                .visible()
                .any(|entry| entry.relative_path == Path::new("src/ui/view.rs"))
        );
    }

    #[test]
    fn crud_is_scoped_and_rename_updates_the_filesystem() {
        let root = tempfile::tempdir().unwrap();
        let created = FileOperation::CreateFile(PathBuf::from("note.txt"))
            .execute(root.path())
            .unwrap();
        let created_path = match created {
            FileOperationResult::Created(path) => path,
            _ => unreachable!(),
        };
        fs::write(&created_path, "note").unwrap();
        let renamed = FileOperation::Rename {
            from: created_path.clone(),
            to: PathBuf::from("renamed.txt"),
        }
        .execute(root.path())
        .unwrap();
        assert!(matches!(
            renamed,
            FileOperationResult::Renamed { ref to, .. } if to.ends_with("renamed.txt")
        ));
        assert!(root.path().join("renamed.txt").exists());
        assert!(matches!(
            FileOperation::CreateFile(PathBuf::from("../escape")).execute(root.path()),
            Err(FileError::InvalidName)
        ));
        assert!(matches!(
            FileOperation::Delete(root.path().to_path_buf()).execute(root.path()),
            Err(FileError::RootOperation)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_rejected() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), root.path().join("escape")).unwrap();
        assert!(matches!(
            FileOperation::CreateFile(PathBuf::from("escape/file.txt")).execute(root.path()),
            Err(FileError::OutsideRoot)
        ));
    }

    #[test]
    fn watcher_signal_coalesces_pending_batches() {
        let (sender, receiver) = FileWatcher::coalescing_channel();
        sender.try_send(()).unwrap();
        assert!(sender.try_send(()).is_err());
        receiver.try_recv().unwrap();
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn project_change_batches_coalesce_and_ignore_rules_require_a_full_refresh() {
        let root = PathBuf::from("/tmp/project");
        let merged = FileChangeBatch {
            paths: vec![root.join("src/main.rs")],
            overflowed: false,
        }
        .merge(FileChangeBatch {
            paths: vec![root.join("src/lib.rs"), root.join("src/main.rs")],
            overflowed: false,
        });
        assert_eq!(merged.paths.len(), 2);
        assert!(!merged.requires_full_refresh());
        assert!(
            FileChangeBatch {
                paths: vec![root.join(".gitignore")],
                overflowed: false,
            }
            .requires_full_refresh()
        );
        assert!(
            FileChangeBatch {
                paths: Vec::new(),
                overflowed: true,
            }
            .requires_full_refresh()
        );
    }

    #[test]
    fn watch_filter_drops_ignored_generated_and_outside_paths_before_batching() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(".gitignore"), "ignored/\n").unwrap();
        let root = root.path().canonicalize().unwrap();
        let filter = WatchFilter::new(&root);

        assert!(
            !filter.relevant(&root.join("ignored"), true),
            "dir-only ignore pattern"
        );
        assert!(!filter.relevant(&root.join("ignored/cache"), true));
        assert!(!filter.relevant(&root.join("ignored/cache.json"), false));
        assert!(!filter.relevant(&root.join("target/debug"), true));
        assert!(!filter.relevant(&root.join("node_modules/pkg"), true));
        assert!(!filter.relevant(&root.join(".git"), true));
        assert!(!filter.relevant(&root.join("src/.DS_Store"), false));
        assert!(!filter.relevant(Path::new("/elsewhere/src"), true));
        assert!(filter.relevant(&root.join("src"), true));
        assert!(filter.relevant(&root.join("src/main.rs"), false));
        assert!(filter.relevant(&root.join(".gitignore"), false));
        assert!(filter.relevant(&root, true));
    }

    #[test]
    fn home_churn_folders_are_never_watched_from_a_home_root() {
        for name in ["Library", ".Trash", ".cargo", ".claude", ".bash_history"] {
            assert!(home_churn_name(std::ffi::OsStr::new(name)), "{name}");
        }
        for name in ["Documents", "Development", "Desktop"] {
            assert!(!home_churn_name(std::ffi::OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn lazy_tree_includes_ignored_generated_hidden_and_git_entries() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir_all(root.path().join(".git/objects")).unwrap();
        fs::create_dir_all(root.path().join("ignored/cache")).unwrap();
        fs::create_dir_all(root.path().join("node_modules/pkg")).unwrap();
        fs::write(root.path().join(".hidden"), "visible in tree").unwrap();

        let index = FileIndex::initial(root.path(), 1).unwrap();
        let visible = index
            .visible()
            .map(|entry| entry.relative_path.clone())
            .collect::<Vec<_>>();
        assert!(visible.contains(&PathBuf::from(".git")));
        assert!(visible.contains(&PathBuf::from("ignored")));
        assert!(visible.contains(&PathBuf::from("node_modules")));
        assert!(visible.contains(&PathBuf::from(".hidden")));
        assert!(!visible.contains(&PathBuf::from(".git/objects")));
        assert_eq!(
            index.status,
            FileIndexStatus::Idle,
            "no catalog until a search"
        );
    }

    #[test]
    fn walk_catalog_excludes_ignored_generated_and_git_metadata() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir_all(root.path().join(".git")).unwrap();
        fs::create_dir_all(root.path().join("ignored")).unwrap();
        fs::create_dir_all(root.path().join("node_modules/pkg")).unwrap();
        fs::create_dir_all(root.path().join("src")).unwrap();
        fs::write(root.path().join(".git/config"), "metadata").unwrap();
        fs::write(root.path().join("ignored/cache.rs"), "ignored").unwrap();
        fs::write(root.path().join("node_modules/pkg/index.rs"), "generated").unwrap();
        fs::write(root.path().join("src/main.rs"), "source").unwrap();

        let catalog = load_search_catalog(root.path()).unwrap();
        let paths = catalog
            .entries
            .iter()
            .map(|entry| entry.relative_path.clone())
            .collect::<Vec<_>>();
        assert!(paths.contains(&PathBuf::from("src/main.rs")));
        assert!(!paths.iter().any(|path| path.starts_with(".git")));
        assert!(!paths.iter().any(|path| path.starts_with("ignored")));
        assert!(!paths.iter().any(|path| path.starts_with("node_modules")));
        assert!(!catalog.partial);
    }

    fn git(root: &Path, arguments: &[&str]) {
        let status = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    #[test]
    fn git_catalog_lists_tracked_and_untracked_files_without_walking() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        git(root, &["init", "-q"]);
        fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir_all(root.join("src/nested")).unwrap();
        fs::create_dir_all(root.join("ignored")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("src/nested/deleted.rs"), "gone").unwrap();
        git(root, &["add", "."]);
        fs::remove_file(root.join("src/nested/deleted.rs")).unwrap();
        fs::write(root.join("src/untracked.rs"), "new").unwrap();
        fs::write(root.join("ignored/cache.rs"), "ignored").unwrap();

        let catalog = git_search_catalog(&root.canonicalize().unwrap(), 100).unwrap();
        let entries = catalog
            .entries
            .iter()
            .map(|entry| (entry.relative_path.clone(), entry.is_directory))
            .collect::<Vec<_>>();
        assert!(entries.contains(&(PathBuf::from("src/main.rs"), false)));
        assert!(entries.contains(&(PathBuf::from("src/untracked.rs"), false)));
        assert!(entries.contains(&(PathBuf::from("src"), true)));
        assert!(entries.contains(&(PathBuf::from(".gitignore"), false)));
        assert!(!entries.iter().any(|(path, _)| path.ends_with("deleted.rs")));
        assert!(!entries.iter().any(|(path, _)| path.starts_with("ignored")));
        assert!(!catalog.partial);

        let capped = git_search_catalog(&root.canonicalize().unwrap(), 1).unwrap();
        assert!(capped.partial);
        assert_eq!(
            capped
                .entries
                .iter()
                .filter(|entry| !entry.is_directory)
                .count(),
            1
        );
    }

    #[test]
    fn git_catalog_declines_folders_outside_a_repository() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("notes.txt"), "plain folder").unwrap();
        assert!(git_search_catalog(&root.path().canonicalize().unwrap(), 100).is_none());
    }

    #[test]
    fn walk_catalog_has_no_twenty_thousand_entry_ceiling() {
        let root = tempfile::tempdir().unwrap();
        let corpus = root.path().join("corpus");
        fs::create_dir(&corpus).unwrap();
        for index in 0..20_050 {
            fs::write(corpus.join(format!("entry-{index:05}.txt")), "x").unwrap();
        }

        let index = FileIndex::build(root.path(), 9).unwrap();
        assert_eq!(
            index.status,
            FileIndexStatus::Ready {
                files: 20_050,
                partial: false
            }
        );
        assert!(
            quick_open_matches(index.search_entries(), "entry-20049")
                .iter()
                .any(|entry| entry.relative_path == Path::new("corpus/entry-20049.txt"))
        );
    }

    #[test]
    fn walk_catalog_stops_at_its_budget_and_reports_a_partial_catalog() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..50 {
            fs::write(root.path().join(format!("file-{index:02}.txt")), "x").unwrap();
        }
        let root = root.path().canonicalize().unwrap();
        let catalog = walk_search_catalog(&root, 10, Duration::from_secs(60));
        assert!(catalog.partial);
        assert_eq!(catalog.entries.len(), 10);
        let unbounded = walk_search_catalog(&root, 1_000, Duration::from_secs(60));
        assert!(!unbounded.partial);
        assert_eq!(unbounded.entries.len(), 50);
    }

    #[test]
    fn file_changes_reload_only_loaded_folders() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("src/deep")).unwrap();
        fs::create_dir_all(root.path().join("docs")).unwrap();
        let mut index = FileIndex::initial(root.path(), 1).unwrap();
        let root = index.root.clone();
        assert!(index.toggle_directory(&root.join("src")));
        index.apply_directory_loaded(root.join("src"), Ok(Vec::new()));

        let mut reload = index.invalidate_paths(&[root.join("src/main.rs")]);
        reload.sort();
        assert_eq!(
            reload,
            vec![root.join("src")],
            "a changed file reloads its folder"
        );
        index.apply_directory_loaded(root.join("src"), Ok(Vec::new()));

        let reload = index.invalidate_paths(&[root.join("src")]);
        assert_eq!(
            reload,
            vec![root.join("src")],
            "a changed loaded folder reloads only itself"
        );
        index.apply_directory_loaded(root.join("src"), Ok(Vec::new()));

        assert!(
            index.invalidate_paths(&[root.join("src/deep")]).is_empty(),
            "a change inside a folder nobody expanded costs nothing"
        );

        assert!(
            index
                .invalidate_paths(&[root.join("docs/guide.md")])
                .is_empty(),
            "changes in folders nobody expanded cost nothing"
        );

        let mut everything = index.invalidate_loaded_directories();
        everything.sort();
        assert_eq!(everything, vec![root.clone(), root.join("src")]);
    }

    #[test]
    fn stale_catalog_stays_presented_and_reloads_are_spaced_out() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("unknown.notes"), "fixture").unwrap();
        let mut index = FileIndex::build(root.path(), 4).unwrap();
        assert!(!index.needs_catalog());

        index.mark_catalog_stale();
        assert!(
            !index.needs_catalog(),
            "reload waits out the spacing interval"
        );
        index.expire_catalog_reload_interval();
        assert!(index.needs_catalog());

        let generation = index.begin_catalog_load();
        assert!(!index.needs_catalog(), "one load at a time");
        assert_eq!(
            index.status,
            FileIndexStatus::Ready {
                files: 1,
                partial: false
            }
        );
        assert!(
            index
                .search_entries()
                .iter()
                .any(|entry| entry.relative_path == Path::new("unknown.notes"))
        );
        assert!(!index.apply_catalog(generation - 1, Ok(SearchCatalog::default())));
        assert!(index.apply_catalog(generation, Ok(SearchCatalog::default())));
        assert_eq!(
            index.status,
            FileIndexStatus::Ready {
                files: 0,
                partial: false
            }
        );
    }

    #[test]
    fn project_language_comes_from_manifests_without_a_walk() {
        let entry = |name: &str| FileEntry {
            path: PathBuf::from("/project").join(name),
            relative_path: PathBuf::from(name),
            depth: 0,
            is_directory: false,
        };
        assert_eq!(
            detect_project_language(&[entry("Cargo.toml"), entry("README.md")]),
            Some(ProjectLanguage::Rust)
        );
        assert_eq!(
            detect_project_language(&[entry("package.json"), entry("tsconfig.json")]),
            Some(ProjectLanguage::TypeScript)
        );
        assert_eq!(
            detect_project_language(&[entry("package.json")]),
            Some(ProjectLanguage::JavaScript)
        );
        assert_eq!(
            detect_project_language(&[entry("script.py"), entry("tool.py"), entry("notes.md")]),
            Some(ProjectLanguage::Python)
        );
        assert_eq!(detect_project_language(&[entry("photo.jpg")]), None);
    }

    #[test]
    fn git_metadata_contents_are_editable_but_root_is_protected() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(".git")).unwrap();
        fs::write(root.path().join(".git/config"), "config").unwrap();

        assert!(matches!(
            FileOperation::Delete(root.path().join(".git")).execute(root.path()),
            Err(FileError::GitMetadataRootOperation)
        ));
        assert!(matches!(
            FileOperation::Rename {
                from: root.path().join(".git"),
                to: PathBuf::from("git-backup")
            }
            .execute(root.path()),
            Err(FileError::GitMetadataRootOperation)
        ));
        let renamed = FileOperation::Rename {
            from: root.path().join(".git/config"),
            to: PathBuf::from(".git/config.backup"),
        }
        .execute(root.path())
        .unwrap();
        assert!(matches!(renamed, FileOperationResult::Renamed { .. }));

        fs::remove_dir_all(root.path().join(".git")).unwrap();
        fs::write(root.path().join(".git"), "gitdir: ../metadata").unwrap();
        assert!(matches!(
            FileOperation::Delete(root.path().join(".git")).execute(root.path()),
            Err(FileError::GitMetadataRootOperation)
        ));
    }
}
