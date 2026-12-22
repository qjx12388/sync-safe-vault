use crate::config::{build_ignore_matcher, is_ignored};
use crate::error::Result;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum FsSignal {
    Changed { paths: Vec<PathBuf> },
    Removed { paths: Vec<PathBuf> },
    RescanRequired,
}

#[derive(Debug)]
pub struct DebouncedBatch {
    pub changed_paths: Vec<PathBuf>,
    pub removed_paths: Vec<PathBuf>,
    pub rescan_required: bool,
}

/// Debouncer enforcing `idle_ms` (default 2s) and `max_wait_ms` (default 15s)
/// so continuous editing still checkpoints at least every 15s.
#[derive(Debug)]
pub struct EditDebouncer {
    idle: Duration,
    max_wait: Duration,
    pending_changed: HashSet<PathBuf>,
    pending_removed: HashSet<PathBuf>,
    rescan_required: bool,
    first_event_at: Option<Instant>,
    last_event_at: Option<Instant>,
}

impl EditDebouncer {
    pub fn new(idle_ms: u64, max_wait_ms: u64) -> Self {
        Self {
            idle: Duration::from_millis(idle_ms),
            max_wait: Duration::from_millis(max_wait_ms),
            pending_changed: HashSet::new(),
            pending_removed: HashSet::new(),
            rescan_required: false,
            first_event_at: None,
            last_event_at: None,
        }
    }

    pub fn push(&mut self, signal: FsSignal, now: Instant) {
        if self.first_event_at.is_none() {
            self.first_event_at = Some(now);
        }
        self.last_event_at = Some(now);
        match signal {
            FsSignal::Changed { paths } => {
                for p in paths {
                    self.pending_removed.remove(&p);
                    self.pending_changed.insert(p);
                }
            }
            FsSignal::Removed { paths } => {
                for p in paths {
                    self.pending_changed.remove(&p);
                    self.pending_removed.insert(p);
                }
            }
            FsSignal::RescanRequired => {
                self.rescan_required = true;
            }
        }
    }

    pub fn poll_flush(&mut self, now: Instant) -> Option<DebouncedBatch> {
        let first = self.first_event_at?;
        let last = self.last_event_at?;
        let idle_elapsed = now.saturating_duration_since(last) >= self.idle;
        let max_elapsed = now.saturating_duration_since(first) >= self.max_wait;
        if !idle_elapsed && !max_elapsed {
            return None;
        }
        self.first_event_at = None;
        self.last_event_at = None;
        let batch = DebouncedBatch {
            changed_paths: self.pending_changed.drain().collect(),
            removed_paths: self.pending_removed.drain().collect(),
            rescan_required: self.rescan_required,
        };
        self.rescan_required = false;
        Some(batch)
    }

    pub fn is_empty(&self) -> bool {
        self.pending_changed.is_empty() && self.pending_removed.is_empty() && !self.rescan_required
    }
}

pub struct RootWatcher {
    _watcher: RecommendedWatcher,
    pub rx: Receiver<FsSignal>,
    pub root: PathBuf,
}

impl RootWatcher {
    pub fn start(root: &Path, extra_ignores: &[String]) -> Result<Self> {
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let matcher = build_ignore_matcher(&canonical, extra_ignores)?;
        let (tx, rx) = mpsc::channel();
        let root_clone = canonical.clone();

        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                let _ = tx.send(FsSignal::RescanRequired);
                return;
            };
            let filtered: Vec<PathBuf> = event
                .paths
                .into_iter()
                .filter(|p| {
                    let rel = p
                        .strip_prefix(&root_clone)
                        .ok()
                        .map(|r| r.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    !rel.is_empty() && !is_ignored(&matcher, &rel)
                })
                .collect();

            match event.kind {
                EventKind::Remove(_) => {
                    if !filtered.is_empty() {
                        let _ = tx.send(FsSignal::Removed { paths: filtered });
                    }
                }
                EventKind::Create(_) | EventKind::Modify(_) => {
                    if !filtered.is_empty() {
                        let _ = tx.send(FsSignal::Changed { paths: filtered });
                    }
                }
                EventKind::Other => {
                    let _ = tx.send(FsSignal::RescanRequired);
                }
                _ => {}
            }
        })?;

        watcher.watch(&canonical, RecursiveMode::Recursive)?;
        Ok(Self {
            _watcher: watcher,
            rx,
            root: canonical,
        })
    }
}
