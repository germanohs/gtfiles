//! Resultados da pesquisa: situação, exportação e lista virtualizada.
use eframe::egui::{self, Align, Color32, Layout};
use std::path::PathBuf;

use crate::app::state::AppState;
use crate::core::models::{ContentMatchLine, ExplorerItem, format_elapsed_precise, format_integer};
use crate::core::search_results::{MAX_DISPLAY_BYTES, ResultRow, visit_ftf_line_segments};
use crate::fluent::{icon as I, *};
use crate::gui::app::GtApp;
use crate::gui::controls::menu_choice;
use crate::gui::desktop::DialogPurpose;
use crate::gui::pages::Page;

const RESULT_ROW_H: f32 = 24.0;

/// O que foi pedido sobre um arquivo encontrado.
enum ResultAction {
    Open(PathBuf),
    OpenFolder(PathBuf),
    Copy(PathBuf),
    CopyPath(PathBuf),
    Drag(PathBuf),
}

impl GtApp {
    pub(super) fn search_results(&mut self, ui: &mut egui::Ui) {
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
        ui.horizontal_wrapped(|ui| self.result_buttons(ui, empty));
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
        if let Some(action) = result_list(ui, st, None) {
            self.apply_result_action(ui.ctx(), action);
        }
    }

    fn result_buttons(&mut self, ui: &mut egui::Ui, empty: bool) {
        let exports = [
            (
                t!("Exportar com linhas…", "Export with lines…"),
                t!("Exportar resultados", "Export results"),
                t!("Resultado_pesquisa.txt", "Search_results.txt"),
                true,
            ),
            (
                t!("Exportar caminhos…", "Export paths…"),
                t!("Exportar lista de arquivos", "Export file list"),
                t!("Arquivos_encontrados.txt", "Files_found.txt"),
                false,
            ),
        ];
        for (label, title, file, include_lines) in exports {
            if enabled_if(ui, !empty, |ui| {
                button(ui, BtnKind::Standard, Some(icon::EXPORT), label)
            })
            .clicked()
            {
                let suggested = self.ctrl.state.active_tab().current_path.join(file);
                let purpose = DialogPurpose::ExportResults { include_lines };
                self.dialogs.save_file(ui.ctx(), title, &suggested, purpose);
            }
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
    }

    fn apply_result_action(&mut self, ctx: &egui::Context, action: ResultAction) {
        match action {
            ResultAction::Open(file) => {
                let _ = crate::platform::desktop::open_with_default_app(&file);
            }
            ResultAction::OpenFolder(file) => {
                if let Some(dir) = file.parent() {
                    // Abre a pasta já com o arquivo selecionado e visível.
                    self.page = Page::Explorer;
                    if self.navigate(dir.to_path_buf()) {
                        self.reselect = vec![file];
                    }
                }
            }
            ResultAction::Copy(path) => self.put_paths_on_clipboard(vec![path], false),
            ResultAction::CopyPath(path) => self.copy_path_text(ctx, &[path]),
            ResultAction::Drag(path) => self.begin_path_drag(vec![path]),
        }
    }
}

fn result_list(ui: &mut egui::Ui, st: &AppState, offset: Option<f32>) -> Option<ResultAction> {
    let mut action = None;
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
                match row {
                    ResultRow::Header(item) => header_row(&mut line_ui, item, &mut action),
                    ResultRow::Line(line) => match_line(&mut line_ui, line),
                    ResultRow::Blank => unreachable!(),
                }
                ui.set_min_width(line_ui.min_rect().width());
            }
        });
    });
    action
}

/// Caminho do arquivo encontrado, com a contagem de linhas e o menu de contexto.
fn header_row(ui: &mut egui::Ui, item: &ExplorerItem, action: &mut Option<ResultAction>) {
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
            pal().caution,
        );
    }
    if r.drag_started_by(egui::PointerButton::Primary) {
        *action = Some(ResultAction::Drag(full_path.clone()));
    }
    if r.double_clicked() {
        *action = Some(ResultAction::Open(full_path.clone()));
    }
    context_menu(&r, |ui| {
        let label = t!("Abrir arquivo", "Open file");
        if menu_choice(ui, Some(icon::FILE), label, "") {
            *action = Some(ResultAction::Open(full_path.clone()));
        }
        let label = t!("Abrir pasta do arquivo", "Open containing folder");
        if menu_choice(ui, Some(icon::FOLDER_OPEN), label, "") {
            *action = Some(ResultAction::OpenFolder(full_path.clone()));
        }
        let label = t!("Copiar arquivo", "Copy file");
        if menu_choice(ui, Some(icon::COPY), label, "") {
            *action = Some(ResultAction::Copy(full_path.clone()));
        }
        let label = t!("Copiar caminho", "Copy path");
        if menu_choice(ui, Some(I::CLIPBOARD_TEXT), label, "") {
            *action = Some(ResultAction::CopyPath(full_path.clone()));
        }
    });
}

/// Uma linha com ocorrências, com os trechos encontrados em destaque.
fn match_line(ui: &mut egui::Ui, line: &ContentMatchLine) {
    let p = pal();
    let (hl_bg, hl_fg) = highlight_colors();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::search_query::{ContentEncoding, SearchRequest};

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
