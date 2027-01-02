//! Carimbo de versão e data do GT Files.
//!
//! * `cargo build --release` → incrementa o patch em `VERSION` (ex.: 0.0.7 → 0.0.8), grava a data/hora
//!   local em `BUILD_DATE` e sincroniza `version` do `[package]` no `Cargo.toml`.
//! * perfis locais, como `debug` e `rapido` → apenas leem os valores atuais, sem incrementar.
//!
//! Os valores chegam ao código como `env!("GT_APP_VERSION")`, `env!("GT_BUILD_DATE")` e
//! `env!("GT_BUILD_PROFILE")`, exibidos no título da janela, em Propriedades e em Sobre.
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    // Verifique o destino antes de atualizar a versão ou a data do projeto.
    let target = env::var("CARGO_CFG_TARGET_OS").expect("Cargo target OS");
    assert!(
        target == "linux",
        "GT Files 2 supports Linux only (target OS: {target})."
    );

    println!("cargo:rerun-if-changed=VERSION");
    println!("cargo:rerun-if-changed=BUILD_DATE");
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string());
    let root = Path::new(&manifest_dir);
    let version_path = root.join("VERSION");
    let date_path = root.join("BUILD_DATE");
    let cargo_toml_path = root.join("Cargo.toml");

    let current_version = fs::read_to_string(&version_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| env::var("CARGO_PKG_VERSION").ok())
        .unwrap_or_else(|| "0.0.0".to_string());

    // PROFILE também vale "release" em perfis derivados. OUT_DIR fica em <perfil>/build/.../out.
    let out = env::var_os("OUT_DIR").expect("OUT_DIR");
    let profile = Path::new(&out)
        .ancestors()
        .find(|dir| dir.ends_with("build"))
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .unwrap_or("unknown");

    // `GT_NO_BUMP=1` permite compilar em release (ex.: benchmarks) sem gerar nova versão.
    if profile == "release" {
        println!("cargo:rerun-if-env-changed=GT_NO_BUMP");
    }
    let no_bump = env::var("GT_NO_BUMP").is_ok_and(|v| v == "1");
    let (final_version, final_date) = if profile == "release" && !no_bump {
        // Só uma versão nova exige repetir o carimbo a cada compilação.
        println!("cargo:rerun-if-changed=.gt_always_trigger_release_stamp");
        let now_str = local_timestamp_string();
        let bumped = bump_patch_version(&current_version);
        let _ = fs::write(&version_path, format!("{bumped}\n"));
        let _ = fs::write(&date_path, format!("{now_str}\n"));
        sync_cargo_toml_version(&cargo_toml_path, &bumped);
        (bumped, now_str)
    } else {
        let saved_date = fs::read_to_string(&date_path)
            .map(|s| s.trim().to_string())
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(local_timestamp_string);
        (current_version, saved_date)
    };

    let rustc = rustc_version();
    let target = env::var("TARGET").unwrap_or_default();

    println!("cargo:rustc-env=GT_APP_NAME=GT Files");
    println!("cargo:rustc-env=GT_APP_VERSION={final_version}");
    println!("cargo:rustc-env=GT_BUILD_DATE={final_date}");
    println!("cargo:rustc-env=GT_BUILD_PROFILE={profile}");
    println!("cargo:rustc-env=GT_RUSTC_VERSION={rustc}");
    println!("cargo:rustc-env=GT_BUILD_TARGET={target}");
}

fn bump_patch_version(version: &str) -> String {
    let mut parts: Vec<u64> = version
        .split('.')
        .map(|p| p.trim().parse::<u64>().unwrap_or(0))
        .collect();
    while parts.len() < 3 {
        parts.push(0);
    }
    parts.truncate(3);
    parts[2] = parts[2].saturating_add(1);
    format!("{}.{}.{}", parts[0], parts[1], parts[2])
}

fn sync_cargo_toml_version(cargo_toml_path: &Path, new_version: &str) {
    let Ok(contents) = fs::read_to_string(cargo_toml_path) else {
        return;
    };
    let mut in_package = false;
    let mut updated = false;
    let mut out = String::with_capacity(contents.len() + 16);
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
        }
        if in_package && !updated && trimmed.starts_with("version") && trimmed.contains('=') {
            out.push_str(&format!("version = \"{new_version}\"\n"));
            updated = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if updated && out != contents {
        let _ = fs::write(cargo_toml_path, out);
    }
}

fn rustc_version() -> String {
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "rustc".to_string())
}

fn local_timestamp_string() -> String {
    if let Ok(output) = Command::new("date").arg("+%d/%m/%Y %H:%M:%S").output()
        && output.status.success()
    {
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    // Reserva em Rust puro (UTC) se o utilitário `date` não existir.
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{day:02}/{month:02}/{year:04} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}
