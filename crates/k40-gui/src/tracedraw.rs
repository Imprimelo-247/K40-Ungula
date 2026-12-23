//! Receives the designs exported by the TraceDraw plugin.
//!
//! The optional plugin in `Plugin/k40-ungula.js` writes the current page of
//! TraceDraw to the spool folder as `<name>-<time>.k40.svg` (or `.k40.dxf`).
//! This module watches that folder with the operating system's file notifier
//! (ReadDirectoryChangesW, inotify, FSEvents; no polling) and hands each
//! complete file to the application, which loads it as a design and, when
//! asked, sends it to the laser.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Suffixes of the files the TraceDraw plugin exports.
const JOB_SUFFIXES: [&str; 3] = [".k40.svg", ".k40.svgz", ".k40.dxf"];

/// The plugin shared in `Plugin/k40-ungula.js`, with the placeholder path.
pub const PLUGIN_TEMPLATE: &str = include_str!("../../../Plugin/k40-ungula.js");

/// The plugin source with `SPOOL_DIR` set to `dir`, ready to install in
/// TraceDraw (Tools > Plugins > Install Plugin). TraceDraw's scripts cannot
/// read files, so the folder is written into the plugin itself.
pub fn plugin_source_for(dir: &Path) -> String {
    let path = dir
        .display()
        .to_string()
        .replace('\\', "/")
        .replace('\'', "\\'");
    let mut out = String::with_capacity(PLUGIN_TEMPLATE.len() + path.len());
    for line in PLUGIN_TEMPLATE.lines() {
        if line.starts_with("const SPOOL_DIR = '") {
            out.push_str("const SPOOL_DIR = '");
            out.push_str(&path);
            out.push_str("';");
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// A file seen in the spool folder that may still be being written.
pub struct PendingFile {
    pub path: PathBuf,
    pub size: u64,
    pub since: Instant,
}

/// Watches the spool folder and queues the files the plugin exports.
pub struct SpoolWatcher {
    // Kept alive: dropping the watcher stops the notifications.
    _watcher: RecommendedWatcher,
    rx: Receiver<PathBuf>,
    dir: PathBuf,
}

impl SpoolWatcher {
    /// Starts watching `dir` (created when missing). `repaint` wakes the
    /// interface when a job file arrives.
    pub fn start(dir: &Path, repaint: impl Fn() + Send + 'static) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
        // Absolute paths so events and the watched files match, whatever the
        // current directory is. The folder is kept as given (not canonical)
        // because the app compares it with the configured one on every frame.
        let watch_dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            if !matches!(
                event.kind,
                notify::EventKind::Create(_) | notify::EventKind::Modify(_)
            ) {
                return;
            }
            for path in event.paths {
                if is_job_file(&path) {
                    let _ = tx.send(path);
                    repaint();
                }
            }
        })
        .map_err(|e| e.to_string())?;
        watcher
            .watch(&watch_dir, RecursiveMode::NonRecursive)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            _watcher: watcher,
            rx,
            dir: dir.to_path_buf(),
        })
    }

    /// Folder being watched.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Paths announced since the last call, without repeats.
    pub fn new_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        while let Ok(path) = self.rx.try_recv() {
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }
}

/// True for the file names the TraceDraw plugin writes (`*.k40.svg`,
/// `*.k40.svgz`, `*.k40.dxf`). Other files in the folder are ignored.
pub fn is_job_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    JOB_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

/// A free path in `dir` for a file called `name`, adding `-2`, `-3`… when
/// that name is taken.
pub fn unique_destination(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("trabajo");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    for index in 2..10_000u32 {
        let candidate = if ext.is_empty() {
            dir.join(format!("{}-{}", stem, index))
        } else {
            dir.join(format!("{}-{}.{}", stem, index, ext))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{}-{}", stem, std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_plugin_job_files_are_accepted() {
        assert!(is_job_file(Path::new("poster-123.k40.svg")));
        assert!(is_job_file(Path::new("POSTER.K40.DXF")));
        assert!(is_job_file(Path::new("a.k40.svgz")));
        assert!(!is_job_file(Path::new("poster.svg")));
        assert!(!is_job_file(Path::new("poster.dxf")));
        assert!(!is_job_file(Path::new("notas.k40.svg.txt")));
        assert!(!is_job_file(Path::new("")));
    }

    #[test]
    fn unique_destination_avoids_overwriting() {
        let dir = std::env::temp_dir().join(format!("k40-spool-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_destination(&dir, "job.k40.svg");
        assert_eq!(first, dir.join("job.k40.svg"));
        std::fs::write(&first, b"x").unwrap();
        let second = unique_destination(&dir, "job.k40.svg");
        assert_eq!(second, dir.join("job.k40-2.svg"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_reports_plugin_files_and_ignores_others() {
        let dir = std::env::temp_dir().join(format!("k40-watch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let watcher = SpoolWatcher::start(&dir, || {}).unwrap();
        // The folder is reported as given so the app's per-frame comparison
        // with the configured folder stays equal (no watcher restart loop).
        assert_eq!(watcher.dir(), dir.as_path());
        std::fs::write(dir.join("ignored.svg"), b"<svg/>").unwrap();
        std::fs::write(dir.join("job-1.k40.svg"), b"<svg/>").unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        let mut seen = Vec::new();
        while Instant::now() < deadline && !seen.iter().any(|p: &PathBuf| p.ends_with("job-1.k40.svg")) {
            seen.extend(watcher.new_files());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            seen.iter().any(|p| p.ends_with("job-1.k40.svg")),
            "expected the job file, got {seen:?}"
        );
        assert!(!seen.iter().any(|p| p.ends_with("ignored.svg")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generated_plugin_carries_the_chosen_folder() {
        let source = plugin_source_for(Path::new(r"C:\Users\Dante\AppData\Roaming\k40-ungula\spool"));
        assert!(source.contains(
            "const SPOOL_DIR = 'C:/Users/Dante/AppData/Roaming/k40-ungula/spool';"
        ));
        assert!(!source.contains("const SPOOL_DIR = 'C:/Users/CAMBIAR"));
        assert!(source.contains("const TraceDrawPlugin = {"));
        // One SPOOL_DIR line only; the rest of the plugin is untouched.
        assert_eq!(source.matches("const SPOOL_DIR = '").count(), 1);
        assert_eq!(
            source.matches("const TraceDrawPlugin = {").count(),
            PLUGIN_TEMPLATE.matches("const TraceDrawPlugin = {").count()
        );
    }
}
