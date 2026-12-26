//! Prévia do item selecionado, lida fora da interface.
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kit_rune::rune::{Image, ImageCache, ImageLimits, Waker};

use crate::core::models::ExplorerItem;
use crate::core::operation_progress::CancelToken;
use crate::gui::background::Request;

const TEXT_MAX_BYTES: u64 = 256 * 1024;
const IMAGE_MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Um traço longo faz o SVG levar minutos, e o Rune não interrompe um desenho começado.
const SVG_MAX_BYTES: u64 = 512 * 1024;
/// Um SVG por vez: os outros decodificadores do Rune, que são só 4, ficam livres para as fotos.
static SVG_TURN: Mutex<()> = Mutex::new(());
/// Maior lado da imagem, em pontos: a largura máxima do painel.
const IMAGE_SIDE: f32 = 460.0;
/// Quem percorre a pasta com as setas não espera a leitura de cada foto pelo caminho.
const IMAGE_DELAY: Duration = Duration::from_millis(120);
/// Primeiro texto imediato. Ao manter uma seta pressionada, só abrir o último.
const RAPID_SELECTION: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Image,
}

pub(super) enum Content {
    Text(String),
    Image(Image),
    Unavailable(String),
}

#[derive(Default)]
pub(super) struct PreviewData {
    /// Para onde o link simbólico aponta.
    pub(super) target: Option<String>,
    pub(super) content: Option<Content>,
}

/// Cada seleção tem um canal próprio. Trocar de item, ou o arquivo mudar no disco,
/// abandona o resultado anterior.
pub(super) struct ItemPreview {
    version: u64,
    pub(super) item: ExplorerItem,
    cancel: CancelToken,
    selected: Instant,
    delay: Duration,
    request: Request<PreviewData>,
}

impl Drop for ItemPreview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl ItemPreview {
    /// Mantém em `slot` a prévia de `item`. Devolve `true` quando ela acaba de chegar.
    pub(super) fn update(
        slot: &mut Option<Self>,
        waker: &Waker,
        version: u64,
        item: Option<&ExplorerItem>,
        now: Instant,
    ) -> bool {
        let kind = item.and_then(kind_of);
        let Some(item) = item.filter(|item| item.is_symlink || kind.is_some()) else {
            *slot = None;
            return false;
        };
        if slot
            .as_ref()
            .is_none_or(|old| !old.still_valid(version, item))
        {
            let rapid = slot.as_ref().is_some_and(|old| {
                old.item.full_path != item.full_path
                    && now.saturating_duration_since(old.selected) < RAPID_SELECTION
            });
            let delay = match kind {
                Some(Kind::Image) => IMAGE_DELAY,
                Some(Kind::Text) if rapid => RAPID_SELECTION,
                _ => Duration::ZERO,
            };
            // Substituir o slot cancela a leitura anterior. O relógio da janela
            // cuida da espera, sem criar uma thread para cada item de passagem.
            *slot = Some(Self {
                version,
                item: item.clone(),
                cancel: CancelToken::new(),
                selected: now,
                delay,
                request: Request::Idle,
            });
        }
        let Some(current) = slot else { return false };
        if current.remaining(now) == Some(Duration::ZERO) {
            let (path, link) = (item.full_path.clone(), item.is_symlink);
            let (worker_cancel, worker_waker) = (current.cancel.clone(), waker.clone());
            current.request = Request::start(waker, move || {
                Ok(read(&path, link, kind, &worker_waker, &worker_cancel))
            });
            // Se a thread não pôde iniciar, não haverá um aviso posterior.
            if matches!(current.request, Request::Done(_)) {
                return true;
            }
        }
        current.request.poll()
    }

    pub(super) fn remaining(&self, now: Instant) -> Option<Duration> {
        matches!(self.request, Request::Idle).then(|| {
            self.delay
                .saturating_sub(now.saturating_duration_since(self.selected))
        })
    }

    /// Reler a pasta (`version`) não descarta a prévia de um arquivo que não mudou. Um link e uma
    /// falha são lidos de novo: o destino e as permissões mudam sem alterar a data do item.
    fn still_valid(&self, version: u64, item: &ExplorerItem) -> bool {
        let old = &self.item;
        let failed = self.result().is_some_and(|result| {
            result.map_or(true, |data| {
                matches!(data.content, Some(Content::Unavailable(_)))
            })
        });
        old.full_path == item.full_path
            && old.size == item.size
            && old.modified == item.modified
            && (self.version == version || !(item.is_symlink || failed))
    }

    /// `None` enquanto a leitura não termina.
    pub(super) fn result(&self) -> Option<Result<&PreviewData, &str>> {
        match &self.request {
            Request::Done(result) => Some(result.as_ref().map_err(String::as_str)),
            _ => None,
        }
    }
}

/// A prévia que o item pode ter, pela extensão e pelo tamanho.
pub(super) fn kind_of(item: &ExplorerItem) -> Option<Kind> {
    if item.is_directory || item.size == 0 {
        None
    } else if item.size <= TEXT_MAX_BYTES && is_text_like(&item.extension) {
        Some(Kind::Text)
    } else if item.size <= image_max_bytes(&item.extension) {
        Some(Kind::Image)
    } else {
        None
    }
}

/// As imagens que o Rune decodifica com as partes ligadas no kit (AVIF e HEIC ficam de fora).
fn image_max_bytes(ext: &str) -> u64 {
    match ext {
        "PNG" | "JPG" | "JPEG" | "WEBP" | "GIF" | "BMP" | "ICO" => IMAGE_MAX_BYTES,
        "SVG" => SVG_MAX_BYTES,
        _ => 0,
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

fn read(
    path: &Path,
    link: bool,
    kind: Option<Kind>,
    waker: &Waker,
    cancel: &CancelToken,
) -> PreviewData {
    let mut data = PreviewData::default();
    if link && !cancel.is_cancelled() {
        data.target = std::fs::read_link(path)
            .ok()
            .map(|t| t.to_string_lossy().into_owned());
    }
    if cancel.is_cancelled() {
        return data;
    }
    let content = match kind {
        Some(Kind::Text) => read_text(path).map(|text| text.map(Content::Text)),
        Some(Kind::Image) => read_image(path, waker, cancel).map(|image| image.map(Content::Image)),
        None => Ok(None),
    };
    data.content = content.unwrap_or_else(|error| {
        Some(Content::Unavailable(tf!(
            "Prévia indisponível: {error}",
            "Preview unavailable: {error}"
        )))
    });
    data
}

/// Só um arquivo comum, de até `max` bytes: ele pode ter crescido depois de listado.
fn open_file(path: &Path, max: u64) -> io::Result<Option<File>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Um link pode apontar para uma fila FIFO ou terminal.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    Ok((meta.is_file() && meta.len() <= max).then_some(file))
}

fn read_text(path: &Path) -> io::Result<Option<String>> {
    let Some(mut file) = open_file(path, TEXT_MAX_BYTES)? else {
        return Ok(None);
    };
    let mut buf = [0u8; 4096];
    let n = file.read(&mut buf)?;
    let buf = &buf[..n];
    if buf.contains(&0) {
        return Ok(Some(t!("(conteúdo binário)", "(binary content)").into()));
    }
    let text = String::from_utf8_lossy(buf);
    let mut out: String = text.lines().take(40).collect::<Vec<_>>().join("\n");
    if n == 4096 {
        out.push_str("\n…");
    }
    Ok(Some(out))
}

/// A imagem já reduzida ao tamanho do painel; de uma animação, o primeiro quadro.
fn read_image(path: &Path, waker: &Waker, cancel: &CancelToken) -> io::Result<Option<Image>> {
    let Some(file) = open_file(path, IMAGE_MAX_BYTES)? else {
        return Ok(None);
    };
    let unreadable = || {
        io::Error::other(t!(
            "não foi possível ler a imagem",
            "could not read the image"
        ))
    };
    let mut file = file.take(IMAGE_MAX_BYTES);
    let mut bytes = Vec::new();
    // Aos poucos, para parar quando a pessoa sai do item: a pasta pode estar na rede.
    while !cancel.is_cancelled() && file.by_ref().take(1 << 20).read_to_end(&mut bytes)? > 0 {}
    // O Rune olha o conteúdo, não a extensão. Nenhuma foto começa com `<` ou é um gzip, que com
    // 4 KB já guarda um SVG de minutos.
    let mut start = bytes
        .iter()
        .filter(|b| !b"\xef\xbb\xbf \t\r\n\x0c".contains(b));
    let svg = start.next() == Some(&b'<');
    if bytes.starts_with(b"\x1f\x8b") || (svg && bytes.len() as u64 > SVG_MAX_BYTES) {
        return Err(unreadable());
    }
    let _turn = svg.then(|| SVG_TURN.lock().unwrap());
    if cancel.is_cancelled() {
        return Ok(None);
    }
    // Panoramas passam do lado máximo de fábrica; o teto de memória do Rune (256 MiB) continua.
    let limits = ImageLimits::new().with_max_source_side(16_384);
    let image =
        ImageCache::new(waker.clone()).load_scaled_with_limits(bytes, IMAGE_SIDE, 2.0, limits);
    match image.wait() {
        Ok(_) => Ok(Some(image)),
        Err(_) => Err(unreadable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn waker() -> Waker {
        std::sync::Arc::new(|| {})
    }

    fn preview<'a>(slot: &'a mut Option<ItemPreview>, item: &ExplorerItem) -> &'a PreviewData {
        let limit = Instant::now() + Duration::from_secs(5);
        let mut received = ItemPreview::update(slot, &waker(), 2, Some(item), Instant::now());
        while !received && slot.as_ref().unwrap().result().is_none() {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(1));
            received = ItemPreview::update(slot, &waker(), 2, Some(item), Instant::now());
        }
        slot.as_ref().unwrap().result().unwrap().unwrap()
    }

    fn text(data: &PreviewData) -> Option<&str> {
        match &data.content {
            Some(Content::Text(text)) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn nao_cria_thread_para_cada_foto_de_passagem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("imagem.png");
        std::fs::write(&path, b"arquivo de teste").unwrap();
        let mut photo = ExplorerItem::from_path(&path).unwrap();
        let mut slot = None;
        for i in 0..32 {
            photo.full_path = dir.path().join(format!("{i}.png"));
            assert!(!ItemPreview::update(
                &mut slot,
                &waker(),
                0,
                Some(&photo),
                Instant::now()
            ));
            assert!(
                matches!(slot.as_ref().unwrap().request, Request::Idle),
                "a espera da foto não deve ocupar uma thread"
            );
        }
        ItemPreview::update(&mut slot, &waker(), 0, None, Instant::now());
        assert!(slot.is_none());
    }

    #[test]
    fn primeiro_texto_imediato_e_apenas_o_ultimo_de_uma_sequencia_rapida() {
        let dir = tempfile::tempdir().unwrap();
        let [a, b, c] = ["um.txt", "dois.txt", "tres.txt"].map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, name).unwrap();
            ExplorerItem::from_path(&path).unwrap()
        });
        let mut slot = None;
        let start = Instant::now();
        ItemPreview::update(&mut slot, &waker(), 2, Some(&a), start);
        assert!(slot.as_ref().unwrap().remaining(start).is_none());
        let next = start + RAPID_SELECTION / 2;
        ItemPreview::update(&mut slot, &waker(), 2, Some(&b), next);
        let skipped = slot.as_ref().unwrap();
        assert_eq!(skipped.remaining(next), Some(RAPID_SELECTION));
        let cancel = skipped.cancel.clone();
        let last = next + RAPID_SELECTION / 2;
        ItemPreview::update(&mut slot, &waker(), 2, Some(&c), last);
        assert!(cancel.is_cancelled());
        let early = next + RAPID_SELECTION;
        ItemPreview::update(&mut slot, &waker(), 2, Some(&c), early);
        assert_eq!(
            slot.as_ref().unwrap().remaining(early),
            Some(RAPID_SELECTION / 2)
        );
        let due = last + RAPID_SELECTION;
        ItemPreview::update(&mut slot, &waker(), 2, Some(&c), due);
        assert!(slot.as_ref().unwrap().remaining(due).is_none());
        assert_eq!(text(preview(&mut slot, &c)), Some("tres.txt"));
    }

    #[test]
    fn so_o_arquivo_que_mudou_ou_outra_selecao_descarta_a_previa() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("teste.txt");
        std::fs::write(&path, b"antigo").unwrap();
        let before = ExplorerItem::from_path(&path).unwrap();
        let cancel = CancelToken::new();
        let (tx, rx) = mpsc::channel();
        let mut slot = Some(ItemPreview {
            selected: Instant::now(),
            delay: Duration::ZERO,
            version: 1,
            item: before.clone(),
            cancel: cancel.clone(),
            request: Request::Pending(rx),
        });
        ItemPreview::update(&mut slot, &waker(), 2, Some(&before), Instant::now());
        assert!(!cancel.is_cancelled(), "a pasta foi relida, o arquivo não");

        std::fs::write(&path, b"mais novo").unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        assert_eq!(text(preview(&mut slot, &item)), Some("mais novo"));
        assert!(cancel.is_cancelled());
        assert!(tx.send(Ok(PreviewData::default())).is_err());

        std::fs::remove_file(&path).unwrap();
        assert_eq!(text(preview(&mut slot, &item)), Some("mais novo"));
        let other = dir.path().join("outra.txt");
        std::fs::write(&other, b"outra").unwrap();
        let item = ExplorerItem::from_path(&other).unwrap();
        assert_eq!(text(preview(&mut slot, &item)), Some("outra"));
        ItemPreview::update(&mut slot, &waker(), 2, None, Instant::now());
        assert!(slot.is_none(), "sem um item não fica prévia");
    }

    #[test]
    fn reler_a_pasta_tenta_de_novo_a_previa_que_falhou() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nota.txt");
        std::fs::write(&path, b"nota").unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        let failed = PreviewData {
            content: Some(Content::Unavailable("sem permissão".into())),
            ..Default::default()
        };
        let mut slot = Some(ItemPreview {
            selected: Instant::now(),
            delay: Duration::ZERO,
            version: 1,
            item: item.clone(),
            cancel: CancelToken::new(),
            request: Request::Done(Ok(failed)),
        });
        assert_eq!(text(preview(&mut slot, &item)), Some("nota"));
    }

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
        assert_eq!(text(data).unwrap().lines().count(), 40);
    }

    #[test]
    fn previa_recusa_arquivos_que_cresceram_apos_listagem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("teste.txt");
        std::fs::write(&path, "pequeno").unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        std::fs::write(&path, vec![b'a'; TEXT_MAX_BYTES as usize + 1]).unwrap();
        let mut slot = None;
        assert!(preview(&mut slot, &item).content.is_none());
    }

    #[test]
    fn imagem_e_reduzida_ao_painel_e_a_estragada_explica() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("foto.png");
        let pixels = kit_rune::rune::Pixels::from_rgba(1840, 920, vec![200; 1840 * 920 * 4]);
        std::fs::write(&path, pixels.to_png().unwrap()).unwrap();
        let item = ExplorerItem::from_path(&path).unwrap();
        let mut slot = None;
        let Some(Content::Image(image)) = &preview(&mut slot, &item).content else {
            panic!("a imagem não foi lida");
        };
        assert_eq!(image.size(), Some([920, 460]));

        let bad = dir.path().join("ruim.png");
        std::fs::write(&bad, "não é uma imagem").unwrap();
        let item = ExplorerItem::from_path(&bad).unwrap();
        assert!(matches!(
            preview(&mut slot, &item).content,
            Some(Content::Unavailable(_))
        ));
    }

    #[test]
    fn um_svg_espera_o_outro_e_a_foto_nao() {
        let dir = tempfile::tempdir().unwrap();
        let drawing = dir.path().join("desenho.svg");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#;
        std::fs::write(&drawing, svg).unwrap();
        let drawing = ExplorerItem::from_path(&drawing).unwrap();
        let photo = dir.path().join("foto.png");
        let pixels = kit_rune::rune::Pixels::from_rgba(8, 8, vec![200; 8 * 8 * 4]);
        std::fs::write(&photo, pixels.to_png().unwrap()).unwrap();
        let photo = ExplorerItem::from_path(&photo).unwrap();

        let turn = SVG_TURN.lock().unwrap();
        let (mut waiting, mut slot) = (None, None);
        ItemPreview::update(&mut waiting, &waker(), 2, Some(&drawing), Instant::now());
        let content = &preview(&mut slot, &photo).content;
        assert!(matches!(content, Some(Content::Image(_))));
        ItemPreview::update(&mut waiting, &waker(), 2, Some(&drawing), Instant::now());
        assert!(waiting.as_ref().unwrap().request.pending());
        drop(turn);
        let content = &preview(&mut waiting, &drawing).content;
        assert!(matches!(content, Some(Content::Image(_))));
    }

    #[test]
    fn svg_grande_ou_compactado_nao_e_desenhado_com_nenhuma_extensao() {
        let dir = tempfile::tempdir().unwrap();
        let mut big = b"\xef\xbb\xbf\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec();
        big.resize(SVG_MAX_BYTES as usize + 1, b' ');
        let path = dir.path().join("grande.svg");
        std::fs::write(&path, &big).unwrap();
        assert!(kind_of(&ExplorerItem::from_path(&path).unwrap()).is_none());
        for (name, bytes) in [("grande.png", &big[..]), ("gzip.svg", b"\x1f\x8b\x08")] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(read_image(&path, &waker(), &CancelToken::new()).is_err());
        }
        let left = CancelToken::new();
        left.cancel();
        let path = dir.path().join("grande.png");
        assert!(matches!(read_image(&path, &waker(), &left), Ok(None)));
    }
}
