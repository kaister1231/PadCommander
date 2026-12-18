use super::{Event, Logger, Message};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::PathBuf,
    sync::{atomic::Ordering, mpsc::Receiver},
    time::{Duration, Instant},
};

const LIMIT: u64 = 512 * 1024;
const RATE: usize = 160;

#[derive(Serialize, Deserialize)]
struct Record {
    utc_ms: i64,
    version: String,
    build: Option<String>,
    session: u64,
    event: Event,
}

struct Store {
    dir: PathBuf,
    session: u64,
    file: Option<File>,
    size: u64,
    limit: u64,
}

impl Store {
    fn new(dir: PathBuf, session: u64) -> Self {
        Self {
            dir,
            session,
            file: None,
            size: 0,
            limit: LIMIT,
        }
    }

    fn sessions(&self) -> io::Result<Vec<u64>> {
        let mut ids = vec![];
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(id) = name
                .strip_prefix("session-")
                .and_then(|s| s.strip_suffix(".jsonl").or_else(|| s.strip_suffix(".old")))
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            if entry.file_type()?.is_file() {
                ids.push(id);
            }
        }
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        Ok(ids)
    }

    fn append(&mut self, utc_ms: i64, event: Event) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(&Record {
            utc_ms,
            version: env!("CARGO_PKG_VERSION").into(),
            build: option_env!("GITHUB_SHA")
                .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(|s| s[..8].into()),
            session: self.session,
            event,
        })?;
        bytes.push(b'\n');
        let path = self.dir.join(format!("session-{}.jsonl", self.session));
        if self.file.is_none() {
            fs::create_dir_all(&self.dir)?;
            for id in self
                .sessions()?
                .into_iter()
                .filter(|id| *id != self.session)
                .skip(1)
            {
                for suffix in ["old", "jsonl"] {
                    let _ = fs::remove_file(self.dir.join(format!("session-{id}.{suffix}")));
                }
            }
            let file = OpenOptions::new().append(true).create(true).open(&path)?;
            self.size = file.metadata()?.len();
            self.file = Some(file);
        }
        if self.size + bytes.len() as u64 > self.limit {
            self.file.take();
            fs::rename(&path, path.with_extension("old"))?;
            self.file = Some(File::create_new(&path)?);
            self.size = 0;
        }
        let file = self.file.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        // No userspace buffering: a force-quit should lose at most pending events.
        file.write_all(&bytes)?;
        self.size += bytes.len() as u64;
        if matches!(event, Event::Stalled { .. }) {
            file.sync_data()?;
        }
        Ok(())
    }

    fn export(&self) -> io::Result<PathBuf> {
        let mut ids = self.sessions()?;
        if ids.contains(&self.session) {
            ids.retain(|id| *id != self.session);
            ids.insert(0, self.session);
        }
        ids.truncate(2);
        let out = self.dir.join("PadCommander-diagnostics.jsonl");
        let mut output = Vec::new();
        for id in ids.into_iter().rev() {
            for suffix in ["old", "jsonl"] {
                let path = self.dir.join(format!("session-{id}.{suffix}"));
                let meta = match path.symlink_metadata() {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    result => result?,
                };
                if !meta.is_file() {
                    continue;
                }
                let mut bytes = Vec::new();
                File::open(path)?.take(self.limit).read_to_end(&mut bytes)?;
                for line in bytes.split(|b| *b == b'\n') {
                    // Re-encode only known fields, skipping torn writes and foreign content.
                    let Ok(row) = serde_json::from_slice::<Record>(line) else {
                        continue;
                    };
                    if row.session != id
                        || row.version.len() > 32
                        || !row.version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                        || row.build.as_ref().is_some_and(|s| {
                            s.len() > 40 || !s.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                    {
                        continue;
                    }
                    serde_json::to_writer(&mut output, &row)?;
                    output.push(b'\n');
                }
            }
        }
        if output.is_empty() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(&self.dir)?;
        temp.write_all(&output)?;
        temp.as_file().sync_data()?;
        temp.persist(&out).map_err(|e| e.error)?;
        Ok(out)
    }
}

pub(super) fn write_loop(logger: &Logger, rx: Receiver<Message>, dir: PathBuf) {
    let mut store = Store::new(dir, chrono::Utc::now().timestamp_micros() as u64);
    let mut window = Instant::now();
    let mut remaining = RATE;
    let mut retry = window;
    while let Ok(msg) = rx.recv() {
        let (time, event) = match msg {
            Message::Export(reply) => {
                let _ = reply.try_send(store.export());
                continue;
            }
            Message::Log(time, event) => (time, event),
        };
        if !logger.enabled.load(Ordering::Acquire) || Instant::now() < retry {
            continue;
        }
        if window.elapsed() >= Duration::from_secs(1) {
            remaining = RATE;
            window = Instant::now();
            let dropped = logger.dropped.swap(0, Ordering::Relaxed);
            if dropped > 0 {
                let _ = store.append(time, Event::Dropped(dropped));
            }
        }
        if remaining == 0 && !matches!(event, Event::Stalled { .. } | Event::Recovered { .. }) {
            logger.dropped.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        remaining = remaining.saturating_sub(1);
        if store.append(time, event).is_err() {
            store.file.take();
            retry = Instant::now() + Duration::from_secs(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::{Span, Stage};

    #[test]
    fn rotation_keeps_two_bounded_sessions_even_after_a_torn_write() {
        let dir = tempfile::tempdir().unwrap();
        for session in 1..=3 {
            let mut store = Store::new(dir.path().into(), session);
            store.limit = 400;
            for time in 0..50 {
                store.append(time, Event::Started).unwrap();
            }
            store.file.take();
            for suffix in ["old", "jsonl"] {
                let path = dir.path().join(format!("session-{session}.{suffix}"));
                assert!(path.metadata().unwrap().len() <= store.limit);
            }
            if session == 2 {
                OpenOptions::new()
                    .append(true)
                    .open(dir.path().join("session-2.jsonl"))
                    .unwrap()
                    .write_all(b"{\"utc_ms\":")
                    .unwrap();
            }
            if session == 3 {
                assert_eq!(store.sessions().unwrap(), vec![3, 2]);
                let data = fs::read_to_string(store.export().unwrap()).unwrap();
                let rows: Vec<Record> = data
                    .lines()
                    .map(|s| serde_json::from_str(s).unwrap())
                    .collect();
                assert_eq!(rows.first().unwrap().session, 2);
                assert_eq!(rows.last().unwrap().session, 3);
                assert_eq!(rows.last().unwrap().utc_ms, 49);
            }
        }
    }

    #[test]
    fn export_only_allows_structured_metadata_and_numeric_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(dir.path().into(), 1);
        assert!(store.export().is_err());
        let secret = r"ftp://alice:password@host/C:/秘密文件.txt";
        let mut span = Span::begin(Stage::Enumerate);
        span.error(&io::Error::other(secret));
        store
            .append(
                11,
                Event::End {
                    stage: Stage::Enumerate,
                    elapsed_ms: 123,
                    code: span.code,
                },
            )
            .unwrap();
        let path = dir.path().join("session-1.jsonl");
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains(secret));
        let mut row: serde_json::Value = serde_json::from_str(&raw).unwrap();
        row["input"] = secret.into();
        let file = store.file.as_mut().unwrap();
        writeln!(file, "{row}").unwrap();
        row["version"] = secret.into();
        writeln!(file, "{row}").unwrap();
        writeln!(file, "{secret}").unwrap();
        let text = fs::read_to_string(store.export().unwrap()).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains(secret));
        assert!(!text.contains("input"));
        assert!(text.contains("\"code\":-1"));
        assert!(text.contains("\"elapsed_ms\":123"));
    }
}
