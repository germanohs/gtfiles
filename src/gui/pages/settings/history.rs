use super::*;
use crate::gui::desktop::DialogPurpose;
use std::path::{Path, PathBuf};

impl GtApp {
    pub(super) fn history_card(&self, k: &Kit) -> El {
        let view = &self.settings_view;
        let prefs = &self.ctrl.state.settings;
        let location = self
            .ctrl
            .history
            .as_ref()
            .map(|h| h.path.display().to_string());
        let label = t!("Pasta do histórico", "History folder");
        let folder = TextInput::new(&view.history_dir)
            .label(label)
            .placeholder(t!("Pasta do executável", "Executable folder"))
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.settings_view.history_dir)
            .build(k)
            .key("history-dir");
        let days_label = t!("Manter por quantos dias?", "Days to keep");
        let days = TextInput::new(&view.history_days)
            .label(days_label)
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.settings_view.history_days)
            .build(k)
            .key("history-days");
        let dirty = view.history_dir.text.trim()
            != prefs.history_dir.as_deref().unwrap_or_default()
            || view.history_days.text.trim() != prefs.history_retention_days.to_string();
        card(k, t!("Histórico de operações", "Operation history"), "")
            .gap(10.0)
            .child(toggle(k, "save-operation-history", t!("Gravar novas operações", "Record new operations"),
                t!("Desativar pausa novas gravações. O prazo de limpeza continua valendo.",
                   "Turning this off pauses recording. The retention period still applies."),
                prefs.record_history, |s| s.set_pref(|p| p.record_history = !p.record_history)))
            .child(Field::new().label(label).control(folder).build(k))
            .child(row().flex_wrap().gap(6.0)
                .child(Button::new(t!("Escolher pasta", "Choose folder")).on_press(|s: &mut GtApp| {
                    let start = s.ctrl.history.as_ref().and_then(|h| h.path.parent()?.parent())
                        .unwrap_or(&s.ctrl.state.active_tab().current_path);
                    s.dialogs.pick_folder(&s.waker,t!("Pasta do histórico", "History folder"), start, DialogPurpose::HistoryFolder);
                }).build(k).key("history-browse"))
                .child(Button::new(t!("Usar padrão", "Use default")).on_press(|s: &mut GtApp| {
                    s.settings_view.history_dir.replace_text("");
                    s.settings_view.history_error = None;
                }).build(k).key("history-default")))
            .child(note(k,t!("A subpasta Historico recebe uma cópia do banco atual se ainda não houver um banco deste perfil.",
                "The Historico subfolder gets a copy of the current database if this profile has no database there.")))
            .child(Field::new().label(days_label).control(days).build(k))
            .child(note(k,t!("0 mantém tudo. Ao aplicar um prazo, os registros mais antigos são apagados do histórico ativo. Seus arquivos são preservados.",
                "0 keeps everything. Applying a limit deletes older entries from active history. Your files are preserved.")))
            .children(location.map(|path| text(tf!("Em uso: {path}", "In use: {path}")).font(k.ty.small).color(k.c.text_muted).wrap_anywhere()))
            .children(view.history_error.as_ref().map(|msg| text(msg.clone()).wrap_anywhere()))
            .child(row().flex_wrap().gap(6.0)
                .child(Button::new(if view.history_pending {t!("Aplicando…","Applying…")} else {t!("Aplicar","Apply")})
                    .disabled(!dirty || view.history_pending)
                    .on_press(|s: &mut GtApp| s.apply_history()).build(k).key("history-apply"))
                .child(Button::new(t!("Consultar histórico", "View history"))
                .on_press(|s: &mut GtApp| s.open_history()).build(k).key("settings-history")))
    }

    fn apply_history(&mut self) {
        let view = &mut self.settings_view;
        let typed = view.history_dir.text.trim();
        if !typed.is_empty() && !Path::new(typed).is_absolute() && !typed.starts_with("~/") {
            view.history_error = Some(
                t!(
                    "Informe um caminho absoluto ou deixe em branco para usar o padrão.",
                    "Enter an absolute path or leave blank for the default."
                )
                .into(),
            );
            return;
        }
        let Ok(days) = view.history_days.text.trim().parse::<u32>() else {
            view.history_error = Some(
                t!(
                    "Informe um número inteiro de dias, a partir de 0.",
                    "Enter a whole number of days, starting at 0."
                )
                .into(),
            );
            return;
        };
        let folder = (!typed.is_empty()).then(|| typed.to_owned());
        view.history_error = None;
        view.history_pending = self
            .ctrl
            .history
            .as_ref()
            .is_some_and(|h| h.configure(folder, days));
        if !view.history_pending {
            view.history_error = Some(t!("Histórico indisponível.", "History unavailable.").into());
        }
    }

    pub(in crate::gui) fn history_configured(
        &mut self,
        result: Result<(PathBuf, Option<String>, u32), String>,
    ) {
        self.settings_view.history_pending = false;
        match result {
            Ok((path, folder, days)) => {
                self.ctrl.history.as_mut().unwrap().path = path;
                if matches!(self.modal, Some(crate::gui::modals::Modal::EraseHistory(_))) {
                    self.modal = None;
                }
                self.history_view.changed_database();
                self.toast(
                    t!(
                        "Preferências do histórico aplicadas.",
                        "History preferences applied."
                    ),
                    crate::gui::app::ToastKind::Success,
                );
                self.set_pref(|prefs| {
                    prefs.history_dir = folder;
                    prefs.history_retention_days = days;
                });
            }
            Err(err) => {
                self.settings_view.history_error = Some(tf!(
                    "Não foi possível aplicar. {err}",
                    "Could not apply. {err}"
                ))
            }
        }
    }
}
