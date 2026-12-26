//! O menor app com o kit: menu lateral que recolhe, uma página, um aviso e a escolha de tema, cor
//! de destaque e idioma. Tudo volta como estava na próxima vez.
//! Copie este arquivo para começar. Rode com `cargo run --example esqueleto`.
#![windows_subsystem = "windows"]

use kit_rune::prelude::*;

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Home,
    Settings,
}

#[derive(Default)]
struct App {
    ui: Ui,
    tab: Tab,
    clicks: u32,
}

impl View for App {
    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn view(&self, k: &Kit, cx: &mut Cx<Self>, _layer: &mut Vec<El>) -> El {
        let page = match self.tab {
            Tab::Home => Page::new(t("Início", "Home"))
                .subtitle(t(
                    "Troque este conteúdo pelo do seu app",
                    "Replace this with your app's content",
                ))
                .action(
                    primary(k, t("Contar", "Count"))
                        .icon(&icon::PLUS)
                        .on_press(App::count)
                        .build(k)
                        .key("count"),
                )
                .child(grid(240.0).child(stat(
                    k,
                    t("Cliques", "Clicks"),
                    number(self.clicks, 0),
                    t("desde que o app abriu", "since the app opened"),
                ))),
            Tab::Settings => Page::new(t("Configurações", "Settings")).child(
                card(k, t("Aparência", "Appearance"), "")
                    .child(setting(
                        k,
                        t("Tema", "Theme"),
                        t(
                            "Sistema acompanha o computador",
                            "System follows the computer",
                        ),
                        theme_picker(self, k),
                    ))
                    .child(setting(
                        k,
                        t("Cor de destaque", "Accent color"),
                        t(
                            "Botões, seleção e gráficos",
                            "Buttons, selection and charts",
                        ),
                        accent_picker(self, k),
                    ))
                    .child(setting(
                        k,
                        t("Idioma", "Language"),
                        t("Muda na hora", "Changes right away"),
                        language_picker(self, k),
                    )),
            ),
        };
        Nav::new(
            "Meu app",
            &icon::APP_WINDOW,
            self.tab,
            |s: &mut App, tab| s.tab = tab,
        )
        .item(Tab::Home, &icon::HOUSE, t("Início", "Home"))
        .footer(Tab::Settings, &icon::GEAR, t("Configurações", "Settings"))
        .collapsible(self)
        .build(k, cx, page.build(k))
    }
}

impl App {
    fn count(&mut self, tx: &mut Tx) {
        self.clicks += 1;
        self.ui.notify(
            Notice::success(t("Clique contado", "Click counted"))
                .detail(format!("Total: {}", number(self.clicks, 0))),
            tx,
        );
    }
}

const ID: &str = "br.ghs.MeuApp";

fn main() {
    let state = App {
        // Num app só em português, use `Language::Portuguese` e tire os textos em inglês.
        ui: Ui::restore(Prefs::open(ID), Language::System),
        ..App::default()
    };
    app("Meu app", ID, state).run();
}
