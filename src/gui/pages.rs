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
use crate::core::search_results::{visit_ftf_line_segments, ResultRow, MAX_DISPLAY_BYTES};
use crate::core::settings::{sidebar_groups, terminal_menu_label, ConfigLocation, Language, ThemeMode, FILE_ROW_HEIGHT_OPTIONS, PARALLEL_OPTIONS, TERMINAL_MENU};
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
const MODE_W: f32 = 220.0;
const DATE_W: f32 = 128.0;
const COMBO_W: f32 = 96.0;
const RESULT_ROW_H: f32 = 24.0;

fn nearest_option(v: usize) -> usize {
    *PARALLEL_OPTIONS.iter().min_by_key(|o| o.abs_diff(v)).unwrap_or(&8)
}

fn option_index(v: usize) -> usize {
    PARALLEL_OPTIONS.iter().position(|o| *o == v).unwrap_or(0)
}

impl GtApp {
    // ═════════════════════════════ Pesquisa ═════════════════════════════

    pub fn search_page(&mut self, ui: &mut egui::Ui) {
        page_fixed(ui, t!("Pesquisa", "Search"), |ui| {
            let mut start: Option<SearchRequest> = None;
            // O TextEdit devolve o foco ao processar Enter. Capture antes e
            // limite o atalho aos critérios, evitando os botões e os resultados.
            let enter = self.modal.is_none()
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input(|i| i.events.iter().any(|e| matches!(e,
                    egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. }
                )));
            let focused = if enter {
                ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id))
            } else {
                None
            };
            let cur = self.ctrl.state.current_path.clone();
            ui.label(caption(tf!("Em {}", "In {}", cur.display())));
            ui.add_space(SP_S);
            card(ui, |ui| {
                let f = &mut self.adv_search;
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(body(t!("Nome", "Name")));
                        text_box(ui, &mut f.name, t!("*.rs; *.toml · relatorio AND 2025", "*.rs; *.toml · report AND 2025"), FIELD_W);
                    });
                    ui.vertical(|ui| {
                        ui.label(body(t!("Modo do nome", "Name mode")));
                        let modes = [FileNameSearchMode::Wildcards, FileNameSearchMode::Boolean, FileNameSearchMode::RegularExpression];
                        let mut i = modes.iter().position(|m| *m == f.name_mode).unwrap_or(0);
                        if combo_box(ui, "name-mode", &mut i, &[t!("Curingas (* ? ; ,)", "Wildcards (* ? ; ,)"), t!("Booleano (AND OR NOT)", "Boolean (AND OR NOT)"), t!("Expressão regular", "Regular expression")], MODE_W) {
                            f.name_mode = modes[i];
                        }
                    });
                });
                ui.add_space(SP_S);
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(body(t!("Conteúdo", "Content")));
                        text_box(ui, &mut f.contents, t!("Texto a procurar dentro dos arquivos", "Text to look for inside the files"), FIELD_W);
                    });
                    ui.vertical(|ui| {
                        ui.label(body(t!("Modo do conteúdo", "Content mode")));
                        let modes = [ContentSearchMode::Literal, ContentSearchMode::Boolean, ContentSearchMode::RegularExpression];
                        let mut i = modes.iter().position(|m| *m == f.contents_mode).unwrap_or(0);
                        if combo_box(ui, "content-mode", &mut i, &["Literal (SIMD)", t!("Booleano", "Boolean"), t!("Regex linear (anti-ReDoS)", "Linear regex (anti-ReDoS)")], MODE_W) {
                            f.contents_mode = modes[i];
                        }
                    });
                    ui.vertical(|ui| {
                        ui.label(body(t!("Codificação", "Encoding")));
                        let encs = [
                            ContentEncoding::Automatic,
                            ContentEncoding::AutoUtf8OrLatin1,
                            ContentEncoding::Utf8,
                            ContentEncoding::Iso88591,
                            ContentEncoding::Windows1252,
                            ContentEncoding::Ibm850,
                        ];
                        let mut i = encs.iter().position(|e| *e == f.encoding).unwrap_or(0);
                        let labels = [t!("Automático", "Automatic"), "Auto (UTF-8 → ISO-8859-1)", "UTF-8", "ISO-8859-1", "Windows-1252", "IBM850 (DOS)"];
                        if combo_box(ui, "enc", &mut i, &labels, MODE_W) {
                            f.encoding = encs[i];
                        }
                    });
                });
                ui.add_space(SP_S);
                ui.horizontal_wrapped(|ui| {
                    checkbox(ui, &mut f.subfolders, t!("Subpastas", "Subfolders"));
                    checkbox(ui, &mut f.match_case, t!("Diferenciar maiúsculas", "Match case"));
                    checkbox(ui, &mut f.whole_word, t!("Palavra inteira", "Whole word"));
                    checkbox(ui, &mut f.hidden, t!("Ocultos", "Hidden files"));
                    checkbox(ui, &mut f.documents, "DOCX/XLSX/PPTX/PDF");
                    #[cfg(target_os = "linux")]
                    checkbox(ui, &mut f.use_index, t!("Índice local (texto literal)", "Local index (literal text)"));
                });
                ui.add_space(SP_S);
                expander(ui, "search-advanced", t!("Datas e threads", "Dates and threads"), false, |ui| {
                    for (i, label) in [t!("Modificado", "Modified"), t!("Criado", "Created"), t!("Acessado", "Accessed")].iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized([96.0, CONTROL_H], egui::Label::new(body(*label)));
                            ui.label(caption(t!("de", "from")));
                            text_box(ui, &mut f.dates[i * 2], t!("dd/mm/aaaa", "dd/mm/yyyy"), DATE_W);
                            ui.label(caption(t!("até", "to")));
                            text_box(ui, &mut f.dates[i * 2 + 1], t!("dd/mm/aaaa", "dd/mm/yyyy"), DATE_W);
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized([96.0, CONTROL_H], egui::Label::new(body("Threads")));
                        let mut w = f.workers as f32;
                        if slider(ui, &mut w, 1.0..=crate::core::parallel::MAX_PARALLEL as f32, 220.0).changed() {
                            f.workers = w.round() as usize;
                        }
                        ui.label(body(tf!("{} threads de leitura", "{} reader threads", f.workers)));
                    });
                });
                let submit = focused.is_some_and(|field| {
                    field.layer_id == ui.layer_id() && ui.min_rect().contains(field.rect.center())
                });
                ui.add_space(SP_M);
                ui.horizontal_wrapped(|ui| {
                    if button(ui, BtnKind::Accent, Some(icon::MAGNIFYING_GLASS), t!("Pesquisar", "Search")).clicked() || submit {
                        match f.to_request() {
                            Ok(req) if req.has_criteria() => start = Some(req),
                            Ok(_) => f.error = Some(t!("Informe um nome, um conteúdo ou uma data.", "Enter a name, a content or a date.").into()),
                            Err(e) => f.error = Some(e),
                        }
                    }
                    if button(ui, BtnKind::Standard, Some(I::BROOM), t!("Limpar", "Clear")).clicked() {
                        *f = AdvancedSearchForm::default();
                    }
                });
            });
            if let Some(e) = self.adv_search.error.clone()
                && info_bar(ui, Severity::Error, t!("Pesquisa inválida", "Invalid search"), &e, true)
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
            ui.label(body_strong(t!("Resultados", "Results")));
            ui.label(caption(&self.ctrl.state.status));
        });
        if searching {
            if let Some(pr) = &self.ctrl.state.search_progress {
                ui.label(caption(tf!(
                    "{} examinados · {} encontrados · {} binários ignorados · {}", "{} examined · {} found · {} binary files skipped · {}",
                    format_integer(pr.examined_files),
                    format_integer(pr.found_files as u64),
                    format_integer(pr.skipped_binary),
                    format_elapsed_precise(pr.elapsed)
                )));
            }
            ui.horizontal(|ui| {
                progress_bar(ui, None, 240.0);
                if button(ui, BtnKind::Standard, Some(icon::STOP), t!("Parar", "Stop")).clicked() {
                    self.ctrl.cancel_search();
                }
            });
        }
        if !has_req {
            ui.label(body(t!("Preencha os critérios acima e clique em Pesquisar.", "Fill in the criteria above and click Search.")));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if enabled_if(ui, !empty, |ui| button(ui, BtnKind::Standard, Some(icon::EXPORT), t!("Exportar com linhas…", "Export with lines…"))).clicked() {
                let s = self.ctrl.state.current_path.join(t!("Resultado_pesquisa.txt", "Search_results.txt"));
                self.dialogs.save_file(ui.ctx(), t!("Exportar resultados", "Export results"), &s, DialogPurpose::ExportResults { include_lines: true });
            }
            if enabled_if(ui, !empty, |ui| button(ui, BtnKind::Standard, Some(icon::EXPORT), t!("Exportar caminhos…", "Export paths…"))).clicked() {
                let s = self.ctrl.state.current_path.join(t!("Arquivos_encontrados.txt", "Files_found.txt"));
                self.dialogs.save_file(ui.ctx(), t!("Exportar lista de arquivos", "Export file list"), &s, DialogPurpose::ExportResults { include_lines: false });
            }
            if button(ui, BtnKind::Standard, Some(icon::FOLDER_OPEN), t!("Mostrar no Explorador", "Show in Explorer")).clicked() {
                self.page = Page::Explorer;
            }
            if button(ui, BtnKind::Subtle, Some(icon::X), t!("Sair da pesquisa", "Exit search")).clicked() {
                self.search_input.clear();
                self.ctrl.clear_search();
                self.clear_selection();
            }
        });
        ui.add_space(SP_S);
        let st = &self.ctrl.state;
        if st.result_rows.is_empty() {
            ui.label(body(if searching { t!("Pesquisando…", "Searching…") } else { t!("Nenhum resultado.", "No results.") }));
            return;
        }
        let (nav, open_file, transfer) = result_list(ui, st, None);
        match transfer {
            Some(ResultTransfer::Copy(path)) => self.put_paths_on_clipboard(vec![path], false),
            Some(ResultTransfer::Path(path)) => self.copy_path_text(ui.ctx(), &[path]),
            Some(ResultTransfer::Drag(path)) => self.begin_path_drag(vec![path]),
            None => {}
        }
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
        page(ui, t!("Operações", "Operations"), |ui| self.operations_list(ui));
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
                if button(ui, BtnKind::Standard, Some(I::BROOM), t!("Limpar concluídas", "Clear completed")).clicked() {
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
                                    OperationPhase::Scanning => tf!("Inventariando… {} arquivos · {}", "Taking inventory… {} files · {}", format_integer(pr.total_files), format_size(pr.total_bytes)),
                                    OperationPhase::Preparing => t!("Preparando destino…", "Preparing destination…").to_string(),
                                    OperationPhase::Copying if pr.is_finishing_write() => t!("Finalizando a gravação…", "Finishing writes…").to_string(),
                                    OperationPhase::Copying if t.kind == OperationKind::Move => t!("Movendo entre discos: copiando com segurança", "Moving across disks: copying safely").to_string(),
                                    OperationPhase::Deleting if t.kind == OperationKind::Move => t!("Movendo: removendo as origens já copiadas", "Moving: removing the sources already copied").to_string(),
                                    OperationPhase::Copying => t!("Copiando", "Copying").to_string(),
                                    OperationPhase::Deleting => t!("Excluindo", "Deleting").to_string(),
                                    _ => t.status_text.clone(),
                                },
                                (None, true) => if t.status_text.is_empty() { t!("Iniciando…", "Starting…").to_string() } else { t.status_text.clone() },
                            };
                            ui.label(caption(phase));
                        });
                    },
                    |ui| {
                        if t.is_running {
                            if t.cancel.is_some() && icon_button(ui, icon::STOP, t!("Cancelar", "Cancel")).clicked() {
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
                            if icon_button(ui, icon::X, t!("Remover da lista", "Remove from list")).clicked() {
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
                        ui.label(RichText::new(tf!("{} ocorrência(s)", "{} issue(s)", format_integer(t.error_count as u64))).color(p.caution));
                        if !t.error_samples.is_empty() && button(ui, BtnKind::Subtle, None, t!("Ver detalhes…", "View details…")).clicked() {
                            let mut body = t.error_samples.join("\n");
                            if t.error_count > t.error_samples.len() {
                                body.push_str(&tf!("\n… e mais {}", "\n… and {} more", t.error_count - t.error_samples.len()));
                            }
                            errors_to_show = Some((tf!("Ocorrências — {}", "Issues — {}", t.summary), body));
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
        page(ui, t!("Configurações", "Settings"), |ui| {
            let s = &mut self.ctrl.state.settings;
            settings_group(ui, t!("Aparência", "Appearance"), |ui| {
                settings_card(ui, Some(icon::PALETTE), t!("Tema do aplicativo", "App theme"), t!("Claro, escuro ou o mesmo do sistema.", "Light, dark or the same as the system."), |ui| {
                    let modes = [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System];
                    let mut i = modes.iter().position(|m| *m == s.theme_mode).unwrap_or(2);
                    if combo_box(ui, "tema", &mut i, &[t!("Claro", "Light"), t!("Escuro", "Dark"), t!("Usar configuração do sistema", "Use system setting")], 260.0) {
                        s.theme_mode = modes[i];
                        theme_changed = Some(s.theme_mode);
                    }
                });
                settings_card(ui, Some(icon::GLOBE), t!("Idioma", "Language"), t!("Português, inglês ou o mesmo do sistema.", "Portuguese, English or the same as the system."), |ui| {
                    let langs = [Language::Portuguese, Language::English, Language::System];
                    let mut i = langs.iter().position(|l| *l == s.language).unwrap_or(2);
                    // Cada língua aparece com o próprio nome, seja qual for a língua ativa.
                    if combo_box(ui, "idioma", &mut i, &["Português", "English", t!("Usar idioma do sistema", "Use system language")], 260.0) {
                        s.language = langs[i];
                        crate::i18n::set(s.language.lang());
                        ui.ctx().request_repaint();
                        changed = true;
                    }
                });
                settings_card(ui, Some(icon::LIST), t!("Altura das linhas", "Row height"), t!("Lista de arquivos.", "File list."), |ui| {
                    let labels: Vec<String> = FILE_ROW_HEIGHT_OPTIONS.iter().map(|h| format!("{h} px")).collect();
                    let mut i = FILE_ROW_HEIGHT_OPTIONS.iter().position(|h| *h == s.file_row_height).unwrap_or(0);
                    if combo_box(ui, "row-h", &mut i, &labels, 120.0) {
                        s.file_row_height = FILE_ROW_HEIGHT_OPTIONS[i];
                        changed = true;
                    }
                });
            });
            settings_group(ui, t!("Painel de detalhes", "Details pane"), |ui| {
                settings_card(
                    ui,
                    Some(I::SIDEBAR_SIMPLE),
                    t!("Mostrar detalhes do arquivo ou pasta", "Show details of the file or folder"),
                    t!("Painel à direita da lista com as informações do item selecionado. Aparece em janelas largas.", "Pane to the right of the list with information about the selected item. Shown in wide windows."),
                    |ui| {
                        if toggle_switch(ui, &mut s.show_details_panel).changed() {
                            details_changed = Some(s.show_details_panel);
                            changed = true;
                        }
                    },
                );
            });
            settings_group(ui, t!("Colunas da lista de arquivos", "File list columns"), |ui| {
                let columns: [(&str, &str, &mut bool); 3] = [
                    (t!("Modificado em", "Date modified"), t!("Data e hora da última alteração.", "Date and time of the last change."), &mut s.show_column_modified),
                    (t!("Tipo", "Type"), t!("Pasta ou extensão do arquivo. Some em janelas estreitas.", "Folder or file extension. Hidden in narrow windows."), &mut s.show_column_kind),
                    (t!("Tamanho", "Size"), t!("Tamanho do arquivo.", "File size."), &mut s.show_column_size),
                ];
                for (label, desc, value) in columns {
                    settings_card(ui, Some(icon::LIST), label, desc, |ui| {
                        if toggle_switch(ui, value).changed() {
                            changed = true;
                        }
                    });
                }
            });
            if cfg!(target_os = "linux") {
                settings_group(ui, t!("Janela", "Window"), |ui| {
                    settings_card(ui, Some(I::PUSH_PIN), t!("Lembrar posição e tamanho", "Remember position and size"), t!("O tamanho é guardado pelo app. A posição usa uma regra de janela do KDE (Configurações do sistema → Regras de janela).", "The size is saved by the app. The position uses a KDE window rule (System Settings → Window Rules)."), |ui| {
                        use super::desktop::KwinRule;
                        match &kwin_rule {
                            KwinRule::Active => {
                                tag(ui, t!("Regra do KDE ativa", "KDE rule active"), pal().success);
                            }
                            _ if !kde => {
                                tag(ui, t!("Só no KDE Plasma", "KDE Plasma only"), pal().text_secondary);
                            }
                            KwinRule::Unregistered(_) => {
                                if button(ui, BtnKind::Standard, Some(I::PUSH_PIN), t!("Corrigir regra", "Fix rule")).clicked() {
                                    kwin_request = true;
                                }
                            }
                            KwinRule::Missing => {
                                if button(ui, BtnKind::Standard, Some(I::PUSH_PIN), t!("Criar regra", "Create rule")).clicked() {
                                    kwin_request = true;
                                }
                            }
                        }
                    });
                    if matches!(kwin_rule, super::desktop::KwinRule::Unregistered(_)) && kde && kwin_message.is_none() {
                        info_bar(
                            ui,
                            Severity::Warning,
                            t!("A regra existe, mas o KDE não a está usando", "The rule exists, but KDE is not using it"),
                            t!("O grupo da regra está no arquivo, mas fora da lista de regras do KWin. Use “Corrigir regra”.", "The rule's group is in the file, but outside KWin's rule list. Use “Fix rule”."),
                            false,
                        );
                    }
                    if let Some((error, text)) = &kwin_message {
                        let (severity, title) = if *error { (Severity::Error, t!("Não foi possível criar a regra", "Could not create the rule")) } else { (Severity::Success, t!("Regra do KDE criada", "KDE rule created")) };
                        if info_bar(ui, severity, title, text, true) {
                            kwin_message = None;
                        }
                    }
                    settings_card(
                        ui,
                        Some(icon::APP_WINDOW),
                        t!("Abrir via X11/XWayland", "Open via X11/XWayland"),
                        if on_x11 {
                            t!("Agora em X11: o app lembra a posição, mas fica borrado em escala fracionária. Vale ao reabrir.", "Now on X11: the app remembers the position, but looks blurry with fractional scaling. Takes effect on reopening.")
                        } else {
                            t!("Agora em Wayland nativo (nítido). Vale ao reabrir.", "Now on native Wayland (sharp). Takes effect on reopening.")
                        },
                        |ui| {
                            if toggle_switch(ui, &mut s.window_use_x11).changed() {
                                changed = true;
                            }
                        },
                    );
                });
            }
            settings_group(ui, t!("Desempenho (threads de E/S)", "Performance (I/O threads)"), |ui| {
                let labels: Vec<String> = PARALLEL_OPTIONS.iter().map(|o| o.to_string()).collect();
                for (id, title, desc, val) in [
                    ("cs", t!("Cópia: scanners", "Copy: scanners"), t!("Inventário em paralelo (fila profunda no NVMe).", "Parallel inventory (deep queue on NVMe)."), &mut s.copy_scanners),
                    ("cw", t!("Cópia: workers", "Copy: workers"), t!("Limite de cópias em paralelo. A fila considera a quantidade e o tamanho dos arquivos.", "Maximum parallel copies. The queue adjusts to the number and size of files."), &mut s.copy_workers),
                    ("ds", t!("Exclusão: scanners", "Delete: scanners"), t!("Inventário em paralelo.", "Parallel inventory."), &mut s.delete_scanners),
                    ("dw", t!("Exclusão: workers", "Delete: workers"), t!("Arquivos excluídos ao mesmo tempo.", "Files deleted at the same time."), &mut s.delete_workers),
                ] {
                    settings_card(ui, Some(icon::CPU), title, desc, |ui| {
                        let mut i = option_index(*val);
                        if combo_box(ui, id, &mut i, &labels, COMBO_W) {
                            *val = PARALLEL_OPTIONS[i];
                            changed = true;
                        }
                    });
                }
                settings_card(ui, Some(I::ROCKET_LAUNCH), t!("Perfis prontos", "Presets"), &tf!("{threads} threads lógicas detectadas. Em btrfs o motor limita sozinho os workers.", "{threads} logical threads detected. On btrfs the engine limits the workers by itself."), |ui| {
                    if button(ui, BtnKind::Standard, None, t!("Padrão", "Default")).clicked() {
                        (s.copy_scanners, s.copy_workers, s.delete_scanners, s.delete_workers) = (32, 8, 32, 8);
                        changed = true;
                    }
                    if button(ui, BtnKind::Standard, Some(icon::HARD_DRIVES), "HD/USB").clicked() {
                        (s.copy_scanners, s.copy_workers, s.delete_scanners, s.delete_workers) = (4, 2, 4, 4);
                        changed = true;
                    }
                    if button(ui, BtnKind::Standard, Some(I::ROCKET_LAUNCH), t!("NVMe máximo", "NVMe max")).clicked() {
                        let io = nearest_option((threads * 2).min(64));
                        let w = nearest_option(threads.min(64));
                        (s.copy_scanners, s.copy_workers, s.delete_scanners, s.delete_workers) = (io, w, io, w);
                        changed = true;
                    }
                });
                #[cfg(target_os = "linux")]
                {
                    let modes = [t!("Padrão (cache do sistema)", "Default (system cache)"), t!("Gravação contínua", "Continuous writing")];
                    let description = if s.continuous_write {
                        t!("Em discos locais, grava durante a leitura e aguarda a sincronização dos dados de arquivos a partir de 32 MiB.", "On local drives, write while reading and wait for data to sync for files of 32 MiB or more.")
                    } else {
                        t!("O Linux decide quando gravar os dados no disco. A cópia pode terminar antes da gravação.", "Linux decides when to write data to disk. Copying can finish before the data reaches the drive.")
                    };
                    settings_card(ui, Some(icon::HARD_DRIVES), t!("Modo de gravação", "Write mode"), description, |ui| {
                        let mut i = usize::from(s.continuous_write);
                        if combo_box(ui, "write_mode", &mut i, &modes, 260.0) {
                            s.continuous_write = i == 1;
                            changed = true;
                        }
                    });
                }
                settings_card(ui, Some(icon::CLOCK), t!("Atualização do progresso", "Progress update"), t!("Intervalo entre medições de velocidade.", "Interval between speed measurements."), |ui| {
                    let mut i = if s.refresh_interval_seconds == 2 { 1 } else { 0 };
                    if combo_box(ui, "refresh", &mut i, &["1 s", "2 s"], COMBO_W) {
                        s.refresh_interval_seconds = if i == 1 { 2 } else { 1 };
                        changed = true;
                    }
                });
            });
            settings_group(ui, t!("Pesquisa", "Search"), |ui| {
                settings_card(ui, Some(icon::MAGNIFYING_GLASS), t!("Buscar também nas subpastas", "Also search in subfolders"), t!("A caixa de busca varre as subpastas em paralelo.", "The search box scans the subfolders in parallel."), |ui| {
                    if toggle_switch(ui, &mut s.search_subfolders).changed() {
                        sub_changed = true;
                        changed = true;
                    }
                });
            });
            settings_group(ui, t!("Painel esquerdo ao abrir o app", "Left pane when the app opens"), |ui| {
                for (key, label) in sidebar_groups() {
                    settings_card(ui, Some(icon::SQUARES_FOUR), label, t!("Aberto ou fechado ao iniciar.", "Open or closed at startup."), |ui| {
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
            settings_group(ui, t!("Menu das pastas: terminal", "Folder menu: terminal"), |ui| {
                ui.label(caption(t!("Itens mostrados ao clicar com o botão direito em uma pasta. Os comandos cargo só aparecem em pastas com Cargo.toml e rodam no terminal, com a saída ao vivo.", "Items shown when you right-click a folder. The cargo commands only appear in folders with Cargo.toml and run in the terminal, with live output.")));
                ui.add_space(SP_XS);
                for (key, label, command) in TERMINAL_MENU {
                    let label = terminal_menu_label(key, label);
                    let desc = match command {
                        None => t!("Abre o terminal na pasta.", "Opens the terminal in the folder.").to_string(),
                        Some(cmd) => tf!("Executa \"{cmd}\" e deixa o terminal aberto.", "Runs \"{cmd}\" and keeps the terminal open."),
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
            settings_group(ui, t!("Arquivo de configuração", "Configuration file"), |ui| {
                settings_card(ui, Some(icon::FILE_TEXT), t!("Local", "Location"), &tf!("Em uso: {}", "In use: {}", self.ctrl.state.config_path.display()), |ui| {
                    let locs = [ConfigLocation::AppFolder, ConfigLocation::WorkingDir, ConfigLocation::Manual];
                    let mut i = locs.iter().position(|l| *l == s.config_location).unwrap_or(0);
                    if combo_box(ui, "cfg-loc", &mut i, &[ConfigLocation::AppFolder.label(), t!("Pasta corrente", "Working folder"), t!("Pasta informada", "Custom folder")], 220.0) {
                        s.config_location = locs[i];
                        changed = true;
                    }
                });
                if s.config_location == ConfigLocation::Manual {
                    let name = crate::app::settings_store::config_file_name();
                    settings_card(ui, Some(icon::FOLDER), t!("Pasta informada", "Custom folder"), &tf!("O arquivo será {name} dentro dela.", "The file will be {name} inside it."), |ui| {
                        let mut dir = s.config_dir.clone().unwrap_or_default();
                        if text_box(ui, &mut dir, t!("ex.: ~/Configs/GTFiles", "e.g. ~/Configs/GTFiles"), FIELD_W).lost_focus() {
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
                Ok(true) => (false, t!("Vale para as próximas janelas: feche e abra o GT Files. O KDE cuida da posição; o tamanho é guardado pelo próprio app.", "Applies to the next windows: close and reopen GT Files. KDE handles the position; the size is saved by the app itself.").to_string()),
                Ok(false) => (false, t!("A regra foi gravada, mas não consegui avisar o KWin. Ela passa a valer depois de encerrar a sessão e entrar de novo.", "The rule was written, but KWin could not be notified. It takes effect after you log out and back in.").to_string()),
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
        page(ui, t!("Sobre", "About"), |ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((tex, egui::Vec2::splat(64.0))));
                    ui.add_space(SP_M);
                    ui.vertical(|ui| {
                        ui.label(subtitle(build_info::APP_NAME));
                        ui.label(body(tf!("Versão {}", "Version {}", build_info::APP_VERSION)).color(accent().text));
                        ui.label(caption(tf!("Build de {}", "Built on {}", build_info::BUILD_DATE)));
                    });
                });
            });
            ui.add_space(SP_S);
            card(ui, |ui| {
                kv_row(ui, "Interface", &tf!("Rust + egui/eframe, padrão WinUI 3 (kit Fluent {v})", "Rust + egui/eframe, WinUI 3 style (Fluent kit {v})", v = fluent::KIT_VERSION));
                kv_row(ui, t!("Compilador", "Compiler"), build_info::RUSTC_VERSION);
                kv_row(ui, t!("Alvo", "Target"), build_info::BUILD_TARGET);
                kv_row(ui, t!("Perfil", "Profile"), build_info::BUILD_PROFILE);
                kv_row(ui, "CPU", &tf!("{threads} threads lógicas · E/S paralela até {io}", "{threads} logical threads · parallel I/O up to {io}"));
                kv_row(ui, t!("Alocador", "Allocator"), crate::platform::tools::allocator_name());
                kv_row(ui, t!("Configuração", "Configuration"), &self.ctrl.state.config_path.to_string_lossy());
                kv_row(ui, t!("Ícones", "Icons"), "Phosphor Icons (MIT)");
            });
            ui.add_space(SP_S);
            ui.label(caption(t!("A versão e a data são carimbadas automaticamente a cada cargo build --release.", "The version and the date are stamped automatically on every cargo build --release.")));
            ui.with_layout(Layout::left_to_right(Align::Min), |_| {});
        });
    }
}

enum ResultTransfer {
    Copy(PathBuf),
    Path(PathBuf),
    Drag(PathBuf),
}

fn result_list(
    ui: &mut egui::Ui,
    st: &crate::app::state::AppState,
    offset: Option<f32>,
) -> (Option<PathBuf>, Option<PathBuf>, Option<ResultTransfer>) {
    let p = pal();
    let (hl_bg, hl_fg) = highlight_colors();
    let mut nav = None;
    let mut open_file = None;
    let mut transfer = None;
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.style_mut().interaction.selectable_labels = true;
        let mut scroll = egui::ScrollArea::both()
            .id_salt(("search-results", st.load_version))
            .auto_shrink([false, false]);
        if let Some(y) = offset {
            scroll = scroll.vertical_scroll_offset(y);
        }
        scroll.show_rows(ui, RESULT_ROW_H, st.result_rows.len(), |ui, range| {
            let start = range.start;
            for (i, row) in st.result_rows.window(&st.all_items, range).enumerate() {
                // Reserve exactly one step even for blanks, long paths and small fonts.
                let (_, rect) = ui.allocate_space(egui::vec2(0.0, RESULT_ROW_H));
                if matches!(row, ResultRow::Blank) {
                    continue;
                }
                let mut line_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(start + i)
                        .max_rect(rect.with_max_x(ui.max_rect().right()))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                let line_width = {
                    let ui = &mut line_ui;
                    match row {
                        ResultRow::Header(item) => {
                            let full_path = &item.full_path;
                            let match_lines = item
                                .content_matches
                                .as_ref()
                                .map_or(0, |s| s.matching_lines);
                            ui.label(icon_text(I::FILE_TEXT, ICON).color(accent().text));
                            let r = ui.add(
                                egui::Label::new(body_strong(full_path.to_string_lossy()))
                                    .extend()
                                    .selectable(false)
                                    .sense(egui::Sense::click_and_drag()),
                            );
                            if match_lines > 0 {
                                tag(
                                    ui,
                                    &if match_lines == 1 {
                                        t!("1 linha", "1 line").to_owned()
                                    } else {
                                        tf!("{} linhas", "{} lines", format_integer(match_lines))
                                    },
                                    p.caution,
                                );
                            }
                            if r.drag_started_by(egui::PointerButton::Primary) {
                                transfer = Some(ResultTransfer::Drag(full_path.clone()));
                            }
                            if r.double_clicked() {
                                open_file = Some(full_path.clone());
                            }
                            context_menu(&r, |ui| {
                                if menu_item(
                                    ui,
                                    Some(icon::FILE),
                                    t!("Abrir arquivo", "Open file"),
                                    "",
                                )
                                .clicked()
                                {
                                    open_file = Some(full_path.clone());
                                }
                                if menu_item(
                                    ui,
                                    Some(icon::FOLDER_OPEN),
                                    t!("Abrir pasta do arquivo", "Open containing folder"),
                                    "",
                                )
                                .clicked()
                                {
                                    nav = Some(full_path.clone());
                                }
                                if menu_item(ui, Some(icon::COPY), t!("Copiar arquivo", "Copy file"), "").clicked() {
                                    transfer = Some(ResultTransfer::Copy(full_path.clone()));
                                }
                                if menu_item(ui, Some(I::CLIPBOARD_TEXT), t!("Copiar caminho", "Copy path"), "").clicked() {
                                    transfer = Some(ResultTransfer::Path(full_path.clone()));
                                }
                            });
                        }
                        ResultRow::Line(line) => {
                            // A single output buffer per visible line. Never reserve for a
                            // whole source line or all hits in a multi-megabyte record.
                            let mut job = egui::text::LayoutJob {
                                text: String::with_capacity(line.text.len().min(MAX_DISPLAY_BYTES) + 40),
                                sections: Vec::with_capacity(2 + 2 * line.matches.len().min(8)),
                                ..Default::default()
                            };
                            visit_ftf_line_segments(
                                line.line_number,
                                &line.text,
                                &line.matches,
                                |part, highlighted| {
                                    let fmt = egui::TextFormat {
                                        font_id: egui::FontId::monospace(CAPTION),
                                        color: if highlighted { hl_fg } else { p.text_secondary },
                                        background: if highlighted { hl_bg } else { Color32::TRANSPARENT },
                                        ..Default::default()
                                    };
                                    job.append(part, 0., fmt);
                                },
                            );
                            ui.add(egui::Label::new(job).extend());
                        }
                        ResultRow::Blank => unreachable!(),
                    }
                    ui.min_rect().width()
                };
                ui.set_min_width(line_width);
            }
        });
    });
    (nav, open_file, transfer)
}

#[cfg(test)]
mod result_tests {
    use super::*;

    #[test]
    #[ignore]
    fn bench_list() {
        use std::time::{Duration, Instant};
        let mut ctrl = crate::controller::ExplorerController::new();
        ctrl.state.current_path = std::env::var_os("GT_BENCH_SRC").unwrap().into();
        ctrl.state.show_hidden = false;
        ctrl.start_advanced_search(SearchRequest {
            name_query: "*.*".into(),
            contents_query: "no-undo".into(),
            search_subfolders: true,
            content_encoding: ContentEncoding::AutoUtf8OrLatin1,
            ..Default::default()
        })
        .unwrap();
        let start = Instant::now();
        loop {
            let (_, o) = ctrl.poll_events();
            if o.search_finished {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(45));
            std::thread::sleep(Duration::from_millis(3));
        }
        let st = &ctrl.state;
        let result = st.last_search_result.as_ref().unwrap();
        println!(
            "{} files {} lines {} examined, truncated {} errors {} rows {}",
            st.all_items.len(),
            result.matching_lines,
            result.examined_files,
            result.truncated,
            result.errors,
            st.result_rows.len()
        );
        assert!(!st.result_rows.is_empty());
        let ctx = egui::Context::default();
        crate::gui::install_theme(&ctx, crate::settings::ThemeMode::Dark);

        let mut times = vec![];
        #[cfg(target_os = "linux")]
        let mut cpus = Vec::new();
        for i in 0..12 {
            let offset = match i % 4 {
                0 => 0.,
                1 => st.result_rows.len() as f32 * 12.,
                2 => st.result_rows.len() as f32 * 24. - 500.,
                _ => i as f32 * 432.,
            };
            let t = Instant::now();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1500., 480.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    crate::fluent::begin(ui);
                    let _ = result_list(ui, st, Some(offset));
                },
            );
            assert!(out.shapes.len() > 4);
            std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
            // O benchmark mede a CPU, sem um renderizador para aplicar as texturas.
            out.textures_delta.clear();
            if i >= 2 {
                times.push(t.elapsed().as_secs_f64() * 1000.);
                #[cfg(target_os = "linux")]
                // SAFETY: sched_getcpu takes no arguments and accesses no caller memory.
                cpus.push(unsafe { libc::sched_getcpu() });
            }
        }
        #[cfg(target_os = "linux")]
        println!("Logical CPU after each measured frame: {cpus:?}");
        times.sort_by(f64::total_cmp);
        println!("Panel CPU time (ms) {times:?}");
    }
}
