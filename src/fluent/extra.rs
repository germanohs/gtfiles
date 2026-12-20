//! Componentes deste projeto que seguem o padrão do kit mas não fazem parte dele.
//!
//! Regras (as mesmas de `widgets.rs`): função livre `fn(ui, ...) -> Response` (com
//! `mark_changed()` quando edita um valor; `bool` só em controle de várias partes), cores só de
//! `pal()`/`accent()`, medidas só de `tokens.rs`, pintar com `control_painter(ui)` para respeitar
//! o estado desabilitado, `focus_ring` em tudo que é clicável e `widget_info` para
//! acessibilidade. Atualizar o kit nunca apaga este arquivo.

#[allow(unused_imports)]
use eframe::egui::{
    self, Color32, FontId, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};

#[allow(unused_imports)]
use super::{theme::*, tokens::*, widgets::*};

// ── GT Files: ícones preenchidos, cores de tipo de arquivo e linha "rótulo: valor" ──

use crate::core::models::{ExplorerItem, IconKind};

const PHOSPHOR_FILL: &[u8] = include_bytes!("../../assets/fonts/Phosphor-Fill.ttf");

/// Família da fonte Phosphor Fill (ícones de pasta/arquivo preenchidos, como no Explorador do Windows 11).
pub fn icon_fill_family() -> egui::FontFamily {
    egui::FontFamily::Name("icons-fill".into())
}

pub fn icon_fill_font(size: f32) -> FontId {
    FontId::new(size, icon_fill_family())
}

/// Registra a família de ícones preenchidos. Chame uma vez, depois de `fluent::install`.
pub fn install_fill_icons(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    ctx.add_font(FontInsert::new(
        "icons-fill",
        egui::FontData::from_static(PHOSPHOR_FILL),
        vec![InsertFontFamily {
            family: icon_fill_family(),
            priority: FontPriority::Highest,
        }],
    ));
}

/// Cor do glifo por tipo de arquivo (pasta amarela, PDF vermelho...), nos dois temas.
pub fn kind_color(kind: IconKind) -> Color32 {
    let dark = is_dark();
    let (d, l): (u32, u32) = match kind {
        IconKind::Folder => (0xFFF5B83D, 0xFFD69210),
        IconKind::Pdf => (0xFFF0646E, 0xFFD6404C),
        IconKind::Spreadsheet => (0xFF34C48E, 0xFF169664),
        IconKind::Image => (0xFFA98BF5, 0xFF7C4DD8),
        IconKind::Video => (0xFFF472B6, 0xFFCD3C8C),
        IconKind::Audio => (0xFF22D3EE, 0xFF0891B2),
        IconKind::Archive => (0xFFF59E4A, 0xFFCC6E14),
        IconKind::Executable => (0xFF94A3B8, 0xFF5A6880),
        _ => (0xFF60A5FA, 0xFF2F6BDC),
    };
    argb(if dark { d } else { l })
}

fn kind_icon(kind: IconKind) -> &'static str {
    use super::icon as I;
    match kind {
        IconKind::Folder => I::FOLDER,
        IconKind::Image => I::FILE_IMAGE,
        IconKind::Video => I::FILE_VIDEO,
        IconKind::Audio => I::FILE_AUDIO,
        IconKind::Archive => I::FILE_ZIP,
        IconKind::Executable => I::TERMINAL_WINDOW,
        IconKind::Pdf => I::FILE_PDF,
        IconKind::Spreadsheet => I::FILE_XLS,
        IconKind::Document => I::FILE_TEXT,
    }
}

/// Ícone e cor de um item da lista (refina por extensão: código, CSV, documentos).
pub fn item_icon(item: &ExplorerItem) -> (&'static str, Color32) {
    use super::icon as I;
    let dark = is_dark();
    if item.is_directory {
        return (I::FOLDER, kind_color(IconKind::Folder));
    }
    match item.extension.as_str() {
        "RS" => (I::FILE_RS, argb(if dark { 0xFFF78C50 } else { 0xFFC85A1E })),
        "PY" | "JS" | "TS" | "C" | "H" | "CPP" | "HPP" | "CS" | "GO" | "JAVA" | "KT" | "LUA"
        | "RB" | "PHP" | "HTML" | "CSS" | "JSON" | "TOML" | "YAML" | "YML" | "XML" | "SQL"
        | "P" | "W" | "I" | "CLS" => (
            I::FILE_CODE,
            argb(if dark { 0xFF2DD4BF } else { 0xFF0D9488 }),
        ),
        "CSV" => (I::FILE_CSV, kind_color(IconKind::Spreadsheet)),
        "DOC" | "DOCX" | "ODT" | "RTF" => (I::FILE_DOC, kind_color(IconKind::Document)),
        _ => {
            let k = item.icon_kind();
            (kind_icon(k), kind_color(k))
        }
    }
}

/// Fundo de realce de ocorrência na pesquisa (texto encontrado).
pub fn highlight_colors() -> (Color32, Color32) {
    if is_dark() {
        (argb(0x3CFFC43D), argb(0xFFFFD666))
    } else {
        (argb(0xFFFFECAA), argb(0xFF784600))
    }
}

/// Linha "rótulo: valor" de painéis de detalhes e propriedades (rótulo em caption, valor em body).
pub fn kv_row(ui: &mut Ui, key: &str, value: &str) {
    const KEY_W: f32 = 120.0;
    ui.horizontal_top(|ui| {
        ui.add_sized([KEY_W, 20.0], egui::Label::new(caption(key)));
        ui.add(egui::Label::new(body(value)).wrap());
    });
}

/// Selo de ícone: quadrado arredondado tingido com o glifo preenchido no centro.
pub fn icon_badge(ui: &mut Ui, icon: &str, color: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(
            rect,
            cr(RADIUS_OVERLAY),
            color.gamma_multiply(if is_dark() { 0.16 } else { 0.13 }),
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            icon_fill_font(size * 0.56),
            color,
        );
    }
    resp
}

/// Botão sutil só de ícone que fica marcado quando `active` (alternância de exibição na barra de
/// comandos, como "Painel de detalhes"). Mesmo tamanho de `icon_button`.
pub fn icon_toggle(ui: &mut Ui, icon: &str, tooltip_text: &str, active: bool) -> Response {
    let (p, a) = (pal(), accent());
    let (rect, resp) = ui.allocate_exact_size(vec2(CONTROL_H, CONTROL_H), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), active, tooltip_text));
    if ui.is_rect_visible(rect) {
        let (painter, enabled) = control_painter(ui);
        let rest = if active {
            p.subtle
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(
            rect,
            cr(RADIUS_CONTROL),
            by_state(&resp, rest, p.subtle, p.subtle_tertiary),
        );
        let color = if !enabled {
            p.text_disabled
        } else if active {
            a.text
        } else {
            p.text
        };
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            icon_font(ICON),
            color,
        );
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    tooltip(resp, tooltip_text)
}

/// Botão sutil só de ícone em tamanho reduzido (cabeçalhos de seção, abas).
pub fn icon_button_small(ui: &mut Ui, icon: &str, tooltip_text: &str, size: f32) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), tooltip_text));
    if ui.is_rect_visible(rect) {
        let (painter, enabled) = control_painter(ui);
        painter.rect_filled(
            rect,
            cr(RADIUS_CONTROL),
            by_state(&resp, Color32::TRANSPARENT, p.subtle, p.subtle_tertiary),
        );
        let color = if enabled { p.text } else { p.text_disabled };
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            icon_font((size * 0.55).max(10.0)),
            color,
        );
    }
    focus_ring(ui, &resp, RADIUS_CONTROL);
    tooltip(resp, tooltip_text)
}

/// Separador vertical entre grupos da barra de comandos.
pub fn command_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(SP_S + 1.0, 20.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, pal().stroke_divider),
    );
}

/// A mesma cor com outra opacidade (0..1), para tons derivados dos tokens.
pub fn fade(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Fonte semibold do kit num tamanho qualquer (texto pintado à mão).
pub fn semibold_font(size: f32) -> FontId {
    FontId::new(size, semibold())
}

/// Barra de uso de disco (como a do Explorador do Windows): trilho neutro com a parte usada em
/// destaque, ou em vermelho acima de 90%. Altura 12, cantos arredondados.
pub fn usage_bar(ui: &mut Ui, fraction: f32, width: f32) -> Response {
    let w = width.min(ui.available_width()).max(16.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 12.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = pal();
        let f = fraction.clamp(0.0, 1.0);
        ui.painter()
            .rect_filled(rect, cr(RADIUS_CONTROL), p.control_strong_disabled);
        ui.painter().rect_stroke(
            rect,
            cr(RADIUS_CONTROL),
            Stroke::new(1.0, p.stroke_control_secondary),
            egui::StrokeKind::Inside,
        );
        if f > 0.0 {
            let fill = if f >= 0.9 { p.critical } else { accent().fill };
            let used = Rect::from_min_max(
                rect.min,
                pos2(rect.left() + (rect.width() * f).max(4.0), rect.bottom()),
            );
            ui.painter().rect_filled(used, cr(RADIUS_CONTROL), fill);
        }
    }
    resp
}

/// Quadradinho de legenda + rótulo + valor (para "Usado"/"Livre" sob a barra de uso).
pub fn legend_row(ui: &mut Ui, color: Color32, key: &str, value: &str) {
    const KEY_W: f32 = 120.0;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect_filled(r, cr(2), color);
        ui.add_sized(
            [KEY_W - 12.0 - ui.spacing().item_spacing.x, 20.0],
            egui::Label::new(caption(key)),
        );
        ui.add(egui::Label::new(body(value)).wrap());
    });
}
