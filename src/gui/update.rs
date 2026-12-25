//! Aviso de versão nova na barra de status, com link para a página da release.
use eframe::egui::{self, RichText};

use super::background::Request;
use crate::app::update_check;

/// A primeira chamada inicia a consulta (uma por sessão); falha de rede fica em silêncio.
pub(super) fn status_link(ui: &mut egui::Ui, job: &mut Request<Option<String>>) {
    if !update_check::SUPPORTED {
        return;
    }
    if matches!(job, Request::Idle) {
        *job = Request::start(ui.ctx(), update_check::check);
    }
    job.poll();
    let Request::Done(Ok(Some(version))) = job else {
        return;
    };
    let text = tf!("Nova versão {} disponível", "Version {} available", version);
    let link = ui.link(RichText::new(text).size(11.5)).on_hover_text(t!(
        "Abrir a página de download no navegador",
        "Open the download page in the browser"
    ));
    if link.clicked() {
        super::desktop::open_in_browser(&format!("{}/tag/v{version}", update_check::RELEASES));
    }
}
