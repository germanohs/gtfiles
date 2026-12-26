//! Gráficos nas cores de série do tema: área, barras, partes de um total e a linha miúda dos
//! indicadores.
//!
//! A guia e a dica do ponto sob o mouse já estão montadas em cada faixa e só mudam de opacidade
//! (`hover_group` com `group_opacity`): passar o mouse não refaz a tela nem precisa de estado.

use rune::{
    Align, Color, El, LineCap, Shadow, Shape, ShapeGradient, TextStyle, col, el, row, text,
};
use rune_kit::Kit;

use crate::portuguese::number;
use crate::theme::{self, TINY};

/// Espaço dos rótulos em volta da área de desenho.
const LEFT: f32 = 44.0;
const TOP: f32 = 8.0;
const BOTTOM: f32 = 24.0;

/// O menor número redondo que cobre `top`: 1, 2, 2,5, 5 ou 10 vezes uma potência de dez.
fn round_up(top: f32) -> f32 {
    if !(top > 0.0 && top.is_finite()) {
        return 1.0;
    }
    let unit = 10f32.powf(top.log10().floor());
    [1.0, 2.0, 2.5, 5.0]
        .map(|m| m * unit)
        .into_iter()
        .find(|v| *v >= top)
        .unwrap_or(10.0 * unit)
}

/// Quanto de `max` o valor ocupa, de 0 a 1. Um valor inválido conta como zero.
fn share(value: f32, max: f32) -> f32 {
    if value > 0.0 {
        (value / max).min(1.0)
    } else {
        0.0
    }
}

/// A linha de `values` com a área desbotando embaixo, no retângulo `[x, y, largura, altura]`.
fn area(shape: Shape, values: &[f32], max: f32, [x, y, w, h]: [f32; 4], color: Color) -> Shape {
    let step = w / (values.len().max(2) - 1) as f32;
    let line: Vec<[f32; 2]> = values
        .iter()
        .enumerate()
        .map(|(i, v)| [x + i as f32 * step, y + h * (1.0 - share(*v, max))])
        .collect();
    let (Some(first), Some(last)) = (line.first(), line.last()) else {
        return shape;
    };
    let mut fill = vec![[first[0], y + h]];
    fill.extend(&line);
    fill.push([last[0], y + h]);
    let peak = line.iter().fold(y + h, |top, p| top.min(p[1]));
    let fade = ShapeGradient::linear(
        [0.0, peak],
        [0.0, y + h],
        [(0.0, color.alpha(0.28)), (1.0, color.alpha(0.0))],
    );
    shape.fill_gradient(fill, fade).stroke(line, 2.0, color)
}

/// A área de desenho com três linhas de grade e seus rótulos à esquerda.
fn plot(
    k: &Kit,
    label: String,
    height: f32,
    max: f32,
    unit: &str,
    draw: impl Fn(Shape, [f32; 4]) -> Shape + 'static,
) -> El {
    let grid = k.c.border_muted;
    let body = height - TOP - BOTTOM;
    let places = usize::from(max < 4.0);
    let axis = [0.0, 0.5, 1.0].map(|at: f32| {
        let value = format!("{}{unit}", number(max * (1.0 - at), places));
        text(value)
            .font(TINY)
            .color(k.c.text_faint)
            .w(LEFT - 8.0)
            .align(Align::End)
            .absolute(0.0, TOP + body * at - 8.0)
            .a11y_hidden()
    });
    el().role("img")
        .label(label)
        .w_full()
        .h(height)
        .shape_with(move |[w, h], _| {
            let (bottom, right) = (h - BOTTOM, w);
            let shape = [TOP, (TOP + bottom) / 2.0, bottom]
                .into_iter()
                .fold(Shape::new(), |s, y| {
                    s.line([LEFT, y], [right, y], 1.0, LineCap::Butt, grid)
                });
            draw(shape, [LEFT, TOP, w - LEFT, bottom - TOP])
        })
        .children(axis)
}

fn swatch(color: Color) -> El {
    el().size(8.0, 8.0).radius(3.0).fill(color).a11y_hidden()
}

/// Linhas com área sobre um eixo de tempo, até três séries na mesma unidade.
///
/// ```ignore
/// AreaChart::new("Uso no último minuto")
///     .series("Processador", &self.cpu)
///     .ticks(&["60 s", "30 s", "agora"])
///     .point(|i| format!("{} s atrás", 59 - i))
///     .max(100.0)
///     .unit("%")
///     .build(k)
/// ```
// shortcut: cada ponto tem sua dica pronta; acima de uns 200 pontos, agregue os dados antes.
pub struct AreaChart<'a> {
    label: &'a str,
    series: Vec<(&'a str, &'a [f32])>,
    ticks: &'a [&'a str],
    point: Box<dyn Fn(usize) -> String + 'a>,
    max: Option<f32>,
    unit: &'a str,
    height: f32,
}

impl<'a> AreaChart<'a> {
    pub fn new(label: &'a str) -> Self {
        AreaChart {
            label,
            series: Vec::new(),
            ticks: &[],
            point: Box::new(|i| (i + 1).to_string()),
            max: None,
            unit: "",
            height: 200.0,
        }
    }

    pub fn series(mut self, name: &'a str, values: &'a [f32]) -> Self {
        self.series.push((name, values));
        self
    }

    /// Rótulos do eixo de baixo, distribuídos de ponta a ponta.
    pub fn ticks(mut self, ticks: &'a [&'a str]) -> Self {
        self.ticks = ticks;
        self
    }

    /// O título da dica do ponto `i`.
    pub fn point(mut self, name: impl Fn(usize) -> String + 'a) -> Self {
        self.point = Box::new(name);
        self
    }

    /// O topo do eixo. Sem ele, o próximo número redondo acima do maior valor.
    pub fn max(mut self, max: f32) -> Self {
        self.max = Some(max);
        self
    }

    pub fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn build(self, k: &Kit) -> El {
        let colors = colors(k, self.series.len());
        let points = self.series.iter().map(|s| s.1.len()).max().unwrap_or(0);
        let top = self
            .series
            .iter()
            .flat_map(|s| s.1)
            .copied()
            .fold(0.0, f32::max);
        let max = self.max.unwrap_or_else(|| round_up(top));
        let value = |v: f32| format!("{}{}", number(v, usize::from(max < 1000.0)), self.unit);

        let mut spoken = self.label.to_owned();
        for (name, values) in &self.series {
            if let Some(last) = values.last() {
                spoken.push_str(&format!(". {name}: {}", value(*last)));
            }
        }
        let lines: Vec<_> = self
            .series
            .iter()
            .zip(colors)
            .map(|((_, values), color)| (values.to_vec(), color))
            .collect();
        let draw = move |shape, area_rect| {
            lines.iter().fold(shape, |s, (values, color)| {
                area(s, values, max, area_rect, *color)
            })
        };

        let bands = (0..points).map(|i| {
            // A primeira e a última faixa têm meia largura: o ponto fica na borda delas.
            let (at, width) = if i == 0 {
                (0.0, 0.5)
            } else if i + 1 == points {
                (1.0, 0.5)
            } else {
                (0.5, 1.0)
            };
            let here = self
                .series
                .iter()
                .zip(colors)
                .filter_map(|(s, color)| Some((s.0, *s.1.get(i)?, color)));
            let dots = here.clone().map(|(_, v, color)| {
                let dot = el()
                    .size(10.0, 10.0)
                    .radius(5.0)
                    .fill(color)
                    .border(2.0, k.c.bg_base);
                dot.absolute_frac(0.0, 1.0 - share(v, max))
                    .offset(-5.0, -5.0)
            });
            let rows = here.map(|(name, v, color)| {
                row()
                    .gap(8.0)
                    .items_center()
                    .child(swatch(color))
                    .child(text(name.to_owned()).font(k.ty.small).color(k.c.text_muted))
                    .child(el().grow(1.0).min_w(12.0))
                    .child(text(value(v)).font(k.ty.small_medium))
            });
            let tip = tip(k)
                .child(text((self.point)(i)).font(TINY).color(k.c.text_muted))
                .children(rows);
            let tip = if i * 2 < points {
                tip.absolute(12.0, 0.0)
            } else {
                tip.pin(None, Some(0.0), Some(12.0), None)
            };
            let guide = el()
                .w(1.0)
                .h_full()
                .fill(k.c.border_strong)
                .absolute(-0.5, 0.0);
            let marks = row()
                .w(0.0)
                .h_full()
                .absolute_frac(at, 0.0)
                .group_opacity(0.0, 1.0)
                .inert()
                .child(guide)
                .children(dots)
                .child(tip);
            el().grow(width).h_full().hover_group().child(marks)
        });
        let bands = row()
            .pin(Some(LEFT), Some(TOP), Some(0.0), Some(BOTTOM))
            .a11y_hidden()
            .children(bands);

        // Rótulos em caixas de largura zero: o começo, o meio ou o fim cai exatamente na marca.
        let last = self.ticks.len().saturating_sub(1);
        let ticks = self.ticks.iter().enumerate().map(|(i, t)| {
            let slot = row()
                .w(0.0)
                .child(text(t.to_string()).font(TINY).color(k.c.text_faint));
            if i == 0 {
                slot
            } else if i == last {
                slot.justify_end()
            } else {
                slot.justify_center()
            }
        });
        let ticks = row()
            .pin(Some(LEFT), None, Some(0.0), Some(0.0))
            .h(16.0)
            .justify_between()
            .a11y_hidden()
            .children(ticks);

        let chart = plot(k, spoken, self.height, max, self.unit, draw)
            .child(ticks)
            .child(bands);
        if self.series.len() < 2 {
            return chart;
        }
        let legend = self.series.iter().zip(colors).map(|((name, _), color)| {
            row().gap(6.0).items_center().child(swatch(color)).child(
                text(name.to_string())
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
        });
        col()
            .gap(8.0)
            .child(row().gap(16.0).a11y_hidden().children(legend))
            .child(chart)
    }
}

/// A caixa da dica, por cima do gráfico.
fn tip(k: &Kit) -> El {
    let shade = Shadow {
        y: 4.0,
        blur: 16.0,
        color: Color::BLACK.alpha(if k.dark { 0.4 } else { 0.14 }),
        ..Shadow::default()
    };
    let fill = if k.dark { k.c.layer_02 } else { k.c.bg_base };
    col()
        .px(10.0)
        .py(8.0)
        .gap(4.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, k.c.border_base)
        .box_shadow(shade)
}

/// Uma série sozinha acompanha a cor de destaque; várias usam a paleta fixa.
fn colors(k: &Kit, series: usize) -> [Color; 3] {
    if series == 1 {
        [k.c.text_accent; 3]
    } else {
        theme::series(k)
    }
}

/// Uma barra por categoria. A maior mostra o valor sempre; as outras, ao passar o mouse.
pub struct BarChart<'a> {
    label: &'a str,
    bars: &'a [(&'a str, f32)],
    unit: &'a str,
    height: f32,
}

impl<'a> BarChart<'a> {
    pub fn new(label: &'a str, bars: &'a [(&'a str, f32)]) -> Self {
        BarChart {
            label,
            bars,
            unit: "",
            height: 200.0,
        }
    }

    pub fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn build(self, k: &Kit) -> El {
        let color = k.c.text_accent;
        let top = self.bars.iter().map(|b| b.1).fold(0.0, f32::max);
        // A folga é a altura do valor escrito em cima da maior barra.
        let max = round_up(top * 1.15);
        let value = |v: f32| format!("{}{}", number(v, usize::from(max < 1000.0)), self.unit);
        let spoken = self
            .bars
            .iter()
            .fold(self.label.to_owned(), |s, (name, v)| {
                format!("{s}. {name}: {}", value(*v))
            });
        let bars = self.bars.iter().map(|(name, v)| {
            let bar = el()
                .w_frac(0.6)
                .max_w(40.0)
                .h_frac(share(*v, max))
                .corners([4.0, 4.0, 0.0, 0.0])
                .fill(color);
            let label = text(value(*v))
                .font(TextStyle {
                    weight: 500.0,
                    ..TINY
                })
                .pb(4.0);
            col()
                .key(*name)
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .justify_end()
                .items_center()
                .hover_group()
                .child(label.group_opacity(if *v == top { 1.0 } else { 0.0 }, 1.0))
                .child(bar.group_fill(color.mix(k.c.text_base, 0.25)))
        });
        let names = self.bars.iter().map(|(name, _)| {
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_center()
                .child(text(name.to_string()).font(TINY).color(k.c.text_faint))
        });
        plot(k, spoken, self.height, max, self.unit, |shape, _| shape)
            .child(
                row()
                    .pin(Some(LEFT), Some(TOP), Some(0.0), Some(BOTTOM))
                    .a11y_hidden()
                    .children(bars),
            )
            .child(
                row()
                    .pin(Some(LEFT), None, Some(0.0), Some(0.0))
                    .h(16.0)
                    .a11y_hidden()
                    .children(names),
            )
    }
}

/// Partes de um total numa barra só, com legenda e valores. `rest` é o que sobra (livre, vago) e
/// sai em cinza. Até três partes.
pub fn shares(k: &Kit, parts: &[(&str, f32)], rest: (&str, f32), unit: &str) -> El {
    let all: Vec<_> = parts
        .iter()
        .copied()
        .zip(colors(k, parts.len()))
        .chain([(rest, k.c.layer_04)])
        .collect();
    let bar = all
        .iter()
        .map(|((_, v), color)| el().grow(v.max(0.0)).min_w(0.0).radius(4.0).fill(*color));
    let legend = all.iter().map(|((name, v), color)| {
        row()
            .gap(8.0)
            .items_center()
            .child(swatch(*color))
            .child(
                text(name.to_string())
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
            .child(el().grow(1.0))
            .child(text(format!("{}{unit}", number(*v, 1))).font(k.ty.small_medium))
    });
    col()
        .gap(12.0)
        .child(row().h(14.0).gap(2.0).a11y_hidden().children(bar))
        .children(legend)
}

/// A linha miúda de um indicador: só a forma, sem eixo.
pub fn sparkline(k: &Kit, values: &[f32]) -> El {
    let color = k.c.text_accent;
    let max = round_up(values.iter().copied().fold(0.0, f32::max));
    let values = values.to_vec();
    el().w_full()
        .h(36.0)
        .mt(8.0)
        .a11y_hidden()
        .shape_with(move |[w, h], _| {
            area(Shape::new(), &values, max, [0.0, 2.0, w, h - 2.0], color)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_top_is_round_and_covers_the_data() {
        for (top, expected) in [
            (0.0, 1.0),
            (f32::NAN, 1.0),
            (0.7, 1.0),
            (12.4, 20.0),
            (21.0, 25.0),
            (87.0, 100.0),
            (100.0, 100.0),
            (430.0, 500.0),
        ] {
            assert_eq!(round_up(top), expected, "topo {top}");
        }
        assert_eq!(
            (share(f32::NAN, 10.0), share(-3.0, 10.0), share(30.0, 10.0)),
            (0.0, 0.0, 1.0)
        );
    }
}
