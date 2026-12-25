use std::sync::atomic::{AtomicU64, Ordering};

use super::remote::{authorized_profiles, remotes};
use super::transfer::{prepare, valid_item};
use super::*;

#[test]
fn unfinished_accounts_are_not_backup_destinations() {
    let ready = authorized_profiles(
        "[googleDrive]\ntype = drive\nscope = drive\n\
         [empty]\ntoken = \nclient_id = XXX\nclient_secret = XXX\n\
         [ready]\ntoken = XXX\n\
         [service]\nservice_account_file = XXX\n\
         [service-inline]\nservice_account_credentials = XXX\n\
         [implicit]\nenv_auth = true\n\
         [disabled]\nenv_auth = false\n\
         [client]\nclient_credentials = true\n",
    );
    assert_eq!(
        ready,
        ["ready", "service", "service-inline", "implicit", "client"]
            .into_iter()
            .collect()
    );
}

#[test]
fn only_file_based_drive_and_crypt_profiles() {
    let result = remotes(
        br#"[
    {"name":"Pessoal","type":"drive","source":"file"},
    {"name":"Cofre","type":"crypt","source":"file"},
    {"name":"Other","type":"sftp","source":"file"},
    {"name":"--config","type":"drive","source":"file"},
    {"name":"source:path","type":"drive","source":"file"},
    {"name":"Anything","type":"drive","source":"environment"}]"#,
    )
    .unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].kind, Kind::Drive);
    assert_eq!(result[1].kind, Kind::Crypt);
}

#[test]
fn restore_stays_inside_backup() {
    for bad in [
        "",
        "/Atual",
        "Atual/../a",
        "Atual/./f",
        "Outro/a",
        "Atual/a\\b",
        "Historico//a",
    ] {
        assert!(!valid_item(bad));
    }
    assert!(valid_item("Historico/2026-12-19/été 01"));
}

#[test]
fn selections_are_unique_and_credentials_are_excluded() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("a/igual");
    let second = tmp.path().join("b/igual");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let item = first.join("sub");
    fs::write(&item, b"data").unwrap();
    let sources = [first.clone(), second, first.clone(), item.clone()];
    let result = prepare(&sources, &[]).unwrap();
    assert_eq!(result.len(), 2);
    assert_ne!(result[0].1, result[1].1);
    assert_eq!(result, prepare(&sources, &[]).unwrap());
    assert!(prepare(std::slice::from_ref(&item), std::slice::from_ref(&first)).is_err());
    assert!(prepare(&sources, &[item]).is_err());
    assert!(prepare(&[], &[]).is_err());
    #[cfg(unix)]
    {
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        assert!(prepare(&[link], &[]).is_err());
    }
}

#[cfg(unix)]
#[test]
fn cancel_terminates_running_process() {
    let token = CancelToken::new();
    let runner = Runner {
        executable: "/bin/sleep".into(),
        config: None,
        cancel: &token,
        report: &|_| {},
    };
    let signal = token.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(170));
        signal.cancel();
    });
    let mut cmd = std::process::Command::new("/bin/sleep");
    cmd.arg("10")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let start = std::time::Instant::now();
    assert_eq!(
        runner.run(&mut cmd).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    handle.join().unwrap();
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
#[ignore = "requires rclone in PATH, entirely local"]
fn rclone_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let source = base.join("Diretório de teste");
    let file = source.join("ação.txt");
    let gone = source.join("removido");
    let config = base.join("test.conf");
    let destination = base.join("dest");
    let restore = base.join("restore");
    let executable = tools::find_rclone().unwrap();
    let cancel = CancelToken::new();
    let count = AtomicU64::new(0);
    let report = |event| {
        if let Progress::Stats(s) = event {
            count.store(s.transfers, Ordering::Relaxed);
        }
    };
    let runner = Runner {
        executable,
        config: Some(config.clone()),
        cancel: &cancel,
        report: &report,
    };
    fs::create_dir_all(source.join("vazio")).unwrap();
    fs::create_dir_all(&restore).unwrap();
    fs::write(
        &config,
        format!("[test]\ntype = alias\nremote = {}\n", destination.display()),
    )
    .unwrap();
    let remote = Remote {
        name: "test".into(),
        kind: Kind::Drive,
    };
    let paths = std::slice::from_ref(&source);
    let key = &prepare(paths, &[]).unwrap()[0].1;
    let latest = destination.join("GTFiles/Atual").join(key);
    fs::write(&file, b"v1").unwrap();
    fs::write(&gone, b"gone").unwrap();
    runner.backup(&remote, paths, true).unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 2);
    assert!(!latest.join("ação.txt").exists());
    runner.backup(&remote, paths, false).unwrap();
    assert!(latest.join("vazio").is_dir());
    fs::remove_file(gone).unwrap();
    let mtime = file.metadata().unwrap().modified().unwrap();
    fs::write(&file, b"v2").unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    runner.backup(&remote, paths, false).unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(fs::read(latest.join("ação.txt")).unwrap(), b"v2");
    assert_eq!(fs::read(latest.join("removido")).unwrap(), b"gone");
    runner.backup(&remote, paths, false).unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 0);
    let Outcome::Entries(_, entries) = runner.browse(&remote, "Historico".into()).unwrap() else {
        panic!()
    };
    assert_eq!(entries.len(), 1);
    runner
        .restore(
            &remote,
            &format!("Historico/{}/{key}/ação.txt", entries[0].name),
            &restore,
        )
        .unwrap();
    let folder = fs::read_dir(&restore)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(folder.join("ação.txt")).unwrap(), b"v1");
    runner
        .restore(&remote, &format!("Atual/{key}"), &restore)
        .unwrap();
    assert_eq!(fs::read_dir(restore).unwrap().count(), 2);
    runner.backup(&remote, &[file], false).unwrap();
}
