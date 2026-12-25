//! Regras do programa sem interface: listagem, pesquisa, operações de arquivo, Drive e preferências.
pub mod archive;
pub mod content_prefilter;
pub mod content_reader;
pub mod controller;
pub mod directory;
pub mod drive;
pub mod export;
pub mod file_operations;
pub mod find_text_worker;
pub mod folder_stats;
mod regex_stream;
pub mod search_service;
pub mod settings_store;
pub mod state;
#[cfg(target_os = "linux")]
mod trigram;
pub mod update_check;
