#[macro_use]
pub mod i18n;

pub mod app;
pub mod build_info;
pub mod core;
pub mod platform;

#[cfg(feature = "gui")]
pub mod fluent;
#[cfg(feature = "gui")]
pub mod gui;

pub use crate::app::archive;
pub use crate::app::content_reader;
pub use crate::app::controller;
pub use crate::app::file_operations;
pub use crate::app::find_text_worker;
pub use crate::app::folder_stats;
pub use crate::app::search_service;
pub use crate::core::binary_filter;
pub use crate::core::matcher;
pub use crate::core::models;
pub use crate::core::operation_progress;
pub use crate::core::parallel;
pub use crate::core::paths;
pub use crate::core::search_query;
pub use crate::core::search_results;

pub mod native_copier {
    pub use crate::core::file_snapshot::FileSnapshot;
    pub use crate::platform::copier::*;
}

pub mod network {
    pub use crate::core::network_models::*;
    pub use crate::platform::network::*;
}

pub mod storage {
    pub use crate::platform::parsers::*;
    pub use crate::platform::storage::*;
    pub use crate::platform::types::StorageVolume;
}

pub mod settings {
    pub use crate::app::settings_store::*;
    pub use crate::core::settings::*;
    pub use crate::platform::paths::home_dir;
}

pub mod linux_desktop {
    use std::path::PathBuf;
    pub use crate::core::paths::{parse_uri_list, path_to_file_uri, paths_to_uri_list};
    pub use crate::platform::desktop::{list_mounted_volumes, open_with_default_app};
    pub use crate::platform::paths::default_places;
    pub use crate::platform::types::MountedVolume;

    pub fn expand_user_path(raw: &str) -> PathBuf {
        crate::core::paths::expand_user_path_with_home(raw, &crate::platform::paths::home_dir())
    }
}
