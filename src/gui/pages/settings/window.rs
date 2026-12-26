//! Grupo Janela (Linux): o tamanho é do app e a posição, de uma regra de janela do KDE.
use kit_rune::prelude::*;
use kit_rune::rune_kit::Callout;

use crate::build_info;
use crate::gui::app::GtApp;
use crate::gui::background::Request;
use crate::gui::controls::tool;
use crate::gui::desktop::{self, KwinRule};
use crate::gui::icons;

impl GtApp {
    /// Recolhe o resultado da criação da regra do KDE.
    pub(super) fn poll_kwin_rule(&mut self) -> bool {
        let view = &mut self.settings_view;
        let Some(result) = view.kwin_job.take_result() else {
            return false;
        };
        view.kwin_result = Some(result);
        view.kwin_rule = Some(desktop::kwin_rule_state());
        true
    }

    /// Os comandos do KDE levam centenas de ms: rodam em outra thread.
    fn request_kwin_rule(&mut self) {
        if self.settings_view.kwin_job.pending() {
            return;
        }
        let p = &self.ctrl.state.settings;
        let (x, y) = (p.window_x.unwrap_or(200), p.window_y.unwrap_or(120));
        let title_prefix = format!("{} ·", build_info::APP_NAME);
        self.settings_view.kwin_job = Request::start(&self.waker, move || {
            desktop::create_kwin_rule(&title_prefix, x, y)
        });
    }

    pub(super) fn window_card(&self, k: &Kit) -> El {
        let hint = if desktop::is_kde() {
            t!(
                "O tamanho é guardado pelo app. A posição usa uma regra de janela do KDE (Configurações do sistema → Regras de janela).",
                "The size is saved by the app. The position uses a KDE window rule (System Settings → Window Rules)."
            )
        } else {
            t!(
                "O app guarda só o tamanho: no Wayland, quem escolhe a posição é o sistema. No KDE Plasma uma regra de janela pode lembrá-la.",
                "The app only saves the size: on Wayland, the system chooses the position. On KDE Plasma a window rule can remember it."
            )
        };
        card(k, t!("Janela", "Window"), "")
            .child(setting(
                k,
                t!("Lembrar posição e tamanho", "Remember position and size"),
                hint,
                self.kwin_control(k),
            ))
            .children(self.kwin_message(k))
    }

    /// Situação da regra ou o botão para criá-la.
    fn kwin_control(&self, k: &Kit) -> El {
        let label = match &self.settings_view.kwin_rule {
            Some(KwinRule::Active) => {
                return status(k, k.c.success, t!("Regra do KDE ativa", "KDE rule active"));
            }
            _ if !desktop::is_kde() => {
                return text(t!("Só no KDE Plasma", "KDE Plasma only"))
                    .font(k.ty.small)
                    .color(k.c.text_muted);
            }
            Some(KwinRule::Unregistered(_)) => t!("Corrigir regra", "Fix rule"),
            _ => t!("Criar regra", "Create rule"),
        };
        let pending = self.settings_view.kwin_job.pending();
        Button::new(if pending {
            t!("Gravando a regra…", "Writing the rule…")
        } else {
            label
        })
        .icon(&icons::PUSH_PIN)
        .disabled(pending)
        .on_press(|s: &mut GtApp| s.request_kwin_rule())
        .build(k)
        .key("kwin-rule")
    }

    fn kwin_message(&self, k: &Kit) -> Option<El> {
        let view = &self.settings_view;
        let message = match &view.kwin_result {
            Some(Ok(told)) => Callout::success()
                .title(t!("Regra do KDE criada", "KDE rule created"))
                .description(if *told {
                    t!(
                        "Vale para as próximas janelas: feche e abra o GT Files. O KDE cuida da \
                         posição; o tamanho é guardado pelo próprio app.",
                        "Applies to the next windows: close and reopen GT Files. KDE handles the \
                         position; the size is saved by the app itself."
                    )
                } else {
                    t!(
                        "A regra foi gravada, mas não consegui avisar o KWin. Ela passa a valer depois \
                         de encerrar a sessão e entrar de novo.",
                        "The rule was written, but KWin could not be notified. It takes effect after \
                         you log out and back in."
                    )
                })
                .role("status"),
            Some(Err(error)) => Callout::danger()
                .title(t!(
                    "Não foi possível criar a regra",
                    "Could not create the rule"
                ))
                .description(error)
                .role("alert"),
            None if desktop::is_kde()
                && matches!(view.kwin_rule, Some(KwinRule::Unregistered(_))) =>
            {
                return Some(
                    Callout::warning()
                        .title(t!(
                            "A regra existe, mas o KDE não a está usando",
                            "The rule exists, but KDE is not using it"
                        ))
                        .description(t!(
                            "O grupo da regra está no arquivo, mas fora da lista de regras do KWin. Use “Corrigir regra”.",
                            "The rule's group is in the file, but outside KWin's rule list. Use “Fix rule”."
                        ))
                        .build(k)
                        .key("kwin-message"),
                );
            }
            None => return None,
        };
        let close = tool(&icon::X, t!("Fechar", "Close"))
            .on_press(|s: &mut GtApp| s.settings_view.kwin_result = None)
            .build(k)
            .key("kwin-dismiss");
        Some(
            message
                .wrap_anywhere()
                .trailing(close)
                .build(k)
                .key("kwin-message"),
        )
    }
}
