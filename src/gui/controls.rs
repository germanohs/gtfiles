//! Elementos em comum entre os controles personalizados do explorador.
use eframe::egui::{
    self, Color32, FontId, Pos2, Rect, Vec2,
    text::{ByteIndex, CCursor, CCursorRange, LayoutJob, LayoutSection, TextFormat},
};

use crate::fluent::{self, icon as I};

pub(super) fn focus_and_select_all(resp: &egui::Response, text: &str) {
    resp.request_focus();
    let mut state = egui::TextEdit::load_state(&resp.ctx, resp.id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(text.chars().count()),
    )));
    state.store(&resp.ctx, resp.id);
    resp.ctx.request_repaint();
}

pub(super) fn volume_icon(volume: &crate::platform::StorageVolume) -> &'static str {
    if volume.is_encrypted {
        I::LOCK
    } else if volume.is_removable {
        I::USB
    } else {
        I::HARD_DRIVE
    }
}

pub(super) fn paint_row_background(
    ui: &egui::Ui,
    rect: Rect,
    active: bool,
    hovered: bool,
    pill_h: f32,
) {
    if active || hovered {
        ui.painter().rect_filled(
            rect,
            fluent::cr(fluent::RADIUS_CONTROL),
            fluent::pal().subtle,
        );
    }
    if active {
        let bar = Rect::from_center_size(
            Pos2::new(rect.left() + 1.5, rect.center().y),
            Vec2::new(3.0, pill_h),
        );
        ui.painter()
            .rect_filled(bar, fluent::cr(2), fluent::accent().fill);
    }
}

/// Item de menu. Devolve `true`, e fecha o menu, quando é escolhido.
pub(super) fn menu_choice(
    ui: &mut egui::Ui,
    icon: Option<&str>,
    label: &str,
    shortcut: &str,
) -> bool {
    let chosen = fluent::menu_item(ui, icon, label, shortcut).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// `menu_choice` esmaecido quando a ação não se aplica.
pub(super) fn menu_choice_if(
    ui: &mut egui::Ui,
    enabled: bool,
    icon: Option<&str>,
    label: &str,
    shortcut: &str,
) -> bool {
    fluent::enabled_if(ui, enabled, |ui| menu_choice(ui, icon, label, shortcut))
}

/// ComboBox de um valor entre `options` (sem correspondência, mostra a primeira).
/// Devolve `true` quando ele muda.
pub(super) fn choice<T: Copy + PartialEq, S: AsRef<str>>(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut T,
    options: &[(T, S)],
    width: f32,
) -> bool {
    let labels: Vec<&str> = options.iter().map(|(_, label)| label.as_ref()).collect();
    let mut i = options.iter().position(|(v, _)| v == value).unwrap_or(0);
    let changed = fluent::combo_box(ui, id_salt, &mut i, &labels, width);
    if changed {
        *value = options[i].0;
    }
    changed
}

/// Letras de escrita da direita para a esquerda (hebraico, árabe, siríaco, thaana...).
pub(super) fn is_rtl(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
}

/// Texto pronto para desenhar. O egui inverte as letras de um trecho que começa por hebraico ou
/// árabe, mas leva junto o latim do mesmo trecho e não reordena palavras: aqui cada trecho RTL
/// vira uma seção, em ordem visual. Sem letras RTL, é o mesmo LayoutJob de `layout_no_wrap`.
pub(super) fn text_job(text: String, font: FontId, color: Color32) -> LayoutJob {
    if !text.chars().any(is_rtl) {
        return LayoutJob::simple(text, font, color, f32::INFINITY);
    }
    // Trechos alternados, RTL e não RTL: (início, fim, é RTL).
    let mut pieces: Vec<(usize, usize, bool)> = Vec::new();
    for (i, c) in text.char_indices() {
        let (end, rtl) = (i + c.len_utf8(), is_rtl(c));
        if let Some(last) = pieces.last_mut().filter(|p| p.2 == rtl) {
            last.1 = end;
        } else {
            pieces.push((i, end, rtl));
        }
    }
    // shortcut: ordem visual simplificada (base LTR; número logo após palavra RTL fica à direita,
    // dígitos arábicos saem invertidos, marcas de direção são ignoradas), usar o crate
    // unicode-bidi se nomes assim forem comuns.
    let mut i = 0;
    while i < pieces.len() {
        let mut end = i;
        // Palavras RTL separadas só por espaço, dígitos ou pontuação são lidas da direita.
        while pieces[i].2
            && end + 2 < pieces.len()
            && !text[pieces[end + 1].0..pieces[end + 1].1].contains(char::is_alphabetic)
        {
            end += 2;
        }
        pieces[i..=end].reverse();
        i = end + 1;
    }
    let mut job = LayoutJob::default();
    for (start, end, _) in pieces {
        let from = job.text.len();
        job.text.push_str(&text[start..end]);
        // Seção própria: o `append` juntaria trechos de mesmo formato numa só moldagem.
        job.sections.push(LayoutSection {
            leading_space: 0.0,
            byte_range: ByteIndex(from)..ByteIndex(job.text.len()),
            format: TextFormat::simple(font.clone(), color),
        });
    }
    job
}

#[cfg(test)]
mod tests {
    use super::text_job;
    use eframe::egui::{Color32, FontId};

    fn shown(name: &str) -> (String, usize) {
        let job = text_job(name.to_owned(), FontId::proportional(13.0), Color32::WHITE);
        (job.text, job.sections.len())
    }

    #[test]
    fn rtl_runs_get_their_own_sections_in_visual_order() {
        assert_eq!(shown("relatório.txt"), ("relatório.txt".to_owned(), 1));
        // As letras de "מסמך" o egui inverte na sua seção; a extensão fica à direita.
        assert_eq!(shown("מסמך.txt"), ("מסמך.txt".to_owned(), 2));
        assert_eq!(shown("שלום עולם.txt"), ("עולם שלום.txt".to_owned(), 4));
        assert_eq!(shown("a שלום b עולם"), ("a שלום b עולם".to_owned(), 4));
    }
}
