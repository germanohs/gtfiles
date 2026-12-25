//! Capturas de tela para documentação e medições automatizadas de operações.
use eframe::egui;
use std::path::PathBuf;
use std::time::Instant;

use super::{GtApp, Page, ToastKind};

impl GtApp {
    /// `GT_TYPE="car"` digita esse texto na lista (frames 20, 21...), para testar a busca por digitação.
    pub(super) fn type_automation_text(&self, ctx: &egui::Context) {
        if std::env::var_os("GT_SCREENSHOT").is_some()
            && let Ok(t) = std::env::var("GT_TYPE")
            && let Some(c) = t.chars().nth((self.frame_no as usize).wrapping_sub(20))
        {
            ctx.input_mut(|i| i.events.push(egui::Event::Text(c.to_string())));
        }
    }

    /// Captura de tela automatizada para documentação/testes:
    /// `GT_SCREENSHOT=/tmp/x.png GT_SCENE=props|ops|search|prefs|about|light GTFiles [pasta]`.
    /// Teste de cópia reproduzível: `GT_SCENE=copy GT_COPY_SRC=<origem> GT_COPY_DST=<pasta destino>`
    /// copia pelo mesmo caminho do "Colar", imprime o tempo de parede e captura a tela ao terminar
    /// (`GT_SCENE=delete GT_DELETE=<pasta>` faz o mesmo com a exclusão definitiva).
    pub(super) fn automation(&mut self, ctx: &egui::Context) {
        let Ok(out) = std::env::var("GT_SCREENSHOT") else {
            return;
        };
        let scene = std::env::var("GT_SCENE").unwrap_or_default();
        if self.frame_no == 2 {
            // A captura de tela inclui só a janela principal.
            ctx.set_embed_viewports(true);
            if scene.contains("light") {
                self.apply_theme(ctx, crate::core::settings::ThemeMode::Light);
            } else {
                self.apply_theme(ctx, crate::core::settings::ThemeMode::Dark);
            }
        }
        if self.frame_no == 12 {
            if !self.ctrl.state.visible.is_empty() {
                let row = 1.min(self.ctrl.state.visible.len() - 1);
                self.select_row(row, false, false);
            }
            self.open_scene(&scene);
            self.run_scene(&scene);
        }
        // Durante uma medição a janela redesenha só como no uso normal (avisos de progresso e o
        // intervalo de quando há operação em curso), não sem parar: onde o desenho é feito pelo
        // processador (máquina sem placa de vídeo), isso tomaria núcleos da própria cópia.
        if !self.bench.as_ref().is_some_and(|(_, shot)| shot.is_none()) {
            ctx.request_repaint();
        }
        let wait = self.bench_shot().unwrap_or_else(|| {
            std::env::var("GT_SHOT_FRAME")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(90u64)
        });
        if self.frame_no == wait {
            let done = std::sync::Arc::clone(&self.shot_done);
            let ctx2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                if let Err(err) = save_png(&out, &img) {
                    eprintln!("GT_SCREENSHOT {out}: {err}");
                }
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                ctx2.request_repaint();
            });
        }
        if self.shot_done.load(std::sync::atomic::Ordering::SeqCst) {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Página ou janela que aparece na captura.
    fn open_scene(&mut self, scene: &str) {
        if scene.contains("cloud") {
            self.page = Page::Drive;
        }
        if scene.contains("props") || scene.contains("share") {
            self.open_properties(vec![self.ctrl.state.active_tab().current_path.clone()]);
            if scene.contains("share")
                && let Some(w) = self.properties.last_mut()
            {
                w.select_share_tab(scene.contains("sharestatus"));
            }
        }
        if scene.contains("search") {
            self.page = Page::Search;
        }
        if scene.contains("prefs") {
            self.page = Page::Settings;
        }
        if scene.contains("tree") {
            let c = self.ctrl.state.active_tab().current_path.clone();
            self.reveal_in_tree(&c);
        }
        if scene.contains("drive") {
            // GT_VOL=nome escolhe a unidade (parte do nome); senão, a primeira montada.
            let want = std::env::var("GT_VOL").unwrap_or_default();
            let vols = &self.ctrl.state.storage_volumes;
            if let Some(v) = vols
                .iter()
                .find(|v| !want.is_empty() && v.display_name.contains(&want))
                .or_else(|| vols.iter().find(|v| v.is_mounted()))
            {
                self.open_volume_properties(v.clone());
            }
        }
        if scene.contains("about") {
            self.page = Page::About;
        }
        if scene.contains("ops") && !scene.contains("props") {
            self.ops_open = true;
        }
    }

    /// Ações que a cena executa antes da captura.
    fn run_scene(&mut self, scene: &str) {
        if scene.contains("cliptest") {
            self.cut_selection_to_clipboard();
        }
        if scene.contains("terminal") {
            self.open_terminal_here();
        }
        // GT_SCENE=cargo + GT_CARGO=<chave de TERMINAL_MENU> executa o comando no terminal.
        if scene.contains("cargo")
            && let Ok(key) = std::env::var("GT_CARGO")
            && let Some((_, _, Some(cmd))) = crate::core::settings::TERMINAL_MENU
                .iter()
                .find(|(k, _, _)| *k == key)
        {
            let dir = self.ctrl.state.active_tab().current_path.clone();
            self.run_in_terminal_at(&dir, cmd);
        }
        if scene.contains("copy")
            && let (Ok(src), Ok(dst)) = (std::env::var("GT_COPY_SRC"), std::env::var("GT_COPY_DST"))
        {
            self.bench = Some((Instant::now(), None));
            self.import_paths(vec![PathBuf::from(src)], PathBuf::from(dst), false);
        }
        // GT_SCENE=delete + GT_DELETE=<pasta>: exclusão definitiva, a mesma do diálogo confirmado.
        if scene.contains("delete")
            && let Ok(path) = std::env::var("GT_DELETE")
        {
            self.bench = Some((Instant::now(), None));
            self.ctrl.start_delete(vec![PathBuf::from(path)]);
        }
        if scene.contains("toast") {
            self.toast(
                t!(
                    "Cópia concluída — 12.480 arquivos · 18,4 GB em 00:00:07.412",
                    "Copy completed — 12,480 files · 18.4 GB in 00:00:07.412"
                ),
                ToastKind::Success,
            );
        }
    }

    /// Quadro da captura durante uma medição: espera a operação terminar e mais alguns quadros,
    /// para a lista recarregar. `None` quando não há medição.
    fn bench_shot(&mut self) -> Option<u64> {
        let (t0, shot) = self.bench.as_mut()?;
        if shot.is_none()
            && let Some(task) = self.ctrl.state.operations.last().filter(|t| !t.is_running)
        {
            let (motor_ms, files, bytes) = task.progress.as_ref().map_or((0, 0, 0), |pr| {
                (
                    pr.elapsed.as_millis(),
                    pr.completed_files,
                    pr.completed_bytes,
                )
            });
            eprintln!(
                "GT_BENCH wall_ms={} motor_ms={motor_ms} arquivos={files} bytes={bytes} erros={} threads={}/{} copy_workers={}",
                t0.elapsed().as_millis(),
                task.error_count,
                task.profile.scanners,
                task.profile.workers,
                task.progress
                    .as_ref()
                    .and_then(|pr| pr.copy_workers)
                    .unwrap_or(0)
            );
            // A captura mostra os números finais da operação.
            self.page = Page::Operations;
            *shot = Some(self.frame_no + 30);
        }
        Some(shot.unwrap_or(u64::MAX))
    }
}

fn save_png(path: &str, img: &egui::ColorImage) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        img.size[0] as u32,
        img.size[1] as u32,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&bytes).map_err(std::io::Error::other)?;
    w.finish().map_err(std::io::Error::other)
}
