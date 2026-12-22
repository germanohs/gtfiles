use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocumentKind {
    Word,
    Excel,
    PowerPoint,
    Pdf,
    LegacyOffice,
}

/// Mesma classificação para o filtro de busca e os extratores, sem alocar.
pub(crate) fn document_kind(ext: &str) -> Option<DocumentKind> {
    if !matches!(ext.len(), 3 | 4) {
        return None;
    }
    let mut bytes = [0u8; 4];
    let key = &mut bytes[..ext.len()];
    key.copy_from_slice(ext.as_bytes());
    key.make_ascii_lowercase();
    match &*key {
        b"docx" | b"docm" | b"dotx" | b"dotm" => Some(DocumentKind::Word),
        b"xlsx" | b"xlsm" | b"xltx" | b"xltm" => Some(DocumentKind::Excel),
        b"pptx" | b"pptm" | b"ppsx" | b"ppsm" | b"potx" | b"potm" => Some(DocumentKind::PowerPoint),
        b"pdf" => Some(DocumentKind::Pdf),
        b"doc" | b"dot" | b"xls" | b"xlt" | b"xlsb" | b"ppt" | b"pps" | b"pot" => {
            Some(DocumentKind::LegacyOffice)
        }
        _ => None,
    }
}

pub fn is_word_ext(ext: &str) -> bool {
    document_kind(ext) == Some(DocumentKind::Word)
}

pub fn is_excel_ext(ext: &str) -> bool {
    document_kind(ext) == Some(DocumentKind::Excel)
}

pub fn is_powerpoint_ext(ext: &str) -> bool {
    document_kind(ext) == Some(DocumentKind::PowerPoint)
}

pub fn is_ooxml_ext(ext: &str) -> bool {
    matches!(
        document_kind(ext),
        Some(DocumentKind::Word | DocumentKind::Excel | DocumentKind::PowerPoint)
    )
}

pub fn is_pdf_ext(ext: &str) -> bool {
    document_kind(ext) == Some(DocumentKind::Pdf)
}

pub fn is_legacy_office_ext(ext: &str) -> bool {
    document_kind(ext) == Some(DocumentKind::LegacyOffice)
}

pub fn is_document_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(document_kind)
        .is_some()
}

#[inline(always)]
fn is_disallowed_ascii_byte(b: u8) -> bool {
    // Sem tabela na memória: expressão bitwise/aritmética permite auto-vetorização AVX2/SSE2 pelo LLVM.
    // ESC (0x1B) é texto: logs coloridos (ANSI) passariam de 1% e sumiriam da pesquisa.
    ((b < 0x20) & (b != b'\t') & (b != b'\n') & (b != b'\r') & (b != 0x0C) & (b != 0x1B))
        | (b == 0x7F)
}

#[inline]
fn count_ascii_disallowed_chunked(bytes: &[u8]) -> u64 {
    let mut total = 0u64;
    // Acumula em u8 dentro de blocos de 128 bytes para permitir redução SIMD `psadbw`/`vpaddb` sem overflow.
    for chunk in bytes.chunks(128) {
        let mut local = 0u8;
        for &b in chunk {
            local += is_disallowed_ascii_byte(b) as u8;
        }
        total += local as u64;
    }
    total
}

/// Conta caracteres UTF-8 e controles não permitidos diretamente sobre os bytes,
/// produzindo exatamente o mesmo resultado de `block.chars().filter(is_disallowed_control)`
/// com vetorização SIMD no caminho ASCII.
pub fn count_disallowed_utf8_controls(s: &str) -> (u64, u64) {
    let bytes = s.as_bytes();
    if s.is_ascii() {
        return (bytes.len() as u64, count_ascii_disallowed_chunked(bytes));
    }

    let mut controls = 0u64;
    let mut total_chars = 0u64;
    for chunk in bytes.chunks(128) {
        let mut local_ctrl = 0u8;
        let mut local_chars = 0u8;
        for &b in chunk {
            local_ctrl += is_disallowed_ascii_byte(b) as u8;
            local_chars += ((b & 0xC0) != 0x80) as u8;
        }
        controls += local_ctrl as u64;
        total_chars += local_chars as u64;
    }

    // Controles C1 Unicode (U+0080..=U+009F) em UTF-8 têm sempre a forma [0xC2, 0x80..=0x9F].
    for pos in memchr::memchr_iter(0xC2, bytes) {
        if let Some(&next) = bytes.get(pos + 1)
            && (0x80..=0x9F).contains(&next)
        {
            controls += 1;
        }
    }
    (total_chars, controls)
}

/// Contagem cumulativa do arquivo, inclusive quando um bloco contém vários bytes por caractere.
#[derive(Default)]
pub(crate) struct TextStats {
    chars: u64,
    controls: u64,
}

impl TextStats {
    /// Um byte NUL invalida o arquivo, independentemente da proporção de controles.
    pub(crate) fn observe(&mut self, text: &str) -> Option<usize> {
        if memchr::memchr(0, text.as_bytes()).is_some() {
            return None;
        }
        Some(self.observe_without_nul(text))
    }

    pub(crate) fn observe_without_nul(&mut self, text: &str) -> usize {
        let (chars, controls) = count_disallowed_utf8_controls(text);
        self.chars += chars;
        self.controls += controls;
        chars as usize
    }

    /// A busca literal pode interromper cedo quando o bloco já tem mais de 5% de controles.
    pub(crate) fn clearly_binary(&self) -> bool {
        self.chars >= 8192 && self.controls > self.chars / 20
    }

    /// Em todos os modos, o limite final é de 1% do arquivo completo.
    pub(crate) fn is_binary(&self) -> bool {
        self.controls > self.chars / 100
    }
}

/// Extensões conhecidamente binárias/não-texto (estritamente ordenadas para `binary_search`).
/// Mesclada do motor `FindTextInFilesRust2` com exceção dinâmica para Office/PDF quando habilitados.
pub const KNOWN_BINARY_EXTENSIONS: &[&str] = &[
    "3gp",
    "7z",
    "a",
    "aac",
    "accdb",
    "aiff",
    "apk",
    "appimage",
    "arj",
    "avi",
    "avif",
    "bin",
    "bmp",
    "bz2",
    "cab",
    "chm",
    "class",
    "crate",
    "cur",
    "db3",
    "dds",
    "deb",
    "dll",
    "dmg",
    "dng",
    "doc",
    "docx",
    "dot",
    "dotx",
    "drv",
    "dylib",
    "ear",
    "elf",
    "eot",
    "epub",
    "exe",
    "exr",
    "fdb",
    "flac",
    "flv",
    "gguf",
    "gif",
    "gz",
    "h5",
    "hdf5",
    "heic",
    "heif",
    "ico",
    "ilk",
    "img",
    "ipa",
    "ipch",
    "iso",
    "jar",
    "jpeg",
    "jpg",
    "lib",
    "lnk",
    "lz4",
    "lzma",
    "m4a",
    "m4v",
    "mdb",
    "mid",
    "midi",
    "mkv",
    "mobi",
    "mov",
    "mp3",
    "mp4",
    "mpeg",
    "mpg",
    "msi",
    "msp",
    "npy",
    "npz",
    "nupkg",
    "o",
    "obj",
    "ocx",
    "odp",
    "ods",
    "odt",
    "oga",
    "ogg",
    "onnx",
    "opus",
    "otf",
    "parquet",
    "pch",
    "pdb",
    "pdf",
    "pkg",
    "pkl",
    "png",
    "pps",
    "ppsx",
    "ppt",
    "pptx",
    "psd",
    "pyc",
    "pyd",
    "pyo",
    "qcow2",
    "rar",
    "raw",
    "rlib",
    "rmeta",
    "rpm",
    "safetensors",
    "scr",
    "so",
    "sqlite",
    "sqlite3",
    "sys",
    "tar",
    "tbz2",
    "tga",
    "tgz",
    "tif",
    "tiff",
    "ttf",
    "txz",
    "vhd",
    "vhdx",
    "vmdk",
    "war",
    "wasm",
    "wav",
    "webm",
    "webp",
    "whl",
    "wma",
    "wmv",
    "woff",
    "woff2",
    "xcf",
    "xls",
    "xlsb",
    "xlsm",
    "xlsx",
    "xz",
    "zip",
    "zst",
];

/// Verificação zero-alloc na pilha (Camada 1) de extensões conhecidamente binárias.
pub fn is_known_binary_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    if !ext.is_ascii() || ext.len() > 16 {
        return false;
    }
    let mut buf = [0u8; 16];
    for (dst, &src) in buf.iter_mut().zip(ext.as_bytes()) {
        *dst = src.to_ascii_lowercase();
    }
    let Ok(lower) = std::str::from_utf8(&buf[..ext.len()]) else {
        return false;
    };
    KNOWN_BINARY_EXTENSIONS.binary_search(&lower).is_ok()
}

/// Camada 1 integrada ao GT Files: ignora binários antes de `statx`/`open()`,
/// preservando Office/PDF quando `search_documents` estiver ativo.
pub fn is_skippable_binary_extension(path: &Path, search_documents: bool) -> bool {
    if search_documents && is_document_path(path) {
        return false;
    }
    is_known_binary_extension(path)
}

/// Camada 2: assinaturas mágicas binárias combinadas (preservando UTF-16 e UTF-32!).
pub fn has_binary_magic(buf: &[u8]) -> bool {
    const MAGIC_PREFIXES: &[&[u8]] = &[
        b"\x7fELF",             // ELF executável / .so
        b"%PDF-",               // PDF
        b"\x89PNG\r\n\x1a\n",   // PNG
        b"\xff\xd8\xff",        // JPEG
        b"GIF87a",              // GIF87a
        b"GIF89a",              // GIF89a
        b"PK\x03\x04",          // ZIP / OOXML / JAR
        b"PK\x05\x06",          // ZIP vazio
        b"PK\x07\x08",          // ZIP spanned
        b"\xd0\xcf\x11\xe0",    // OLE2 (.doc / .xls / .ppt / .msi)
        b"\x1f\x8b\x08",        // GZIP
        b"7z\xbc\xaf\x27\x1c",  // 7-Zip
        b"Rar!",                // RAR
        b"\xfd7zXZ\x00",        // XZ
        b"\x28\xb5\x2f\xfd",    // Zstandard
        b"\xca\xfe\xba\xbe",    // Java class / Mach-O fat
        b"\xfe\xed\xfa\xce",    // Mach-O 32 BE
        b"\xfe\xed\xfa\xcf",    // Mach-O 64 BE
        b"\xce\xfa\xed\xfe",    // Mach-O 32 LE
        b"\xcf\xfa\xed\xfe",    // Mach-O 64 LE
        b"SQLite format 3\x00", // SQLite 3
        b"fLaC",                // FLAC
        b"wOFF",                // WOFF
        b"wOF2",                // WOFF2
    ];

    if MAGIC_PREFIXES.iter().any(|prefix| buf.starts_with(prefix)) {
        return true;
    }

    // BZip2: "BZh" + nível ('1'..'9') + pi magic 0x314159265359
    if buf.len() >= 10
        && buf.starts_with(b"BZh")
        && (b'1'..=b'9').contains(&buf[3])
        && &buf[4..10] == b"\x31\x41\x59\x26\x53\x59"
    {
        return true;
    }

    // RIFF (WAVE / AVI / WEBP)
    if buf.len() >= 12
        && buf.starts_with(b"RIFF")
        && matches!(&buf[8..12], b"WAVE" | b"AVI " | b"WEBP")
    {
        return true;
    }

    false
}
