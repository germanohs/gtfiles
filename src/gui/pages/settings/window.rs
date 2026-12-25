//! Grupo Janela (Linux): posição pela regra do KDE e abertura em X11.
use eframe::egui;

use super::{Changes, toggle_card};
use crate::build_info;
use crate::core::settings::ExplorerSettings;
use crate::fluent::{icon as I, *};
use crate::gui::app::GtApp;
use crate::gui::background::Request;
use crate::gui::desktop::{self, KwinRule};

impl GtApp {
    /// Recolhe o resultado da criação da regra do KDE e lê a situação dela na primeira vez.
    pub(super) fn poll_kwin_rule(&mut self) {
        if let Some(result) = self.kwin_job.take_result() {
            self.kwin_message = Some(match result {
                Ok(true) => (false, t!(
                    "Vale para as próximas janelas: feche e abra o GT Files. O KDE cuida da \
                     posição; o tamanho é guardado pelo próprio app.",
                    "Applies to the next windows: close and reopen GT Files. KDE handles the \
                     position; the size is saved by the app itself."
                ).to_string()),
                Ok(false) => (false, t!(
                    "A regra foi gravada, mas não consegui avisar o KWin. Ela passa a valer depois \
                     de encerrar a sessão e entrar de novo.",
                    "The rule was written, but KWin could not be notified. It takes effect after \
                     you log out and back in."
                ).to_string()),
                Err(e) => (true, e),
            });
            self.kwin_rule = Some(desktop::kwin_rule_state());
        }
        self.kwin_rule.get_or_insert_with(desktop::kwin_rule_state);
    }

    /// Os comandos do KDE levam centenas de ms: rodam fora do frame.
    pub(super) fn request_kwin_rule(&mut self, ctx: &egui::Context) {
        if self.kwin_job.pending() {
            return;
        }
        let st = &self.ctrl.state.settings;
        let (x, y) = (st.window_x.unwrap_or(200), st.window_y.unwrap_or(120));
        let title_prefix = format!("{} ·", build_info::APP_NAME);
        self.kwin_job = Request::start(ctx, move || desktop::create_kwin_rule(&title_prefix, x, y));
    }
}

/// `message`: resultado da última tentativa de criar a regra (deu erro?, texto).
pub(super) fn group(
    ui: &mut egui::Ui,
    s: &mut ExplorerSettings,
    rule: &KwinRule,
    on_x11: bool,
    message: &mut Option<(bool, String)>,
    changes: &mut Changes,
) {
    settings_group(ui, t!("Janela", "Window"), |ui| {
        settings_card(
            ui,
            Some(I::PUSH_PIN),
            t!("Lembrar posição e tamanho", "Remember position and size"),
            t!(
                "O tamanho é guardado pelo app. A posição usa uma regra de janela do KDE (Configurações do sistema → Regras de janela).",
                "The size is saved by the app. The position uses a KDE window rule (System Settings → Window Rules)."
            ),
            |ui| changes.kwin_rule |= rule_control(ui, rule),
        );
        rule_messages(ui, rule, message);
        changes.save |= toggle_card(
            ui,
            icon::APP_WINDOW,
            t!("Abrir via X11/XWayland", "Open via X11/XWayland"),
            if on_x11 {
                t!(
                    "Agora em X11: o app lembra a posição, mas fica borrado em escala fracionária. Vale ao reabrir.",
                    "Now on X11: the app remembers the position, but looks blurry with fractional scaling. Takes effect on reopening."
                )
            } else {
                t!(
                    "Agora em Wayland nativo (nítido). Vale ao reabrir.",
                    "Now on native Wayland (sharp). Takes effect on reopening."
                )
            },
            &mut s.window_use_x11,
        );
    });
}

/// Situação da regra ou o botão para criá-la. Devolve `true` quando ele é clicado.
fn rule_control(ui: &mut egui::Ui, rule: &KwinRule) -> bool {
    let label = match rule {
        KwinRule::Active => {
            tag(
                ui,
                t!("Regra do KDE ativa", "KDE rule active"),
                pal().success,
            );
            return false;
        }
        _ if !desktop::is_kde() => {
            tag(
                ui,
                t!("Só no KDE Plasma", "KDE Plasma only"),
                pal().text_secondary,
            );
            return false;
        }
        KwinRule::Unregistered(_) => t!("Corrigir regra", "Fix rule"),
        KwinRule::Missing => t!("Criar regra", "Create rule"),
    };
    button(ui, BtnKind::Standard, Some(I::PUSH_PIN), label).clicked()
}

fn rule_messages(ui: &mut egui::Ui, rule: &KwinRule, message: &mut Option<(bool, String)>) {
    if let Some((error, text)) = message.as_ref() {
        let (severity, title) = if *error {
            (
                Severity::Error,
                t!(
                    "Não foi possível criar a regra",
                    "Could not create the rule"
                ),
            )
        } else {
            (
                Severity::Success,
                t!("Regra do KDE criada", "KDE rule created"),
            )
        };
        if info_bar(ui, severity, title, text, true) {
            *message = None;
        }
    } else if matches!(rule, KwinRule::Unregistered(_)) && desktop::is_kde() {
        info_bar(
            ui,
            Severity::Warning,
            t!(
                "A regra existe, mas o KDE não a está usando",
                "The rule exists, but KDE is not using it"
            ),
            t!(
                "O grupo da regra está no arquivo, mas fora da lista de regras do KWin. Use “Corrigir regra”.",
                "The rule's group is in the file, but outside KWin's rule list. Use “Fix rule”."
            ),
            false,
        );
    }
}
