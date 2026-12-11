//! Pré-filtro da pesquisa literal: procura o termo direto nos bytes do arquivo, antes de decodificar.
//!
//! Vale para toda codificação em que um caractere ASCII do texto vem sempre do mesmo byte (UTF-8,
//! ISO-8859-1, Windows-1252, IBM850 e as demais compatíveis com ASCII). Nelas, se o maior trecho
//! ASCII do termo não está nos bytes, o termo não está no texto, e o arquivo é descartado sem
//! validar a codificação, contar linhas nem montar prévia. Quando o trecho aparece, quem decide é
//! o motor completo.
use crate::app::content_reader::ResolvedEncoding;
use memchr::memmem::Finder;

/// Um prefixo do trecho já é condição necessária e mantém curta a sobreposição entre blocos.
const MAX_PREFILTER_BYTES: usize = 64;
/// Fatia varrida entre duas consultas ao cancelamento; cabe no cache L2.
const SCAN_STEP: usize = 256 * 1024;

pub struct RawPrefilter {
    kind: Kind,
    len: usize,
}

enum Kind {
    Exact(Box<Finder<'static>>),
    AsciiInsensitive(regex::bytes::Regex),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawScan {
    /// O trecho do termo está nos bytes.
    Hit,
    Miss,
    /// Byte NUL: arquivo binário.
    Nul,
    Stopped,
}

impl RawPrefilter {
    /// `None` quando o termo não tem nenhum caractere ASCII que sirva de filtro.
    pub fn new(needle: &str, match_case: bool) -> Option<Self> {
        // Sem diferenciar maiúsculas, um termo com acento é casado pelas regras do Unicode, em que
        // `k` também casa com K (kelvin, U+212A) e `s` com ſ (U+017F): essas letras ficam de fora.
        let unicode_folding = !match_case && !needle.is_ascii();
        let run = needle
            .as_bytes()
            .split(|&b| {
                !b.is_ascii() || (unicode_folding && matches!(b, b'k' | b'K' | b's' | b'S'))
            })
            .max_by_key(|run| run.len())?;
        let run = &run[..run.len().min(MAX_PREFILTER_BYTES)];
        if run.is_empty() {
            return None;
        }
        // Trecho sem letras (números, pontuação) não tem caixa a ignorar.
        let kind = if match_case || !run.iter().any(u8::is_ascii_alphabetic) {
            Kind::Exact(Box::new(Finder::new(run).into_owned()))
        } else {
            let pattern = regex::escape(std::str::from_utf8(run).ok()?);
            Kind::AsciiInsensitive(
                regex::bytes::RegexBuilder::new(&pattern)
                    .case_insensitive(true)
                    .unicode(false)
                    .build()
                    .ok()?,
            )
        };
        Some(Self { kind, len: run.len() })
    }

    /// Bytes do fim de um bloco que precisam ser vistos de novo junto com o bloco seguinte.
    pub fn overlap(&self) -> usize {
        self.len - 1
    }

    /// O filtro só vale onde um caractere ASCII do texto vem sempre do mesmo byte ASCII.
    pub fn applies_to(encoding: ResolvedEncoding) -> bool {
        match encoding {
            ResolvedEncoding::Utf8 | ResolvedEncoding::Iso88591 | ResolvedEncoding::Ibm850 => true,
            ResolvedEncoding::Utf16Le
            | ResolvedEncoding::Utf16Be
            | ResolvedEncoding::Utf32Le
            | ResolvedEncoding::Utf32Be => false,
            ResolvedEncoding::EncodingRs(enc) => enc.is_ascii_compatible(),
        }
    }

    fn is_match(&self, haystack: &[u8]) -> bool {
        match &self.kind {
            Kind::Exact(finder) => finder.find(haystack).is_some(),
            Kind::AsciiInsensitive(re) => re.is_match(haystack),
        }
    }

    /// Varre `data` em fatias, parando no primeiro byte NUL ou na primeira ocorrência do trecho.
    pub fn scan(&self, data: &[u8], mut keep_going: impl FnMut() -> bool) -> RawScan {
        let mut start = 0usize;
        while start < data.len() {
            if !keep_going() {
                return RawScan::Stopped;
            }
            let end = (start + SCAN_STEP).min(data.len());
            if memchr::memchr(0, &data[start..end]).is_some() {
                return RawScan::Nul;
            }
            if self.is_match(&data[start.saturating_sub(self.overlap())..end]) {
                return RawScan::Hit;
            }
            start = end;
        }
        RawScan::Miss
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(needle: &str, match_case: bool, data: &[u8]) -> RawScan {
        RawPrefilter::new(needle, match_case).unwrap().scan(data, || true)
    }

    #[test]
    fn ascii_needle_is_the_whole_filter() {
        assert_eq!(scan("Agulha", true, b"palha agulha Agulha"), RawScan::Hit);
        assert_eq!(scan("Agulha", true, b"palha agulha AGULHA"), RawScan::Miss);
        assert_eq!(scan("Agulha", false, b"palha AGULHA"), RawScan::Hit);
        assert_eq!(scan("a.b", false, b"axb"), RawScan::Miss);
        assert_eq!(scan("agulha", false, b"agu\0lha agulha"), RawScan::Nul);
    }

    #[test]
    fn accented_needle_uses_its_longest_ascii_run() {
        // "notifica" serve em UTF-8 e em Latin-1, em que "ção" tem outros bytes.
        let (latin1, _, _) = encoding_rs::WINDOWS_1252.encode("uma Notificação");
        assert_eq!(scan("notificação", false, &latin1), RawScan::Hit);
        assert_eq!(scan("notificação", false, "uma NOTIFICAÇÃO".as_bytes()), RawScan::Hit);
        assert_eq!(scan("notificação", true, "uma Notificação".as_bytes()), RawScan::Miss);
        assert!(RawPrefilter::new("é", false).is_none());
        assert!(RawPrefilter::new("çã", true).is_none());
    }

    #[test]
    fn unicode_folding_keeps_k_and_s_out_of_the_run() {
        // "ſ" (U+017F) casa com "s" sem diferenciar maiúsculas; o trecho não pode exigir o byte 's'.
        assert_eq!(scan("ação sk", false, "AÇÃO ſK".as_bytes()), RawScan::Hit);
        assert!(RawPrefilter::new("ksé", false).is_none());
        assert_eq!(scan("ksé", true, "ksé".as_bytes()), RawScan::Hit);
    }

    #[test]
    fn match_across_scan_steps_and_stop() {
        let mut data = vec![b'x'; SCAN_STEP - 3];
        data.extend_from_slice(b"agulha");
        assert_eq!(scan("agulha", true, &data), RawScan::Hit);
        let pre = RawPrefilter::new("agulha", true).unwrap();
        assert_eq!(pre.scan(&data, || false), RawScan::Stopped);
    }
}
