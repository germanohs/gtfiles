//! Endereço, histórico e opções que mudam a listagem da aba.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::ExplorerController;
use crate::core::models::{directory_counts, format_integer};
use crate::core::network_models::{NetworkConnectRequest, parse_network_uri};
use crate::core::paths::{expand_address, normalize_lexical};

// Somente os dados necessários para desfazer o último passo se a leitura falhar.
enum Step {
    Visit { forward: Vec<PathBuf> },
    Back,
    Forward,
    Replace,
}

pub(super) struct PendingNavigation {
    version: u64,
    tab_id: u64,
    previous: PathBuf,
    step: Step,
}

impl ExplorerController {
    pub fn navigate_address(&mut self, raw: &str) -> Option<NetworkConnectRequest> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(net_req) = parse_network_uri(trimmed) {
            return Some(net_req);
        }
        let home = crate::platform::paths::home_dir();
        let path = expand_address(trimmed, &home, &self.state.active_tab().current_path);
        self.navigate(path, true);
        None
    }

    pub fn navigate(&mut self, path: PathBuf, remember: bool) {
        let full = normalize_lexical(&path);
        let tab = self.state.active_tab_mut();
        let step = if remember && full != tab.current_path {
            Step::Visit {
                forward: std::mem::take(&mut tab.forward_stack),
            }
        } else {
            Step::Replace
        };
        self.navigate_step(full, step);
    }

    fn navigate_step(&mut self, full: PathBuf, step: Step) {
        let tab = self.state.active_tab();
        if !self.state.is_loading
            && tab.search_text.is_empty()
            && tab.active_search_request.is_none()
        {
            let items = Arc::clone(&self.state.all_items);
            self.cache.remember(
                &self.state.active_tab().current_path,
                self.state.show_hidden,
                items,
            );
        }
        let tab = self.state.active_tab_mut();
        let previous = std::mem::replace(&mut tab.current_path, full.clone());
        match step {
            Step::Visit { .. } | Step::Forward => tab.back_stack.push(previous.clone()),
            Step::Back => tab.forward_stack.push(previous.clone()),
            Step::Replace => {}
        }
        let tab_id = tab.id;
        tab.active_search_request = None;
        tab.search_text.clear();
        let cached = self.cache.take(&full, self.state.show_hidden);
        self.load_directory(full);
        if let Some(items) = cached {
            self.state.all_items = items;
            self.state.recompute_visible();
        }
        self.pending_nav = Some(PendingNavigation {
            version: self.state.load_version,
            tab_id,
            previous,
            step,
        });
    }

    pub fn revert_failed_navigation(&mut self) -> bool {
        let Some(nav) = self.pending_nav.take() else {
            return false;
        };
        if self.state.load_version != nav.version || self.state.active_tab().id != nav.tab_id {
            return false;
        }
        let tab = self.state.active_tab_mut();
        if tab.current_path == nav.previous {
            return false;
        }
        // Uma entrada indisponível, já retirada da pilha de origem, não deve ser tentada de novo.
        match nav.step {
            Step::Visit { forward } => {
                tab.back_stack.pop();
                tab.forward_stack = forward;
            }
            Step::Back => {
                tab.forward_stack.pop();
            }
            Step::Forward => {
                tab.back_stack.pop();
            }
            Step::Replace => {}
        }
        tab.current_path = nav.previous;
        self.reload();
        true
    }

    pub fn go_back(&mut self) {
        if let Some(prev) = self.state.active_tab_mut().back_stack.pop() {
            self.navigate_step(prev, Step::Back);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.state.active_tab_mut().forward_stack.pop() {
            self.navigate_step(next, Step::Forward);
        }
    }

    pub fn go_up(&mut self) {
        if let Some(parent) = self
            .state
            .active_tab()
            .current_path
            .parent()
            .map(Path::to_path_buf)
        {
            self.navigate(parent, true);
        }
    }

    pub fn reload(&mut self) {
        let path = self.state.active_tab().current_path.clone();
        self.load_directory(path);
    }

    pub fn visible_hidden(&self) -> bool {
        self.state
            .active_tab()
            .active_search_request
            .as_ref()
            .map_or(self.state.show_hidden, |q| q.show_hidden)
    }

    pub fn searches_subfolders(&self) -> bool {
        self.state
            .active_tab()
            .active_search_request
            .as_ref()
            .map_or(self.state.settings.search_subfolders, |q| {
                q.search_subfolders
            })
    }

    pub fn set_show_hidden(&mut self, show: bool) {
        if self.state.show_hidden != show || self.visible_hidden() != show {
            self.state.show_hidden = show;
            // O botão vale também para a pesquisa avançada ativa; recarregar não mistura o global.
            if let Some(req) = self.state.active_tab_mut().active_search_request.as_mut() {
                req.show_hidden = show;
            }
            self.reload();
        }
    }

    pub fn set_search_subfolders(&mut self, enabled: bool) {
        if self.state.settings.search_subfolders != enabled || self.searches_subfolders() != enabled
        {
            self.state.settings.search_subfolders = enabled;
            if let Some(req) = self.state.active_tab_mut().active_search_request.as_mut() {
                req.search_subfolders = enabled;
            }
            if !self.state.active_tab().search_text.trim().is_empty()
                || self.state.active_tab().active_search_request.is_some()
            {
                self.reload();
            }
        }
    }

    pub fn set_search_text(&mut self, text: String) {
        self.state.active_tab_mut().search_text = text;
        if self.state.active_tab().active_search_request.is_some()
            || self.state.settings.search_subfolders
        {
            self.reload();
        } else {
            self.state.recompute_visible();
            let text = self.state.active_tab().search_text.trim();
            self.state.status = if text.is_empty() {
                directory_counts(self.state.dir_count as u64, self.state.file_count as u64)
            } else {
                tf!(
                    "{} item(ns) encontrado(s) para \"{}\"",
                    "{} item(s) found for \"{}\"",
                    format_integer(self.state.visible.len() as u64),
                    text
                )
            };
        }
    }
}
