//! Barra de status e painel de detalhes da seleção.
use eframe::egui::{self, Align, Layout, Margin, RichText, Stroke};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{GtApp, NARROW_W};
use crate::build_info;
use crate::core::models::{ExplorerItem, format_integer, format_size};
use crate::core::operation_progress::CancelToken;
use crate::fluent::{self, icon as I};
use crate::gui::background::Request;

const PREVIEW_MAX_BYTES: u64 = 256 * 1024;

/// Cada seleção tem um canal próprio. Trocar de item ou recarregar a pasta
/// abandona o resultado anterior, mesmo quando o caminho selecionado é o mesmo.
pub(super) struct ItemPreview {
    version: u64,
    path: PathBuf,
    cancel: CancelToken,
    request: Request<PreviewData>,
}

#[derive(Default)]
struct PreviewData {
    target: Option<String>,
    text: Option<String>,
}

impl Drop for ItemPreview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl ItemPreview {
    fn update<'a>(
        slot: &'a mut Option<Self>,
        ctx: &egui::Context,
        version: u64,
        item: &ExplorerItem,
    ) -> Option<&'a Request<PreviewData>> {
        let read_link = item.is_symlink;
        let text = !item.is_directory
            && item.size > 0
            && item.size <= PREVIEW_MAX_BYTES
            && is_text_like(&item.extension);
        if !read_link && !text {
            *slot = None;
            return None;
        }
        if slot
            .as_ref()
            .is_none_or(|old| old.version != version || old.path != item.full_path)
        {
            let path = item.full_path.clone();
            let cancel = CancelToken::new();
            let worker_cancel = cancel.clone();
            let request = Request::start(ctx, move || {
                let mut data = PreviewData::default();
                if read_link && !worker_cancel.is_cancelled() {
                    data.target = std::fs::read_link(&path)
                        .ok()
                        .map(|t| t.to_string_lossy().into_owned());
                }
                if text && !worker_cancel.is_cancelled() {
                    data.text = Some(read_preview(&path, &worker_cancel).unwrap_or_else(|error| {
                        tf!(
                            "Prévia indisponível: {error}",
                            "Preview unavailable: {error}"
                        )
                    }));
                }
                Ok(data)
            });
            *slot = Some(Self {
                version,
                path: item.full_path.clone(),
                cancel,
                request,
            });
        }
        let current = slot.as_mut()?;
        current.request.poll();
        Some(&current.request)
    }
}

/// Evita piscar a barra em operações rápidas. A conclusão acorda a janela
/// pelo canal da consulta, então só agendamos o início do aviso.
fn pending_status(
    ctx: &egui::Context,
    since: &mut Option<Instant>,
    editing: bool,
    checking: bool,
) -> Option<&'static str> {
    const DELAY: Duration = Duration::from_millis(250);
    if !editing && !checking {
        *since = None;
        return None;
    }
    let start = since.get_or_insert_with(Instant::now);
    let elapsed = start.elapsed();
    if elapsed < DELAY {
        ctx.request_repaint_after(DELAY - elapsed);
        return None;
    }
    Some(if editing {
        t!("Aplicando alteração…", "Applying change…")
    } else {
        t!("Verificando destino…", "Checking destination…")
    })
}

impl GtApp {
    // ───────────────────────────── barra de status ─────────────────────────────

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, bytes: u64) {
        let p = fluent::pal();
        let pending = pending_status(
            ui.ctx(),
            &mut self.status_pending_since,
            self.undo.busy(),
            self.ctrl.state.operations.iter().any(|task| {
                task.is_running
                    && task.progress.is_none()
                    && matches!(
                        task.kind,
                        crate::app::state::OperationKind::Copy
                            | crate::app::state::OperationKind::Move
                    )
            }),
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let st = &self.ctrl.state;
            ui.label(RichText::new(I::LIGHTNING).font(fluent::icon_font(13.0)).color(fluent::accent().fill));
            let wide = ui.available_width() > NARROW_W;
            if wide || pending.is_some() {
                let counts = (st.status.ends_with(" arquivos") && st.status.contains(" pastas · "))
                    || (st.status.ends_with(" files") && st.status.contains(" folders · "));
                let shown = if let Some(message) = pending {
                    message
                } else if !st.is_loading && counts {
                    t!("Pronto", "Ready")
                } else {
                    st.status.as_str()
                };
                let status_color = if ["Falha", "Não foi", "Fail", "Could not"].iter().any(|mark| shown.contains(mark)) {
                    p.critical
                } else {
                    p.text_secondary
                };
                ui.add(egui::Label::new(RichText::new(shown).size(12.0).color(status_color)).truncate());
                if !wide {
                    return;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if wide {
                ui.label(
                    RichText::new(tf!(
                        "{} threads · E/S {}", "{} threads · I/O {}",
                        self.threads,
                        self.io_threads
                    ))
                    .size(11.5)
                    .color(p.text_tertiary),
                )
                .on_hover_ui(|ui| {
                    ui.label(tf!(
                        "{} threads lógicas detectadas. Varreduras paralelas usam até {} requisições simultâneas \
                         (fila profunda para NVMe PCIe 4.0/5.0).\nCópia: {} scanners / {} workers · Exclusão: {} / {}", "{} logical threads detected. Parallel scans use up to {} simultaneous requests (deep queue for NVMe PCIe 4.0/5.0).\nCopy: {} scanners / {} workers · Delete: {} / {}",
                        self.threads,
                        self.io_threads,
                        st.settings.copy_scanners,
                        st.settings.copy_workers,
                        st.settings.delete_scanners,
                        st.settings.delete_workers
                    ));
                });
                if let Some(el) = st.last_load_elapsed {
                    ui.label(
                        RichText::new(format!("{:.1} ms", el.as_secs_f64() * 1000.0))
                            .size(11.5)
                            .color(p.text_tertiary),
                    )
                    .on_hover_text(t!("Tempo da última listagem/pesquisa", "Time of the last listing/search"));
                }
                }
                let sel = self.selected.len();
                if sel > 0 {
                    let txt = if bytes > 0 {
                        tf!("{} selecionado(s) · {}", "{} selected · {}", format_integer(sel as u64), format_size(bytes))
                    } else {
                        tf!("{} selecionado(s)", "{} selected", format_integer(sel as u64))
                    };
                    ui.label(
                        RichText::new(txt)
                        .size(11.5)
                        .color(fluent::accent().fill),
                    );
                }
                ui.label(
                    RichText::new(tf!(
                        "{} pastas · {} arquivos · {}", "{} folders · {} files · {}",
                        format_integer(st.dir_count as u64),
                        format_integer(st.file_count as u64),
                        format_size(st.visible_bytes)
                    ))
                    .size(11.5)
                    .color(p.text_secondary),
                );
            });
        });
    }

    // ───────────────────────────── painel de detalhes ─────────────────────────────

    pub(super) fn details_panel(&mut self, ui: &mut egui::Ui, dirs: usize, bytes: u64) {
        let p = fluent::pal();
        let count = self.selected.len();
        let mut open = false;
        let mut properties = false;
        if count != 1 {
            self.preview = None;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            if count == 1 && let Some(it) = self.selected.first().and_then(|&i| self.ctrl.state.all_items.get(i)) {
                let (icon, color) = fluent::item_icon(it);
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    fluent::icon_badge(ui, icon, color, 72.0);
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new(&it.name).font(fluent::semibold_font(15.0)).color(p.text)).wrap());
                    ui.label(RichText::new(it.type_label()).size(12.0).color(p.text_tertiary));
                });
                ui.add_space(12.0);
                fluent::divider(ui);
                ui.add_space(8.0);
                if !it.is_directory {
                    fluent::kv_row(ui, t!("Tamanho", "Size"), &format!("{} ({} bytes)", format_size(it.size), format_integer(it.size)));
                }
                fluent::kv_row(ui, t!("Modificado", "Modified"), &it.modified_full());
                fluent::kv_row(ui, t!("Criado", "Created"), &it.created_full());
                if it.accessed.is_some() {
                    fluent::kv_row(ui, t!("Acessado", "Accessed"), &crate::core::models::format_datetime_full(it.accessed));
                }
                fluent::kv_row(ui, t!("Local", "Location"), &it.location());
                let preview = ItemPreview::update(&mut self.preview, ui.ctx(), self.ctrl.state.load_version, it);
                let data = match preview {
                    Some(Request::Done(Ok(data))) => Some(data),
                    Some(Request::Done(Err(error))) => {
                        ui.colored_label(p.caution, error);
                        None
                    }
                    _ => None,
                };
                if let Some(target) = data.and_then(|data| data.target.as_deref()) {
                    fluent::kv_row(ui, t!("Aponta para", "Points to"), target);
                }
                if let Some(cm) = &it.content_matches {
                    fluent::kv_row(ui, t!("Ocorrências", "Matches"), &tf!("{} linha(s)", "{} line(s)", format_integer(cm.matching_lines)));
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(if it.is_directory { I::FOLDER_OPEN } else { I::ARROW_SQUARE_OUT }), t!("Abrir", "Open")).clicked() {
                        open = true;
                    }
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(I::INFO), t!("Propriedades", "Properties")).clicked() {
                        properties = true;
                    }
                });
                if let Some(preview) = data.and_then(|data| data.text.as_deref()) {
                    ui.add_space(10.0);
                    ui.label(fluent::body_strong(t!("Prévia", "Preview")));
                    egui::Frame::NONE
                        .fill(p.control_input_active)
                        .stroke(Stroke::new(1.0, p.stroke_divider))
                        .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(preview).monospace().size(11.0).color(p.text_secondary)).wrap());
                        });
                }
            } else if count > 1 {
                let files = count.saturating_sub(dirs);
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    fluent::icon_badge(ui, I::STACK, fluent::accent().fill, 72.0);
                    ui.add_space(8.0);
                    ui.label(RichText::new(tf!("{} itens selecionados", "{} items selected", format_integer(count as u64))).font(fluent::semibold_font(15.0)));
                });
                ui.add_space(12.0);
                fluent::kv_row(ui, t!("Pastas", "Folders"), &format_integer(dirs as u64));
                fluent::kv_row(ui, t!("Arquivos", "Files"), &format_integer(files as u64));
                fluent::kv_row(ui, t!("Tamanho", "Size"), &tf!("{} (sem subpastas)", "{} (without subfolders)", format_size(bytes)));
                ui.add_space(10.0);
                if fluent::button(ui, fluent::BtnKind::Standard, Some(I::INFO), t!("Calcular total (Propriedades)", "Calculate total (Properties)")).clicked() {
                    properties = true;
                }
            } else {
                let st = &self.ctrl.state;
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    fluent::icon_badge(ui, I::FOLDER_OPEN, fluent::kind_color(crate::core::models::IconKind::Folder), 72.0);
                    ui.add_space(8.0);
                    ui.label(RichText::new(crate::core::models::folder_display_name(&st.active_tab().current_path)).font(fluent::semibold_font(15.0)));
                    ui.label(RichText::new(t!("Pasta atual", "Current folder")).size(12.0).color(p.text_tertiary));
                });
                ui.add_space(12.0);
                fluent::kv_row(ui, t!("Caminho", "Path"), &st.active_tab().current_path.to_string_lossy());
                fluent::kv_row(ui, t!("Pastas", "Folders"), &format_integer(st.dir_count as u64));
                fluent::kv_row(ui, t!("Arquivos", "Files"), &format_integer(st.file_count as u64));
                fluent::kv_row(ui, t!("Tamanho", "Size"), &tf!("{} (nível atual)", "{} (current level)", format_size(st.visible_bytes)));
                ui.add_space(10.0);
                ui.label(RichText::new(t!("Selecione um item para ver detalhes. Alt+Enter abre Propriedades com o cálculo completo em paralelo.", "Select an item to see its details. Alt+Enter opens Properties with the full parallel calculation.")).size(11.5).color(p.text_tertiary));
            }
            ui.add_space(16.0);
            fluent::divider(ui);
            ui.add_space(6.0);
            ui.label(RichText::new(format!("GT Files {}", build_info::version_line())).size(10.5).color(p.text_tertiary));
        });
        if open {
            self.open_selected();
        } else if properties {
            self.open_properties(self.selected_paths());
        }
    }
}

fn is_text_like(ext: &str) -> bool {
    matches!(
        ext,
        "" | "TXT"
            | "MD"
            | "RS"
            | "TOML"
            | "JSON"
            | "YAML"
            | "YML"
            | "XML"
            | "CSV"
            | "LOG"
            | "INI"
            | "CFG"
            | "CONF"
            | "SH"
            | "PY"
            | "JS"
            | "TS"
            | "C"
            | "H"
            | "CPP"
            | "HPP"
            | "CS"
            | "GO"
            | "JAVA"
            | "HTML"
            | "CSS"
            | "SQL"
            | "P"
            | "W"
            | "I"
            | "CLS"
            | "DESKTOP"
            | "LUA"
            | "RB"
            | "PHP"
            | "KT"
            | "FISH"
            | "ZSH"
    )
}

fn read_preview(path: &Path, cancel: &CancelToken) -> std::io::Result<String> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Um link pode apontar para uma fila FIFO ou terminal.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let mut file = options.open(path)?;
    let meta = file.metadata()?;
    if cancel.is_cancelled() || !meta.is_file() || meta.len() > PREVIEW_MAX_BYTES {
        return Ok(String::new());
    }
    let mut buf = [0u8; 4096];
    let n = file.read(&mut buf)?;
    let buf = &buf[..n];
    if buf.contains(&0) {
        return Ok(t!("(conteúdo binário)", "(binary content)").into());
    }
    let text = String::from_utf8_lossy(buf);
    let mut out: String = text.lines().take(40).collect::<Vec<_>>().join("\n");
    if n == 4096 {
        out.push_str("\n…");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc};

    #[test]
    fn aviso_na_barra_so_aparece_em_consultas_demoradas_e_some_ao_concluir() {
        let ctx = egui::Context::default();
        let mut since = None;
        assert_eq!(pending_status(&ctx, &mut since, true, false), None);
        assert!(since.is_some());
        since = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(
            pending_status(&ctx, &mut since, true, true),
            Some(t!("Aplicando alteração…", "Applying change…"))
        );
        assert_eq!(
            pending_status(&ctx, &mut since, false, true),
            Some(t!("Verificando destino…", "Checking destination…"))
        );
        assert_eq!(pending_status(&ctx, &mut since, false, false), None);
        assert!(since.is_none());
    }

    fn preview<'a>(slot: &'a mut Option<ItemPreview>, item: &ExplorerItem) -> &'a PreviewData {
        let ctx = egui::Context::default();
        let limit = Instant::now() + Duration::from_secs(5);
        ItemPreview::update(slot, &ctx, 2, item);
        let request = &mut slot.as_mut().unwrap().request;
        while request.pending() {
            assert!(Instant::now() < limit);
            request.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        let Request::Done(Ok(data)) = request else {
            panic!("falha ao carregar a prévia");
        };
        data
    }

    #[test]
    fn recarregar_ou_mudar_a_selecao_descarta_a_previa_anterior() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("teste.txt");
        fs::write(&path, b"novo").unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        let cancel = CancelToken::new();
        let (tx, rx) = mpsc::channel();
        let mut slot = Some(ItemPreview {
            version: 1,
            path: path.clone(),
            cancel: cancel.clone(),
            request: Request::Pending(rx),
        });
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some("novo"));
        assert!(cancel.is_cancelled());
        assert!(tx.send(Ok(PreviewData::default())).is_err());

        fs::remove_file(&path).unwrap();
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some("novo"));
        let other = dir.path().join("outra.txt");
        fs::write(&other, b"outra").unwrap();
        let item = ExplorerItem::from_path(&other).unwrap();
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some("outra"));
    }

    #[cfg(unix)]
    #[test]
    fn previa_do_link_inclui_destino_e_texto_com_limite_de_linhas() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("arquivo.txt"), "linha\n".repeat(41)).unwrap();
        let link = dir.path().join("atalho.txt");
        std::os::unix::fs::symlink("arquivo.txt", &link).unwrap();
        let item = ExplorerItem::from_path(&link).unwrap();
        let mut slot = None;
        let data = preview(&mut slot, &item);
        assert_eq!(data.target.as_deref(), Some("arquivo.txt"));
        assert_eq!(data.text.as_deref().unwrap().lines().count(), 40);
    }

    #[test]
    fn previa_recusa_arquivos_que_cresceram_apos_listagem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("teste.txt");
        fs::write(&path, "pequeno").unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        fs::write(&path, vec![b'a'; PREVIEW_MAX_BYTES as usize + 1]).unwrap();
        let mut slot = None;
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some(""));
    }
}
