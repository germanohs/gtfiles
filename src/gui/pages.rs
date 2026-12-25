//! Páginas do NavigationView (padrão WinUI 3, kit `fluent`): Pesquisa, Operações,
//! Configurações e Sobre. O Explorador fica em `app.rs`.

mod search;
pub use search::AdvancedSearchForm;

use eframe::egui::{self, Align, Layout, RichText};

use super::app::GtApp;
use super::background::Request;
use crate::fluent::icon as I;

use crate::app::state::OperationKind;
use crate::build_info;
use crate::core::models::{
    fmt_eta, fmt_rate, format_decimal, format_elapsed_precise, format_integer, format_size,
};
use crate::core::operation_progress::OperationPhase;
use crate::core::settings::{
    ConfigLocation, FILE_ROW_HEIGHT_OPTIONS, Language, PARALLEL_OPTIONS, TERMINAL_MENU, ThemeMode,
    sidebar_groups, terminal_menu_label,
};
use crate::fluent::{self, *};

/// Destinos do NavigationView.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Explorer,
    Search,
    Operations,
    Drive,
    Settings,
    About,
}

const FIELD_W: f32 = 320.0;
const COMBO_W: f32 = 96.0;

fn nearest_option(v: usize) -> usize {
    *PARALLEL_OPTIONS
        .iter()
        .min_by_key(|o| o.abs_diff(v))
        .unwrap_or(&8)
}

fn option_index(v: usize) -> usize {
    PARALLEL_OPTIONS.iter().position(|o| *o == v).unwrap_or(0)
}

impl GtApp {
    // ═════════════════════════════ Operações ═════════════════════════════

    pub fn operations_page(&mut self, ui: &mut egui::Ui) {
        page(ui, t!("Operações", "Operations"), |ui| {
            self.operations_list(ui)
        });
    }

    /// Lista de operações (página Operações e painel inferior do Explorador).
    pub fn operations_list(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let mut cancel_id = None;
        let mut dismiss_id = None;
        let mut clear = false;
        let mut errors_to_show: Option<(String, String)> = None;
        let ops = &self.ctrl.state.operations;
        if ops.is_empty() {
            ui.label(body(t!("Nenhuma operação ainda. Cópias, movimentações, exclusões e 7-Zip aparecem aqui com velocidade, ETA e threads.", "No operations yet. Copies, moves, deletions and 7-Zip show up here with speed, ETA and threads.")));
            return;
        }
        if ops.iter().any(|t| !t.is_running) {
            ui.horizontal(|ui| {
                if button(
                    ui,
                    BtnKind::Standard,
                    Some(I::BROOM),
                    t!("Limpar concluídas", "Clear completed"),
                )
                .clicked()
                {
                    clear = true;
                }
            });
            ui.add_space(SP_S);
        }
        ui.spacing_mut().item_spacing.y = SP_XS;
        for t in ops.iter().rev() {
            card(ui, |ui| {
                let (op_icon, color) = match t.kind {
                    OperationKind::Copy | OperationKind::RootCopy => (icon::COPY, accent().text),
                    OperationKind::Move | OperationKind::RootMove => {
                        (I::ARROW_SQUARE_OUT, accent().text)
                    }
                    OperationKind::Delete | OperationKind::RootDelete => (icon::TRASH, p.critical),
                    OperationKind::ArchiveCompress => (I::ARCHIVE, p.caution),
                    OperationKind::ArchiveExtract => (I::PACKAGE, p.caution),
                };
                egui::Sides::new().shrink_left().show(
                    ui,
                    |ui| {
                        ui.label(icon_text(op_icon, 20.0).color(color));
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(body_strong(&t.summary)).truncate());
                            let phase = match (&t.progress, t.is_running) {
                                (_, false) => t.status_text.clone(),
                                (Some(pr), true) => match pr.phase {
                                    OperationPhase::Scanning => tf!(
                                        "Inventariando… {} arquivos · {}",
                                        "Taking inventory… {} files · {}",
                                        format_integer(pr.total_files),
                                        format_size(pr.total_bytes)
                                    ),
                                    OperationPhase::Preparing => {
                                        t!("Preparando destino…", "Preparing destination…")
                                            .to_string()
                                    }
                                    OperationPhase::Copying if pr.is_finishing_write() => {
                                        t!("Finalizando a gravação…", "Finishing writes…")
                                            .to_string()
                                    }
                                    OperationPhase::Copying if t.kind == OperationKind::Move => t!(
                                        "Movendo entre discos: copiando com segurança",
                                        "Moving across disks: copying safely"
                                    )
                                    .to_string(),
                                    OperationPhase::Deleting if t.kind == OperationKind::Move => {
                                        t!(
                                            "Movendo: removendo as origens já copiadas",
                                            "Moving: removing the sources already copied"
                                        )
                                        .to_string()
                                    }
                                    OperationPhase::Copying => {
                                        t!("Copiando", "Copying").to_string()
                                    }
                                    OperationPhase::Deleting => {
                                        t!("Excluindo", "Deleting").to_string()
                                    }
                                    _ => t.status_text.clone(),
                                },
                                (None, true) => {
                                    if t.status_text.is_empty() {
                                        t!("Iniciando…", "Starting…").to_string()
                                    } else {
                                        t.status_text.clone()
                                    }
                                }
                            };
                            ui.label(caption(phase));
                        });
                    },
                    |ui| {
                        if t.is_running {
                            if t.cancel.is_some()
                                && icon_button(ui, icon::STOP, t!("Cancelar", "Cancel")).clicked()
                            {
                                cancel_id = Some(t.id);
                            }
                        } else {
                            let (txt, c) = if t.error_count > 0 {
                                (t!("Com ocorrências", "With issues"), p.caution)
                            } else if t.status_text.starts_with("Cancel") {
                                (t!("Cancelada", "Canceled"), p.text_secondary)
                            } else {
                                (t!("Concluída", "Completed"), p.success)
                            };
                            if icon_button(ui, icon::X, t!("Remover da lista", "Remove from list"))
                                .clicked()
                            {
                                dismiss_id = Some(t.id);
                            }
                            tag(ui, txt, c);
                        }
                    },
                );
                ui.add_space(SP_S);
                let frac = if !t.is_running {
                    Some(1.0)
                } else if let Some(pr) = &t.progress {
                    (!t.is_indeterminate()).then(|| (pr.percent() / 100.0) as f32)
                } else {
                    t.simple_percent
                        .filter(|v| *v > 0)
                        .map(|v| v as f32 / 100.0)
                };
                progress_bar(ui, frac, ui.available_width());
                if let Some(pr) = &t.progress {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = SP_M;
                        ui.label(caption(format!("{}%", format_decimal(pr.percent(), 1))));
                        ui.label(caption(tf!("{} / {} arquivos", "{} / {} files", format_integer(pr.completed_files), format_integer(pr.total_files))));
                        if pr.total_bytes > 0 {
                            ui.label(caption(format!("{} / {}", format_size(pr.progress_bytes()), format_size(pr.total_bytes))));
                        }
                        if t.is_running && !pr.is_finishing_write() {
                            ui.label(caption(fmt_rate(pr.bytes_per_second)));
                            ui.label(caption(tf!("{} arq/s", "{} files/s", format_integer(pr.files_per_second as u64))));
                            ui.label(caption(format!("ETA {}", fmt_eta(pr.total_bytes.saturating_sub(pr.progress_bytes()), pr.bytes_per_second))));
                        }
                        ui.label(caption(format_elapsed_precise(pr.elapsed)));
                        if let Some(workers) = pr.copy_workers {
                            ui.label(caption(tf!("Cópia · {} de {} workers", "Copy · {} of {} workers", workers, t.profile.workers)))
                                .on_hover_text(tf!("Cada worker copia um arquivo por vez. A varredura usa até {} threads.", "Each worker copies one file at a time. Scanning uses up to {} threads.", t.profile.scanners));
                        } else {
                            ui.label(caption(tf!("Até {}/{} threads", "Up to {}/{} threads", t.profile.scanners, t.profile.workers)));
                        }
                    });
                    if t.is_running && !pr.current_file.is_empty() {
                        ui.add(egui::Label::new(caption(&pr.current_file)).truncate());
                    }
                }
                if t.error_count > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tf!(
                                "{} ocorrência(s)",
                                "{} issue(s)",
                                format_integer(t.error_count as u64)
                            ))
                            .color(p.caution),
                        );
                        if !t.error_samples.is_empty()
                            && button(
                                ui,
                                BtnKind::Subtle,
                                None,
                                t!("Ver detalhes…", "View details…"),
                            )
                            .clicked()
                        {
                            let mut body = t.error_samples.join("\n");
                            if t.error_count > t.error_samples.len() {
                                body.push_str(&tf!(
                                    "\n… e mais {}",
                                    "\n… and {} more",
                                    t.error_count - t.error_samples.len()
                                ));
                            }
                            errors_to_show =
                                Some((tf!("Ocorrências — {}", "Issues — {}", t.summary), body));
                        }
                    });
                }
            });
        }
        if let Some(id) = cancel_id {
            self.ctrl.cancel_operation(id);
        }
        if let Some(id) = dismiss_id {
            self.ctrl.state.remove_operation(id);
        }
        if clear {
            self.ctrl.state.clear_finished_operations();
        }
        if let Some((title, body)) = errors_to_show {
            self.modal = Some(super::modals::Modal::Message {
                title,
                body,
                error: true,
            });
        }
    }

    // ═════════════════════════════ Configurações ═════════════════════════════

    pub fn settings_page(&mut self, ui: &mut egui::Ui) {
        let threads = self.threads;
        let on_x11 = self.on_x11;
        let mut changed = false;
        let mut kwin_request = false;
        if let Some(result) = self.kwin_job.take_result() {
            self.kwin_message = Some(match result {
                Ok(true) => (false, t!("Vale para as próximas janelas: feche e abra o GT Files. O KDE cuida da posição; o tamanho é guardado pelo próprio app.", "Applies to the next windows: close and reopen GT Files. KDE handles the position; the size is saved by the app itself.").to_string()),
                Ok(false) => (false, t!("A regra foi gravada, mas não consegui avisar o KWin. Ela passa a valer depois de encerrar a sessão e entrar de novo.", "The rule was written, but KWin could not be notified. It takes effect after you log out and back in.").to_string()),
                Err(e) => (true, e),
            });
            self.kwin_rule = Some(super::desktop::kwin_rule_state());
        }
        let kwin_rule = self
            .kwin_rule
            .get_or_insert_with(super::desktop::kwin_rule_state)
            .clone();
        let kde = super::desktop::is_kde();
        let mut kwin_message = self.kwin_message.take();
        let mut theme_changed = None;
        let mut sub_changed = false;
        let mut groups_changed = false;
        let mut details_changed = None;
        page(ui, t!("Configurações", "Settings"), |ui| {
            let s = &mut self.ctrl.state.settings;
            settings_group(ui, t!("Aparência", "Appearance"), |ui| {
                settings_card(
                    ui,
                    Some(icon::PALETTE),
                    t!("Tema do aplicativo", "App theme"),
                    t!(
                        "Claro, escuro ou o mesmo do sistema.",
                        "Light, dark or the same as the system."
                    ),
                    |ui| {
                        let modes = [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System];
                        let mut i = modes.iter().position(|m| *m == s.theme_mode).unwrap_or(2);
                        if combo_box(
                            ui,
                            "tema",
                            &mut i,
                            &[
                                t!("Claro", "Light"),
                                t!("Escuro", "Dark"),
                                t!("Usar configuração do sistema", "Use system setting"),
                            ],
                            260.0,
                        ) {
                            s.theme_mode = modes[i];
                            theme_changed = Some(s.theme_mode);
                        }
                    },
                );
                settings_card(
                    ui,
                    Some(icon::GLOBE),
                    t!("Idioma", "Language"),
                    t!(
                        "Português, inglês ou o mesmo do sistema.",
                        "Portuguese, English or the same as the system."
                    ),
                    |ui| {
                        let langs = [Language::Portuguese, Language::English, Language::System];
                        let mut i = langs.iter().position(|l| *l == s.language).unwrap_or(2);
                        // Cada língua aparece com o próprio nome, seja qual for a língua ativa.
                        if combo_box(
                            ui,
                            "idioma",
                            &mut i,
                            &[
                                "Português",
                                "English",
                                t!("Usar idioma do sistema", "Use system language"),
                            ],
                            260.0,
                        ) {
                            s.language = langs[i];
                            crate::i18n::set(s.language.lang());
                            ui.ctx().request_repaint();
                            changed = true;
                        }
                    },
                );
                settings_card(
                    ui,
                    Some(icon::LIST),
                    t!("Altura das linhas", "Row height"),
                    t!("Lista de arquivos.", "File list."),
                    |ui| {
                        let labels: Vec<String> = FILE_ROW_HEIGHT_OPTIONS
                            .iter()
                            .map(|h| format!("{h} px"))
                            .collect();
                        let mut i = FILE_ROW_HEIGHT_OPTIONS
                            .iter()
                            .position(|h| *h == s.file_row_height)
                            .unwrap_or(0);
                        if combo_box(ui, "row-h", &mut i, &labels, 120.0) {
                            s.file_row_height = FILE_ROW_HEIGHT_OPTIONS[i];
                            changed = true;
                        }
                    },
                );
            });
            settings_group(ui, t!("Painel de detalhes", "Details pane"), |ui| {
                settings_card(
                    ui,
                    Some(I::SIDEBAR_SIMPLE),
                    t!(
                        "Mostrar detalhes do arquivo ou pasta",
                        "Show details of the file or folder"
                    ),
                    t!(
                        "Painel à direita da lista com as informações do item selecionado. Aparece em janelas largas.",
                        "Pane to the right of the list with information about the selected item. Shown in wide windows."
                    ),
                    |ui| {
                        if toggle_switch(ui, &mut s.show_details_panel).changed() {
                            details_changed = Some(s.show_details_panel);
                            changed = true;
                        }
                    },
                );
            });
            if crate::app::update_check::SUPPORTED {
                settings_group(ui, t!("Atualizações", "Updates"), |ui| {
                    settings_card(
                        ui,
                        Some(I::DOWNLOAD_SIMPLE),
                        t!(
                            "Procurar versão nova ao abrir",
                            "Check for a new version on startup"
                        ),
                        t!(
                            "Consulta as releases no GitHub e mostra na barra de status um link para baixar.",
                            "Checks the GitHub releases and shows a download link in the status bar."
                        ),
                        |ui| {
                            if toggle_switch(ui, &mut s.check_updates).changed() {
                                changed = true;
                            }
                        },
                    );
                });
            }
            settings_group(
                ui,
                t!("Colunas da lista de arquivos", "File list columns"),
                |ui| {
                    let columns: [(&str, &str, &mut bool); 3] = [
                        (
                            t!("Modificado em", "Date modified"),
                            t!(
                                "Data e hora da última alteração.",
                                "Date and time of the last change."
                            ),
                            &mut s.show_column_modified,
                        ),
                        (
                            t!("Tipo", "Type"),
                            t!(
                                "Pasta ou extensão do arquivo. Some em janelas estreitas.",
                                "Folder or file extension. Hidden in narrow windows."
                            ),
                            &mut s.show_column_kind,
                        ),
                        (
                            t!("Tamanho", "Size"),
                            t!("Tamanho do arquivo.", "File size."),
                            &mut s.show_column_size,
                        ),
                    ];
                    for (label, desc, value) in columns {
                        settings_card(ui, Some(icon::LIST), label, desc, |ui| {
                            if toggle_switch(ui, value).changed() {
                                changed = true;
                            }
                        });
                    }
                },
            );
            if cfg!(target_os = "linux") {
                settings_group(ui, t!("Janela", "Window"), |ui| {
                    settings_card(
                        ui,
                        Some(I::PUSH_PIN),
                        t!("Lembrar posição e tamanho", "Remember position and size"),
                        t!(
                            "O tamanho é guardado pelo app. A posição usa uma regra de janela do KDE (Configurações do sistema → Regras de janela).",
                            "The size is saved by the app. The position uses a KDE window rule (System Settings → Window Rules)."
                        ),
                        |ui| {
                            use super::desktop::KwinRule;
                            match &kwin_rule {
                                KwinRule::Active => {
                                    tag(
                                        ui,
                                        t!("Regra do KDE ativa", "KDE rule active"),
                                        pal().success,
                                    );
                                }
                                _ if !kde => {
                                    tag(
                                        ui,
                                        t!("Só no KDE Plasma", "KDE Plasma only"),
                                        pal().text_secondary,
                                    );
                                }
                                KwinRule::Unregistered(_) => {
                                    if button(
                                        ui,
                                        BtnKind::Standard,
                                        Some(I::PUSH_PIN),
                                        t!("Corrigir regra", "Fix rule"),
                                    )
                                    .clicked()
                                    {
                                        kwin_request = true;
                                    }
                                }
                                KwinRule::Missing => {
                                    if button(
                                        ui,
                                        BtnKind::Standard,
                                        Some(I::PUSH_PIN),
                                        t!("Criar regra", "Create rule"),
                                    )
                                    .clicked()
                                    {
                                        kwin_request = true;
                                    }
                                }
                            }
                        },
                    );
                    if matches!(kwin_rule, super::desktop::KwinRule::Unregistered(_))
                        && kde
                        && kwin_message.is_none()
                    {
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
                    if let Some((error, text)) = &kwin_message {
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
                            kwin_message = None;
                        }
                    }
                    settings_card(
                        ui,
                        Some(icon::APP_WINDOW),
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
                        |ui| {
                            if toggle_switch(ui, &mut s.window_use_x11).changed() {
                                changed = true;
                            }
                        },
                    );
                });
            }
            settings_group(
                ui,
                t!("Desempenho (threads de E/S)", "Performance (I/O threads)"),
                |ui| {
                    let labels: Vec<String> =
                        PARALLEL_OPTIONS.iter().map(|o| o.to_string()).collect();
                    for (id, title, desc, val) in [
                        (
                            "cs",
                            t!("Cópia: scanners", "Copy: scanners"),
                            t!(
                                "Inventário em paralelo (fila profunda no NVMe).",
                                "Parallel inventory (deep queue on NVMe)."
                            ),
                            &mut s.copy_scanners,
                        ),
                        (
                            "cw",
                            t!("Cópia: workers", "Copy: workers"),
                            t!(
                                "Limite de cópias em paralelo. A fila considera a quantidade e o tamanho dos arquivos.",
                                "Maximum parallel copies. The queue adjusts to the number and size of files."
                            ),
                            &mut s.copy_workers,
                        ),
                        (
                            "ds",
                            t!("Exclusão: scanners", "Delete: scanners"),
                            t!("Inventário em paralelo.", "Parallel inventory."),
                            &mut s.delete_scanners,
                        ),
                        (
                            "dw",
                            t!("Exclusão: workers", "Delete: workers"),
                            t!(
                                "Arquivos excluídos ao mesmo tempo.",
                                "Files deleted at the same time."
                            ),
                            &mut s.delete_workers,
                        ),
                    ] {
                        settings_card(ui, Some(icon::CPU), title, desc, |ui| {
                            let mut i = option_index(*val);
                            if combo_box(ui, id, &mut i, &labels, COMBO_W) {
                                *val = PARALLEL_OPTIONS[i];
                                changed = true;
                            }
                        });
                    }
                    settings_card(
                        ui,
                        Some(I::ROCKET_LAUNCH),
                        t!("Perfis prontos", "Presets"),
                        &tf!(
                            "{threads} threads lógicas detectadas. Em btrfs o motor limita sozinho os workers.",
                            "{threads} logical threads detected. On btrfs the engine limits the workers by itself."
                        ),
                        |ui| {
                            if button(ui, BtnKind::Standard, None, t!("Padrão", "Default"))
                                .clicked()
                            {
                                (
                                    s.copy_scanners,
                                    s.copy_workers,
                                    s.delete_scanners,
                                    s.delete_workers,
                                ) = (32, 8, 32, 8);
                                changed = true;
                            }
                            if button(ui, BtnKind::Standard, Some(icon::HARD_DRIVES), "HD/USB")
                                .clicked()
                            {
                                (
                                    s.copy_scanners,
                                    s.copy_workers,
                                    s.delete_scanners,
                                    s.delete_workers,
                                ) = (4, 2, 4, 4);
                                changed = true;
                            }
                            if button(
                                ui,
                                BtnKind::Standard,
                                Some(I::ROCKET_LAUNCH),
                                t!("NVMe máximo", "NVMe max"),
                            )
                            .clicked()
                            {
                                let io = nearest_option((threads * 2).min(64));
                                let w = nearest_option(threads.min(64));
                                (
                                    s.copy_scanners,
                                    s.copy_workers,
                                    s.delete_scanners,
                                    s.delete_workers,
                                ) = (io, w, io, w);
                                changed = true;
                            }
                        },
                    );
                    #[cfg(target_os = "linux")]
                    {
                        let modes = [
                            t!("Padrão (cache do sistema)", "Default (system cache)"),
                            t!("Gravação contínua", "Continuous writing"),
                        ];
                        let description = if s.continuous_write {
                            t!(
                                "Em discos locais, grava durante a leitura e aguarda a sincronização dos dados de arquivos a partir de 32 MiB.",
                                "On local drives, write while reading and wait for data to sync for files of 32 MiB or more."
                            )
                        } else {
                            t!(
                                "Usa o cache do Linux. A cópia pode terminar enquanto o sistema ainda grava os dados no disco.",
                                "Uses the Linux cache. Copying can finish while the system is still writing data to the drive."
                            )
                        };
                        settings_card(
                            ui,
                            Some(icon::HARD_DRIVES),
                            t!("Modo de gravação", "Write mode"),
                            description,
                            |ui| {
                                let mut i = usize::from(s.continuous_write);
                                if combo_box(ui, "write_mode", &mut i, &modes, 260.0) {
                                    s.continuous_write = i == 1;
                                    changed = true;
                                }
                            },
                        );
                    }
                    settings_card(
                        ui,
                        Some(icon::CLOCK),
                        t!("Atualização do progresso", "Progress update"),
                        t!(
                            "Intervalo entre medições de velocidade.",
                            "Interval between speed measurements."
                        ),
                        |ui| {
                            let mut i = if s.refresh_interval_seconds == 2 {
                                1
                            } else {
                                0
                            };
                            if combo_box(ui, "refresh", &mut i, &["1 s", "2 s"], COMBO_W) {
                                s.refresh_interval_seconds = if i == 1 { 2 } else { 1 };
                                changed = true;
                            }
                        },
                    );
                },
            );
            settings_group(ui, t!("Pesquisa", "Search"), |ui| {
                settings_card(
                    ui,
                    Some(icon::MAGNIFYING_GLASS),
                    t!("Buscar também nas subpastas", "Also search in subfolders"),
                    t!(
                        "A caixa de busca varre as subpastas em paralelo.",
                        "The search box scans the subfolders in parallel."
                    ),
                    |ui| {
                        if toggle_switch(ui, &mut s.search_subfolders).changed() {
                            sub_changed = true;
                            changed = true;
                        }
                    },
                );
            });
            settings_group(
                ui,
                t!(
                    "Painel esquerdo ao abrir o app",
                    "Left pane when the app opens"
                ),
                |ui| {
                    for (key, label) in sidebar_groups() {
                        settings_card(
                            ui,
                            Some(icon::SQUARES_FOUR),
                            label,
                            t!(
                                "Aberto ou fechado ao iniciar.",
                                "Open or closed at startup."
                            ),
                            |ui| {
                                let mut open = !s.start_closed.iter().any(|k| k == key);
                                if toggle_switch(ui, &mut open).changed() {
                                    s.start_closed.retain(|k| k != key);
                                    if !open {
                                        s.start_closed.push(key.to_string());
                                    }
                                    groups_changed = true;
                                    changed = true;
                                }
                            },
                        );
                    }
                },
            );
            settings_group(
                ui,
                t!("Menu das pastas: terminal", "Folder menu: terminal"),
                |ui| {
                    ui.label(caption(t!("Itens mostrados ao clicar com o botão direito em uma pasta. Os comandos cargo só aparecem em pastas com Cargo.toml e rodam no terminal, com a saída ao vivo.", "Items shown when you right-click a folder. The cargo commands only appear in folders with Cargo.toml and run in the terminal, with live output.")));
                    ui.add_space(SP_XS);
                    for (key, label, command) in TERMINAL_MENU {
                        let label = terminal_menu_label(key, label);
                        let desc = match command {
                            None => t!(
                                "Abre o terminal na pasta.",
                                "Opens the terminal in the folder."
                            )
                            .to_string(),
                            Some(cmd) => tf!(
                                "Executa \"{cmd}\" e deixa o terminal aberto.",
                                "Runs \"{cmd}\" and keeps the terminal open."
                            ),
                        };
                        settings_card(ui, Some(I::TERMINAL_WINDOW), label, &desc, |ui| {
                            let mut on = s.terminal_menu.iter().any(|k| k == key);
                            if toggle_switch(ui, &mut on).changed() {
                                s.terminal_menu.retain(|k| k != key);
                                if on {
                                    s.terminal_menu.push(key.to_string());
                                }
                                changed = true;
                            }
                        });
                    }
                },
            );
            settings_group(
                ui,
                t!("Arquivo de configuração", "Configuration file"),
                |ui| {
                    settings_card(
                        ui,
                        Some(icon::FILE_TEXT),
                        t!("Local", "Location"),
                        &tf!(
                            "Em uso: {}",
                            "In use: {}",
                            self.ctrl.state.config_path.display()
                        ),
                        |ui| {
                            let locs = [
                                ConfigLocation::AppFolder,
                                ConfigLocation::WorkingDir,
                                ConfigLocation::Manual,
                            ];
                            let mut i = locs
                                .iter()
                                .position(|l| *l == s.config_location)
                                .unwrap_or(0);
                            if combo_box(
                                ui,
                                "cfg-loc",
                                &mut i,
                                &[
                                    ConfigLocation::AppFolder.label(),
                                    t!("Pasta corrente", "Working folder"),
                                    t!("Pasta informada", "Custom folder"),
                                ],
                                220.0,
                            ) {
                                s.config_location = locs[i];
                                changed = true;
                            }
                        },
                    );
                    if s.config_location == ConfigLocation::Manual {
                        let name = crate::app::settings_store::config_file_name();
                        settings_card(
                            ui,
                            Some(icon::FOLDER),
                            t!("Pasta informada", "Custom folder"),
                            &tf!(
                                "O arquivo será {name} dentro dela.",
                                "The file will be {name} inside it."
                            ),
                            |ui| {
                                let mut dir = s.config_dir.clone().unwrap_or_default();
                                if text_box(
                                    ui,
                                    &mut dir,
                                    t!("ex.: ~/Configs/GTFiles", "e.g. ~/Configs/GTFiles"),
                                    FIELD_W,
                                )
                                .lost_focus()
                                {
                                    s.config_dir =
                                        (!dir.trim().is_empty()).then(|| dir.trim().to_string());
                                    changed = true;
                                } else {
                                    s.config_dir = (!dir.is_empty()).then_some(dir);
                                }
                            },
                        );
                    }
                },
            );
        });
        // Configurações têm efeito imediato (padrão WinUI): salvam a cada mudança.
        if let Some(mode) = theme_changed {
            self.apply_theme(ui.ctx(), mode);
            changed = true;
        }
        if groups_changed {
            self.apply_sidebar_start_state();
        }
        if let Some(show) = details_changed {
            self.show_details = show;
        }
        if sub_changed && !self.ctrl.state.active_tab().search_text.is_empty() {
            self.ctrl.reload();
        }
        if changed {
            self.ctrl.state.save_settings();
        }
        // Os comandos do KDE levam centenas de ms: rodam fora do frame.
        if kwin_request && !self.kwin_job.pending() {
            let st = &self.ctrl.state.settings;
            let (x, y) = (st.window_x.unwrap_or(200), st.window_y.unwrap_or(120));
            let title_prefix = format!("{} ·", build_info::APP_NAME);
            self.kwin_job = Request::start(ui.ctx(), move || {
                super::desktop::create_kwin_rule(&title_prefix, x, y)
            });
        }
        self.kwin_message = kwin_message;
    }

    // ═════════════════════════════ Sobre ═════════════════════════════

    pub fn about_page(&mut self, ui: &mut egui::Ui) {
        let tex = self.icon_tex.id();
        let (threads, io) = (self.threads, self.io_threads);
        page(ui, t!("Sobre", "About"), |ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((tex, egui::Vec2::splat(64.0))));
                    ui.add_space(SP_M);
                    ui.vertical(|ui| {
                        ui.label(subtitle(build_info::APP_NAME));
                        ui.label(
                            body(tf!("Versão {}", "Version {}", build_info::APP_VERSION))
                                .color(accent().text),
                        );
                        ui.label(caption(tf!(
                            "Build de {}",
                            "Built on {}",
                            build_info::BUILD_DATE
                        )));
                    });
                });
            });
            ui.add_space(SP_S);
            card(ui, |ui| {
                kv_row(
                    ui,
                    "Interface",
                    &tf!(
                        "Rust + egui/eframe, padrão WinUI 3 (kit Fluent {v})",
                        "Rust + egui/eframe, WinUI 3 style (Fluent kit {v})",
                        v = fluent::KIT_VERSION
                    ),
                );
                kv_row(ui, t!("Compilador", "Compiler"), build_info::RUSTC_VERSION);
                kv_row(ui, t!("Alvo", "Target"), build_info::BUILD_TARGET);
                kv_row(ui, t!("Perfil", "Profile"), build_info::BUILD_PROFILE);
                kv_row(
                    ui,
                    "CPU",
                    &tf!(
                        "{threads} threads lógicas · E/S paralela até {io}",
                        "{threads} logical threads · parallel I/O up to {io}"
                    ),
                );
                kv_row(
                    ui,
                    t!("Alocador", "Allocator"),
                    crate::platform::tools::allocator_name(),
                );
                kv_row(
                    ui,
                    t!("Configuração", "Configuration"),
                    &self.ctrl.state.config_path.to_string_lossy(),
                );
                kv_row(ui, t!("Ícones", "Icons"), "Phosphor Icons (MIT)");
            });
            ui.add_space(SP_S);
            ui.label(caption(t!(
                "A versão e a data são carimbadas automaticamente a cada cargo build --release.",
                "The version and the date are stamped automatically on every cargo build --release."
            )));
            ui.with_layout(Layout::left_to_right(Align::Min), |_| {});
        });
    }
}
