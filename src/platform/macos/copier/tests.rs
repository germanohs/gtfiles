use std::fs;
use std::os::unix::fs::symlink;

use super::*;

#[test]
fn cancelled_copy_cleans_staging_and_preserves_the_input() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let src = root.join("origem");
    let target = root.join("destino");
    fs::write(&src, b"ab").unwrap();
    let snapshot = FileSnapshot::from_metadata(&fs::metadata(&src).unwrap());
    let mut reader = open_source_guarded(&src, &snapshot).unwrap();
    let token = CancelToken::new();
    let result =
        NativeCopier::new().copy_to_new_file(&mut reader, &snapshot, &target, &token, &mut |_| {
            token.cancel();
            Ok(())
        });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(fs::read(&src).unwrap(), b"ab");
    assert!(!target.exists());
}

#[test]
fn cancelling_after_first_block_removes_partial_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("destino");
    let mut reader = tempfile::tempfile_in(&root).unwrap();
    reader.set_len(CHUNK_SIZE as u64 + 1).unwrap();
    // O descritor permanece aberto. Sem leitura para o dono, create_temp
    // não tenta clonar o arquivo, mesmo em um único volume APFS.
    reader
        .set_permissions(Permissions::from_mode(0o200))
        .unwrap();
    let snapshot = FileSnapshot::from_metadata(&reader.metadata().unwrap());
    let token = CancelToken::new();
    let mut progress = Vec::new();
    let result =
        NativeCopier::new().copy_to_new_file(&mut reader, &snapshot, &target, &token, &mut |n| {
            progress.push(n);
            token.cancel();
            Ok(())
        });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(progress, [CHUNK_SIZE as u64]);
    assert!(!target.exists());
    assert_eq!(reader.metadata().unwrap().len(), snapshot.len);
}

#[test]
fn streaming_is_limited_to_large_cross_volume_writes() {
    let dst = tempfile::tempfile().unwrap();
    let dev = dst.metadata().unwrap().dev();
    let other = dev.wrapping_add(1);
    assert!(!stream_writes(STREAMING_THRESHOLD - 1, other, &dst));
    assert!(!stream_writes(STREAMING_THRESHOLD, dev, &dst));
    assert!(stream_writes(STREAMING_THRESHOLD, other, &dst));
    assert!(stream_writes(u64::MAX, other, &dst));
    assert_eq!(
        transfer_chunk_size(STREAMING_THRESHOLD, dev, &dst),
        CHUNK_SIZE
    );
    assert_eq!(
        transfer_chunk_size(STREAMING_THRESHOLD - 1, other, &dst),
        CHUNK_SIZE
    );
}

#[test]
fn fallback_checks_cancellation_and_exact_length() {
    for chunk_size in [CHUNK_SIZE, STREAMING_CHUNK_SIZE] {
        check_transfer(chunk_size);
    }
}

fn check_transfer(chunk_size: usize) {
    let src = tempfile::tempfile().unwrap();
    let dst = tempfile::tempfile().unwrap();
    let mut data = vec![7; chunk_size + 31];
    data[chunk_size..].fill(9);
    src.write_all_at(&data, 0).unwrap();
    let mut copier = NativeCopier::new();
    let token = CancelToken::new();
    let result = copier.transfer(
        &src,
        &dst,
        data.len() as u64,
        chunk_size,
        &token,
        &mut |n| {
            assert_eq!(n, chunk_size as u64);
            token.cancel();
            Ok(())
        },
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(dst.metadata().unwrap().len(), chunk_size as u64);
    let mut written = 0;
    copier
        .transfer(
            &src,
            &dst,
            data.len() as u64,
            chunk_size,
            &CancelToken::new(),
            &mut |n| {
                written += n;
                Ok(())
            },
        )
        .unwrap();
    let mut actual = vec![0; data.len()];
    dst.read_exact_at(&mut actual, 0).unwrap();
    assert_eq!(written, data.len() as u64);
    assert_eq!(actual, data);
}

#[test]
fn truncated_input_never_counts_an_incomplete_block() {
    let src = tempfile::tempfile().unwrap();
    let dst = tempfile::tempfile().unwrap();
    let block = STREAMING_CHUNK_SIZE as u64;
    src.set_len(block + 1).unwrap();
    let mut written = 0;
    let result = NativeCopier::new().transfer(
        &src,
        &dst,
        block + 2,
        STREAMING_CHUNK_SIZE,
        &CancelToken::new(),
        &mut |n| {
            written += n;
            Ok(())
        },
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    assert_eq!(written, block);
    assert_eq!(dst.metadata().unwrap().len(), block);
}

#[test]
fn intermediate_links_and_non_leaf_names_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("real/sub")).unwrap();
    symlink(root.join("real"), root.join("atalho")).unwrap();
    assert!(open_dir_no_symlinks(&root.join("atalho/sub")).is_err());
    let dir = open_dir(&root.join("real")).unwrap();
    assert!(make_dir_at(&dir, OsStr::new("../fora")).is_err());
    assert!(!root.join("fora").exists());
}

#[test]
fn copy_keeps_extended_attributes_and_has_independent_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("original");
    let target = root.join("destino");
    fs::write(&path, b"abc").unwrap();
    let mut reader = File::options().read(true).write(true).open(&path).unwrap();
    let name = c"br.gt.Files.test";
    let value = b"tag-123";
    // SAFETY: nome terminado em NUL, arquivo do teste e tamanho exato do valor.
    let result = unsafe {
        libc::fsetxattr(
            reader.as_raw_fd(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            0,
        )
    };
    assert_eq!(result, 0);
    let snapshot = FileSnapshot::from_metadata(&reader.metadata().unwrap());
    NativeCopier::new()
        .copy_to_new_file(
            &mut reader,
            &snapshot,
            &target,
            &CancelToken::new(),
            &mut |_| Ok(()),
        )
        .unwrap();
    let destination = File::open(&target).unwrap();
    let mut actual = [0u8; 7];
    // SAFETY: destino aberto e buffer de saída gravável com o tamanho indicado.
    let count = unsafe {
        libc::fgetxattr(
            destination.as_raw_fd(),
            name.as_ptr(),
            actual.as_mut_ptr().cast(),
            actual.len(),
            0,
            0,
        )
    };
    assert_eq!(count, value.len() as isize);
    assert_eq!(&actual, value);
    fs::write(&target, b"xyz").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abc");
}
