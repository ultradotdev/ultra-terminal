use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use iced::Task;
use iced_code_editor::{CommandHistory, Message as EditorMessage};

use crate::files::{
    DiskRevision, ExternalConflict, ExternalDecision, FileError, MarkdownPresentation, SaveOutcome,
};
use crate::language::{
    EffectiveLanguage, FrontMatter, LanguageId, LanguageRegistry, LanguageSelection,
    extract_front_matter,
};
use crate::ui::code_surface::{CodeSurface, CodeSurfaceConfig, SyntaxId};

fn read_editor_text(path: &Path) -> Result<String, FileError> {
    let bytes = crate::files::read_editor_bytes(path)?;
    if bytes.contains(&0) {
        return Err(FileError::Binary);
    }
    String::from_utf8(bytes).map_err(|_| FileError::UnsupportedEncoding)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
pub struct DocumentId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
pub struct EditorViewId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    Deleted,
    Present(DiskRevision),
}

#[derive(Clone)]
pub struct DiskCheck {
    id: DocumentId,
    path: PathBuf,
    sequence: u64,
}

impl DiskCheck {
    pub fn run(self) -> (Self, Option<DiskState>) {
        let state = match DiskRevision::from_path(&self.path) {
            Ok(revision) => Some(DiskState::Present(revision)),
            Err(FileError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                Some(DiskState::Deleted)
            }
            _ => None,
        };
        (self, state)
    }
}

fn atomic_save(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;
    let original = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.nlink() == 1 && !meta.permissions().readonly() => {
            Some(meta)
        }
        Ok(_) => {
            return Err(std::io::Error::other(
                "Cannot replace a linked, special or read-only file",
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut temp = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| std::io::Error::other("Missing parent directory"))?,
    )?;
    temp.write_all(content)?;
    if let Some(ref meta) = original {
        #[cfg(target_os = "macos")]
        {
            use std::os::fd::AsRawFd;
            use std::os::unix::fs::OpenOptionsExt;
            let source = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?;
            // SAFETY: both descriptors remain open for the call. Copy metadata
            // only; copying the old data or mtime would invalidate the save.
            let result = unsafe {
                libc::fcopyfile(
                    source.as_raw_fd(),
                    temp.as_file().as_raw_fd(),
                    std::ptr::null_mut(),
                    libc::COPYFILE_ACL | libc::COPYFILE_XATTR,
                )
            };
            if result != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        temp.as_file().set_permissions(meta.permissions())?;
    }
    temp.as_file().sync_all()?;
    if original.is_some() {
        temp.persist(path).map_err(|e| e.error)?;
    } else {
        temp.persist_noclobber(path).map_err(|e| e.error)?;
    }
    Ok(())
}

pub struct EditorDocument {
    pub id: DocumentId,
    pub path: PathBuf,
    content: String,
    revision: u64,
    history: CommandHistory,
    markdown_preview: crate::ui::markdown_preview::MarkdownPreview,
    front_matter: Option<FrontMatter>,
    language_selection: LanguageSelection,
    disk_revision: Option<DiskRevision>,
    draft: Option<crate::recovery::Draft>,
    check_sequence: u64,
    observed: Option<DiskState>,
    pub comparison: Option<std::sync::Arc<crate::git::GitDiff>>,
    acknowledged: Option<DiskState>,
    pub external_conflict: Option<ExternalConflict>,
    pub missing_on_disk: bool,
    pub save_error: Option<String>,
}

impl EditorDocument {
    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_modified(&self) -> bool {
        self.history.is_modified()
    }

    pub fn mark_saved(&self) {
        self.history.mark_saved();
    }

    pub fn file_name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Untitled")
    }

    pub fn effective_language(&self) -> EffectiveLanguage {
        LanguageRegistry::global().resolve(&self.path, &self.language_selection)
    }

    pub fn language_selection(&self) -> &LanguageSelection {
        &self.language_selection
    }

    pub fn language_override(&self) -> Option<LanguageSelection> {
        (!matches!(self.language_selection, LanguageSelection::AutoDetect))
            .then(|| self.language_selection.clone())
    }

    pub fn supports_markdown_preview(&self) -> bool {
        self.effective_language().supports_markdown_preview()
    }

    pub fn markdown_preview(&self) -> &crate::ui::markdown_preview::MarkdownPreview {
        &self.markdown_preview
    }

    pub fn front_matter(&self) -> Option<&FrontMatter> {
        self.front_matter.as_ref()
    }

    pub fn editor_syntax(&self) -> SyntaxId {
        let effective = self.effective_language();
        if effective.definition.id.0 == LanguageId::MARKDOWN && self.front_matter.is_some() {
            SyntaxId("ultra-md".to_owned())
        } else {
            SyntaxId(effective.definition.syntax)
        }
    }

    fn rebuild_markdown_projection(&mut self) {
        self.front_matter = extract_front_matter(&self.content);
        let body = self
            .front_matter
            .as_ref()
            .map_or(self.content.as_str(), |front_matter| {
                front_matter.body.as_str()
            });
        self.markdown_preview = crate::ui::markdown_preview::MarkdownPreview::parse(body);
    }
}

pub struct EditorViewState {
    pub id: EditorViewId,
    pub document: DocumentId,
    pub surface: CodeSurface,
    pub markdown_presentation: MarkdownPresentation,
    pub markdown_preview_scroll: f32,
    pub front_matter_expanded: bool,
    pub language_popover_open: bool,
    pub language_query: String,
    pub language_selected_index: usize,
    last_document_revision: u64,
}

impl EditorViewState {
    pub fn cursor_position(&self) -> (usize, usize) {
        self.surface.cursor_position()
    }

    pub fn viewport_scroll(&self) -> f32 {
        self.surface.viewport_scroll()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DocumentStoreError {
    UnknownDocument(DocumentId),
    UnknownView(EditorViewId),
}

#[derive(Default)]
pub struct DocumentStore {
    next_document_id: u64,
    documents: HashMap<DocumentId, EditorDocument>,
    documents_by_path: HashMap<PathBuf, DocumentId>,
}

#[derive(Default)]
pub struct EditorViewRegistry {
    next_view_id: u64,
    views: HashMap<EditorViewId, EditorViewState>,
}

pub struct Comparison {
    id: DocumentId,
    path: PathBuf,
    revision: u64,
    observed: Option<DiskState>,
    text: String,
}

#[derive(Clone)]
pub struct ComparisonResult {
    id: DocumentId,
    path: PathBuf,
    revision: u64,
    observed: Option<DiskState>,
    diff: Result<std::sync::Arc<crate::git::GitDiff>, String>,
}

impl Comparison {
    pub fn run(self) -> ComparisonResult {
        let diff = self
            .diff()
            .map(std::sync::Arc::new)
            .map_err(|e| e.to_string());
        ComparisonResult {
            id: self.id,
            path: self.path,
            revision: self.revision,
            observed: self.observed,
            diff,
        }
    }

    fn diff(&self) -> std::io::Result<crate::git::GitDiff> {
        use std::io::{Error, Write};
        let bytes =
            crate::files::read_editor_bytes(&self.path).map_err(|e| Error::other(e.to_string()))?;
        if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
            return Err(Error::other(
                "Disk version is too large or is not UTF-8 text",
            ));
        }
        let rev =
            DiskRevision::read(&self.path, &bytes).map_err(|e| Error::other(e.to_string()))?;
        if Some(DiskState::Present(rev)) != self.observed {
            return Err(Error::other(
                "Disk version changed again. Retry comparison.",
            ));
        }
        let mut disk = tempfile::NamedTempFile::new()?;
        let mut local = tempfile::NamedTempFile::new()?;
        disk.write_all(&bytes)?;
        local.write_all(self.text.as_bytes())?;
        let output = std::process::Command::new("/usr/bin/diff")
            .arg("-u")
            .arg(disk.path())
            .arg(local.path())
            .output()?;
        match output.status.code() {
            Some(0) => return Err(Error::other("The file contents are identical.")),
            Some(1) => (),
            _ => return Err(Error::other("Could not compare file versions.")),
        }
        if output.stdout.len() > 512 * 1024
            || output.stdout.iter().filter(|&&b| b == b'\n').count() > 2000
        {
            return Err(Error::other(
                "These changes are too large for inline comparison.",
            ));
        }
        Ok(crate::git::parse_diff_envelope(
            self.path.clone(),
            crate::git::DiffSource::Unstaged,
            &output.stdout,
        ))
    }
}

impl DocumentStore {
    pub fn open_path(&mut self, root: &Path, path: &Path) -> Result<DocumentId, FileError> {
        self.open_path_with_identity(root, path, None)
    }

    pub fn restore_path(
        &mut self,
        root: &Path,
        path: &Path,
        id: DocumentId,
    ) -> Result<DocumentId, FileError> {
        self.open_path_with_identity(root, path, Some(id))
    }

    fn open_path_with_identity(
        &mut self,
        root: &Path,
        path: &Path,
        restored_id: Option<DocumentId>,
    ) -> Result<DocumentId, FileError> {
        let root = root.canonicalize().map_err(FileError::Io)?;
        let path = path.canonicalize().map_err(FileError::Io)?;
        if !path.starts_with(&root) {
            return Err(FileError::OutsideRoot);
        }
        if let Some(id) = self.documents_by_path.get(&path) {
            return Ok(*id);
        }
        let content = read_editor_text(&path)?;
        let disk_revision = Some(DiskRevision::read(&path, content.as_bytes())?);
        Ok(match restored_id {
            Some(id) => self.restore_document_with_revision(id, path, content, disk_revision),
            None => self.open_document_with_revision(path, content, disk_revision),
        })
    }

    pub fn open_document(&mut self, path: PathBuf, content: String) -> DocumentId {
        self.open_document_with_revision(path, content, None)
    }

    fn open_document_with_revision(
        &mut self,
        path: PathBuf,
        content: String,
        disk_revision: Option<DiskRevision>,
    ) -> DocumentId {
        if let Some(id) = self.documents_by_path.get(&path) {
            return *id;
        }

        let id = DocumentId(self.next_document_id);
        self.next_document_id = self.next_document_id.saturating_add(1);
        self.insert_document(id, path, content, disk_revision)
    }

    fn restore_document_with_revision(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        content: String,
        disk_revision: Option<DiskRevision>,
    ) -> DocumentId {
        if let Some(existing) = self.documents_by_path.get(&path) {
            return *existing;
        }
        if self.documents.contains_key(&id) {
            return self.open_document_with_revision(path, content, disk_revision);
        }
        self.next_document_id = self.next_document_id.max(id.0.saturating_add(1));
        self.insert_document(id, path, content, disk_revision)
    }

    fn insert_document(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        content: String,
        disk_revision: Option<DiskRevision>,
    ) -> DocumentId {
        let history = CommandHistory::new(100);
        history.mark_saved();
        let front_matter = extract_front_matter(&content);
        let markdown_body = front_matter
            .as_ref()
            .map_or(content.as_str(), |front_matter| front_matter.body.as_str());
        let markdown_preview = crate::ui::markdown_preview::MarkdownPreview::parse(markdown_body);
        self.documents.insert(
            id,
            EditorDocument {
                id,
                path: path.clone(),
                content,
                revision: 0,
                history,
                markdown_preview,
                front_matter,
                language_selection: LanguageSelection::AutoDetect,
                disk_revision,
                draft: None,
                check_sequence: 0,
                observed: None,
                comparison: None,
                acknowledged: None,
                external_conflict: None,
                missing_on_disk: false,
                save_error: None,
            },
        );
        self.documents_by_path.insert(path, id);
        id
    }

    pub fn document_for_path(&self, path: &Path) -> Option<DocumentId> {
        self.documents_by_path.get(path).copied()
    }

    pub fn document(&self, id: DocumentId) -> Option<&EditorDocument> {
        self.documents.get(&id)
    }

    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut EditorDocument> {
        self.documents.get_mut(&id)
    }

    pub fn set_language_selection(
        &mut self,
        id: DocumentId,
        selection: LanguageSelection,
    ) -> Result<EffectiveLanguage, DocumentStoreError> {
        let Some(document) = self.documents.get_mut(&id) else {
            return Err(DocumentStoreError::UnknownDocument(id));
        };
        document.language_selection = selection;
        Ok(document.effective_language())
    }

    pub fn checkpoint(&mut self, config: Option<&Path>) -> std::io::Result<()> {
        for doc in self.documents.values_mut() {
            if let Some(config) = config.filter(|_| doc.is_modified()) {
                crate::recovery::Draft::checkpoint(
                    &mut doc.draft,
                    config,
                    &doc.path,
                    doc.revision,
                    &doc.content,
                )?;
            } else {
                doc.draft = None;
            }
        }
        Ok(())
    }

    pub fn has_modified(&self) -> bool {
        self.documents.values().any(EditorDocument::is_modified)
    }

    pub fn has_modified_outside(&self, root: &Path) -> bool {
        self.documents
            .values()
            .any(|document| document.is_modified() && !document.path.starts_with(root))
    }

    pub fn modified_paths_under(&self, root: &Path) -> Vec<PathBuf> {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        self.documents
            .values()
            .filter(|document| document.is_modified() && document.path.starts_with(&root))
            .map(|document| document.path.clone())
            .collect()
    }

    pub fn save_modified_under(&mut self, root: &Path) -> Result<(), String> {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let ids = self
            .documents
            .values()
            .filter(|document| document.is_modified() && document.path.starts_with(&root))
            .map(|document| document.id)
            .collect::<Vec<_>>();
        for id in ids {
            match self.save(id, false) {
                SaveOutcome::Saved => {}
                SaveOutcome::NeedsOverwrite => {
                    return Err("A modified document also changed on disk".to_owned());
                }
                SaveOutcome::Failed(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn save_modified(&mut self, outside_root: Option<&Path>) -> Result<(), String> {
        let ids = self
            .documents
            .values()
            .filter(|document| {
                document.is_modified()
                    && outside_root.is_none_or(|root| !document.path.starts_with(root))
            })
            .map(|document| document.id)
            .collect::<Vec<_>>();
        for id in ids {
            match self.save(id, false) {
                SaveOutcome::Saved => {}
                SaveOutcome::NeedsOverwrite => {
                    return Err("A modified document also changed on disk".to_owned());
                }
                SaveOutcome::Failed(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn save_documents(&mut self, ids: &[DocumentId]) -> Result<(), String> {
        for id in ids {
            match self.save(*id, false) {
                SaveOutcome::Saved => {}
                SaveOutcome::NeedsOverwrite => {
                    return Err("A modified document also changed on disk".to_owned());
                }
                SaveOutcome::Failed(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn discard_documents(
        &mut self,
        views: &mut EditorViewRegistry,
        ids: &[DocumentId],
    ) -> Vec<EditorViewId> {
        let view_ids = views.view_ids_for_documents(ids);
        for view_id in &view_ids {
            views.close_view(*view_id);
        }
        for document_id in ids {
            if let Some(document) = self.documents.remove(document_id) {
                self.documents_by_path.remove(&document.path);
            }
        }
        view_ids
    }

    pub fn save(&mut self, id: DocumentId, overwrite: bool) -> SaveOutcome {
        let Some(document) = self.documents.get_mut(&id) else {
            return SaveOutcome::Failed("Document is no longer available".to_owned());
        };
        if !overwrite
            && document.disk_revision.is_some()
            && !document.path.exists()
            && document.acknowledged != Some(DiskState::Deleted)
        {
            return SaveOutcome::NeedsOverwrite;
        }
        if !overwrite
            && document.path.exists()
            && let Some(saved_revision) = document.disk_revision
        {
            match DiskRevision::from_path(&document.path) {
                Ok(current) if current != saved_revision => return SaveOutcome::NeedsOverwrite,
                Ok(_) => {}
                Err(error) => return SaveOutcome::Failed(error.to_string()),
            }
        }
        match atomic_save(&document.path, document.content.as_bytes()) {
            Ok(()) => match DiskRevision::read(&document.path, document.content.as_bytes()) {
                Ok(revision) => {
                    document.disk_revision = Some(revision);
                    document.check_sequence += 1;
                    document.acknowledged = None;
                    document.observed = None;
                    document.draft = None;
                    document.comparison = None;
                    document.history.mark_saved();
                    document.external_conflict = None;
                    document.missing_on_disk = false;
                    document.save_error = None;
                    SaveOutcome::Saved
                }
                Err(error) => SaveOutcome::Failed(error.to_string()),
            },
            Err(error) => {
                let message = error.to_string();
                document.save_error = Some(message.clone());
                SaveOutcome::Failed(message)
            }
        }
    }

    pub fn open_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.documents_by_path.keys()
    }

    pub fn disk_checks(&mut self, batch: &crate::files::FileChangeBatch) -> Vec<DiskCheck> {
        let all = batch.requires_full_refresh();
        self.documents
            .values_mut()
            .filter_map(|doc| {
                if !all
                    && !batch
                        .paths
                        .iter()
                        .any(|path| path == &doc.path || Some(path.as_path()) == doc.path.parent())
                {
                    return None;
                }
                doc.check_sequence += 1;
                Some(DiskCheck {
                    id: doc.id,
                    path: doc.path.clone(),
                    sequence: doc.check_sequence,
                })
            })
            .collect()
    }

    pub fn apply_disk_checks(&mut self, results: Vec<(DiskCheck, Option<DiskState>)>) {
        for (check, state) in results {
            let (Some(doc), Some(state)) = (self.documents.get_mut(&check.id), state) else {
                continue;
            };
            if doc.path != check.path || doc.check_sequence != check.sequence {
                continue;
            }
            if doc.observed != Some(state) {
                doc.comparison = None;
            }
            doc.observed = Some(state);
            doc.missing_on_disk = state == DiskState::Deleted;
            doc.external_conflict = if doc.acknowledged == Some(state) {
                None
            } else {
                doc.acknowledged = None;
                match state {
                    DiskState::Deleted => Some(ExternalConflict::Deleted),
                    DiskState::Present(current)
                        if doc.disk_revision.is_some_and(|saved| saved != current) =>
                    {
                        Some(ExternalConflict::Modified)
                    }
                    _ => None,
                }
            };
        }
    }

    #[cfg(test)]
    fn detect_external_changes(&mut self) {
        let checks = self.disk_checks(&crate::files::FileChangeBatch {
            paths: vec![],
            overflowed: true,
        });
        self.apply_disk_checks(checks.into_iter().map(DiskCheck::run).collect());
    }

    pub fn apply_file_operation(
        &mut self,
        result: &crate::files::FileOperationResult,
    ) -> Vec<DocumentId> {
        let mut affected_documents = Vec::new();
        match result {
            crate::files::FileOperationResult::Created(_) => {}
            crate::files::FileOperationResult::Renamed { from, to } => {
                for document in self.documents.values_mut() {
                    let Some(new_path) = crate::files::path_after_rename(&document.path, from, to)
                    else {
                        continue;
                    };
                    self.documents_by_path.remove(&document.path);
                    self.documents_by_path.insert(new_path.clone(), document.id);
                    // Keep the original revision so external edits still require confirmation.
                    document.path = new_path;
                    affected_documents.push(document.id);
                }
            }
            crate::files::FileOperationResult::Deleted(path) => {
                for document in self
                    .documents
                    .values_mut()
                    .filter(|document| document.path == *path || document.path.starts_with(path))
                {
                    document.check_sequence += 1;
                    document.comparison = None;
                    document.observed = Some(DiskState::Deleted);
                    document.missing_on_disk = true;
                    document.external_conflict = Some(ExternalConflict::Deleted);
                    affected_documents.push(document.id);
                }
            }
        }
        affected_documents
    }

    pub fn discard_under(
        &mut self,
        views: &mut EditorViewRegistry,
        root: &Path,
    ) -> Vec<EditorViewId> {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let document_ids = self
            .documents
            .values()
            .filter(|document| document.path.starts_with(&root))
            .map(|document| document.id)
            .collect::<Vec<_>>();
        let view_ids = views.view_ids_for_documents(&document_ids);
        for view_id in &view_ids {
            views.close_view(*view_id);
        }
        for document_id in document_ids {
            if let Some(document) = self.documents.remove(&document_id) {
                self.documents_by_path.remove(&document.path);
            }
        }
        view_ids
    }

    pub fn compare_request(&mut self, id: DocumentId) -> Option<Comparison> {
        let doc = self.documents.get_mut(&id)?;
        if doc.comparison.take().is_some()
            || doc.external_conflict != Some(ExternalConflict::Modified)
        {
            return None;
        }
        Some(Comparison {
            id,
            path: doc.path.clone(),
            revision: doc.revision,
            observed: doc.observed,
            text: doc.content.clone(),
        })
    }

    pub fn apply_comparison(&mut self, result: &ComparisonResult) -> Result<(), String> {
        if let Some(doc) = self.documents.get_mut(&result.id)
            && doc.revision == result.revision
            && doc.observed == result.observed
            && doc.path == result.path
            && doc.external_conflict == Some(ExternalConflict::Modified)
        {
            doc.comparison = Some(result.diff.clone()?);
        }
        Ok(())
    }

    pub fn resolve_external(
        &mut self,
        views: &mut EditorViewRegistry,
        id: DocumentId,
        decision: ExternalDecision,
    ) -> Result<(), FileError> {
        let Some(document) = self.documents.get_mut(&id) else {
            return Ok(());
        };
        document.comparison = None;
        match decision {
            ExternalDecision::KeepLocal => {
                document.acknowledged = document.observed;
                document.external_conflict = None;
                Ok(())
            }
            ExternalDecision::ReloadDisk => {
                let content = read_editor_text(&document.path)?;
                let revision = DiskRevision::read(&document.path, content.as_bytes())?;
                document.check_sequence += 1;
                document.acknowledged = None;
                document.observed = None;
                document.draft = None;
                document.disk_revision = Some(revision);
                document.external_conflict = None;
                document.missing_on_disk = false;
                views
                    .synchronize_document(self, id, content, true)
                    .map_err(|_| FileError::Io(std::io::Error::other("document reload failed")))
            }
        }
    }
}

impl EditorViewRegistry {
    pub fn open_view(
        &mut self,
        documents: &DocumentStore,
        document: DocumentId,
        config: CodeSurfaceConfig,
    ) -> Result<EditorViewId, DocumentStoreError> {
        let Some(document_state) = documents.documents.get(&document) else {
            return Err(DocumentStoreError::UnknownDocument(document));
        };
        let id = EditorViewId(self.next_view_id);
        self.next_view_id = self.next_view_id.saturating_add(1);
        self.views.insert(
            id,
            EditorViewState {
                id,
                document,
                surface: CodeSurface::new_with_history(
                    &document_state.content,
                    config,
                    document_state.history.clone(),
                ),
                markdown_presentation: MarkdownPresentation::Raw,
                markdown_preview_scroll: 0.0,
                front_matter_expanded: false,
                language_popover_open: false,
                language_query: String::new(),
                language_selected_index: 0,
                last_document_revision: document_state.revision,
            },
        );
        Ok(id)
    }

    pub fn restore_view(
        &mut self,
        documents: &DocumentStore,
        id: EditorViewId,
        document: DocumentId,
        config: CodeSurfaceConfig,
        cursor: (usize, usize),
        viewport_scroll: f32,
        markdown_presentation: MarkdownPresentation,
        markdown_preview_scroll: f32,
    ) -> Result<EditorViewId, DocumentStoreError> {
        let Some(document_state) = documents.documents.get(&document) else {
            return Err(DocumentStoreError::UnknownDocument(document));
        };
        if self.views.contains_key(&id) {
            return Err(DocumentStoreError::UnknownView(id));
        }
        let mut surface = CodeSurface::new_with_history(
            &document_state.content,
            config,
            document_state.history.clone(),
        );
        surface.restore_view_state(cursor.0, cursor.1, viewport_scroll);
        self.next_view_id = self.next_view_id.max(id.0.saturating_add(1));
        self.views.insert(
            id,
            EditorViewState {
                id,
                document,
                surface,
                markdown_presentation,
                markdown_preview_scroll: markdown_preview_scroll.clamp(0.0, 1.0),
                front_matter_expanded: false,
                language_popover_open: false,
                language_query: String::new(),
                language_selected_index: 0,
                last_document_revision: document_state.revision,
            },
        );
        Ok(id)
    }

    pub fn view(&self, id: EditorViewId) -> Option<&EditorViewState> {
        self.views.get(&id)
    }

    pub fn view_mut(&mut self, id: EditorViewId) -> Option<&mut EditorViewState> {
        self.views.get_mut(&id)
    }

    pub fn close_view(&mut self, id: EditorViewId) -> Option<EditorViewState> {
        self.views.remove(&id)
    }

    pub fn contains(&self, id: EditorViewId) -> bool {
        self.views.contains_key(&id)
    }

    pub fn has_other_view(&self, id: EditorViewId) -> bool {
        self.view(id).is_some_and(|current| {
            self.views
                .values()
                .any(|view| view.id != id && view.document == current.document)
        })
    }

    pub fn view_ids_for_documents(&self, document_ids: &[DocumentId]) -> Vec<EditorViewId> {
        self.views
            .values()
            .filter(|view| document_ids.contains(&view.document))
            .map(|view| view.id)
            .collect()
    }

    pub fn set_annotations_for_paths(
        &mut self,
        documents: &DocumentStore,
        annotations: &HashMap<PathBuf, Vec<crate::ui::code_surface::CodeAnnotation>>,
    ) {
        for view in self.views.values_mut() {
            let path = documents
                .document(view.document)
                .map(|document| &document.path);
            view.surface.set_annotations(
                path.and_then(|path| annotations.get(path))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    }

    pub fn set_wrap_enabled(&mut self, enabled: bool) {
        for view in self.views.values_mut() {
            view.surface.set_wrap_enabled(enabled);
        }
    }

    pub fn set_document_syntax(&mut self, document: DocumentId, syntax: SyntaxId) {
        for view in self
            .views
            .values_mut()
            .filter(|view| view.document == document)
        {
            view.surface.set_syntax(syntax.clone());
        }
    }

    pub fn leave_markdown_preview(&mut self, document: DocumentId) {
        for view in self
            .views
            .values_mut()
            .filter(|view| view.document == document)
        {
            view.markdown_presentation = MarkdownPresentation::Raw;
            view.front_matter_expanded = false;
        }
    }

    pub fn refresh_theme(&mut self) {
        for view in self.views.values_mut() {
            view.surface.refresh_theme();
        }
    }

    pub fn refresh_font(&mut self) {
        for view in self.views.values_mut() {
            view.surface.refresh_font();
        }
    }

    pub fn document_id(&self, id: EditorViewId) -> Option<DocumentId> {
        self.views.get(&id).map(|view| view.document)
    }

    pub fn update_view(
        &mut self,
        documents: &mut DocumentStore,
        id: EditorViewId,
        message: &EditorMessage,
    ) -> Result<Task<EditorMessage>, DocumentStoreError> {
        let Some(view) = self.views.get_mut(&id) else {
            return Err(DocumentStoreError::UnknownView(id));
        };
        let document_id = view.document;
        let task = view.surface.update(message);
        // Layout and scroll events only change this view. Avoid copying the
        // entire buffer and synchronizing sibling views on every resize.
        if matches!(
            message,
            EditorMessage::ViewportSized(_)
                | EditorMessage::Scrolled(_)
                | EditorMessage::HorizontalScrolled(_)
        ) {
            return Ok(task);
        }
        let updated_content = view.surface.content();

        let Some(document) = documents.documents.get_mut(&document_id) else {
            return Err(DocumentStoreError::UnknownDocument(document_id));
        };
        if document.draft.is_some() && !document.is_modified() {
            document.draft = None;
        }
        if document.content != updated_content {
            document.comparison = None;
            document.content = updated_content;
            document.revision = document.revision.wrapping_add(1);
            document.rebuild_markdown_projection();
        }
        let revision = document.revision;
        let content = document.content.clone();
        let syntax = document.editor_syntax();

        for candidate in self
            .views
            .values_mut()
            .filter(|candidate| candidate.document == document_id)
        {
            if candidate.id != id && candidate.last_document_revision != revision {
                candidate.surface.sync_document_content(&content);
            }
            candidate.surface.set_syntax(syntax.clone());
            candidate.last_document_revision = revision;
        }

        Ok(task)
    }

    pub fn synchronize_document(
        &mut self,
        documents: &mut DocumentStore,
        id: DocumentId,
        content: String,
        mark_saved: bool,
    ) -> Result<(), DocumentStoreError> {
        let Some(document) = documents.documents.get_mut(&id) else {
            return Err(DocumentStoreError::UnknownDocument(id));
        };
        if document.content != content {
            document.content = content;
            document.revision = document.revision.wrapping_add(1);
            document.rebuild_markdown_projection();
        }
        if mark_saved {
            document.history.mark_saved();
        }
        let revision = document.revision;
        let content = document.content.clone();
        let syntax = document.editor_syntax();
        for view in self.views.values_mut().filter(|view| view.document == id) {
            view.surface.sync_document_content(&content);
            view.surface.set_syntax(syntax.clone());
            view.last_document_revision = revision;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::code_surface::CodeSurfaceConfig;

    #[test]
    fn one_document_supports_independent_editor_views() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_document(PathBuf::from("/project/shared.rs"), "abc".into());
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();

        let _ = views
            .update_view(&mut store, first, &EditorMessage::GotoPosition(0, 1))
            .unwrap();
        let _ = views
            .update_view(&mut store, first, &EditorMessage::Paste("X".into()))
            .unwrap();

        assert_eq!(store.document(document).unwrap().content(), "aXbc");
        assert_eq!(views.view(first).unwrap().surface.content(), "aXbc");
        assert_eq!(views.view(second).unwrap().surface.content(), "aXbc");
        assert_eq!(views.view(first).unwrap().cursor_position(), (0, 2));
        assert_eq!(views.view(second).unwrap().cursor_position(), (0, 0));
    }

    #[test]
    fn language_selection_is_shared_by_document_without_dirtying_content() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_document(
            PathBuf::from("/project/shared.notes"),
            "# Shared Markdown".into(),
        );
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();

        let effective = store
            .set_language_selection(
                document,
                LanguageSelection::Explicit(LanguageId::new(LanguageId::MARKDOWN)),
            )
            .unwrap();
        views.set_document_syntax(document, SyntaxId(effective.definition.syntax.clone()));

        let document_state = store.document(document).unwrap();
        assert!(document_state.supports_markdown_preview());
        assert_eq!(views.document_id(first), Some(document));
        assert_eq!(views.document_id(second), Some(document));
        assert!(!document_state.is_modified());
        assert!(!views.view(first).unwrap().front_matter_expanded);
        assert!(!views.view(second).unwrap().front_matter_expanded);
    }

    #[test]
    fn markdown_projection_excludes_exact_leading_front_matter() {
        let content = "---\ntitle: Hello\n# comment retained\n---\n# Visible body\n";
        let store = {
            let mut store = DocumentStore::default();
            let document = store.open_document(PathBuf::from("/project/README.md"), content.into());
            (store, document)
        };
        let document = store.0.document(store.1).unwrap();
        let front_matter = document.front_matter().unwrap();
        assert_eq!(
            front_matter.source,
            "---\ntitle: Hello\n# comment retained\n---\n"
        );
        assert_eq!(front_matter.body, "# Visible body\n");
        assert!(document.supports_markdown_preview());
    }

    #[test]
    fn leaving_markdown_mode_returns_every_shared_view_to_source() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_document(PathBuf::from("/project/README.md"), "# Body".into());
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        views.view_mut(first).unwrap().markdown_presentation = MarkdownPresentation::Preview;
        views.view_mut(second).unwrap().markdown_presentation = MarkdownPresentation::Preview;

        let effective = store
            .set_language_selection(document, LanguageSelection::PlainText)
            .unwrap();
        assert!(!effective.supports_markdown_preview());
        views.leave_markdown_preview(document);

        assert_eq!(
            views.view(first).unwrap().markdown_presentation,
            MarkdownPresentation::Raw
        );
        assert_eq!(
            views.view(second).unwrap().markdown_presentation,
            MarkdownPresentation::Raw
        );
        assert!(!store.document(document).unwrap().is_modified());
    }

    #[test]
    fn repeated_typing_advances_only_the_originating_view_cursor() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_document(PathBuf::from("/project/shared.rs"), String::new());
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        views.view_mut(first).unwrap().surface.gain_focus();

        for character in "forward".chars() {
            views.view_mut(first).unwrap().surface.gain_focus();
            let _ = views
                .update_view(&mut store, first, &EditorMessage::CharacterInput(character))
                .unwrap();
        }

        assert_eq!(store.document(document).unwrap().content(), "forward");
        assert_eq!(views.view(first).unwrap().cursor_position(), (0, 7));
        assert_eq!(views.view(second).unwrap().cursor_position(), (0, 0));
    }

    #[test]
    fn a_new_document_view_starts_at_its_own_origin() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let first_document = store.open_document(
            PathBuf::from("/project/first.rs"),
            "zero\none\ntwo\nthree".into(),
        );
        let second_document =
            store.open_document(PathBuf::from("/project/second.rs"), "fresh".into());
        let first = views
            .open_view(&store, first_document, CodeSurfaceConfig::default())
            .unwrap();
        let _ = views
            .update_view(&mut store, first, &EditorMessage::GotoPosition(3, 2))
            .unwrap();

        let second = views
            .open_view(&store, second_document, CodeSurfaceConfig::default())
            .unwrap();

        assert_eq!(views.view(first).unwrap().cursor_position(), (3, 2));
        assert_eq!(views.view(second).unwrap().cursor_position(), (0, 0));
    }

    #[test]
    fn shared_history_can_be_undone_from_another_view() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_document(PathBuf::from("/project/shared.rs"), "abc".into());
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();

        let _ = views
            .update_view(&mut store, first, &EditorMessage::GotoPosition(0, 3))
            .unwrap();
        let _ = views
            .update_view(&mut store, first, &EditorMessage::Paste("!".into()))
            .unwrap();
        assert!(store.document(document).unwrap().is_modified());
        let _ = views
            .update_view(&mut store, first, &EditorMessage::GotoPosition(0, 1))
            .unwrap();

        let _ = views
            .update_view(&mut store, second, &EditorMessage::Undo)
            .unwrap();

        assert_eq!(store.document(document).unwrap().content(), "abc");
        assert_eq!(views.view(first).unwrap().surface.content(), "abc");
        assert_eq!(views.view(second).unwrap().surface.content(), "abc");
        assert_eq!(views.view(first).unwrap().cursor_position(), (0, 1));
        assert_eq!(views.view(second).unwrap().cursor_position(), (0, 3));
    }

    #[test]
    fn synchronizing_content_clamps_but_does_not_reset_view_positions() {
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_document(
            PathBuf::from("/project/shared.rs"),
            "first\nsecond\nthird".into(),
        );
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let _ = views
            .update_view(&mut store, first, &EditorMessage::GotoPosition(1, 2))
            .unwrap();
        let _ = views
            .update_view(&mut store, second, &EditorMessage::GotoPosition(2, 3))
            .unwrap();

        views
            .synchronize_document(&mut store, document, "changed\nstill here".into(), false)
            .unwrap();

        assert_eq!(views.view(first).unwrap().cursor_position(), (1, 2));
        assert_eq!(views.view(second).unwrap().cursor_position(), (1, 3));
    }

    #[test]
    fn disk_conflicts_are_resolved_for_the_shared_document_and_all_views() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("shared.md");
        fs::write(&path, "disk one").unwrap();
        let canonical = path.canonicalize().unwrap();
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_path(root.path(), &canonical).unwrap();
        let first = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();
        let second = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();

        let _ = views
            .update_view(&mut store, first, &EditorMessage::GotoPosition(0, 8))
            .unwrap();
        let _ = views
            .update_view(&mut store, first, &EditorMessage::Paste(" local".into()))
            .unwrap();
        fs::write(&canonical, "disk two changed").unwrap();
        store.detect_external_changes();

        assert_eq!(
            store.document(document).unwrap().external_conflict,
            Some(ExternalConflict::Modified)
        );
        assert!(matches!(
            store.save(document, false),
            SaveOutcome::NeedsOverwrite
        ));

        store
            .resolve_external(&mut views, document, ExternalDecision::ReloadDisk)
            .unwrap();

        assert_eq!(
            store.document(document).unwrap().content(),
            "disk two changed"
        );
        assert_eq!(
            views.view(first).unwrap().surface.content(),
            "disk two changed"
        );
        assert_eq!(
            views.view(second).unwrap().surface.content(),
            "disk two changed"
        );
        assert!(!store.document(document).unwrap().is_modified());
    }

    #[test]
    fn file_operations_update_shared_document_identity_without_copying_views() {
        let root = tempfile::tempdir().unwrap();
        let original_dir = root.path().join("original");
        let renamed_dir = root.path().join("renamed");
        fs::create_dir(&original_dir).unwrap();
        let original_path = original_dir.join("file.rs");
        fs::write(&original_path, "fn main() {}").unwrap();
        let original_dir = original_dir.canonicalize().unwrap();
        let original_path = original_path.canonicalize().unwrap();
        let mut store = DocumentStore::default();
        let mut views = EditorViewRegistry::default();
        let document = store.open_path(root.path(), &original_path).unwrap();
        let view = views
            .open_view(&store, document, CodeSurfaceConfig::default())
            .unwrap();

        fs::rename(&original_dir, &renamed_dir).unwrap();
        let renamed_dir = renamed_dir.canonicalize().unwrap();
        store.apply_file_operation(&crate::files::FileOperationResult::Renamed {
            from: original_dir,
            to: renamed_dir.clone(),
        });
        let renamed_path = renamed_dir.join("file.rs");

        assert_eq!(store.document(document).unwrap().path, renamed_path);
        assert_eq!(views.document_id(view), Some(document));

        store.apply_file_operation(&crate::files::FileOperationResult::Deleted(renamed_dir));
        let document = store.document(document).unwrap();
        assert!(document.missing_on_disk);
        assert_eq!(document.external_conflict, Some(ExternalConflict::Deleted));
    }

    #[test]
    fn renamed_file_can_save_edits_and_still_detect_external_changes() {
        for external in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("before.txt");
            fs::write(&path, "text").unwrap();
            let mut store = DocumentStore::default();
            let id = store.open_path(root.path(), &path).unwrap();
            let mut views = EditorViewRegistry::default();
            let view = views
                .open_view(&store, id, CodeSurfaceConfig::default())
                .unwrap();
            let _ = views
                .update_view(&mut store, view, &EditorMessage::Paste("local ".into()))
                .unwrap();
            if external {
                fs::write(&path, "external").unwrap();
            }
            let operation = crate::files::FileOperation::Rename {
                from: path.clone(),
                to: "after.txt".into(),
            }
            .execute(root.path())
            .unwrap();
            let mut files = crate::files::FilesState::default();
            files.selected_path = Some(store.document(id).unwrap().path.clone());
            files.apply_operation_result(&operation);
            assert!(files.selected_path.as_ref().unwrap().is_file());
            store.apply_file_operation(&operation);
            let target = root.path().join("after.txt");
            assert_eq!(store.open_path(root.path(), &target).unwrap(), id);
            let result = store.save(id, false);
            if external {
                assert!(matches!(result, SaveOutcome::NeedsOverwrite));
                assert_eq!(fs::read_to_string(target).unwrap(), "external");
            } else {
                assert!(matches!(result, SaveOutcome::Saved));
                assert_eq!(fs::read_to_string(target).unwrap(), "local text");
            }
            assert!(!path.exists());
        }
    }

    #[test]
    fn editor_reads_stay_bounded_after_disk_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("text");
        fs::File::create(&path)
            .unwrap()
            .set_len(11 * 1024 * 1024)
            .unwrap();
        assert!(matches!(
            DiskRevision::from_path(&path),
            Err(FileError::TooLarge(_))
        ));
        assert!(matches!(
            read_editor_text(&path),
            Err(FileError::TooLarge(_))
        ));
        fs::write(&path, [0u8]).unwrap();
        assert!(matches!(read_editor_text(&path), Err(FileError::Binary)));
        assert!(read_editor_text(dir.path()).is_err());
    }

    #[test]
    fn invalid_utf8_never_enters_the_editable_store() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("latin1.txt");
        let original = b"caf\xe9";
        fs::write(&path, original).unwrap();
        let mut store = DocumentStore::default();
        assert!(matches!(
            store.open_path(root.path(), &path),
            Err(FileError::UnsupportedEncoding)
        ));
        assert!(store.documents.is_empty());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::write(&path, "café").unwrap();
        let id = store.open_path(root.path(), &path).unwrap();
        assert_eq!(store.document(id).unwrap().content(), "café");
    }

    #[test]
    fn language_override_follows_rename_without_marking_document_dirty() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("notes.txt");
        let renamed = root.path().join("notes.mdc");
        fs::write(&original, "# Notes").unwrap();
        let original = original.canonicalize().unwrap();
        let mut store = DocumentStore::default();
        let document = store.open_path(root.path(), &original).unwrap();
        store
            .set_language_selection(
                document,
                LanguageSelection::Explicit(LanguageId::new("rust")),
            )
            .unwrap();

        fs::rename(&original, &renamed).unwrap();
        let renamed = renamed.canonicalize().unwrap();
        let affected = store.apply_file_operation(&crate::files::FileOperationResult::Renamed {
            from: original,
            to: renamed.clone(),
        });

        let document = store.document(document).unwrap();
        assert_eq!(affected, vec![document.id]);
        assert_eq!(document.path, renamed);
        assert_eq!(
            document.language_selection(),
            &LanguageSelection::Explicit(LanguageId::new("rust"))
        );
        assert_eq!(document.effective_language().definition.id.as_str(), "rust");
        assert!(!document.is_modified());
    }

    #[test]
    fn auto_detect_recomputes_after_extension_changing_rename() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("notes.txt");
        let renamed = root.path().join("notes.mdc");
        fs::write(&original, "# Notes").unwrap();
        let original = original.canonicalize().unwrap();
        let mut store = DocumentStore::default();
        let document = store.open_path(root.path(), &original).unwrap();
        assert_eq!(
            store
                .document(document)
                .unwrap()
                .effective_language()
                .definition
                .id
                .as_str(),
            "plain-text"
        );

        fs::rename(&original, &renamed).unwrap();
        let renamed = renamed.canonicalize().unwrap();
        store.apply_file_operation(&crate::files::FileOperationResult::Renamed {
            from: original,
            to: renamed,
        });

        let document = store.document(document).unwrap();
        assert_eq!(
            document.effective_language().definition.id.as_str(),
            "markdown"
        );
        assert!(document.supports_markdown_preview());
        assert!(!document.is_modified());
    }
}

#[cfg(test)]
mod reliability {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    #[test]
    fn saves_replace_only_regular_writable_files_preserving_mode() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("run");
        fs::write(&p, "old").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o751)).unwrap();
        let old = fs::File::open(&p).unwrap();
        atomic_save(&p, b"new").unwrap();
        assert_ne!(old.metadata().unwrap().ino(), p.metadata().unwrap().ino());
        assert_eq!(p.metadata().unwrap().mode() & 0o777, 0o751);
        let link = root.path().join("linked");
        fs::hard_link(&p, &link).unwrap();
        assert!(atomic_save(&p, b"unwanted").is_err());
        assert_eq!(fs::read(&p).unwrap(), b"new");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }

    #[test]
    fn folder_checks_ignore_unrelated_files_and_out_of_order_results() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        fs::create_dir(dir.join("elsewhere")).unwrap();
        let p = dir.join("note.txt");
        let q = dir.join("elsewhere/other.txt");
        fs::write(&p, "old").unwrap();
        fs::write(&q, "unrelated").unwrap();
        let mut store = DocumentStore::default();
        let id = store.open_path(&dir, &p).unwrap();
        store.open_path(&dir, &q).unwrap();
        let batch = crate::files::FileChangeBatch {
            paths: vec![dir],
            overflowed: false,
        };
        let checks = store.disk_checks(&batch);
        assert_eq!(checks.len(), 1);
        let late = checks.into_iter().map(DiskCheck::run).collect();
        fs::write(&p, "external").unwrap();
        store.detect_external_changes();
        store.apply_disk_checks(late);
        assert_eq!(
            store.document(id).unwrap().external_conflict,
            Some(ExternalConflict::Modified)
        );
        let result = store.compare_request(id).unwrap().run();
        store.apply_comparison(&result).unwrap();
        assert!(
            !store
                .document(id)
                .unwrap()
                .comparison
                .as_ref()
                .unwrap()
                .hunks
                .is_empty()
        );
        store
            .resolve_external(
                &mut EditorViewRegistry::default(),
                id,
                ExternalDecision::KeepLocal,
            )
            .unwrap();
        store.apply_comparison(&result).unwrap();
        assert!(store.document(id).unwrap().comparison.is_none());
        store.detect_external_changes();
        assert_eq!(store.document(id).unwrap().external_conflict, None);
        assert_eq!(store.save(id, false), SaveOutcome::NeedsOverwrite);
        fs::write(&p, "second change").unwrap();
        store.detect_external_changes();
        assert_eq!(
            store.document(id).unwrap().external_conflict,
            Some(ExternalConflict::Modified)
        );
        let pending = store
            .disk_checks(&batch)
            .into_iter()
            .map(DiskCheck::run)
            .collect();
        assert_eq!(store.save(id, true), SaveOutcome::Saved);
        store.apply_disk_checks(pending);
        assert_eq!(store.document(id).unwrap().external_conflict, None);
    }

    #[test]
    fn crash_drafts_survive_process_exit_but_never_overwrite_originals() {
        if let Some(dir) = std::env::var_os("ULTRA_TEST_CRASH_DIR") {
            let dir = PathBuf::from(dir);
            let mut store = DocumentStore::default();
            let mut views = EditorViewRegistry::default();
            let id = store.open_path(&dir, &dir.join("note.txt")).unwrap();
            let v = views
                .open_view(&store, id, CodeSurfaceConfig::default())
                .unwrap();
            let _ = views
                .update_view(&mut store, v, &EditorMessage::Paste("draft ".into()))
                .unwrap();
            store.checkpoint(Some(&dir)).unwrap();
            assert!(!crate::recovery::available(&dir));
            std::process::exit(42);
        }
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("note.txt");
        fs::write(&file, "original").unwrap();
        let status=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","documents::reliability::crash_drafts_survive_process_exit_but_never_overwrite_originals"])
            .env("ULTRA_TEST_CRASH_DIR",root.path()).status().unwrap();
        assert_eq!(status.code(), Some(42));
        assert!(crate::recovery::available(root.path()));
        let draft = fs::read_dir(crate::recovery::folder(root.path()))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(draft.metadata().unwrap().mode() & 0o077, 0);
        assert_eq!(
            fs::read_to_string(draft.join("contents.txt")).unwrap(),
            "draft original"
        );
        assert_eq!(fs::read_to_string(file).unwrap(), "original");
    }
}
