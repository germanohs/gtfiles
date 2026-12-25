//! Consulta a última release no GitHub. Só compara a versão; o download fica com o navegador.
use serde::Deserialize;
use std::process::Command;

pub const RELEASES: &str = "https://github.com/germanohs/gtfiles/releases";
const LATEST_API: &str = "https://api.github.com/repos/germanohs/gtfiles/releases/latest";

/// Plataformas com pacote publicado nas releases.
pub const SUPPORTED: bool = cfg!(all(
    any(windows, target_os = "linux"),
    target_arch = "x86_64"
));
const ASSET_SUFFIX: &str = if cfg!(windows) {
    "-windows-x86_64.zip"
} else {
    "-linux-x86_64.tar.gz"
};

/// Versão mais nova que `current` e com pacote terminado em `suffix`, lida do JSON da API.
/// Só aceita números separados por ponto, então a versão pode entrar numa URL.
pub fn newer_version(json: &str, current: &str, suffix: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
    }
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    let release: Release = serde_json::from_str(json).ok()?;
    let version = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);
    let parse = |v: &str| -> Option<Vec<u64>> { v.split('.').map(|n| n.parse().ok()).collect() };
    let newer = parse(version)? > parse(current)?;
    let packaged = release.assets.iter().any(|a| a.name.ends_with(suffix));
    (newer && packaged && !release.draft && !release.prerelease).then(|| version.to_owned())
}

/// Usa o curl do sistema (Linux e Windows 10+): o projeto não tem cliente HTTP.
pub fn check() -> Result<Option<String>, String> {
    if !SUPPORTED {
        return Ok(None);
    }
    let curl = if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(
            || "curl.exe".into(),
            |root| std::path::Path::new(&root).join(r"System32\curl.exe"),
        )
    } else {
        "curl".into()
    };
    let mut cmd = Command::new(curl);
    cmd.args(["-fsSL", "--max-time", "15"])
        .args(["-H", "Accept: application/vnd.github+json"])
        .args([
            "-A",
            concat!("GTFiles/", env!("GT_APP_VERSION")),
            LATEST_API,
        ]);
    crate::platform::tools::configure_background_command(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let json = String::from_utf8_lossy(&out.stdout);
    Ok(newer_version(
        &json,
        crate::build_info::APP_VERSION,
        ASSET_SUFFIX,
    ))
}

#[cfg(test)]
mod tests {
    use super::newer_version;

    #[test]
    fn only_newer_published_releases_with_a_package_count() {
        let json = |tag: &str, extra: &str| {
            format!(
                r#"{{"tag_name":"{tag}"{extra},"assets":[{{"name":"GTFiles-x-linux-x86_64.tar.gz"}}]}}"#
            )
        };
        let linux = "-linux-x86_64.tar.gz";
        assert_eq!(
            newer_version(&json("v0.0.18", ""), "0.0.17", linux).as_deref(),
            Some("0.0.18")
        );
        assert_eq!(
            newer_version(&json("v0.1.0", ""), "0.0.99", linux).as_deref(),
            Some("0.1.0")
        );
        assert_eq!(newer_version(&json("v0.0.17", ""), "0.0.17", linux), None);
        assert_eq!(newer_version(&json("v0.0.9", ""), "0.0.17", linux), None);
        // Sem pacote desta plataforma (a 0.0.18 saiu sem macOS).
        assert_eq!(
            newer_version(&json("v0.0.18", ""), "0.0.17", "-macos-universal.zip"),
            None
        );
        assert_eq!(
            newer_version(&json("v0.0.18", r#","prerelease":true"#), "0.0.17", linux),
            None
        );
        assert_eq!(
            newer_version(&json("v0.0.18-rc1", ""), "0.0.17", linux),
            None
        );
        assert_eq!(newer_version("not json", "0.0.17", linux), None);
    }
}
