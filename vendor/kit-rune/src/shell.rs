//! A moldura do app: o menu lateral ([`Nav`]) e a página com título, ações e conteúdo ([`Page`]).

use std::rc::Rc;

use rune::{
    Color, ColorScheme, Current, Cx, El, FocusGroupAxis, Icon, ScrollSpec, Side, col, el, icon,
    row, text,
};
use rune_kit::headless::{RadioGroup, RadioItem};
use rune_kit::{IconButton, Kit, ScrollBar, SegmentedControl};

use crate::portuguese::{Language, t};
use crate::{View, icons, theme};

/// Largura da janela a partir da qual o menu mostra os rótulos. Abaixo dela ficam só os ícones,
/// com o rótulo na dica.
pub const WIDE: f32 = 1008.0;

/// Largura do menu com rótulos, do menu só com ícones e da margem de cada lado da página.
const OPEN: f32 = 216.0;
const CLOSED: f32 = 57.0;
const MARGIN: f32 = 24.0;

type OnPick<S, P> = Rc<dyn Fn(&mut S, P)>;

struct Item<P> {
    page: P,
    icon: &'static Icon,
    label: &'static str,
    count: usize,
    footer: bool,
}

/// O menu lateral. `P` é o enum das páginas do app.
///
/// ```ignore
/// Nav::new("Painel", &icon::CPU, self.page, |s: &mut App, page| s.page = page)
///     .item(Tab::Home, &icon::HOUSE, "Início")
///     .footer(Tab::Settings, &icon::GEAR, "Configurações")
///     .collapsible(self)
///     .build(k, cx, page)
/// ```
pub struct Nav<S, P> {
    title: &'static str,
    logo: &'static Icon,
    current: P,
    on_pick: OnPick<S, P>,
    items: Vec<Item<P>>,
    open: bool,
    toggle: Option<fn(&mut S)>,
}

impl<S: View, P> Nav<S, P> {
    /// Põe no topo um botão que recolhe o menu para só os ícones. A escolha fica no [`Ui`] e volta
    /// na próxima vez com [`Ui::restore`]. O botão some em janela com menos de [`WIDE`], onde só
    /// cabem os ícones.
    ///
    /// [`Ui`]: crate::Ui
    /// [`Ui::restore`]: crate::Ui::restore
    pub fn collapsible(mut self, s: &S) -> Self {
        self.open = s.ui().menu_open;
        self.toggle = Some(|s: &mut S| s.ui_mut().toggle_menu());
        self
    }
}

impl<S: 'static, P: Copy + PartialEq + 'static> Nav<S, P> {
    pub fn new(
        title: &'static str,
        logo: &'static Icon,
        current: P,
        on_pick: impl Fn(&mut S, P) + 'static,
    ) -> Self {
        Nav {
            title,
            logo,
            current,
            on_pick: Rc::new(on_pick),
            items: Vec::new(),
            open: true,
            toggle: None,
        }
    }

    pub fn item(mut self, page: P, icon: &'static Icon, label: &'static str) -> Self {
        self.items.push(Item {
            page,
            icon,
            label,
            count: 0,
            footer: false,
        });
        self
    }

    /// Um número entre parênteses no rótulo da última página posta; zero não aparece.
    pub fn count(mut self, count: usize) -> Self {
        if let Some(item) = self.items.last_mut() {
            item.count = count;
        }
        self
    }

    /// Uma página presa ao pé do menu, como Configurações.
    pub fn footer(mut self, page: P, icon: &'static Icon, label: &'static str) -> Self {
        self.items.push(Item {
            page,
            icon,
            label,
            count: 0,
            footer: true,
        });
        self
    }

    /// O menu mostra os rótulos?
    fn wide(&self, cx: &Cx<S>) -> bool {
        self.open && cx.window_width() >= WIDE
    }

    /// A largura que sobra para o conteúdo de uma [`Page`], já sem as margens. Serve para decidir o
    /// que cabe: duas colunas, o rótulo de um botão.
    pub fn content_width(&self, cx: &Cx<S>) -> f32 {
        let menu = if self.wide(cx) { OPEN } else { CLOSED };
        cx.window_width() - menu - 2.0 * MARGIN
    }

    /// O menu com a página ao lado, ocupando a janela inteira.
    pub fn build(self, k: &Kit, cx: &Cx<S>, page: El) -> El {
        let roomy = cx.window_width() >= WIDE;
        let wide = self.wide(cx);
        let logo = row()
            .size(32.0, 32.0)
            .center()
            .radius(9.0)
            .gradient(k.c.bg_accent, k.c.bg_accent.mix(Color::BLACK, 0.3))
            .child(icon(self.logo, 18.0).color(Color::WHITE));
        let mut brand = row()
            .pl(if wide { 8.0 } else { 2.0 })
            .gap(10.0)
            .items_center()
            .child(logo);
        if wide {
            let font = rune::TextStyle {
                size: 16.0,
                ..theme::HEADING
            };
            let title = text(self.title).font(font).truncate();
            brand = brand.grow(1.0).min_w(0.0).child(title);
        }
        // Recolhido, o botão desce para baixo do logotipo.
        let head = if wide {
            row().items_center().gap(8.0)
        } else {
            col().gap(16.0)
        };
        let mut head = head.pb(16.0).child(brand);
        if let Some(toggle) = self.toggle.filter(|_| roomy) {
            let label = if wide {
                t("Recolher menu", "Collapse menu")
            } else {
                t("Expandir menu", "Expand menu")
            };
            let button = IconButton::new(&icons::LIST)
                .label(label)
                .help(label)
                .on_press(toggle)
                .build(k);
            head = head.child(
                button
                    .key("nav-toggle")
                    .keyboard_focus_only()
                    .focus_group_item(false)
                    .help_side(if wide { Side::Bottom } else { Side::Right }),
            );
        }
        let of = |footer: bool| {
            self.items
                .iter()
                .filter(move |i| i.footer == footer)
                .map(|i| self.entry(i, k, wide))
        };
        let bar = col()
            .key("nav")
            .role("navigation")
            .label(self.title)
            .focus_group()
            .focus_group_axis(FocusGroupAxis::Vertical)
            .w(if wide { OPEN } else { CLOSED })
            .h_full()
            .px(if wide { 12.0 } else { 10.0 })
            .py(16.0)
            .gap(2.0)
            .fill(k.c.bg_deep)
            .border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_base)
            .border_layout()
            .child(head)
            .children(of(false))
            .child(el().grow(1.0))
            .children(of(true));
        row().w_full().h_full().child(bar).child(page)
    }

    fn entry(&self, item: &Item<P>, k: &Kit, wide: bool) -> El {
        let on = item.page == self.current;
        let (pick, page) = (self.on_pick.clone(), item.page);
        let ink = if on { k.c.text_base } else { k.c.text_muted };
        let glyph = if on { k.c.text_accent } else { k.c.text_muted };
        // A chave não leva o número: se mudasse com ele, o item perderia o foco.
        let label = match item.count {
            0 => item.label.to_string(),
            n => format!("{} ({n})", item.label),
        };
        let mut e = row()
            .key(item.label)
            .role("link")
            .label(label.as_str())
            // Um clique não leva o foco: o Enter seguinte é da página, não do menu.
            .focusable(true)
            .keyboard_focus_only()
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .h(36.0)
            .radius(8.0)
            .gap(10.0)
            .items_center()
            .hover_group()
            .on_press(move |s: &mut S| pick(s, page))
            .child(icon(item.icon, 18.0).color(glyph).group_color(if on {
                glyph
            } else {
                k.c.text_base
            }));
        e = if wide {
            let font = if on { k.ty.ui_medium } else { k.ty.ui };
            e.px(10.0).child(
                text(label)
                    .font(font)
                    .color(ink)
                    .group_color(k.c.text_base)
                    .truncate(),
            )
        } else {
            e.justify_center().help(label).help_side(Side::Right)
        };
        if on {
            e.fill(k.c.layer_02).current(Current::Page)
        } else {
            e.hover(k.c.hover)
        }
    }
}

/// Uma página: título e ações no topo, conteúdo embaixo.
pub struct Page {
    title: &'static str,
    subtitle: Option<String>,
    actions: Vec<El>,
    children: Vec<El>,
    fixed: bool,
}

impl Page {
    pub fn new(title: &'static str) -> Self {
        Page {
            title,
            subtitle: None,
            actions: Vec::new(),
            children: Vec::new(),
            fixed: false,
        }
    }

    pub fn subtitle(mut self, text: impl Into<String>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    /// Um botão ou filtro à direita do título. Em janela estreita ele desce para a linha de baixo.
    pub fn action(mut self, e: El) -> Self {
        self.actions.push(e);
        self
    }

    pub fn child(mut self, e: El) -> Self {
        self.children.push(e);
        self
    }

    /// O conteúdo ocupa a altura que sobra em vez de rolar. Use com tabela, que já rola sozinha.
    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }

    pub fn build(self, k: &Kit) -> El {
        let mut heading = col().child(text(self.title).role("heading").font(theme::TITLE));
        if let Some(subtitle) = self.subtitle {
            heading = heading.child(text(subtitle).color(k.c.text_muted).wrap());
        }
        let header = row()
            .px(MARGIN)
            .pt(20.0)
            .pb(16.0)
            .gaps(12.0, 16.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(heading)
            .child(
                row()
                    .gaps(8.0, 12.0)
                    .flex_wrap()
                    .items_center()
                    .shrink()
                    .min_w(0.0)
                    .children(self.actions),
            );
        let body = col()
            .key("body")
            .px(MARGIN)
            .pb(24.0)
            .gap(16.0)
            .children(self.children)
            .grow(1.0)
            .min_h(0.0);
        let body = if self.fixed {
            body
        } else {
            body.scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_bar_styled(theme::scroll_bar(k))
            .grow(1.0)
            .min_h(0.0)
        };
        col()
            .key(self.title)
            .role("main")
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .child(header)
            .child(body)
    }
}

pub(crate) const SCHEMES: [ColorScheme; 3] =
    [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark];
pub(crate) const LANGUAGES: [Language; 3] =
    [Language::System, Language::Portuguese, Language::English];

/// O seletor de tema (sistema, claro ou escuro) para a página de Configurações.
pub fn theme_picker<S: View>(s: &S, k: &Kit) -> El {
    let current = SCHEMES.iter().position(|scheme| *scheme == s.ui().scheme());
    let names = [
        t("Sistema", "System"),
        t("Claro", "Light"),
        t("Escuro", "Dark"),
    ];
    SegmentedControl::new(&names, current)
        .label(t("Tema", "Theme"))
        .fit()
        .on_pick(|s: &mut S, i, tx| s.ui_mut().set_scheme(SCHEMES[i], tx))
        .build(k)
}

/// As cores de [`accent_picker`]. A primeira é a do kit.
const ACCENTS: [Option<u32>; 6] = [
    None,
    Some(0x008B8B),
    Some(0x107C10),
    Some(0x8764B8),
    Some(0xE3008C),
    Some(0xCA5010),
];

/// O seletor da cor de destaque: botão principal, página atual, foco e gráficos de uma série.
pub fn accent_picker<S: View>(s: &S, k: &Kit) -> El {
    let names = [
        t("Azul", "Blue"),
        t("Verde-água", "Teal"),
        t("Verde", "Green"),
        t("Roxo", "Purple"),
        t("Rosa", "Pink"),
        t("Laranja", "Orange"),
    ];
    let current = ACCENTS.iter().position(|accent| *accent == s.ui().accent());
    let swatches = names.into_iter().zip(ACCENTS).enumerate();
    RadioGroup::new("accent")
        .label(t("Cor de destaque", "Accent color"))
        .container(row().gap(8.0))
        .selected_opt(current)
        .items(swatches.map(|(i, (name, accent))| {
            let mut swatch = row()
                .size(32.0, 32.0)
                .center()
                .radius(8.0)
                .fill(theme::accent_fill(k.dark, accent))
                .focus_ring(2.0, 2.0, k.c.border_focus)
                .help(name);
            if current == Some(i) {
                swatch = swatch.child(icon(&icons::CHECK, 18.0).color(Color::WHITE));
            }
            RadioItem::new(name, name).visual(swatch)
        }))
        .on_select(|s: &mut S, i, _| s.ui_mut().set_accent(ACCENTS[i]))
        .build()
}

/// O seletor de idioma: sistema, português ou inglês. Muda na hora.
pub fn language_picker<S: View>(s: &S, k: &Kit) -> El {
    let current = LANGUAGES
        .iter()
        .position(|language| *language == s.ui().language());
    SegmentedControl::new(&[t("Sistema", "System"), "Português", "English"], current)
        .label(t("Idioma", "Language"))
        .fit()
        .on_pick(|s: &mut S, i, tx| {
            s.ui_mut().set_language(LANGUAGES[i]);
            // A chave da página é o título, que acabou de mudar: sem isto o teclado perde o lugar.
            tx.focus_in("language", format!("segment{i}"), tx.by_keys());
        })
        .build(k)
        .key("language")
}
