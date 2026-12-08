//! Páginas do NavigationView (padrão WinUI 3, kit `fluent`): Pesquisa, Operações,
//! Configurações e Sobre. O Explorador fica em `app.rs`.
use std::path::PathBuf;

use eframe::egui::{self, Align, Color32, Layout, RichText};

use super::app::GtApp;
use super::desktop::DialogPurpose;
use super::icons as I;
use super::windows::{fmt_eta, fmt_rate, AdvancedSearchForm};
use crate::app::state::OperationKind;
use crate::build_info;
use crate::core::models::{format_decimal, format_elapsed_precise, format_integer, format_size};
use crate::core::operation_progress::OperationPhase;
use crate::core::search_query::{ContentEncoding, ContentSearchMode, FileNameSearchMode, SearchRequest};
use crate::core::search_results::{build_ftf_line_segments, flatten_search_result_rows, SearchResultRow};
use crate::core::settings::{ConfigLocation, ThemeMode, FILE_ROW_HEIGHT_OPTIONS, PARALLEL_OPTIONS, SIDEBAR_GROUPS, TERMINAL_MENU};
use crate::fluent::{self, *};

/// Destinos do NavigationView.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Explorer,
    Search,
    Operations,
    Settings,
    About,
}

const FIELD_W: f32 = 320.0;
const MODE_W: f32 = 220.0;
const DATE_W: f32 = 128.0;
const COMBO_W: f32 = 96.0;
const RESULT_ROW_H: f32 = 22.0;

fn nearest_option(v: usize) -> usize {
    *PARALLEL_OPTIONS.iter().min_by_key(|o| o.abs_diff(v)).unwrap_or(&8)
}

fn option_index(v: usize) -> usize {
    PARALLEL_OPTIONS.iter().position(|o| *o == v).unwrap_or(0)
}

impl GtApp {
    // ═════════════════════════════ Pesquisa ═════════════════════════════

    pub fn search_page(&mut self, ui: &mut egui::Ui) {
        page_fixed(ui, "Pesquisa", |ui| {
            let mut start: Option<SearchRequest> = None;
            let cur = self.ctrl.state.current_path.clone();
            ui.label(caption(format!("Em {}", cur.display())));
            ui.add_space(SP_S);
            card(ui, |ui| {
                let f = &mut self.adv_search;
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(body("Nome"));
                        text_box(ui, &mut f.name, "*.rs; *.toml · relatorio AND 2025", FIELD_W);
                    });
                    ui.vertical(|ui| {
                        ui.label(body("Modo do nome"));
                        let modes = [FileNameSearchMode::Wildcards, FileNameSearchMode::Boolean, FileNameSearchMode::RegularExpression];
                        let mut i = modes.iter().position(|m| *m == f.name_mode).unwrap_or(0);
                        if combo_box(ui, "name-mode", &mut i, &["Curingas (* ? ; ,)", "Booleano (AND OR NOT)", "Expressão regular"], MODE_W) {
                            f.name_mode = modes[i];
                        }
                    });
                });
                ui.add_space(SP_S);
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(body("Conteúdo"));
                        text_box(ui, &mut f.contents, "Texto a procurar dentro dos arquivos", FIELD_W);
                    });
                    ui.vertical(|ui| {
                        ui.label(body("Modo do conteúdo"));
                        let modes = [ContentSearchMode::Literal, ContentSearchMode::Boolean, ContentSearchMode::RegularExpression];
                        let mut i = modes.iter().position(|m| *m == f.contents_mode).unwrap_or(0);
                        if combo_box(ui, "content-mode", &mut i, &["Literal (SIMD)", "Booleano", "Regex linear (anti-ReDoS)"], MODE_W) {
                            f.contents_mode = modes[i];
                        }
                    });
                    ui.vertical(|ui| {
                        ui.label(body("Codificação"));
                        let encs = [
                            ContentEncoding::Automatic,
                            ContentEncoding::AutoUtf8OrLatin1,
                            ContentEncoding::Utf8,
                            ContentEncoding::Iso88591,
                            ContentEncoding::Windows1252,
                            ContentEncoding::Ibm850,
                        ];
                        let mut i = encs.iter().position(|e| *e == f.encoding).unwrap_or(0);
                        let labels = ["Automático", "Auto (UTF-8 → ISO-8859-1)", "UTF-8", "ISO-8859-1", "Windows-1252", "IBM850 (DOS)"];
                        if combo_box(ui, "enc", &mut i, &labels, MODE_W) {
                            f.encoding = encs[i];
                        }
                    });
                });
                ui.add_space(SP_S);
                ui.horizontal_wrapped(|ui| {
                    checkbox(ui, &mut f.subfolders, "Subpastas");
                    checkbox(ui, &mut f.match_case, "Diferenciar maiúsculas");
                    checkbox(ui, &mut f.whole_word, "Palavra inteira");
                    checkbox(ui, &mut f.hidden, "Ocultos");
                    checkbox(ui, &mut f.documents, "DOCX/XLSX/PPTX/PDF");
                });
                ui.add_space(SP_S);
                expander(ui, "search-advanced", "Datas e threads", false, |ui| {
                    for (i, label) in ["Modificado", "Criado", "Acessado"].iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized([96.0, CONTROL_H], egui::Label::new(body(*label)));
                            ui.label(caption("de"));
                            text_box(ui, &mut f.dates[i * 2], "dd/mm/aaaa", DATE_W);
                            ui.label(caption("até"));
                            text_box(ui, &mut f.dates[i * 2 + 1], "dd/mm/aaaa", DATE_W);
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized([96.0, CONTROL_H], egui::Label::new(body("Threads")));
                        let mut w = f.workers as f32;
                        if slider(ui, &mut w, 1.0..=crate::core::parallel::MAX_PARALLEL as f32, 220.0).changed() {
                            f.workers = w.round() as usize;
                        }
                        ui.label(body(format!("{} threads de leitura", f.workers)));
                    });
                });
                ui.add_space(SP_M);
                ui.horizontal_wrapped(|ui| {
                    if button(ui, BtnKind::Accent, Some(icon::MAGNIFYING_GLASS), "Pesquisar").clicked() {
                        match f.to_request() {
                            Ok(req) if req.has_criteria() => start = Some(req),
                            Ok(_) => f.error = Some("Informe um nome, um conteúdo ou uma data.".into()),
                            Err(e) => f.error = Some(e),
                        }
                    }
                    if button(ui, BtnKind::Standard, Some(I::BROOM), "Limpar").clicked() {
                        *f = AdvancedSearchForm::default();
                    }
                });
            });
            if let Some(e) = self.adv_search.error.clone()
                && info_bar(ui, Severity::Error, "Pesquisa inválida", &e, true)
            {
                self.adv_search.error = None;
            }
            if let Some(req) = start {
                self.adv_search.error = None;
                self.ctrl.state.settings.search_subfolders = req.search_subfolders;
                match self.ctrl.start_advanced_search(req) {
                    Ok(()) => {
                        self.search_input = self.ctrl.state.search_text.clone();
                        self.clear_selection();
                    }
                    Err(e) => self.adv_search.error = Some(e),
                }
            }
            ui.add_space(SP_M);
            self.search_results(ui);
        });
    }

    fn search_results(&mut self, ui: &mut egui::Ui) {
        let (searching, has_req, empty) = {
            let st = &self.ctrl.state;
            (st.is_searching, st.active_search_request.is_some(), st.visible.is_empty())
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(body_strong("Resultados"));
            ui.label(caption(&self.ctrl.state.status));
        });
        if searching {
            if let Some(pr) = &self.ctrl.state.search_progress {
                ui.label(caption(format!(
                    "{} examinados · {} encontrados · {} binários ignorados · {}",
                    format_integer(pr.examined_files),
                    format_integer(pr.found_files as u64),
                    format_integer(pr.skipped_binary),
                    format_elapsed_precise(pr.elapsed)
                )));
            }
            ui.horizontal(|ui| {
                progress_bar(ui, None, 240.0);
                if button(ui, BtnKind::Standard, Some(icon::STOP), "Parar").clicked() {
                    self.ctrl.cancel_search();
                }
            });
        }
        if !has_req {
            ui.label(body("Preencha os critérios acima e clique em Pesquisar."));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if enabled_if(ui, !empty, |ui| button(ui, BtnKind::Standard, Some(icon::EXPORT), "Exportar com linhas…")).clicked() {
                let s = self.ctrl.state.current_path.join("Resultado_pesquisa.txt");
                self.dialogs.save_file(ui.ctx(), "Exportar resultados", &s, DialogPurpose::ExportResults { include_lines: true });
            }
            if enabled_if(ui, !empty, |ui| button(ui, BtnKind::Standard, Some(icon::EXPORT), "Exportar caminhos…")).clicked() {
                let s = self.ctrl.state.current_path.join("Arquivos_encontrados.txt");
                self.dialogs.save_file(ui.ctx(), "Exportar lista de arquivos", &s, DialogPurpose::ExportResults { include_lines: false });
            }
            if button(ui, BtnKind::Standard, Some(icon::FOLDER_OPEN), "Mostrar no Explorador").clicked() {
                self.page = Page::Explorer;
            }
            if button(ui, BtnKind::Subtle, Some(icon::X), "Sair da pesquisa").clicked() {
                self.search_input.clear();
                self.ctrl.clear_search();
                self.clear_selection();
            }
        });
        ui.add_space(SP_S);
        let st = &self.ctrl.state;
        let entries: Vec<(PathBuf, Option<crate::core::models::ContentSearchSummary>)> = st
            .visible
            .iter()
            .filter_map(|&i| st.all_items.get(i))
            .map(|it| (it.full_path.clone(), it.content_matches.clone()))
            .collect();
        let rows = flatten_search_result_rows(&entries);
        if rows.is_empty() {
            ui.label(body(if searching { "Pesquisando…" } else { "Nenhum resultado." }));
            return;
        }
        let p = pal();
        let (hl_bg, hl_fg) = highlight_colors();
        let mut nav: Option<PathBuf> = None;
        let mut open_file: Option<PathBuf> = None;
        card(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("search-results")
                .auto_shrink([false, false])
                .show_rows(ui, RESULT_ROW_H, rows.len(), |ui, range| {
                    for row in &rows[range] {
                        match row {
                            SearchResultRow::FileHeader { full_path, display, match_lines, .. } => {
                                ui.horizontal(|ui| {
                                    ui.label(icon_text(I::FILE_TEXT, ICON).color(accent().text));
                                    let r = ui.add(egui::Label::new(body_strong(display.as_str())).sense(egui::Sense::click()));
                                    if *match_lines > 0 {
                                        tag(ui, &format!("{} linhas", format_integer(*match_lines)), p.caution);
                                    }
                                    if r.double_clicked() {
                                        open_file = Some(full_path.clone());
                                    }
                                    context_menu(&r, |ui| {
                                        if menu_item(ui, Some(icon::FILE), "Abrir arquivo", "").clicked() {
                                            open_file = Some(full_path.clone());
                                        }
                                        if menu_item(ui, Some(icon::FOLDER_OPEN), "Abrir pasta do arquivo", "").clicked() {
                                            nav = Some(full_path.clone());
                                        }
                                        if menu_item(ui, Some(icon::COPY), "Copiar caminho", "").clicked() {
                                            ui.ctx().copy_text(full_path.to_string_lossy().into_owned());
                                        }
                                    });
                                });
                            }
                            SearchResultRow::MatchLine { line_number, text, matches, .. } => {
                                let segs = build_ftf_line_segments(*line_number, text, matches);
                                let mut job = egui::text::LayoutJob::default();
                                for s in segs {
                                    let fmt = egui::TextFormat {
                                        font_id: egui::FontId::monospace(CAPTION),
                                        color: if s.highlighted { hl_fg } else { p.text_secondary },
                                        background: if s.highlighted { hl_bg } else { Color32::TRANSPARENT },
                                        ..Default::default()
                                    };
                                    job.append(&s.text, 0.0, fmt);
                                }
                                ui.add(egui::Label::new(job).extend());
                            }
                            SearchResultRow::Blank => {
                                ui.add_space(RESULT_ROW_H - ui.spacing().item_spacing.y);
                            }
                        }
                    }
                });
        });
        if let Some(f) = open_file {
            let _ = crate::platform::desktop::open_with_default_app(&f);
        }
        if let Some(file) = nav
            && let Some(dir) = file.parent()
        {
            // Abre a pasta já com o arquivo selecionado e visível.
            self.page = Page::Explorer;
            if self.navigate(dir.to_path_buf()) {
                self.reselect = vec![file];
            }
        }
    }

    // ═════════════════════════════ Operações ═════════════════════════════

    pub fn operations_page(&mut self, ui: &mut egui::Ui) {
        page(ui, "Operações", |ui| self.operations_list(ui));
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
            ui.label(body("Nenhuma operação ainda. Cópias, movimentações, exclusões e 7-Zip aparecem aqui com velocidade, ETA e threads."));
            return;
        }
        if ops.iter().any(|t| !t.is_running) {
            ui.horizontal(|ui| {
                if button(ui, BtnKind::Standard, Some(I::BROOM), "Limpar concluídas").clicked() {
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
                    OperationKind::Move | OperationKind::RootMove => (I::ARROW_SQUARE_OUT, accent().text),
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
                                    OperationPhase::Scanning => format!("Inventariando… {} arquivos · {}", format_integer(pr.total_files), format_size(pr.total_bytes)),
                                    OperationPhase::Preparing => "Preparando destino…".to_string(),
                                    OperationPhase::Copying if t.kind == OperationKind::Move => "Movendo entre discos: copiando com segurança".to_string(),
                                    OperationPhase::Deleting if t.kind == OperationKind::Move => "Movendo: removendo as origens já copiadas".to_string(),
                                    OperationPhase::Copying => "Copiando".to_string(),
                                    OperationPhase::Deleting => "Excluindo".to_string(),
                                    _ => t.status_text.clone(),
                                },
                                (None, true) => if t.status_text.is_empty() { "Iniciando…".to_string() } else { t.status_text.clone() },
                            };
                            ui.label(caption(phase));
                        });
                    },
                    |ui| {
                        if t.is_running {
                            if t.cancel.is_some() && icon_button(ui, icon::STOP, "Cancelar").clicked() {
                                cancel_id = Some(t.id);
                            }
                        } else {
                            let (txt, c) = if t.error_count > 0 {
                                ("Com ocorrências", p.caution)
                            } else if t.status_text.starts_with("Cancel") {
                                ("Cancelada", p.text_secondary)
                            } else {
                                ("Concluída", p.success)
                            };
                            if icon_button(ui, icon::X, "Remover da lista").clicked() {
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
                    t.simple_percent.filter(|v| *v > 0).map(|v| v as f32 / 100.0)
                };
                progress_bar(ui, frac, ui.available_width());
                if let Some(pr) = &t.progress {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = SP_M;
                        ui.label(caption(format!("{}%", format_decimal(pr.percent(), 1))));
                        ui.label(caption(format!("{} / {} arquivos", format_integer(pr.completed_files), format_integer(pr.total_files))));
                        if pr.total_bytes > 0 {
                            ui.label(caption(format!("{} / {}", format_size(pr.progress_bytes()), format_size(pr.total_bytes))));
                        }
                        if t.is_running {
                            ui.label(caption(fmt_rate(pr.bytes_per_second)));
                            ui.label(caption(format!("{} arq/s", format_integer(pr.files_per_second as u64))));
                            ui.label(caption(format!("ETA {}", fmt_eta(pr.total_bytes.saturating_sub(pr.progress_bytes()), pr.bytes_per_second))));
                        }
                        ui.label(caption(format_elapsed_precise(pr.elapsed)));
                        ui.label(caption(format!("{}/{} threads", t.profile.scanners, t.profile.workers)));
                    });
                    if t.is_running && !pr.current_file.is_empty() {
                        ui.add(egui::Label::new(caption(&pr.current_file)).truncate());
                    }
                }
                if t.error_count > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{} ocorrência(s)", format_integer(t.error_count as u64))).color(p.caution));
                        if !t.error_samples.is_empty() && button(ui, BtnKind::Subtle, None, "Ver detalhes…").clicked() {
                            let mut body = t.error_samples.join("\n");
                            if t.error_count > t.error_samples.len() {
                                body.push_str(&format!("\n… e mais {}", t.error_count - t.error_samples.len()));
                            }
                            errors_to_show = Some((format!("Ocorrências — {}", t.summary), body));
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
            self.modal = Some(super::modals::Modal::Message { title, body, error: true });
        }
    }

    // ═════════════════════════════ Configurações ═════════════════════════════

    pub fn settings_page(&mut self, ui: &mut egui::Ui) {
        let threads = self.threads;
        let on_x11 = self.on_x11;
        let mut changed = false;
        let mut kwin_request = false;
        let kwin_rule = self.kwin_rule.get_or_insert_with(super::desktop::kwin_rule_state).clone();
        let kde = super::desktop::is_kde();
        let mut kwin_message = self.kwin_message.take();
        let mut theme_changed = None;
        let mut sub_changed = false;
        let mut groups_changed = false;
        let mut details_changed = None;
        page(ui, "Configurações", |ui| {
            let s = &mut self.ctrl.state.settings;
            settings_group(ui, "Aparência", |ui| {
                settings_card(ui, Some(icon::PALETTE), "Tema do aplicativo", "Claro, escuro ou o mesmo do sistema.", |ui| {
                    let modes = [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System];
                    let mut i = modes.iter().position(|m| *m == s.theme_mode).unwrap_or(2);
                    if combo_box(ui, "tema", &mut i, &["Claro", "Escuro", "Usar configuração do sistema"], 260.0) {
                        s.theme_mode = modes[i];
                        theme_changed = Some(s.theme_mode);
                    }
                });
                settings_card(ui, Some(icon::LIST), "Altura das linhas", "Lista de arquivos.", |ui| {
                    let labels: Vec<String> = FILE_ROW_HEIGHT_OPTIONS.iter().map(|h| format!("{h} px")).collect();
                    let mut i = FILE_ROW_HEIGHT_OPTIONS.iter().position(|h| *h == s.file_row_height).unwrap_or(0);
                    if combo_box(ui, "row-h", &mut i, &labels, 120.0) {
                        s.file_row_height = FILE_ROW_HEIGHT_OPTIONS[i];
                        changed = true;
                    }
                });
            });
            settings_group(ui, "Painel de detalhes", |ui| {
                settings_card(
                    ui,
                    Some(I::SIDEBAR_SIMPLE),
                    "Mostrar detalhes do arquivo ou pasta",
                    "Painel à direita da lista com as informações do item selecionado. Aparece em janelas largas.",
                    |ui| {
                        if toggle_switch(ui, &mut s.show_details_panel).changed() {
                            details_changed = Some(s.show_details_panel);
                            changed = true;
                        }
                    },
                );
            });
            settings_group(ui, "Colunas da lista de arquivos", |ui| {
                let columns: [(&str, &str, &mut bool); 3] = [
                    ("Modificado em", "Data e hora da última alteração.", &mut s.show_column_modified),
                    ("Tipo", "Pasta ou extensão do arquivo. Some em janelas estreitas.", &mut s.show_column_kind),
                    ("Tamanho", "Tamanho do arquivo.", &mut s.show_column_size),
                ];
                for (label, desc, value) in columns {
                    settings_card(ui, Some(icon::LIST), label, desc, |ui| {
                        if toggle_switch(ui, value).changed() {
                            changed = true;
                        }
                    });
                }
            });
            settings_group(ui, "Janela", |ui| {
                settings_card(ui, Some(I::PUSH_PIN), "Lembrar posição e tamanho", "O tamanho é guardado pelo app. A posição usa uma regra de janela do KDE (Configurações do sistema → Regras de janela).", |ui| {
                    use super::desktop::KwinRule;
                    match &kwin_rule {
                        KwinRule::Active => {
                            tag(ui, "Regra do KDE ativa", pal().success);
                        }
                        _ if !kde => {
                            tag(ui, "Só no KDE Plasma", pal().text_secondary);
                        }
                        KwinRule::Unregistered(_) => {
                            if button(ui, BtnKind::Standard, Some(I::PUSH_PIN), "Corrigir regra").clicked() {
                                kwin_request = true;
                            }
                        }
                        KwinRule::Missing => {
                            if button(ui, BtnKind::Standard, Some(I::PUSH_PIN), "Criar regra").clicked() {
                                kwin_request = true;
                            }
                        }
                    }
                });
                if matches!(kwin_rule, super::desktop::KwinRule::Unregistered(_)) && kde && kwin_message.is_none() {
                    info_bar(
                        ui,
                        Severity::Warning,
                        "A regra existe, mas o KDE não a está usando",
                        "O grupo da regra está no arquivo, mas fora da lista de regras do KWin. Use “Corrigir regra”.",
                        false,
                    );
                }
                if let Some((error, text)) = &kwin_message {
                    let (severity, title) = if *error { (Severity::Error, "Não foi possível criar a regra") } else { (Severity::Success, "Regra do KDE criada") };
                    if info_bar(ui, severity, title, text, true) {
                        kwin_message = None;
                    }
                }
                settings_card(
                    ui,
                    Some(icon::APP_WINDOW),
                    "Abrir via X11/XWayland",
                    if on_x11 {
                        "Agora em X11: o app lembra a posição, mas fica borrado em escala fracionária. Vale ao reabrir."
                    } else {
                        "Agora em Wayland nativo (nítido). Vale ao reabrir."
                    },
                    |ui| {
                        if toggle_switch(ui, &mut s.window_use_x11).changed() {
                            changed = true;
                        }
                    },
                );
            });
            settings_group(ui, "Desempenho (threads de E/S)", |ui| {
                let labels: Vec<String> = PARALLEL_OPTIONS.iter().map(|o| o.to_string()).collect();
                for (id, title, desc, val) in [
                    ("cs", "Cópia: scanners", "Inventário em paralelo (fila profunda no NVMe).", &mut s.copy_scanners),
                    ("cw", "Cópia: workers", "Arquivos copiados ao mesmo tempo.", &mut s.copy_workers),
                    ("ds", "Exclusão: scanners", "Inventário em paralelo.", &mut s.delete_scanners),
                    ("dw", "Exclusão: workers", "Arquivos excluídos ao mesmo tempo.", &mut s.delete_workers),
                ] {
                    settings_card(ui, Some(icon::CPU), title, desc, |ui| {
                        let mut i = option_index(*val);
                        if combo_box(ui, id, &mut i, &labels, COMBO_W) {
                            *val = PARALLEL_OPTIONS[i];
                            changed = true;
                        }
                    });
                }
                settings_card(ui, Some(I::ROCKET_LAUNCH), "Perfis prontos", &format!("{threads} threads lógicas detectadas. Em btrfs o motor limita sozinho os workers."), |ui| {
                    if button(ui, BtnKind::Standard, None, "Padrão").clicked() {
                        (s.copy_scanners, s.copy_workers, s.delete_scanners, s.delete_workers) = (32, 8, 32, 8);
                        changed = true;
                    }
                    if button(ui, BtnKind::Standard, Some(icon::HARD_DRIVES), "HD/USB").clicked() {
                        (s.copy_scanners, s.copy_workers, s.delete_scanners, s.delete_workers) = (4, 2, 4, 4);
                        changed = true;
                    }
                    if button(ui, BtnKind::Standard, Some(I::ROCKET_LAUNCH), "NVMe máximo").clicked() {
                        let io = nearest_option((threads * 2).min(64));
                        let w = nearest_option(threads.min(64));
                        (s.copy_scanners, s.copy_workers, s.delete_scanners, s.delete_workers) = (io, w, io, w);
                        changed = true;
                    }
                });
                settings_card(ui, Some(icon::CLOCK), "Atualização do progresso", "Intervalo entre medições de velocidade.", |ui| {
                    let mut i = if s.refresh_interval_seconds == 2 { 1 } else { 0 };
                    if combo_box(ui, "refresh", &mut i, &["1 s", "2 s"], COMBO_W) {
                        s.refresh_interval_seconds = if i == 1 { 2 } else { 1 };
                        changed = true;
                    }
                });
            });
            settings_group(ui, "Pesquisa", |ui| {
                settings_card(ui, Some(icon::MAGNIFYING_GLASS), "Buscar também nas subpastas", "A caixa de busca varre as subpastas em paralelo.", |ui| {
                    if toggle_switch(ui, &mut s.search_subfolders).changed() {
                        sub_changed = true;
                        changed = true;
                    }
                });
            });
            settings_group(ui, "Painel esquerdo ao abrir o app", |ui| {
                for (key, label) in SIDEBAR_GROUPS {
                    settings_card(ui, Some(icon::SQUARES_FOUR), label, "Aberto ou fechado ao iniciar.", |ui| {
                        let mut open = !s.start_closed.iter().any(|k| k == key);
                        if toggle_switch(ui, &mut open).changed() {
                            s.start_closed.retain(|k| k != key);
                            if !open {
                                s.start_closed.push(key.to_string());
                            }
                            groups_changed = true;
                            changed = true;
                        }
                    });
                }
            });
            settings_group(ui, "Menu das pastas: terminal", |ui| {
                ui.label(caption("Itens mostrados ao clicar com o botão direito em uma pasta. Os comandos cargo só aparecem em pastas com Cargo.toml e rodam no terminal, com a saída ao vivo."));
                ui.add_space(SP_XS);
                for (key, label, command) in TERMINAL_MENU {
                    let desc = match command {
                        None => "Abre o terminal padrão (Konsole) na pasta.".to_string(),
                        Some(cmd) => format!("Executa \"{cmd}\" e deixa o terminal aberto."),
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
            });
            settings_group(ui, "Arquivo de configuração", |ui| {
                let name = crate::app::settings_store::config_file_name();
                settings_card(ui, Some(icon::FILE_TEXT), "Local", &format!("Em uso: {}", crate::app::settings_store::settings_path().display()), |ui| {
                    let locs = [ConfigLocation::AppFolder, ConfigLocation::WorkingDir, ConfigLocation::Manual];
                    let mut i = locs.iter().position(|l| *l == s.config_location).unwrap_or(0);
                    if combo_box(ui, "cfg-loc", &mut i, &["Pasta do aplicativo", "Pasta corrente", "Pasta informada"], 220.0) {
                        s.config_location = locs[i];
                        changed = true;
                    }
                });
                if s.config_location == ConfigLocation::Manual {
                    settings_card(ui, Some(icon::FOLDER), "Pasta informada", &format!("O arquivo será {name} dentro dela."), |ui| {
                        let mut dir = s.config_dir.clone().unwrap_or_default();
                        if text_box(ui, &mut dir, "ex.: ~/Configs/GTFiles", FIELD_W).lost_focus() {
                            s.config_dir = (!dir.trim().is_empty()).then(|| dir.trim().to_string());
                            changed = true;
                        } else {
                            s.config_dir = (!dir.is_empty()).then_some(dir);
                        }
                    });
                }
            });
        });
        // Configurações têm efeito imediato (padrão WinUI): salvam a cada mudança.
        if let Some(mode) = theme_changed {
            super::apply_theme(ui.ctx(), mode);
            changed = true;
        }
        if groups_changed {
            self.apply_sidebar_start_state();
        }
        if let Some(show) = details_changed {
            self.show_details = show;
        }
        if sub_changed && !self.ctrl.state.search_text.is_empty() {
            self.ctrl.reload();
        }
        if changed {
            self.ctrl.state.save_settings();
        }
        if kwin_request {
            let st = &self.ctrl.state.settings;
            let (x, y) = (st.window_x.unwrap_or(200), st.window_y.unwrap_or(120));
            let title_prefix = format!("{} ·", build_info::APP_NAME);
            kwin_message = Some(match super::desktop::create_kwin_rule(&title_prefix, x, y) {
                Ok(true) => (false, "Vale para as próximas janelas: feche e abra o GT Files. O KDE cuida da posição; o tamanho é guardado pelo próprio app.".to_string()),
                Ok(false) => (false, "A regra foi gravada, mas não consegui avisar o KWin. Ela passa a valer depois de encerrar a sessão e entrar de novo.".to_string()),
                Err(e) => (true, e),
            });
            self.kwin_rule = Some(super::desktop::kwin_rule_state());
        }
        self.kwin_message = kwin_message;
    }

    // ═════════════════════════════ Sobre ═════════════════════════════

    pub fn about_page(&mut self, ui: &mut egui::Ui) {
        let tex = self.icon_tex.id();
        let (threads, io) = (self.threads, self.io_threads);
        page(ui, "Sobre", |ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((tex, egui::Vec2::splat(64.0))));
                    ui.add_space(SP_M);
                    ui.vertical(|ui| {
                        ui.label(subtitle(build_info::APP_NAME));
                        ui.label(body(format!("Versão {}", build_info::APP_VERSION)).color(accent().text));
                        ui.label(caption(format!("Build de {}", build_info::BUILD_DATE)));
                    });
                });
            });
            ui.add_space(SP_S);
            card(ui, |ui| {
                kv_row(ui, "Interface", "Rust + egui/eframe, padrão WinUI 3 (kit Fluent 1.0)");
                kv_row(ui, "Compilador", build_info::RUSTC_VERSION);
                kv_row(ui, "Alvo", build_info::BUILD_TARGET);
                kv_row(ui, "Perfil", build_info::BUILD_PROFILE);
                kv_row(ui, "CPU", &format!("{threads} threads lógicas · E/S paralela até {io}"));
                kv_row(ui, "Alocador", "jemalloc");
                kv_row(ui, "Configuração", &crate::app::settings_store::settings_path().to_string_lossy());
                kv_row(ui, "Ícones", "Phosphor Icons (MIT)");
            });
            ui.add_space(SP_S);
            ui.label(caption("A versão e a data são carimbadas automaticamente a cada cargo build --release."));
            ui.with_layout(Layout::left_to_right(Align::Min), |_| {});
        });
    }
}

#[allow(dead_code)]
fn _unused(_: &fluent::Palette) {}
