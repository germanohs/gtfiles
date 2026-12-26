//! Galeria do kit: um painel de sistema com dados fictícios, uma página por tipo de tela.
//! Rode com `cargo run --release --example galeria`.
#![windows_subsystem = "windows"]

mod form;
mod pages;
mod processes;
#[cfg(test)]
mod tests;

use std::time::Duration;

use kit_rune::prelude::*;
use kit_rune::rune_kit::{MenuState, StateColors};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    Overview,
    Processes,
    Form,
    Components,
    Settings,
}

/// Um alerta da lista da página inicial.
struct Alert {
    kind: AlertKind,
    text: String,
    when: &'static str,
}

#[derive(Clone, Copy)]
enum AlertKind {
    Critical,
    Attention,
    Active,
    Solved,
}

impl AlertKind {
    fn chip(self, k: &Kit) -> (StateColors, &'static str) {
        match self {
            AlertKind::Critical => (k.c.danger, "Crítico"),
            AlertKind::Attention => (k.c.warning, "Atenção"),
            AlertKind::Active => (k.c.info, "Ativo"),
            AlertKind::Solved => (k.c.success, "Resolvido"),
        }
    }
}

struct Gallery {
    ui: Ui,
    tab: Tab,
    /// Segundos simulados: cada um acrescenta um ponto aos gráficos.
    second: usize,
    next_sample: f64,
    range: usize,
    alerts: Vec<Alert>,
    alert_open: bool,
    alert_tried: bool,
    alert_name: TextEdit,
    processes: processes::Processes,
    form: form::Form,
    menu: MenuState,
}

impl Default for Gallery {
    fn default() -> Self {
        let alert = |kind, text: &str, when| Alert {
            kind,
            text: text.into(),
            when,
        };
        Gallery {
            ui: Ui::default(),
            tab: Tab::default(),
            second: 0,
            next_sample: 1.0,
            range: 0,
            alerts: vec![
                alert(
                    AlertKind::Critical,
                    "postgres parou de responder",
                    "há 4 min",
                ),
                alert(
                    AlertKind::Attention,
                    "Disco /home com 87% de uso",
                    "há 22 min",
                ),
                alert(AlertKind::Solved, "Backup da madrugada concluído", "há 9 h"),
            ],
            alert_open: false,
            alert_tried: false,
            alert_name: TextEdit::default(),
            processes: processes::Processes::sample(20_000),
            form: form::Form::default(),
            menu: MenuState::new(),
        }
    }
}

impl View for Gallery {
    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn view(&self, k: &Kit, cx: &mut Cx<Self>, layer: &mut Vec<El>) -> El {
        let page = match self.tab {
            Tab::Overview => self.overview(k, layer),
            Tab::Processes => self.processes(k, layer),
            Tab::Form => self.form(k, layer),
            Tab::Components => self.components(k, layer),
            Tab::Settings => self.settings(k),
        };
        Nav::new("Painel", &icon::CPU, self.tab, |s: &mut Gallery, tab| {
            s.tab = tab
        })
        .item(Tab::Overview, &icon::SQUARES_FOUR, "Visão geral")
        .item(Tab::Processes, &icon::LIST, "Processos")
        .item(Tab::Form, &icon::CALENDAR_BLANK, "Nova tarefa")
        .item(Tab::Components, &icon::PALETTE, "Componentes")
        .footer(Tab::Settings, &icon::GEAR, "Configurações")
        .collapsible(self)
        .build(k, cx, page.build(k))
    }

    /// Um ponto novo por segundo, só enquanto os gráficos estão na tela.
    fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        if self.tab != Tab::Overview {
            return false;
        }
        let due = clock >= self.next_sample;
        if due {
            self.second += 1;
            self.next_sample = clock + 1.0;
        }
        tx.wake_after(Duration::from_secs_f64(self.next_sample - clock));
        due
    }
}

fn gallery(state: Gallery) -> kit_rune::rune::App<Gallery> {
    let spec = AppSpec {
        // Cada cena abre a galeria num ponto: `--scene processos --snap tela.png --settle`.
        scenes: &[
            ("processos", |s: &mut Gallery| s.tab = Tab::Processes),
            ("vazio", |s| {
                s.tab = Tab::Processes;
                s.processes.search("nada com este nome");
            }),
            ("tarefa", |s| s.tab = Tab::Form),
            ("componentes", |s| s.tab = Tab::Components),
            ("config", |s| s.tab = Tab::Settings),
            ("alerta", |s| s.alert_open = true),
        ],
        ..spec("Painel")
    };
    spec.with_state(state).app_id("br.ghs.GaleriaRune")
}

fn main() {
    gallery(Gallery::default()).run();
}
