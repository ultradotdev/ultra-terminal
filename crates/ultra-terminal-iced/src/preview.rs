use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use url::Url;

static NEXT_PREVIEW_VIEW_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PreviewViewId(pub u64);

impl PreviewViewId {
    pub fn allocate() -> Self {
        Self(NEXT_PREVIEW_VIEW_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub fn reserve_after(id: Self) {
        let next = id.0.saturating_add(1);
        let _ =
            NEXT_PREVIEW_VIEW_ID.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                (current < next).then_some(next)
            });
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
pub struct PreviewGeneration(pub u64);

impl PreviewGeneration {
    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewSurfaceBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl PreviewSurfaceBounds {
    pub fn inset_content_box(self, amount: f64) -> Self {
        let amount = amount.max(0.0);
        let inset_x = amount.min(((self.width - 1.0).max(0.0)) / 2.0);
        let inset_y = amount.min(((self.height - 1.0).max(0.0)) / 2.0);
        Self {
            x: self.x + inset_x,
            y: self.y + inset_y,
            width: (self.width - inset_x * 2.0).max(1.0),
            height: (self.height - inset_y * 2.0).max(1.0),
        }
    }

    pub fn logical_size(self) -> PreviewSurfaceSize {
        PreviewSurfaceSize {
            width: self.width.max(1.0).round() as u32,
            height: self.height.max(1.0).round() as u32,
        }
    }

    /// Converts Iced's top-left coordinate space into AppKit's bottom-left
    /// coordinate space without changing the content size.
    pub fn appkit_frame(self, parent_height: f64, parent_is_flipped: bool) -> Self {
        Self {
            x: self.x,
            y: if parent_is_flipped {
                self.y
            } else {
                (parent_height - self.y - self.height).max(0.0)
            },
            width: self.width.max(1.0),
            height: self.height.max(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PreviewSurfaceSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewResizeExposure {
    pub right: Option<PreviewSurfaceBounds>,
    pub bottom: Option<PreviewSurfaceBounds>,
}

/// Resolves only the newly exposed edges that WebKit has not presented yet.
///
/// AppKit anchors a child `WKWebView` at the host's top-left during a live
/// resize. Width growth therefore exposes a right edge and height growth a
/// bottom edge while WebKit's remote content process catches up. These local
/// AppKit rectangles cover those edges without scaling or replacing the live
/// page. Shrinking needs no cover because the host clips the older extent.
pub fn preview_resize_exposure(
    presented: PreviewSurfaceSize,
    current: PreviewSurfaceSize,
) -> PreviewResizeExposure {
    let right_width = current.width.saturating_sub(presented.width);
    let bottom_height = current.height.saturating_sub(presented.height);
    PreviewResizeExposure {
        right: (right_width > 0).then_some(PreviewSurfaceBounds {
            x: f64::from(presented.width),
            y: 0.0,
            width: f64::from(right_width),
            height: f64::from(current.height),
        }),
        bottom: (bottom_height > 0).then_some(PreviewSurfaceBounds {
            x: 0.0,
            y: 0.0,
            width: f64::from(current.width.min(presented.width)),
            height: f64::from(bottom_height),
        }),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PreviewSnapshotEpoch(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PreviewSurfaceColor {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewSurfacePresentation {
    #[default]
    Inactive,
    Live,
    Occluded,
}

impl PreviewSurfacePresentation {
    pub const fn native_visible(self) -> bool {
        matches!(self, Self::Live)
    }

    pub const fn snapshot_visible(self) -> bool {
        matches!(self, Self::Occluded)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewPresentationAction {
    ShowLive,
    Hide,
    PrepareExactSnapshot,
}

pub const fn preview_presentation_action(
    presentation: PreviewSurfacePresentation,
    has_presented_live_frame: bool,
    _has_exact_snapshot: bool,
) -> PreviewPresentationAction {
    match presentation {
        PreviewSurfacePresentation::Inactive => PreviewPresentationAction::Hide,
        PreviewSurfacePresentation::Live if has_presented_live_frame => {
            PreviewPresentationAction::ShowLive
        }
        PreviewSurfacePresentation::Live => PreviewPresentationAction::PrepareExactSnapshot,
        // WebKit can scroll or mutate without changing Ultra Terminal's
        // navigation generation. Every new occlusion therefore needs a fresh
        // exact snapshot; a size-matched cached frame is not content-current.
        PreviewSurfacePresentation::Occluded => PreviewPresentationAction::PrepareExactSnapshot,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewSurfaceOcclusion {
    pub global: bool,
    pub local: HashSet<PreviewViewId>,
}

impl PreviewSurfaceOcclusion {
    pub fn allows(&self, id: PreviewViewId) -> bool {
        !self.global && !self.local.contains(&id)
    }
}

pub fn preview_snapshot_matches(
    projection: &PreviewSurfaceProjection,
    generation: PreviewGeneration,
    size: PreviewSurfaceSize,
) -> bool {
    projection.generation == generation && projection.bounds.logical_size() == size
}

pub fn preview_occlusion_commit_matches(
    projection: &PreviewSurfaceProjection,
    published_snapshot: Option<(
        PreviewGeneration,
        PreviewSurfaceBounds,
        PreviewSnapshotEpoch,
    )>,
    generation: PreviewGeneration,
    size: PreviewSurfaceSize,
    epoch: PreviewSnapshotEpoch,
) -> bool {
    projection.presentation == PreviewSurfacePresentation::Occluded
        && published_snapshot == Some((generation, projection.bounds, epoch))
        && preview_snapshot_matches(projection, generation, size)
}

pub fn resolve_preview_surface_bounds(
    owning_pane: Option<PreviewSurfaceBounds>,
    previous: Option<PreviewSurfaceBounds>,
    content_inset: f64,
) -> Option<PreviewSurfaceBounds> {
    owning_pane
        .map(|bounds| bounds.inset_content_box(content_inset))
        .or(previous)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSurfaceProjection {
    pub id: PreviewViewId,
    pub generation: PreviewGeneration,
    pub url: String,
    pub read_root: Option<PathBuf>,
    pub bounds: PreviewSurfaceBounds,
    pub corners: crate::ui::primitives::CornerMask,
    pub background: PreviewSurfaceColor,
    pub presentation: PreviewSurfacePresentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewNativeCommand {
    RefreshSettledSnapshots,
    CommitExactOcclusion {
        id: PreviewViewId,
        generation: PreviewGeneration,
        size: PreviewSurfaceSize,
        epoch: PreviewSnapshotEpoch,
    },
    Navigate {
        id: PreviewViewId,
        generation: PreviewGeneration,
        url: String,
    },
    Back(PreviewViewId),
    Forward(PreviewViewId),
    Reload(PreviewViewId),
    Stop(PreviewViewId),
    Edit {
        id: PreviewViewId,
        action: PreviewEditCommand,
    },
    Remove(PreviewViewId),
    ClearWebsiteData,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewEditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewNativeEvent {
    LoadStarted {
        id: PreviewViewId,
        generation: PreviewGeneration,
        url: String,
    },
    LoadFinished {
        id: PreviewViewId,
        generation: PreviewGeneration,
        url: String,
        can_go_back: bool,
        can_go_forward: bool,
    },
    TitleChanged {
        id: PreviewViewId,
        generation: PreviewGeneration,
        title: String,
    },
    RelatedPopupCreated {
        opener_id: PreviewViewId,
        opener_generation: PreviewGeneration,
        id: PreviewViewId,
        generation: PreviewGeneration,
        url: String,
    },
    DownloadFinished {
        id: PreviewViewId,
        url: String,
        succeeded: bool,
    },
    SnapshotReady {
        id: PreviewViewId,
        generation: PreviewGeneration,
        size: PreviewSurfaceSize,
        epoch: PreviewSnapshotEpoch,
        png: Arc<[u8]>,
    },
    SnapshotSettleDue,
    SnapshotFramePresented {
        id: PreviewViewId,
        generation: PreviewGeneration,
        size: PreviewSurfaceSize,
        epoch: PreviewSnapshotEpoch,
    },
    Failed {
        id: PreviewViewId,
        generation: PreviewGeneration,
        message: String,
    },
    WebsiteDataCleared(Result<(), String>),
    ExternalOpenCompleted(Result<(), String>),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreviewLocation {
    Blank,
    Remote { url: String },
    Local { path: PathBuf, read_root: PathBuf },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewExternalTarget {
    Url(String),
    File(PathBuf),
}

impl PreviewExternalTarget {
    pub fn opens_in_default_browser(&self) -> bool {
        match self {
            Self::Url(_) => true,
            Self::File(path) => path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
                }),
        }
    }
}

impl PreviewLocation {
    pub const fn uses_native_surface(&self) -> bool {
        !matches!(self, Self::Blank)
    }

    pub fn display_location(&self) -> String {
        match self {
            Self::Blank => String::new(),
            Self::Remote { url } => url.clone(),
            Self::Local { path, .. } => path.display().to_string(),
        }
    }

    pub fn initial_title(&self) -> String {
        match self {
            Self::Blank => "New Preview".to_owned(),
            Self::Remote { url } => Url::parse(url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_else(|| "Preview".to_owned()),
            Self::Local { path, .. } => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Preview")
                .to_owned(),
        }
    }

    pub fn webview_url(&self) -> Result<String, PreviewLocationError> {
        match self {
            Self::Blank => Ok("about:blank".to_owned()),
            Self::Remote { url } => Ok(url.clone()),
            Self::Local { path, .. } => Url::from_file_path(path)
                .map(String::from)
                .map_err(|()| PreviewLocationError::InvalidLocalPath(path.clone())),
        }
    }

    pub fn external_target(&self) -> Option<PreviewExternalTarget> {
        match self {
            Self::Blank => None,
            Self::Remote { url } => Some(PreviewExternalTarget::Url(url.clone())),
            Self::Local { path, .. } => Some(PreviewExternalTarget::File(path.clone())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewNavigation {
    InApp(PreviewLocation),
    External(Url),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewLocationError {
    Empty,
    InvalidUrl,
    EmbeddedCredentials,
    UnsupportedScheme(String),
    MissingLocalResource(PathBuf),
    InvalidLocalPath(PathBuf),
    OutsideReadRoot { path: PathBuf, read_root: PathBuf },
    UnsupportedLocalResource(PathBuf),
}

impl std::fmt::Display for PreviewLocationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => formatter.write_str("enter a web address or supported local file"),
            Self::InvalidUrl => formatter.write_str("the Preview location is not valid"),
            Self::EmbeddedCredentials => {
                formatter.write_str("addresses containing embedded credentials are not allowed")
            }
            Self::UnsupportedScheme(scheme) => {
                write!(formatter, "the {scheme} scheme cannot open inside Preview")
            }
            Self::MissingLocalResource(path) => {
                write!(formatter, "{} does not exist", path.display())
            }
            Self::InvalidLocalPath(path) => {
                write!(
                    formatter,
                    "{} is not a valid local Preview path",
                    path.display()
                )
            }
            Self::OutsideReadRoot { path, read_root } => write!(
                formatter,
                "{} is outside the allowed Preview root {}",
                path.display(),
                read_root.display()
            ),
            Self::UnsupportedLocalResource(path) => write!(
                formatter,
                "{} is not a browser-renderable Preview resource",
                path.display()
            ),
        }
    }
}

impl std::error::Error for PreviewLocationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewLoadState {
    Deferred,
    Loading,
    Loaded,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewAddressCursor {
    Caret(usize),
    Selection { start: usize, end: usize },
}

impl Default for PreviewAddressCursor {
    fn default() -> Self {
        Self::Caret(0)
    }
}

impl PreviewAddressCursor {
    pub fn caret(self) -> usize {
        match self {
            Self::Caret(position) => position,
            Self::Selection { end, .. } => end,
        }
    }

    pub fn selection(self) -> Option<(usize, usize)> {
        match self {
            Self::Caret(_) => None,
            Self::Selection { start, end } if start != end => {
                Some((start.min(end), start.max(end)))
            }
            Self::Selection { start, .. } => Some((start, start)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PreviewViewState {
    pub id: PreviewViewId,
    pub generation: PreviewGeneration,
    pub title: String,
    pub address: String,
    pub address_cursor: PreviewAddressCursor,
    pub location: PreviewLocation,
    pub last_completed_location: Option<PreviewLocation>,
    pub load_state: PreviewLoadState,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    address_undo: Vec<PreviewAddressHistoryEntry>,
    address_redo: Vec<PreviewAddressHistoryEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreviewAddressHistoryEntry {
    address: String,
    cursor: PreviewAddressCursor,
}

const PREVIEW_ADDRESS_HISTORY_LIMIT: usize = 128;

impl PreviewViewState {
    pub fn new(location: PreviewLocation) -> Self {
        let address = location.display_location();
        let address_cursor =
            PreviewAddressCursor::Caret(iced::widget::text_input::Value::new(&address).len());
        Self {
            id: PreviewViewId::allocate(),
            generation: PreviewGeneration(1),
            title: location.initial_title(),
            address,
            address_cursor,
            location,
            last_completed_location: None,
            load_state: PreviewLoadState::Deferred,
            can_go_back: false,
            can_go_forward: false,
            address_undo: Vec::new(),
            address_redo: Vec::new(),
        }
    }

    pub fn restore(id: PreviewViewId, location: PreviewLocation, title: Option<String>) -> Self {
        PreviewViewId::reserve_after(id);
        let address = location.display_location();
        let address_cursor =
            PreviewAddressCursor::Caret(iced::widget::text_input::Value::new(&address).len());
        Self {
            id,
            generation: PreviewGeneration(1),
            title: title
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| location.initial_title()),
            address,
            address_cursor,
            last_completed_location: Some(location.clone()),
            location,
            load_state: PreviewLoadState::Deferred,
            can_go_back: false,
            can_go_forward: false,
            address_undo: Vec::new(),
            address_redo: Vec::new(),
        }
    }

    pub fn edit_address(&mut self, address: String) -> bool {
        if self.address == address {
            return false;
        }
        Self::push_address_history(
            &mut self.address_undo,
            PreviewAddressHistoryEntry {
                address: self.address.clone(),
                cursor: self.address_cursor,
            },
        );
        self.address = address;
        self.address_redo.clear();
        true
    }

    pub fn can_undo_address(&self) -> bool {
        !self.address_undo.is_empty()
    }

    pub fn can_redo_address(&self) -> bool {
        !self.address_redo.is_empty()
    }

    pub fn undo_address(&mut self) -> Option<usize> {
        let previous = self.address_undo.pop()?;
        Self::push_address_history(
            &mut self.address_redo,
            PreviewAddressHistoryEntry {
                address: self.address.clone(),
                cursor: self.address_cursor,
            },
        );
        self.address = previous.address;
        self.address_cursor = previous.cursor;
        Some(self.address_cursor.caret())
    }

    pub fn redo_address(&mut self) -> Option<usize> {
        let next = self.address_redo.pop()?;
        Self::push_address_history(
            &mut self.address_undo,
            PreviewAddressHistoryEntry {
                address: self.address.clone(),
                cursor: self.address_cursor,
            },
        );
        self.address = next.address;
        self.address_cursor = next.cursor;
        Some(self.address_cursor.caret())
    }

    fn replace_address_without_history(&mut self, address: String) {
        self.address = address;
        self.address_cursor =
            PreviewAddressCursor::Caret(iced::widget::text_input::Value::new(&self.address).len());
        self.address_undo.clear();
        self.address_redo.clear();
    }

    fn push_address_history(
        history: &mut Vec<PreviewAddressHistoryEntry>,
        entry: PreviewAddressHistoryEntry,
    ) {
        if history.last() == Some(&entry) {
            return;
        }
        if history.len() == PREVIEW_ADDRESS_HISTORY_LIMIT {
            history.remove(0);
        }
        history.push(entry);
    }

    pub fn begin_navigation(&mut self, location: PreviewLocation) -> PreviewGeneration {
        self.generation = self.generation.next();
        self.replace_address_without_history(location.display_location());
        self.location = location;
        self.load_state = PreviewLoadState::Loading;
        self.generation
    }

    pub fn begin_native_navigation(
        &mut self,
        generation: PreviewGeneration,
        location: PreviewLocation,
    ) -> bool {
        if generation != self.generation && generation != self.generation.next() {
            return false;
        }
        self.generation = generation;
        self.replace_address_without_history(location.display_location());
        self.location = location;
        self.load_state = PreviewLoadState::Loading;
        true
    }

    pub fn complete_navigation(
        &mut self,
        generation: PreviewGeneration,
        location: PreviewLocation,
        title: Option<String>,
        can_go_back: bool,
        can_go_forward: bool,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.title = title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| location.initial_title());
        self.replace_address_without_history(location.display_location());
        self.location = location.clone();
        self.last_completed_location = Some(location);
        self.can_go_back = can_go_back;
        self.can_go_forward = can_go_forward;
        self.load_state = PreviewLoadState::Loaded;
        true
    }

    pub fn fail_navigation(&mut self, generation: PreviewGeneration, message: String) -> bool {
        if generation != self.generation {
            return false;
        }
        self.load_state = PreviewLoadState::Failed(message);
        true
    }
}

#[derive(Default)]
pub struct PreviewRegistry {
    views: HashMap<PreviewViewId, PreviewViewState>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InspectorPreviewState {
    pub views: Vec<PreviewViewId>,
    pub active: Option<PreviewViewId>,
}

impl InspectorPreviewState {
    pub fn open(&mut self, id: PreviewViewId) {
        if !self.views.contains(&id) {
            self.views.push(id);
        }
        self.active = Some(id);
    }

    pub fn select(&mut self, id: PreviewViewId) -> bool {
        if self.views.contains(&id) {
            self.active = Some(id);
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, id: PreviewViewId) -> bool {
        let Some(index) = self.views.iter().position(|candidate| *candidate == id) else {
            return false;
        };
        self.views.remove(index);
        if self.active == Some(id) {
            self.active = self
                .views
                .get(index.min(self.views.len().saturating_sub(1)))
                .copied();
        }
        true
    }

    pub fn insert(&mut self, index: usize, id: PreviewViewId) {
        if let Some(existing) = self.views.iter().position(|candidate| *candidate == id) {
            self.views.remove(existing);
        }
        self.views.insert(index.min(self.views.len()), id);
        self.active = Some(id);
    }
}

impl PreviewRegistry {
    pub fn insert(&mut self, view: PreviewViewState) -> PreviewViewId {
        let id = view.id;
        self.views.insert(id, view);
        id
    }

    pub fn get(&self, id: PreviewViewId) -> Option<&PreviewViewState> {
        self.views.get(&id)
    }

    pub fn get_mut(&mut self, id: PreviewViewId) -> Option<&mut PreviewViewState> {
        self.views.get_mut(&id)
    }

    pub fn remove(&mut self, id: PreviewViewId) -> Option<PreviewViewState> {
        self.views.remove(&id)
    }

    pub fn find_local(&self, path: &Path) -> Option<PreviewViewId> {
        self.views.values().find_map(|view| match &view.location {
            PreviewLocation::Local { path: open, .. } if open == path => Some(view.id),
            PreviewLocation::Blank
            | PreviewLocation::Remote { .. }
            | PreviewLocation::Local { .. } => None,
        })
    }
}

pub fn markdown_target(input: &str) -> Result<PreviewExternalTarget, PreviewLocationError> {
    let url = Url::parse(input.trim()).map_err(|_| PreviewLocationError::InvalidUrl)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(PreviewLocationError::UnsupportedScheme(
            url.scheme().to_owned(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(PreviewLocationError::EmbeddedCredentials);
    }
    // Preserve the original anchor when opening documentation in the browser.
    Ok(PreviewExternalTarget::Url(url.into()))
}

pub fn resolve_remote_navigation(input: &str) -> Result<PreviewNavigation, PreviewLocationError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(PreviewLocationError::Empty);
    }
    let url = Url::parse(input).map_err(|_| PreviewLocationError::InvalidUrl)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(PreviewLocationError::EmbeddedCredentials);
    }
    match url.scheme() {
        "http" | "https" => Ok(PreviewNavigation::InApp(PreviewLocation::Remote {
            url: sanitize_remote_url(url)?.into(),
        })),
        "javascript" | "data" | "file" | "about" => Err(PreviewLocationError::UnsupportedScheme(
            url.scheme().to_owned(),
        )),
        _ => Ok(PreviewNavigation::External(url)),
    }
}

pub fn sanitize_remote_url(mut url: Url) -> Result<Url, PreviewLocationError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(PreviewLocationError::EmbeddedCredentials);
    }
    url.set_fragment(None);
    Ok(url)
}

pub fn resolve_local_preview(
    requested: &Path,
    read_root: &Path,
) -> Result<PreviewLocation, PreviewLocationError> {
    let read_root = read_root
        .canonicalize()
        .map_err(|_| PreviewLocationError::InvalidLocalPath(read_root.to_path_buf()))?;
    let mut path = requested
        .canonicalize()
        .map_err(|_| PreviewLocationError::MissingLocalResource(requested.to_path_buf()))?;
    if !path.starts_with(&read_root) {
        return Err(PreviewLocationError::OutsideReadRoot { path, read_root });
    }
    if path.is_dir() {
        path = ["index.html", "index.htm"]
            .into_iter()
            .map(|name| path.join(name))
            .find(|candidate| candidate.is_file())
            .ok_or_else(|| PreviewLocationError::UnsupportedLocalResource(path.clone()))?
            .canonicalize()
            .map_err(|_| PreviewLocationError::InvalidLocalPath(path.clone()))?;
    }
    if !path.starts_with(&read_root) {
        return Err(PreviewLocationError::OutsideReadRoot { path, read_root });
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(
        extension.as_str(),
        "html" | "htm" | "svg" | "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    ) {
        return Err(PreviewLocationError::UnsupportedLocalResource(path));
    }
    Ok(PreviewLocation::Local { path, read_root })
}

pub fn revalidate_persisted_location(
    location: &PreviewLocation,
    allowed_roots: &[PathBuf],
) -> Result<PreviewLocation, PreviewLocationError> {
    match location {
        PreviewLocation::Blank => Ok(PreviewLocation::Blank),
        PreviewLocation::Remote { url } => match resolve_remote_navigation(url)? {
            PreviewNavigation::InApp(location) => Ok(location),
            PreviewNavigation::External(url) => Err(PreviewLocationError::UnsupportedScheme(
                url.scheme().to_owned(),
            )),
        },
        PreviewLocation::Local { path, read_root } => {
            let canonical_root = read_root
                .canonicalize()
                .map_err(|_| PreviewLocationError::InvalidLocalPath(read_root.clone()))?;
            if !allowed_roots.iter().any(|allowed| {
                allowed
                    .canonicalize()
                    .ok()
                    .is_some_and(|allowed| canonical_root == allowed)
            }) {
                return Err(PreviewLocationError::OutsideReadRoot {
                    path: path.clone(),
                    read_root: canonical_root,
                });
            }
            resolve_local_preview(path, &canonical_root)
        }
    }
}

pub fn native_navigation_allowed(url: &str, read_root: Option<&Path>) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "http" | "https" => true,
        "about" => url.as_str() == "about:blank",
        "file" => {
            let Some(read_root) = read_root.and_then(|root| root.canonicalize().ok()) else {
                return false;
            };
            url.to_file_path()
                .ok()
                .and_then(|path| path.canonicalize().ok())
                .is_some_and(|path| path.starts_with(read_root))
        }
        _ => false,
    }
}

pub fn resolve_native_event_location(
    current: &PreviewLocation,
    url: &str,
) -> Option<PreviewLocation> {
    if url == "about:blank" {
        return (!matches!(current, PreviewLocation::Local { .. }))
            .then_some(PreviewLocation::Blank);
    }
    let parsed = Url::parse(url).ok()?;
    if parsed.scheme() == "file" {
        let path = parsed.to_file_path().ok()?;
        let PreviewLocation::Local { read_root, .. } = current else {
            return None;
        };
        return resolve_local_preview(&path, read_root).ok();
    }
    match resolve_remote_navigation(url).ok()? {
        PreviewNavigation::InApp(location) => Some(location),
        PreviewNavigation::External(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_navigation_rejects_credentials_and_active_content_schemes() {
        assert_eq!(
            resolve_remote_navigation("https://user:secret@example.com"),
            Err(PreviewLocationError::EmbeddedCredentials)
        );
        assert_eq!(
            resolve_remote_navigation("javascript:alert(1)"),
            Err(PreviewLocationError::UnsupportedScheme(
                "javascript".to_owned()
            ))
        );
        assert_eq!(
            resolve_remote_navigation("data:text/html,hello"),
            Err(PreviewLocationError::UnsupportedScheme("data".to_owned()))
        );
        assert!(matches!(
            resolve_remote_navigation("my-safe-app:open/item"),
            Ok(PreviewNavigation::External(_))
        ));
    }

    #[test]
    fn persisted_remote_locations_drop_fragments() {
        let PreviewNavigation::InApp(PreviewLocation::Remote { url }) =
            resolve_remote_navigation("https://example.com/a?b=1#token").unwrap()
        else {
            panic!("expected an in-app location");
        };
        assert_eq!(url, "https://example.com/a?b=1");
    }

    #[test]
    fn blank_previews_remain_iced_owned_until_navigation_begins() {
        assert!(!PreviewLocation::Blank.uses_native_surface());
        assert!(
            PreviewLocation::Remote {
                url: "https://example.com".to_owned(),
            }
            .uses_native_surface()
        );
    }

    #[test]
    fn external_targets_preserve_remote_urls_and_canonical_local_paths() {
        assert_eq!(PreviewLocation::Blank.external_target(), None);
        assert_eq!(
            PreviewLocation::Remote {
                url: "https://example.com/docs".to_owned(),
            }
            .external_target(),
            Some(PreviewExternalTarget::Url(
                "https://example.com/docs".to_owned()
            ))
        );

        let path = PathBuf::from("/tmp/preview fixture/index.html");
        assert_eq!(
            PreviewLocation::Local {
                path: path.clone(),
                read_root: PathBuf::from("/tmp/preview fixture"),
            }
            .external_target(),
            Some(PreviewExternalTarget::File(path))
        );

        assert!(
            PreviewExternalTarget::Url("https://example.com".to_owned()).opens_in_default_browser()
        );
        assert!(
            PreviewExternalTarget::File(PathBuf::from("/tmp/index.HTML"))
                .opens_in_default_browser()
        );
        assert!(
            !PreviewExternalTarget::File(PathBuf::from("/tmp/image.png"))
                .opens_in_default_browser()
        );
    }

    #[test]
    fn preview_address_cursor_normalizes_selection_and_preserves_caret() {
        assert_eq!(PreviewAddressCursor::Caret(7).caret(), 7);
        assert_eq!(PreviewAddressCursor::Caret(7).selection(), None);
        assert_eq!(
            PreviewAddressCursor::Selection { start: 9, end: 3 }.selection(),
            Some((3, 9))
        );
        assert_eq!(
            PreviewAddressCursor::Selection { start: 3, end: 9 }.caret(),
            9
        );
    }

    #[test]
    fn preview_address_history_undoes_and_redoes_exact_edits() {
        let mut view = PreviewViewState::new(PreviewLocation::Blank);
        view.address_cursor = PreviewAddressCursor::Caret(0);

        assert!(view.edit_address("https://example.com".to_owned()));
        view.address_cursor = PreviewAddressCursor::Caret(19);
        assert!(view.edit_address("https://example.com/docs".to_owned()));
        assert!(view.can_undo_address());
        assert!(!view.can_redo_address());

        assert_eq!(view.undo_address(), Some(19));
        assert_eq!(view.address, "https://example.com");
        assert!(view.can_redo_address());

        assert_eq!(view.redo_address(), Some(19));
        assert_eq!(view.address, "https://example.com/docs");

        view.begin_navigation(PreviewLocation::Remote {
            url: "https://example.com/final".to_owned(),
        });
        assert!(!view.can_undo_address());
        assert!(!view.can_redo_address());
    }

    #[test]
    fn local_occlusion_hides_only_its_exact_preview() {
        let first = PreviewViewId(41);
        let second = PreviewViewId(42);
        let occlusion = PreviewSurfaceOcclusion {
            global: false,
            local: HashSet::from([first]),
        };
        assert!(!occlusion.allows(first));
        assert!(occlusion.allows(second));
    }

    #[test]
    fn global_occlusion_hides_every_preview() {
        let occlusion = PreviewSurfaceOcclusion {
            global: true,
            local: HashSet::new(),
        };
        assert!(!occlusion.allows(PreviewViewId(51)));
        assert!(!occlusion.allows(PreviewViewId(52)));
    }

    #[test]
    fn frozen_frames_are_valid_only_for_the_exact_generation_and_size() {
        let projection = PreviewSurfaceProjection {
            id: PreviewViewId(61),
            generation: PreviewGeneration(7),
            url: "https://example.com".to_owned(),
            read_root: None,
            bounds: PreviewSurfaceBounds {
                x: 20.0,
                y: 30.0,
                width: 640.0,
                height: 480.0,
            },
            corners: crate::ui::primitives::CornerMask::NONE,
            background: PreviewSurfaceColor {
                red: 30,
                green: 32,
                blue: 48,
                alpha: 255,
            },
            presentation: PreviewSurfacePresentation::Live,
        };
        assert!(preview_snapshot_matches(
            &projection,
            PreviewGeneration(7),
            PreviewSurfaceSize {
                width: 640,
                height: 480,
            }
        ));
        assert!(!preview_snapshot_matches(
            &projection,
            PreviewGeneration(7),
            PreviewSurfaceSize {
                width: 320,
                height: 240,
            }
        ));
        assert!(!preview_snapshot_matches(
            &projection,
            PreviewGeneration(6),
            PreviewSurfaceSize {
                width: 640,
                height: 480,
            }
        ));
    }

    #[test]
    fn presentation_state_keeps_geometry_independent() {
        assert!(PreviewSurfacePresentation::Live.native_visible());
        assert!(!PreviewSurfacePresentation::Inactive.native_visible());
        assert!(!PreviewSurfacePresentation::Occluded.native_visible());
        assert!(PreviewSurfacePresentation::Occluded.snapshot_visible());
        assert!(!PreviewSurfacePresentation::Live.snapshot_visible());
        assert_eq!(
            preview_presentation_action(PreviewSurfacePresentation::Inactive, true, true),
            PreviewPresentationAction::Hide
        );
        assert_eq!(
            preview_presentation_action(PreviewSurfacePresentation::Live, true, false),
            PreviewPresentationAction::ShowLive
        );
        assert_eq!(
            preview_presentation_action(PreviewSurfacePresentation::Live, false, true),
            PreviewPresentationAction::PrepareExactSnapshot
        );
        assert_eq!(
            preview_presentation_action(PreviewSurfacePresentation::Occluded, true, false),
            PreviewPresentationAction::PrepareExactSnapshot
        );
        assert_eq!(
            preview_presentation_action(PreviewSurfacePresentation::Occluded, true, true),
            PreviewPresentationAction::PrepareExactSnapshot
        );
    }

    #[test]
    fn exact_occlusion_commit_rejects_stale_or_live_frames() {
        let mut projection = PreviewSurfaceProjection {
            id: PreviewViewId(62),
            generation: PreviewGeneration(9),
            url: "https://example.com".to_owned(),
            read_root: None,
            bounds: PreviewSurfaceBounds {
                x: 12.0,
                y: 24.0,
                width: 800.0,
                height: 600.0,
            },
            corners: crate::ui::primitives::CornerMask::NONE,
            background: PreviewSurfaceColor::default(),
            presentation: PreviewSurfacePresentation::Occluded,
        };
        let size = projection.bounds.logical_size();
        let epoch = PreviewSnapshotEpoch(4);
        let published = Some((projection.generation, projection.bounds, epoch));
        assert!(preview_occlusion_commit_matches(
            &projection,
            published,
            projection.generation,
            size,
            epoch,
        ));
        assert!(!preview_occlusion_commit_matches(
            &projection,
            published,
            PreviewGeneration(8),
            size,
            epoch,
        ));
        assert!(!preview_occlusion_commit_matches(
            &projection,
            published,
            projection.generation,
            PreviewSurfaceSize {
                width: 400,
                height: 300,
            },
            epoch,
        ));
        assert!(!preview_occlusion_commit_matches(
            &projection,
            published,
            projection.generation,
            size,
            PreviewSnapshotEpoch(3),
        ));
        projection.presentation = PreviewSurfacePresentation::Live;
        assert!(!preview_occlusion_commit_matches(
            &projection,
            published,
            projection.generation,
            size,
            epoch,
        ));
    }

    #[test]
    fn inactive_surface_is_pre_sized_to_its_current_owning_pane() {
        let current = PreviewSurfaceBounds {
            x: 300.0,
            y: 120.0,
            width: 720.0,
            height: 540.0,
        };
        let stale = PreviewSurfaceBounds {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        assert_eq!(
            resolve_preview_surface_bounds(Some(current), Some(stale), 1.0),
            Some(current.inset_content_box(1.0))
        );
        assert_eq!(
            resolve_preview_surface_bounds(None, Some(stale), 1.0),
            Some(stale)
        );
    }

    #[test]
    fn native_preview_bounds_stay_inside_the_parent_owned_content_box() {
        let bounds = PreviewSurfaceBounds {
            x: 40.0,
            y: 80.0,
            width: 640.0,
            height: 480.0,
        }
        .inset_content_box(1.0);
        assert_eq!(
            bounds,
            PreviewSurfaceBounds {
                x: 41.0,
                y: 81.0,
                width: 638.0,
                height: 478.0,
            }
        );

        let minimal = PreviewSurfaceBounds {
            x: 4.0,
            y: 8.0,
            width: 1.0,
            height: 1.0,
        }
        .inset_content_box(1.0);
        assert_eq!(minimal.width, 1.0);
        assert_eq!(minimal.height, 1.0);
    }

    #[test]
    fn local_navigation_resolves_indexes_and_rejects_symlink_escapes() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("index.html"), "ok").unwrap();
        std::fs::write(outside.path().join("secret.html"), "no").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            outside.path().join("secret.html"),
            root.path().join("escape.html"),
        )
        .unwrap();

        let PreviewLocation::Local { path, read_root } =
            resolve_local_preview(root.path(), root.path()).unwrap()
        else {
            panic!("expected a local location");
        };
        assert_eq!(path, root.path().join("index.html").canonicalize().unwrap());
        assert_eq!(read_root, root.path().canonicalize().unwrap());

        #[cfg(unix)]
        assert!(matches!(
            resolve_local_preview(&root.path().join("escape.html"), root.path()),
            Err(PreviewLocationError::OutsideReadRoot { .. })
        ));
    }

    #[test]
    fn stale_native_completions_are_rejected() {
        let location = PreviewLocation::Remote {
            url: "https://example.com".to_owned(),
        };
        let mut view = PreviewViewState::new(location.clone());
        let first = view.begin_navigation(location.clone());
        let second = view.begin_navigation(PreviewLocation::Remote {
            url: "https://example.org".to_owned(),
        });
        assert!(!view.complete_navigation(first, location, None, false, false));
        assert!(view.complete_navigation(
            second,
            PreviewLocation::Remote {
                url: "https://example.org".to_owned(),
            },
            Some("Example".to_owned()),
            true,
            false,
        ));
    }

    #[test]
    fn native_link_navigation_advances_generation_once() {
        let mut view = PreviewViewState::new(PreviewLocation::Remote {
            url: "https://example.com".to_owned(),
        });
        let native_generation = view.generation.next();
        assert!(view.begin_native_navigation(
            native_generation,
            PreviewLocation::Remote {
                url: "https://example.com/next".to_owned(),
            },
        ));
        assert_eq!(view.generation, native_generation);
        assert!(!view.begin_native_navigation(
            native_generation.next().next(),
            PreviewLocation::Remote {
                url: "https://example.com/stale".to_owned(),
            },
        ));
    }

    #[test]
    fn native_navigation_enforces_the_local_read_root() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let inside_path = root.path().join("page.html");
        let outside_path = outside.path().join("page.html");
        std::fs::write(&inside_path, "inside").unwrap();
        std::fs::write(&outside_path, "outside").unwrap();
        let inside_url = Url::from_file_path(&inside_path).unwrap().to_string();
        let outside_url = Url::from_file_path(&outside_path).unwrap().to_string();
        assert!(native_navigation_allowed(&inside_url, Some(root.path())));
        assert!(!native_navigation_allowed(&outside_url, Some(root.path())));
        assert!(!native_navigation_allowed("javascript:alert(1)", None));
    }

    #[test]
    fn local_preview_ignores_webkit_about_blank_staging_load() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("index.html");
        std::fs::write(&path, "<!doctype html><title>Local</title>").unwrap();
        let local = resolve_local_preview(&path, root.path()).unwrap();

        assert_eq!(resolve_native_event_location(&local, "about:blank"), None);
        assert_eq!(
            resolve_native_event_location(&PreviewLocation::Blank, "about:blank"),
            Some(PreviewLocation::Blank)
        );
        assert_eq!(
            resolve_native_event_location(&local, &local.webview_url().unwrap()),
            Some(local)
        );
    }

    #[test]
    fn iced_bounds_convert_once_into_appkit_coordinates() {
        let iced = PreviewSurfaceBounds {
            x: 40.0,
            y: 80.0,
            width: 640.0,
            height: 480.0,
        };
        assert_eq!(
            iced.appkit_frame(900.0, false),
            PreviewSurfaceBounds {
                x: 40.0,
                y: 340.0,
                width: 640.0,
                height: 480.0,
            }
        );
        assert_eq!(iced.appkit_frame(900.0, true), iced);
    }

    #[test]
    fn live_resize_covers_only_new_right_and_bottom_extents() {
        let exposure = preview_resize_exposure(
            PreviewSurfaceSize {
                width: 640,
                height: 480,
            },
            PreviewSurfaceSize {
                width: 700,
                height: 520,
            },
        );
        assert_eq!(
            exposure.right,
            Some(PreviewSurfaceBounds {
                x: 640.0,
                y: 0.0,
                width: 60.0,
                height: 520.0,
            })
        );
        assert_eq!(
            exposure.bottom,
            Some(PreviewSurfaceBounds {
                x: 0.0,
                y: 0.0,
                width: 640.0,
                height: 40.0,
            })
        );
    }

    #[test]
    fn live_resize_needs_no_cover_when_clipping_to_smaller_bounds() {
        assert_eq!(
            preview_resize_exposure(
                PreviewSurfaceSize {
                    width: 700,
                    height: 520,
                },
                PreviewSurfaceSize {
                    width: 640,
                    height: 480,
                },
            ),
            PreviewResizeExposure::default()
        );
    }

    #[test]
    fn duplicate_lookup_applies_only_to_canonical_local_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("page.html");
        std::fs::write(&path, "preview").unwrap();
        let location = resolve_local_preview(&path, root.path()).unwrap();
        let view = PreviewViewState::new(location);
        let id = view.id;
        let mut registry = PreviewRegistry::default();
        registry.insert(view);
        assert_eq!(registry.find_local(&path.canonicalize().unwrap()), Some(id));

        let remote = PreviewViewState::new(PreviewLocation::Remote {
            url: "https://example.com".to_owned(),
        });
        registry.insert(remote);
        assert_eq!(registry.find_local(&path.canonicalize().unwrap()), Some(id));
    }

    #[test]
    fn persisted_local_roots_must_match_an_explicit_allowed_root() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let path = root.path().join("page.html");
        std::fs::write(&path, "preview").unwrap();
        let location = resolve_local_preview(&path, root.path()).unwrap();
        assert!(revalidate_persisted_location(&location, &[root.path().to_path_buf()]).is_ok());
        assert!(matches!(
            revalidate_persisted_location(&location, &[other.path().to_path_buf()]),
            Err(PreviewLocationError::OutsideReadRoot { .. })
        ));
    }

    #[test]
    fn inspector_preview_order_moves_exact_identity_without_duplication() {
        let first = PreviewViewId(101);
        let second = PreviewViewId(102);
        let third = PreviewViewId(103);
        let mut previews = InspectorPreviewState::default();
        previews.open(first);
        previews.open(second);
        previews.open(third);
        previews.insert(0, third);
        assert_eq!(previews.views, vec![third, first, second]);
        assert_eq!(previews.active, Some(third));
        assert!(previews.remove(third));
        assert_eq!(previews.views, vec![first, second]);
        assert_eq!(previews.active, Some(first));
    }
}

#[cfg(test)]
#[test]
fn markdown_links_preserve_web_fragments_and_reject_other_targets() {
    let valid = "https://example.org/docs#usage";
    assert!(matches!(markdown_target(valid),Ok(PreviewExternalTarget::Url(url)) if url==valid));
    for item in [
        "file:///tmp/file",
        "data:text/plain,test",
        "custom:thing",
        "https://user@example.org/",
        "../outside",
    ] {
        assert!(markdown_target(item).is_err());
    }
}
