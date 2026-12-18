//! Local diagnostics. All event fields are closed enums or numbers. Never log Debug
//! representations of actions, dialogs, paths, device names or application errors.
mod storage;

use serde::{Deserialize, Serialize};
use std::{
    io,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const STALL_MS: u64 = 1500;
static LOGGER: OnceLock<Logger> = OnceLock::new();

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Stage {
    Startup,
    Idle,
    Tasks,
    Input,
    Dispatch,
    Render,
    Parent,
    SaveSettings,
    Refresh,
    Enumerate,
    Sort,
    ApplyListing,
    Drives,
    DiskSpace,
    Shell,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Key {
    B,
    A,
    Y,
    RT,
    LB,
    RB,
    LeftThumb,
    Select,
    F1,
    F3,
    Up,
    Down,
    Left,
    Right,
    StickUp,
    StickDown,
    StickLeft,
    StickRight,
    Enter,
    Escape,
    Backspace,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Tab,
    Home,
    End,
    PageUp,
    PageDown,
    Start,
    F9,
    F10,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Navigation {
    Back,
    Parent,
    Forward,
    Open,
    Cancel,
    Up,
    Down,
    Left,
    Right,
    SwitchPane,
    Actions,
    Settings,
    Refresh,
    PageUp,
    PageDown,
    Home,
    End,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Modal {
    List,
    Message,
    Input,
    Confirmation,
    Actions,
    Settings,
    Favourites,
    ListDialog,
    Decompress,
    Sort,
    Progress,
    Help,
    Shell,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Shell {
    Requested,
    Loading,
    Ready,
    Foreground,
    Tracking,
    Submenu,
    Dismissed,
    Invoke,
    Complete,
    LostFocus,
    Timeout,
    Cancel,
    Failed,
    Busy,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Event {
    Started,
    Button {
        key: Key,
        down: bool,
        lag_ms: u64,
    },
    Gesture {
        decision: Navigation,
        held_ms: u64,
    },
    Dispatch(Navigation),
    Connected(bool),
    Focus(bool),
    Dialog(Modal),
    Begin(Stage),
    End {
        stage: Stage,
        elapsed_ms: u64,
        code: i32,
    },
    Shell {
        step: Shell,
        code: i32,
    },
    Stalled {
        stage: Stage,
        elapsed_ms: u64,
    },
    Recovered {
        stage: Stage,
        elapsed_ms: u64,
    },
    Dropped(u64),
}

pub fn directory() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("PadCommander-Legion-ZH");
    #[cfg(not(windows))]
    let base = crate::platform::config_dir();
    base.join("diagnostics")
}

struct Logger {
    ui: thread::ThreadId,
    start: Instant,
    beat: AtomicU64,
    stage: Mutex<Stage>,
    enabled: AtomicBool,
    dropped: AtomicU64,
    tx: SyncSender<Message>,
}

enum Message {
    Log(i64, Event),
    Export(SyncSender<io::Result<PathBuf>>),
}

impl Logger {
    fn emit(&self, event: Event) {
        if self.enabled.load(Ordering::Relaxed)
            && self
                .tx
                .try_send(Message::Log(chrono::Utc::now().timestamp_millis(), event))
                .is_err()
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn pulse(&self) {
        self.beat
            .store(self.start.elapsed().as_millis() as u64, Ordering::Release);
    }
}

pub fn init(enabled: bool) {
    let (tx, rx) = mpsc::sync_channel(512);
    if LOGGER
        .set(Logger {
            ui: thread::current().id(),
            start: Instant::now(),
            beat: AtomicU64::new(0),
            stage: Mutex::new(Stage::Startup),
            enabled: AtomicBool::new(enabled),
            dropped: AtomicU64::new(0),
            tx,
        })
        .is_err()
    {
        return;
    }
    let Some(logger) = LOGGER.get() else { return };
    let _ = thread::Builder::new()
        .name("diagnostics".into())
        .spawn(move || {
            storage::write_loop(logger, rx, directory());
        });
    let _ = thread::Builder::new()
        .name("ui-watchdog".into())
        .spawn(move || {
            let mut watch = Watch::default();
            loop {
                thread::sleep(Duration::from_millis(200));
                if !logger.enabled.load(Ordering::Acquire) {
                    watch = Watch::default();
                    continue;
                }
                let beat = logger.beat.load(Ordering::Acquire);
                let now = logger.start.elapsed().as_millis() as u64;
                let stage = *logger.stage.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(event) = watch.sample(now, beat, stage) {
                    logger.emit(event);
                }
            }
        });
    logger.emit(Event::Started);
}

pub fn enable(enabled: bool) {
    if let Some(logger) = LOGGER.get() {
        logger.pulse();
        logger.enabled.store(enabled, Ordering::Release);
        if enabled {
            logger.emit(Event::Started);
        }
    }
}

pub fn export() -> Option<Receiver<io::Result<PathBuf>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    LOGGER.get()?.tx.try_send(Message::Export(tx)).ok()?;
    Some(rx)
}

pub fn record(event: Event) {
    if let Some(logger) = LOGGER.get() {
        logger.emit(event);
    }
}

pub fn heartbeat() {
    if let Some(logger) = LOGGER.get() {
        logger.pulse();
    }
}

pub fn stage(stage: Stage) -> Stage {
    if let Some(logger) = LOGGER.get()
        && thread::current().id() == logger.ui
        && let Ok(mut current) = logger.stage.try_lock()
    {
        return std::mem::replace(&mut *current, stage);
    }
    Stage::Idle
}

#[derive(Default)]
struct Watch {
    stalled: Option<(u64, Stage)>,
}

impl Watch {
    fn sample(&mut self, now: u64, beat: u64, stage: Stage) -> Option<Event> {
        match self.stalled {
            Some((start, stage)) if beat > start => {
                self.stalled = None;
                Some(Event::Recovered {
                    stage,
                    elapsed_ms: beat - start,
                })
            }
            None if now.saturating_sub(beat) >= STALL_MS => {
                self.stalled = Some((beat, stage));
                Some(Event::Stalled {
                    stage,
                    elapsed_ms: now - beat,
                })
            }
            _ => None,
        }
    }
}

pub struct Span {
    start: Instant,
    stage: Stage,
    previous: Stage,
    pub code: i32,
}

impl Span {
    pub fn begin(name: Stage) -> Self {
        let previous = stage(name);
        record(Event::Begin(name));
        Self {
            start: Instant::now(),
            stage: name,
            previous,
            code: 0,
        }
    }

    pub fn error(&mut self, error: &io::Error) {
        self.code = error.raw_os_error().unwrap_or(-1);
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        record(Event::End {
            stage: self.stage,
            elapsed_ms: self.start.elapsed().as_millis() as u64,
            code: self.code,
        });
        stage(self.previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_and_writer_survive_a_slow_ui_and_export_after_restart() {
        // Isolate the process-global logger and leave the writer running at exit.
        if std::env::var_os("PAD_TEST_DIAGNOSTICS").is_none() {
            let dir = tempfile::tempdir().unwrap();
            for session in ["stall", "restart"] {
                let result = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "diagnostics::tests::watchdog_and_writer_survive_a_slow_ui_and_export_after_restart"])
                    .env("PAD_TEST_DIAGNOSTICS", session)
                    .env("LOCALAPPDATA", dir.path())
                    .env("XDG_CONFIG_HOME", dir.path())
                    .status().unwrap();
                assert!(result.success());
            }
            return;
        }

        init(true);
        let snapshot = || {
            let file = export()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap();
            std::fs::read_to_string(file).unwrap()
        };
        if std::env::var("PAD_TEST_DIAGNOSTICS").unwrap() == "stall" {
            heartbeat();
            let span = Span::begin(Stage::Parent);
            thread::spawn(|| {
                let _disk = Span::begin(Stage::DiskSpace);
            })
            .join()
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(6);
            while !snapshot().contains("Stalled") {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(100));
            }
            drop(span);
            heartbeat();
            while !snapshot().contains("Recovered") {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(50));
            }
            enable(false);
            record(Event::Focus(false));
        }
        let data = snapshot();
        assert!(data.contains("\"Stalled\":{\"stage\":\"Parent\""));
        assert!(data.contains("\"Recovered\":{\"stage\":\"Parent\""));
        assert!(!data.contains("Focus"));
        assert!(data.lines().any(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            let end = &row["event"]["End"];
            end["stage"] == "Parent" && end["elapsed_ms"].as_u64().unwrap() >= STALL_MS
        }));
        if std::env::var("PAD_TEST_DIAGNOSTICS").unwrap() == "restart" {
            assert_eq!(data.matches("Started").count(), 2);
        }
    }

    #[test]
    fn watchdog_marks_one_stall_and_recovers_with_original_stage_and_duration() {
        let mut watch = Watch::default();
        assert_eq!(watch.sample(1550, 100, Stage::Refresh), None);
        assert_eq!(
            watch.sample(1600, 100, Stage::Enumerate),
            Some(Event::Stalled {
                stage: Stage::Enumerate,
                elapsed_ms: 1500
            })
        );
        assert_eq!(watch.sample(4100, 100, Stage::Idle), None);
        assert_eq!(
            watch.sample(4400, 4300, Stage::Idle),
            Some(Event::Recovered {
                stage: Stage::Enumerate,
                elapsed_ms: 4200
            })
        );
        assert_eq!(watch.sample(4500, 4400, Stage::Idle), None);
    }

    #[test]
    fn disabled_logger_skips_events_and_a_full_queue_drops_without_waiting() {
        let (tx, rx) = mpsc::sync_channel(1);
        let logger = Logger {
            ui: thread::current().id(),
            start: Instant::now(),
            beat: AtomicU64::new(0),
            stage: Mutex::new(Stage::Startup),
            enabled: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
            tx,
        };
        logger.emit(Event::Started);
        assert!(rx.try_recv().is_err());
        logger.enabled.store(true, Ordering::Release);
        logger.emit(Event::Started);
        logger.emit(Event::Focus(false));
        assert_eq!(logger.dropped.load(Ordering::Relaxed), 1);
        assert!(matches!(rx.try_recv(), Ok(Message::Log(_, Event::Started))));
    }
}
