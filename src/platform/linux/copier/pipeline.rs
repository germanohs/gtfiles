//! Um leitor adianta blocos enquanto o executor grava em ordem. A fila de
//! buffers livres limita a memória e freia o leitor quando o destino demora.
use super::{CancelToken, FALLBACK_BUF_SIZE, File, cancelled_error};
use crossbeam_channel::bounded;
use std::io;
use std::os::unix::fs::FileExt;

const BUFFERS: usize = 3;

/// Retorna `false` somente se o leitor não pôde iniciar. Nesse caso nenhum
/// byte foi gravado e o chamador ainda pode fazer a cópia sequencial.
pub(super) fn copy(
    src: &File,
    dst: &File,
    start: u64,
    end: u64,
    cancel: &CancelToken,
    report: &mut impl FnMut(u64) -> io::Result<()>,
) -> io::Result<bool> {
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    std::thread::scope(|scope| {
        let (recycle, free) = bounded(BUFFERS);
        let (ready, blocks) = bounded(BUFFERS);
        for _ in 0..BUFFERS {
            recycle.send(vec![0; FALLBACK_BUF_SIZE]).unwrap();
        }
        let read = move || -> io::Result<()> {
            let mut pos = start;
            while pos < end {
                let Ok(mut buf) = free.recv() else { break };
                if cancel.is_cancelled() {
                    return Err(cancelled_error());
                }
                let n = (end - pos).min(buf.len() as u64) as usize;
                src.read_exact_at(&mut buf[..n], pos)?;
                if ready.send((pos, buf, n)).is_err() {
                    break;
                }
                pos += n as u64;
            }
            Ok(())
        };
        let Ok(reader) = std::thread::Builder::new()
            .name("gt-copy-read".into())
            .spawn_scoped(scope, read)
        else {
            return Ok(false);
        };
        // Ao sair por erro, os canais fecham antes de o escopo aguardar o
        // leitor. A publicação e o progresso continuam no executor da cópia.
        for (offset, buf, n) in blocks {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            dst.write_all_at(&buf[..n], offset)?;
            report(n as u64)?;
            let _ = recycle.send(buf);
        }
        reader.join().expect("gt-copy-read")?;
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_only_the_requested_extent_including_its_short_tail() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let start = 901u64;
        let size = FALLBACK_BUF_SIZE + 31;
        let data = vec![0xa5; size];
        let end = start + size as u64;
        src.write_all_at(&data, start).unwrap();
        dst.write_all_at(b"<", start - 1).unwrap();
        dst.write_all_at(b">", end).unwrap();
        let mut calls = vec![];
        assert!(
            copy(&src, &dst, start, end, &CancelToken::new(), &mut |n| {
                calls.push(n);
                Ok(())
            })
            .unwrap()
        );
        assert_eq!(calls, [FALLBACK_BUF_SIZE as u64, 31]);
        let mut actual = vec![0; size + 2];
        dst.read_exact_at(&mut actual, start - 1).unwrap();
        assert_eq!(actual[0], b'<');
        assert_eq!(&actual[1..size + 1], data);
        assert_eq!(actual[size + 1], b'>');
    }

    #[test]
    fn cancellation_or_report_error_releases_a_reader_waiting_for_a_buffer() {
        let src = tempfile::tempfile().unwrap();
        let block = FALLBACK_BUF_SIZE as u64;
        let size = (BUFFERS + 3) as u64 * block;
        src.set_len(size).unwrap();
        for fail in [false, true] {
            let dst = tempfile::tempfile().unwrap();
            let token = CancelToken::new();
            let mut written = 0;
            let result = copy(&src, &dst, 0, size, &token, &mut |delta| {
                written += delta;
                if fail {
                    return Err(io::Error::from_raw_os_error(libc::ENOSPC));
                }
                token.cancel();
                Ok(())
            });
            let error = result.unwrap_err();
            if fail {
                assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
            } else {
                assert_eq!(error.kind(), io::ErrorKind::Interrupted);
            }
            assert_eq!(written, block);
            assert_eq!(dst.metadata().unwrap().len(), block);
        }
    }

    #[test]
    fn short_read_does_not_report_or_write_a_partial_block() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let block = FALLBACK_BUF_SIZE as u64;
        src.set_len(block + 10).unwrap();
        let mut written = 0;
        let err = copy(&src, &dst, 0, 2 * block, &CancelToken::new(), &mut |n| {
            written += n;
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(written, block);
        assert_eq!(dst.metadata().unwrap().len(), block);
    }

    #[test]
    fn write_error_stops_the_reader_without_reporting_bytes() {
        let src = tempfile::tempfile().unwrap();
        let len = (BUFFERS + 2) as u64 * FALLBACK_BUF_SIZE as u64;
        src.set_len(len).unwrap();
        let input = tempfile::NamedTempFile::new().unwrap();
        let dst = File::open(input.path()).unwrap();
        let err = copy(&src, &dst, 0, len, &CancelToken::new(), &mut |_| panic!()).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EBADF));
    }
}
