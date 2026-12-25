//! Optional Linux index. A segment stores file identities followed by one bitmap
//! per hashed trigram. A lookup reads only the columns needed by the query.
//! Collisions only add candidates. Hits always go through the normal reader.
use std::collections::HashMap;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use crate::app::content_reader::{ResolvedEncoding, detect_encoding};
use crate::platform::fs_ops::effective_uid;

const BINS: usize = 8192;
const LIMIT: usize = 150_000;
const SEGMENTS: usize = 12;
type Key = [u64; 5];
type Row = [u64; BINS / 64];
type Rows = Vec<(Key, Row)>;

/// Cada scanner usa um buffer e agrupa as atualizações antes de entregá-las ao índice.
#[derive(Default)]
pub(super) struct Scratch {
    data: Vec<u8>,
    rows: Rows,
}

pub(super) enum Probe {
    Skip,
    Read,
    Buffered(Box<[u8]>),
}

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
    updates: Mutex<Vec<Rows>>,
    remaining: AtomicUsize,
    segment: usize,
    compact: bool,
}
impl Index {
    pub fn open(root: &Path, text: &str) -> Option<Self> {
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
            || meta.uid() != effective_uid()
            || dir.canonicalize().ok()?.starts_with(&root)
        {
            return None;
        }
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
        let mut hex = String::with_capacity(16);
        for b in &digest[..8] {
            use std::fmt::Write;
            let _ = write!(hex, "{b:02x}");
        }
        Some(Self::load(dir.join(hex), text))
    }

    fn load(base: PathBuf, text: &str) -> Self {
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
            updates: Mutex::default(),
            segment,
            compact,
        }
    }

    pub(super) fn probe(&self, path: &Path, meta: &Metadata, scratch: &mut Scratch) -> Probe {
        if meta.len() == 0 || meta.len() > 1024 * 1024 {
            return Probe::Read;
        }
        let id = key(meta);
        if let Some(hit) = self.candidates.get(&id) {
            return if *hit { Probe::Read } else { Probe::Skip };
        }
        if self.remaining.load(Ordering::Relaxed) == 0 {
            return Probe::Read;
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        else {
            return Probe::Read;
        };
        // A identidade precisa continuar a mesma entre a listagem, a abertura e o fim da leitura.
        if !file.metadata().is_ok_and(|m| m.is_file() && key(&m) == id) {
            return Probe::Read;
        }
        let data = &mut scratch.data;
        data.resize(meta.len() as usize, 0);
        if (&file).read_exact(data).is_err()
            || !file.metadata().is_ok_and(|m| key(&m) == id)
            || memchr::memchr(0, data).is_some()
            || !matches!(
                detect_encoding(&data[..data.len().min(65536)]),
                Ok((
                    ResolvedEncoding::Utf8 | ResolvedEncoding::Iso88591 | ResolvedEncoding::Ibm850,
                    _
                ))
            )
        {
            return Probe::Read;
        }
        if self
            .remaining
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_err()
        {
            return Probe::Buffered(std::mem::take(data).into_boxed_slice());
        }
        let mut row = [0; BINS / 64];
        for v in data.windows(3) {
            let b = bin(v);
            row[b / 64] |= 1u64 << (b % 64);
        }
        let hit = self
            .columns
            .iter()
            .all(|&b| row[b / 64] & (1u64 << (b % 64)) != 0);
        if scratch.rows.is_empty() {
            scratch.rows.reserve_exact(128);
        }
        scratch.rows.push((id, row));
        if scratch.rows.len() == 128 {
            self.submit(scratch);
        }
        if hit {
            Probe::Buffered(std::mem::take(&mut scratch.data).into_boxed_slice())
        } else {
            Probe::Skip
        }
    }

    pub(super) fn submit(&self, scratch: &mut Scratch) {
        if !scratch.rows.is_empty() {
            self.updates
                .lock()
                .unwrap()
                .push(std::mem::take(&mut scratch.rows));
        }
    }

    pub fn save(self, cancel: &crate::core::operation_progress::CancelToken) -> io::Result<()> {
        let blocks = self.updates.into_inner().unwrap();
        let items: Vec<_> = blocks.iter().flatten().collect();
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
fn checked_into(r: &mut File, buf: &mut Vec<u8>, n: usize) -> io::Result<()> {
    let mut expected = [0; 4];
    r.read_exact(&mut expected)?;
    buf.resize(n, 0);
    r.read_exact(buf)?;
    if crc32fast::hash(buf).to_le_bytes() != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}
fn read_segment(f: &mut File, columns: &[usize], map: &mut HashMap<Key, bool>) -> io::Result<()> {
    let mut count = [0; 8];
    f.read_exact(&mut count)?;
    let n = usize::try_from(u64::from_le_bytes(count)).map_err(|_| io::ErrorKind::InvalidData)?;
    if n == 0 || n > LIMIT.saturating_sub(map.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut keys = Vec::new();
    checked_into(f, &mut keys, n * 40)?;
    let start = f.stream_position()?;
    let len = n.div_ceil(8);
    let mut mask = vec![255u8; len];
    let mut col_buf = Vec::with_capacity(len);
    for &c in columns {
        f.seek(io::SeekFrom::Start(start + (c * (len + 4)) as u64))?;
        checked_into(f, &mut col_buf, len)?;
        for (v, &b) in mask.iter_mut().zip(&col_buf) {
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
    use crate::core::operation_progress::CancelToken;
    #[test]
    fn validates_identity_and_handles_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("cache");
        let path = dir.path().join("unit.p");
        fs::write(&path, "old text").unwrap();
        let meta = path.metadata().unwrap();
        let mut scratch = Scratch::default();
        let idx = Index::load(base.clone(), "needle");
        assert!(matches!(idx.probe(&path, &meta, &mut scratch), Probe::Skip));
        idx.submit(&mut scratch);
        idx.save(&CancelToken::new()).unwrap();
        let idx = Index::load(base.clone(), "needle");
        assert_eq!(idx.candidates.len(), 1);
        assert!(matches!(idx.probe(&path, &meta, &mut scratch), Probe::Skip));
        fs::write(&path, "new Needle").unwrap();
        assert!(
            matches!(idx.probe(&path, &path.metadata().unwrap(), &mut scratch), Probe::Buffered(bytes) if &*bytes == b"new Needle")
        );
        idx.submit(&mut scratch);
        idx.save(&CancelToken::new()).unwrap();
        let idx = Index::load(base.clone(), "needle");
        assert!(matches!(
            idx.probe(&path, &path.metadata().unwrap(), &mut scratch),
            Probe::Read
        ));
        fs::write(base.with_extension("0"), b"bad index").unwrap();
        let idx = Index::load(base, "needle");
        assert!(idx.candidates.is_empty());
        assert!(matches!(
            idx.probe(&path, &path.metadata().unwrap(), &mut scratch),
            Probe::Buffered(_)
        ));
        fs::write(&path, [0xff, 0xfe, b'n', 0]).unwrap();
        assert!(matches!(
            idx.probe(&path, &path.metadata().unwrap(), &mut scratch),
            Probe::Read
        ));
    }
}
