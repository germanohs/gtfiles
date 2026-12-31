//! Os controles da página, cada um ligado a uma preferência e gravado na hora.
use kit_rune::prelude::*;
use kit_rune::rune_kit::{Select, SelectOption, Switch};

use crate::core::settings::ExplorerSettings;
use crate::gui::app::GtApp;

/// A preferência que um controle muda.
pub(super) type Pref<T> = fn(&mut ExplorerSettings) -> &mut T;

impl GtApp {
    /// Muda uma preferência e grava.
    pub(in crate::gui) fn set_pref(&mut self, change: impl FnOnce(&mut ExplorerSettings)) {
        change(&mut self.ctrl.state.settings);
        // A falha da vez anterior sai da tela; se esta gravação falhar, o aviso volta.
        if self.save_error().is_some() {
            self.ctrl.state.status.clear();
        }
        self.ctrl.state.save_settings();
    }

    /// O aviso de que as preferências não foram gravadas.
    pub(super) fn save_error(&self) -> Option<&str> {
        let status = self.ctrl.state.status.as_str();
        [
            "Não foi possível salvar preferências",
            "Could not save preferences",
        ]
        .iter()
        .any(|failed| status.starts_with(failed))
        .then_some(status)
    }

    /// Lista de opções com a largura `width`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn choice<T: Copy + PartialEq + 'static>(
        &self,
        k: &Kit,
        layer: &mut Vec<El>,
        key: &'static str,
        name: &str,
        width: f32,
        options: &[(T, String)],
        current: T,
        pref: Pref<T>,
    ) -> El {
        let open = self.settings_view.open_list == Some(key);
        let values: Vec<T> = options.iter().map(|(value, _)| *value).collect();
        let labels: Vec<_> = options
            .iter()
            .enumerate()
            .map(|(i, (_, label))| SelectOption::new(i.to_string(), label))
            .collect();
        let chosen = values.iter().position(|value| *value == current);
        let select = Select::options(key, &labels)
            .label(name)
            .current(chosen.map(|i| i.to_string()).as_deref())
            .open(open)
            .on_toggle(move |s: &mut GtApp| s.settings_view.open_list = (!open).then_some(key))
            .on_close(|s: &mut GtApp| s.settings_view.open_list = None)
            .on_choose(move |s: &mut GtApp, id: &str, _: &mut Tx| {
                s.settings_view.open_list = None;
                let picked = id.parse().ok().and_then(|i: usize| values.get(i).copied());
                if let Some(value) = picked {
                    s.set_pref(|p| *pref(p) = value);
                }
            });
        row().w(width).child(select_field(select, k, layer))
    }
}

/// Duas ou três opções curtas lado a lado.
pub(super) fn segments<T: Copy + PartialEq + 'static>(
    k: &Kit,
    key: &'static str,
    name: &str,
    options: &[(T, &str)],
    current: T,
    pref: Pref<T>,
) -> El {
    let values: Vec<T> = options.iter().map(|(value, _)| *value).collect();
    let labels: Vec<&str> = options.iter().map(|(_, label)| *label).collect();
    let chosen = values.iter().position(|value| *value == current);
    SegmentedControl::new(&labels, chosen)
        .label(name)
        .fit()
        .on_pick(move |s: &mut GtApp, i, _| {
            let value = values[i];
            s.set_pref(|p| *pref(p) = value);
        })
        .build(k)
        .key(key)
}

/// Linha com um interruptor; `flip` faz a troca.
pub(super) fn toggle(
    k: &Kit,
    key: &'static str,
    title: &str,
    hint: &str,
    on: bool,
    flip: impl Fn(&mut GtApp) + 'static,
) -> El {
    let switch = Switch::new(on)
        .label(title)
        .hide_label()
        .on_toggle(flip)
        .build(k)
        .key(key);
    setting(k, title, hint, switch)
}

/// Caixa de marcar de uma lista de itens.
pub(super) fn check(
    k: &Kit,
    key: String,
    label: &str,
    help: &str,
    on: bool,
    flip: impl Fn(&mut GtApp) + 'static,
) -> El {
    crate::gui::controls::checkbox(k, on)
        .label(label)
        .wrap()
        .on_toggle(flip)
        .build(k)
        .min_h(24.0)
        .help(help)
        .key(key)
}

/// Tira `key` da lista ou, se não estava nela, põe.
pub(super) fn flip_member(list: &mut Vec<String>, key: &str) {
    let before = list.len();
    list.retain(|k| k != key);
    if list.len() == before {
        list.push(key.to_string());
    }
}

/// Explicação que vale para o card todo.
pub(super) fn note(k: &Kit, shown: &str) -> El {
    text(shown).font(k.ty.small).color(k.c.text_muted).wrap()
}
