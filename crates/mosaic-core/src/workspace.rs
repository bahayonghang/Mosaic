//! Workspace, `MosaicDocument`, and `FolderTree` core domain state (`#4`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Canonical document media kind in Mosaic (`GLOSSARY.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    Image,
    Pdf,
}

#[cfg(windows)]
fn trim_trailing_win_seps(path: &str) -> &str {
    let trimmed = path.trim_end_matches('\\');
    if trimmed.is_empty() {
        return if path.is_empty() { "" } else { "\\" };
    }
    let bytes = trimmed.as_bytes();
    // Preserve drive root separator (`c:\`) when the original input had one.
    if bytes.len() == 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && path.ends_with('\\')
    {
        return &path[..3];
    }
    trimmed
}

/// Normalizes a filesystem path into a deterministic canonical key suitable for deduplication.
///
/// Strips Windows verbatim prefixes (`\\?\` / `\\?\UNC\`), normalizes separators, trims redundant
/// trailing separators (preserving drive roots like `c:\` or `/`), and lowercases on Windows.
pub fn canonical_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            rest.to_owned()
        } else {
            raw.into_owned()
        };
        let normalized = stripped.replace('/', "\\");
        trim_trailing_win_seps(&normalized).to_lowercase()
    }
    #[cfg(not(windows))]
    {
        let trimmed = if raw.len() > 1 {
            raw.trim_end_matches('/')
        } else {
            raw.as_ref()
        };
        trimmed.to_owned()
    }
}

fn join_folder_key(base: &str, segment: &str) -> String {
    #[cfg(windows)]
    {
        let seg = segment.to_lowercase();
        if base.ends_with('\\') {
            format!("{base}{seg}")
        } else {
            format!("{base}\\{seg}")
        }
    }
    #[cfg(not(windows))]
    {
        if base.ends_with('/') {
            format!("{base}{segment}")
        } else {
            format!("{base}/{segment}")
        }
    }
}

fn join_display_path(base: &str, segment: &str) -> String {
    if base.ends_with('\\') || base.ends_with('/') {
        format!("{base}{segment}")
    } else {
        format!("{base}{}{segment}", std::path::MAIN_SEPARATOR)
    }
}

fn folder_display_name(root: &Path) -> String {
    let raw = root.to_string_lossy();
    let trimmed = raw.trim_end_matches(['\\', '/']);
    let leaf = trimmed
        .rsplit(['\\', '/'])
        .next()
        .filter(|segment| !segment.is_empty());
    leaf.unwrap_or(raw.as_ref()).to_owned()
}

/// Scanner or picker output describing one validated document entering a `Workspace` batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportDocumentInput {
    pub source_path: PathBuf,
    pub canonical_path: PathBuf,
    pub display_name: String,
    pub kind: DocumentKind,
    pub import_root: Option<PathBuf>,
    pub relative_parts: Vec<String>,
    pub file_size: u64,
}

impl ImportDocumentInput {
    /// Creates an explicit loose-file input (`import_root: None`).
    pub fn from_path(source_path: impl Into<PathBuf>, kind: DocumentKind) -> Self {
        let source_path = source_path.into();
        let canonical_path =
            std::fs::canonicalize(&source_path).unwrap_or_else(|_| source_path.clone());
        let display_name = source_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| source_path.to_string_lossy().into_owned());
        Self {
            source_path,
            canonical_path,
            display_name,
            kind,
            import_root: None,
            relative_parts: Vec::new(),
            file_size: 0,
        }
    }

    /// Attaches folder-import grouping metadata (`import_root` and relative subdirectory parts).
    pub fn with_folder(
        mut self,
        import_root: impl Into<PathBuf>,
        relative_parts: Vec<String>,
    ) -> Self {
        self.import_root = Some(import_root.into());
        self.relative_parts = relative_parts;
        self
    }
}

/// A single imported image or multi-page PDF tracked in the `Workspace` (`GLOSSARY.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MosaicDocument {
    pub id: String,
    pub source_path: PathBuf,
    pub canonical_path: PathBuf,
    pub display_name: String,
    pub kind: DocumentKind,
    pub import_root: Option<PathBuf>,
    pub relative_parts: Vec<String>,
    pub version: u64,
    pub exported_version: Option<u64>,
    #[serde(default)]
    pub has_ops: bool,
    pub has_edits: bool,
    pub rotation_quarter_turns: u8,
}

impl MosaicDocument {
    /// Whether this document supports 90° image rotation (`DocumentKind::Image` only).
    pub fn can_rotate(&self) -> bool {
        self.kind == DocumentKind::Image
    }

    /// Recomputes `has_edits = has_ops || rotation_quarter_turns % 4 != 0` (`#6` AC2).
    fn recompute_has_edits(&mut self) {
        self.has_edits = self.has_ops || !self.rotation_quarter_turns.is_multiple_of(4);
    }

    /// Whether this document currently has at least one **Mosaic Operation** or non-zero image
    /// rotation (`has_edits = has_ops || rotation != 0`).
    pub fn has_effective_edits(&self) -> bool {
        self.has_ops || !self.rotation_quarter_turns.is_multiple_of(4)
    }

    /// **Unexported State** (`GLOSSARY.md`, `#6` AC2): strictly determined by
    /// `has_edits && version != exported_version`.
    pub fn is_unexported(&self) -> bool {
        self.has_effective_edits() && self.exported_version != Some(self.version)
    }

    /// Synchronizes whether this document currently has at least one active **Mosaic Operation**
    /// (used after push, undo, and redo), recomputes `has_edits`, and advances `version`.
    pub fn set_has_ops(&mut self, has_ops: bool) {
        self.has_ops = has_ops;
        self.recompute_has_edits();
        self.version = self.version.saturating_add(1);
    }

    /// Records a **Mosaic Operation** mutation (sets `has_ops`, recomputes `has_edits`, and
    /// advances `version`).
    pub fn record_edit(&mut self) {
        self.set_has_ops(true);
    }

    /// Clears non-rotation **Mosaic Operations**, recomputes `has_edits`, and advances `version`.
    pub fn clear_edits(&mut self) {
        self.set_has_ops(false);
    }

    /// Marks the current `version` as exported.
    pub fn mark_exported(&mut self) {
        self.mark_exported_version(self.version);
    }

    /// Records `exported_version` against a pre-export `snapshot_version` (`#7` AC1).
    ///
    /// If edits advanced `self.version` mid-export, `self.version != snapshot_version` and
    /// [`Self::is_unexported`] remains `true`.
    pub fn mark_exported_version(&mut self, snapshot_version: u64) {
        self.exported_version = Some(snapshot_version);
    }

    /// Rotates an image document in 90-degree quarter-turn steps (no-op for PDFs).
    ///
    /// Excluded from undo/redo history, never mutates stored unrotated **Mosaic Operations**,
    /// recomputes `has_edits = has_ops || rotation != 0`, and increments `version` (`#6` AC2).
    pub fn rotate_quarter_turns(&mut self, delta: i8) {
        if !self.can_rotate() {
            return;
        }
        let next = (i16::from(self.rotation_quarter_turns) + i16::from(delta)).rem_euclid(4) as u8;
        if next == self.rotation_quarter_turns {
            return;
        }
        self.rotation_quarter_turns = next;
        self.recompute_has_edits();
        self.version = self.version.saturating_add(1);
    }

    /// Rotates an image document 90° clockwise; returns `false` for PDFs.
    pub fn rotate_cw(&mut self) -> bool {
        if !self.can_rotate() {
            return false;
        }
        self.rotate_quarter_turns(1);
        true
    }

    /// Rotates an image document 90° counter-clockwise; returns `false` for PDFs.
    pub fn rotate_ccw(&mut self) -> bool {
        if !self.can_rotate() {
            return false;
        }
        self.rotate_quarter_turns(-1);
        true
    }

    /// Returns folder tree keys from outermost import root to immediate parent folder.
    pub fn ancestor_folder_keys(&self) -> Vec<String> {
        let Some(root) = &self.import_root else {
            return Vec::new();
        };
        let mut key = canonical_path_key(root);
        let mut keys = Vec::with_capacity(1 + self.relative_parts.len());
        keys.push(key.clone());
        for part in &self.relative_parts {
            key = join_folder_key(&key, part);
            keys.push(key.clone());
        }
        keys
    }
}

/// One node in the `FolderTree` view (`GLOSSARY.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "node_type", rename_all = "snake_case")]
pub enum FolderTreeNode {
    Folder {
        key: String,
        name: String,
        full_path: String,
        children: Vec<FolderTreeNode>,
        file_count: usize,
        has_unexported_descendant: bool,
        is_expanded: bool,
    },
    Document {
        doc_id: String,
        display_name: String,
        full_path: String,
        doc_kind: DocumentKind,
        is_active: bool,
        is_unexported: bool,
    },
}

/// Complete hierarchical projection of open `Workspace` documents for the `FolderTree` sidebar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderTreeView {
    pub nodes: Vec<FolderTreeNode>,
    pub total_documents: usize,
    pub unexported_documents: usize,
    pub has_folders: bool,
    pub all_folder_keys: Vec<String>,
    pub collapsed_folder_count: usize,
}

/// Outcome of importing a batch of validated documents into the `Workspace`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBatchOutcome {
    pub added_count: usize,
    pub existing_count: usize,
    pub activated_doc_id: Option<String>,
    pub activated_was_existing: bool,
    pub auto_expanded_folders: Vec<String>,
}

/// Outcome of requesting or confirming removal of one `MosaicDocument`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemovalOutcome {
    NotFound,
    Removed {
        doc_id: String,
        next_active_doc_id: Option<String>,
    },
    NeedsConfirm {
        doc_id: String,
        file_name: String,
    },
}

/// Outcome of requesting a full `Workspace` reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResetOutcome {
    AlreadyEmpty,
    Cleared {
        removed_doc_ids: Vec<String>,
    },
    NeedsConfirm {
        total_count: usize,
        unexported_count: usize,
    },
}

/// Session collection of open `MosaicDocument`s, active selection, and `FolderTree` collapse state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workspace {
    documents: Vec<MosaicDocument>,
    active_doc_id: Option<String>,
    collapsed_folders: BTreeSet<String>,
}

impl Workspace {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    pub fn len(&self) -> usize {
        self.documents.len()
    }

    /// The `40px` editing toolbar is visible only when at least one `MosaicDocument` is open.
    pub fn is_toolbar_visible(&self) -> bool {
        !self.documents.is_empty()
    }

    pub fn documents(&self) -> &[MosaicDocument] {
        &self.documents
    }

    pub fn active_document_id(&self) -> Option<&str> {
        self.active_doc_id.as_deref()
    }

    pub fn active_document(&self) -> Option<&MosaicDocument> {
        let id = self.active_doc_id.as_deref()?;
        self.documents.iter().find(|doc| doc.id == id)
    }

    pub fn document(&self, doc_id: &str) -> Option<&MosaicDocument> {
        self.documents.iter().find(|doc| doc.id == doc_id)
    }

    pub fn document_mut(&mut self, doc_id: &str) -> Option<&mut MosaicDocument> {
        self.documents.iter_mut().find(|doc| doc.id == doc_id)
    }

    pub fn unexported_count(&self) -> usize {
        self.documents
            .iter()
            .filter(|doc| doc.is_unexported())
            .count()
    }

    pub fn has_unexported(&self) -> bool {
        self.documents.iter().any(MosaicDocument::is_unexported)
    }

    /// Returns `true` when at least one open document has active edits or non-zero rotation.
    pub fn has_edited_documents(&self) -> bool {
        self.documents
            .iter()
            .any(MosaicDocument::has_effective_edits)
    }

    /// Returns the IDs of all open documents with active edits or non-zero rotation in workspace order.
    pub fn edited_document_ids(&self) -> Vec<String> {
        self.documents
            .iter()
            .filter(|doc| doc.has_effective_edits())
            .map(|doc| doc.id.clone())
            .collect()
    }

    /// Records `exported_version = Some(snapshot_version)` on `doc_id` if present (`#7` AC1).
    pub fn mark_exported_version(&mut self, doc_id: &str, snapshot_version: u64) -> bool {
        let Some(doc) = self.document_mut(doc_id) else {
            return false;
        };
        doc.mark_exported_version(snapshot_version);
        true
    }

    /// Imports a validated **Import Batch** into the **Workspace**:
    /// - Deduplicates by canonical path key without clobbering existing documents.
    /// - Activates the **first valid `MosaicDocument`** in the batch even if it was already open.
    /// - Auto-expands any collapsed ancestor folders of the activated document.
    pub fn import_batch(&mut self, inputs: Vec<ImportDocumentInput>) -> ImportBatchOutcome {
        if inputs.is_empty() {
            return ImportBatchOutcome::default();
        }

        let mut known_ids: HashSet<String> = self.documents.iter().map(|d| d.id.clone()).collect();
        let mut added_count = 0usize;
        let mut existing_count = 0usize;
        let mut first_doc_id: Option<String> = None;
        let mut first_was_existing = false;

        for input in inputs {
            let id = canonical_path_key(&input.canonical_path);
            let already_open = known_ids.contains(&id);
            if first_doc_id.is_none() {
                first_doc_id = Some(id.clone());
                first_was_existing = already_open;
            }
            if already_open {
                existing_count += 1;
                continue;
            }
            known_ids.insert(id.clone());
            self.documents.push(MosaicDocument {
                id,
                source_path: input.source_path,
                canonical_path: input.canonical_path,
                display_name: input.display_name,
                kind: input.kind,
                import_root: input.import_root,
                relative_parts: input.relative_parts,
                version: 0,
                exported_version: None,
                has_ops: false,
                has_edits: false,
                rotation_quarter_turns: 0,
            });
            added_count += 1;
        }

        let mut auto_expanded_folders = Vec::new();
        if let Some(ref target_id) = first_doc_id {
            self.active_doc_id = Some(target_id.clone());
            auto_expanded_folders = self.expand_ancestors_of(target_id);
        }

        ImportBatchOutcome {
            added_count,
            existing_count,
            activated_doc_id: first_doc_id,
            activated_was_existing: first_was_existing,
            auto_expanded_folders,
        }
    }

    /// Selects an open `MosaicDocument` and auto-expands any collapsed ancestor folders.
    pub fn select_document(&mut self, doc_id: &str) -> bool {
        if !self.documents.iter().any(|doc| doc.id == doc_id) {
            return false;
        }
        self.active_doc_id = Some(doc_id.to_owned());
        self.expand_ancestors_of(doc_id);
        true
    }

    /// Toggles the expanded state of `folder_key` and returns the new `is_expanded` state.
    pub fn toggle_folder(&mut self, folder_key: &str) -> bool {
        if self.collapsed_folders.remove(folder_key) {
            true
        } else {
            self.collapsed_folders.insert(folder_key.to_owned());
            false
        }
    }

    pub fn expand_all_folders(&mut self) {
        self.collapsed_folders.clear();
    }

    pub fn collapse_all_folders(&mut self) {
        let keys = self.build_folder_tree().all_folder_keys;
        self.collapsed_folders = keys.into_iter().collect();
    }

    pub fn is_folder_expanded(&self, folder_key: &str) -> bool {
        !self.collapsed_folders.contains(folder_key)
    }

    /// Projects open documents into a deterministic `FolderTreeView`:
    /// - Loose root files (`import_root: None`) sit alongside root folders in first-appearance order.
    /// - Inside every folder, subfolders precede files in deterministic path/name order.
    /// - Carries recursive `file_count`, `has_unexported_descendant`, and `has_folders`.
    pub fn build_folder_tree(&self) -> FolderTreeView {
        enum TopSlot {
            File(usize),
            Folder(String),
        }

        struct FolderAcc {
            key: String,
            name: String,
            full_path: String,
            subfolders: HashMap<String, FolderAcc>,
            files: Vec<usize>,
        }

        impl FolderAcc {
            fn new(key: String, name: String, full_path: String) -> Self {
                Self {
                    key,
                    name,
                    full_path,
                    subfolders: HashMap::new(),
                    files: Vec::new(),
                }
            }

            fn into_node(
                self,
                docs: &[MosaicDocument],
                active_doc_id: Option<&str>,
                collapsed: &BTreeSet<String>,
                all_folder_keys: &mut Vec<String>,
            ) -> (FolderTreeNode, usize, bool) {
                all_folder_keys.push(self.key.clone());

                let mut sub_vec: Vec<FolderAcc> = self.subfolders.into_values().collect();
                sub_vec.sort_by(|a, b| {
                    a.name
                        .to_lowercase()
                        .cmp(&b.name.to_lowercase())
                        .then_with(|| a.key.cmp(&b.key))
                });

                let mut file_indices = self.files;
                file_indices.sort_by(|&a, &b| {
                    docs[a]
                        .display_name
                        .to_lowercase()
                        .cmp(&docs[b].display_name.to_lowercase())
                        .then_with(|| docs[a].id.cmp(&docs[b].id))
                });

                let mut children = Vec::with_capacity(sub_vec.len() + file_indices.len());
                let mut file_count = 0usize;
                let mut has_unexported_descendant = false;

                // Subfolders always precede files.
                for sub in sub_vec {
                    let (node, count, sub_unexported) =
                        sub.into_node(docs, active_doc_id, collapsed, all_folder_keys);
                    file_count += count;
                    has_unexported_descendant |= sub_unexported;
                    children.push(node);
                }

                for idx in file_indices {
                    let doc = &docs[idx];
                    let is_unexported = doc.is_unexported();
                    file_count += 1;
                    has_unexported_descendant |= is_unexported;
                    children.push(FolderTreeNode::Document {
                        doc_id: doc.id.clone(),
                        display_name: doc.display_name.clone(),
                        full_path: doc.source_path.to_string_lossy().into_owned(),
                        doc_kind: doc.kind,
                        is_active: active_doc_id == Some(doc.id.as_str()),
                        is_unexported,
                    });
                }

                let is_expanded = !collapsed.contains(&self.key);
                (
                    FolderTreeNode::Folder {
                        key: self.key,
                        name: self.name,
                        full_path: self.full_path,
                        children,
                        file_count,
                        has_unexported_descendant,
                        is_expanded,
                    },
                    file_count,
                    has_unexported_descendant,
                )
            }
        }

        let mut top_slots: Vec<TopSlot> = Vec::new();
        let mut root_folders: HashMap<String, FolderAcc> = HashMap::new();

        for (idx, doc) in self.documents.iter().enumerate() {
            let Some(root) = &doc.import_root else {
                top_slots.push(TopSlot::File(idx));
                continue;
            };

            let root_key = canonical_path_key(root);
            let root_path_str = root.to_string_lossy().into_owned();
            if !root_folders.contains_key(&root_key) {
                top_slots.push(TopSlot::Folder(root_key.clone()));
                root_folders.insert(
                    root_key.clone(),
                    FolderAcc::new(
                        root_key.clone(),
                        folder_display_name(root),
                        root_path_str.clone(),
                    ),
                );
            }

            let mut current = root_folders
                .get_mut(&root_key)
                .expect("root folder inserted");
            let mut cur_key = root_key;
            let mut cur_path = root_path_str;

            for part in &doc.relative_parts {
                cur_key = join_folder_key(&cur_key, part);
                cur_path = join_display_path(&cur_path, part);
                current = current
                    .subfolders
                    .entry(cur_key.clone())
                    .or_insert_with(|| {
                        FolderAcc::new(cur_key.clone(), part.clone(), cur_path.clone())
                    });
            }
            current.files.push(idx);
        }

        let mut nodes = Vec::with_capacity(top_slots.len());
        let mut all_folder_keys = Vec::new();
        let active_id = self.active_doc_id.as_deref();

        for slot in top_slots {
            match slot {
                TopSlot::File(idx) => {
                    let doc = &self.documents[idx];
                    nodes.push(FolderTreeNode::Document {
                        doc_id: doc.id.clone(),
                        display_name: doc.display_name.clone(),
                        full_path: doc.source_path.to_string_lossy().into_owned(),
                        doc_kind: doc.kind,
                        is_active: active_id == Some(doc.id.as_str()),
                        is_unexported: doc.is_unexported(),
                    });
                }
                TopSlot::Folder(root_key) => {
                    if let Some(acc) = root_folders.remove(&root_key) {
                        let (node, _, _) = acc.into_node(
                            &self.documents,
                            active_id,
                            &self.collapsed_folders,
                            &mut all_folder_keys,
                        );
                        nodes.push(node);
                    }
                }
            }
        }

        let collapsed_folder_count = all_folder_keys
            .iter()
            .filter(|key| self.collapsed_folders.contains(*key))
            .count();

        FolderTreeView {
            nodes,
            total_documents: self.documents.len(),
            unexported_documents: self.unexported_count(),
            has_folders: !all_folder_keys.is_empty(),
            all_folder_keys,
            collapsed_folder_count,
        }
    }

    /// Requests removal of a document:
    /// - Removes immediately when NOT in **Unexported State** (both unedited and already-exported).
    /// - Returns `RemovalOutcome::NeedsConfirm` without mutating when in **Unexported State**.
    pub fn request_remove_document(&mut self, doc_id: &str) -> RemovalOutcome {
        let Some(doc) = self.document(doc_id) else {
            return RemovalOutcome::NotFound;
        };
        if doc.is_unexported() {
            return RemovalOutcome::NeedsConfirm {
                doc_id: doc.id.clone(),
                file_name: doc.display_name.clone(),
            };
        }
        self.confirm_remove_document(doc_id)
    }

    /// Unconditionally removes `doc_id`, deterministically dropping the `MosaicDocument`:
    /// - Removing a background (non-active) document preserves the active selection.
    /// - Removing the active document selects the next document, else previous, else `None`.
    pub fn confirm_remove_document(&mut self, doc_id: &str) -> RemovalOutcome {
        let Some(index) = self.documents.iter().position(|doc| doc.id == doc_id) else {
            return RemovalOutcome::NotFound;
        };
        let removed = self.documents.remove(index);
        let removed_id = removed.id.clone();
        drop(removed);

        if self.active_doc_id.as_deref() == Some(removed_id.as_str()) {
            self.active_doc_id = self
                .documents
                .get(index)
                .or_else(|| {
                    index
                        .checked_sub(1)
                        .and_then(|prev| self.documents.get(prev))
                })
                .map(|doc| doc.id.clone());
            if let Some(next_id) = self.active_doc_id.clone() {
                self.expand_ancestors_of(&next_id);
            }
        }

        self.prune_stale_collapsed_folders();

        RemovalOutcome::Removed {
            doc_id: removed_id,
            next_active_doc_id: self.active_doc_id.clone(),
        }
    }

    /// Requests a full **Workspace** reset:
    /// - Clears immediately when `unexported_count == 0`.
    /// - Returns `ResetOutcome::NeedsConfirm` with exact counts otherwise.
    pub fn request_reset_workspace(&mut self) -> ResetOutcome {
        if self.documents.is_empty() {
            return ResetOutcome::AlreadyEmpty;
        }
        let unexported_count = self.unexported_count();
        if unexported_count > 0 {
            return ResetOutcome::NeedsConfirm {
                total_count: self.documents.len(),
                unexported_count,
            };
        }
        let removed_doc_ids = self.confirm_reset_workspace();
        ResetOutcome::Cleared { removed_doc_ids }
    }

    /// Unconditionally clears every open `MosaicDocument`, deterministically dropping resources
    /// and returning the removed document IDs so the Host Shell can release cached bitmaps/handles.
    pub fn confirm_reset_workspace(&mut self) -> Vec<String> {
        let removed_doc_ids: Vec<String> = self
            .documents
            .drain(..)
            .map(|doc| {
                let id = doc.id.clone();
                drop(doc);
                id
            })
            .collect();
        self.active_doc_id = None;
        self.collapsed_folders.clear();
        removed_doc_ids
    }

    fn expand_ancestors_of(&mut self, doc_id: &str) -> Vec<String> {
        let Some(doc) = self.document(doc_id) else {
            return Vec::new();
        };
        let mut expanded = Vec::new();
        for key in doc.ancestor_folder_keys() {
            if self.collapsed_folders.remove(&key) {
                expanded.push(key);
            }
        }
        expanded
    }

    fn prune_stale_collapsed_folders(&mut self) {
        if self.collapsed_folders.is_empty() {
            return;
        }
        let valid: HashSet<String> = self
            .build_folder_tree()
            .all_folder_keys
            .into_iter()
            .collect();
        self.collapsed_folders.retain(|key| valid.contains(key));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        DocumentKind, FolderTreeNode, ImportDocumentInput, RemovalOutcome, ResetOutcome, Workspace,
        canonical_path_key,
    };

    fn loose_image(path: &str) -> ImportDocumentInput {
        ImportDocumentInput::from_path(path, DocumentKind::Image)
    }

    fn folder_doc(
        path: &str,
        root: &str,
        dirs: &[&str],
        kind: DocumentKind,
    ) -> ImportDocumentInput {
        ImportDocumentInput::from_path(path, kind)
            .with_folder(root, dirs.iter().map(|s| (*s).to_owned()).collect())
    }

    fn outline(nodes: &[FolderTreeNode], depth: usize) -> Vec<String> {
        let mut out = Vec::new();
        for node in nodes {
            let pad = "  ".repeat(depth);
            match node {
                FolderTreeNode::Document { display_name, .. } => {
                    out.push(format!("{pad}{display_name}"));
                }
                FolderTreeNode::Folder {
                    name,
                    file_count,
                    children,
                    ..
                } => {
                    out.push(format!("{pad}{name}/ ({file_count})"));
                    out.extend(outline(children, depth + 1));
                }
            }
        }
        out
    }

    #[test]
    fn canonical_path_key_normalizes_separators_and_windows_verbatim_prefix() {
        let a = canonical_path_key(&PathBuf::from(r"\\?\D:\Photos\A.JPG"));
        let b = canonical_path_key(&PathBuf::from("d:/photos/a.jpg"));
        assert!(!a.is_empty());
        if cfg!(windows) {
            assert_eq!(a, b);
        }
    }

    #[test]
    fn import_batch_dedups_and_activates_first_valid_doc_even_if_already_open() {
        let mut ws = Workspace::new();
        assert!(ws.is_empty());
        assert!(!ws.is_toolbar_visible());

        let first = ws.import_batch(vec![
            loose_image(r"D:\shots\a.jpg"),
            loose_image(r"D:\shots\b.png"),
        ]);
        assert_eq!(first.added_count, 2);
        assert_eq!(first.existing_count, 0);
        assert!(!first.activated_was_existing);
        assert_eq!(
            ws.active_document().map(|d| d.display_name.as_str()),
            Some("a.jpg")
        );
        assert!(ws.is_toolbar_visible());

        // Switch to b.png, then re-import a mixed batch where a.jpg (already open) comes first.
        let b_id = ws.documents()[1].id.clone();
        assert!(ws.select_document(&b_id));
        assert_eq!(
            ws.active_document().map(|d| d.display_name.as_str()),
            Some("b.png")
        );

        let mixed = ws.import_batch(vec![
            loose_image("d:/shots/A.JPG"),
            loose_image(r"D:\shots\c.webp"),
        ]);
        assert_eq!(mixed.added_count, 1);
        assert_eq!(mixed.existing_count, 1);
        assert!(mixed.activated_was_existing);
        assert_eq!(ws.len(), 3);
        assert_eq!(
            ws.active_document().map(|d| d.display_name.as_str()),
            Some("a.jpg"),
            "first valid document in batch must become active even if already open"
        );
    }

    #[test]
    fn import_batch_and_select_auto_expand_collapsed_ancestor_folders() {
        let mut ws = Workspace::new();
        let root = r"D:\certs";
        ws.import_batch(vec![
            folder_doc(
                r"D:\certs\2024\prov\c.png",
                root,
                &["2024", "prov"],
                DocumentKind::Image,
            ),
            folder_doc(r"D:\certs\a.jpg", root, &[], DocumentKind::Image),
        ]);

        ws.collapse_all_folders();
        let tree_collapsed = ws.build_folder_tree();
        assert!(tree_collapsed.has_folders);
        assert_eq!(
            tree_collapsed.collapsed_folder_count,
            tree_collapsed.all_folder_keys.len()
        );

        // Importing a batch whose first item is already open inside collapsed folders expands ancestors.
        let outcome = ws.import_batch(vec![folder_doc(
            r"D:\certs\2024\prov\c.png",
            root,
            &["2024", "prov"],
            DocumentKind::Image,
        )]);
        assert_eq!(outcome.auto_expanded_folders.len(), 3);
        let c_doc = ws.documents()[0].clone();
        for key in c_doc.ancestor_folder_keys() {
            assert!(ws.is_folder_expanded(&key));
        }

        // Collapse again and verify select_document auto-expands ancestors too.
        ws.collapse_all_folders();
        let a_id = ws.documents()[1].id.clone();
        assert!(ws.select_document(&a_id));
        assert!(ws.is_folder_expanded(&ws.documents()[1].ancestor_folder_keys()[0]));
        assert!(!ws.is_folder_expanded(&c_doc.ancestor_folder_keys()[2]));
    }

    #[test]
    fn build_folder_tree_orders_subfolders_before_files_and_tracks_recursive_counts_and_unexported()
    {
        let mut ws = Workspace::new();
        let root = r"D:\certs";
        ws.import_batch(vec![
            folder_doc(r"D:\certs\2024\b.png", root, &["2024"], DocumentKind::Image),
            folder_doc(
                r"D:\certs\2024\prov\c.pdf",
                root,
                &["2024", "prov"],
                DocumentKind::Pdf,
            ),
            folder_doc(r"D:\certs\a.jpg", root, &[], DocumentKind::Image),
            loose_image(r"E:\loose.png"),
        ]);

        let c_id = ws.documents()[1].id.clone();
        ws.document_mut(&c_id).unwrap().record_edit();

        let tree = ws.build_folder_tree();
        assert!(tree.has_folders);
        assert_eq!(tree.total_documents, 4);
        assert_eq!(tree.unexported_documents, 1);
        assert_eq!(
            outline(&tree.nodes, 0),
            vec![
                "certs/ (3)",
                "  2024/ (2)",
                "    prov/ (1)",
                "      c.pdf",
                "    b.png",
                "  a.jpg",
                "loose.png",
            ]
        );

        let FolderTreeNode::Folder {
            has_unexported_descendant,
            children,
            ..
        } = &tree.nodes[0]
        else {
            panic!("expected root folder node");
        };
        assert!(*has_unexported_descendant);
        let FolderTreeNode::Folder {
            has_unexported_descendant: sub_unexported,
            ..
        } = &children[0]
        else {
            panic!("expected subfolder before files");
        };
        assert!(*sub_unexported);
    }

    #[test]
    fn build_folder_tree_merges_repeated_folder_imports_and_names_drive_root() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![
            folder_doc(r"D:\证书\a.jpg", r"D:\证书", &[], DocumentKind::Image),
            folder_doc(r"D:\证书\b.jpg", "d:/证书", &[], DocumentKind::Image),
            folder_doc(r"D:\c.png", r"D:\", &[], DocumentKind::Image),
        ]);
        let tree = ws.build_folder_tree();
        assert_eq!(
            outline(&tree.nodes, 0),
            vec!["证书/ (2)", "  a.jpg", "  b.jpg", "D:/ (1)", "  c.png"]
        );
    }

    #[test]
    fn flat_loose_file_list_sets_has_folders_false() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![loose_image(r"D:\one.jpg"), loose_image(r"D:\two.png")]);
        let tree = ws.build_folder_tree();
        assert!(!tree.has_folders);
        assert!(tree.all_folder_keys.is_empty());
        assert_eq!(tree.total_documents, 2);
    }

    #[test]
    fn unexported_state_respects_edits_rotation_and_exported_version() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![
            loose_image(r"D:\img.png"),
            ImportDocumentInput::from_path(r"D:\doc.pdf", DocumentKind::Pdf),
        ]);
        let img_id = ws.documents()[0].id.clone();
        let pdf_id = ws.documents()[1].id.clone();

        // Unedited -> not unexported.
        assert!(!ws.document(&img_id).unwrap().is_unexported());

        // Edited -> unexported until exported at matching version.
        ws.document_mut(&img_id).unwrap().record_edit();
        assert!(ws.document(&img_id).unwrap().is_unexported());
        ws.document_mut(&img_id).unwrap().mark_exported();
        assert!(!ws.document(&img_id).unwrap().is_unexported());

        // Non-zero rotation bumps version -> unexported again; rotating back to 0 clears rotation edit.
        ws.document_mut(&img_id).unwrap().clear_edits();
        ws.document_mut(&img_id).unwrap().rotate_quarter_turns(1);
        assert_eq!(ws.document(&img_id).unwrap().rotation_quarter_turns, 1);
        assert!(ws.document(&img_id).unwrap().has_edits);
        assert!(ws.document(&img_id).unwrap().is_unexported());
        ws.document_mut(&img_id).unwrap().rotate_quarter_turns(-1);
        assert_eq!(ws.document(&img_id).unwrap().rotation_quarter_turns, 0);
        assert!(!ws.document(&img_id).unwrap().has_edits);
        assert!(!ws.document(&img_id).unwrap().is_unexported());

        // PDF documents ignore rotation.
        ws.document_mut(&pdf_id).unwrap().rotate_quarter_turns(1);
        assert_eq!(ws.document(&pdf_id).unwrap().rotation_quarter_turns, 0);
        assert!(!ws.document(&pdf_id).unwrap().is_unexported());
    }

    #[test]
    fn rotation_unexported_state_contract_covers_all_three_ac2_cases_and_undo_to_empty() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![
            loose_image(r"D:\photo.jpg"),
            ImportDocumentInput::from_path(r"D:\report.pdf", DocumentKind::Pdf),
        ]);
        let img_id = ws.documents()[0].id.clone();
        let pdf_id = ws.documents()[1].id.clone();

        // Baseline: zero ops, 0° rotation -> has_edits == false, is_unexported == false.
        let doc = ws.document(&img_id).unwrap();
        assert!(doc.can_rotate());
        assert!(!doc.has_ops);
        assert!(!doc.has_edits);
        assert!(!doc.has_effective_edits());
        assert!(!doc.is_unexported());
        assert_eq!(doc.version, 0);

        // (a) Rotate 90° CW -> counts as edit & increments version; exporting clears Unexported State.
        let doc = ws.document_mut(&img_id).unwrap();
        assert!(doc.rotate_cw());
        assert_eq!(doc.rotation_quarter_turns, 1);
        assert_eq!(doc.version, 1);
        assert!(!doc.has_ops);
        assert!(doc.has_edits);
        assert!(doc.has_effective_edits());
        assert!(doc.is_unexported());

        doc.mark_exported();
        assert_eq!(doc.exported_version, Some(1));
        assert!(doc.has_edits);
        assert!(doc.has_effective_edits());
        assert!(
            !doc.is_unexported(),
            "AC2(a): rotated export must clear Unexported State"
        );

        // (b) Subsequent rotation increments version and re-marks Unexported State.
        assert!(doc.rotate_cw());
        assert_eq!(doc.rotation_quarter_turns, 2);
        assert_eq!(doc.version, 2);
        assert!(doc.has_edits);
        assert!(doc.has_effective_edits());
        assert!(
            doc.is_unexported(),
            "AC2(b): subsequent rotation must re-mark Unexported State"
        );

        // (c) Rotating back to 0° with zero ops clears BOTH has_edits AND Unexported State.
        assert!(doc.rotate_ccw());
        assert_eq!(doc.rotation_quarter_turns, 1);
        assert!(doc.has_edits);
        assert!(doc.is_unexported());

        assert!(doc.rotate_ccw());
        assert_eq!(doc.rotation_quarter_turns, 0);
        assert_eq!(doc.version, 4);
        assert_eq!(doc.exported_version, Some(1));
        assert!(
            !doc.has_edits,
            "AC2(c): rotating back to 0° with zero ops must clear has_edits"
        );
        assert!(
            !doc.has_effective_edits(),
            "AC2(c): rotating back to 0° with zero ops must clear has_effective_edits"
        );
        assert!(
            !doc.is_unexported(),
            "AC2(c): rotating back to 0° with zero ops must clear Unexported State"
        );

        // Undo-to-empty-ops clears has_edits & Unexported State when rotation == 0.
        doc.record_edit();
        assert!(doc.has_ops);
        assert!(doc.has_edits);
        assert!(doc.is_unexported());
        doc.set_has_ops(false);
        assert!(!doc.has_ops);
        assert!(!doc.has_edits);
        assert!(!doc.has_effective_edits());
        assert!(!doc.is_unexported());

        // With both ops and rotation: undoing all ops preserves has_edits while rotated != 0,
        // and rotating back to 0° then clears both has_edits and Unexported State.
        doc.record_edit();
        assert!(doc.rotate_ccw());
        assert_eq!(doc.rotation_quarter_turns, 3);
        doc.set_has_ops(false);
        assert!(doc.has_edits);
        assert!(doc.has_effective_edits());
        assert!(doc.is_unexported());
        assert!(doc.rotate_cw());
        assert_eq!(doc.rotation_quarter_turns, 0);
        assert!(!doc.has_edits);
        assert!(!doc.has_effective_edits());
        assert!(!doc.is_unexported());

        // With ops kept while rotating back to 0°: has_edits & Unexported State remain true.
        doc.record_edit();
        assert!(doc.rotate_cw());
        assert!(doc.rotate_ccw());
        assert_eq!(doc.rotation_quarter_turns, 0);
        assert!(doc.has_ops);
        assert!(doc.has_edits);
        assert!(doc.is_unexported());

        // PDF rotation is strictly disabled and never bumps version or has_edits.
        let pdf = ws.document_mut(&pdf_id).unwrap();
        assert!(!pdf.can_rotate());
        assert!(!pdf.rotate_cw());
        assert!(!pdf.rotate_ccw());
        assert_eq!(pdf.rotation_quarter_turns, 0);
        assert_eq!(pdf.version, 0);
        assert!(!pdf.has_edits);
        assert!(!pdf.is_unexported());
    }

    #[test]
    fn image_rotation_preserves_unrotated_mosaic_ops_and_stays_excluded_from_undo_redo() {
        use std::sync::Arc;

        use crate::image_loader::SourceImage;
        use crate::mosaic::{MosaicSurfaceBuffer, PageRedactionState, render_full_reference};
        use crate::mosaic_types::{MosaicOp, SourcePoint};

        let mut ws = Workspace::new();
        ws.import_batch(vec![loose_image(r"D:\scan.png")]);
        let img_id = ws.documents()[0].id.clone();

        let mut rgba = Vec::with_capacity(64 * 48 * 4);
        for y in 0..48u32 {
            for x in 0..64u32 {
                rgba.extend_from_slice(&[(x * 4) as u8, (y * 5) as u8, ((x + y) * 2) as u8, 255]);
            }
        }
        let source = Arc::new(SourceImage {
            width: 64,
            height: 48,
            rgba,
        });
        let mut surface = MosaicSurfaceBuffer::new(Arc::clone(&source));
        let mut redaction = PageRedactionState::new();

        let rect_op = MosaicOp::Rect {
            x: 8.0,
            y: 16.0,
            width: 24.0,
            height: 16.0,
            block_size: 8,
        };
        let stroke_op = MosaicOp::Stroke {
            points: vec![SourcePoint::new(40.0, 20.0), SourcePoint::new(52.0, 32.0)],
            radius: 6.0,
            block_size: 8,
        };

        assert!(surface.apply_op(&rect_op, None).is_some());
        redaction.push_op(rect_op.clone());
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(redaction.has_ops());

        assert!(surface.apply_op(&stroke_op, None).is_some());
        redaction.push_op(stroke_op.clone());
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(redaction.has_ops());

        let snapshot_ops = redaction.ops().to_vec();
        let snapshot_composite = surface.composite_rgba().to_vec();

        // Rotate through 90° -> 180° -> 270° -> 0°: stored unrotated ops and undo/redo history are unchanged.
        for expected_rot in [1u8, 2, 3, 0] {
            let doc = ws.document_mut(&img_id).unwrap();
            assert!(doc.rotate_cw());
            assert_eq!(doc.rotation_quarter_turns, expected_rot);
            assert_eq!(redaction.ops(), snapshot_ops.as_slice());
            assert!(!redaction.can_redo());
            assert_eq!(surface.composite_rgba(), snapshot_composite.as_slice());
        }

        // Undo while rotated 90° CW: rotation stays 90° (excluded from undo), only stroke_op reverts.
        assert!(ws.document_mut(&img_id).unwrap().rotate_cw());
        let (_undone, dirty) = redaction.undo(source.width, source.height).expect("undo");
        surface.recompute_dirty_rect(dirty.unwrap(), redaction.ops(), None);
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(redaction.has_ops());

        assert_eq!(ws.document(&img_id).unwrap().rotation_quarter_turns, 1);
        assert_eq!(redaction.ops(), &[rect_op]);
        assert!(redaction.can_redo());
        assert_eq!(
            surface.composite_rgba(),
            render_full_reference(&source, redaction.ops()).as_slice()
        );

        // Rotating again must NOT clear redo_stack because rotation is excluded from undo/redo.
        assert!(ws.document_mut(&img_id).unwrap().rotate_cw());
        assert_eq!(ws.document(&img_id).unwrap().rotation_quarter_turns, 2);
        assert!(redaction.can_redo());
    }

    #[test]
    fn removal_semantics_obey_unexported_state_and_selection_rules() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![
            loose_image(r"D:\a.jpg"),
            loose_image(r"D:\b.png"),
            loose_image(r"D:\c.webp"),
            loose_image(r"D:\d.bmp"),
        ]);
        let a_id = ws.documents()[0].id.clone();
        let b_id = ws.documents()[1].id.clone();
        let c_id = ws.documents()[2].id.clone();
        let d_id = ws.documents()[3].id.clone();

        // Mark b as edited AND already exported -> removes immediately without confirmation.
        ws.document_mut(&b_id).unwrap().record_edit();
        ws.document_mut(&b_id).unwrap().mark_exported();
        // Mark c as unexported -> requires confirmation.
        ws.document_mut(&c_id).unwrap().record_edit();

        // Active is a. Removing background (b) preserves active selection (a).
        assert_eq!(ws.active_document_id(), Some(a_id.as_str()));
        assert_eq!(
            ws.request_remove_document(&b_id),
            RemovalOutcome::Removed {
                doc_id: b_id.clone(),
                next_active_doc_id: Some(a_id.clone()),
            }
        );
        assert_eq!(ws.active_document_id(), Some(a_id.as_str()));

        // Request removing unexported c returns NeedsConfirm without mutating workspace.
        assert_eq!(
            ws.request_remove_document(&c_id),
            RemovalOutcome::NeedsConfirm {
                doc_id: c_id.clone(),
                file_name: "c.webp".to_owned(),
            }
        );
        assert_eq!(ws.len(), 3);

        // Select c (now at index 1 of [a, c, d]) and confirm removal -> selects next (d).
        assert!(ws.select_document(&c_id));
        assert_eq!(
            ws.confirm_remove_document(&c_id),
            RemovalOutcome::Removed {
                doc_id: c_id.clone(),
                next_active_doc_id: Some(d_id.clone()),
            }
        );
        assert_eq!(ws.active_document_id(), Some(d_id.as_str()));

        // Removing active last item (d) selects previous (a).
        assert_eq!(
            ws.request_remove_document(&d_id),
            RemovalOutcome::Removed {
                doc_id: d_id.clone(),
                next_active_doc_id: Some(a_id.clone()),
            }
        );
        assert_eq!(ws.active_document_id(), Some(a_id.as_str()));

        // Removing final item (a) leaves active None and workspace empty.
        assert_eq!(
            ws.request_remove_document(&a_id),
            RemovalOutcome::Removed {
                doc_id: a_id,
                next_active_doc_id: None,
            }
        );
        assert!(ws.is_empty());
        assert_eq!(ws.active_document_id(), None);
    }

    #[test]
    fn reset_workspace_clears_immediately_when_clean_and_prompts_when_unexported() {
        let mut ws = Workspace::new();
        assert_eq!(ws.request_reset_workspace(), ResetOutcome::AlreadyEmpty);

        // Clean workspace clears immediately.
        ws.import_batch(vec![loose_image(r"D:\a.jpg"), loose_image(r"D:\b.png")]);
        let clean = ws.request_reset_workspace();
        assert!(matches!(
            clean,
            ResetOutcome::Cleared { ref removed_doc_ids } if removed_doc_ids.len() == 2
        ));
        assert!(ws.is_empty());

        // Workspace with unexported docs prompts with exact total and unexported counts.
        ws.import_batch(vec![
            loose_image(r"D:\a.jpg"),
            loose_image(r"D:\b.png"),
            loose_image(r"D:\c.png"),
        ]);
        let a_id = ws.documents()[0].id.clone();
        let b_id = ws.documents()[1].id.clone();
        ws.document_mut(&a_id).unwrap().record_edit();
        ws.document_mut(&b_id).unwrap().record_edit();
        ws.document_mut(&b_id).unwrap().mark_exported();

        assert_eq!(
            ws.request_reset_workspace(),
            ResetOutcome::NeedsConfirm {
                total_count: 3,
                unexported_count: 1,
            }
        );
        assert_eq!(ws.len(), 3);

        let dropped = ws.confirm_reset_workspace();
        assert_eq!(dropped.len(), 3);
        assert!(ws.is_empty());
        assert_eq!(ws.active_document_id(), None);
    }

    #[test]
    fn mark_exported_version_keeps_mid_export_edits_unexported_and_tracks_edited_docs() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![loose_image(r"D:\a.jpg"), loose_image(r"D:\b.png")]);
        let a_id = ws.documents()[0].id.clone();
        let b_id = ws.documents()[1].id.clone();

        assert!(!ws.has_edited_documents());
        assert!(ws.edited_document_ids().is_empty());

        ws.document_mut(&a_id).unwrap().record_edit();
        let snapshot_v = ws.document(&a_id).unwrap().version;
        assert!(ws.has_edited_documents());
        assert_eq!(ws.edited_document_ids(), vec![a_id.clone()]);

        // Simulate user making another edit mid-export before export finishes
        ws.document_mut(&a_id).unwrap().record_edit();
        assert!(ws.mark_exported_version(&a_id, snapshot_v));

        let doc_a = ws.document(&a_id).unwrap();
        assert_eq!(doc_a.exported_version, Some(snapshot_v));
        assert_ne!(doc_a.version, snapshot_v);
        assert!(
            doc_a.is_unexported(),
            "edits made mid-export must keep document in Unexported State"
        );

        // Exporting at the latest version clears Unexported State while still edited
        let latest_v = doc_a.version;
        assert!(ws.mark_exported_version(&a_id, latest_v));
        assert!(!ws.document(&a_id).unwrap().is_unexported());
        assert!(ws.document(&a_id).unwrap().has_effective_edits());
        assert!(ws.has_edited_documents());

        // Unknown document ID returns false cleanly
        assert!(!ws.mark_exported_version("missing-id", 1));
        assert!(!ws.document(&b_id).unwrap().has_effective_edits());
    }
}
