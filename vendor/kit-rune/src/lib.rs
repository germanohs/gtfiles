//! Kit com visual web para apps Linux (Wayland) em Rune.
//!
//! # App novo
//!
//! Copie esta pasta para `vendor/kit-rune` do app e `examples/esqueleto.rs` para `src/main.rs`. No
//! `Cargo.toml` do app:
//!
//! ```toml
//! [dependencies]
//! kit-rune = { path = "vendor/kit-rune" }
//!
//! [profile.release]
//! lto = "thin"
//! codegen-units = 1
//! strip = true
//!
//! [profile.dev]
//! debug = 0
//!
//! # Sem isto a tela fica dez vezes mais lenta em `cargo run`. Só pesa na primeira compilação.
//! [profile.dev.package."*"]
//! opt-level = 2
//! ```
//!
//! O modelo completo está em `examples/esqueleto.rs`: um estado com um campo [`Ui`], a trait
//! [`View`] e [`app`]. O kit cuida do tema, das fontes, dos avisos e dos textos do sistema em
//! português e inglês. A galeria (`cargo run --release --example galeria`) mostra cada componente
//! em uso.
//!
//! # Como o Rune funciona
//!
//! - `view` descreve a tela inteira a partir do estado e só roda quando o estado muda. Não faça
//!   E/S nem filtragem pesada nela; guarde o resultado no estado.
//! - Um clique recebe o estado: `.on_press(|s: &mut App| s.page = Page::Home)`, ou
//!   `|s: &mut App, tx: &mut Tx|` quando precisa de janela, foco ou aviso.
//! - `row()`, `col()` e `el()` montam o layout, como flexbox: `gap`, `px`, `grow(1.0)`, `w_full()`.
//!   Itens não encolhem sozinhos (use `.shrink()` e `.min_w(0.0)`) e texto só quebra com `.wrap()`.
//! - `.scroll_bar_styled(..)` põe a área que rola dentro de outra. O conteúdo, o `gap` e o `px` vêm
//!   antes dela: um `.child` posto depois fica fora da rolagem. Depois dela, só tamanho e margem.
//! - Dê uma chave fixa com `.key("...")` ao que tem foco, rolagem ou aparece num teste.
//! - Para trocar o texto de um campo use `campo.replace_text("...")`: o foco mora dentro do
//!   `TextEdit`, e pôr um novo no lugar tira o teclado de quem está digitando. Se a ação remove ou
//!   desativa o que tinha o foco, diga para onde ele vai com `tx.focus("chave", true)`.
//! - Diálogos, menus e listas de seleção entram em `layer`, que fica por cima da página.
//! - Botões, campos e seletores vêm do [`rune_kit`] já com a cara deste kit. A tabela e a lista de
//!   seleção também, mas passam por [`cards::table`] e [`overlays::select_field`]. `cards::table`
//!   ignora o `.style(..)` posto antes: para mudar a altura da linha, monte a `Table` como no corpo
//!   dela, com `TableStyle { row_height: 48.0, ..theme::table_style(k) }`.
//! - Numa `Table` que rola para o lado, as colunas de `.frozen_columns(..)` não mudam de cor com o
//!   mouse sobre a linha. Para pintar a linha toda, use em `.row(..)` `.hover(Color::TRANSPARENT)`,
//!   `.hover_group()` e um filho com `.pin(..)` nas quatro bordas, `.paint_order(1)`,
//!   `.a11y_hidden()` e `.group_fill(..)`: `k.c.hover`, ou transparente na linha escolhida.
//! - O que ele não tem está aqui: [`shell`], [`cards`], [`charts`] e [`overlays`].
//! - Texto do app passa por [`t`], `t("Salvar", "Save")`, e número por
//!   [`number`](portuguese::number).
//! - [`Ui::restore`] traz o tema, a cor de destaque, o idioma, o menu e a janela da última vez.
//!   Outras escolhas do app ficam no mesmo arquivo: `s.ui.prefs.set("pasta", &pasta)` grava na hora.
//! - Hoje é `rune::LocalTime::at(ms)`, com os milissegundos desde 1970. A data escolhida num
//!   [`date_field`](portuguese::date_field) é `estado.value()`.
//! - A mensagem de erro de um `Field` cabe em uma linha: em duas, o Rune encavala o texto.
//! - Aviso na área de trabalho, fora da janela, vem da crate `rune-notify`: ponha-a no `Cargo.toml`
//!   do app com a mesma `rev` do kit. `rune_notify::post(..)` devolve `false` e descarta o aviso
//!   enquanto a área de trabalho não responde, como logo ao abrir: guarde-o e tente de novo no
//!   [`View::poll`], com `tx.wake_after(..)`.
//!
//! # Trabalho em segundo plano
//!
//! Uma `thread` manda o resultado por um canal e chama `waker()`; [`View::poll`] lê o canal e
//! devolve `true` se algo mudou:
//!
//! ```no_run
//! use std::sync::mpsc::{Receiver, channel};
//!
//! use kit_rune::{prelude::*, rune::Waker};
//!
//! #[derive(Default)]
//! struct Demo {
//!     ui: Ui,
//!     files: Vec<String>,
//!     found: Option<Receiver<Vec<String>>>,
//! }
//!
//! impl Demo {
//!     fn start(&mut self, waker: Waker) {
//!         let (tx, rx) = channel();
//!         self.found = Some(rx);
//!         std::thread::spawn(move || {
//!             let _ = tx.send(slow_search());
//!             waker();
//!         });
//!     }
//! }
//!
//! impl View for Demo {
//!     fn poll(&mut self, _clock: f64, _tx: &mut Tx) -> bool {
//!         let Some(files) = self.found.as_ref().and_then(|rx| rx.try_recv().ok()) else {
//!             return false;
//!         };
//!         self.files = files;
//!         true
//!     }
//! #   fn ui(&self) -> &Ui { &self.ui }
//! #   fn ui_mut(&mut self) -> &mut Ui { &mut self.ui }
//! #   fn view(&self, _: &Kit, _: &mut Cx<Self>, _: &mut Vec<El>) -> El { el() }
//! }
//! # fn slow_search() -> Vec<String> { Vec::new() }
//!
//! let spec = AppSpec { setup: Some(Demo::start), ..spec("Meu app") };
//! app_from(spec, "br.ghs.MeuApp", Demo::default()).run();
//! ```
//!
//! # Conferir sem abrir janela
//!
//! Num build de desenvolvimento, o app aceita `--snap tela.png --settle --size 1200x800`,
//! `--theme dark` e `--scene nome`. `RUNE_DIRS_ROOT=/tmp/teste` antes do comando separa dos de
//! verdade as preferências e os dados que passam por `Prefs::open` e `AppDirs`. Os testes da
//! galeria mostram como clicar e digitar por código.
//!
//! Um app que lê a própria linha de comando, com `clap` por exemplo, chama `.args([])` antes de
//! `run()`: sem isso o Rune lê as mesmas opções e pode rodar sem janela. Esse app não aceita
//! `--snap`: a captura sai de um teste, com `Prefs::memory()`, as opções do Rune em `.args(..)` e
//! `try_run()` no fim.

use std::cell::Cell;

use rune::{
    App, AppSpec, ColorScheme, Curve, Cx, Easing, El, Tx, WindowPlacement, prefs::Prefs, row,
};
use rune_kit::Kit;

use portuguese::{Language, t};

pub mod cards;
pub mod charts;
pub mod icons;
pub mod overlays;
pub mod portuguese;
pub mod shell;
pub mod theme;
mod window;

pub use {rune, rune_kit};

pub mod prelude {
    pub use crate::cards::{card, empty, grid, panel, setting, stat, status, table};
    pub use crate::charts::{AreaChart, BarChart, shares, sparkline};
    pub use crate::icons as icon;
    pub use crate::overlays::{Notice, dialog, select_field};
    pub use crate::portuguese::{Language, date_field, number, t};
    pub use crate::shell::{Nav, Page, accent_picker, language_picker, theme_picker};
    pub use crate::theme::{destructive, primary, series};
    pub use crate::{Ui, View, app, app_from, spec};
    pub use rune::{
        Align, AppSpec, Color, ColorScheme, Cx, El, TextEdit, Tx, col, el, icon, prefs::Prefs, row,
        text,
    };
    pub use rune_kit::{Button, Dialog, Field, Kit, SegmentedControl, TextInput};
}

/// Transição de cor ao passar o mouse, em toda a janela.
const HOVER: Curve = Curve::tween(0.12, Easing::EASE);

/// O estado que o kit guarda dentro do estado do app: as escolhas de aparência e os avisos abertos.
pub struct Ui {
    /// As escolhas da pessoa. Vão para o disco com [`Ui::restore`]; senão somem ao fechar.
    pub prefs: Prefs,
    scheme: ColorScheme,
    accent: Option<u32>,
    language: Language,
    menu_open: bool,
    light: Kit,
    dark: Kit,
    is_dark: Cell<bool>,
    window_size: Cell<(f32, f32)>,
    placement: Option<WindowPlacement>,
    toasts: overlays::Toasts,
}

impl Default for Ui {
    fn default() -> Self {
        Ui::new(ColorScheme::System)
    }
}

impl Ui {
    pub fn new(scheme: ColorScheme) -> Self {
        Ui {
            prefs: Prefs::memory(),
            scheme,
            accent: None,
            language: Language::default(),
            menu_open: true,
            light: theme::kit(false, None),
            dark: theme::kit(true, None),
            is_dark: Cell::new(false),
            window_size: Cell::default(),
            placement: None,
            toasts: Default::default(),
        }
    }

    /// As escolhas guardadas em `prefs`, que no app é `Prefs::open("br.ghs.MeuApp")`: tema, cor de
    /// destaque, idioma e menu aberto. Na primeira vez valem o tema do sistema e `language`: use
    /// [`Language::System`] se o app tem os dois idiomas. [`app`] devolve a janela ao lugar.
    pub fn restore(prefs: Prefs, language: Language) -> Self {
        // Uma captura (`--snap`) não lê nem grava as escolhas de verdade.
        let prefs = if rune::is_headless() {
            Prefs::memory()
        } else {
            prefs
        };
        let mut ui = Ui::new(saved(&prefs, "theme", shell::SCHEMES).unwrap_or_default());
        ui.set_language(saved(&prefs, "language", shell::LANGUAGES).unwrap_or(language));
        ui.set_accent(prefs.get("accent"));
        ui.menu_open = prefs.get("menu_open").unwrap_or(true);
        ui.prefs = prefs;
        ui
    }

    /// O tema em uso. É o mesmo `k` que [`View::view`] recebe; aqui serve para as células da tabela.
    pub fn kit(&self) -> &Kit {
        if self.is_dark.get() {
            &self.dark
        } else {
            &self.light
        }
    }

    pub fn scheme(&self) -> ColorScheme {
        self.scheme
    }

    /// Troca o tema na hora, inclusive a barra de título.
    pub fn set_scheme(&mut self, scheme: ColorScheme, tx: &mut Tx) {
        self.scheme = scheme;
        // Se o disco falhar, a escolha vale até fechar.
        let _ = self.prefs.set("theme", &format!("{scheme:?}"));
        tx.set_color_scheme(scheme);
    }

    /// A cor de destaque em `0xRRGGBB`, ou `None` para o azul do kit.
    pub fn accent(&self) -> Option<u32> {
        self.accent
    }

    /// Troca a cor de destaque na hora. Qualquer cor serve: ela clareia ou escurece até o texto
    /// ficar legível nos dois temas. Num app com cor própria, chame ao abrir e não ofereça o
    /// [`accent_picker`](shell::accent_picker).
    pub fn set_accent(&mut self, accent: Option<u32>) {
        self.accent = accent;
        let _ = self.prefs.set("accent", &accent);
        self.light = theme::kit(false, accent);
        self.dark = theme::kit(true, accent);
    }

    /// O menu de [`Nav::collapsible`](shell::Nav::collapsible) começa recolhido.
    pub fn collapse_menu(&mut self) {
        self.menu_open = false;
    }

    /// Recolhe ou abre o menu de [`Nav::collapsible`](shell::Nav::collapsible).
    fn toggle_menu(&mut self) {
        self.menu_open = !self.menu_open;
        let _ = self.prefs.set("menu_open", &self.menu_open);
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// Troca o idioma na hora.
    pub fn set_language(&mut self, language: Language) {
        self.language = language;
        let _ = self.prefs.set("language", &format!("{language:?}"));
        portuguese::set_language(language);
    }

    /// Onde a janela está. No Wayland só o tamanho é conhecido.
    fn placement(&self) -> WindowPlacement {
        let (w, h) = self.window_size.get();
        self.placement.unwrap_or(WindowPlacement {
            content_size: (w as u32, h as u32),
            scale: 1.0,
            ..Default::default()
        })
    }

    /// Mostra um aviso no canto da janela.
    pub fn notify(&mut self, notice: overlays::Notice, tx: &mut Tx) {
        self.toasts.show(notice, tx);
    }

    /// Mostra ou retira o aviso associado a uma condição da aplicação.
    pub fn set_notice(&mut self, key: &str, notice: Option<overlays::Notice>, tx: &mut Tx) {
        let key = format!("\0{key}");
        match notice {
            Some(notice) => self.toasts.show_keyed(key, notice, tx),
            None => self.toasts.dismiss(&key, tx),
        }
    }
}

/// A opção gravada com o nome dela em `key`.
fn saved<T: std::fmt::Debug>(prefs: &Prefs, key: &str, options: [T; 3]) -> Option<T> {
    let name: String = prefs.get(key)?;
    options.into_iter().find(|o| format!("{o:?}") == name)
}

/// O que um app precisa implementar.
pub trait View: Sized + 'static {
    fn ui(&self) -> &Ui;
    fn ui_mut(&mut self) -> &mut Ui;

    /// A tela inteira. `layer` recebe diálogos, menus e listas de seleção.
    fn view(&self, k: &Kit, cx: &mut Cx<Self>, layer: &mut Vec<El>) -> El;

    /// Roda antes do quadro quando algo acordou o app: leia canais e temporizadores aqui e
    /// devolva `true` se o estado mudou.
    fn poll(&mut self, _clock: f64, _tx: &mut Tx) -> bool {
        false
    }
}

/// O app pronto para `.run()`. `id` é o nome do arquivo `.desktop`, como `br.ghs.MeuApp`.
///
/// Se o estado veio de [`Ui::restore`], a janela recupera o tamanho sem maximizar.
/// No Wayland o compositor escolhe o lugar. O kit usa `on_placement` e `on_quit`,
/// deixando `on_close` para o aplicativo.
pub fn app<S: View>(title: &'static str, id: &str, state: S) -> App<S> {
    app_from(spec(title), id, state)
}

/// Como [`app`], com a configuração de [`spec`] alterada:
/// `app_from(AppSpec { size: (900.0, 600.0), ..spec("App") }, id, estado)`.
pub fn app_from<S: View>(spec: AppSpec<S>, id: &str, state: S) -> App<S> {
    let (scheme, place) = (state.ui().scheme, state.ui().prefs.get("window"));
    let app = spec.with_state(state).app_id(id).color_scheme(scheme);
    window::remember(app, place)
}

/// A configuração que [`app`] usa, para mudar tamanho, atalhos ou cenas de teste em [`app_from`].
pub fn spec<S: View>(title: &'static str) -> AppSpec<S> {
    rune::set_labels(portuguese::label);
    rune::labels::set_locale(t("pt-BR", "en"));
    AppSpec {
        min_size: Some((480.0, 400.0)),
        fonts: &[
            include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
            include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
            include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
        ],
        families: ("IBM Plex Sans", "ui-monospace"),
        poll: Some(poll::<S>),
        ..AppSpec::without_init(title, (1200.0, 800.0), root::<S>)
    }
}

fn root<S: View>(s: &S, cx: &mut Cx<S>) -> El {
    let ui = s.ui();
    ui.is_dark.set(match ui.scheme {
        ColorScheme::Light => false,
        ColorScheme::Dark => true,
        _ => cx.system_dark(),
    });
    ui.window_size.set(cx.window_size());
    let k = ui.kit();
    cx.foreground(k.c.text_base);
    cx.help_look(theme::tooltip(k));
    // Enter aciona o botão em foco, como na web. O padrão do Rune é só Espaço.
    cx.press_on_return();
    let mut layer = Vec::new();
    let view = s.view(k, cx, &mut layer);
    // A região de avisos pode interceptar o clique do diálogo no Wayland.
    // Enquanto houver um menu ou diálogo, preserve a pilha fora dessa camada.
    if layer.is_empty() {
        layer.extend(ui.toasts.build::<S>(k));
    }
    let page = row()
        .key("app")
        .w_full()
        .h_full()
        .fill(k.c.page)
        .hover_motion_within(HOVER, HOVER)
        .child(view);
    rune_kit::root(page, layer)
}

fn poll<S: View>(s: &mut S, clock: f64, tx: &mut Tx) -> bool {
    let closed = s.ui_mut().toasts.tick(tx);
    s.poll(clock, tx) || closed
}
