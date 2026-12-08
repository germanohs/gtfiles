//! Estrutura da janela no padrão WinUI 3: NavigationView adaptável à largura,
//! camada de conteúdo, página com margens responsivas e ContentDialog.

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers, Order, PointerButton, Rect,
    Response, Role, ScrollArea, Sense, Stroke, Ui, UiBuilder, WidgetInfo, emath::easing, pos2, vec2,
};

use super::theme::*;
use super::tokens::*;
use super::widgets::*;

/// Primeira chamada de `App::ui`: sincroniza o tema (`sync`) e pinta a camada base da janela.
/// Sem isto a janela fica com a cor de limpeza do eframe (cinza translúcido).
pub fn begin(ui: &mut Ui) {
    sync(ui.ctx());
    ui.painter().rect_filled(ui.max_rect(), CornerRadius::ZERO, pal().bg_base);
}

/// Tamanho inicial da janela: `default`, ou o que vier em `FLUENT_SIZE=LARGURAxALTURA`
/// (para testar o app em vários tamanhos sem mexer no código).
/// `ViewportBuilder::default().with_inner_size(fluent::initial_size([1100.0, 720.0]))`
pub fn initial_size(default: [f32; 2]) -> [f32; 2] {
    let parse = |v: String| {
        let (w, h) = v.split_once('x')?;
        Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
    };
    std::env::var("FLUENT_SIZE").ok().and_then(parse).unwrap_or(default)
}

// ── NavigationView ──
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavMode {
    /// < 641px: sem painel fixo; só o botão de menu, que abre o painel por cima.
    Minimal,
    /// De 641 a 1007px: trilho de ícones de 48px.
    Compact,
    /// >= 1008px: painel aberto com ícone e rótulo.
    Expanded,
}

pub fn nav_mode(window_width: f32) -> NavMode {
    if window_width >= BP_EXPANDED {
        NavMode::Expanded
    } else if window_width >= BP_COMPACT {
        NavMode::Compact
    } else {
        NavMode::Minimal
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NavItem<'a, P> {
    pub page: P,
    pub icon: &'a str,
    pub label: &'a str,
}

/// Estado do painel de navegação. Guarde no struct do app; persista `collapsed`
/// se quiser lembrar a escolha do usuário entre execuções.
#[derive(Debug, Clone, Copy, Default)]
pub struct NavState {
    /// O usuário recolheu o painel numa janela larga.
    pub collapsed: bool,
    /// Painel aberto por cima do conteúdo (modos Compact e Minimal).
    pub overlay: bool,
}

fn hamburger(ui: &mut Ui) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, ITEM_H), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Menu"));
    let painter = ui.painter();
    painter.rect_filled(rect, cr(RADIUS_CONTROL), by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary));
    for dy in [-5.0, 0.0, 5.0] {
        let y = rect.center().y + dy;
        painter.hline(rect.center().x - 8.0..=rect.center().x + 8.0, y, Stroke::new(1.0, p.text));
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    resp
}

/// Item de navegação: 36px, ícone de 16px numa caixa de 40px, rótulo que some no modo compacto
/// (vira tooltip) e pílula accent de 3×16 quando selecionado.
fn nav_row(ui: &mut Ui, icon: &str, label: &str, selected: bool, open: f32) -> Response {
    let (p, a) = (pal(), accent());
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ITEM_H), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let bg = if selected {
            by_state(&resp, p.subtle, p.subtle_tertiary, p.subtle)
        } else {
            by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary)
        };
        painter.rect_filled(rect, cr(RADIUS_CONTROL), bg);
        if selected {
            let pill = Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 16.0));
            painter.rect_filled(pill, cr(2), a.fill);
        }
        let cy = rect.center().y;
        let icon_g = painter.layout_no_wrap(icon.to_owned(), icon_font(ICON), p.text);
        painter.galley(pos2(rect.left() + 20.0, cy) - icon_g.size() / 2.0, icon_g, p.text);
        if open > 0.0 {
            let g = galley_fit(ui, label, font(BODY), (rect.width() - 44.0 - SP_S).max(0.0));
            painter.galley(pos2(rect.left() + 44.0, cy - g.size().y / 2.0), g, p.text.gamma_multiply(open));
        }
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    if open < 0.5 { tooltip(resp, label) } else { resp }
}

fn nav_contents<P: Copy + PartialEq>(
    ui: &mut Ui,
    open: f32,
    toggle: &mut bool,
    current: &mut P,
    items: &[NavItem<'_, P>],
    footer: &[NavItem<'_, P>],
) -> (bool, bool) {
    ui.spacing_mut().item_spacing.y = SP_XS;
    let (mut changed, mut clicked) = (false, false);
    let mut pick = |ui: &mut Ui, it: &NavItem<'_, P>| {
        if nav_row(ui, it.icon, it.label, *current == it.page, open).clicked() {
            clicked = true;
            changed |= *current != it.page;
            *current = it.page;
        }
    };
    *toggle |= hamburger(ui).clicked();
    let footer_h = footer.len() as f32 * (ITEM_H + SP_XS);
    ScrollArea::vertical()
        .id_salt("fluent_nav_items")
        .max_height((ui.available_height() - footer_h).max(ITEM_H))
        .show(ui, |ui| items.iter().for_each(|it| pick(ui, it)));
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| footer.iter().rev().for_each(|it| pick(ui, it)));
    (changed, clicked)
}

/// NavigationView à esquerda, no modo `Auto` do WinUI: painel aberto em janela larga,
/// trilho de ícones em janela média e só o botão de menu em janela estreita.
/// Chame direto no `ui` raiz, antes de `content_layer`. Retorna `true` quando a página mudou.
/// `open_width`: `NAV_OPEN_W` (320) ou menos, até uns 240, se os rótulos forem curtos.
/// `footer` fica preso embaixo (Configurações, Sobre). Até uns 10 destinos no total.
pub fn nav_view<P: Copy + PartialEq>(
    ui: &mut Ui,
    state: &mut NavState,
    open_width: f32,
    current: &mut P,
    items: &[NavItem<'_, P>],
    footer: &[NavItem<'_, P>],
) -> bool {
    let ctx = ui.ctx().clone();
    let window = ctx.content_rect();
    let mode = nav_mode(window.width());
    let frame = Frame::NONE.inner_margin(Margin::same(4));
    let (mut changed, mut toggle) = (false, false);

    if mode == NavMode::Minimal {
        egui::Panel::top("fluent_nav_top")
            .exact_size(ITEM_H + 8.0)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| toggle = hamburger(ui).clicked());
    } else {
        let open = mode == NavMode::Expanded && !state.collapsed;
        let time = if open { NAV_OPEN_S } else { NAV_CLOSE_S };
        let t = ctx.animate_bool_with_time_and_easing(Id::unique("fluent_nav_anim"), open, time, easing::cubic_out);
        egui::Panel::left("fluent_nav")
            .exact_size(egui::lerp(NAV_COMPACT_W..=open_width, t))
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| changed = nav_contents(ui, t, &mut toggle, current, items, footer).0);
    }

    if mode == NavMode::Expanded {
        state.collapsed ^= toggle;
        state.overlay = false;
    } else if toggle {
        state.overlay = !state.overlay;
    }
    if state.overlay {
        // Painel sobreposto com dispensa leve: Esc, escolha de item ou clique fora fecham,
        // e o clique fora não chega ao conteúdo que está por baixo.
        let p = pal();
        let frame = Frame::NONE
            .fill(p.bg_flyout)
            .stroke(Stroke::new(1.0, p.stroke_flyout))
            .shadow(ctx.global_style().visuals.popup_shadow)
            .corner_radius(CornerRadius { nw: 0, ne: RADIUS_OVERLAY, sw: 0, se: RADIUS_OVERLAY })
            .inner_margin(Margin::same(3)); // 3 + 1 do contorno = os 4px do painel fixo
        let pane = Rect::from_min_size(window.min, vec2(open_width.min(window.width() - 48.0), window.height()));
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        egui::Area::new(Id::unique("fluent_nav_overlay")).order(Order::Foreground).fixed_pos(window.min).show(&ctx, |ui| {
            let backdrop = ui.allocate_rect(window, Sense::click());
            close |= backdrop.clicked() && backdrop.interact_pointer_pos().is_some_and(|pos| !pane.contains(pos));
            ui.scope_builder(UiBuilder::new().max_rect(pane), |ui| {
                frame.show(ui, |ui| {
                    ui.set_width(pane.width() - 8.0);
                    ui.set_height(pane.height() - 8.0);
                    let (page_changed, clicked) = nav_contents(ui, 1.0, &mut close, current, items, footer);
                    changed |= page_changed;
                    close |= clicked;
                });
            });
        });
        if close {
            state.overlay = false;
        }
    }
    changed
}

// ── Conteúdo ──
/// Camada de conteúdo (LayerFillColorDefault sobre a base). Todas as páginas vão aqui dentro.
/// Ao lado do painel de navegação: contorno em cima e à esquerda e canto superior esquerdo de
/// raio 8. Sem painel ao lado (janela estreita ou app sem navegação): só a linha de cima.
pub fn content_layer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal();
    let stroke = Stroke::new(1.0, p.stroke_card);
    let beside_pane = ui.available_rect_before_wrap().left() > ui.ctx().content_rect().left() + 1.0;
    let frame = if beside_pane {
        Frame::NONE
            .fill(p.layer)
            .stroke(stroke)
            .corner_radius(CornerRadius { nw: RADIUS_OVERLAY, ne: 0, sw: 0, se: 0 })
            .outer_margin(Margin { left: 0, right: -1, top: 0, bottom: -1 })
    } else {
        Frame::NONE.fill(p.layer)
    };
    egui::CentralPanel::default()
        .frame(frame)
        .show(ui, |ui| {
            if !beside_pane {
                let r = ui.max_rect();
                ui.painter().hline(r.x_range(), r.top() + 0.5, stroke);
            }
            add(ui)
        })
        .inner
}

/// Margem lateral de página: 24px, ou 12px em janela estreita (menos de 641px).
pub fn page_margin(ui: &Ui) -> i8 {
    if ui.ctx().content_rect().width() < BP_COMPACT { SP_M as i8 } else { SP_XL as i8 }
}

/// Página rolável: título (28/36 semibold), margens responsivas e largura máxima de leitura.
/// Cada página guarda a própria posição de rolagem (identificada pelo título).
pub fn page<R>(ui: &mut Ui, title_text: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let m = page_margin(ui);
    ScrollArea::vertical()
        .id_salt(title_text)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::NONE
                .inner_margin(Margin { left: m, right: m, top: 24, bottom: m })
                .show(ui, |ui| {
                    ui.set_max_width(CONTENT_MAX_W.min(ui.available_width()));
                    ui.label(title(title_text));
                    ui.add_space(SP_S);
                    add(ui)
                })
                .inner
        })
        .inner
}

/// Página sem rolagem própria, para conteúdo que rola sozinho (`list_view`, tabela).
pub fn page_fixed<R>(ui: &mut Ui, title_text: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let m = page_margin(ui);
    Frame::NONE
        .inner_margin(Margin { left: m, right: m, top: 24, bottom: 0 })
        .show(ui, |ui| {
            ui.label(title(title_text));
            ui.add_space(SP_S);
            add(ui)
        })
        .inner
}

/// Quantas colunas de pelo menos `min_width` cabem na largura disponível (no mínimo 1).
/// `ui.columns(responsive_columns(ui, 280.0), |cols| ...)` faz uma grade de cards que se
/// reorganiza quando a janela muda de tamanho.
pub fn responsive_columns(ui: &Ui, min_width: f32) -> usize {
    let gap = ui.spacing().item_spacing.x;
    (((ui.available_width() + gap) / (min_width + gap)).floor() as usize).max(1)
}

// ── ContentDialog ──
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogResult {
    Primary,
    Secondary,
    Close,
}

/// ContentDialog modal: até 548px de largura, raio 8, fundo esmaecido atrás. Chame todo frame
/// enquanto estiver aberto; devolve `Some(resultado)` no frame em que o usuário decide.
///
/// Botões de larguras iguais, na ordem `primary`, `secondary`, `close` (a saída segura fica
/// sempre à direita); sozinho, `close` ocupa a metade direita. `default` é o botão padrão: fica
/// com a cor de destaque e responde ao Enter. Em ação destrutiva, o padrão é `DialogResult::Close`.
/// Esc devolve `Close`. Clique fora NÃO fecha, como no WinUI.
pub fn content_dialog(
    ctx: &egui::Context,
    title_text: &str,
    primary: Option<&str>,
    secondary: Option<&str>,
    close: &str,
    default: DialogResult,
    add_body: impl FnOnce(&mut Ui),
) -> Option<DialogResult> {
    let p = pal();
    let id = Id::unique(("fluent_dialog", title_text));
    let window = ctx.content_rect();
    let width = (window.width() - 2.0 * SP_L).clamp(200.0, 548.0);
    // O diálogo acabou de abrir? Não existia no frame anterior.
    let frame_nr = ctx.cumulative_frame_nr();
    let last_shown: Option<u64> = ctx.data_mut(|d| {
        let last = d.get_temp(id);
        d.insert_temp(id, frame_nr);
        last
    });
    let opening = last_shown.is_none_or(|n| n + 1 < frame_nr);
    // Tecla mantida apertada (repetição) não aciona botão: evita confirmar sem querer o diálogo
    // que o próprio Enter acabou de abrir.
    let key_repeat =
        ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, repeat: true, .. })));

    let frame = Frame::NONE
        .fill(p.bg_base)
        .stroke(Stroke::new(1.0, p.stroke_surface))
        .corner_radius(cr(RADIUS_OVERLAY))
        .shadow(ctx.global_style().visuals.window_shadow);
    let mut result = None;
    let modal = egui::Modal::new(id).frame(frame).backdrop_color(p.smoke).show(ctx, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let focus_before = ui.memory(|m| m.focused());
        Frame::NONE
            .fill(p.layer_alt)
            .corner_radius(CornerRadius { nw: RADIUS_OVERLAY, ne: RADIUS_OVERLAY, sw: 0, se: 0 })
            .inner_margin(Margin::same(24))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = SP_M;
                ui.label(subtitle(title_text));
                // Conteúdo alto demais para a janela rola, e os botões continuam visíveis.
                ScrollArea::vertical().max_height((window.height() - 240.0).max(64.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add_body(ui);
                });
            });
        // Se o conteúdo pediu foco (um TextBox, por exemplo), o botão padrão não toma o foco dele.
        let body_took_focus = ui.memory(|m| m.focused()) != focus_before;
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, p.stroke_card));
        Frame::NONE.inner_margin(Margin::same(24)).show(ui, |ui| {
            let buttons = [
                (primary, DialogResult::Primary),
                (secondary, DialogResult::Secondary),
                (Some(close), DialogResult::Close),
            ];
            let count = buttons.iter().filter(|b| b.0.is_some()).count() as f32;
            let avail = ui.available_width();
            let columns = count.max(2.0);
            let w = (avail - SP_S * (columns - 1.0)) / columns;
            // Rótulo que não cabe na coluna: os botões passam a ocupar uma linha cada.
            let text_w = |label: &str| ui.painter().layout_no_wrap(label.to_owned(), font(BODY), p.text).size().x;
            let stacked = buttons.iter().filter_map(|b| b.0).any(|label| text_w(label) + 22.0 > w);
            let mut add_buttons = |ui: &mut Ui, w: f32| {
                for (label, value) in buttons {
                    let Some(label) = label else { continue };
                    let kind = if value == default { BtnKind::Accent } else { BtnKind::Standard };
                    let resp = button_sized(ui, kind, None, label, w);
                    if opening && value == default && !body_took_focus {
                        resp.request_focus();
                    }
                    if resp.clicked_by(PointerButton::Primary) || (resp.clicked() && !key_repeat) {
                        result = Some(value);
                    }
                }
            };
            if stacked {
                ui.spacing_mut().item_spacing.y = SP_S;
                add_buttons(ui, avail);
            } else {
                ui.horizontal(|ui| {
                    if count == 1.0 {
                        ui.add_space(w + SP_S);
                    }
                    add_buttons(ui, w);
                });
            }
        });
    });

    let on_top = modal.is_top_modal && !modal.any_popup_open;
    let esc = on_top && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if result.is_none() && (esc || modal.response.should_close()) {
        result = Some(DialogResult::Close);
    }
    // Enter sem nenhum controle com foco (logo depois de confirmar um TextBox, por exemplo)
    // aciona o botão padrão.
    let default_exists = match default {
        DialogResult::Primary => primary.is_some(),
        DialogResult::Secondary => secondary.is_some(),
        DialogResult::Close => true,
    };
    let enter = on_top && default_exists && !opening && !key_repeat && ctx.input(|i| i.key_pressed(Key::Enter));
    if result.is_none() && enter && ctx.memory(|m| m.focused().is_none()) {
        result = Some(default);
    }
    result
}
