use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) enum Visit {
    Open,
    Parent,
    Back,
    Forward,
    Refresh,
}

type Listing = Result<(Vec<FileEntry>, Option<u64>), i32>;

pub(super) struct Pending {
    location: String,
    visit: Visit,
    result: mpsc::Receiver<Listing>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        // Windows may still be inside a redirector call. Never wait for it.
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(super) struct DirectoryAccess {
    pub on_demand: bool,
    pub pending: Option<Pending>,
    workers: Arc<()>,
    #[cfg(test)]
    pub read: Option<Arc<dyn Fn(String) -> Listing + Send + Sync>>,
}

impl DirectoryAccess {
    pub fn new(on_demand: bool) -> Self {
        Self {
            on_demand,
            pending: None,
            workers: Arc::new(()),
            #[cfg(test)]
            read: None,
        }
    }
}

impl AppState {
    pub(super) fn start_directory(&mut self, target: &str, visit: Visit) -> bool {
        if !self.access.on_demand || target == fs::ROOTS_LOCATION || ftp::is_ftp_location(target) {
            return false;
        }
        self.dialog = DialogState::None;
        if Arc::strong_count(&self.access.workers) > 4 {
            self.status = "系统仍在处理先前的请求，请稍后手动打开".into();
            return true;
        }
        let worker = self.access.workers.clone();
        let location = target.to_owned();
        let (tx, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let parent = matches!(visit, Visit::Parent);
        #[cfg(test)]
        let read = self.access.read.clone();
        let spawned = thread::Builder::new()
            .name("directory".into())
            .spawn(move || {
                let _worker = worker;
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let mut parent_span = parent.then(|| Span::begin(Stage::Parent));
                let mut refresh = Span::begin(Stage::Refresh);
                #[cfg(test)]
                if let Some(read) = read {
                    let _ = tx.send(read(location));
                    return;
                }
                let listing = LocalFileSystem
                    .list_cancellable(&location, &stop)
                    .map_err(|e| e.code())
                    .map(|entries| {
                        let space = if stop.load(Ordering::Acquire) {
                            None
                        } else {
                            fs::get_free_space(&location)
                        };
                        (entries, space)
                    });
                refresh.code = listing.as_ref().err().copied().unwrap_or_default();
                if let Some(span) = &mut parent_span {
                    span.code = refresh.code;
                }
                let _ = tx.send(listing);
            });
        if spawned.is_err() {
            self.status = "无法启动目录读取任务".into();
            return true;
        }
        self.access.pending = Some(Pending {
            location: target.into(),
            visit,
            result,
            cancelled,
        });
        self.status = "正在连接并读取目录… B / Esc 取消".into();
        true
    }

    pub(super) fn poll_directory(&mut self) {
        let Some(pending) = &self.access.pending else {
            return;
        };
        let result = match pending.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(-1),
            Ok(value) => value,
        };
        let Some(pending) = self.access.pending.take() else {
            return;
        };
        let mut apply = Span::begin(Stage::ApplyListing);
        let (entries, space) = match result {
            Ok(data) => data,
            Err(code) => {
                apply.code = code;
                self.status = format!("打开失败（错误码 {code}），请检查连接或权限");
                return;
            }
        };
        // Commit pane, selection and both history stacks together only on success.
        let side = self.active_pane;
        let current = self.pane(side).navigation_snapshot();
        let snapshot = match pending.visit {
            Visit::Open | Visit::Parent => {
                self.push_navigation_history(side, &pending.location);
                None
            }
            Visit::Back => {
                let pane = self.pane_mut(side);
                pane.forward_history.push(current);
                pane.navigation_history.pop()
            }
            Visit::Forward => {
                let pane = self.pane_mut(side);
                pane.navigation_history.push(current);
                pane.forward_history.pop()
            }
            Visit::Refresh => None,
        };
        self.ftp_sessions.remove(&side);
        let pane = self.pane_mut(side);
        pane.current_location.clone_from(&pending.location);
        pane.cached_free_space = space;
        self.apply_listing(side, &pending.location, Ok(entries));
        if let Some(snapshot) = snapshot {
            self.pane_mut(side).restore_snapshot_position(snapshot);
        }
    }
}
