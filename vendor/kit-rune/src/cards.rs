//! Cards, indicadores, grade, tabela, etiqueta de estado e estado vazio.

use rune::{Color, El, Icon, Shadow, TextStyle, col, el, icon, row, text};
use rune_kit::{Badge, Kit, StateColors, Table};

use crate::theme;

/// A superfície de um card, sem título nem respiro interno. Serve para envolver uma tabela.
pub fn panel(k: &Kit) -> El {
    let shade = |y, blur, a: f32| Shadow {
        y,
        blur,
        color: Color::BLACK.alpha(if k.dark { a } else { a * 0.25 }),
        ..Shadow::default()
    };
    col()
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base)
        .border_layout()
        .radius(theme::CARD_RADIUS)
        .box_shadow(shade(1.0, 2.0, 0.25))
        .box_shadow(shade(8.0, 24.0, 0.22))
}

/// Um card com título e uma observação à direita (`""` para nenhuma). Some conteúdo com `.child`.
pub fn card(k: &Kit, title: &str, note: &str) -> El {
    let heading = row()
        .gap(12.0)
        .justify_between()
        .items_baseline()
        .child(text(title).role("heading").font(theme::HEADING))
        .child(text(note).font(k.ty.small).color(k.c.text_muted));
    panel(k).px(16.0).py(14.0).gap(12.0).child(heading)
}

/// Um indicador: rótulo, número e uma linha que dá sentido ao número. Um
/// [`sparkline`](crate::charts::sparkline) cabe bem como `.child` seguinte.
pub fn stat(k: &Kit, label: &str, value: impl Into<String>, note: impl Into<String>) -> El {
    panel(k)
        .px(16.0)
        .py(14.0)
        .gap(2.0)
        .child(text(label).font(k.ty.small).color(k.c.text_muted))
        .child(text(value.into()).font(theme::NUMBER))
        .child(
            text(note.into())
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap(),
        )
}

/// Filhos em colunas iguais, quantas couberem com pelo menos `min` de largura.
pub fn grid(min: f32) -> El {
    el().w_full().auto_fit_columns(min).gap(16.0)
}

/// A tabela na cara do kit, na altura que sobra. Se as colunas não couberem, ela rola para o lado.
/// Só as linhas visíveis são desenhadas.
pub fn table<S: 'static>(t: Table<S>, s: &S, k: &Kit) -> El {
    t.style(theme::table_style(k))
        .scroll_wide(true)
        .scroll_bar_styled(theme::scroll_bar(k))
        .build(s, k)
        .grow(1.0)
        .min_h(0.0)
}

/// Uma linha de configuração: nome e explicação à esquerda, o controle à direita.
pub fn setting(k: &Kit, title: &str, hint: &str, control: El) -> El {
    let words = col()
        .grow(1.0)
        .min_w(200.0)
        .gap(2.0)
        .child(text(title).font(k.ty.ui_medium))
        .child(text(hint).font(k.ty.small).color(k.c.text_muted).wrap());
    row()
        .gaps(12.0, 16.0)
        .flex_wrap()
        .items_center()
        .child(words)
        .child(control)
}

/// Etiqueta de estado com ponto colorido: `status(k, k.c.success, "Ativo")`.
pub fn status(k: &Kit, state: StateColors, label: &str) -> El {
    let dot = el().size(6.0, 6.0).radius(3.0).fill(state.fg).a11y_hidden();
    Badge::new(label)
        .colors(state.bg, state.fg, None)
        .font(TextStyle {
            weight: 500.0,
            ..theme::TINY
        })
        .leading(dot)
        .build(k)
}

/// O que mostrar quando não há dados: ícone, o que aconteceu e o que fazer. Some um botão com
/// `.child` se houver um próximo passo.
pub fn empty(k: &Kit, glyph: &'static Icon, title: &str, hint: &str) -> El {
    let badge = row()
        .size(48.0, 48.0)
        .center()
        .radius(12.0)
        .fill(k.c.layer_02)
        .child(icon(glyph, 24.0).color(k.c.text_muted));
    // `grow` zeraria a altura base, e um card sem altura fixa não contaria este conteúdo.
    col()
        .h_full()
        .shrink()
        .center()
        .gap(6.0)
        .padding(32.0)
        .child(badge.mb(6.0))
        .child(text(title).font(theme::HEADING))
        .child(
            text(hint)
                .color(k.c.text_muted)
                .max_w(360.0)
                .align(rune::Align::Center)
                .wrap(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    /// Topo e base do elemento na tela.
    fn span(rt: &Runtime<()>, key: &str) -> (f32, f32) {
        let [_, y, _, h] = rt.presented(key).unwrap().0;
        (y, y + h)
    }

    #[test]
    fn the_empty_state_stays_inside_the_card_and_centers_in_a_panel() {
        let view = |_: &(), _: &mut rune::Cx<()>| {
            let k = theme::kit(false, None);
            let blank = |key: &str| {
                empty(&k, &crate::icons::GEAR, "Nada aqui", "O que fazer agora.")
                    .child(el().size(80.0, 36.0).key(key.to_owned()))
            };
            col()
                .size(600.0, 900.0)
                .child(
                    row()
                        .flex_wrap()
                        .items_start()
                        .child(card(&k, "Card", "").key("card").grow(1.0).child(blank("a"))),
                )
                .child(
                    panel(&k)
                        .key("panel")
                        .grow(1.0)
                        .min_h(0.0)
                        .child(blank("b")),
                )
        };
        let mut rt = Runtime::new((), view, (600.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (card, button) = (span(&rt, "card"), span(&rt, "a"));
        assert!(button.1 < card.1, "vazou do card: {button:?} em {card:?}");
        let (panel, button) = (span(&rt, "panel"), span(&rt, "b"));
        assert_eq!(panel.1, 900.0);
        assert!(
            button.0 > panel.0 + 250.0,
            "longe do meio: {button:?} em {panel:?}"
        );
    }
}
