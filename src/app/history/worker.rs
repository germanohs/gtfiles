//! Um escritor em ordem de chegada e um leitor com conexão própria. Descartar
//! consultas intermediárias não descarta nem atrasa a fila de gravações.
use super::*;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, Sender},
};
use std::thread::{self, JoinHandle};
use store::Store;

pub struct Location {
    pub path: PathBuf,
    pub days: u32,
    pub legacy: Option<PathBuf>,
}

impl From<PathBuf> for Location {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            days: 0,
            legacy: None,
        }
    }
}

pub(super) enum Write {
    Configure(Option<String>, u32),
    Insert(Box<Record>),
    Erase(PathBuf, Erase),
    Stop,
}
enum Read {
    List(u64, Filter, usize),
    Details(u64, i64, usize, String),
    Stop,
}

pub enum Reply {
    Configured(Result<(PathBuf, Option<String>, u32), String>),
    Expired,
    Saved,
    Erased,
    WriteFailed(String),
    List(u64, Result<Page<Summary>, String>),
    Details(u64, Result<Page<Line>, String>),
}

pub struct History {
    pub path: PathBuf,
    write: Sender<Write>,
    read: Sender<Read>,
    replies: Receiver<Reply>,
    handles: Vec<JoinHandle<()>>,
}

struct Worker {
    active: Arc<Mutex<Location>>,
    path: PathBuf,
    db: Option<Store>,
    replies: Sender<Reply>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Worker {
    fn run<T>(&mut self, f: impl FnOnce(&mut Store) -> store::Result<T>) -> Result<T, String> {
        {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if self.db.is_none() || self.path != active.path {
                self.db = Some(
                    Store::open_from(&active.path, active.legacy.as_deref())
                        .map_err(|e| e.to_string())?,
                );
                self.path.clone_from(&active.path);
            }
        }
        f(self.db.as_mut().unwrap()).map_err(|e| e.to_string())
    }

    fn report(&self, reply: Reply) {
        if self.replies.send(reply).is_ok() {
            (self.notify)();
        }
    }

    fn configure(&mut self, mut next: Location) -> store::Result<()> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let source = if active.path.try_exists()? {
            Some(active.path.as_path())
        } else {
            active.legacy.as_deref()
        };
        let db = Store::open_from(&next.path, source)?;
        db.expire(next.days, Timestamp::now())?;
        self.db = Some(db);
        self.path.clone_from(&next.path);
        next.legacy = None;
        *active = next;
        Ok(())
    }

    fn cleanup(&mut self, days: u32) {
        if days == 0 {
            return;
        }
        match self.run(|db| db.expire(days, Timestamp::now())) {
            Ok(0) => (),
            Ok(_) => self.report(Reply::Expired),
            Err(e) => self.report(Reply::WriteFailed(e)),
        }
    }

    fn writer(mut self, rx: Receiver<Write>, mut days: u32, ready: Sender<()>) {
        self.cleanup(days);
        let _ = ready.send(());
        let interval = Duration::from_secs(3600);
        let mut last = Instant::now();
        loop {
            if last.elapsed() >= interval {
                self.cleanup(days);
                last = Instant::now();
            }
            let job = match rx.recv_timeout(interval.saturating_sub(last.elapsed())) {
                Ok(job) => job,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
            let result = match job {
                Write::Configure(folder, limit) => {
                    let next =
                        crate::app::settings_store::history_location(folder.as_deref(), limit);
                    let result = self
                        .configure(next)
                        .map(|()| {
                            days = limit;
                            (self.path.clone(), folder, days)
                        })
                        .map_err(|e| e.to_string());
                    Ok(Reply::Configured(result))
                }
                Write::Insert(op) => self.run(|db| db.insert(&op)).map(|_| Reply::Saved),
                Write::Erase(path, what) if path == self.path => {
                    self.run(|db| db.erase(what)).map(|_| Reply::Erased)
                }
                Write::Erase(..) => {
                    Err(t!("A pasta do histórico mudou.", "History folder changed.").into())
                }
                Write::Stop => break,
            };
            self.report(result.unwrap_or_else(Reply::WriteFailed));
        }
    }

    fn reader(mut self, rx: Receiver<Read>) {
        while let Ok(mut job) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                job = newer;
            }
            let result = match job {
                Read::List(v, q, page) => Reply::List(v, self.run(|db| db.list(&q, page))),
                Read::Details(v, id, page, text) => {
                    Reply::Details(v, self.run(|db| db.details(id, page, &text)))
                }
                Read::Stop => break,
            };
            self.report(result);
        }
    }
}

impl History {
    pub fn start(
        location: impl Into<Location>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let location = location.into();
        let path = location.path.clone();
        let days = location.days;
        let active = Arc::new(Mutex::new(location));
        let (ready, initialized) = mpsc::channel();
        let (write, wr) = mpsc::channel();
        let (read, rd) = mpsc::channel();
        let (send, replies) = mpsc::channel();
        let notify = Arc::new(notify);
        let worker = || Worker {
            active: active.clone(),
            path: path.clone(),
            db: None,
            replies: send.clone(),
            notify: notify.clone(),
        };
        let writer = worker();
        let reader = worker();
        let handles = vec![
            thread::Builder::new()
                .name("gt-history-save".into())
                .spawn(move || writer.writer(wr, days, ready))?,
            thread::Builder::new()
                .name("gt-history-read".into())
                .spawn(move || {
                    if initialized.recv().is_ok() {
                        reader.reader(rd)
                    }
                })?,
        ];
        Ok(Self {
            path,
            write,
            read,
            replies,
            handles,
        })
    }

    pub fn ticket(&self, kind: Kind) -> Ticket {
        Ticket {
            send: self.write.clone(),
            start: Instant::now(),
            record: Record::new(kind),
        }
    }

    pub fn list(&self, version: u64, query: Filter, page: usize) -> bool {
        self.read.send(Read::List(version, query, page)).is_ok()
    }

    pub fn details(&self, version: u64, id: i64, page: usize, text: String) -> bool {
        self.read
            .send(Read::Details(version, id, page, text))
            .is_ok()
    }

    pub fn configure(&self, folder: Option<String>, days: u32) -> bool {
        self.write.send(Write::Configure(folder, days)).is_ok()
    }

    pub fn erase(&self, what: Erase) -> bool {
        self.write
            .send(Write::Erase(self.path.clone(), what))
            .is_ok()
    }

    pub fn replies(&self) -> impl Iterator<Item = Reply> + '_ {
        self.replies.try_iter()
    }
}

impl Drop for History {
    fn drop(&mut self) {
        let _ = self.read.send(Read::Stop);
        let _ = self.write.send(Write::Stop);
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}
