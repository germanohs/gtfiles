use std::fs;
use std::io::{Seek, SeekFrom};
use std::os::unix::fs::FileExt;

use super::*;

#[test]
fn failed_replace_preserves_a_foreign_file_under_the_temporary_name() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    let Some(dir) = open_dir_no_symlinks(parent).unwrap() else {
        return;
    };
    let target = parent.join("target");
    fs::write(&target, b"original").unwrap();
    let snapshot = FileSnapshot::from_metadata(&fs::metadata(&target).unwrap());
    let Some(ready) = LinuxNativeCopier::new()
        .write_preloaded_to_tmpfile(b"new data", &[], &snapshot, &dir, &CancelToken::new())
        .unwrap()
    else {
        return;
    };
    let mut foreign = None;
    let result = replace_tmpfile(&ready, &dir, parent, OsStr::new("target"), || {
        let path = fs::read_dir(parent)?
            .map(|entry| entry.unwrap().path())
            .find(|path| path != &target)
            .unwrap();
        fs::remove_file(&path)?;
        fs::write(&path, b"other")?;
        foreign = Some(path);
        Err(io::ErrorKind::Interrupted.into())
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(fs::read(target).unwrap(), b"original");
    assert_eq!(fs::read(foreign.unwrap()).unwrap(), b"other");
}

#[test]
fn btrfs_pair_needs_two_spare_slots_and_two_large_files() {
    let mut copier = LinuxNativeCopier::new();
    let pair = [PIPELINE_MIN, PIPELINE_MIN];
    for (workers, budget, expected) in [
        (1, 1, BtrfsBatch::Off),
        (2, 2, BtrfsBatch::Off),
        (2, 3, BtrfsBatch::Off),
        (2, 4, BtrfsBatch::TwoReaders),
        (2, 8, BtrfsBatch::TwoReaders),
    ] {
        copier.configure_parallelism(pair.into_iter(), workers, budget);
        assert_eq!(copier.batch, expected);
        assert!(!copier.parallel_ranges);
    }
    let dst = tempfile::tempfile().unwrap();
    assert!(
        copier
            .read_layout(&dst, PIPELINE_MIN, false, true)
            .is_none()
    );
    assert!(
        copier
            .read_layout(&dst, PIPELINE_MIN - 1, true, true)
            .is_none()
    );
    assert_eq!(
        copier
            .read_layout(&dst, PIPELINE_MIN, true, false)
            .is_some(),
        fs_ops::is_btrfs_file(&dst)
    );
    copier.configure_parallelism([PIPELINE_MIN, PIPELINE_MIN - 1].into_iter(), 2, 8);
    assert_eq!(copier.batch, BtrfsBatch::Off);
}

#[test]
fn btrfs_batch_needs_three_parallel_large_transfers() {
    let mut copier = LinuxNativeCopier::new();
    let size = 32_u64 << 20;
    for (third, workers, expected) in [
        (size, 2, BtrfsBatch::Off),
        (size - 1, 4, BtrfsBatch::Off),
        (size, 3, BtrfsBatch::Sendfile),
        (size, 4, BtrfsBatch::Sendfile),
    ] {
        copier.configure_parallelism([size, size, third, 0].into_iter(), workers, workers);
        assert_eq!(copier.batch, expected);
        assert!(!copier.parallel_ranges);
    }
    copier.configure_parallelism([2 * size, size, size].into_iter(), 3, 8);
    assert_eq!(copier.batch, BtrfsBatch::Sendfile);
    copier.configure_parallelism([2 * size + 1, size, size].into_iter(), 3, 8);
    assert_eq!(copier.batch, BtrfsBatch::Off);
    copier.configure_parallelism([PIPELINE_MIN].into_iter(), 1, 2);
    assert!(copier.parallel_ranges);
    assert_eq!(copier.batch, BtrfsBatch::Off);
}

// Em montagens diferentes o kernel pode responder EXDEV, exercitando
// sendfile sem exigir dois SSDs na máquina de testes.
fn extent_files() -> (File, File) {
    let file = |dir: &str| {
        tempfile::tempfile_in(dir)
            .or_else(|_| tempfile::tempfile())
            .unwrap()
    };
    (file("/var/tmp"), file("/dev/shm"))
}

#[test]
fn extent_resets_cursors_and_writes_only_the_requested_bytes() {
    let (mut src, mut dst) = extent_files();
    let start = 8195;
    let data: Vec<_> = (0..CHUNK_SIZE + 123).map(|i| (i % 251) as u8).collect();
    let end = start + data.len() as u64;
    src.write_all_at(&data, start).unwrap();
    dst.write_all_at(b"<", start - 1).unwrap();
    dst.write_all_at(b">", end).unwrap();
    src.seek(SeekFrom::End(0)).unwrap();
    dst.seek(SeekFrom::End(0)).unwrap();
    let mut written = 0;
    LinuxNativeCopier::new()
        .copy_extent(
            &mut src,
            &mut dst,
            start..end,
            true,
            None,
            &CancelToken::new(),
            &mut |n| {
                written += n;
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(written, end - start);
    assert_eq!(dst.metadata().unwrap().len(), end + 1);
    let mut actual = vec![0; data.len() + 2];
    dst.read_exact_at(&mut actual, start - 1).unwrap();
    assert_eq!(actual[0], b'<');
    assert_eq!(&actual[1..=data.len()], data);
    assert_eq!(actual[data.len() + 1], b'>');
}

#[test]
fn extent_stops_on_cancellation_or_a_truncated_source() {
    let len = CHUNK_SIZE as u64 + 29;
    for cancel in [false, true] {
        let (mut src, mut dst) = extent_files();
        src.set_len(len).unwrap();
        let token = CancelToken::new();
        let mut written = 0;
        let err = LinuxNativeCopier::new()
            .copy_extent(
                &mut src,
                &mut dst,
                0..len + 1,
                true,
                None,
                &token,
                &mut |n| {
                    written += n;
                    if cancel {
                        token.cancel();
                    }
                    Ok(())
                },
            )
            .unwrap_err();
        if cancel {
            assert_eq!(err.kind(), io::ErrorKind::Interrupted);
            assert!(written > 0 && written < len);
        } else {
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
            assert_eq!(written, len);
        }
        assert_eq!(dst.metadata().unwrap().len(), written);
    }
}

#[test]
fn fallback_buffer_grows_only_when_needed_and_remains_bounded() {
    let mut copier = LinuxNativeCopier::new();
    assert_eq!(copier.fallback_buffer(4096).len(), 4096);
    assert_eq!(copier.fallback_buffer(4097).len(), 8192);
    assert_eq!(copier.fallback_buffer(1).len(), 8192);
    assert_eq!(copier.fallback_buffer(u64::MAX).len(), FALLBACK_BUF_SIZE);
}

#[test]
fn sparse_copy_preserves_offsets_and_counts_holes_once() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("esparso");
    let output = dir.path().join("copia");
    let len = 3 * 1024 * 1024 + 19;
    let src = File::create(&input).unwrap();
    src.set_len(len).unwrap();
    src.write_all_at(b"abc", 8192).unwrap();
    src.write_all_at(b"fim", len - 8192).unwrap();
    drop(src);
    let mut written = 0;
    LinuxNativeCopier::new()
        .copy_sparse(
            &mut File::open(&input).unwrap(),
            &mut File::create(&output).unwrap(),
            len,
            true,
            None,
            &CancelToken::new(),
            &mut |n| {
                written += n;
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(written, len);
    assert_eq!(fs::read(input).unwrap(), fs::read(output).unwrap());
}

#[test]
fn positional_ranges_are_exact_and_cancellable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input");
    let dst = dir.path().join("output");
    let data: Vec<_> = (0..2 * CHUNK_SIZE + 19).map(|i| (i % 251) as u8).collect();
    fs::write(&path, &data).unwrap();
    let f = File::open(&path).unwrap();
    let out = File::create(&dst).unwrap();
    let mut bytes = 0;
    let mut buffers = pipeline::Buffers::default();
    pipeline::copy(
        &f,
        &out,
        0..data.len() as u64,
        pipeline::Layout::Standard,
        &mut buffers,
        &CancelToken::new(),
        &mut |n, _| {
            bytes += n;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(bytes, data.len() as u64);
    assert_eq!(fs::read(dst).unwrap(), data);
    let token = CancelToken::new();
    token.cancel();
    assert!(
        pipeline::copy(
            &f,
            &out,
            0..10,
            pipeline::Layout::Standard,
            &mut buffers,
            &token,
            &mut |_, _| panic!()
        )
        .is_err()
    );
}

#[test]
fn never_publish_a_foreign_file_under_the_temporary_name() {
    let parent = tempfile::tempdir().unwrap();
    let dir = File::open(parent.path()).unwrap();
    let target = parent.path().join("destino");
    fs::write(&target, b"original").unwrap();
    let meta = FileSnapshot::from_metadata(&fs::metadata(&target).unwrap());
    let Some(file) = LinuxNativeCopier::new()
        .write_preloaded_to_tmpfile(b"new data", &[], &meta, &dir, &CancelToken::new())
        .unwrap()
    else {
        return;
    };
    let mut other = None;
    let outcome = replace_tmpfile(&file, &dir, parent.path(), OsStr::new("destino"), || {
        let path = fs::read_dir(parent.path())?
            .map(|entry| entry.unwrap().path())
            .find(|p| p != &target)
            .unwrap();
        fs::remove_file(&path)?;
        fs::write(&path, b"anything")?;
        other = Some(path);
        Ok(())
    });
    assert!(outcome.is_err());
    assert_eq!(fs::read(&target).unwrap(), b"original");
    assert_eq!(fs::read(other.unwrap()).unwrap(), b"anything");
}

#[test]
fn named_temporary_cleanup_stays_in_the_original_directory() {
    use crate::app::file_operations::{
        CopyConflictMode, PlannedFile, capture_destination_file, copy_planned_file,
    };
    for replace in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("dest");
        let moved = root.path().join("moved");
        let source = root.path().join("source");
        let target = dest.join("file");
        fs::create_dir(&dest).unwrap();
        fs::write(&source, b"new").unwrap();
        if replace {
            fs::write(&target, b"old").unwrap();
        }
        let plan = PlannedFile {
            source: source.clone(),
            target: Some(target.clone()),
            existing_target: capture_destination_file(&target).unwrap(),
            snapshot: FileSnapshot::from_metadata(&fs::metadata(&source).unwrap()),
            conflict_mode: CopyConflictMode::Replace,
        };
        let mut copier = NativeCopier::new();
        copier.tmpfile = false;
        let mut foreign = None;
        let result = copy_planned_file(&plan, &mut copier, &CancelToken::new(), &mut |_| {
            if foreign.is_none() {
                let tmp = fs::read_dir(&dest)?
                    .map(|e| e.unwrap().path())
                    .find(|p| p != &target)
                    .unwrap();
                fs::rename(&dest, &moved)?;
                fs::create_dir(&dest)?;
                fs::write(&tmp, b"other")?;
                foreign = Some(tmp);
            }
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(foreign.unwrap()).unwrap(), b"other");
        assert!(!target.exists());
        assert_eq!(fs::read_dir(&moved).unwrap().count(), usize::from(replace));
        assert_eq!(fs::read(&source).unwrap(), b"new");
        if replace {
            assert_eq!(fs::read(moved.join("file")).unwrap(), b"old");
        }
    }
}
