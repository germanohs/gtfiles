pub mod archive;
pub mod content_prefilter;
pub mod content_reader;
pub mod controller;
pub mod file_operations;
pub mod find_text_worker;
pub mod folder_stats;
pub mod search_service;
pub mod settings_store;
pub mod state;
#[cfg(target_os = "linux")]
mod trigram;
pub mod dir_cache;
mod regex_stream;
