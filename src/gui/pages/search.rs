//! Pesquisa avançada, critérios e lista virtualizada dos resultados.
use std::path::PathBuf;

use eframe::egui::{self, Align, Color32, Layout};

use super::{FIELD_W, Page};
use crate::core::models::{format_elapsed_precise, format_integer};
use crate::core::search_query::{
    ContentEncoding, ContentSearchMode, DateRange, FileNameSearchMode, SearchRequest,
};
use crate::core::search_results::{MAX_DISPLAY_BYTES, ResultRow, visit_ftf_line_segments};
use crate::fluent::icon as I;
use crate::fluent::*;
use crate::gui::app::GtApp;
use crate::gui::desktop::DialogPurpose;

const MODE_W: f32 = 220.0;
const DATE_W: f32 = 128.0;
const RESULT_ROW_H: f32 = 24.0;

pub struct AdvancedSearchForm {
    pub name: String,
    pub name_mode: FileNameSearchMode,
    pub contents: String,
    pub contents_mode: ContentSearchMode,
    pub encoding: ContentEncoding,
    pub workers: usize,
    pub match_case: bool,
    pub whole_word: bool,
    pub subfolders: bool,
    pub hidden: bool,
    pub documents: bool,
    pub use_index: bool,
    pub dates: [String; 6],
    pub error: Option<String>,
}

impl Default for AdvancedSearchForm {
    fn default() -> Self {
        let d = SearchRequest::default();
        Self {
            name: String::new(),
            name_mode: FileNameSearchMode::Wildcards,
            contents: String::new(),
            contents_mode: ContentSearchMode::Literal,
            encoding: ContentEncoding::AutoUtf8OrLatin1,
            workers: d.content_workers,
            match_case: false,
            whole_word: false,
            subfolders: true,
            hidden: false,
            documents: false,
            use_index: false,
            dates: Default::default(),
            error: None,
        }
    }
}

fn parse_date(raw: &str, label: &str) -> Result<Option<jiff::civil::Date>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    jiff::civil::Date::strptime("%d/%m/%Y", raw)
        .or_else(|_| jiff::civil::Date::strptime("%Y-%m-%d", raw))
        .map(Some)
        .map_err(|_| {
            tf!(
                "Data {label} inválida: \"{raw}\". Use dd/mm/aaaa (ex.: 31/12/2025).",
                "Invalid {label} date: \"{raw}\". Use dd/mm/yyyy (e.g. 31/12/2025)."
            )
        })
}

impl AdvancedSearchForm {
    pub(crate) fn to_request(&self) -> Result<SearchRequest, String> {
        let range = |a: usize, la: &str, lb: &str| -> Result<DateRange, String> {
            Ok(DateRange::new(
                parse_date(&self.dates[a], la)?,
                parse_date(&self.dates[a + 1], lb)?,
            ))
        };
        let modified = range(
            0,
            t!("de modificação (de)", "modified (from)"),
            t!("de modificação (até)", "modified (to)"),
        )?;
        let created = range(
            2,
            t!("de criação (de)", "created (from)"),
            t!("de criação (até)", "created (to)"),
        )?;
        let accessed = range(
            4,
            t!("de acesso (de)", "accessed (from)"),
            t!("de acesso (até)", "accessed (to)"),
        )?;
        Ok(SearchRequest {
            name_query: self.name.clone(),
            name_mode: self.name_mode,
            contents_query: self.contents.clone(),
            contents_mode: self.contents_mode,
            content_encoding: self.encoding,
            content_workers: self.workers,
            match_case: self.match_case,
            whole_word: self.whole_word,
            search_subfolders: self.subfolders,
            show_hidden: self.hidden,
            search_documents: self.documents,
            use_index: self.use_index,
            modified: modified
                .validate(t!("de modificação", "modified"))
                .map_err(|e| e.0)?,
            created: created
                .validate(t!("de criação", "created"))
                .map_err(|e| e.0)?,
            last_accessed: accessed
                .validate(t!("de acesso", "accessed"))
                .map_err(|e| e.0)?,
        })
    }
}

impl GtApp {
    pub fn search_page(&mut self, ui: &mut egui::Ui) {
        page_fixed(ui, t!("Pesquisa", "Search"), |ui| {
            let mut start: Option<SearchRequest> = None;
            // O TextEdit devolve o foco ao processar Enter. Capture antes e
            // limite o atalho aos critérios, evitando os botões e os resultados.
            let enter = self.modal.is_none()
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input(|i| {
                    i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Key {
                                key: egui::Key::Enter,
                                pressed: true,
                                repeat: false,
                                ..
                            }
                        )
                    })
                });
            let focused = if enter {
                ui.memory(|m| m.focused())
                    .and_then(|id| ui.ctx().read_response(id))
            } else {
                None
            };
            let cur = self.ctrl.state.active_tab().current_path.clone();
            ui.label(caption(tf!("Em {}", "In {}", cur.display())));
            ui.add_space(SP_S);
            card(ui, |ui| {
                let f = &mut self.adv_search;
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(body(t!("Nome", "Name")));
                        text_box(
                            ui,
                            &mut f.name,
                            t!(
                                "*.rs; *.toml · relatorio AND 2025",
                                "*.rs; *.toml · report AND 2025"
                            ),
                            FIELD_W,
                        );
                    });
                    ui.vertical(|ui| {
                        ui.label(body(t!("Modo do nome", "Name mode")));
                        let modes = [
                            FileNameSearchMode::Wildcards,
                            FileNameSearchMode::Boolean,
                            FileNameSearchMode::RegularExpression,
                        ];
                        let mut i = modes.iter().position(|m| *m == f.name_mode).unwrap_or(0);
                        if combo_box(
                            ui,
                            "name-mode",
                            &mut i,
                            &[
                                t!("Curingas (* ? ; ,)", "Wildcards (* ? ; ,)"),
                                t!("Booleano (AND OR NOT)", "Boolean (AND OR NOT)"),
                                t!("Expressão regular", "Regular expression"),
                            ],
                            MODE_W,
                        ) {
                            f.name_mode = modes[i];
                        }
                    });
                });
                ui.add_space(SP_S);
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(body(t!("Conteúdo", "Content")));
                        text_box(
                            ui,
                            &mut f.contents,
                            t!(
                                "Texto a procurar dentro dos arquivos",
                                "Text to look for inside the files"
                            ),
                            FIELD_W,
                        );
                    });
                    ui.vertical(|ui| {
                        ui.label(body(t!("Modo do conteúdo", "Content mode")));
                        let modes = [
                            ContentSearchMode::Literal,
                            ContentSearchMode::Boolean,
                            ContentSearchMode::RegularExpression,
                        ];
                        let mut i = modes
                            .iter()
                            .position(|m| *m == f.contents_mode)
                            .unwrap_or(0);
                        if combo_box(
                            ui,
                            "content-mode",
                            &mut i,
                            &[
                                "Literal (SIMD)",
                                t!("Booleano", "Boolean"),
                                t!("Regex linear (anti-ReDoS)", "Linear regex (anti-ReDoS)"),
                            ],
                            MODE_W,
                        ) {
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
                        let labels = [
                            t!("Automático", "Automatic"),
                            "Auto (UTF-8 → ISO-8859-1)",
                            "UTF-8",
                            "ISO-8859-1",
                            "Windows-1252",
                            "IBM850 (DOS)",
                        ];
                        if combo_box(ui, "enc", &mut i, &labels, MODE_W) {
                            f.encoding = encs[i];
                        }
                    });
                });
                ui.add_space(SP_S);
                ui.horizontal_wrapped(|ui| {
                    checkbox(ui, &mut f.subfolders, t!("Subpastas", "Subfolders"));
                    checkbox(
                        ui,
                        &mut f.match_case,
                        t!("Diferenciar maiúsculas", "Match case"),
                    );
                    checkbox(ui, &mut f.whole_word, t!("Palavra inteira", "Whole word"));
                    checkbox(ui, &mut f.hidden, t!("Ocultos", "Hidden files"));
                    checkbox(ui, &mut f.documents, "DOCX/XLSX/PPTX/PDF");
                    #[cfg(target_os = "linux")]
                    checkbox(
                        ui,
                        &mut f.use_index,
                        t!("Índice local (texto literal)", "Local index (literal text)"),
                    );
                });
                ui.add_space(SP_S);
                expander(
                    ui,
                    "search-advanced",
                    t!("Datas e threads", "Dates and threads"),
                    false,
                    |ui| {
                        for (i, label) in [
                            t!("Modificado", "Modified"),
                            t!("Criado", "Created"),
                            t!("Acessado", "Accessed"),
                        ]
                        .iter()
                        .enumerate()
                        {
                            ui.horizontal_wrapped(|ui| {
                                ui.add_sized([96.0, CONTROL_H], egui::Label::new(body(*label)));
                                ui.label(caption(t!("de", "from")));
                                text_box(
                                    ui,
                                    &mut f.dates[i * 2],
                                    t!("dd/mm/aaaa", "dd/mm/yyyy"),
                                    DATE_W,
                                );
                                ui.label(caption(t!("até", "to")));
                                text_box(
                                    ui,
                                    &mut f.dates[i * 2 + 1],
                                    t!("dd/mm/aaaa", "dd/mm/yyyy"),
                                    DATE_W,
                                );
                            });
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized([96.0, CONTROL_H], egui::Label::new(body("Threads")));
                            let mut w = f.workers as f32;
                            if slider(
                                ui,
                                &mut w,
                                1.0..=crate::core::parallel::MAX_PARALLEL as f32,
                                220.0,
                            )
                            .changed()
                            {
                                f.workers = w.round() as usize;
                            }
                            ui.label(body(tf!(
                                "{} threads de leitura",
                                "{} reader threads",
                                f.workers
                            )));
                        });
                    },
                );
                let submit = focused.is_some_and(|field| {
                    field.layer_id == ui.layer_id() && ui.min_rect().contains(field.rect.center())
                });
                ui.add_space(SP_M);
                ui.horizontal_wrapped(|ui| {
                    if button(
                        ui,
                        BtnKind::Accent,
                        Some(icon::MAGNIFYING_GLASS),
                        t!("Pesquisar", "Search"),
                    )
                    .clicked()
                        || submit
                    {
                        match f.to_request() {
                            Ok(req) if req.has_criteria() => start = Some(req),
                            Ok(_) => {
                                f.error = Some(
                                    t!(
                                        "Informe um nome, um conteúdo ou uma data.",
                                        "Enter a name, a content or a date."
                                    )
                                    .into(),
                                )
                            }
                            Err(e) => f.error = Some(e),
                        }
                    }
                    if button(ui, BtnKind::Standard, Some(I::BROOM), t!("Limpar", "Clear"))
                        .clicked()
                    {
                        *f = AdvancedSearchForm::default();
                    }
                });
            });
            if let Some(e) = self.adv_search.error.clone()
                && info_bar(
                    ui,
                    Severity::Error,
                    t!("Pesquisa inválida", "Invalid search"),
                    &e,
                    true,
                )
            {
                self.adv_search.error = None;
            }
            if let Some(req) = start {
                self.adv_search.error = None;
                match self.ctrl.start_advanced_search(req) {
                    Ok(()) => {
                        self.search_input = self.ctrl.state.active_tab().search_text.clone();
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
            (
                st.is_searching,
                st.active_tab().active_search_request.is_some(),
                st.visible.is_empty(),
            )
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(body_strong(t!("Resultados", "Results")));
            // Antes da primeira pesquisa o status ainda é o da pasta aberta no Explorador.
            if has_req {
                ui.label(caption(&self.ctrl.state.status));
            }
        });
        if searching {
            if let Some(pr) = &self.ctrl.state.search_progress {
                ui.label(caption(tf!(
                    "{} examinados · {} encontrados · {} binários ignorados · {}",
                    "{} examined · {} found · {} binary files skipped · {}",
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
            ui.label(body(t!(
                "Preencha os critérios acima e clique em Pesquisar.",
                "Fill in the criteria above and click Search."
            )));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if enabled_if(ui, !empty, |ui| {
                button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::EXPORT),
                    t!("Exportar com linhas…", "Export with lines…"),
                )
            })
            .clicked()
            {
                let s = self
                    .ctrl
                    .state
                    .active_tab()
                    .current_path
                    .join(t!("Resultado_pesquisa.txt", "Search_results.txt"));
                self.dialogs.save_file(
                    ui.ctx(),
                    t!("Exportar resultados", "Export results"),
                    &s,
                    DialogPurpose::ExportResults {
                        include_lines: true,
                    },
                );
            }
            if enabled_if(ui, !empty, |ui| {
                button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::EXPORT),
                    t!("Exportar caminhos…", "Export paths…"),
                )
            })
            .clicked()
            {
                let s = self
                    .ctrl
                    .state
                    .active_tab()
                    .current_path
                    .join(t!("Arquivos_encontrados.txt", "Files_found.txt"));
                self.dialogs.save_file(
                    ui.ctx(),
                    t!("Exportar lista de arquivos", "Export file list"),
                    &s,
                    DialogPurpose::ExportResults {
                        include_lines: false,
                    },
                );
            }
            if button(
                ui,
                BtnKind::Standard,
                Some(icon::FOLDER_OPEN),
                t!("Mostrar no Explorador", "Show in Explorer"),
            )
            .clicked()
            {
                self.page = Page::Explorer;
            }
            if button(
                ui,
                BtnKind::Subtle,
                Some(icon::X),
                t!("Sair da pesquisa", "Exit search"),
            )
            .clicked()
            {
                self.exit_search();
            }
        });
        ui.add_space(SP_S);
        let st = &self.ctrl.state;
        if st.result_rows.is_empty() {
            ui.label(body(if searching {
                t!("Pesquisando…", "Searching…")
            } else {
                t!("Nenhum resultado.", "No results.")
            }));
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
                                if menu_item(
                                    ui,
                                    Some(icon::COPY),
                                    t!("Copiar arquivo", "Copy file"),
                                    "",
                                )
                                .clicked()
                                {
                                    transfer = Some(ResultTransfer::Copy(full_path.clone()));
                                }
                                if menu_item(
                                    ui,
                                    Some(I::CLIPBOARD_TEXT),
                                    t!("Copiar caminho", "Copy path"),
                                    "",
                                )
                                .clicked()
                                {
                                    transfer = Some(ResultTransfer::Path(full_path.clone()));
                                }
                            });
                        }
                        ResultRow::Line(line) => {
                            // A single output buffer per visible line. Never reserve for a
                            // whole source line or all hits in a multi-megabyte record.
                            let mut job = egui::text::LayoutJob {
                                text: String::with_capacity(
                                    line.text.len().min(MAX_DISPLAY_BYTES) + 40,
                                ),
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
                                        background: if highlighted {
                                            hl_bg
                                        } else {
                                            Color32::TRANSPARENT
                                        },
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
        let mut ctrl = crate::app::controller::ExplorerController::new();
        ctrl.state.active_tab_mut().current_path = std::env::var_os("GT_BENCH_SRC").unwrap().into();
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
        crate::gui::install_theme(&ctx, crate::core::settings::ThemeMode::Dark);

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
