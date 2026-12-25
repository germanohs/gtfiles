//! Prévia do item selecionado, lida fora da interface.
use eframe::egui;
use std::path::{Path, PathBuf};

use crate::core::models::ExplorerItem;
use crate::core::operation_progress::CancelToken;
use crate::gui::background::Request;

const PREVIEW_MAX_BYTES: u64 = 256 * 1024;

/// Cada seleção tem um canal próprio. Trocar de item ou recarregar a pasta
/// abandona o resultado anterior, mesmo quando o caminho selecionado é o mesmo.
pub(in crate::gui::app) struct ItemPreview {
    version: u64,
    path: PathBuf,
    cancel: CancelToken,
    request: Request<PreviewData>,
}

#[derive(Default)]
pub(super) struct PreviewData {
    pub(super) target: Option<String>,
    pub(super) text: Option<String>,
}

impl Drop for ItemPreview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl ItemPreview {
    pub(super) fn update<'a>(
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
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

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
        std::fs::write(&path, b"novo").unwrap();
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

        std::fs::remove_file(&path).unwrap();
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some("novo"));
        let other = dir.path().join("outra.txt");
        std::fs::write(&other, b"outra").unwrap();
        let item = ExplorerItem::from_path(&other).unwrap();
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some("outra"));
    }

    #[cfg(unix)]
    #[test]
    fn previa_do_link_inclui_destino_e_texto_com_limite_de_linhas() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("arquivo.txt"), "linha\n".repeat(41)).unwrap();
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
        std::fs::write(&path, "pequeno").unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        std::fs::write(&path, vec![b'a'; PREVIEW_MAX_BYTES as usize + 1]).unwrap();
        let mut slot = None;
        assert_eq!(preview(&mut slot, &item).text.as_deref(), Some(""));
    }
}
