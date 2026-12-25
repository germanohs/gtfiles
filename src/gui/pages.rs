//! Páginas do NavigationView (padrão WinUI 3, kit `fluent`): Pesquisa, Operações,
//! Configurações e Sobre. A do Explorador fica em `app/explorer.rs`.
mod about;
mod operations;
mod search;
mod settings;

pub use self::search::AdvancedSearchForm;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Explorer,
    Search,
    Operations,
    Drive,
    Settings,
    About,
}

const FIELD_W: f32 = 320.0;
