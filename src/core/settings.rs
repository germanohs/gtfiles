//! Preferências do usuário, com valores padrão e correção dos valores fora do limite.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use uuid::Uuid;

use crate::core::network_models::NetworkBookmark;

pub const PARALLEL_OPTIONS: &[usize] = &[1, 2, 4, 8, 12, 16, 24, 32, 48, 64];
pub const REFRESH_INTERVAL_OPTIONS: &[u64] = &[1, 2];
pub const FILE_ROW_HEIGHT_OPTIONS: &[i32] = &[20, 22, 24, 26, 28, 32, 36, 40, 45, 52, 60, 72];
pub const DEFAULT_FILE_ROW_HEIGHT: i32 = 26;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Idioma da interface. `System` segue o idioma do sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    System,
    Portuguese,
    English,
}

impl Language {
    pub fn lang(self) -> crate::i18n::Lang {
        match self {
            Language::System => crate::i18n::system(),
            Language::Portuguese => crate::i18n::Lang::Pt,
            Language::English => crate::i18n::Lang::En,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationProfile {
    pub scanners: usize,
    pub workers: usize,
    pub refresh_interval_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct ExplorerSettings {
    #[serde(default)]
    pub favorites: Vec<String>,
    #[serde(default)]
    pub network_bookmarks: Vec<NetworkBookmark>,
    #[serde(default = "default_scanners", skip_serializing)]
    pub scanners: usize,
    #[serde(default = "default_workers", skip_serializing)]
    pub workers: usize,
    #[serde(default = "default_scanners")]
    pub copy_scanners: usize,
    #[serde(default = "default_workers")]
    pub copy_workers: usize,
    #[serde(default)]
    pub continuous_write: bool,
    /// Guardar os resultados localmente, inclusive depois de fechar a janela.
    #[serde(default = "default_true")]
    pub record_history: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_dir: Option<String>,
    /// Zero mantém os registros até a exclusão manual.
    #[serde(default)]
    pub history_retention_days: u32,
    /// Ausência usa os comandos padrão. Uma lista vazia é uma escolha explícita.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar_commands: Option<Vec<String>>,
    /// Ordem dos comandos, inclusive os ocultos. Vazia mantém a ordem do catálogo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub toolbar_order: Vec<String>,
    #[serde(default = "default_scanners")]
    pub delete_scanners: usize,
    #[serde(default = "default_workers")]
    pub delete_workers: usize,
    #[serde(default = "default_refresh")]
    pub refresh_interval_seconds: u64,
    /// Só vale para a sessão atual. Toda nova sessão começa com busca recursiva.
    #[serde(skip, default = "default_true")]
    pub search_subfolders: bool,
    /// Mostra o painel de detalhes do item selecionado (à direita da lista).
    #[serde(default = "default_true")]
    pub show_details_panel: bool,
    /// Colunas opcionais da lista de arquivos (a coluna Nome aparece sempre).
    #[serde(default = "default_true")]
    pub show_column_modified: bool,
    #[serde(default = "default_true")]
    pub show_column_kind: bool,
    #[serde(default = "default_true")]
    pub show_column_size: bool,
    /// Ordem das colunas ("name", "location", "modified", "kind", "size"); vazia, a de fábrica.
    #[serde(default)]
    pub column_order: Vec<String>,
    /// Larguras escolhidas, em pontos; as demais colunas usam a padrão.
    #[serde(default)]
    pub column_widths: BTreeMap<String, u32>,
    #[serde(default = "default_row_height")]
    pub file_row_height: i32,
    #[serde(default)]
    pub theme_mode: ThemeMode,
    /// Cor de destaque em `0xRRGGBB`; `None` usa a do tema.
    #[serde(default)]
    pub accent_color: Option<u32>,
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub operation_profile_version: i32,
    #[serde(default = "default_window_width")]
    pub window_width: i32,
    #[serde(default = "default_window_height")]
    pub window_height: i32,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_y: Option<i32>,
    /// Seções recolhidas da barra lateral ("lugares", "favoritos", "unidades", "rede").
    #[serde(default)]
    pub collapsed_sections: Vec<String>,
    /// Abas abertas na última sessão (reabertas na próxima).
    #[serde(default)]
    pub last_tabs: Vec<String>,
    #[serde(default)]
    pub last_active_tab: usize,
    /// Onde fica o arquivo de configuração: pasta do aplicativo, pasta de trabalho atual ou manual.
    #[serde(default)]
    pub config_location: ConfigLocation,
    /// Grupos do painel esquerdo que iniciam FECHADOS ao abrir o app:
    /// "arvore", "inicio", "sistema", "favoritos", "unidades", "rede".
    #[serde(default = "default_start_closed")]
    pub start_closed: Vec<String>,
    /// Itens de terminal mostrados no menu de botão direito das pastas (chaves de
    /// `TERMINAL_MENU`). Os comandos cargo só aparecem em pastas com `Cargo.toml`.
    #[serde(default = "default_terminal_menu")]
    pub terminal_menu: Vec<String>,
    /// Escolha da 0.0.20 de abrir por X11. A versão 2 não a usa; fica para não se perder se a
    /// pessoa voltar à anterior.
    #[serde(default)]
    pub window_use_x11: bool,
    /// Migração da preferência de janela (1 = padrão Wayland nativo + regra do KWin).
    #[serde(default)]
    pub window_pref_version: u32,
    /// Consulta a última release no GitHub ao abrir.
    #[serde(default = "default_true")]
    pub check_updates: bool,
    /// Pasta escolhida quando `config_location = Manual`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConfigLocation {
    /// Pasta do aplicativo.
    #[default]
    AppFolder,
    /// Pasta de trabalho atual do processo (de onde o aplicativo foi iniciado).
    WorkingDir,
    /// Pasta informada manualmente.
    Manual,
}

impl ConfigLocation {
    pub fn label(self) -> &'static str {
        match self {
            ConfigLocation::AppFolder => t!("Pasta do aplicativo", "Application folder"),
            ConfigLocation::WorkingDir => t!(
                "Pasta corrente (de onde foi iniciado)",
                "Working folder (where it was started from)"
            ),
            ConfigLocation::Manual => t!("Pasta informada manualmente", "Manually entered folder"),
        }
    }
}

/// Itens de terminal do menu das pastas: (chave, rótulo, comando). Sem comando = só abre o
/// terminal na pasta; com comando = abre o terminal, executa e deixa a saída à vista.
pub const TERMINAL_MENU: &[(&str, &str, Option<&str>)] = &[
    ("terminal", "Abrir no terminal", None),
    (
        "build_release",
        "cargo build --release",
        Some("cargo build --release"),
    ),
    ("clean", "cargo clean", Some("cargo clean")),
    (
        "clean_build_release",
        "cargo clean + build --release",
        Some("cargo clean && cargo build --release"),
    ),
    ("build", "cargo build", Some("cargo build")),
    (
        "run_release",
        "cargo run --release",
        Some("cargo run --release"),
    ),
    ("run", "cargo run", Some("cargo run")),
    ("check", "cargo check", Some("cargo check")),
    ("test", "cargo test", Some("cargo test")),
    ("clippy", "cargo clippy", Some("cargo clippy")),
    ("update", "cargo update", Some("cargo update")),
];

/// Rótulo de um item de `TERMINAL_MENU` na língua ativa (os comandos cargo não se traduzem).
pub fn terminal_menu_label(key: &str, label: &'static str) -> &'static str {
    if key == "terminal" {
        t!("Abrir no terminal", "Open in terminal")
    } else {
        label
    }
}

/// Por padrão: abrir no terminal, `cargo build --release` e `cargo clean`.
pub fn default_terminal_menu() -> Vec<String> {
    vec![
        "terminal".to_string(),
        "build_release".to_string(),
        "clean".to_string(),
    ]
}

/// Por padrão o grupo "Início" (e "Sistema de arquivos") da árvore iniciam fechados.
pub fn default_start_closed() -> Vec<String> {
    vec!["inicio".to_string(), "sistema".to_string()]
}

/// Grupos do painel esquerdo configuráveis (chave, rótulo na língua ativa).
pub fn sidebar_groups() -> [(&'static str, &'static str); 6] {
    [
        (
            "arvore",
            t!(
                "Árvore de pastas (seção inteira)",
                "Folder tree (whole section)"
            ),
        ),
        ("inicio", t!("Início (na árvore)", "Home (in the tree)")),
        (
            "sistema",
            t!(
                "Sistema de arquivos (na árvore)",
                "File system (in the tree)"
            ),
        ),
        ("favoritos", t!("Favoritos", "Favorites")),
        ("unidades", t!("Este computador", "This computer")),
        ("rede", t!("Rede", "Network")),
    ]
}

/// Tamanho mínimo da janela principal: o mesmo pedido ao sistema e aceito ao restaurar.
pub const MIN_WINDOW_WIDTH: i32 = 480;
pub const MIN_WINDOW_HEIGHT: i32 = 420;

fn default_window_width() -> i32 {
    1480
}

fn default_window_height() -> i32 {
    880
}

fn default_scanners() -> usize {
    32
}

fn default_workers() -> usize {
    8
}

fn default_refresh() -> u64 {
    1
}

fn default_true() -> bool {
    true
}

fn default_row_height() -> i32 {
    DEFAULT_FILE_ROW_HEIGHT
}

impl Default for ExplorerSettings {
    fn default() -> Self {
        Self {
            favorites: Vec::new(),
            network_bookmarks: Vec::new(),
            scanners: 32,
            workers: 8,
            copy_scanners: 32,
            copy_workers: 8,
            continuous_write: false,
            record_history: true,
            history_dir: None,
            history_retention_days: 0,
            toolbar_commands: None,
            toolbar_order: Vec::new(),
            delete_scanners: 32,
            delete_workers: 8,
            refresh_interval_seconds: 1,
            search_subfolders: true,
            show_details_panel: true,
            show_column_modified: true,
            show_column_kind: true,
            show_column_size: true,
            column_order: Vec::new(),
            column_widths: BTreeMap::new(),
            file_row_height: DEFAULT_FILE_ROW_HEIGHT,
            theme_mode: ThemeMode::System,
            accent_color: None,
            language: Language::System,
            operation_profile_version: 0,
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_maximized: false,
            window_x: None,
            window_y: None,
            collapsed_sections: Vec::new(),
            last_tabs: Vec::new(),
            last_active_tab: 0,
            config_location: ConfigLocation::AppFolder,
            config_dir: None,
            start_closed: default_start_closed(),
            terminal_menu: default_terminal_menu(),
            window_use_x11: false,
            window_pref_version: 1,
            check_updates: true,
        }
    }
}

impl ExplorerSettings {
    pub fn load_from(path: &Path) -> Self {
        let mut settings = fs::read_to_string(path)
            .ok()
            .and_then(|raw| {
                serde_json::from_str::<ExplorerSettings>(&raw)
                    .inspect_err(|_| {
                        // Arquivo de outra versão ou editado à mão: o próximo salvamento gravaria o
                        // padrão por cima (favoritos, abas); uma cópia fica ao lado para recuperar.
                        let mut backup = path.as_os_str().to_owned();
                        backup.push(".bak");
                        let _ = fs::write(backup, &raw);
                    })
                    .ok()
            })
            .unwrap_or_default();
        settings.normalize();
        settings
    }

    pub fn normalize(&mut self) {
        if self.operation_profile_version < 1 {
            self.scanners = 32;
            self.workers = 8;
            self.refresh_interval_seconds = 1;
            self.operation_profile_version = 1;
        }
        if !PARALLEL_OPTIONS.contains(&self.scanners) {
            self.scanners = 32;
        }
        if !PARALLEL_OPTIONS.contains(&self.workers) {
            self.workers = 8;
        }
        if self.operation_profile_version < 2 {
            self.copy_scanners = self.scanners;
            self.delete_scanners = self.scanners;
            self.copy_workers = self.workers;
            self.delete_workers = self.workers;
            self.operation_profile_version = 2;
        }
        if !PARALLEL_OPTIONS.contains(&self.copy_scanners) {
            self.copy_scanners = 32;
        }
        if !PARALLEL_OPTIONS.contains(&self.delete_scanners) {
            self.delete_scanners = 32;
        }
        if !PARALLEL_OPTIONS.contains(&self.copy_workers) {
            self.copy_workers = 8;
        }
        if !PARALLEL_OPTIONS.contains(&self.delete_workers) {
            self.delete_workers = 8;
        }
        self.scanners = self.copy_scanners;
        self.workers = self.copy_workers;
        if !REFRESH_INTERVAL_OPTIONS.contains(&self.refresh_interval_seconds) {
            self.refresh_interval_seconds = 1;
        }
        if !FILE_ROW_HEIGHT_OPTIONS.contains(&self.file_row_height) {
            self.file_row_height = DEFAULT_FILE_ROW_HEIGHT;
        }
        if self.window_pref_version < 1 {
            // Wayland nativo (nítido em escala fracionária) é o padrão; a posição
            // é lembrada por uma regra de janela do KWin (Preferências → Janela).
            self.window_use_x11 = false;
            self.window_pref_version = 1;
        }
        self.window_width = self.window_width.clamp(MIN_WINDOW_WIDTH, 7680);
        self.window_height = self.window_height.clamp(MIN_WINDOW_HEIGHT, 4320);
        self.normalize_network_bookmarks();
    }

    pub fn normalize_network_bookmarks(&mut self) {
        let mut deduped: Vec<NetworkBookmark> = Vec::with_capacity(self.network_bookmarks.len());
        for raw in std::mem::take(&mut self.network_bookmarks) {
            let bm = raw.normalized();
            if bm.host.is_empty() {
                continue;
            }
            if let Some(existing) = deduped.iter_mut().find(|e| e.matches_key(&bm)) {
                *existing = bm;
            } else {
                deduped.push(bm);
            }
        }
        deduped.sort_by(|a, b| crate::core::models::compare_ci(&a.name, &b.name));
        self.network_bookmarks = deduped;
    }

    pub fn upsert_network_bookmark(&mut self, bookmark: NetworkBookmark) {
        let bm = bookmark.normalized();
        if bm.host.is_empty() {
            return;
        }
        if let Some(existing) = self
            .network_bookmarks
            .iter_mut()
            .find(|e| e.matches_key(&bm))
        {
            *existing = bm;
        } else {
            self.network_bookmarks.push(bm);
        }
        self.normalize_network_bookmarks();
    }

    pub fn remove_network_bookmark(&mut self, target: &NetworkBookmark) -> bool {
        let before = self.network_bookmarks.len();
        self.network_bookmarks
            .retain(|existing| !existing.matches_key(target));
        self.network_bookmarks.len() != before
    }

    pub fn get_operation_profile(&self, deleting: bool) -> OperationProfile {
        OperationProfile {
            scanners: if deleting {
                self.delete_scanners
            } else {
                self.copy_scanners
            },
            workers: if deleting {
                self.delete_workers
            } else {
                self.copy_workers
            },
            refresh_interval_seconds: self.refresh_interval_seconds,
        }
    }

    pub fn save_to(&mut self, path: &Path) -> io::Result<()> {
        // Nos dois sistemas, renomear por cima troca o arquivo de uma vez.
        self.save_to_with(path, |tmp, dst| fs::rename(tmp, dst))
    }

    pub fn save_to_with<F>(&mut self, path: &Path, replace_fn: F) -> io::Result<()>
    where
        F: FnOnce(&Path, &Path) -> io::Result<()>,
    {
        self.normalize();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        let tmp_path = path.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4().simple()));
        let written = File::create(&tmp_path).and_then(|mut f| {
            f.write_all(json.as_bytes())?;
            f.sync_all()
        });
        if let Err(err) = written.and_then(|()| replace_fn(&tmp_path, path)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }
}
