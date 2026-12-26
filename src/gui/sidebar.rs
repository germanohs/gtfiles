//! Painel esquerdo: árvore de pastas, favoritos, unidades (USB, discos, LUKS) e rede.
mod menu;
mod places;
#[cfg(test)]
mod tests;
mod tree;

use std::path::{Path, PathBuf};

use kit_rune::prelude::*;
use kit_rune::rune::{Current, FocusGroupAxis, Icon, PointerPress, ScrollSpec};
use kit_rune::rune_kit::{ControlSize, IconButton, ScrollBar};

use self::tree::Tree;
use super::app::GtApp;
use super::menus::MenuKind;
use crate::core::network_models::{MountedNetworkShare, NetworkBookmark};
use crate::platform::StorageVolume;

/// Altura de cada linha do painel.
const ROW_H: f32 = 30.0;

/// O que o painel esquerdo guarda entre um quadro e outro.
#[derive(Default)]
pub struct SidebarState {
    tree: Tree,
}

/// A linha do painel em que o menu do botão direito foi aberto.
#[derive(Clone)]
pub enum SidebarTarget {
    /// Uma pasta da árvore.
    Folder(PathBuf),
    Favorite(PathBuf),
    Volume(StorageVolume),
    /// Um compartilhamento de rede montado.
    Share(MountedNetworkShare),
    /// Um servidor salvo que não está conectado.
    Server(NetworkBookmark),
}

impl SidebarTarget {
    /// A pasta da linha, para saber se o menu mostra os comandos do cargo.
    pub(super) fn folder(&self) -> Option<&Path> {
        match self {
            Self::Folder(path) => Some(path),
            _ => None,
        }
    }
}

/// Como uma linha do painel aparece.
struct Line<'a> {
    /// O que vem antes do ícone: a seta, na árvore.
    lead: Option<El>,
    glyph: &'static Icon,
    color: Color,
    name: &'a str,
    /// Texto curto à direita: tamanho ou protocolo.
    note: Option<&'a str>,
    /// Dica da linha. Sem ela, a dica é o nome inteiro quando ele não cabe.
    tip: Option<String>,
    /// A linha é a pasta atual.
    active: bool,
}

impl GtApp {
    /// Estado inicial dos grupos, conforme Configurações → "Ao abrir o app".
    pub(super) fn apply_sidebar_start_state(&mut self) {
        let closed = self.ctrl.state.settings.start_closed.clone();
        let is_closed = |key: &str| closed.iter().any(|c| c == key);
        self.ctrl.state.settings.collapsed_sections = ["arvore", "favoritos", "unidades", "rede"]
            .into_iter()
            .filter(|key| is_closed(key))
            .map(String::from)
            .collect();
        self.apply_tree_start_state(is_closed("inicio"), is_closed("sistema"));
    }

    pub(super) fn sidebar(&self, k: &Kit, width: f32) -> El {
        let (left, right) = (8.0, 12.0);
        col()
            .key("sidebar")
            .role("navigation")
            .label(t!("Painel esquerdo", "Left pane"))
            .w_full()
            .pl(left)
            // A barra de rolagem fica à direita das linhas, sem cobrir o destaque delas.
            .pr(right)
            .py(8.0)
            .gap(12.0)
            .child(self.tree_group(k, width - left - right))
            .child(self.favorites_group(k))
            .child(self.volumes_group(k))
            .child(self.network_group(k))
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_bar_styled(kit_rune::theme::scroll_bar(k))
            .w_full()
            .h_full()
    }

    fn section_collapsed(&self, key: &str) -> bool {
        let collapsed = &self.ctrl.state.settings.collapsed_sections;
        collapsed.iter().any(|c| c == key)
    }

    fn toggle_section(&mut self, key: &'static str) {
        let collapsed = self.section_collapsed(key);
        let list = &mut self.ctrl.state.settings.collapsed_sections;
        if collapsed {
            list.retain(|c| c != key);
        } else {
            list.push(key.to_string());
        }
        self.ctrl.state.save_settings();
    }

    /// Um grupo do painel: o título, que abre e fecha, um botão à direita dele e as linhas.
    fn section(
        &self,
        k: &Kit,
        key: &'static str,
        label: &'static str,
        action: IconButton,
        rows: impl FnOnce() -> El,
    ) -> El {
        let collapsed = self.section_collapsed(key);
        let title = row()
            .key(key)
            .role("button")
            .label(label)
            .expanded(!collapsed)
            .focusable(true)
            .keyboard_focus_only()
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .help(if collapsed {
                t!("Mostrar seção", "Show section")
            } else {
                t!("Recolher seção", "Collapse section")
            })
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(6.0)
            .hover(k.c.hover)
            .on_press(move |s: &mut GtApp| s.toggle_section(key))
            .child(row().w(16.0).justify_center().child(caret(k, !collapsed)))
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted)
                    .truncate(),
            );
        let action = action
            .control_size(ControlSize::Small)
            .build(k)
            .key(format!("{key}-action"))
            .keyboard_focus_only();
        let head = row()
            .w_full()
            .h(ROW_H)
            .gap(4.0)
            .items_center()
            .child(title)
            .child(action);
        let group = col().w_full().gap(2.0).child(head);
        if collapsed {
            group
        } else {
            group.child(rows())
        }
    }

    /// Clique em uma pasta: abre e dá foco a ela no painel (Ctrl+C/X/V passam a agir nela).
    fn open_place(&mut self, path: &Path) {
        if self.navigate(path.to_path_buf()) {
            self.nav_focus = Some(path.to_path_buf());
        }
    }
}

/// Seta de aberto ou fechado.
fn caret(k: &Kit, open: bool) -> El {
    let glyph = if open {
        &icon::CARET_DOWN
    } else {
        &icon::CARET_RIGHT
    };
    icon(glyph, 12.0).color(k.c.text_muted).a11y_hidden()
}

/// Uma linha do painel, ainda sem ações. O clique não tira o teclado da lista de arquivos; o Tab
/// chega na linha e as setas andam entre elas.
fn line(k: &Kit, line: Line<'_>) -> El {
    let mut name = text(line.name)
        .font(k.ty.small)
        .color(k.c.text_base)
        .truncate()
        .grow(1.0)
        .min_w(0.0);
    if line.tip.is_none() {
        name = name.help_when_truncated(line.name);
    }
    let mut shown = row()
        .label(match line.note {
            Some(note) => format!("{} {note}", line.name),
            None => line.name.to_string(),
        })
        .w_full()
        .h(ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .child(
            row()
                .items_center()
                .children(line.lead)
                .child(icon(line.glyph, 16.0).color(line.color).a11y_hidden()),
        )
        .child(name)
        .children(
            line.note
                .map(|note| text(note).font(kit_rune::theme::TINY).color(k.c.text_muted)),
        );
    if let Some(tip) = line.tip {
        shown = shown.help(tip);
    }
    if line.active {
        shown
            .fill(kit_rune::theme::table_style(k).selected)
            .current(Current::Location)
    } else {
        shown.hover(k.c.hover)
    }
}

/// Linhas de um grupo: um só Tab chega nelas e as setas andam.
fn lines(label: &str, rows: impl IntoIterator<Item = El>) -> El {
    col()
        .w_full()
        .role("group")
        .label(label)
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Vertical)
        .focus_group_wrap(false)
        .children(rows)
}

/// Botão direito (ou a tecla Menu) na linha: abre o menu dela.
fn with_menu(row: El, target: SidebarTarget) -> El {
    row.on_secondary_press(move |s: &mut GtApp, at: PointerPress, _: &mut Tx| {
        s.open_menu(MenuKind::Sidebar(target.clone()), at);
    })
}
