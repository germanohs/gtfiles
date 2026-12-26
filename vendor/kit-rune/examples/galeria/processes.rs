//! Tabela com 20 mil linhas: busca, filtro, ordenação, seleção, menu do botão direito e
//! confirmação antes de encerrar.

use std::cmp::Ordering;

use kit_rune::prelude::*;
use kit_rune::rune::PointerPress;
use kit_rune::rune_kit::{
    Cell, MenuItem, SortDir, StateColors, Table, TableColumn, TableState, context_menu,
};

use crate::Gallery;

const NAMES: [&str; 12] = [
    "firefox",
    "code",
    "cargo",
    "rustc",
    "kwin_wayland",
    "plasmashell",
    "postgres",
    "node",
    "docker",
    "pipewire",
    "sshd",
    "systemd",
];

#[derive(Clone, Copy, PartialEq)]
enum State {
    Active,
    Waiting,
    Stopped,
}

/// Os filtros, na ordem dos botões.
const FILTERS: [Option<State>; 4] = [
    None,
    Some(State::Active),
    Some(State::Waiting),
    Some(State::Stopped),
];

impl State {
    fn chip(self, k: &Kit) -> (StateColors, &'static str) {
        match self {
            State::Active => (k.c.success, "Ativo"),
            State::Waiting => (k.c.warning, "Em espera"),
            State::Stopped => (k.c.danger, "Parado"),
        }
    }
}

pub struct Process {
    pub pid: String,
    name: String,
    state: State,
    pub cpu: f32,
    memory: u32,
}

pub struct Processes {
    pub all: Vec<Process>,
    /// As linhas visíveis, já filtradas e ordenadas: a tela só lê esta lista.
    pub rows: Vec<usize>,
    table: TableState,
    search: TextEdit,
    filter: usize,
    menu_at: Option<PointerPress>,
    confirm: bool,
}

impl Processes {
    pub fn sample(count: usize) -> Self {
        let all = (0..count)
            .map(|i| Process {
                pid: (1000 + i * 7).to_string(),
                name: if i < NAMES.len() {
                    NAMES[i].into()
                } else {
                    format!("{}-{i}", NAMES[i % NAMES.len()])
                },
                state: if i % 17 == 3 {
                    State::Stopped
                } else if i % 5 == 1 {
                    State::Waiting
                } else {
                    State::Active
                },
                cpu: (i * 7919 % 1000) as f32 / 10.0,
                memory: (12 + i * 104_729 % 2400) as u32,
            })
            .collect();
        let mut new = Processes {
            all,
            rows: Vec::new(),
            table: TableState::new(),
            search: TextEdit::default(),
            filter: 0,
            menu_at: None,
            confirm: false,
        };
        new.refresh();
        new
    }

    pub fn search(&mut self, words: &str) {
        self.search.replace_text(words);
        self.refresh();
    }

    /// Refaz a lista visível. Chame quando muda a busca, o filtro, a ordem ou os dados.
    fn refresh(&mut self) {
        let words = self.search.text.trim().to_lowercase();
        let (all, wanted) = (&self.all, FILTERS[self.filter]);
        self.rows.clear();
        self.rows.extend((0..all.len()).filter(|&i| {
            let p = &all[i];
            wanted.is_none_or(|state| p.state == state)
                && (words.is_empty() || p.name.contains(&words) || p.pid.contains(&words))
        }));
        if let Some((column, dir)) = self.table.sort() {
            let order = |a: &Process, b: &Process| -> Ordering {
                match column {
                    "name" => a.name.cmp(&b.name),
                    "cpu" => a.cpu.total_cmp(&b.cpu),
                    "memory" => a.memory.cmp(&b.memory),
                    _ => a
                        .pid
                        .len()
                        .cmp(&b.pid.len())
                        .then_with(|| a.pid.cmp(&b.pid)),
                }
            };
            self.rows.sort_by(|&a, &b| {
                let order = order(&all[a], &all[b]);
                if dir == SortDir::Descending {
                    order.reverse()
                } else {
                    order
                }
            });
        }
    }

    fn selected(&self) -> Option<&Process> {
        let pid = self.table.selected().next()?;
        self.all.iter().find(|p| p.pid == pid)
    }
}

impl Gallery {
    pub fn processes(&self, k: &Kit, layer: &mut Vec<El>) -> Page {
        let p = &self.processes;
        let search = TextInput::new(&p.search)
            .label("Buscar processo")
            .placeholder("Buscar por nome ou PID")
            .leading(icon(&icon::MAGNIFYING_GLASS, 16.0).color(k.c.text_muted))
            .width(Some(200.0))
            .on_edit(|s: &mut Gallery| &mut s.processes.search)
            .on_change(|s: &mut Gallery, _| s.processes.refresh())
            .build(k)
            .key("search");
        let filter =
            SegmentedControl::new(&["Todos", "Ativos", "Em espera", "Parados"], Some(p.filter))
                .label("Estado")
                .fit()
                .on_pick(|s: &mut Gallery, i, _| {
                    s.processes.filter = i;
                    s.processes.refresh();
                })
                .build(k);
        let stop = Button::new("Encerrar")
            .disabled(p.selected().is_none())
            .on_press(|s: &mut Gallery| s.processes.confirm = true)
            .build(k)
            .key("stop");

        let body = if p.rows.is_empty() {
            let clear = Button::new("Limpar busca e filtro")
                .on_press(|s: &mut Gallery| {
                    s.processes.filter = 0;
                    s.processes.search("");
                })
                .build(k)
                .key("clear");
            empty(
                k,
                &icon::MAGNIFYING_GLASS,
                "Nenhum processo encontrado",
                "Tente outro nome ou mude o filtro.",
            )
            .child(clear.mt(12.0))
        } else {
            self.process_table(k, layer)
        };
        self.confirm_stop(k, layer);
        Page::new("Processos")
            .subtitle(format!(
                "{} de {}",
                number(p.rows.len() as f64, 0),
                number(p.all.len() as f64, 0)
            ))
            .action(search)
            .action(filter)
            .action(stop)
            .fixed()
            .child(
                panel(k)
                    .key("list")
                    .grow(1.0)
                    .min_h(0.0)
                    .clip_rounded(12.0)
                    .child(body),
            )
    }

    fn process_table(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let rows = Table::new(
            |s: &Gallery| &s.processes.table,
            |s: &mut Gallery| &mut s.processes.table,
            |s: &Gallery| s.processes.rows.len(),
            |s: &Gallery, i| s.processes.all[s.processes.rows[i]].pid.as_str().into(),
        )
        .name("Processos")
        .column(
            TableColumn::new("name", "Processo")
                .flex(1.0)
                .min(160.0)
                .sortable(),
        )
        .column(TableColumn::new("pid", "PID").width(90.0).sortable())
        .column(TableColumn::new("state", "Estado").width(130.0))
        .column(TableColumn::new("cpu", "CPU").width(190.0).sortable())
        .column(
            TableColumn::new("memory", "Memória")
                .width(120.0)
                .align(Align::End)
                .sortable(),
        )
        .cell(|s: &Gallery, i, column| {
            cell(s.ui.kit(), &s.processes.all[s.processes.rows[i]], column)
        })
        .row(|_, i, row| {
            row.on_secondary_press(move |s: &mut Gallery, at, _| {
                let pid = s.processes.all[s.processes.rows[i]].pid.clone();
                s.processes.table.select(pid);
                s.processes.menu_at = Some(at);
            })
        })
        .on_sort(|s: &mut Gallery, _, _, _| s.processes.refresh());
        context_menu("process-menu", table(rows, self, k), self.processes.menu_at)
            .item(MenuItem::new("Copiar nome").icon(&icon::COPY).on_select_tx(
                |s: &mut Gallery, tx| {
                    s.processes.menu_at = None;
                    if let Some(name) = s.processes.selected().map(|p| p.name.clone()) {
                        tx.copy(&name);
                        s.ui.notify(Notice::success("Nome copiado").detail(name), tx);
                    }
                },
            ))
            .separator()
            .item(
                MenuItem::new("Encerrar")
                    .icon(&icon::STOP)
                    .danger(true)
                    .on_select(|s: &mut Gallery| {
                        s.processes.menu_at = None;
                        s.processes.confirm = true;
                    }),
            )
            .on_close(|s: &mut Gallery| s.processes.menu_at = None)
            .build(k, layer)
            .grow(1.0)
            .min_h(0.0)
    }

    fn confirm_stop(&self, k: &Kit, layer: &mut Vec<El>) {
        let name = self.processes.selected().map_or("", |p| p.name.as_str());
        let footer = row()
            .gap(8.0)
            .child(
                Button::new("Cancelar")
                    .on_press(|s: &mut Gallery| s.processes.confirm = false)
                    .build(k)
                    .key("keep"),
            )
            .child(
                destructive(k, "Encerrar")
                    .on_press(Gallery::stop_selected)
                    .build(k)
                    .key("confirm-stop"),
            );
        dialog(
            Dialog::alert("stop-dialog", format!("Encerrar {name}?"))
                .description("O processo fecha na hora. O que não foi salvo nele se perde.")
                .open(self.processes.confirm)
                .width(420.0)
                .fit()
                .focus_return("stop")
                .on_close(|s: &mut Gallery| s.processes.confirm = false)
                .footer(footer),
            k,
            layer,
        );
    }

    fn stop_selected(&mut self, tx: &mut Tx) {
        self.processes.confirm = false;
        let Some((pid, name)) = self
            .processes
            .selected()
            .map(|p| (p.pid.clone(), p.name.clone()))
        else {
            return;
        };
        self.processes.all.retain(|p| p.pid != pid);
        self.processes.table.clear_selection();
        self.processes.refresh();
        // "Encerrar" ficou desativado e não pode receber o foco de volta.
        tx.focus("table", tx.focus_visible());
        self.ui.notify(
            Notice::success(format!("{name} encerrado")).detail(format!("PID {pid}")),
            tx,
        );
    }
}

fn cell(k: &Kit, p: &Process, column: &str) -> Cell {
    match column {
        "name" => {
            let initial = p
                .name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            let avatar = row()
                .size(22.0, 22.0)
                .center()
                .radius(6.0)
                .fill(k.c.layer_02)
                .child(text(initial).font(k.ty.small_medium).color(k.c.text_muted))
                .a11y_hidden();
            let name = text(&p.name).font(k.ty.ui_medium).truncate();
            Cell::el(
                row()
                    .gap(10.0)
                    .items_center()
                    .min_w(0.0)
                    .shrink()
                    .child(avatar)
                    .child(name),
            )
        }
        "pid" => Cell::text(&p.pid).muted(),
        "state" => {
            let (state, label) = p.state.chip(k);
            Cell::el(status(k, state, label))
        }
        "cpu" => {
            let bar = |w: f32, color| el().size(w, 6.0).radius(3.0).fill(color);
            Cell::el(
                row()
                    .gap(10.0)
                    .items_center()
                    .child(bar(96.0, k.c.layer_02).child(bar(0.96 * p.cpu, k.c.text_accent)))
                    .child(text(format!("{}%", number(p.cpu, 1)))),
            )
        }
        _ => Cell::text(format!("{} MB", number(p.memory, 0))),
    }
}
