//! Colunas da lista: quais aparecem, em que ordem e largura, e o cabeçalho que muda isso.
use kit_rune::prelude::*;
use kit_rune::rune::{Key, KeyEvent, Mods};
use kit_rune::rune_kit::{MenuEntry, SortDir, Table, TableColumn, TableState, TableStyle};

use super::{HEADER_H, ROW_PAD};
use crate::core::models::SortColumn;
use crate::core::settings::ExplorerSettings;
use crate::gui::app::GtApp;
use crate::gui::menus::{MenuKind, entry};
use crate::gui::pages::Page;

/// Folga de cada lado do conteúdo de uma coluna.
pub(super) const CELL_PAD: f32 = 8.0;
/// O nome fica com o que as outras colunas deixam, e nunca com menos que isto.
const NAME_MIN: f32 = 120.0;
/// Na Pesquisa ele divide a coluna com a contagem de linhas.
const NAME_MIN_SEARCH: f32 = 200.0;
const COLUMN_MIN: f32 = 56.0;
const COLUMN_MAX: f32 = 800.0;
/// Quanto o menu do título alarga ou estreita por vez.
const WIDTH_STEP: f32 = 24.0;

/// As colunas na ordem de fábrica, com o nome que vai no arquivo de configuração.
const COLUMNS: [(&str, SortColumn); 5] = [
    ("name", SortColumn::Name),
    ("location", SortColumn::Location),
    ("modified", SortColumn::Modified),
    ("kind", SortColumn::Extension),
    ("size", SortColumn::Size),
];

pub(super) fn column_of(id: &str) -> SortColumn {
    let found = COLUMNS.iter().find(|(known, _)| *known == id);
    found.map_or(SortColumn::Name, |(_, column)| *column)
}

fn id_of(column: SortColumn) -> &'static str {
    let found = COLUMNS.iter().find(|(_, known)| *known == column);
    found.map_or("name", |(id, _)| id)
}

fn title_of(column: SortColumn) -> &'static str {
    match column {
        SortColumn::Name => t!("Nome", "Name"),
        SortColumn::Location => t!("Local", "Location"),
        SortColumn::Modified => t!("Modificado em", "Date modified"),
        SortColumn::Extension => t!("Tipo", "Type"),
        SortColumn::Size => t!("Tamanho", "Size"),
    }
}

/// A ordem salva, sem nomes desconhecidos ou repetidos e com as colunas que faltarem no fim.
fn full_order(saved: &[String]) -> Vec<String> {
    let mut order: Vec<String> = Vec::with_capacity(COLUMNS.len());
    for id in saved.iter().map(String::as_str).chain(COLUMNS.map(|c| c.0)) {
        if COLUMNS.iter().any(|c| c.0 == id) && !order.iter().any(|known| known == id) {
            order.push(id.to_string());
        }
    }
    order
}

/// O cabeçalho com a ordem salva. As larguras escolhidas ficam nas preferências: aqui só há
/// alguma durante o arrasto de uma divisória.
pub(super) fn saved_table(settings: &ExplorerSettings) -> TableState {
    let mut table = TableState::new();
    table.set_column_order(full_order(&settings.column_order));
    table
}

impl GtApp {
    fn name_min(&self) -> f32 {
        if self.page == Page::Search {
            NAME_MIN_SEARCH
        } else {
            NAME_MIN
        }
    }

    /// As colunas de uma lista de `width` pontos. Fora o nome, cada uma aparece só se a
    /// preferência permitir e couber; a primeira daqui é a última a sair por falta de espaço.
    pub(in crate::gui) fn list_table(&self, width: f32) -> Table<GtApp> {
        let p = &self.ctrl.state.settings;
        let searching = self.page == Page::Search;
        let mut wanted = [
            ("size", 96.0, p.show_column_size),
            ("modified", 150.0, p.show_column_modified && width > 420.0),
            ("kind", 118.0, p.show_column_kind && width > 760.0),
            (
                "location",
                if searching {
                    (width * 0.32).clamp(120.0, 420.0)
                } else {
                    (width * 0.30).clamp(200.0, 420.0)
                },
                searching || (self.listing_results() && width > 900.0),
            ),
        ];
        if searching {
            // Ali é o local que distingue os arquivos: ele é o último a sair.
            wanted.rotate_right(1);
        }
        // Meio ponto de folga para as contas com frações.
        let mut room = width - 2.0 * ROW_PAD - self.name_min() + 0.5;
        let mut shown = Vec::with_capacity(wanted.len());
        for (id, standard, on) in wanted {
            let chosen = p.column_widths.get(id).map(|width| *width as f32);
            let chosen = chosen.filter(|width| (COLUMN_MIN..=COLUMN_MAX).contains(width));
            let wished = chosen.unwrap_or(standard);
            let least = wished.min(standard);
            if on && least <= room {
                room -= least;
                shown.push((id, wished, least));
            }
        }
        for (_, wished, taken) in &mut shown {
            // Uma largura escolhida com mais espaço encolhe, em vez de tirar outra coluna da tela.
            let more = (*wished - *taken).min(room);
            *taken += more;
            room -= more;
        }
        // Durante o arrasto de uma divisória as preferências não mudam, então esta conta também
        // não: só as duas colunas dela mexem. A borda direita da última muda uma sozinha.
        let alone = match self.list.table.resizing_columns() {
            Some((id, None)) => id,
            _ => "",
        };
        let mut name = TableColumn::new("name", title_of(SortColumn::Name)).min(self.name_min());
        if alone == "name"
            && let Some(width) = self.list.table.laid_out_width("name")
        {
            // A largura do nome é a que sobra: a borda dele não tem o que mudar.
            name = name.min(width).max(width);
        }
        let mut table = Table::new(
            |s: &GtApp| &s.list.table,
            |s: &mut GtApp| &mut s.list.table,
            |_| 0,
            |_, _| "".into(),
        )
        .column(name.sortable());
        for (id, _, taken) in shown {
            let column = TableColumn::new(id, title_of(column_of(id)))
                .width(taken)
                .min(COLUMN_MIN)
                .max(if alone == id {
                    taken + room
                } else {
                    COLUMN_MAX
                })
                .sortable();
            table = table.column(if id == "size" {
                // Como os valores da coluna.
                column.align(Align::End)
            } else {
                column
            });
        }
        table
    }

    /// Clicar no título ordena; arrastá-lo muda a coluna de lugar; arrastar a divisória muda a
    /// largura, e dois cliques nela voltam todas ao padrão.
    pub(in crate::gui) fn list_header(
        &self,
        k: &Kit,
        table: Table<GtApp>,
        sort: fn(&mut GtApp, SortColumn),
    ) -> El {
        let shown: Vec<String> = table
            .visible_columns(self)
            .iter()
            .map(|column| column.id().to_string())
            .collect();
        let look = TableStyle {
            header_height: HEADER_H,
            cell_pad: CELL_PAD,
            rule: k.c.border_base,
            ..kit_rune::theme::table_style(k)
        };
        let [moved, resized, menu, reached] = [(); 4].map(|()| shown.clone());
        let header = table
            .style(look)
            .header_cell(move |s, id, k| Some(s.column_title(k, column_of(id), look)))
            .on_sort(move |s, id, _, tx| {
                sort(s, column_of(id));
                s.focus_list(tx);
            })
            .on_reorder(move |s, from, to, tx| {
                s.move_column(&moved, from, to);
                s.focus_list(tx);
            })
            .on_column_resize_end(move |s, _, tx| {
                s.keep_widths(&resized);
                s.focus_list(tx);
            })
            .on_column_fit(|s, _, _| {
                s.ctrl.state.settings.column_widths.clear();
                s.keep_widths(&[]);
            })
            .on_header_secondary_press(move |s, id, at, tx| {
                if let Some(place) = menu.iter().position(|known| known == id) {
                    s.focus_list(tx);
                    let shown = menu.clone();
                    s.open_menu(MenuKind::Column { shown, place }, at);
                }
            })
            .header(self, k);
        // Uma parada só do Tab, com a tecla Menu para as ações do título marcado.
        el().key("columns")
            .w_full()
            .px(ROW_PAD)
            .role("toolbar")
            .label(t!("Colunas", "Columns"))
            .focusable(true)
            .keyboard_focus_only()
            .no_focus_ring()
            .active_descendant(id_of(self.list.heading))
            .on_key(move |s: &mut GtApp, ev, _| s.heading_key(ev, &reached, sort))
            .child(header)
    }

    fn column_title(&self, k: &Kit, column: SortColumn, look: TableStyle) -> El {
        let title = title_of(column);
        let sorted = self.list.table.sort().map(|(id, _)| column_of(id)) == Some(column);
        let title = text(title)
            .key("title")
            .font(look.header_font)
            .color(if sorted { look.text } else { look.header_text })
            .truncate()
            .help_when_truncated(title);
        if self.list.heading == column {
            title
                .focus_ring_for("columns", 2.0, 2.0, k.c.border_focus)
                .focus_ring_radius(4.0)
        } else {
            title
        }
    }

    /// As setas passam de um título ao outro, e Enter ordena por ele.
    fn heading_key(
        &mut self,
        ev: &KeyEvent,
        shown: &[String],
        sort: fn(&mut GtApp, SortColumn),
    ) -> bool {
        if ev.mods != Mods::NONE {
            return false;
        }
        let at = shown.iter().position(|id| *id == id_of(self.list.heading));
        let to = match (&ev.key, at) {
            (Key::Left, Some(at)) => at.saturating_sub(1),
            (Key::Right, Some(at)) => (at + 1).min(shown.len() - 1),
            (Key::Left | Key::Right, None) => 0,
            (Key::Enter, Some(_)) => {
                sort(self, self.list.heading);
                return true;
            }
            _ => return false,
        };
        self.list.heading = column_of(&shown[to]);
        true
    }

    /// Um clique no cabeçalho tira o foco da lista, e sem ele as setas não andam nela.
    fn focus_list(&self, tx: &mut Tx) {
        if !tx.by_keys() {
            let searching = self.page == Page::Search;
            tx.focus(if searching { "results-list" } else { "list" }, false);
        }
    }

    /// O mesmo que se faz arrastando, pelo botão direito ou pelo teclado.
    pub(in crate::gui) fn column_entries(&self, shown: &[String], place: usize) -> Vec<MenuEntry> {
        let step = |glyph, label, to: Option<usize>| {
            let shown = shown.to_vec();
            entry(Some(glyph), label, "", to.is_some(), move |s, _| {
                if let Some(to) = to {
                    s.move_column(&shown, place, to);
                }
            })
        };
        let resize = |label, by: f32| {
            let shown = shown.to_vec();
            let width = self.stepped_width(&shown[place], by);
            entry(None, label, "", width.is_some(), move |s, _| {
                if let Some(width) = width {
                    s.list.table.set_column_width(&shown[place], width);
                    s.keep_widths(&shown);
                }
            })
        };
        vec![
            step(
                &icon::ARROW_LEFT,
                t!("Mover para a esquerda", "Move left"),
                place.checked_sub(1),
            ),
            step(
                &icon::ARROW_RIGHT,
                t!("Mover para a direita", "Move right"),
                Some(place + 1).filter(|to| *to < shown.len()),
            ),
            MenuEntry::Separator,
            resize(t!("Alargar", "Widen"), WIDTH_STEP),
            resize(t!("Estreitar", "Narrow"), -WIDTH_STEP),
        ]
    }

    /// A largura da coluna `id` mudada em `by`, se houver espaço. A do nome é a que sobra.
    fn stepped_width(&self, id: &str, by: f32) -> Option<f32> {
        let table = &self.list.table;
        let width = (table.laid_out_width(id)? + by).clamp(COLUMN_MIN, COLUMN_MAX);
        let fits = table.laid_out_width("name")? - by >= self.name_min();
        (id != "name" && fits && width != table.laid_out_width(id)?).then_some(width)
    }

    /// Leva a coluna `from` das que estão à vista para o lugar da `to`. As outras, também as que
    /// não aparecem agora, ficam na ordem em que estavam.
    fn move_column(&mut self, shown: &[String], from: usize, to: usize) {
        let settings = &mut self.ctrl.state.settings;
        let mut order = full_order(&settings.column_order);
        if from != to {
            order.retain(|id| *id != shown[from]);
            let beside = order.iter().position(|id| *id == shown[to]);
            let at = beside.map_or(order.len(), |at| at + usize::from(to > from));
            order.insert(at, shown[from].clone());
        }
        self.list.table.set_column_order(order.clone());
        settings.column_order = order;
        self.ctrl.state.save_settings();
    }

    /// Guarda as larguras que estão na tela: a das colunas que mudaram e a das já escolhidas, que
    /// podem estar encolhidas por falta de espaço. A do nome não, que é a que sobra.
    fn keep_widths(&mut self, shown: &[String]) {
        let table = &mut self.list.table;
        let kept = &mut self.ctrl.state.settings.column_widths;
        for id in shown.iter().filter(|id| *id != "name") {
            let chosen = kept.contains_key(id);
            let laid_out = table.laid_out_width(id).filter(|_| chosen);
            if let Some(width) = table.column_width(id).or(laid_out) {
                // Para baixo, para a soma continuar cabendo na lista.
                kept.insert(id.clone(), (width + 0.01) as u32);
            }
        }
        for (id, _) in COLUMNS {
            table.reset_column_width(id);
        }
        self.ctrl.state.save_settings();
    }

    /// A seta do cabeçalho segue a ordem da lista na tela. Devolve `true` se mudou.
    pub(super) fn sync_sort_mark(&mut self) -> bool {
        let tab = self.ctrl.state.active_tab();
        let (column, ascending) = if self.page == Page::Search {
            self.ctrl.state.result_order
        } else {
            (tab.sort_column, tab.sort_ascending)
        };
        let dir = if ascending {
            SortDir::Ascending
        } else {
            SortDir::Descending
        };
        let mark = (id_of(column), dir);
        let changed = self.list.table.sort() != Some(mark);
        if changed {
            self.list.table.set_sort(mark.0, mark.1);
        }
        changed
    }
}
