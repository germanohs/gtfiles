//! Controles do WinUI 3 desenhados com o painter do egui.
//!
//! Convenções: todo controle é uma função livre que recebe `ui`, lê `pal()`/`accent()` na hora
//! e não guarda estado próprio. Quem edita um valor devolve `Response` (teste `.changed()`) ou
//! `bool` (o valor mudou). Para desabilitar: `enabled_if(ui, condicao, |ui| button(...))`.

use std::ops::RangeInclusive;
use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, CornerRadius, EventFilter, FontFamily, FontId, Frame, Galley, Key, Layout, Margin,
    Painter, Pos2, Rect, Response, RichText, Role, ScrollArea, Sense, Shadow, Shape, Stroke, StrokeKind,
    TextEdit, TextFormat, Ui, Vec2, WidgetInfo,
    epaint::RectShape,
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

use super::i18n::*;
use super::theme::*;
use super::tokens::*;

// ── Auxiliares ──
pub fn cr(r: u8) -> CornerRadius {
    CornerRadius::same(r)
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn galley(ui: &Ui, text: &str, font_id: FontId) -> Arc<Galley> {
    ui.painter().layout_no_wrap(text.to_owned(), font_id, Color32::PLACEHOLDER)
}

/// Uma linha de texto que cabe em `max_w`: o excesso vira "…" e `galley.elided` fica `true`.
pub fn galley_fit(ui: &Ui, text: &str, font_id: FontId, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font_id, Color32::PLACEHOLDER);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(0.0));
    ui.painter().layout_job(job)
}

/// Valor conforme o estado do ponteiro: repouso, hover, pressionado.
pub fn by_state<T>(resp: &Response, rest: T, hover: T, pressed: T) -> T {
    if resp.is_pointer_button_down_on() {
        pressed
    } else if resp.hovered() {
        hover
    } else {
        rest
    }
}

/// Ocupa a largura disponível, menos no passe de medição de popups e diálogos
/// (senão eles abririam com a largura da janela).
pub fn fill_width(ui: &mut Ui) {
    if !ui.is_sizing_pass() {
        ui.set_width(ui.available_width());
    }
}

/// Painter do `ui` e se ele está habilitado. Num trecho desabilitado o egui esmaece tudo que é
/// pintado (multiplica a opacidade por `disabled_alpha`); este painter desfaz isso para o
/// controle pintar os tokens `...Disabled` do WinUI na cor exata.
pub fn control_painter(ui: &Ui) -> (Painter, bool) {
    let mut painter = ui.painter().clone();
    let enabled = ui.is_enabled();
    let alpha = ui.visuals().disabled_alpha();
    if !enabled && alpha > 0.0 {
        painter.set_opacity((painter.opacity() / alpha).min(1.0));
    }
    (painter, enabled)
}

/// Desabilita o que for criado em `add` quando `enabled` é falso, sem abrir um `Ui` filho:
/// funciona no meio de uma linha, inclusive em `horizontal_wrapped`.
/// `enabled_if(ui, tem_selecao, |ui| button(ui, BtnKind::Standard, None, "Excluir")).clicked()`
pub fn enabled_if<R>(ui: &mut Ui, enabled: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut out = None;
    ui.add_enabled(enabled, |ui: &mut Ui| {
        out = Some(add(ui));
        ui.response()
    });
    out.expect("add_enabled sempre executa o widget")
}

/// Anel de foco do WinUI: 1px interno (FocusStrokeColorInner) e 2px externo (FocusStrokeColorOuter).
/// Só aparece quando a navegação é pelo teclado (`focus_visible`).
pub fn focus_ring(ui: &Ui, resp: &Response, radius: u8) {
    if resp.has_focus() && focus_visible() {
        let p = pal();
        let painter = ui.painter();
        painter.rect_stroke(resp.rect, cr(radius + 1), Stroke::new(1.0, p.focus_inner), StrokeKind::Outside);
        painter.rect_stroke(resp.rect.expand(1.0), cr(radius + 3), Stroke::new(2.0, p.focus_outer), StrokeKind::Outside);
    }
}

/// Fundo de controle com a borda de elevação do WinUI (ControlElevationBorderBrush):
/// 1px em volta e uma aresta mais forte embaixo (tema claro) ou em cima (tema escuro).
pub fn control_frame(painter: &Painter, rect: Rect, fill: Color32, elevated: bool) {
    let p = pal();
    painter.rect(rect, cr(RADIUS_CONTROL), fill, Stroke::new(1.0, p.stroke_control), StrokeKind::Inside);
    if elevated {
        let y = if p.dark { rect.top() + 0.5 } else { rect.bottom() - 0.5 };
        painter.hline(rect.left() + 3.0..=rect.right() - 3.0, y, Stroke::new(1.0, p.stroke_control_secondary));
    }
}

// Glifos que fazem parte de um controle são vetoriais: nítidos em qualquer escala e sem depender
// de fonte. Ícones do app (ações, páginas) vêm da fonte de ícones: `icon_text`/`icon_font`.

pub fn check_mark(painter: &Painter, c: Pos2, color: Color32) {
    let pts = vec![c + vec2(-4.5, 0.0), c + vec2(-1.5, 3.0), c + vec2(4.5, -3.5)];
    painter.line(pts, Stroke::new(1.5, color));
}

/// Chevron apontando para `dir` (ex.: `Vec2::DOWN`).
pub fn chevron(painter: &Painter, c: Pos2, dir: Vec2, color: Color32) {
    let perp = dir.rot90() * 4.0;
    let pts = vec![c + perp - dir * 2.0, c + dir * 2.0, c - perp - dir * 2.0];
    painter.line(pts, Stroke::new(1.2, color));
}

pub fn cross(painter: &Painter, c: Pos2, half: f32, color: Color32) {
    let s = Stroke::new(1.2, color);
    painter.line_segment([c + vec2(-half, -half), c + vec2(half, half)], s);
    painter.line_segment([c + vec2(-half, half), c + vec2(half, -half)], s);
}

/// ToolTip do WinUI: raio 4, padding 9,6,9,8, texto de 12px, largura máxima de 320px.
/// `tooltip(button(...), "Explicação")`.
pub fn tooltip(resp: Response, text: &str) -> Response {
    if text.is_empty() {
        return resp;
    }
    let p = pal();
    let frame = Frame::NONE
        .fill(p.bg_flyout)
        .stroke(Stroke::new(1.0, p.stroke_flyout))
        .corner_radius(cr(RADIUS_CONTROL))
        .inner_margin(Margin { left: 9, right: 9, top: 6, bottom: 8 })
        .shadow(Shadow { offset: [0, 4], blur: 8, spread: 0, color: Color32::from_black_alpha(36) });
    let mut tip = egui::Tooltip::for_enabled(&resp);
    tip.popup = tip.popup.frame(frame);
    tip.show(|ui| ui.label(RichText::new(text).size(CAPTION).color(p.text)));
    resp
}

// ── Botões ──
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    /// Ação comum.
    Standard,
    /// Ação principal. No máximo um por tela ou diálogo.
    Accent,
    /// Sem moldura: barras de comando, ações dentro de linhas e cards.
    Subtle,
}

/// Button do WinUI: 32px de altura, raio 4, padding horizontal 11, ícone opcional de 16px.
/// Rótulo que não cabe na largura do `ui` termina em "…" e ganha tooltip com o texto inteiro.
pub fn button(ui: &mut Ui, kind: BtnKind, icon: Option<&str>, label: &str) -> Response {
    button_impl(ui, kind, icon, label, 0.0, label)
}

/// Como `button`, com largura mínima (botões de diálogo e de formulário com larguras iguais).
pub fn button_sized(ui: &mut Ui, kind: BtnKind, icon: Option<&str>, label: &str, min_width: f32) -> Response {
    button_impl(ui, kind, icon, label, min_width, label)
}

/// Botão só de ícone (32×32, sutil). O `tooltip` é obrigatório: é o nome do botão para quem
/// passa o mouse e para leitores de tela.
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip_text: &str) -> Response {
    let resp = button_impl(ui, BtnKind::Subtle, Some(icon), "", 0.0, tooltip_text);
    tooltip(resp, tooltip_text)
}

fn button_impl(ui: &mut Ui, kind: BtnKind, icon: Option<&str>, label: &str, min_width: f32, name: &str) -> Response {
    let (p, a) = (pal(), accent());
    let has_label = !label.is_empty();
    let pad = if has_label { BUTTON_PAD_X } else { SP_S };
    let icon_g = icon.map(|i| galley(ui, i, icon_font(ICON)));
    let icon_w = icon_g.as_ref().map_or(0.0, |g| g.size().x + if has_label { SP_S } else { 0.0 });
    let max_text = (ui.max_rect().width().max(min_width) - 2.0 * pad - icon_w).max(24.0);
    let text_g = has_label.then(|| galley_fit(ui, label, font(BODY), max_text));
    let elided = text_g.as_ref().is_some_and(|g| g.elided);
    let content_w = icon_w + text_g.as_ref().map_or(0.0, |g| g.size().x);
    let size = vec2((content_w + 2.0 * pad).max(CONTROL_H).max(min_width), CONTROL_H);

    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    if ui.is_rect_visible(rect) {
        let (painter, enabled) = control_painter(ui);
        let pressed = resp.is_pointer_button_down_on();
        let fg = match kind {
            BtnKind::Accent if !enabled => {
                painter.rect_filled(rect, cr(RADIUS_CONTROL), p.accent_disabled);
                p.text_on_accent_disabled
            }
            BtnKind::Accent => {
                let fill = by_state(&resp, a.fill, a.fill_hover, a.fill_pressed);
                let border = if pressed { Color32::TRANSPARENT } else { p.stroke_on_accent };
                painter.rect(rect, cr(RADIUS_CONTROL), fill, Stroke::new(1.0, border), StrokeKind::Inside);
                if !pressed {
                    let edge = Stroke::new(1.0, p.stroke_on_accent_secondary);
                    painter.hline(rect.left() + 3.0..=rect.right() - 3.0, rect.bottom() - 0.5, edge);
                }
                if pressed { a.on_accent_secondary } else { a.on_accent }
            }
            BtnKind::Standard if !enabled => {
                control_frame(&painter, rect, p.control_disabled, false);
                p.text_disabled
            }
            BtnKind::Standard => {
                let fill = by_state(&resp, p.control, p.control_secondary, p.control_tertiary);
                control_frame(&painter, rect, fill, !pressed);
                if pressed { p.text_secondary } else { p.text }
            }
            BtnKind::Subtle if !enabled => p.text_disabled,
            BtnKind::Subtle => {
                let fill = by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary);
                painter.rect_filled(rect, cr(RADIUS_CONTROL), fill);
                if pressed { p.text_secondary } else { p.text }
            }
        };
        let mut x = rect.center().x - content_w / 2.0;
        if let Some(g) = icon_g {
            let size = g.size();
            painter.galley(pos2(x, rect.center().y - size.y / 2.0), g, fg);
            x += icon_w.max(size.x);
        }
        if let Some(g) = text_g {
            painter.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        }
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    if elided { tooltip(resp, label) } else { resp }
}

// ── Seleção ──
/// Cores de toggle, checkbox e radio: (fundo, contorno, marca).
fn check_colors(resp: &Response, on: bool, enabled: bool) -> (Color32, Color32, Color32) {
    let (p, a) = (pal(), accent());
    let pressed = resp.is_pointer_button_down_on();
    match (on, enabled) {
        (true, true) => (
            by_state(resp, a.fill, a.fill_hover, a.fill_pressed),
            Color32::TRANSPARENT,
            if pressed { a.on_accent_secondary } else { a.on_accent },
        ),
        (true, false) => (p.accent_disabled, Color32::TRANSPARENT, p.text_on_accent_disabled),
        (false, true) => (
            by_state(resp, p.control_alt, p.control_alt_tertiary, p.control_alt_quarternary),
            if pressed { p.stroke_strong_disabled } else { p.control_strong },
            p.text_secondary,
        ),
        (false, false) => (Color32::TRANSPARENT, p.stroke_strong_disabled, p.text_disabled),
    }
}

fn label_color(enabled: bool) -> Color32 {
    if enabled { pal().text } else { pal().text_disabled }
}

/// Trilho 40×20 com o botão de 12px que cresce para 14 no hover e 17×14 ao pressionar.
fn paint_switch(ui: &Ui, track: Rect, resp: &Response, on: bool) {
    let (painter, enabled) = control_painter(ui);
    let (fill, stroke, knob_color) = check_colors(resp, on, enabled);
    let t = ui.ctx().animate_bool_with_time(resp.id, on, ANIM_FAST);
    painter.rect(track, cr(10), fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
    let knob = by_state(resp, vec2(12.0, 12.0), vec2(14.0, 14.0), vec2(17.0, 14.0));
    let x = egui::lerp(track.left() + 10.0..=track.right() - 10.0, t);
    painter.rect_filled(Rect::from_center_size(pos2(x, track.center().y), knob), cr(7), knob_color);
}

/// ToggleSwitch com o texto do estado ("Ativado"/"Desativado" ou "On"/"Off", conforme o idioma). Use para ligar
/// ou desligar algo com efeito imediato. O texto fica à direita do interruptor; num layout da
/// direita para a esquerda (lado direito de `settings_card`) fica à esquerda, como no Windows.
pub fn toggle_switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (on_text, off_text) = (t("Ativado", "On"), t("Desativado", "Off"));
    let (g_on, g_off) = (galley(ui, on_text, font(BODY)), galley(ui, off_text, font(BODY)));
    let text_w = g_on.size().x.max(g_off.size().x); // largura fixa: nada pula ao alternar
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0 + SP_M + text_w, CONTROL_H), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let state = if *on { on_text } else { off_text };
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), *on, state));
    if ui.is_rect_visible(rect) {
        let text_left = ui.layout().prefer_right_to_left();
        let x = if text_left { rect.right() - 40.0 } else { rect.left() };
        let track = Rect::from_min_size(pos2(x, rect.center().y - 10.0), vec2(40.0, 20.0));
        paint_switch(ui, track, &resp, *on);
        let g = if *on { g_on } else { g_off };
        let tx = if text_left { track.left() - SP_M - g.size().x } else { track.right() + SP_M };
        let (painter, enabled) = control_painter(ui);
        painter.galley(pos2(tx, rect.center().y - g.size().y / 2.0), g, label_color(enabled));
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    resp
}

/// Só o interruptor (40×20), sem texto: para linhas de tabela e cabeçalhos apertados.
/// Ponha um rótulo por perto, porque sozinho ele não diz o que liga.
pub fn toggle_switch_compact(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), *on, ""));
    if ui.is_rect_visible(rect) {
        paint_switch(ui, rect, &resp, *on);
    }
    focus_ring(ui, &resp, 10);
    resp
}

/// CheckBox: caixa de 20px com raio 4. Use para escolhas que só valem depois de confirmar.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let g = galley_fit(ui, label, font(BODY), (ui.max_rect().width() - 20.0 - SP_S).max(24.0));
    let w = 20.0 + if label.is_empty() { 0.0 } else { SP_S + g.size().x };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, CONTROL_H), Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *checked, label));
    if ui.is_rect_visible(rect) {
        let (painter, enabled) = control_painter(ui);
        let (fill, stroke, mark) = check_colors(&resp, *checked, enabled);
        let b = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), Vec2::splat(20.0));
        painter.rect(b, cr(RADIUS_CONTROL), fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
        if *checked {
            check_mark(&painter, b.center(), mark);
        }
        painter.galley(pos2(b.right() + SP_S, rect.center().y - g.size().y / 2.0), g, label_color(enabled));
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    resp
}

/// RadioButton: círculo de 20px; marcado = disco accent com miolo de 12px (14 hover, 10 pressed).
/// Retorna `true` quando o valor mudou. Para duas a oito opções, todas visíveis ao mesmo tempo.
pub fn radio<T: PartialEq>(ui: &mut Ui, current: &mut T, value: T, label: &str) -> bool {
    let g = galley_fit(ui, label, font(BODY), (ui.max_rect().width() - 20.0 - SP_S).max(24.0));
    let (rect, resp) = ui.allocate_exact_size(vec2(20.0 + SP_S + g.size().x, CONTROL_H), Sense::click());
    let selected = *current == value;
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), selected, label));
    if ui.is_rect_visible(rect) {
        let (painter, enabled) = control_painter(ui);
        let (fill, stroke, mark) = check_colors(&resp, selected, enabled);
        let c = pos2(rect.left() + 10.0, rect.center().y);
        painter.circle(c, 9.5, fill, Stroke::new(1.0, stroke));
        if selected {
            painter.circle_filled(c, by_state(&resp, 6.0, 7.0, 5.0), mark);
        }
        painter.galley(pos2(c.x + 10.0 + SP_S, rect.center().y - g.size().y / 2.0), g, label_color(enabled));
    }
    focus_ring(ui, &resp, 10);
    let changed = resp.clicked() && !selected;
    if changed {
        *current = value;
    }
    changed
}

// ── Texto e escolha ──
/// Moldura de TextBox em volta de qualquer `TextEdit` (senha, multilinha, largura própria):
/// borda de 1px com a base mais forte; no foco, fundo "input active" e linha accent de 2px.
/// O `desired_width` do `TextEdit` é a largura externa do campo.
pub fn text_field(ui: &mut Ui, edit: TextEdit<'_>) -> Response {
    text_field_padded(ui, edit, 0)
}

/// Como `text_field`, reservando `extra_right` px à direita para algo desenhado por cima
/// do campo (a lupa da busca, os botões do NumberBox).
pub fn text_field_padded(ui: &mut Ui, edit: TextEdit<'_>, extra_right: i8) -> Response {
    let (p, a) = (pal(), accent());
    let bg = ui.painter().add(Shape::Noop);
    // Margem vertical calculada para centralizar uma linha de texto nos 32px do controle.
    let m = ((CONTROL_H - ui.text_style_height(&egui::TextStyle::Body)) / 2.0).floor() as i8;
    let resp = edit
        .frame(Frame::NONE.inner_margin(Margin { left: 10, right: 6 + extra_right, top: m, bottom: m }))
        .min_size(vec2(0.0, CONTROL_H))
        .show(ui)
        .response
        .response;
    let rect = resp.rect;
    let (painter, enabled) = control_painter(ui);
    let focused = resp.has_focus();
    let (fill, line) = if !enabled {
        (p.control_disabled, Stroke::new(1.0, p.stroke_control))
    } else if focused {
        (p.control_input_active, Stroke::new(2.0, a.fill))
    } else if resp.hovered() {
        (p.control_secondary, Stroke::new(1.0, p.control_strong))
    } else {
        (p.control, Stroke::new(1.0, p.control_strong))
    };
    let y = rect.bottom() - line.width / 2.0;
    let frame = RectShape::new(rect, cr(RADIUS_CONTROL), fill, Stroke::new(1.0, p.stroke_control), StrokeKind::Inside);
    let underline = Shape::line_segment([pos2(rect.left() + 2.0, y), pos2(rect.right() - 2.0, y)], line);
    painter.set(bg, Shape::Vec(vec![frame.into(), underline]));
    resp
}

/// Largura pedida, limitada ao espaço que existe (janela estreita não corta o campo).
fn fit_width(ui: &Ui, width: f32, min: f32) -> f32 {
    width.min(ui.available_width()).max(min)
}

/// TextBox de uma linha com texto de dica.
pub fn text_box(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let w = fit_width(ui, width, 64.0);
    text_field(ui, TextEdit::singleline(text).hint_text(hint).desired_width(w))
}

/// Caixa de busca (AutoSuggestBox sem sugestões): TextBox com a lupa à direita e, quando há
/// texto, um botão para limpar. `.changed()` avisa que o texto mudou (inclusive ao limpar).
pub fn search_box(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let has_text = !text.is_empty();
    let w = fit_width(ui, width, 96.0);
    let edit = TextEdit::singleline(text).hint_text(hint).desired_width(w);
    let mut resp = text_field_padded(ui, edit, if has_text { 50 } else { 24 });
    let p = pal();
    let (painter, enabled) = control_painter(ui);
    let fg = if enabled { p.text_secondary } else { p.text_disabled };
    let c = pos2(resp.rect.right() - 17.0, resp.rect.center().y - 1.0);
    painter.circle_stroke(c, 4.5, Stroke::new(1.2, fg));
    painter.line_segment([c + vec2(3.2, 3.2), c + vec2(6.5, 6.5)], Stroke::new(1.2, fg));
    if has_text && enabled {
        let rect = Rect::from_center_size(pos2(resp.rect.right() - 44.0, resp.rect.center().y), Vec2::splat(24.0));
        let clear = ui.interact(rect, resp.id.with("limpar"), Sense::CLICK);
        clear.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Limpar", "Clear")));
        painter.rect_filled(rect, cr(RADIUS_CONTROL), by_state(&clear, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary));
        cross(&painter, rect.center(), 4.0, fg);
        if clear.clicked() {
            text.clear();
            resp.mark_changed();
            resp.request_focus();
        }
    }
    resp
}

/// Texto de um número: até três casas decimais, sem zeros sobrando; vírgula decimal em português.
pub fn number_text(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    if decimal_comma() { s.replace('.', ",") } else { s.to_owned() }
}

/// Número com casas fixas, para tabelas e cards: `number_fixed(3.7, 1)` dá "3,7" em português e
/// "3.7" em inglês, como o NumberBox.
pub fn number_fixed(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if decimal_comma() { s.replace('.', ",") } else { s }
}

fn parse_number(text: &str) -> Option<f64> {
    // Em inglês a vírgula só separa milhares (1,500.5); em português ela é a decimal (1,5).
    let s = text.trim();
    let s = if decimal_comma() { s.replace(',', ".") } else { s.replace(',', "") };
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// NumberBox com os botões de passo dentro da caixa (`SpinButtonPlacementMode="Inline"`):
/// campo de no mínimo 120px e dois botões de 32×24 à direita. O número digitado vale ao sair
/// do campo ou com Enter (Esc desfaz); com foco, as setas para cima e para baixo aplicam o
/// passo. O valor fica sempre dentro de `range`. Retorna `true` quando o valor mudou.
pub fn number_box(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut f64,
    range: RangeInclusive<f64>,
    step: f64,
    width: f32,
) -> bool {
    let p = pal();
    let (min, max) = (range.start().min(*range.end()), range.start().max(*range.end()));
    let id = ui.make_persistent_id(id_salt);
    let old = if value.is_finite() { *value } else { min };

    // O texto em edição fica na memória do egui só enquanto o campo tem foco.
    let pending = ui.data_mut(|d| d.remove_temp::<String>(id));
    let had_pending = pending.is_some();
    let mut text = pending.unwrap_or_else(|| number_text(old));
    let w = fit_width(ui, width, 120.0); // NumberBoxMinWidth
    // 70 + 6 da margem do campo = 76px à direita para os botões: 4 + 32 + 4 + 32 + 4.
    let field = text_field_padded(ui, TextEdit::singleline(&mut text).id(id).desired_width(w), 70);

    let mut new = old;
    let mut shown = old; // o número que está na caixa, mesmo ainda não confirmado
    if field.has_focus() {
        shown = parse_number(&text).map_or(old, |v| v.clamp(min, max));
        let dir = ui.input(|i| i.num_presses(Key::ArrowUp) as f64 - i.num_presses(Key::ArrowDown) as f64);
        if dir != 0.0 {
            new = (shown + dir * step).clamp(min, max);
            shown = new;
            text = number_text(new);
        }
        ui.data_mut(|d| d.insert_temp(id, text));
    } else if had_pending && !ui.input(|i| i.key_pressed(Key::Escape)) {
        new = parse_number(&text).map_or(old, |v| v.clamp(min, max));
        shown = new;
    }

    let (painter, ui_enabled) = control_painter(ui);
    let mut right = field.rect.right() - 4.0;
    // Da direita para a esquerda: diminuir, aumentar (no WinUI o de aumentar vem primeiro).
    for (up, key) in [(false, "dec"), (true, "inc")] {
        let name = if up { t("Aumentar", "Increase") } else { t("Diminuir", "Decrease") };
        let rect = Rect::from_min_max(pos2(right - 32.0, field.rect.top() + 4.0), pos2(right, field.rect.bottom() - 4.0));
        right = rect.left() - 4.0;
        // No limite da faixa o botão fica desabilitado, mas continua recebendo o clique para
        // este não cair no campo de texto que está por baixo.
        let enabled = ui_enabled && if up { shown < max } else { shown > min };
        let resp = ui.interact(rect, id.with(key), Sense::CLICK);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
        if enabled && resp.clicked() {
            new = (shown + if up { step } else { -step }).clamp(min, max);
        }
        if ui.is_rect_visible(rect) {
            let pressed = resp.is_pointer_button_down_on();
            let (fill, fg) = if !enabled {
                (p.control_disabled, p.text_disabled)
            } else {
                let fill = by_state(&resp, p.control, p.control_secondary, p.control_tertiary);
                (fill, if pressed { p.text_secondary } else { p.text })
            };
            control_frame(&painter, rect, fill, enabled && !pressed);
            chevron(&painter, rect.center(), if up { Vec2::UP } else { Vec2::DOWN }, fg);
        }
    }

    let changed = new != old || !value.is_finite();
    *value = new;
    changed
}

/// ComboBox para o caso comum: uma lista de textos e o índice escolhido.
/// Retorna `true` quando a escolha mudou.
pub fn combo_box<T: AsRef<str>>(ui: &mut Ui, id_salt: &str, selected: &mut usize, items: &[T], width: f32) -> bool {
    let mut changed = false;
    let current = items.get(*selected).map_or("", |t| t.as_ref());
    combo_box_with(ui, id_salt, current, width, |ui| {
        for (i, item) in items.iter().enumerate() {
            if combo_item(ui, *selected == i, item.as_ref()).clicked() && *selected != i {
                *selected = i;
                changed = true;
            }
        }
    });
    changed
}

/// ComboBox com conteúdo livre: 32px de altura, lista em flyout de raio 8.
/// Preencha com `combo_item`; o popup fecha sozinho quando um item é clicado.
pub fn combo_box_with<R>(
    ui: &mut Ui,
    id_salt: &str,
    selected_text: &str,
    width: f32,
    add_items: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let w = fit_width(ui, width, 64.0);
    // O egui corta o texto pela largura disponível, não pela pedida: daí o `allocate_ui`.
    ui.allocate_ui(vec2(w, CONTROL_H), |ui| {
        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(selected_text)
            .width(w)
            .truncate()
            .icon(|ui, rect, _visuals, _open| chevron(ui.painter(), rect.center(), Vec2::DOWN, pal().text_secondary))
            .show_ui(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                add_items(ui)
            })
            .inner
    })
    .inner
}

/// Slider: trilho de 4px, parte preenchida accent, botão de 22px com miolo accent.
/// Com foco, as setas esquerda/direita ajustam 1% da faixa.
pub fn slider(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, width: f32) -> Response {
    let (lo, hi) = (range.start().min(*range.end()), range.start().max(*range.end()));
    let usable = hi > lo; // falso também quando algum limite é NaN
    let size = vec2(fit_width(ui, width, 64.0), CONTROL_H);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 22.0, 4.0));
    let mut new = if value.is_finite() { *value } else { lo };
    if usable {
        if let Some(pos) = resp.interact_pointer_pos() {
            new = egui::remap_clamp(pos.x, track.x_range(), lo..=hi);
        }
        if resp.has_focus() {
            // As setas ajustam o valor em vez de levar o foco para o controle vizinho.
            let filter = EventFilter { horizontal_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
            let presses = ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
            new += presses * (hi - lo) / 100.0;
        }
        new = new.clamp(lo, hi);
        if new != *value {
            *value = new;
            resp.mark_changed();
        }
    }
    resp.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, ""));
    if ui.is_rect_visible(rect) {
        let (p, a) = (pal(), accent());
        let (painter, enabled) = control_painter(ui);
        let x = if usable { egui::remap_clamp(*value, lo..=hi, track.x_range()) } else { track.left() };
        let thumb = pos2(x, rect.center().y);
        let (rail, fill) = if enabled {
            (p.control_strong, by_state(&resp, a.fill, a.fill_hover, a.fill_pressed))
        } else {
            (p.control_strong_disabled, p.accent_disabled)
        };
        painter.rect_filled(track, cr(2), rail);
        painter.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), cr(2), fill);
        painter.circle(thumb, 10.5, p.control_solid, Stroke::new(1.0, p.stroke_control_secondary));
        // Miolo de 12px: escala 0,86 em repouso, 1,167 no hover (e desabilitado), 0,71 pressionado.
        let target = if enabled { by_state(&resp, 5.2, 7.0, 4.3) } else { 7.0 };
        let inner = ui.ctx().animate_value_with_time(resp.id, target, ANIM_FASTER);
        painter.circle_filled(thumb, inner, fill);
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    resp
}

// ── Listas e menus ──
/// Linha clicável: realce arredondado com 2px de folga em cima e embaixo, pílula accent quando
/// selecionada, ícone, rótulo (cortado com "…" e tooltip se não couber) e texto à direita.
fn row(ui: &mut Ui, selected: bool, icon: Option<&str>, label: &str, trailing: &str, height: f32) -> Response {
    let (p, a) = (pal(), accent());
    let trail_g = (!trailing.is_empty()).then(|| galley(ui, trailing, font(CAPTION)));
    let icon_w = if icon.is_some() { ICON + SP_M } else { 0.0 };
    let fixed_w = SP_M + icon_w + trail_g.as_ref().map_or(0.0, |g| g.size().x + SP_XL) + SP_M;
    // No passe de medição de um popup, peça só o necessário: senão o menu abre com a largura da janela.
    let sizing = ui.is_sizing_pass();
    let avail = ui.available_width();
    let label_w = if sizing { f32::INFINITY } else { (avail - fixed_w).max(24.0) };
    let label_g = galley_fit(ui, label, font(BODY), label_w);
    let elided = label_g.elided;
    let w = if sizing { fixed_w + label_g.size().x } else { avail.max(fixed_w + 24.0) };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::ListItem, ui.is_enabled(), selected, label));
    if ui.is_rect_visible(rect) {
        let (painter, enabled) = control_painter(ui);
        let painter = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
        let bg = if selected {
            by_state(&resp, p.subtle, p.subtle_tertiary, p.subtle)
        } else {
            by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary)
        };
        painter.rect_filled(rect.shrink2(vec2(0.0, 2.0)), cr(RADIUS_CONTROL), bg);
        if selected {
            // Indicador de seleção: pílula accent de 3×16.
            let pill = Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 16.0));
            painter.rect_filled(pill, cr(2), if enabled { a.fill } else { p.accent_disabled });
        }
        let fg = label_color(enabled);
        let cy = rect.center().y;
        let mut x = rect.left() + SP_M;
        if let Some(icon) = icon {
            let g = galley(ui, icon, icon_font(ICON));
            painter.galley(pos2(x + (ICON - g.size().x) / 2.0, cy - g.size().y / 2.0), g, fg);
            x += icon_w;
        }
        painter.galley(pos2(x, cy - label_g.size().y / 2.0), label_g, fg);
        if let Some(g) = trail_g {
            let color = if enabled { p.text_secondary } else { p.text_disabled };
            painter.galley(pos2(rect.right() - SP_M - g.size().x, cy - g.size().y / 2.0), g, color);
        }
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    if elided { tooltip(resp, label) } else { resp }
}

/// Item de lista (ListViewItem): passo de 40px, realce sutil no hover e pílula accent quando
/// selecionado. Use dentro de `list_view`, que cuida da rolagem e do espaçamento.
pub fn list_item(ui: &mut Ui, selected: bool, icon: Option<&str>, label: &str) -> Response {
    row(ui, selected, icon, label, "", LIST_ITEM_H)
}

/// Item de ComboBox (passo de 36px). Use dentro de `combo_box_with`.
pub fn combo_item(ui: &mut Ui, selected: bool, label: &str) -> Response {
    row(ui, selected, None, label, "", ITEM_H)
}

/// Item de menu (passo de 32px) com atalho de teclado opcional à direita.
/// Use dentro de `menu` ou `context_menu`; o menu fecha sozinho ao clicar.
pub fn menu_item(ui: &mut Ui, icon: Option<&str>, label: &str, shortcut: &str) -> Response {
    row(ui, false, icon, label, shortcut, MENU_ITEM_H)
}

/// ListView rolável e virtualizada: só as linhas visíveis são montadas, então serve para
/// dezenas de milhares de itens. `add_row(ui, indice)` desenha uma linha de 40px (`list_item`).
/// Ocupa toda a altura e largura que sobrarem no `ui`.
pub fn list_view(ui: &mut Ui, id_salt: &str, count: usize, mut add_row: impl FnMut(&mut Ui, usize)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0; // o passo de 40px já inclui a folga entre itens
        ScrollArea::vertical().id_salt(id_salt).auto_shrink([false, false]).show_rows(
            ui,
            LIST_ITEM_H,
            count,
            |ui, range| range.for_each(|i| add_row(ui, i)),
        );
    });
}

fn menu_body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.set_min_width(120.0);
    add(ui)
}

/// MenuFlyout aberto pelo clique em `anchor` (um botão): `menu(&resp, |ui| { menu_item(...); })`.
/// Chame todo frame, logo depois de criar o botão.
pub fn menu<R>(anchor: &Response, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    egui::Popup::menu(anchor).show(|ui| menu_body(ui, add)).map(|r| r.inner)
}

/// Menu de contexto (clique com o botão direito em `target`).
pub fn context_menu<R>(target: &Response, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    egui::Popup::context_menu(target).show(|ui| menu_body(ui, add)).map(|r| r.inner)
}

/// Deixa uma tabela do egui (`egui_extras::TableBuilder`) no padrão: linha selecionada e hover com
/// o preenchimento sutil (retangular, de ponta a ponta), sem zebra, 4px entre linhas de `ITEM_H`.
/// Vale para o resto do `ui`: chame dentro de `ui.scope(|ui| { list_style(ui); ...tabela... })`.
pub fn list_style(ui: &mut Ui) {
    let p = pal();
    ui.spacing_mut().item_spacing.y = 4.0;
    let v = ui.visuals_mut();
    v.selection.bg_fill = p.subtle;
    v.widgets.hovered.bg_fill = p.subtle_tertiary;
    v.striped = false;
}

/// Começo da primeira célula de uma linha de tabela: recuo de 12px e a pílula accent quando a
/// linha está selecionada. `row.col(|ui| { row_lead(ui, sel); ui.label(nome); });`
pub fn row_lead(ui: &mut Ui, selected: bool) {
    if selected {
        let r = ui.max_rect();
        let pill = Rect::from_center_size(pos2(r.left() + 1.5, r.center().y), vec2(3.0, 16.0));
        ui.painter().rect_filled(pill, cr(2), accent().fill);
    }
    ui.add_space(SP_M);
}

/// SelectorBar: troca de visão dentro da página. Só texto, com a pílula accent sob o item atual;
/// quebra de linha quando não cabe. Retorna `true` quando a seleção mudou.
pub fn selector_bar(ui: &mut Ui, items: &[&str], selected: &mut usize) -> bool {
    let (p, a) = (pal(), accent());
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(SP_S, 0.0);
        for (i, item) in items.iter().enumerate() {
            let g = galley(ui, item, font(BODY));
            let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 2.0 * SP_M, ITEM_H), Sense::click());
            let is_sel = *selected == i;
            resp.widget_info(|| WidgetInfo::selected(Role::Tab, ui.is_enabled(), is_sel, *item));
            if ui.is_rect_visible(rect) {
                let (painter, enabled) = control_painter(ui);
                let fg = if !enabled {
                    p.text_disabled
                } else if is_sel {
                    p.text
                } else {
                    by_state(&resp, p.text, p.text_secondary, p.text_tertiary)
                };
                // SelectorBarItemPadding 12,10,12,7: o texto fica 1,5px acima do centro.
                painter.galley(rect.center() - g.size() / 2.0 - vec2(0.0, 1.5), g, fg);
                if is_sel {
                    let pill = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 2.5), vec2(16.0, 3.0));
                    painter.rect_filled(pill, cr(2), if enabled { a.fill } else { p.accent_disabled });
                }
            }
            focus_ring(ui, &resp, RADIUS_CONTROL);
            if resp.clicked() && !is_sel {
                *selected = i;
                changed = true;
            }
        }
    });
    changed
}

// ── Progresso e status ──
/// ProgressBar: trilho de 1px e indicador accent de 3px, para trabalho que não bloqueia a tela.
/// `None` = indeterminado (anima e por isso repinta sem parar: mostre só enquanto houver trabalho).
pub fn progress_bar(ui: &mut Ui, fraction: Option<f32>, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(fit_width(ui, width, 16.0), 4.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let (p, a) = (pal(), accent());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let cy = rect.center().y;
        painter.hline(rect.x_range(), cy, Stroke::new(1.0, p.control_strong));
        let (x0, x1) = match fraction {
            Some(f) => (rect.left(), rect.left() + rect.width() * f.clamp(0.0, 1.0)),
            None => {
                ui.ctx().request_repaint();
                let t = (ui.input(|i| i.time) % 1.8 / 1.8) as f32;
                let x = rect.left() + rect.width() * (t * 1.4 - 0.4);
                (x, x + rect.width() * 0.4)
            }
        };
        if x1 > x0 {
            painter.rect_filled(Rect::from_min_max(pos2(x0, cy - 1.5), pos2(x1, cy + 1.5)), cr(2), a.fill);
        }
    }
    resp
}

/// ProgressRing: anel accent com traço de 1/8 do tamanho (16, 32 ou 64px), para quando a área
/// fica esperando o resultado. `None` gira (repinta sem parar).
pub fn progress_ring(ui: &mut Ui, fraction: Option<f32>, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let stroke_w = (size / 8.0).max(2.0);
        let radius = (size - stroke_w) / 2.0;
        let (start, sweep) = match fraction {
            Some(f) => (-std::f32::consts::FRAC_PI_2, std::f32::consts::TAU * f.clamp(0.0, 1.0)),
            None => {
                ui.ctx().request_repaint();
                let t = ui.input(|i| i.time) as f32;
                (t * 5.0, std::f32::consts::PI * (1.0 + 0.5 * (t * 2.0).sin()))
            }
        };
        let n = 48;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| rect.center() + radius * Vec2::angled(start + sweep * i as f32 / n as f32))
            .collect();
        ui.painter().line(pts, Stroke::new(stroke_w, accent().fill));
    }
    resp
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

/// InfoBar: mensagem de status no fluxo da página (não bloqueia). Mínimo de 48px, ícone de
/// severidade, título em semibold e mensagem ao lado; se não couberem na mesma linha, a mensagem
/// desce e quebra. Retorna `true` se o usuário fechou.
pub fn info_bar(ui: &mut Ui, severity: Severity, title: &str, message: &str, closable: bool) -> bool {
    let (p, a) = (pal(), accent());
    let (bg, icon_bg) = match severity {
        // SystemFillColorAttention: accent claro no tema escuro, SystemAccentColor no claro.
        Severity::Info => (p.attention_bg, if p.dark { a.fill } else { a.base }),
        Severity::Success => (p.success_bg, p.success),
        Severity::Warning => (p.caution_bg, p.caution),
        Severity::Error => (p.critical_bg, p.critical),
    };
    let fmt = |family| TextFormat { font_id: FontId::new(BODY, family), color: p.text, line_height: Some(20.0), ..Default::default() };
    let mut closed = false;
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0, p.stroke_card))
        .corner_radius(cr(RADIUS_CONTROL))
        .inner_margin(Margin { left: 16, right: 5, top: 0, bottom: 0 })
        .show(ui, |ui| {
            fill_width(ui);
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let (r, _) = ui.allocate_exact_size(vec2(ICON, 48.0), Sense::hover());
                let (c, s) = (r.center(), Stroke::new(1.5, on_color(icon_bg)));
                let painter = ui.painter();
                painter.circle_filled(c, 8.0, icon_bg);
                match severity {
                    Severity::Info => {
                        painter.line_segment([c + vec2(0.0, -0.5), c + vec2(0.0, 3.5)], s);
                        painter.circle_filled(c + vec2(0.0, -3.5), 1.0, s.color);
                    }
                    Severity::Warning => {
                        painter.line_segment([c + vec2(0.0, -4.0), c + vec2(0.0, 1.0)], s);
                        painter.circle_filled(c + vec2(0.0, 3.5), 1.0, s.color);
                    }
                    Severity::Success => {
                        painter.line(vec![c + vec2(-3.5, 0.0), c + vec2(-1.0, 2.5), c + vec2(3.5, -2.5)], s);
                    }
                    Severity::Error => cross(painter, c, 2.5, s.color),
                }
                ui.add_space(14.0);
                let text_w = (ui.available_width() - if closable { 38.0 + SP_S } else { SP_M }).max(40.0);
                ui.vertical(|ui| {
                    if !ui.is_sizing_pass() {
                        ui.set_width(text_w);
                    }
                    ui.add_space(14.0);
                    let title_w = galley(ui, title, FontId::new(BODY, semibold())).size().x;
                    let message_w = galley(ui, message, font(BODY)).size().x;
                    let one_line = title.is_empty() || message.is_empty() || title_w + SP_M + message_w <= text_w;
                    let mut job = LayoutJob::default();
                    if !title.is_empty() {
                        job.append(title, 0.0, fmt(semibold()));
                    }
                    if one_line {
                        job.append(message, if title.is_empty() { 0.0 } else { SP_M }, fmt(FontFamily::Proportional));
                        ui.label(job);
                    } else {
                        ui.label(job);
                        ui.add_space(SP_XS);
                        ui.label(LayoutJob::single_section(message.to_owned(), fmt(FontFamily::Proportional)));
                    }
                    ui.add_space(14.0);
                });
                if closable {
                    let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 48.0), Sense::click());
                    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Fechar", "Close")));
                    let hover = by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary);
                    let square = Rect::from_center_size(rect.center(), Vec2::splat(32.0));
                    ui.painter().rect_filled(square, cr(RADIUS_CONTROL), hover);
                    cross(ui.painter(), rect.center(), 4.5, p.text);
                    closed = resp.clicked();
                    focus_ring(ui, &resp.with_new_rect(square), RADIUS_CONTROL);
                }
            });
        });
    closed
}

/// Etiqueta compacta (20px, raio 4) para estado ou contagem. `color` dá o tom do texto e do
/// fundo: `pal().success`, `pal().caution`, `pal().critical`, `accent().text` (destaque) ou
/// `pal().text_secondary` (neutro).
pub fn tag(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = galley(ui, text, FontId::new(CAPTION, semibold()));
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 2.0 * SP_S, 20.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, cr(RADIUS_CONTROL), color.gamma_multiply(if is_dark() { 0.18 } else { 0.12 }));
        ui.painter().galley(rect.center() - g.size() / 2.0, g, color);
    }
    resp
}

/// Linha divisória de 1px (DividerStrokeColorDefault).
pub fn divider(ui: &mut Ui) {
    let w = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, pal().stroke_divider));
}

// ── Superfícies ──
/// Card: CardBackgroundFillColorDefault + contorno de 1px, raio 4, padding 16.
pub fn card_frame() -> Frame {
    let p = pal();
    Frame::NONE
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.stroke_card))
        .corner_radius(cr(RADIUS_CONTROL))
        .inner_margin(Margin::same(16))
}

/// Card que ocupa toda a largura disponível. O conteúdo é sempre alinhado à esquerda, mesmo
/// dentro de `ui.columns` (cujo layout justificado espalharia as letras do texto).
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame()
        .show(ui, |ui| {
            fill_width(ui);
            ui.with_layout(Layout::top_down(Align::Min), add).inner
        })
        .inner
}

/// SettingsCard: ícone de 20px, título e descrição à esquerda, um controle à direita.
/// Com o card em 476px de largura ou menos (janela de até 500px), o controle desce para baixo do
/// texto; com menos de 286px o ícone some.
/// O lado direito é montado da direita para a esquerda: com dois controles, o primeiro
/// adicionado fica na ponta direita.
pub fn settings_card<R>(
    ui: &mut Ui,
    icon: Option<&str>,
    title: &str,
    description: &str,
    add_control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let outer_w = ui.available_width();
    let icon = icon.filter(|_| outer_w >= 286.0);
    let indent = if icon.is_some() { 42.0 } else { 0.0 }; // 2 + ícone de 20 + 20
    card_frame()
        .show(ui, |ui| {
            fill_width(ui);
            ui.set_min_height(36.0); // 68 de altura mínima com o padding
            let header = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if let Some(icon) = icon {
                    ui.add_space(2.0);
                    ui.add_sized([20.0, 20.0], egui::Label::new(icon_text(icon, 20.0)));
                    ui.add_space(20.0);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if description.is_empty() {
                        ui.add_space(8.0); // centraliza a linha única nos 36px
                    }
                    ui.label(body(title));
                    if !description.is_empty() {
                        ui.label(caption(description));
                    }
                });
            };
            if outer_w <= 476.0 {
                ui.spacing_mut().item_spacing.y = SP_S;
                ui.horizontal(header);
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    add_control(ui)
                })
                .inner
            } else {
                egui::Sides::new().shrink_left().height(36.0).show(ui, header, add_control).1
            }
        })
        .inner
}

/// Grupo de configurações: cabeçalho em BodyStrong e os cards colados (4px entre eles).
pub fn settings_group<R>(ui: &mut Ui, title: &str, add_cards: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(SP_S);
    ui.label(body_strong(title));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = SP_XS;
        add_cards(ui)
    })
    .inner
}

/// Expander: cabeçalho de 48px que abre uma área de conteúdo logo abaixo.
/// O estado aberto/fechado fica na memória do egui, identificado por `id_salt`.
pub fn expander<R>(
    ui: &mut Ui,
    id_salt: &str,
    title: &str,
    default_open: bool,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let head = ExpanderHead { icon: None, title, description: "", height: 48.0 };
    expander_impl(ui, id_salt, head, default_open, add_body)
}

/// SettingsExpander: um `settings_card` que abre opções relacionadas logo abaixo, alinhadas ao
/// título. É o expander das páginas de configurações (mesma altura, ícone e descrição dos cards).
pub fn settings_expander<R>(
    ui: &mut Ui,
    id_salt: &str,
    icon: Option<&str>,
    title: &str,
    description: &str,
    default_open: bool,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let head = ExpanderHead { icon, title, description, height: 68.0 };
    expander_impl(ui, id_salt, head, default_open, add_body)
}

struct ExpanderHead<'a> {
    icon: Option<&'a str>,
    title: &'a str,
    description: &'a str,
    height: f32,
}

fn expander_impl<R>(
    ui: &mut Ui,
    id_salt: &str,
    head: ExpanderHead<'_>,
    default_open: bool,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let p = pal();
    let id = ui.make_persistent_id(id_salt);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, default_open);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = if ui.is_sizing_pass() { 240.0 } else { ui.available_width() };
        let icon = head.icon.filter(|_| w >= 286.0);
        let indent = if icon.is_some() { 42.0 } else { 0.0 }; // como no `settings_card`
        let text_w = (w - 1.0 - SP_L - indent - 48.0).max(24.0);
        let title_g = galley_fit(ui, head.title, font(BODY), text_w);
        let desc_g = (!head.description.is_empty())
            .then(|| ui.painter().layout(head.description.to_owned(), font(CAPTION), Color32::PLACEHOLDER, text_w));
        let title_h = title_g.size().y.max(20.0); // linha de 20px, como nos rótulos do `settings_card`
        let text_h = title_h + desc_g.as_ref().map_or(0.0, |g| g.size().y);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, head.height.max(text_h + 2.0 * SP_L)), Sense::click());
        if resp.clicked() {
            state.toggle(ui);
        }
        let open = state.openness(ui.ctx());
        resp.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), open > 0.5, head.title));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let radius = if open > 0.0 { CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 } } else { cr(RADIUS_CONTROL) };
            painter.rect(rect, radius, p.card, Stroke::new(1.0, p.stroke_card), StrokeKind::Inside);
            if let Some(icon) = icon {
                let g = galley(ui, icon, icon_font(20.0));
                painter.galley(pos2(rect.left() + 1.0 + SP_L + 12.0, rect.center().y) - g.size() / 2.0, g, p.text);
            }
            let text_pos = pos2(rect.left() + 1.0 + SP_L + indent, rect.center().y - text_h / 2.0); // 1 = contorno
            painter.galley(text_pos + vec2(0.0, (title_h - title_g.size().y) / 2.0), title_g, p.text);
            if let Some(g) = desc_g {
                painter.galley(text_pos + vec2(0.0, title_h), g, p.text_secondary);
            }
            let c = pos2(rect.right() - SP_S - 16.0, rect.center().y);
            let hover = by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary);
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(32.0)), cr(RADIUS_CONTROL), hover);
            chevron(painter, c, if open > 0.5 { Vec2::UP } else { Vec2::DOWN }, p.text);
        }
        focus_ring(ui, &resp, RADIUS_CONTROL);
        state
            .show_body_unindented(ui, |ui| {
                Frame::NONE
                    .fill(p.card_secondary)
                    .stroke(Stroke::new(1.0, p.stroke_card))
                    .corner_radius(CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 })
                    .inner_margin(Margin { left: (SP_L + indent) as i8, ..Margin::same(16) })
                    .show(ui, |ui| {
                        fill_width(ui);
                        ui.spacing_mut().item_spacing.y = SP_S;
                        add_body(ui)
                    })
                    .inner
            })
            .map(|r| r.inner)
    })
    .inner
}
