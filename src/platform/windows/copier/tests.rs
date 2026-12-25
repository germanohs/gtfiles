use std::ffi::c_void;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use super::*;
use crate::platform::windows::fs_ops::windows_filetime_to_unix;

#[test]
fn filetime_round_trip() {
    let ticks = unix_to_filetime(1_700_000_000, 123_456_700);
    assert_eq!(
        windows_filetime_to_unix(ticks as u64),
        (1_700_000_000, 123_456_700)
    );
    // Uma data anterior a 1970 não vira 1970.
    let old = unix_to_filetime(-150_000_000, 123_456_700);
    assert_eq!(
        windows_filetime_to_unix(old as u64),
        (-150_000_000, 123_456_700)
    );
}

#[test]
fn large_files_are_copied_without_the_cache() {
    let base = std::env::temp_dir().join(format!("gt-copier-{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(base.join("dest")).unwrap();
    let src = base.join("grande.bin");
    // Dois blocos, e o último não fecha um setor.
    let data: Vec<u8> = (0..UNBUFFERED_BLOCK + 5000)
        .map(|i| (i % 251) as u8)
        .collect();
    std::fs::write(&src, &data).unwrap();
    std::fs::write(format!("{}:marca", src.display()), b"veio de fora").unwrap();
    let snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&src).unwrap());
    let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();
    let src_file = open_source_guarded(&src, &snapshot).unwrap();
    let mut written = 0u64;
    let file = WindowsNativeCopier::new()
        .copy_unbuffered(
            &src_file,
            &snapshot,
            &dest,
            OsStr::new("copia.bin"),
            &CancelToken::default(),
            &mut |n| {
                written += n;
                Ok(())
            },
        )
        .unwrap()
        .expect("NTFS aceita a cópia sem cache");
    publish_tmpfile(&file, &dest, OsStr::new("copia.bin")).unwrap();
    drop(file);
    let copy = base.join("dest").join("copia.bin");
    assert_eq!(written, data.len() as u64);
    assert!(std::fs::read(&copy).unwrap() == data, "conteúdo diferente");
    assert_eq!(
        std::fs::read(format!("{}:marca", copy.display())).unwrap(),
        b"veio de fora"
    );
    let modified = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
    assert_eq!(modified(&copy), modified(&src));
    drop((src_file, dest));
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn first_file_stays_armed_streams_are_copied_and_special_files_refused() {
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

    let base = std::env::temp_dir().join(format!("gt-copier-{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(base.join("dest")).unwrap();
    let stream = |file: &Path| PathBuf::from(format!("{}:marca", file.display()));
    let src = base.join("a.bin");
    std::fs::write(&src, b"conteudo").unwrap();
    std::fs::write(stream(&src), b"veio de fora").unwrap();
    let snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&src).unwrap());
    let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();
    let cancel = CancelToken::default();
    // Um copiador novo a cada vez: é sempre o primeiro arquivo dele.
    let copy = |name: &str| {
        let mut src_file = open_source_guarded(&src, &snapshot).unwrap();
        WindowsNativeCopier::new()
            .copy_to_tmpfile(
                &mut src_file,
                &snapshot,
                &dest,
                OsStr::new(name),
                &cancel,
                &mut |_| Ok(()),
            )
            .unwrap()
            .expect("arquivo criado dentro da pasta aberta")
    };

    // O programa morre no meio da cópia: o identificador fecha sem a limpeza do `Drop`, e o
    // arquivo some sozinho.
    let killed = copy("morto.bin");
    // SAFETY: `killed` é esquecido logo abaixo, então só esta cópia fecha o identificador.
    let handle = unsafe { std::ptr::read(&killed.file) };
    std::mem::forget(killed);
    drop(handle);
    assert_eq!(std::fs::read_dir(base.join("dest")).unwrap().count(), 0);

    // O fluxo alternativo vai junto e a data continua a da origem.
    let done = copy("b.bin");
    publish_tmpfile(&done, &dest, OsStr::new("b.bin")).unwrap();
    drop(done);
    let copied = base.join("dest").join("b.bin");
    assert_eq!(std::fs::read(&copied).unwrap(), b"conteudo");
    assert_eq!(std::fs::read(stream(&copied)).unwrap(), b"veio de fora");
    assert!(
        FileSnapshot::from_metadata(&std::fs::symlink_metadata(&copied).unwrap())
            .matches_content(&snapshot)
    );

    // O arquivo trocado por outro depois da varredura (outro identificador) é recusado.
    let mut other = snapshot;
    other.ino = nt::open_info(&File::open(&copied).unwrap())
        .unwrap()
        .file_id
        .expect("NTFS tem identificador");
    assert!(open_source_guarded(&src, &other).is_err());

    // Um socket (etiqueta 0x80000023, sem dados) não tem conteúdo a copiar.
    let special = base.join("soquete");
    std::fs::write(&special, b"").unwrap();
    let tag: [u32; 2] = [0x8000_0023, 0];
    let file = OpenOptions::new().write(true).open(&special).unwrap();
    let mut returned = 0u32;
    // SAFETY: `tag` tem os 8 bytes informados e o arquivo está aberto.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_REPARSE_POINT,
            tag.as_ptr() as *const c_void,
            8,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0, "{}", io::Error::last_os_error());
    drop(file);
    let special_snapshot =
        FileSnapshot::from_metadata(&std::fs::symlink_metadata(&special).unwrap());
    let err = open_source_guarded(&special, &special_snapshot).unwrap_err();
    assert!(err.to_string().contains("socket"), "{err}");

    drop(dest);
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn simple_name_refuses_separators_and_streams() {
    assert!(simple_name(OsStr::new("relatório.txt")).is_ok());
    for bad in ["", "a\\b", "a/b", "a:b"] {
        assert!(simple_name(OsStr::new(bad)).is_err(), "{bad}");
    }
}

#[test]
fn fast_copy_publishes_and_checked_delete_removes() {
    let base = std::env::temp_dir().join(format!("gt-copier-{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(base.join("orig")).unwrap();
    let src = base.join("orig").join("a.bin");
    std::fs::write(&src, vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
    let snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&src).unwrap());

    let dir = open_dir_no_symlinks(&base)
        .unwrap()
        .expect("pasta local abre pelo caminho rápido");
    make_dir_at(&dir, OsStr::new("dest")).unwrap();
    assert_eq!(
        make_dir_at(&dir, OsStr::new("dest")).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();

    let mut copier = WindowsNativeCopier::new();
    let cancel = CancelToken::default();
    let mut written = 0u64;
    let mut copy = |name: &str| {
        let taken = base.join("dest").join(name).exists();
        let mut src_file = open_source_guarded(&src, &snapshot).unwrap();
        let unnamed = copier
            .copy_to_tmpfile(
                &mut src_file,
                &snapshot,
                &dest,
                OsStr::new(name),
                &cancel,
                &mut |n| {
                    written += n;
                    Ok(())
                },
            )?
            .expect("arquivo criado dentro da pasta aberta");
        // Antes de publicar ninguém abre o arquivo; se não for publicado, ele some. (Com nome
        // temporário, um nome já em uso só é recusado na hora de publicar.)
        assert!(taken || File::open(base.join("dest").join(name)).is_err());
        if name == "abandonado.bin" {
            return Ok(());
        }
        publish_tmpfile(&unnamed, &dest, OsStr::new(name))
    };
    copy("b.bin").unwrap();
    copy("abandonado.bin").unwrap();
    // O nome em uso não é substituído.
    assert_eq!(
        copy("b.bin").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    // Com nome temporário, a terceira cópia grava tudo antes de saber que o nome está em uso.
    let copies = if copier.direct == Some(true) { 2 } else { 3 };
    assert_eq!(written, copies * snapshot.len);
    let copied = base.join("dest").join("b.bin");
    assert_eq!(
        std::fs::read(&copied).unwrap(),
        std::fs::read(&src).unwrap()
    );
    let copied_snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&copied).unwrap());
    assert!(copied_snapshot.matches_content(&snapshot));
    assert_eq!(std::fs::read_dir(base.join("dest")).unwrap().count(), 1);

    let beneath = open_dir_beneath(&base.join("dest"), std::slice::from_ref(&base))
        .unwrap()
        .unwrap();
    let mut stale = copied_snapshot;
    stale.len += 1;
    assert!(remove_file_at_checked(&beneath, OsStr::new("b.bin"), &stale).is_err());
    assert!(copied.exists());
    remove_file_at_checked(&beneath, OsStr::new("b.bin"), &copied_snapshot).unwrap();
    assert!(!copied.exists());
    drop((dir, dest, beneath));
    std::fs::remove_dir_all(&base).unwrap();
}
