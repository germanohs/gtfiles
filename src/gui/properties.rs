//! Janelas de propriedades de itens, da pasta e de unidades. Ficam por cima da página sem
//! bloqueá-la, podem ser várias e são arrastadas pelo título.
mod data;
mod parts;
mod selection;
#[cfg(test)]
pub(super) mod tests;
mod volume;

use std::path::PathBuf;

use kit_rune::prelude::*;
use kit_rune::rune::Waker;
use kit_rune::rune_kit::{Callout, ControlSize};

use self::data::{FolderScan, Properties, Source};
use self::parts::build_stamp;
pub(super) use self::parts::{divider, heading, waiting};
use super::app::GtApp;
use super::background::Request;
use super::controls::tool;
use super::icons;
use super::share::ShareForm;
use crate::core::operation_progress::CancelToken;
use crate::platform::StorageVolume;

/// Largura da janela; maior na aba Compartilhar.
const WIDTH: f32 = 460.0;
const WIDTH_SHARE: f32 = 660.0;
/// Distância entre uma janela e a seguinte, na diagonal.
const CASCADE: f32 = 28.0;

/// As janelas de propriedades abertas, da mais ao fundo para a da frente.
#[derive(Default)]
pub struct PropertiesState {
    windows: Vec<PropertiesWindow>,
    next_id: u64,
    /// Janela com o foco do teclado: só ela fecha com Esc.
    focused: Option<u64>,
    /// Janela que recebe o foco assim que aparecer.
    focus_next: Option<u64>,
}

impl PropertiesState {
    /// O teclado está numa destas janelas ou no que elas abriram: os atalhos do explorador não
    /// podem agir por trás.
    pub(super) fn has_focus(&self) -> bool {
        let covers = |w: &PropertiesWindow| w.share.as_ref().is_some_and(ShareForm::covers);
        self.focused.is_some() || self.windows.iter().any(covers)
    }

    pub(super) fn focus_window(&mut self, id: u64) {
        self.focus_next = Some(id);
    }

    fn window_mut(&mut self, id: u64) -> Option<&mut PropertiesWindow> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    /// O formulário da aba Compartilhar da janela `id`, se ela ainda estiver aberta.
    pub(super) fn share_form(&mut self, id: u64) -> Option<&mut ShareForm> {
        self.window_mut(id)?.share.as_mut()
    }

    fn open(&mut self, source: Source, workers: usize) {
        let id = self.next_id;
        self.next_id += 1;
        // O primeiro degrau da cascata que nenhuma janela ocupa.
        let taken = |at: &[f32; 2]| self.windows.iter().any(|w| w.at == *at);
        let at = (0u16..)
            .map(|step| [f32::from(step) * CASCADE; 2])
            .find(|at| !taken(at))
            .unwrap_or_default();
        self.windows
            .push(PropertiesWindow::new(id, source, workers, at));
        self.focus_next = Some(id);
    }

    /// A janela que ganha o foco vem para a frente.
    fn focus_changed(&mut self, id: u64, within: bool) {
        if !within {
            self.focused = self.focused.filter(|&f| f != id);
            return;
        }
        self.focused = Some(id);
        if let Some(at) = self.windows.iter().position(|w| w.id == id) {
            let window = self.windows.remove(at);
            self.windows.push(window);
        }
    }
}

struct PropertiesWindow {
    id: u64,
    source: Option<Source>,
    metadata: Request<Properties>,
    scan: Option<FolderScan>,
    cancel: CancelToken,
    workers: usize,
    /// A aba Compartilhar está à vista (senão, a Geral).
    sharing: bool,
    share: Option<ShareForm>,
    /// Distância do meio da janela do app, dada pela cascata e por quem arrasta.
    at: [f32; 2],
}

impl Drop for PropertiesWindow {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl PropertiesWindow {
    fn new(id: u64, source: Source, workers: usize, at: [f32; 2]) -> Self {
        Self {
            id,
            source: Some(source),
            metadata: Request::Idle,
            scan: None,
            cancel: CancelToken::new(),
            workers,
            sharing: false,
            share: None,
            at,
        }
    }

    fn poll(&mut self, waker: &Waker) -> bool {
        if let Some(source) = self.source.take() {
            let cancel = self.cancel.clone();
            if !cancel.is_cancelled() {
                self.metadata = Request::start(waker, move || source.read(&cancel));
            }
        }
        let mut changed = self.metadata.poll();
        if changed
            && let Request::Done(Ok(props)) = &mut self.metadata
            && !props.dirs.is_empty()
            && !self.cancel.is_cancelled()
        {
            let cancel = self.cancel.clone();
            self.scan = Some(FolderScan::start(waker, props, self.workers, cancel));
        }
        if let Some(scan) = &mut self.scan {
            changed |= scan.poll();
        }
        if let Some(form) = &mut self.share {
            changed |= form.poll(waker);
        }
        changed
    }

    /// Troca de aba. O compartilhamento só é lido quando a aba dele aparece pela primeira vez.
    fn pick_tab(&mut self, sharing: bool, waker: &Waker) {
        let Request::Done(Ok(props)) = &self.metadata else {
            return;
        };
        let Some(path) = props.share_path() else {
            return;
        };
        self.sharing = sharing;
        if sharing && self.share.is_none() {
            self.share = Some(ShareForm::load(waker, path));
        }
    }

    fn key(&self) -> String {
        format!("props-{}", self.id)
    }

    fn show(&self, k: &Kit, focused: bool, layer: &mut Vec<El>) {
        let id = self.id;
        // As listas de seleção abertas ficam por cima da janela.
        let mut popups = Vec::new();
        let title = match &self.metadata {
            Request::Done(Ok(props)) => props.title(),
            _ => t!("Propriedades", "Properties").to_owned(),
        };
        let close = tool(&icon::X, t!("Fechar (Esc)", "Close (Esc)"))
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut GtApp| s.close_properties(id))
            .build(k)
            .key("close");
        let width = if self.sharing { WIDTH_SHARE } else { WIDTH };
        let mut body = self.body(k, &mut popups);
        if !self.sharing {
            // Cada janela tem sua própria seleção. Os campos de Compartilhar
            // continuam usando a seleção do editor, inclusive os de senha.
            enable_copy(&mut body);
            body = body.selection_group(true);
        }
        let mut shown = Dialog::new(self.key(), title)
            .open(true)
            .modal(false)
            .width(width)
            .fit()
            .body_padded(true)
            .body_scrollable(true)
            // Um clique em qualquer parte da janela leva o foco para ela.
            .preserve_focus_on_body_press(false)
            .movable(self.at, move |s: &mut GtApp, at| {
                if let Some(window) = s.properties.window_mut(id) {
                    window.at = at;
                }
            })
            .close_button(false)
            .header_action(close)
            .on_close(move |s: &mut GtApp| s.close_properties(id))
            .close_disabled(!focused)
            .child(body);
        if let Some(buttons) = self.buttons(k) {
            shown = shown.footer(buttons);
        }
        shown.build(k, layer);
        // O `Dialog` não deixa pôr isto no painel, que é o único filho da camada.
        if let Some(panel) = layer.last_mut().and_then(|l| l.children.last_mut()) {
            *panel = std::mem::replace(panel, el())
                .focusable(true)
                .no_focus_ring()
                // Sem isto um clique no texto ou no título não leva o foco à janela.
                .on_key(|_: &mut GtApp, _, _| false)
                .on_focus_within_change(move |s: &mut GtApp, within, _| {
                    s.properties.focus_changed(id, within);
                });
        }
        layer.append(&mut popups);
    }

    fn body(&self, k: &Kit, popups: &mut Vec<El>) -> El {
        let page = col().w_full().gap(16.0);
        let props = match &self.metadata {
            Request::Done(Ok(props)) => props,
            Request::Done(Err(error)) => {
                return page
                    .child(
                        Callout::danger()
                            .title(t!(
                                "Não foi possível ler as propriedades",
                                "Could not read properties"
                            ))
                            .description(error.as_str())
                            .wrap_anywhere()
                            .role("alert")
                            .build(k),
                    )
                    .child(build_stamp(k));
            }
            _ => {
                return page
                    .child(waiting(k, t!("Lendo propriedades…", "Reading properties…")))
                    .child(build_stamp(k));
            }
        };
        let tabs = props.share_path().map(|_| self.tabs(k));
        let content = match (&props.volume, &self.share) {
            (_, Some(form)) if self.sharing => form.body(k, self.id, popups),
            (Some(volume), _) => volume::body(k, volume),
            _ => selection::body(k, self.id, props, self.scan.as_ref(), self.workers),
        };
        page.children(tabs).child(content).child(build_stamp(k))
    }

    fn tabs(&self, k: &Kit) -> El {
        let id = self.id;
        let tabs = SegmentedControl::new(
            &[t!("Geral", "General"), t!("Compartilhar", "Share")],
            Some(usize::from(self.sharing)),
        )
        .label(t!("Seção das propriedades", "Properties section"))
        .as_tabs()
        .fit()
        .on_pick(move |s: &mut GtApp, tab, _| {
            let waker = s.waker.clone();
            if let Some(window) = s.properties.window_mut(id) {
                window.pick_tab(tab == 1, &waker);
            }
        })
        .build(k);
        // Na linha, as abas ficam com a largura dos nomes.
        row().key("tabs").child(tabs)
    }

    /// Os botões do pé da janela: os da aba Compartilhar, ou abrir a pasta e copiar o caminho.
    fn buttons(&self, k: &Kit) -> Option<El> {
        let Request::Done(Ok(props)) = &self.metadata else {
            return None;
        };
        let shown = row()
            .gaps(8.0, 8.0)
            .flex_wrap()
            .items_center()
            .justify_end();
        let shown = shown.w_full().shrink();
        if let Some(form) = self.share.as_ref().filter(|_| self.sharing) {
            return Some(shown.children(form.footer(k, self.id)));
        }
        let (path, is_directory) = props.action_path()?;
        let copied = path.to_path_buf();
        let copy = Button::new(t!("Copiar caminho", "Copy path"))
            .icon(&icons::CLIPBOARD_TEXT)
            .on_press(move |s: &mut GtApp, tx: &mut Tx| {
                s.copy_path_text(tx, std::slice::from_ref(&copied));
            })
            .build(k)
            .key("copy-path");
        let target = if is_directory {
            Some(path)
        } else {
            path.parent()
        };
        let open = target.map(|target| {
            let target = target.to_path_buf();
            Button::new(if is_directory {
                t!("Abrir pasta", "Open folder")
            } else {
                t!("Abrir local", "Open location")
            })
            .icon(&icon::FOLDER_OPEN)
            .on_press(move |s: &mut GtApp| {
                s.navigate(target.clone());
            })
            .build(k)
            .key("open-folder")
        });
        Some(shown.child(copy).children(open))
    }
}

/// Inclui os textos de avisos e indicadores gerados pelo kit, mas não os controles.
fn enable_copy(node: &mut El) {
    if matches!(node.role_name(), "button" | "tablist" | "tab") {
        return;
    }
    node.set_selectable(true);
    for child in &mut node.children {
        enable_copy(child);
    }
}

fn panel_key(id: u64) -> String {
    format!("props-{id}-dialog")
}

impl GtApp {
    /// Propriedades de `paths`; vazio, da pasta atual.
    pub(super) fn open_properties(&mut self, paths: Vec<PathBuf>) {
        let target = if paths.is_empty() {
            vec![self.ctrl.state.active_tab().current_path.clone()]
        } else {
            paths
        };
        let scanners = self.ctrl.state.settings.copy_scanners;
        let workers = scanners.max(self.io_threads);
        self.properties.open(Source::Selection(target), workers);
    }

    pub(super) fn open_volume_properties(&mut self, volume: StorageVolume) {
        self.properties.open(Source::Volume(volume), 0);
    }

    /// Fecha a janela, o que cancela o que ela calcula. O foco vai para a que ficou na frente.
    fn close_properties(&mut self, id: u64) {
        self.properties.windows.retain(|w| w.id != id);
        self.properties.focused = self.properties.focused.filter(|&f| f != id);
        match self.properties.windows.last() {
            Some(next) => self.properties.focus_window(next.id),
            None => self.focus = Some("list"),
        }
    }

    /// Cancela o que as janelas abertas ainda calculam.
    pub(super) fn cancel_properties(&self) {
        for window in &self.properties.windows {
            window.cancel.cancel();
        }
    }

    pub(super) fn poll_properties(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        for window in &mut self.properties.windows {
            changed |= window.poll(&self.waker);
        }
        if let Some(id) = self.properties.focus_next.take() {
            tx.focus_when_shown(panel_key(id), false);
        }
        changed
    }

    pub(super) fn show_properties(&self, k: &Kit, layer: &mut Vec<El>) {
        let windows = &self.properties.windows;
        for window in windows {
            let focused = self.properties.focused == Some(window.id);
            window.show(k, focused, layer);
        }
        // Os diálogos da aba Compartilhar ficam por cima de todas as janelas.
        for window in windows {
            if let Some(form) = &window.share {
                form.dialogs(k, window.id, layer);
            }
        }
    }
}
