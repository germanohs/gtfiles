//! Login simulado e teste opcional com o rclone real sobre um crypt local.
//! O subprocesso recebe HOME e caminhos de configuração temporários.
#![cfg(target_os = "linux")]
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use gt_files::app::drive::{Frequency, Job, Kind, Login, Outcome, Progress, Schedule, execute};
use gt_files::core::operation_progress::CancelToken;

fn isolated(test: &str, home: &Path) {
    fs::write(home.join("isolated-drive-fixture"), test).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let path =
        std::env::join_paths(std::iter::once(home.to_owned()).chain(std::env::split_paths(&path)))
            .unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--include-ignored", "--nocapture"])
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .env("GT_DRIVE_LOCAL_TEST", test)
        .env("XDG_CONFIG_HOME", home)
        .env("RCLONE_CONFIG", home.join("rclone.conf"))
        .current_dir(home)
        .status()
        .unwrap();
    assert!(child.success());
}

#[test]
fn simple_sign_in() {
    if std::env::var("GT_DRIVE_LOCAL_TEST").as_deref() == Ok("simple_sign_in") {
        return isolated_sign_in();
    }
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("rclone");
    fs::write(
        &bin,
        r#"#!/bin/sh
set -eu
case "$*" in
  *"config update GTFiles "*)
    test "$1" = --config
    grep -qx 'scope = drive.file' "$2"
    case "$*" in
      *client_secret=*|*client_id=*.apps.googleusercontent.com*) exit 1 ;;
    esac
    case "$*" in
      *config_shared_client_id=true*) if grep -q '^client_' "$2"; then exit 1; fi ;;
      *) grep -qx 'client_secret = test_secret' "$2" ;;
    esac
    echo '{"msg":"Go to http://127.0.0.1:53682/auth?state=abcd1234abcd1234"}' >&2
    echo 'token = test' >> "$2" ;;
  *"about GTFiles: --json")
    test -f approved
    echo '{"free":800,"total":1000}' ;;
  *"listremotes --json")
    if [ "$1" = --config ]; then
      echo '[{"name":"GTFiles","type":"drive","source":"file"}]'
    else
      echo '[]'
    fi ;;
  *"config redacted") printf '[GTFiles]\ntype = drive\ntoken = XXX\n' ;;
  *"config file") echo "$RCLONE_CONFIG" ;;
  *"copy "*) touch attempted-upload; exit 1 ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let file = home.path().join("rclone.conf");
    let original = "[googleDrive]\ntype = drive\nscope = drive\n";
    fs::write(&file, original).unwrap();
    isolated("simple_sign_in", home.path());
    assert_eq!(fs::read_to_string(file).unwrap(), original);
}

fn isolated_sign_in() {
    assert_eq!(
        fs::read_to_string("isolated-drive-fixture").unwrap(),
        "simple_sign_in"
    );
    let home = std::env::current_dir().unwrap();
    assert_eq!(
        gt_files::platform::tools::find_rclone().unwrap(),
        home.join("rclone")
    );
    let managed = home.join("gt-files/drive/rclone.conf");
    let login_link = AtomicBool::new(false);
    let run = |job| {
        execute(job, &CancelToken::new(), &|event| {
            if matches!(event, Progress::LoginUrl(_)) {
                login_link.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        })
    };
    // Um OAuth sem confirmação da conta não pode deixar um destino incompleto.
    assert!(run(Job::Connect(Login::Simple)).is_err());
    assert!(login_link.load(std::sync::atomic::Ordering::Relaxed));
    assert!(!managed.exists());
    fs::write("approved", "").unwrap();
    let Outcome::Connected(profiles, space) = run(Job::Connect(Login::Simple)).unwrap() else {
        panic!()
    };
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].kind, Kind::Managed);
    assert_eq!(space.free, Some(800));
    assert_eq!(managed.metadata().unwrap().permissions().mode() & 0o077, 0);
    assert!(!fs::read_to_string(&managed).unwrap().contains("client_"));
    assert!(run(Job::Connect(Login::Simple)).is_err());
    run(Job::Forget).unwrap();
    assert!(!managed.exists());
    run(Job::Connect(Login::Custom {
        client_id: "test.apps.googleusercontent.com".into(),
        secret: "test_secret".into(),
    }))
    .unwrap();
    assert!(
        fs::read_to_string(&managed)
            .unwrap()
            .contains("client_secret = test_secret")
    );
    run(Job::Forget).unwrap();
    let folder = home.join("Downloads");
    fs::create_dir(&folder).unwrap();
    let json = folder.join("client.json");
    let raw = r#"{"installed":{"client_id":"test.apps.googleusercontent.com","client_secret":"test_secret"}}"#;
    fs::write(&json, raw).unwrap();
    let Outcome::Connected(profiles, _) =
        run(Job::Connect(Login::DesktopFile(json.clone()))).unwrap()
    else {
        panic!()
    };
    let record = home.join("gt-files/drive/client-path.json");
    assert!(!fs::read_to_string(&record).unwrap().contains("test_secret"));
    for path in [folder, json.clone()] {
        let Err(error) = run(Job::Backup {
            remote: profiles[0].clone(),
            sources: vec![path],
            preview: false,
        }) else {
            panic!()
        };
        assert!(error.to_string().contains("credenciais"));
        assert!(!home.join("attempted-upload").exists());
    }
    run(Job::Forget).unwrap();
    assert!(!record.exists());
    assert_eq!(fs::read_to_string(json).unwrap(), raw);
}

#[test]
#[ignore = "requires rclone in PATH, entirely local"]
fn encrypted_schedule() {
    if std::env::var("GT_DRIVE_LOCAL_TEST").as_deref() == Ok("encrypted_schedule") {
        return isolated_job();
    }
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("rclone.conf");
    let crypt = home.path().join("storage");
    let executable = gt_files::platform::tools::find_rclone().unwrap();
    let password = Command::new(executable)
        .args(["--config", "/dev/null", "obscure", "fake-test-key"])
        .output()
        .unwrap();
    assert!(password.status.success());
    fs::write(
        &file,
        format!(
            "[googleDrive]\ntype = drive\nscope = drive\n\n[test]\ntype = crypt\nremote = {}\npassword = {}\n",
            crypt.display(),
            String::from_utf8(password.stdout).unwrap().trim()
        ),
    )
    .unwrap();
    let original = fs::read(&file).unwrap();
    isolated("encrypted_schedule", home.path());
    assert_eq!(fs::read(file).unwrap(), original);
    assert!(crypt.is_dir());
    assert!(!crypt.join("GTFiles").exists());
}

fn isolated_job() {
    // Só executar no ambiente temporário preparado pelo teste acima.
    assert_eq!(
        fs::read_to_string("isolated-drive-fixture").unwrap(),
        "encrypted_schedule"
    );
    let root = std::env::current_dir().unwrap();
    let data = root.join("data");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("item"), "private").unwrap();
    let run = |job| execute(job, &CancelToken::new(), &|_| {}).unwrap();
    let Outcome::Remotes(profiles) = run(Job::Discover) else {
        panic!()
    };
    assert_eq!(profiles.len(), 1);
    let remote = profiles[0].clone();
    assert_eq!(remote.kind, Kind::Crypt);
    let schedule = Schedule::create(remote.clone(), vec![data.clone()], Frequency::Weekly).unwrap();
    assert!(!schedule.due());
    let mut plan = serde_json::to_value(&schedule).unwrap();
    plan["next"] = 0.into();
    fs::write(root.join("gt-files/drive/schedule.json"), plan.to_string()).unwrap();
    let plan = Schedule::load().unwrap().unwrap();
    assert!(plan.due());
    run(Job::Scheduled(plan.clone()));
    assert!(execute(Job::Scheduled(plan), &CancelToken::new(), &|_| {}).is_err());
    let updated = Schedule::load().unwrap().unwrap();
    assert!(!updated.due());
    updated.remove().unwrap();
    assert!(Schedule::load().unwrap().is_none());
    let Outcome::Entries(_, list) = run(Job::Browse(remote.clone(), "Atual".into())) else {
        panic!()
    };
    assert_eq!(list.len(), 1);
    let restore = root.join("out");
    fs::create_dir(&restore).unwrap();
    run(Job::Restore {
        remote,
        item: format!("Atual/{}", list[0].name),
        parent: restore.clone(),
    });
    let dir = fs::read_dir(restore)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(dir.join("item")).unwrap(), b"private");
}
