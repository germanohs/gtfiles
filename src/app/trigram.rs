//! Optional Linux index. A segment stores file identities followed by one bitmap
//! per hashed trigram. A lookup reads only the columns needed by the query.
//! Collisions only add candidates. Hits always go through the normal reader.
use crate::app::content_reader::{ResolvedEncoding, detect_encoding};
use std::{
    collections::HashMap,
    fs::{self, File, Metadata, OpenOptions},
    hash::{Hash, Hasher},
    io::{self, Read, Seek, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const BINS: usize = 8192;
const LIMIT: usize = 150_000;
const SEGMENTS: usize = 12;
type Key = [u64; 5];
type Row = [u64; BINS / 64];
type PendingRows = Mutex<Vec<(Key, Box<Row>)>>;
fn key(m: &Metadata) -> Key {
    [
        m.dev(),
        m.ino(),
        m.len(),
        m.ctime() as u64,
        m.ctime_nsec() as u64,
    ]
}
fn bin(v: &[u8]) -> usize {
    let n = u32::from_le_bytes([
        v[0].to_ascii_lowercase(),
        v[1].to_ascii_lowercase(),
        v[2].to_ascii_lowercase(),
        0,
    ]);
    (n.wrapping_mul(0x9e3779b1) >> 19) as usize
}
pub struct Index {
    base: PathBuf,
    columns: Vec<usize>,
    candidates: HashMap<Key, bool>,
    updates: Vec<PendingRows>,
    remaining: AtomicUsize,
    segment: usize,
    compact: bool,
}
impl Index {
    pub fn open(root: &Path, text: &str, workers: usize) -> Option<Self> {
        if !text.is_ascii() || text.len() < 3 {
            return None;
        }
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))?;
        let root = root.canonicalize().ok()?;
        let dir = cache.join("gtfiles-trigrams-v1");
        if dir.starts_with(&root) || !dir.is_absolute() {
            return None;
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .ok()?;
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir()
            || meta.mode() & 0o077 != 0
            || meta.uid() != unsafe { libc::geteuid() }
            || dir.canonicalize().ok()?.starts_with(&root)
        {
            return None;
        }
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        root.hash(&mut hash);
        Some(Self::load(
            dir.join(format!("{:016x}", hash.finish())),
            text,
            workers,
        ))
    }

    fn load(base: PathBuf, text: &str, workers: usize) -> Self {
        let mut columns: Vec<_> = text.as_bytes().windows(3).take(64).map(bin).collect();
        columns.sort_unstable();
        columns.dedup();
        let mut candidates = HashMap::new();
        let mut segment = 0;
        for i in 0..SEGMENTS {
            let path = base.with_extension(i.to_string());
            let Ok(mut file) = File::open(path) else {
                break;
            };
            if read_segment(&mut file, &columns, &mut candidates).is_err() {
                break;
            }
            segment += 1;
        }
        // Compact on the next run. Only live files are read again.
        let compact = segment == SEGMENTS;
        if compact {
            candidates.clear();
            segment = 0;
        }
        Self {
            base,
            columns,
            remaining: AtomicUsize::new(LIMIT.saturating_sub(candidates.len())),
            candidates,
            updates: (0..workers).map(|_| Mutex::default()).collect(),
            segment,
            compact,
        }
    }

    pub fn possible(&self, path: &Path, meta: &Metadata, worker: usize) -> bool {
        if meta.len() == 0 || meta.len() > 1024 * 1024 {
            return true;
        }
        let id = key(meta);
        if let Some(hit) = self.candidates.get(&id) {
            return *hit;
        }
        if self.remaining.load(Ordering::Relaxed) == 0 {
            return true;
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        else {
            return true;
        };
        if !file.metadata().is_ok_and(|m| m.is_file() && key(&m) == id) {
            return true;
        }
        let mut data = Vec::with_capacity(meta.len() as usize);
        if (&file).take(meta.len() + 1).read_to_end(&mut data).ok() != Some(meta.len() as usize)
            || !file.metadata().is_ok_and(|m| key(&m) == id)
            || data.contains(&0)
            || !matches!(
                detect_encoding(&data[..data.len().min(65536)]),
                Ok((
                    ResolvedEncoding::Utf8 | ResolvedEncoding::Iso88591 | ResolvedEncoding::Ibm850,
                    _
                ))
            )
        {
            return true;
        }
        if self
            .remaining
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_err()
        {
            return true;
        }
        let mut row = Box::new([0; BINS / 64]);
        for v in data.windows(3) {
            let b = bin(v);
            row[b / 64] |= 1u64 << (b % 64);
        }
        let hit = self
            .columns
            .iter()
            .all(|&b| row[b / 64] & (1u64 << (b % 64)) != 0);
        self.updates[worker].lock().unwrap().push((id, row));
        hit
    }

    pub fn save(self, cancel: &crate::operation_progress::CancelToken) -> io::Result<()> {
        let items: Vec<_> = self
            .updates
            .into_iter()
            .flat_map(|v| v.into_inner().unwrap())
            .collect();
        if items.is_empty() {
            return Ok(());
        }
        let tmp = self.base.with_extension(uuid::Uuid::new_v4().to_string());
        let f = OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        let result = (|| {
            let mut out = io::BufWriter::with_capacity(256 * 1024, f);
            let mut keys = Vec::with_capacity(items.len() * 40);
            for (id, _) in &items {
                for n in id {
                    keys.extend(n.to_le_bytes());
                }
            }
            out.write_all(&(items.len() as u64).to_le_bytes())?;
            write_checked(&mut out, &keys)?;
            // Transpose a bounded group of bitmaps in parallel, then write in column order.
            use rayon::prelude::*;
            let stride = items.len().div_ceil(8);
            for start in (0..BINS / 64).step_by(8) {
                if cancel.is_cancelled() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let group: Vec<_> = (start..start + 8)
                    .into_par_iter()
                    .map(|word| {
                        let mut cols = vec![0u8; 64 * stride];
                        for (i, (_, row)) in items.iter().enumerate() {
                            let mut bits = row[word];
                            while bits != 0 {
                                let j = bits.trailing_zeros() as usize;
                                cols[j * stride + i / 8] |= 1 << (i % 8);
                                bits &= bits - 1;
                            }
                        }
                        cols
                    })
                    .collect();
                for cols in group {
                    for col in cols.chunks(stride) {
                        write_checked(&mut out, col)?
                    }
                }
            }
            out.flush()?;
            drop(out);
            fs::rename(&tmp, self.base.with_extension(self.segment.to_string()))
        })();
        if result.is_ok() && self.compact {
            for i in 1..SEGMENTS {
                let _ = fs::remove_file(self.base.with_extension(i.to_string()));
            }
        }
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}
fn write_checked(w: &mut impl Write, data: &[u8]) -> io::Result<()> {
    w.write_all(&crc32fast::hash(data).to_le_bytes())?;
    w.write_all(data)
}
fn checked(r: &mut File, n: usize) -> io::Result<Vec<u8>> {
    let mut expected = [0; 4];
    r.read_exact(&mut expected)?;
    let mut data = vec![0; n];
    r.read_exact(&mut data)?;
    if crc32fast::hash(&data).to_le_bytes() != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}
fn read_segment(f: &mut File, columns: &[usize], map: &mut HashMap<Key, bool>) -> io::Result<()> {
    let mut count = [0; 8];
    f.read_exact(&mut count)?;
    let n = usize::try_from(u64::from_le_bytes(count)).map_err(|_| io::ErrorKind::InvalidData)?;
    if n == 0 || n > LIMIT.saturating_sub(map.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let keys = checked(f, n * 40)?;
    let start = f.stream_position()?;
    let len = n.div_ceil(8);
    let mut mask = vec![255u8; len];
    for &c in columns {
        f.seek(io::SeekFrom::Start(start + (c * (len + 4)) as u64))?;
        for (v, b) in mask.iter_mut().zip(checked(f, len)?) {
            *v &= b
        }
    }
    for (i, k) in keys.as_chunks::<40>().0.iter().enumerate() {
        let id =
            std::array::from_fn(|j| u64::from_le_bytes(k[j * 8..j * 8 + 8].try_into().unwrap()));
        map.insert(id, mask[i / 8] & (1 << (i % 8)) != 0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation_progress::CancelToken;
    #[test]
    fn validates_identity_and_handles_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("cache");
        let path = dir.path().join("unit.p");
        fs::write(&path, "old text").unwrap();
        let meta = path.metadata().unwrap();
        let idx = Index::load(base.clone(), "needle", 1);
        assert!(!idx.possible(&path, &meta, 0));
        idx.save(&CancelToken::new()).unwrap();
        let idx = Index::load(base.clone(), "needle", 1);
        assert_eq!(idx.candidates.len(), 1);
        assert!(!idx.possible(&path, &meta, 0));
        fs::write(&path, "new Needle").unwrap();
        assert!(idx.possible(&path, &path.metadata().unwrap(), 0));
        idx.save(&CancelToken::new()).unwrap();
        let idx = Index::load(base.clone(), "needle", 1);
        assert!(idx.possible(&path, &path.metadata().unwrap(), 0));
        fs::write(base.with_extension("0"), b"bad index").unwrap();
        let idx = Index::load(base, "needle", 1);
        assert!(idx.candidates.is_empty());
        assert!(idx.possible(&path, &path.metadata().unwrap(), 0));
        fs::write(&path, [0xff, 0xfe, b'n', 0]).unwrap();
        assert!(idx.possible(&path, &path.metadata().unwrap(), 0));
    }
}
