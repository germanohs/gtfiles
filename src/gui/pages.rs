//! Páginas do menu lateral. A do explorador fica em `app/explorer.rs`.
mod about;
mod operations;
mod search;
mod settings;

pub(super) use self::operations::HistoryView;
pub(super) use self::search::SearchForm;
pub(super) use self::settings::SettingsState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Explorer,
    Search,
    Operations,
    Settings,
    About,
}
