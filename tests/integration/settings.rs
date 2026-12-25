//! Configurações: versões antigas, valores guardados e arquivo inválido.
use std::fs;
use tempfile::TempDir;

use gt_files::core::settings::{
    DEFAULT_FILE_ROW_HEIGHT, ExplorerSettings, OperationProfile, ThemeMode,
};

#[test]
fn first_version_is_migrated_with_the_new_defaults() {
    let mut old: ExplorerSettings =
        serde_json::from_str(r#"{"Scanners":2,"Workers":4,"Favorites":["/home/user/Projetos"]}"#)
            .unwrap();
    old.normalize();
    assert_eq!(old.operation_profile_version, 2);
    assert_eq!(old.copy_scanners, 32);
    assert_eq!(old.copy_workers, 8);
    assert_eq!(old.delete_scanners, 32);
    assert_eq!(old.delete_workers, 8);
    assert_eq!(old.favorites, vec!["/home/user/Projetos"]);
    assert_eq!(old.theme_mode, ThemeMode::System);
    assert_eq!(old.file_row_height, DEFAULT_FILE_ROW_HEIGHT);
}

#[test]
fn shared_profile_becomes_copy_and_delete_profiles() {
    let mut v1: ExplorerSettings = serde_json::from_str(
        r#"{"OperationProfileVersion":1,"Scanners":16,"Workers":32,"RefreshIntervalSeconds":2,"FileRowHeight":60,"Favorites":["/tmp"]}"#,
    )
    .unwrap();
    v1.normalize();
    assert!(!v1.continuous_write);
    assert!(!ExplorerSettings::default().continuous_write);
    assert_eq!(
        v1.get_operation_profile(false),
        OperationProfile {
            scanners: 16,
            workers: 32,
            refresh_interval_seconds: 2
        }
    );
    assert_eq!(
        v1.get_operation_profile(true),
        OperationProfile {
            scanners: 16,
            workers: 32,
            refresh_interval_seconds: 2
        }
    );
    assert_eq!(v1.file_row_height, 60);

    // Atomic save + reload resets search_subfolders to true
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("settings.json");
    v1.search_subfolders = false;
    v1.copy_workers = 4;
    v1.delete_workers = 16;
    v1.save_to(&cfg).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    for obsolete in ["Scanners", "Workers", "SearchSubfolders"] {
        assert!(stored.get(obsolete).is_none(), "{obsolete}");
    }
    let reloaded = ExplorerSettings::load_from(&cfg);
    assert!(reloaded.search_subfolders);
    assert_eq!(reloaded.copy_workers, 4);
    assert_eq!(reloaded.delete_workers, 16);
}

#[test]
fn interface_choices_survive_a_reload() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("theme.json");
    let mut settings = ExplorerSettings {
        file_row_height: 22,
        theme_mode: ThemeMode::Dark,
        continuous_write: true,
        ..Default::default()
    };
    settings.save_to(&cfg).unwrap();
    let loaded = ExplorerSettings::load_from(&cfg);
    assert_eq!(loaded.file_row_height, 22);
    assert_eq!(loaded.theme_mode, ThemeMode::Dark);
    assert!(loaded.continuous_write);
}

#[test]
fn window_geometry_persists_in_settings() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("window-geom.json");
    let mut s = ExplorerSettings::default();
    assert_eq!(s.window_width, 1480);
    assert_eq!(s.window_height, 880);
    assert!(!s.window_maximized);
    s.window_width = 1600;
    s.window_height = 940;
    s.window_maximized = true;
    s.window_x = Some(120);
    s.window_y = Some(80);
    s.save_to(&cfg).unwrap();
    let loaded = ExplorerSettings::load_from(&cfg);
    assert_eq!(loaded.window_width, 1600);
    assert_eq!(loaded.window_height, 940);
    assert!(loaded.window_maximized);
    assert_eq!(loaded.window_x, Some(120));
    assert_eq!(loaded.window_y, Some(80));
}

/// JSON inválido carrega o padrão, mas o original fica em `.bak` (favoritos, abas).
#[test]
fn invalid_settings_json_is_kept_as_bak() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("settings.json");
    fs::write(&cfg, r#"{"Favorites": ["#).unwrap();
    assert_eq!(ExplorerSettings::load_from(&cfg).scanners, 32);
    assert_eq!(
        fs::read_to_string(tmp.path().join("settings.json.bak")).unwrap(),
        r#"{"Favorites": ["#
    );
}
