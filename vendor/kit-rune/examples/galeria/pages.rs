//! Visão geral, componentes e configurações.

use kit_rune::prelude::*;
use kit_rune::rune_kit::{
    ButtonVariant, Callout, ControlSize, IconButton, IconButtonVariant, Loader, Menu, MenuItem,
    Progress, Skeleton,
};

use crate::{Alert, AlertKind, Gallery};

/// Rótulos do eixo e segundos entre dois pontos de cada intervalo.
const RANGES: [(&str, usize, [&str; 5]); 3] = [
    ("1 min", 1, ["60 s", "45 s", "30 s", "15 s", "agora"]),
    ("5 min", 5, ["5 min", "", "2,5 min", "", "agora"]),
    ("1 h", 60, ["1 h", "45 min", "30 min", "15 min", "agora"]),
];
const POINTS: usize = 60;
const BACKUP: [(&str, f32); 7] = [
    ("seg", 9.2),
    ("ter", 12.4),
    ("qua", 7.8),
    ("qui", 10.1),
    ("sex", 14.6),
    ("sáb", 3.1),
    ("dom", 2.4),
];

impl Gallery {
    /// Uma onda determinística no lugar de uma leitura real do sistema.
    fn wave(&self, base: f32, swing: f32, period: f32) -> Vec<f32> {
        let step = RANGES[self.range].1;
        let at = |i: usize| (self.second + i * step) as f32;
        (0..POINTS)
            .map(|i| {
                (base + swing * (at(i) / period).sin() + swing * 0.4 * (at(i) / 1.7).sin()).max(0.0)
            })
            .collect()
    }

    pub fn overview(&self, k: &Kit, layer: &mut Vec<El>) -> Page {
        let (cpu, memory, network) = (
            self.wave(38.0, 22.0, 6.0),
            self.wave(70.0, 3.0, 19.0),
            self.wave(18.0, 9.0, 4.0),
        );
        let last = |values: &[f32]| values.last().copied().unwrap_or(0.0);
        let average = cpu.iter().sum::<f32>() / cpu.len() as f32;
        let used = last(&memory) * 0.31;
        let stats = grid(160.0)
            .child(
                stat(
                    k,
                    "Processador",
                    format!("{}%", number(last(&cpu), 0)),
                    format!("média de {}%", number(average, 0)),
                )
                .child(sparkline(k, &cpu)),
            )
            .child(
                stat(k, "Memória", format!("{} GB", number(used, 1)), "de 31 GB")
                    .child(sparkline(k, &memory)),
            )
            .child(
                stat(
                    k,
                    "Rede",
                    format!("{} MB/s", number(last(&network), 1)),
                    "recebendo agora",
                )
                .child(sparkline(k, &network)),
            )
            .child(
                stat(k, "Disco", "412 GB", "livres de 1 TB")
                    .child(el().grow(1.0))
                    .child(
                        Progress::new(Some(0.59))
                            .color(k.c.text_accent)
                            .build(k)
                            .label("Disco usado")
                            .mb(4.0),
                    ),
            );

        let (_, step, ticks) = RANGES[self.range];
        let usage = card(k, "Uso do sistema", "").child(
            AreaChart::new("Uso do sistema")
                .series("Processador", &cpu)
                .series("Memória", &memory)
                .ticks(&ticks)
                .point(|i| ago((POINTS - 1 - i) * step))
                .max(100.0)
                .unit("%")
                .build(k),
        );
        let parts = [
            ("Aplicativos", used * 0.6),
            ("Cache", used * 0.31),
            ("Buffers", used * 0.09),
        ];
        let memory =
            card(k, "Memória", "31 GB").child(shares(k, &parts, ("Livre", 31.0 - used), " GB"));
        let backup = card(k, "Copiado no backup", "últimos 7 dias").child(
            BarChart::new("Copiado no backup", &BACKUP)
                .unit(" GB")
                .build(k),
        );
        let alerts = card(k, "Alertas", "").children(self.alerts.iter().map(|alert| {
            let (state, label) = alert.kind.chip(k);
            row()
                .gap(12.0)
                .items_center()
                .child(row().w(84.0).child(status(k, state, label)))
                .child(text(&alert.text).grow(1.0).min_w(0.0).truncate())
                .child(text(alert.when).font(k.ty.small).color(k.c.text_muted))
        }));

        self.new_alert(k, layer);
        let two = |wide: El, narrow: El| {
            row()
                .w_full()
                .gap(16.0)
                .flex_wrap()
                .child(wide.grow(2.0).min_w(380.0))
                .child(narrow.grow(1.0).min_w(280.0))
        };
        Page::new("Visão geral")
            .subtitle("32 núcleos e 31 GB de memória")
            .action(
                SegmentedControl::new(&RANGES.map(|r| r.0), Some(self.range))
                    .label("Intervalo")
                    .fit()
                    .on_pick(|s: &mut Gallery, i, _| s.range = i)
                    .build(k),
            )
            .action(
                primary(k, "Novo alerta")
                    .icon(&icon::PLUS)
                    .on_press(|s: &mut Gallery| s.alert_open = true)
                    .build(k)
                    .key("new-alert"),
            )
            .child(stats)
            .child(two(usage, memory))
            .child(two(alerts, backup))
    }

    fn new_alert(&self, k: &Kit, layer: &mut Vec<El>) {
        let error = (self.alert_tried && self.alert_name.text.trim().is_empty())
            .then_some("Dê um nome ao alerta");
        let name = TextInput::new(&self.alert_name)
            .label("Nome do alerta")
            .placeholder("Ex.: CPU acima de 90%")
            .invalid(error.is_some())
            .width(None)
            .on_edit(|s: &mut Gallery| &mut s.alert_name)
            .on_submit(Gallery::create_alert)
            .build(k)
            .key("alert-name");
        let footer = row()
            .gap(8.0)
            .child(
                Button::new("Cancelar")
                    .on_press(Gallery::close_alert)
                    .build(k)
                    .key("cancel"),
            )
            .child(
                primary(k, "Criar alerta")
                    .on_press(Gallery::create_alert)
                    .build(k)
                    .key("create"),
            );
        dialog(
            Dialog::new("alert", "Novo alerta")
                .description("Você recebe um aviso quando ele disparar.")
                .open(self.alert_open)
                .width(420.0)
                .fit()
                .focus_return("new-alert")
                .on_close(Gallery::close_alert)
                .body_padded(true)
                .child(
                    Field::new()
                        .label("Nome do alerta")
                        .error_opt(error)
                        .control(name)
                        .build(k),
                )
                .footer(footer),
            k,
            layer,
        );
    }

    fn close_alert(&mut self) {
        self.alert_open = false;
        self.alert_tried = false;
        self.alert_name.replace_text("");
    }

    fn create_alert(&mut self, tx: &mut Tx) {
        let name = self.alert_name.text.trim().to_owned();
        if name.is_empty() {
            self.alert_tried = true;
            return;
        }
        self.alerts.insert(
            0,
            Alert {
                kind: AlertKind::Active,
                text: name.clone(),
                when: "agora",
            },
        );
        self.close_alert();
        self.ui
            .notify(Notice::success("Alerta criado").detail(name), tx);
    }

    pub fn components(&self, k: &Kit, layer: &mut Vec<El>) -> Page {
        let wrap = || row().gaps(8.0, 8.0).flex_wrap().items_center();
        let plain = |label: &str, variant| Button::new(label).variant(variant).build(k);
        let buttons = card(k, "Botões", "").child(
            wrap()
                .child(primary(k, "Principal").icon(&icon::CHECK).build(k))
                .child(Button::new("Neutro").build(k))
                .child(plain("Contorno", ButtonVariant::Outline))
                .child(plain("Discreto", ButtonVariant::Ghost))
                .child(destructive(k, "Apagar").icon(&icon::TRASH).build(k))
                .child(Button::new("Desativado").disabled(true).build(k))
                .child(
                    Button::new("Pequeno")
                        .control_size(ControlSize::Small)
                        .build(k),
                ),
        );
        let icons = card(k, "Botões de ícone e menu", "pare o mouse para ver a dica").child(
            wrap()
                .child(tool(k, &icon::ARROWS_CLOCKWISE, "Atualizar"))
                .child(tool(k, &icon::DOWNLOAD_SIMPLE, "Baixar"))
                .child(tool(k, &icon::STAR, "Favoritar"))
                .child(self.more_menu(k, layer)),
        );
        let send = |key: &'static str, label: &str, notice: fn() -> Notice| {
            Button::new(label)
                .on_press(move |s: &mut Gallery, tx: &mut Tx| s.ui.notify(notice(), tx))
                .build(k)
                .key(key)
        };
        let notices = card(k, "Avisos no canto", "somem em 5 s; o de erro espera").child(
            wrap()
                .child(send("ok", "Sucesso", || {
                    Notice::success("Cópia concluída").detail("14,6 GB em 3 min")
                }))
                .child(send("info", "Informação", || {
                    Notice::info("Há uma versão nova").detail("Ela instala ao fechar o app")
                }))
                .child(send("warn", "Atenção", || {
                    Notice::warning("Pouco espaço em /home").detail("Restam 9 GB")
                }))
                .child(send("fail", "Erro", || {
                    Notice::error("A cópia falhou")
                        .detail("O servidor não respondeu. Tente de novo.")
                })),
        );
        let states = card(k, "Etiquetas de estado", "").child(
            wrap()
                .child(status(k, k.c.success, "Ativo"))
                .child(status(k, k.c.info, "Na fila"))
                .child(status(k, k.c.warning, "Em espera"))
                .child(status(k, k.c.danger, "Parado")),
        );
        let progress = card(k, "Progresso e carregamento", "")
            .child(
                Progress::new(Some(0.64))
                    .label("Copiando arquivos")
                    .show_value()
                    .color(k.c.text_accent)
                    .build(k),
            )
            .child(
                row()
                    .gap(12.0)
                    .items_center()
                    .child(Loader::new().color(k.c.text_accent).build(k))
                    .child(text("Procurando dispositivos")),
            )
            .child(Skeleton::new().lines(3).build(k));
        let messages = card(k, "Mensagens na página", "")
            .child(
                Callout::info()
                    .title("Cópia agendada")
                    .description("A próxima roda hoje às 23h.")
                    .build(k),
            )
            .child(
                Callout::success()
                    .title("Tudo em dia")
                    .description("As sete últimas cópias terminaram bem.")
                    .build(k),
            )
            .child(
                Callout::warning()
                    .title("Disco quase cheio")
                    .description("Restam 9 GB em /home.")
                    .build(k),
            )
            .child(
                Callout::danger()
                    .title("Servidor fora do ar")
                    .description("Confira o cabo de rede e tente de novo.")
                    .build(k),
            );
        let nothing = card(k, "Estado vazio", "").child(
            empty(
                k,
                &icon::FOLDER_OPEN,
                "Nenhuma cópia ainda",
                "Crie uma tarefa para guardar seus arquivos.",
            )
            .child(
                Button::new("Nova tarefa")
                    .on_press(|s: &mut Gallery| s.tab = crate::Tab::Form)
                    .build(k)
                    .mt(12.0),
            ),
        );
        let column = |cards: [El; 4]| col().grow(1.0).min_w(340.0).gap(16.0).children(cards);
        Page::new("Componentes")
            .subtitle("As peças prontas do kit")
            .child(
                row()
                    .w_full()
                    .gap(16.0)
                    .flex_wrap()
                    .items_start()
                    .child(column([buttons, icons, notices, states]))
                    .child(column([progress, messages, nothing, el()])),
            )
    }

    fn more_menu(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let trigger = IconButton::new(&icon::DOTS_THREE)
            .variant(IconButtonVariant::Neutral)
            .label("Mais opções")
            .build(k)
            .key("more");
        let done = |label: &'static str| {
            move |s: &mut Gallery, tx: &mut Tx| {
                s.ui.notify(Notice::info(format!("{label}: exemplo de menu")), tx)
            }
        };
        Menu::new("more-menu")
            .trigger(trigger)
            .open_state(&self.menu, |s: &mut Gallery| &mut s.menu)
            .item(
                MenuItem::new("Renomear")
                    .icon(&icon::PENCIL_SIMPLE)
                    .on_select_tx(done("Renomear")),
            )
            .item(
                MenuItem::new("Duplicar")
                    .icon(&icon::COPY)
                    .on_select_tx(done("Duplicar")),
            )
            .separator()
            .item(
                MenuItem::new("Apagar")
                    .icon(&icon::TRASH)
                    .danger(true)
                    .on_select_tx(done("Apagar")),
            )
            .build(k, layer)
    }

    pub fn settings(&self, k: &Kit) -> Page {
        Page::new("Configurações")
            .child(
                card(k, "Aparência", "")
                    .child(setting(
                        k,
                        "Tema",
                        "Sistema acompanha o tema do computador",
                        theme_picker(self, k),
                    ))
                    .child(setting(
                        k,
                        "Cor de destaque",
                        "Botões, seleção e gráficos de uma série",
                        accent_picker(self, k),
                    )),
            )
            .child(card(k, "Sobre", "").child(setting(
                k,
                "Galeria do kit Rune",
                "Dados fictícios. Cada página mostra um tipo de tela.",
                text(concat!("versão ", env!("CARGO_PKG_VERSION"))).color(k.c.text_muted),
            )))
    }
}

/// Botão só com ícone. O nome vira a dica e o que o leitor de tela fala.
fn tool(k: &Kit, glyph: &'static kit_rune::rune::Icon, name: &'static str) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::Neutral)
        .label(name)
        .help(name)
        .build(k)
}

fn ago(seconds: usize) -> String {
    match seconds {
        0 => "agora".into(),
        1..60 => format!("há {seconds} s"),
        _ if seconds.is_multiple_of(60) => format!("há {} min", seconds / 60),
        _ => format!("há {} min {} s", seconds / 60, seconds % 60),
    }
}
