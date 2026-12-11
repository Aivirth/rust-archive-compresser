use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use walkdir::WalkDir;

const INDEX_UPDATE_INTERVAL: Duration = Duration::from_millis(90);
const PAUSE_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Debug)]
pub enum ScanMsg {
    Progress {
        index: usize,
        files: u64,
        bytes: u64,
    },
    Indexed {
        index: usize,
        files: u64,
        bytes: u64,
        warnings: usize,
        last_warning: Option<String>,
        error: Option<String>,
    },
    Done,
}

pub fn scan_folders(
    folders: Vec<(usize, PathBuf)>,
    tx: Sender<ScanMsg>,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
) {
    for (index, path) in folders {
        if !wait_while_paused(&cancel, &pause) {
            return;
        }

        let mut files = 0_u64;
        let mut bytes = 0_u64;
        let mut warnings = 0_usize;
        let mut last_warning = None;
        let mut root_error = None;
        let mut last_emit = Instant::now() - INDEX_UPDATE_INTERVAL;

        for entry in WalkDir::new(&path).follow_links(false).sort_by_file_name() {
            if !wait_while_paused(&cancel, &pause) {
                return;
            }

            match entry {
                Ok(entry) => {
                    let metadata = match fs::symlink_metadata(entry.path()) {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            warnings += 1;
                            last_warning =
                                Some(format!("Skipped {}: {error}", entry.path().display()));
                            continue;
                        }
                    };

                    if metadata.is_file() {
                        files += 1;
                        bytes = bytes.saturating_add(metadata.len());
                    }
                }
                Err(error) => {
                    if error.depth() == 0 {
                        root_error = Some(format!("Could not index {}: {error}", path.display()));
                    } else {
                        warnings += 1;
                        last_warning = Some(format!("Skipped unreadable entry: {error}"));
                    }
                }
            }

            if last_emit.elapsed() >= INDEX_UPDATE_INTERVAL {
                let _ = tx.send(ScanMsg::Progress {
                    index,
                    files,
                    bytes,
                });
                last_emit = Instant::now();
            }
        }

        if !wait_while_paused(&cancel, &pause) {
            return;
        }

        let _ = tx.send(ScanMsg::Indexed {
            index,
            files,
            bytes,
            warnings,
            last_warning,
            error: root_error,
        });
    }

    let _ = tx.send(ScanMsg::Done);
}

/// Blocks while the scan is paused. Returns `false` when the scan was canceled.
fn wait_while_paused(cancel: &AtomicBool, pause: &AtomicBool) -> bool {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if !pause.load(Ordering::Relaxed) {
            return true;
        }
        thread::sleep(PAUSE_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::mpsc;
    use std::thread;

    use tempfile::TempDir;

    fn fixture() -> (TempDir, PathBuf) {
        let temp = TempDir::new().unwrap();
        let folder = temp.path().join("photos");
        fs::create_dir_all(folder.join("nested")).unwrap();
        fs::write(folder.join("a.txt"), b"hello").unwrap();
        fs::write(folder.join("nested/b.txt"), b"world!").unwrap();
        (temp, folder)
    }

    #[test]
    fn reports_the_assigned_folder_indices() {
        let (_temp, folder) = fixture();
        let (tx, rx) = mpsc::channel();

        scan_folders(
            vec![(5, folder)],
            tx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );

        let messages: Vec<_> = rx.try_iter().collect();
        let indexed = messages
            .iter()
            .find_map(|message| match message {
                ScanMsg::Indexed {
                    index,
                    files,
                    bytes,
                    ..
                } => Some((*index, *files, *bytes)),
                _ => None,
            })
            .expect("expected an indexed folder");
        assert_eq!(indexed, (5, 2, 11));
        assert!(matches!(messages.last(), Some(ScanMsg::Done)));
    }

    #[test]
    fn paused_scan_waits_until_resumed() {
        let (_temp, folder) = fixture();
        let (tx, rx) = mpsc::channel();
        let pause = Arc::new(AtomicBool::new(true));
        let worker_pause = Arc::clone(&pause);

        let handle = thread::spawn(move || {
            scan_folders(
                vec![(0, folder)],
                tx,
                Arc::new(AtomicBool::new(false)),
                worker_pause,
            );
        });

        thread::sleep(Duration::from_millis(50));
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        pause.store(false, Ordering::Relaxed);
        let mut done = false;
        while let Ok(message) = rx.recv_timeout(Duration::from_secs(2)) {
            if matches!(message, ScanMsg::Done) {
                done = true;
                break;
            }
        }
        assert!(done, "scan did not finish after being resumed");
        handle.join().unwrap();
    }

    #[test]
    fn canceled_scan_stops_without_reporting_done() {
        let (_temp, folder) = fixture();
        let (tx, rx) = mpsc::channel();

        scan_folders(
            vec![(0, folder)],
            tx,
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(false)),
        );

        assert!(rx.try_iter().next().is_none());
    }
}
