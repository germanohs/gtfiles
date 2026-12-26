//! "Abrir com…": aplicativos instalados para o arquivo.
use std::path::PathBuf;

use kit_rune::prelude::*;
use kit_rune::rune::{GrowthSpec, ScrollSpec};
use kit_rune::rune_kit::{ListRow, ScrollBar, Spinner};

use super::{Modal, dismiss, footer};
use crate::core::models::folder_display_name;
use crate::gui::app::{GtApp, ToastKind};
use crate::gui::background::Request;
use crate::platform::desktop;
use crate::platform::types::InstalledApp;

const LIST_H: f32 = 300.0;
const ROW_H: f32 = 36.0;

/// O filtro digitado fica em `GtApp::modal_text`.
pub struct OpenWith {
    path: PathBuf,
    apps: Request<Vec<InstalledApp>>,
    /// Posições em `apps` que passam pelo filtro.
    visible: Vec<usize>,
}

impl OpenWith {
    fn filter(&mut self, typed: &str) {
        let Request::Done(Ok(apps)) = &self.apps else {
            return;
        };
        let query = typed.to_lowercase();
        self.visible = (0..apps.len())
            .filter(|&i| apps[i].name.to_lowercase().contains(&query))
            .collect();
    }

    fn app(&self, at: usize) -> Option<&InstalledApp> {
        match &self.apps {
            Request::Done(Ok(apps)) => apps.get(at),
            _ => None,
        }
    }
}

impl GtApp {
    pub(in crate::gui) fn open_with_dialog(&mut self, path: PathBuf) {
        let file = path.clone();
        let apps = Request::start(&self.waker, move || Ok(desktop::list_apps_for_file(&file)));
        let form = OpenWith {
            path,
            apps,
            visible: Vec::new(),
        };
        self.open_text_modal(Modal::OpenWith(form), "", 0);
    }

    /// Recebe a lista de aplicativos. Devolve `true` se ela chegou agora.
    pub(in crate::gui) fn poll_open_with(&mut self) -> bool {
        let Some(Modal::OpenWith(form)) = &mut self.modal else {
            return false;
        };
        let received = form.apps.poll();
        if received {
            form.filter(&self.modal_text.text);
        }
        received
    }

    pub(super) fn open_with_modal(&self, k: &Kit, form: &OpenWith, _layer: &mut Vec<El>) -> Dialog {
        let hint = t!("Filtrar aplicativos", "Filter applications");
        let filter = TextInput::new(&self.modal_text)
            .label(hint)
            .placeholder(hint)
            .leading(icon(&icon::MAGNIFYING_GLASS, 16.0).color(k.c.text_muted))
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.modal_text)
            .on_change(|s: &mut GtApp, _: &mut Tx| {
                if let Some(Modal::OpenWith(form)) = &mut s.modal {
                    form.filter(&s.modal_text.text);
                }
            })
            .build(k)
            .key("modal-text");
        Dialog::new(
            "modal",
            tf!(
                "Abrir “{}” com…",
                "Open “{}” with…",
                folder_display_name(&form.path)
            ),
        )
        .width(460.0)
        .fit()
        .body_padded(true)
        .child(filter.mb(12.0))
        // Numa janela baixa a lista encolhe, em vez de passar por cima dos botões.
        .child(app_list(k, form).w_full().h(LIST_H).shrink().min_h(0.0))
        .footer(footer([
            dismiss(k, t!("Fechar", "Close")),
            Button::new(t!("Diálogo do sistema", "System dialog"))
                .on_press(|s: &mut GtApp| s.open_with_system())
                .build(k)
                .key("system-dialog"),
        ]))
    }

    fn open_with_system(&mut self) {
        if let Some(Modal::OpenWith(form)) = self.modal.take() {
            self.close_modal();
            let _ = desktop::open_with_system_dialog(&form.path);
        }
    }

    fn launch_with(&mut self, at: usize) {
        let Some(Modal::OpenWith(form)) = self.modal.take() else {
            return;
        };
        self.close_modal();
        if let Some(app) = form.app(at)
            && let Err(e) = desktop::launch_app_with_file(app, &form.path)
        {
            self.toast(
                tf!(
                    "Falha ao abrir com {}: {e}",
                    "Failed to open with {}: {e}",
                    app.name
                ),
                ToastKind::Error,
            );
        }
    }

    fn app_row(&self, at: usize) -> El {
        let Some(Modal::OpenWith(form)) = &self.modal else {
            return el().h(ROW_H);
        };
        let Some((i, app)) = form.visible.get(at).and_then(|&i| Some((i, form.app(i)?))) else {
            return el().h(ROW_H);
        };
        let k = self.ui.kit();
        let row = ListRow::new(app.name.as_str())
            .leading(icon(&icon::APP_WINDOW, 18.0).color(k.c.text_muted))
            .on_press(move |s: &mut GtApp| s.launch_with(i))
            .build(k);
        match &app.description {
            Some(description) => row.help(description.as_str()),
            None => row,
        }
    }
}

/// Os aplicativos que passam pelo filtro; antes deles, a espera ou o erro.
fn app_list(k: &Kit, form: &OpenWith) -> El {
    if let Request::Done(Err(error)) = &form.apps {
        return empty(
            k,
            &icon::WARNING,
            t!(
                "Não foi possível listar aplicativos",
                "Could not list applications"
            ),
            error,
        );
    }
    if form.apps.pending() {
        return col()
            .center()
            .gap(12.0)
            .child(Spinner::new().size(24.0).color(k.c.text_accent).build(k))
            .child(text(t!("Carregando aplicativos…", "Loading applications…")));
    }
    if form.visible.is_empty() {
        return empty(
            k,
            &icon::MAGNIFYING_GLASS,
            t!("Nenhum aplicativo encontrado", "No applications found"),
            t!(
                "Mude o filtro ou use o diálogo do sistema.",
                "Change the filter or use the system dialog."
            ),
        );
    }
    let rows = col()
        .key("rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows_key_with(
            form.visible.len(),
            ROW_H,
            |s: &GtApp, at, emit| {
                let app = match &s.modal {
                    Some(Modal::OpenWith(form)) => form.visible.get(at).copied(),
                    _ => None,
                };
                emit(&format!("a{}", app.unwrap_or(usize::MAX)));
            },
            GtApp::app_row,
        )
        .virtual_rows_version(&form.visible)
        .no_scroll_anchor();
    col()
        .key("apps")
        .role("list")
        .label(t!("Aplicativos", "Applications"))
        .child(rows)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_bar_styled(kit_rune::theme::scroll_bar(k))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use kit_rune::rune::{Key, Mods, Runtime};

    use super::*;
    use crate::gui::app::tests::{Folder, open, press};
    use crate::gui::details::tests::{audit, wait};

    /// O diálogo com uma lista inventada: os programas da máquina não entram no teste.
    fn dialog_with(rt: &mut Runtime<GtApp>, names: &[&str]) {
        let app = |name: &&str| InstalledApp {
            id: String::new(),
            name: name.to_string(),
            description: Some(format!("Sobre {name}")),
            exec: String::new(),
        };
        let (tx, rx) = mpsc::channel();
        rt.update(|s, _| {
            let form = OpenWith {
                path: "/tmp/nota.txt".into(),
                apps: Request::Pending(rx),
                visible: Vec::new(),
            };
            s.open_text_modal(Modal::OpenWith(form), "", 0);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("apps").is_none(), "ainda carregando");
        tx.send(Ok(names.iter().map(app).collect())).unwrap();
        (rt.state.waker.clone())();
        wait(rt, "a lista de aplicativos", |s| match &s.modal {
            Some(Modal::OpenWith(form)) => !form.apps.pending(),
            _ => false,
        });
    }

    fn shown(app: &GtApp) -> Vec<&str> {
        let Some(Modal::OpenWith(form)) = &app.modal else {
            panic!("o diálogo fechou");
        };
        let names = form.visible.iter().filter_map(|&i| form.app(i));
        names.map(|app| app.name.as_str()).collect()
    }

    #[test]
    fn a_lista_chega_e_o_que_se_digita_a_filtra() {
        let dir = Folder::new("abrir-com");
        let mut rt = open(&dir.0, (1000.0, 700.0), true);
        dialog_with(&mut rt, &["Editor", "Imagens", "Terminal"]);
        assert_eq!(shown(&rt.state), ["Editor", "Imagens", "Terminal"]);

        press(&mut rt, Key::Text("IMA".into()), Mods::NONE);
        rt.frame(1.0 / 60.0);
        assert_eq!(shown(&rt.state), ["Imagens"]);
        assert!(rt.find("rows/a1").is_some(), "a linha é a do programa");
        assert!(rt.find("rows/a0").is_none());

        press(&mut rt, Key::Text("zz".into()), Mods::NONE);
        assert!(shown(&rt.state).is_empty());
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.state.modal.is_none(), "Esc fecha");
    }

    #[test]
    fn acessibilidade_do_dialogo() {
        let dir = Folder::new("abrir-com-leitor");
        for (width, dark) in [(1200.0, true), (1200.0, false), (500.0, true)] {
            let mut rt = open(&dir.0, (width, 700.0), dark);
            dialog_with(&mut rt, &["Editor", "Imagens"]);
            audit(&mut rt, "lista");
            press(&mut rt, Key::Text("zz".into()), Mods::NONE);
            audit(&mut rt, "sem resultado");
        }
    }
}
