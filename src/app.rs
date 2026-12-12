use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::TableState;

use crate::archive::{
    ArchiveFormat, ArchiveOptions, ArchiveTask, Compression, WorkerMsg, run_worker,
};
use crate::scan::{self, ScanMsg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Indexing,
    Selecting,
    Running,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Ready,
    Queued,
    Running,
    Done,
    Failed,
    Canceled,
    Skipped,
}

pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub files: u64,
    pub bytes: u64,
    pub selected: bool,
    pub status: Status,
    pub done_bytes: u64,
    pub current_file: Option<String>,
    pub output: Option<PathBuf>,
    pub output_bytes: u64,
    pub duration: Option<Duration>,
    pub archive_error: Option<String>,
    pub scan_error: Option<String>,
    pub warnings: usize,
    pub last_warning: Option<String>,
    pub scan_warnings: usize,
    pub scan_last_warning: Option<String>,
    pub started_at: Option<Instant>,
}

impl Folder {
    fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self {
            name,
            path,
            files: 0,
            bytes: 0,
            selected: false,
            status: Status::Waiting,
            done_bytes: 0,
            current_file: None,
            output: None,
            output_bytes: 0,
            duration: None,
            archive_error: None,
            scan_error: None,
            warnings: 0,
            last_warning: None,
            scan_warnings: 0,
            scan_last_warning: None,
            started_at: None,
        }
    }

    pub fn total_warnings(&self) -> usize {
        self.scan_warnings + self.warnings
    }

    pub fn ratio(&self) -> f64 {
        if self.bytes == 0 {
            matches!(self.status, Status::Done).into()
        } else {
            (self.done_bytes as f64 / self.bytes as f64).clamp(0.0, 1.0)
        }
    }

    pub fn problem(&self) -> Option<&str> {
        self.archive_error.as_deref().or(self.scan_error.as_deref())
    }

    pub fn warning_text(&self) -> Option<&str> {
        self.last_warning
            .as_deref()
            .or(self.scan_last_warning.as_deref())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub format: ArchiveFormat,
    pub compression: Compression,
    pub overwrite: bool,
    pub include_root: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathTarget {
    Root,
    Output,
}

pub struct PathEditor {
    pub target: PathTarget,
    pub input: Vec<char>,
    pub cursor: usize,
    pub error: Option<String>,
}

/// A settings change requested by the interface.
///
/// Path actions are added in issue 03, once the inline inputs exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    SetFormat(ArchiveFormat),
    SetCompression(Compression),
    ToggleIncludeRoot,
    ToggleOverwrite,
    Start,
    Cancel,
    ToggleScanPause,
    StopScan,
    ResetForSelection,
}

impl PathEditor {
    fn new(target: PathTarget, value: &str) -> Self {
        let input = value.chars().collect::<Vec<_>>();
        Self {
            target,
            cursor: input.len(),
            input,
            error: None,
        }
    }

    pub fn text(&self) -> String {
        self.input.iter().collect()
    }

    fn insert(&mut self, character: char) {
        self.input.insert(self.cursor, character);
        self.cursor += 1;
    }

    fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.input.remove(self.cursor);
        }
    }

    fn delete(&mut self) {
        if self.cursor < self.input.len() {
            self.input.remove(self.cursor);
        }
    }

    fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.input.len());
    }

    fn home(&mut self) {
        self.cursor = 0;
    }

    fn end(&mut self) {
        self.cursor = self.input.len();
    }

    fn clear(&mut self) {
        self.input.clear();
        self.cursor = 0;
    }
}

pub struct App {
    pub root: PathBuf,
    pub output_dir: PathBuf,
    pub folders: Vec<Folder>,
    pub phase: Phase,
    pub format: ArchiveFormat,
    pub compression: Compression,
    pub overwrite: bool,
    pub include_root: bool,
    pub cursor: usize,
    pub table_state: TableState,
    pub notice: Option<String>,
    pub path_editor: Option<PathEditor>,
    pub tick: u64,
    pub current_index: Option<usize>,
    pub cancel_requested: bool,
    pub scan_paused: bool,
    pub scan_interrupted: bool,
    pub should_quit: bool,
    pub run_started: Option<Instant>,
    pub run_finished: Option<Instant>,
    pub run_total_bytes: u64,
    pub run_folder_count: usize,
    pub active_indices: Vec<usize>,

    cancel: Arc<AtomicBool>,
    scan_pause: Arc<AtomicBool>,
    scan_rx: Receiver<ScanMsg>,
    scan_thread: Option<JoinHandle<()>>,
    archive_rx: Option<Receiver<WorkerMsg>>,
    archive_thread: Option<JoinHandle<()>>,
    quit_after_finish: bool,
}

pub fn discover_folders(root: &Path, output_dir: &Path) -> Result<Vec<PathBuf>> {
    let excluded = if output_dir != root && output_dir.starts_with(root) {
        output_dir
            .strip_prefix(root)
            .ok()
            .and_then(|relative| relative.components().next())
            .map(|component| component.as_os_str().to_owned())
    } else {
        None
    };

    let mut folders = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("could not read {}", root.display()))? {
        let entry =
            entry.with_context(|| format!("could not read an entry in {}", root.display()))?;
        let file_type = entry
            .file_type()
            .with_context(|| format!("could not inspect {}", entry.path().display()))?;
        if !file_type.is_dir() {
            continue;
        }
        if excluded
            .as_ref()
            .is_some_and(|excluded| excluded == &entry.file_name())
        {
            continue;
        }
        folders.push(entry.path());
    }

    folders.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });

    if folders.is_empty() {
        bail!(
            "no first-level folders found in {} (the output folder is excluded)",
            root.display()
        );
    }

    Ok(folders)
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn same_folder_paths(paths: &[PathBuf], folders: &[Folder]) -> bool {
    paths.len() == folders.len()
        && paths
            .iter()
            .zip(folders)
            .all(|(path, folder)| path == &folder.path)
}

fn resolve_path(input: &str, home: Option<&Path>, cwd: &Path) -> Result<PathBuf> {
    let input = input.trim();
    if input.is_empty() {
        bail!("enter a folder path");
    }

    let path = if input == "~" {
        home.context("HOME is not set; enter an absolute path")?
            .to_path_buf()
    } else if let Some(rest) = input.strip_prefix("~/") {
        home.context("HOME is not set; enter an absolute path")?
            .join(rest)
    } else {
        PathBuf::from(input)
    };

    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(cwd.join(path))
    }
}

fn spawn_scan(
    folders: Vec<(usize, PathBuf)>,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
) -> Result<(Receiver<ScanMsg>, JoinHandle<()>)> {
    let (scan_tx, scan_rx) = mpsc::channel();
    let handle = thread::Builder::new()
        .name("folder-indexer".to_owned())
        .spawn(move || scan::scan_folders(folders, scan_tx, cancel, pause))
        .context("could not start folder indexer")?;
    Ok((scan_rx, handle))
}

impl App {
    pub fn new(
        root: PathBuf,
        output_dir: PathBuf,
        folder_paths: Vec<PathBuf>,
        settings: Settings,
    ) -> Result<Self> {
        let folders = folder_paths
            .into_iter()
            .map(Folder::new)
            .collect::<Vec<_>>();
        let entries = folders
            .iter()
            .enumerate()
            .map(|(index, folder)| (index, folder.path.clone()))
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let scan_pause = Arc::new(AtomicBool::new(false));
        let (scan_rx, scan_thread) =
            spawn_scan(entries, Arc::clone(&cancel), Arc::clone(&scan_pause))?;

        let mut table_state = TableState::default();
        table_state.select(Some(0));

        Ok(Self {
            root,
            output_dir,
            folders,
            phase: Phase::Indexing,
            format: settings.format,
            compression: settings.compression,
            overwrite: settings.overwrite,
            include_root: settings.include_root,
            cursor: 0,
            table_state,
            notice: None,
            path_editor: None,
            tick: 0,
            current_index: None,
            cancel_requested: false,
            scan_paused: false,
            scan_interrupted: false,
            should_quit: false,
            run_started: None,
            run_finished: None,
            run_total_bytes: 0,
            run_folder_count: 0,
            active_indices: Vec::new(),
            cancel,
            scan_pause,
            scan_rx,
            scan_thread: Some(scan_thread),
            archive_rx: None,
            archive_thread: None,
            quit_after_finish: false,
        })
    }

    pub fn on_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.poll_scan();
        self.poll_archive();
    }

    /// Apply a settings or action request from the interface.
    ///
    /// Informational results are stored in [`App::notice`]; `Err` is reserved
    /// for path changes, which arrive in issue 03.
    pub fn apply_action(&mut self, action: UiAction) -> Result<()> {
        match action {
            UiAction::SetFormat(format) => {
                if self.phase == Phase::Selecting {
                    self.format = format;
                    self.notice = None;
                }
            }
            UiAction::SetCompression(compression) => {
                if self.phase != Phase::Selecting {
                    return Ok(());
                }
                if self.format == ArchiveFormat::Zip {
                    self.compression = compression;
                    self.notice = None;
                } else {
                    self.notice = Some(
                        "Compression applies to ZIP only; tar.gz always uses gzip.".to_owned(),
                    );
                }
            }
            UiAction::ToggleIncludeRoot => {
                if self.phase == Phase::Selecting {
                    self.include_root = !self.include_root;
                    self.notice = None;
                }
            }
            UiAction::ToggleOverwrite => {
                if self.phase == Phase::Selecting {
                    self.overwrite = !self.overwrite;
                    self.notice = None;
                }
            }
            UiAction::Start => {
                if self.phase == Phase::Selecting {
                    self.start_run();
                }
            }
            UiAction::Cancel => {
                if self.phase == Phase::Running {
                    self.request_cancel(false);
                }
            }
            UiAction::ToggleScanPause => self.toggle_scan_pause(),
            UiAction::StopScan => self.request_scan_interrupt(),
            UiAction::ResetForSelection => {
                if self.phase == Phase::Finished {
                    self.reset_for_selection();
                }
            }
        }

        Ok(())
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }

        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);

        if self.path_editor.is_some() {
            self.handle_path_editor_key(key, ctrl_c);
            return;
        }

        match self.phase {
            Phase::Indexing => self.handle_indexing_key(key, ctrl_c),
            Phase::Selecting => self.handle_selecting_key(key, ctrl_c),
            Phase::Running => self.handle_running_key(key, ctrl_c),
            Phase::Finished => self.handle_finished_key(key, ctrl_c),
        }
    }

    fn handle_indexing_key(&mut self, key: KeyEvent, ctrl_c: bool) {
        if ctrl_c {
            self.should_quit = true;
            return;
        }

        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('p') | KeyCode::Char(' ') => {
                let _ = self.apply_action(UiAction::ToggleScanPause);
            }
            KeyCode::Esc => {
                let _ = self.apply_action(UiAction::StopScan);
            }
            _ => {}
        }
    }

    fn toggle_scan_pause(&mut self) {
        if self.phase != Phase::Indexing || self.scan_interrupted {
            return;
        }
        self.scan_paused = !self.scan_paused;
        self.scan_pause.store(self.scan_paused, Ordering::Relaxed);
        self.notice = Some(if self.scan_paused {
            "Scan paused — press p or space to resume, esc to stop scanning.".to_owned()
        } else {
            "Scan resumed.".to_owned()
        });
    }

    fn request_scan_interrupt(&mut self) {
        if self.phase != Phase::Indexing || self.scan_interrupted {
            return;
        }
        self.scan_interrupted = true;
        self.scan_paused = false;
        self.scan_pause.store(false, Ordering::Relaxed);
        self.cancel.store(true, Ordering::Relaxed);
        self.notice = Some("Stopping the scan — folders indexed so far are kept…".to_owned());
    }

    fn resume_scan(&mut self) {
        if self.phase != Phase::Selecting {
            return;
        }

        let entries = self
            .folders
            .iter()
            .enumerate()
            .filter(|(_, folder)| folder.status == Status::Waiting)
            .map(|(index, folder)| (index, folder.path.clone()))
            .collect::<Vec<_>>();

        if entries.is_empty() {
            self.notice = Some("Every folder is already scanned.".to_owned());
            return;
        }

        self.cancel.store(false, Ordering::Relaxed);
        self.scan_pause.store(false, Ordering::Relaxed);
        self.scan_paused = false;
        self.scan_interrupted = false;

        match spawn_scan(
            entries,
            Arc::clone(&self.cancel),
            Arc::clone(&self.scan_pause),
        ) {
            Ok((scan_rx, scan_thread)) => {
                self.scan_rx = scan_rx;
                self.scan_thread = Some(scan_thread);
                self.phase = Phase::Indexing;
                self.notice = None;
            }
            Err(error) => {
                self.notice = Some(format!("Could not resume the scan: {error:#}"));
            }
        }
    }

    fn handle_selecting_key(&mut self, key: KeyEvent, ctrl_c: bool) {
        if key.code == KeyCode::Char('q') || ctrl_c {
            self.should_quit = true;
            return;
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Home | KeyCode::Char('g') => self.set_cursor(0),
            KeyCode::End | KeyCode::Char('G') => {
                if !self.folders.is_empty() {
                    self.set_cursor(self.folders.len() - 1);
                }
            }
            KeyCode::Char(' ') => {
                if let Some(folder) = self.folders.get(self.cursor)
                    && folder.status == Status::Waiting
                {
                    self.notice = Some(
                        "This folder has not been scanned yet — press s to resume the scan."
                            .to_owned(),
                    );
                    return;
                }
                if let Some(folder) = self.folders.get_mut(self.cursor)
                    && folder.scan_error.is_none()
                {
                    folder.selected = !folder.selected;
                    self.notice = None;
                }
            }
            KeyCode::Char('a') => {
                self.select_all(true);
                self.notice = None;
            }
            KeyCode::Char('n') => {
                self.select_all(false);
                self.notice = None;
            }
            KeyCode::Char('f') => {
                let _ = self.apply_action(UiAction::SetFormat(self.format.next()));
            }
            KeyCode::Char('c') => {
                let _ = self.apply_action(UiAction::SetCompression(self.compression.next()));
            }
            KeyCode::Char('b') => {
                let _ = self.apply_action(UiAction::ToggleIncludeRoot);
            }
            KeyCode::Char('o') => {
                let _ = self.apply_action(UiAction::ToggleOverwrite);
            }
            KeyCode::Char('d') => self.open_path_editor(PathTarget::Output),
            KeyCode::Char('r') => self.open_path_editor(PathTarget::Root),
            KeyCode::Char('s') => self.resume_scan(),
            KeyCode::Enter => {
                let _ = self.apply_action(UiAction::Start);
            }
            _ => {}
        }
    }

    fn open_path_editor(&mut self, target: PathTarget) {
        let value = match target {
            PathTarget::Root => &self.root,
            PathTarget::Output => &self.output_dir,
        };
        self.path_editor = Some(PathEditor::new(target, &value.display().to_string()));
        self.notice = None;
    }

    fn handle_path_editor_key(&mut self, key: KeyEvent, ctrl_c: bool) {
        if ctrl_c {
            self.path_editor = None;
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.path_editor = None;
                return;
            }
            KeyCode::Enter => {
                self.apply_path_editor();
                return;
            }
            _ => {}
        }

        let Some(editor) = self.path_editor.as_mut() else {
            return;
        };

        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Backspace => editor.backspace(),
            KeyCode::Delete => editor.delete(),
            KeyCode::Left => editor.left(),
            KeyCode::Right => editor.right(),
            KeyCode::Home => editor.home(),
            KeyCode::End => editor.end(),
            KeyCode::Char('a') if control => editor.home(),
            KeyCode::Char('e') if control => editor.end(),
            KeyCode::Char('u') if control => editor.clear(),
            KeyCode::Char(character) if !control && !alt => editor.insert(character),
            _ => {}
        }
    }

    fn apply_path_editor(&mut self) {
        let Some((target, input)) = self
            .path_editor
            .as_ref()
            .map(|editor| (editor.target, editor.text()))
        else {
            return;
        };

        let result = match target {
            PathTarget::Root => self.change_root(&input),
            PathTarget::Output => self.change_output_dir(&input),
        };
        match result {
            Ok(notice) => {
                self.path_editor = None;
                self.notice = Some(notice);
            }
            Err(error) => {
                if let Some(editor) = self.path_editor.as_mut() {
                    editor.error = Some(format!("{error:#}"));
                }
            }
        }
    }

    fn change_output_dir(&mut self, input: &str) -> Result<String> {
        let requested = self.resolve_input(input)?;
        fs::create_dir_all(&requested)
            .with_context(|| format!("could not create {}", requested.display()))?;
        let output_dir = fs::canonicalize(&requested)
            .with_context(|| format!("could not open {}", requested.display()))?;
        if !output_dir.is_dir() {
            bail!("{} is not a folder", output_dir.display());
        }

        let paths = discover_folders(&self.root, &output_dir)?;
        let same_folders = same_folder_paths(&paths, &self.folders);
        let unchanged = output_dir == self.output_dir && same_folders;

        if same_folders {
            self.output_dir = output_dir;
        } else {
            self.restart_indexing(paths)?;
            self.output_dir = output_dir;
        }

        Ok(if unchanged {
            format!("Output is already {}", self.output_dir.display())
        } else if same_folders {
            format!("Output set to {}", self.output_dir.display())
        } else {
            format!(
                "Output set to {} — reindexing because the folder list changed.",
                self.output_dir.display()
            )
        })
    }

    fn change_root(&mut self, input: &str) -> Result<String> {
        let requested = self.resolve_input(input)?;
        let root = fs::canonicalize(&requested)
            .with_context(|| format!("could not open {}", requested.display()))?;
        if !root.is_dir() {
            bail!("{} is not a folder", root.display());
        }

        let output_follows_root = self.output_dir == self.root.join("archives");
        let mut output_dir = if output_follows_root {
            root.join("archives")
        } else {
            self.output_dir.clone()
        };
        let paths = discover_folders(&root, &output_dir)?;

        if output_follows_root && output_dir != self.output_dir {
            fs::create_dir_all(&output_dir)
                .with_context(|| format!("could not create {}", output_dir.display()))?;
            output_dir = fs::canonicalize(&output_dir)
                .with_context(|| format!("could not open {}", output_dir.display()))?;
        }

        let same_folders = same_folder_paths(&paths, &self.folders);
        if root == self.root && output_dir == self.output_dir && same_folders {
            return Ok(format!("Root is already {}", self.root.display()));
        }

        self.restart_indexing(paths)?;
        self.root = root;
        self.output_dir = output_dir;
        Ok(format!(
            "Root set to {} — reindexing folders.",
            self.root.display()
        ))
    }

    fn resolve_input(&self, input: &str) -> Result<PathBuf> {
        resolve_path(
            input,
            home_dir().as_deref(),
            &env::current_dir().context("could not determine the current folder")?,
        )
    }

    fn restart_indexing(&mut self, paths: Vec<PathBuf>) -> Result<()> {
        if let Some(handle) = self.scan_thread.take() {
            self.cancel.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
        self.cancel.store(false, Ordering::Relaxed);
        self.scan_pause.store(false, Ordering::Relaxed);

        let folders = paths.into_iter().map(Folder::new).collect::<Vec<_>>();
        let entries = folders
            .iter()
            .enumerate()
            .map(|(index, folder)| (index, folder.path.clone()))
            .collect();
        let (scan_rx, scan_thread) = spawn_scan(
            entries,
            Arc::clone(&self.cancel),
            Arc::clone(&self.scan_pause),
        )?;

        self.folders = folders;
        self.scan_rx = scan_rx;
        self.scan_thread = Some(scan_thread);
        self.phase = Phase::Indexing;
        self.cursor = 0;
        self.table_state.select(Some(0));
        self.active_indices.clear();
        self.current_index = None;
        self.cancel_requested = false;
        self.scan_paused = false;
        self.scan_interrupted = false;
        self.run_started = None;
        self.run_finished = None;
        self.run_total_bytes = 0;
        self.run_folder_count = 0;
        self.quit_after_finish = false;
        Ok(())
    }

    fn handle_running_key(&mut self, key: KeyEvent, ctrl_c: bool) {
        match key.code {
            KeyCode::Esc => {
                let _ = self.apply_action(UiAction::Cancel);
            }
            KeyCode::Char('q') => self.request_cancel(true),
            KeyCode::Char('c') if ctrl_c => self.request_cancel(true),
            _ => {}
        }
    }

    fn handle_finished_key(&mut self, key: KeyEvent, ctrl_c: bool) {
        if key.code == KeyCode::Char('q') || ctrl_c {
            self.should_quit = true;
            return;
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Home | KeyCode::Char('g') => self.set_cursor(0),
            KeyCode::End | KeyCode::Char('G') => {
                if !self.folders.is_empty() {
                    self.set_cursor(self.folders.len() - 1);
                }
            }
            KeyCode::Enter => {
                let _ = self.apply_action(UiAction::ResetForSelection);
            }
            _ => {}
        }
    }

    fn move_cursor(&mut self, delta: isize) {
        if self.folders.is_empty() {
            return;
        }
        let last = self.folders.len() - 1;
        let next = if delta.is_negative() {
            self.cursor.saturating_sub(delta.unsigned_abs())
        } else {
            (self.cursor + delta as usize).min(last)
        };
        self.set_cursor(next);
    }

    fn set_cursor(&mut self, index: usize) {
        if self.folders.is_empty() {
            return;
        }
        self.cursor = index.min(self.folders.len() - 1);
        self.table_state.select(Some(self.cursor));
    }

    fn select_all(&mut self, selected: bool) {
        for folder in &mut self.folders {
            if folder.scan_error.is_none() && folder.status != Status::Waiting {
                folder.selected = selected;
            }
        }
    }

    fn start_run(&mut self) {
        let selected = self
            .folders
            .iter()
            .enumerate()
            .filter(|(_, folder)| {
                folder.selected && folder.scan_error.is_none() && folder.status != Status::Waiting
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();

        if selected.is_empty() {
            self.notice = Some(if self.has_unscanned() {
                "Nothing selected — press s to resume scanning, then choose folders.".to_owned()
            } else {
                "Select at least one folder with space.".to_owned()
            });
            return;
        }

        self.phase = Phase::Running;
        self.cancel.store(false, Ordering::Relaxed);
        self.cancel_requested = false;
        self.quit_after_finish = false;
        self.notice = None;
        self.current_index = None;
        self.run_started = Some(Instant::now());
        self.run_finished = None;
        self.run_total_bytes = 0;
        self.run_folder_count = selected.len();
        self.active_indices = selected.clone();

        for folder in &mut self.folders {
            folder.done_bytes = 0;
            folder.current_file = None;
            folder.output = None;
            folder.output_bytes = 0;
            folder.duration = None;
            folder.archive_error = None;
            folder.warnings = 0;
            folder.last_warning = None;
            folder.started_at = None;
            if folder.scan_error.is_some() {
                folder.status = Status::Failed;
                folder.selected = false;
            } else if folder.selected {
                folder.status = Status::Queued;
            } else {
                folder.status = Status::Skipped;
            }
        }

        let mut tasks = Vec::with_capacity(selected.len());
        for &index in &selected {
            let folder = &self.folders[index];
            self.run_total_bytes = self.run_total_bytes.saturating_add(folder.bytes);
            tasks.push(ArchiveTask {
                name: folder.name.clone(),
                source: folder.path.clone(),
            });
        }

        let options = ArchiveOptions {
            output_dir: self.output_dir.clone(),
            format: self.format,
            compression: self.compression,
            overwrite: self.overwrite,
            include_root: self.include_root,
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::clone(&self.cancel);
        match thread::Builder::new()
            .name("archiver".to_owned())
            .spawn(move || run_worker(tasks, options, tx, cancel))
        {
            Ok(handle) => {
                self.archive_thread = Some(handle);
                self.archive_rx = Some(rx);
                if let Some(&first) = self.active_indices.first() {
                    self.table_state.select(Some(first));
                }
            }
            Err(error) => {
                self.phase = Phase::Selecting;
                self.notice = Some(format!("Could not start archive worker: {error}"));
                for &index in &self.active_indices {
                    self.folders[index].status = Status::Ready;
                }
                self.active_indices.clear();
            }
        }
    }

    fn request_cancel(&mut self, quit_after_finish: bool) {
        if quit_after_finish {
            self.quit_after_finish = true;
        }
        if self.cancel_requested {
            return;
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel_requested = true;
        self.notice = Some("Cancelling — finishing the current chunk safely…".to_owned());
    }

    fn reset_for_selection(&mut self) {
        self.phase = Phase::Selecting;
        self.active_indices.clear();
        self.current_index = None;
        self.cancel_requested = false;
        self.cancel.store(false, Ordering::Relaxed);
        self.run_started = None;
        self.run_finished = None;
        self.run_total_bytes = 0;
        self.run_folder_count = 0;
        self.quit_after_finish = false;
        self.notice = None;

        for folder in &mut self.folders {
            folder.done_bytes = 0;
            folder.current_file = None;
            folder.output = None;
            folder.output_bytes = 0;
            folder.duration = None;
            folder.archive_error = None;
            folder.warnings = 0;
            folder.last_warning = None;
            folder.started_at = None;
            if folder.scan_error.is_some() {
                folder.status = Status::Failed;
                folder.selected = false;
            } else {
                folder.status = Status::Ready;
            }
        }

        if !self.folders.is_empty() {
            self.cursor = self.cursor.min(self.folders.len() - 1);
        }
        self.table_state.select(Some(self.cursor));
    }

    fn poll_scan(&mut self) {
        if self.phase != Phase::Indexing {
            return;
        }

        let mut done = false;
        let mut disconnected = false;
        loop {
            match self.scan_rx.try_recv() {
                Ok(ScanMsg::Progress {
                    index,
                    files,
                    bytes,
                }) => {
                    if let Some(folder) = self.folders.get_mut(index) {
                        folder.files = folder.files.max(files);
                        folder.bytes = folder.bytes.max(bytes);
                    }
                }
                Ok(ScanMsg::Indexed {
                    index,
                    files,
                    bytes,
                    warnings,
                    last_warning,
                    error,
                }) => {
                    if let Some(folder) = self.folders.get_mut(index) {
                        folder.files = files;
                        folder.bytes = bytes;
                        folder.scan_warnings = warnings;
                        folder.scan_last_warning = last_warning;
                        folder.scan_error = error;
                        if folder.scan_error.is_some() {
                            folder.status = Status::Failed;
                            folder.selected = false;
                        } else {
                            folder.status = Status::Ready;
                            folder.selected = true;
                        }
                    }
                }
                Ok(ScanMsg::Done) => {
                    done = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }

        if done || disconnected {
            if let Some(handle) = self.scan_thread.take() {
                let _ = handle.join();
            }

            if done {
                self.scan_interrupted = false;
            }

            if self.scan_interrupted {
                self.finish_interrupted_scan();
                return;
            }

            self.phase = Phase::Selecting;
            self.scan_paused = false;
            self.scan_pause.store(false, Ordering::Relaxed);
            self.cancel.store(false, Ordering::Relaxed);
            self.table_state.select(Some(0));
            self.cursor = 0;

            if disconnected {
                self.notice = Some("Folder indexer stopped unexpectedly.".to_owned());
                for folder in &mut self.folders {
                    if folder.status == Status::Waiting {
                        folder.status = Status::Failed;
                        folder.scan_error =
                            Some("Folder was not indexed before the indexer stopped.".to_owned());
                        folder.selected = false;
                    }
                }
            } else {
                let errors = self
                    .folders
                    .iter()
                    .filter(|folder| folder.scan_error.is_some())
                    .count();
                if errors > 0 {
                    self.notice = Some(format!(
                        "{errors} folder{} could not be indexed and {} unselected.",
                        if errors == 1 { "" } else { "s" },
                        if errors == 1 { "was" } else { "were" }
                    ));
                }
            }
        }
    }

    fn finish_interrupted_scan(&mut self) {
        self.phase = Phase::Selecting;
        self.scan_interrupted = false;
        self.scan_paused = false;
        self.scan_pause.store(false, Ordering::Relaxed);
        self.cancel.store(false, Ordering::Relaxed);
        self.table_state.select(Some(0));
        self.cursor = 0;

        let remaining = self
            .folders
            .iter()
            .filter(|folder| folder.status == Status::Waiting)
            .count();
        let indexed = self.folders.len() - remaining;

        for folder in &mut self.folders {
            if folder.status == Status::Waiting {
                // The interrupted folder only has partial counts; drop them so the
                // list does not present them as final sizes.
                folder.files = 0;
                folder.bytes = 0;
                folder.selected = false;
            }
        }

        self.notice = Some(if remaining == 0 {
            "Scan stopped — all folders were indexed.".to_owned()
        } else {
            format!(
                "Scan stopped after {indexed} of {} folders — press s to resume the remaining {remaining}.",
                self.folders.len()
            )
        });
    }

    fn poll_archive(&mut self) {
        if self.phase != Phase::Running {
            return;
        }

        let mut all_done = None;
        let mut disconnected = false;
        loop {
            let message = {
                let Some(receiver) = self.archive_rx.as_ref() else {
                    break;
                };
                receiver.try_recv()
            };

            match message {
                Ok(WorkerMsg::Started { index, output }) => {
                    if let Some(folder_index) = self.active_indices.get(index).copied() {
                        let folder = &mut self.folders[folder_index];
                        folder.status = Status::Running;
                        folder.started_at = Some(Instant::now());
                        folder.output = Some(output);
                        self.current_index = Some(folder_index);
                        self.table_state.select(Some(folder_index));
                    }
                }
                Ok(WorkerMsg::Progress {
                    index,
                    done_bytes,
                    current_file,
                }) => {
                    if let Some(folder_index) = self.active_indices.get(index).copied() {
                        let folder = &mut self.folders[folder_index];
                        folder.done_bytes = done_bytes;
                        folder.current_file = current_file;
                        if folder.status == Status::Queued {
                            folder.status = Status::Running;
                            folder.started_at = Some(Instant::now());
                            self.current_index = Some(folder_index);
                        }
                    }
                }
                Ok(WorkerMsg::FolderFinished {
                    index,
                    output,
                    output_bytes,
                    duration,
                    warnings,
                    last_warning,
                }) => {
                    if let Some(folder_index) = self.active_indices.get(index).copied() {
                        let folder = &mut self.folders[folder_index];
                        folder.status = Status::Done;
                        folder.done_bytes = folder.bytes;
                        folder.current_file = None;
                        folder.output = Some(output);
                        folder.output_bytes = output_bytes;
                        folder.duration = Some(duration);
                        folder.warnings = warnings;
                        folder.last_warning = last_warning;
                        folder.started_at = None;
                        self.current_index = None;
                    }
                }
                Ok(WorkerMsg::FolderFailed {
                    index,
                    error,
                    warnings,
                    last_warning,
                }) => {
                    if let Some(folder_index) = self.active_indices.get(index).copied() {
                        let folder = &mut self.folders[folder_index];
                        folder.status = Status::Failed;
                        folder.archive_error = Some(error);
                        folder.warnings = warnings;
                        folder.last_warning = last_warning;
                        folder.current_file = None;
                        folder.started_at = None;
                        self.current_index = None;
                    }
                }
                Ok(WorkerMsg::FolderCanceled { index }) => {
                    if let Some(folder_index) = self.active_indices.get(index).copied() {
                        let folder = &mut self.folders[folder_index];
                        folder.status = Status::Canceled;
                        folder.current_file = None;
                        folder.started_at = None;
                        self.current_index = None;
                    }
                }
                Ok(WorkerMsg::AllDone { canceled }) => {
                    all_done = Some(canceled);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }

        if let Some(canceled) = all_done {
            for folder in &mut self.folders {
                if folder.status == Status::Queued {
                    if canceled {
                        folder.status = Status::Canceled;
                    } else {
                        folder.status = Status::Failed;
                        folder.archive_error =
                            Some("The archive worker ended before this folder.".to_owned());
                    }
                }
            }
            self.finish_archive(canceled, None);
        } else if disconnected {
            self.fail_disconnected_archive();
        }
    }

    fn finish_archive(&mut self, canceled: bool, fatal: Option<String>) {
        if let Some(handle) = self.archive_thread.take() {
            let _ = handle.join();
        }
        self.archive_rx = None;
        self.phase = Phase::Finished;
        self.run_finished = Some(Instant::now());
        self.current_index = None;
        self.cancel_requested = false;

        if let Some(error) = fatal {
            self.notice = Some(error);
        } else if canceled {
            self.notice = Some("Archive canceled. Finished folders were kept.".to_owned());
        }

        if let Some(index) = self
            .folders
            .iter()
            .position(|folder| matches!(folder.status, Status::Failed | Status::Canceled))
        {
            self.cursor = index;
        }
        if !self.folders.is_empty() {
            self.cursor = self.cursor.min(self.folders.len() - 1);
            self.table_state.select(Some(self.cursor));
        }

        if self.quit_after_finish {
            self.should_quit = true;
        }
    }

    fn fail_disconnected_archive(&mut self) {
        for folder in &mut self.folders {
            if matches!(folder.status, Status::Running | Status::Queued) {
                folder.status = Status::Failed;
                folder.archive_error = Some("The archive worker stopped unexpectedly.".to_owned());
                folder.current_file = None;
                folder.started_at = None;
            }
        }
        self.finish_archive(
            true,
            Some("Archive worker stopped unexpectedly.".to_owned()),
        );
    }

    pub fn shutdown(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.scan_pause.store(false, Ordering::Relaxed);
        if let Some(handle) = self.scan_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.archive_thread.take() {
            let _ = handle.join();
        }
    }

    pub fn selected_count(&self) -> usize {
        self.folders
            .iter()
            .filter(|folder| folder.selected && folder.scan_error.is_none())
            .count()
    }

    pub fn has_unscanned(&self) -> bool {
        self.folders
            .iter()
            .any(|folder| folder.status == Status::Waiting)
    }

    pub fn selected_bytes(&self) -> u64 {
        self.folders
            .iter()
            .filter(|folder| folder.selected && folder.scan_error.is_none())
            .fold(0, |total, folder| total.saturating_add(folder.bytes))
    }

    pub fn run_processed_bytes(&self) -> u64 {
        self.active_indices
            .iter()
            .filter_map(|index| self.folders.get(*index))
            .filter(|folder| !matches!(folder.status, Status::Queued | Status::Skipped))
            .fold(0, |total, folder| total.saturating_add(folder.done_bytes))
    }

    pub fn run_finished_folders(&self) -> usize {
        self.active_indices
            .iter()
            .filter_map(|index| self.folders.get(*index))
            .filter(|folder| {
                matches!(
                    folder.status,
                    Status::Done | Status::Failed | Status::Canceled
                )
            })
            .count()
    }

    pub fn overall_ratio(&self) -> f64 {
        if self.run_total_bytes > 0 {
            (self.run_processed_bytes() as f64 / self.run_total_bytes as f64).clamp(0.0, 1.0)
        } else if self.run_folder_count > 0 {
            (self.run_finished_folders() as f64 / self.run_folder_count as f64).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn run_elapsed(&self) -> Duration {
        self.run_started
            .map(|started| {
                self.run_finished
                    .unwrap_or_else(Instant::now)
                    .saturating_duration_since(started)
            })
            .unwrap_or_default()
    }

    pub fn throughput(&self) -> f64 {
        let elapsed = self.run_elapsed().as_secs_f64();
        if elapsed > 0.05 {
            self.run_processed_bytes() as f64 / elapsed
        } else {
            0.0
        }
    }

    pub fn eta(&self) -> Option<Duration> {
        let speed = self.throughput();
        if speed < 1.0 {
            return None;
        }
        let remaining = self
            .run_total_bytes
            .saturating_sub(self.run_processed_bytes());
        Some(Duration::from_secs_f64(remaining as f64 / speed))
    }

    pub fn focused(&self) -> Option<&Folder> {
        self.folders.get(self.cursor)
    }

    pub fn done_count(&self) -> usize {
        self.active_indices
            .iter()
            .filter_map(|index| self.folders.get(*index))
            .filter(|folder| folder.status == Status::Done)
            .count()
    }

    pub fn failed_count(&self) -> usize {
        self.active_indices
            .iter()
            .filter_map(|index| self.folders.get(*index))
            .filter(|folder| matches!(folder.status, Status::Failed | Status::Canceled))
            .count()
    }

    pub fn output_name_preview(&self, folder: &Folder) -> String {
        let filename = format!("{}.{}", folder.name, self.format.extension());
        self.output_dir.join(filename).display().to_string()
    }

    pub fn active_running_folder(&self) -> Option<&Folder> {
        self.current_index.and_then(|index| self.folders.get(index))
    }

    pub fn spinner(&self) -> char {
        const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
        FRAMES[(self.tick as usize / 2) % FRAMES.len()]
    }

    pub fn scan_position(&self) -> (usize, usize) {
        let positioned = self
            .folders
            .iter()
            .filter(|folder| !matches!(folder.status, Status::Waiting))
            .count();
        (positioned.min(self.folders.len()), self.folders.len())
    }

    pub fn scan_totals(&self) -> (u64, u64) {
        self.folders.iter().fold((0, 0), |(files, bytes), folder| {
            (
                files.saturating_add(folder.files),
                bytes.saturating_add(folder.bytes),
            )
        })
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.scan_pause.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use tempfile::TempDir;

    #[test]
    fn discovers_folders_and_excludes_direct_output() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(root.join("beta")).unwrap();
        fs::create_dir_all(root.join("alpha")).unwrap();
        fs::create_dir_all(root.join("archives")).unwrap();
        fs::write(root.join("loose-file.txt"), b"ignored").unwrap();

        let folders = discover_folders(&root, &root.join("archives")).unwrap();
        let names = folders
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(names, ["alpha", "beta"]);
    }

    #[test]
    fn path_editor_edits_at_cursor() {
        let mut editor = PathEditor::new(PathTarget::Output, "abcd");
        editor.left();
        editor.left();
        editor.insert('X');
        assert_eq!(editor.text(), "abXcd");
        assert_eq!(editor.cursor, 3);

        editor.backspace();
        assert_eq!(editor.text(), "abcd");

        editor.delete();
        assert_eq!(editor.text(), "abd");

        editor.home();
        editor.insert('>');
        assert_eq!(editor.text(), ">abd");
        editor.end();
        assert_eq!(editor.cursor, 4);

        editor.clear();
        assert_eq!(editor.text(), "");
        assert_eq!(editor.cursor, 0);
    }

    #[test]
    fn resolves_paths() {
        let home = Path::new("/home/me");
        let cwd = Path::new("/work");
        assert_eq!(
            resolve_path("~/backups", Some(home), cwd).unwrap(),
            PathBuf::from("/home/me/backups")
        );
        assert_eq!(
            resolve_path("~", Some(home), cwd).unwrap(),
            PathBuf::from("/home/me")
        );
        assert_eq!(
            resolve_path("/mnt/backups", Some(home), cwd).unwrap(),
            PathBuf::from("/mnt/backups")
        );
        assert_eq!(
            resolve_path("backups", Some(home), cwd).unwrap(),
            PathBuf::from("/work/backups")
        );
        assert!(resolve_path("   ", Some(home), cwd).is_err());
    }

    #[test]
    fn excludes_top_level_parent_of_nested_output() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(root.join("photos")).unwrap();
        fs::create_dir_all(root.join("photos/backups")).unwrap();
        fs::create_dir_all(root.join("notes")).unwrap();

        let folders = discover_folders(&root, &root.join("photos/backups")).unwrap();
        let names = folders
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(names, ["notes"]);
    }

    fn app_in(phase: Phase) -> App {
        let mut app = App::new(
            PathBuf::from("/tmp/archive-compresser-test-root"),
            PathBuf::from("/tmp/archive-compresser-test-root/archives"),
            Vec::new(),
            Settings {
                format: ArchiveFormat::Zip,
                compression: Compression::Deflate,
                overwrite: false,
                include_root: true,
            },
        )
        .unwrap();
        app.shutdown();
        app.phase = phase;
        app
    }

    #[test]
    fn settings_actions_only_apply_while_selecting() {
        let mut app = app_in(Phase::Selecting);

        app.apply_action(UiAction::SetFormat(ArchiveFormat::TarGz))
            .unwrap();
        assert_eq!(app.format, ArchiveFormat::TarGz);

        app.apply_action(UiAction::ToggleIncludeRoot).unwrap();
        assert!(!app.include_root);
        app.apply_action(UiAction::ToggleOverwrite).unwrap();
        assert!(app.overwrite);

        app.phase = Phase::Running;
        app.apply_action(UiAction::SetFormat(ArchiveFormat::Zip))
            .unwrap();
        app.apply_action(UiAction::ToggleIncludeRoot).unwrap();
        assert_eq!(app.format, ArchiveFormat::TarGz);
        assert!(!app.include_root);
    }

    #[test]
    fn compression_applies_to_zip_only() {
        let mut app = app_in(Phase::Selecting);

        app.apply_action(UiAction::SetCompression(Compression::Store))
            .unwrap();
        assert_eq!(app.compression, Compression::Store);

        app.apply_action(UiAction::SetFormat(ArchiveFormat::TarGz))
            .unwrap();
        app.apply_action(UiAction::SetCompression(Compression::Deflate))
            .unwrap();
        assert_eq!(app.compression, Compression::Store);
        assert!(
            app.notice
                .as_deref()
                .is_some_and(|notice| notice.contains("tar.gz"))
        );
    }

    #[test]
    fn start_without_selection_keeps_selecting_with_a_notice() {
        let mut app = app_in(Phase::Selecting);

        app.apply_action(UiAction::Start).unwrap();

        assert_eq!(app.phase, Phase::Selecting);
        assert!(app.notice.is_some());
    }

    #[test]
    fn reset_returns_finished_to_selecting() {
        let mut app = app_in(Phase::Finished);

        app.apply_action(UiAction::ResetForSelection).unwrap();

        assert_eq!(app.phase, Phase::Selecting);
    }
}
