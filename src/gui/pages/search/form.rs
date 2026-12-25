//! Cartão de critérios da pesquisa avançada.
use eframe::egui;

use super::AdvancedSearchForm;
use crate::core::search_query::{
    ContentEncoding, ContentSearchMode, FileNameSearchMode, SearchRequest,
};
use crate::fluent::{icon as I, *};
use crate::gui::controls::choice;
use crate::gui::pages::FIELD_W;

const MODE_W: f32 = 220.0;
const DATE_W: f32 = 128.0;

impl AdvancedSearchForm {
    /// Critérios e botões. Devolve a pesquisa pedida pelo botão ou por Enter em um dos campos
    /// (`entered`), se os critérios forem válidos.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        entered: Option<egui::Response>,
    ) -> Option<SearchRequest> {
        ui.horizontal_wrapped(|ui| self.name_fields(ui));
        ui.add_space(SP_S);
        ui.horizontal_wrapped(|ui| self.content_fields(ui));
        ui.add_space(SP_S);
        ui.horizontal_wrapped(|ui| self.options(ui));
        ui.add_space(SP_S);
        expander(
            ui,
            "search-advanced",
            t!("Datas e threads", "Dates and threads"),
            false,
            |ui| self.dates_and_threads(ui),
        );
        // O atalho vale só para os critérios, não para os botões e os resultados.
        let submit = entered.is_some_and(|field| {
            field.layer_id == ui.layer_id() && ui.min_rect().contains(field.rect.center())
        });
        ui.add_space(SP_M);
        ui.horizontal_wrapped(|ui| self.buttons(ui, submit)).inner
    }

    fn name_fields(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.label(body(t!("Nome", "Name")));
            let hint = t!(
                "*.rs; *.toml · relatorio AND 2025",
                "*.rs; *.toml · report AND 2025"
            );
            text_box(ui, &mut self.name, hint, FIELD_W);
        });
        ui.vertical(|ui| {
            ui.label(body(t!("Modo do nome", "Name mode")));
            let modes = [
                (
                    FileNameSearchMode::Wildcards,
                    t!("Curingas (* ? ; ,)", "Wildcards (* ? ; ,)"),
                ),
                (
                    FileNameSearchMode::Boolean,
                    t!("Booleano (AND OR NOT)", "Boolean (AND OR NOT)"),
                ),
                (
                    FileNameSearchMode::RegularExpression,
                    t!("Expressão regular", "Regular expression"),
                ),
            ];
            choice(ui, "name-mode", &mut self.name_mode, &modes, MODE_W);
        });
    }

    fn content_fields(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.label(body(t!("Conteúdo", "Content")));
            let hint = t!(
                "Texto a procurar dentro dos arquivos",
                "Text to look for inside the files"
            );
            text_box(ui, &mut self.contents, hint, FIELD_W);
        });
        ui.vertical(|ui| {
            ui.label(body(t!("Modo do conteúdo", "Content mode")));
            let modes = [
                (ContentSearchMode::Literal, "Literal (SIMD)"),
                (ContentSearchMode::Boolean, t!("Booleano", "Boolean")),
                (
                    ContentSearchMode::RegularExpression,
                    t!("Regex linear (anti-ReDoS)", "Linear regex (anti-ReDoS)"),
                ),
            ];
            choice(ui, "content-mode", &mut self.contents_mode, &modes, MODE_W);
        });
        ui.vertical(|ui| {
            ui.label(body(t!("Codificação", "Encoding")));
            let encodings = [
                (ContentEncoding::Automatic, t!("Automático", "Automatic")),
                (
                    ContentEncoding::AutoUtf8OrLatin1,
                    "Auto (UTF-8 → ISO-8859-1)",
                ),
                (ContentEncoding::Utf8, "UTF-8"),
                (ContentEncoding::Iso88591, "ISO-8859-1"),
                (ContentEncoding::Windows1252, "Windows-1252"),
                (ContentEncoding::Ibm850, "IBM850 (DOS)"),
            ];
            choice(ui, "enc", &mut self.encoding, &encodings, MODE_W);
        });
    }

    fn options(&mut self, ui: &mut egui::Ui) {
        checkbox(ui, &mut self.subfolders, t!("Subpastas", "Subfolders"));
        checkbox(
            ui,
            &mut self.match_case,
            t!("Diferenciar maiúsculas", "Match case"),
        );
        checkbox(
            ui,
            &mut self.whole_word,
            t!("Palavra inteira", "Whole word"),
        );
        checkbox(ui, &mut self.hidden, t!("Ocultos", "Hidden files"));
        checkbox(ui, &mut self.documents, "DOCX/XLSX/PPTX/PDF");
        #[cfg(target_os = "linux")]
        checkbox(
            ui,
            &mut self.use_index,
            t!("Índice local (texto literal)", "Local index (literal text)"),
        );
    }

    fn dates_and_threads(&mut self, ui: &mut egui::Ui) {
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
                    &mut self.dates[i * 2],
                    t!("dd/mm/aaaa", "dd/mm/yyyy"),
                    DATE_W,
                );
                ui.label(caption(t!("até", "to")));
                text_box(
                    ui,
                    &mut self.dates[i * 2 + 1],
                    t!("dd/mm/aaaa", "dd/mm/yyyy"),
                    DATE_W,
                );
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([96.0, CONTROL_H], egui::Label::new(body("Threads")));
            let mut w = self.workers as f32;
            if slider(
                ui,
                &mut w,
                1.0..=crate::core::parallel::MAX_PARALLEL as f32,
                220.0,
            )
            .changed()
            {
                self.workers = w.round() as usize;
            }
            ui.label(body(tf!(
                "{} threads de leitura",
                "{} reader threads",
                self.workers
            )));
        });
    }

    fn buttons(&mut self, ui: &mut egui::Ui, submit: bool) -> Option<SearchRequest> {
        let mut request = None;
        if button(
            ui,
            BtnKind::Accent,
            Some(icon::MAGNIFYING_GLASS),
            t!("Pesquisar", "Search"),
        )
        .clicked()
            || submit
        {
            match self.to_request() {
                Ok(req) if req.has_criteria() => request = Some(req),
                Ok(_) => {
                    self.error = Some(
                        t!(
                            "Informe um nome, um conteúdo ou uma data.",
                            "Enter a name, a content or a date."
                        )
                        .into(),
                    )
                }
                Err(e) => self.error = Some(e),
            }
        }
        if button(ui, BtnKind::Standard, Some(I::BROOM), t!("Limpar", "Clear")).clicked() {
            *self = AdvancedSearchForm::default();
        }
        request
    }
}
