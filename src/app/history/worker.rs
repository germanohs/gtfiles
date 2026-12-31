//! Um escritor em ordem de chegada e um leitor com conexão própria. Descartar
//! consultas intermediárias não descarta nem atrasa a fila de gravações.
use super::*;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, Sender},
};
use std::thread::{self, JoinHandle};
use store::Store;

pub(super) enum Write {
    Insert(Box<Record>),
    Erase(Erase),
    Stop,
}
enum Read {
    List(u64, Filter, usize),
    Details(u64, i64, usize, String),
    Stop,
}

pub enum Reply {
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
    path: PathBuf,
    db: Option<Store>,
    replies: Sender<Reply>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Worker {
    fn run<T>(&mut self, f: impl FnOnce(&mut Store) -> store::Result<T>) -> Result<T, String> {
        if self.db.is_none() {
            // Somente a criação inicial das conexões precisa ser coordenada.
            static OPEN: Mutex<()> = Mutex::new(());
            let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
            self.db = Some(Store::open(&self.path).map_err(|e| e.to_string())?);
        }
        f(self.db.as_mut().unwrap()).map_err(|e| e.to_string())
    }

    fn report(&self, reply: Reply) {
        if self.replies.send(reply).is_ok() {
            (self.notify)();
        }
    }

    fn writer(mut self, rx: Receiver<Write>) {
        for job in rx {
            let result = match job {
                Write::Insert(op) => self.run(|db| db.insert(&op)).map(|_| Reply::Saved),
                Write::Erase(what) => self.run(|db| db.erase(what)).map(|_| Reply::Erased),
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
        path: PathBuf,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (write, wr) = mpsc::channel();
        let (read, rd) = mpsc::channel();
        let (send, replies) = mpsc::channel();
        let notify = Arc::new(notify);
        let worker = || Worker {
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
                .spawn(move || writer.writer(wr))?,
            thread::Builder::new()
                .name("gt-history-read".into())
                .spawn(move || reader.reader(rd))?,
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

    pub fn erase(&self, what: Erase) -> bool {
        self.write.send(Write::Erase(what)).is_ok()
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
