//! Pré-filtro da pesquisa literal: procura o termo direto nos bytes do arquivo, antes de decodificar.
//!
//! Vale para toda codificação em que um caractere ASCII do texto vem sempre do mesmo byte (UTF-8,
//! ISO-8859-1, Windows-1252, IBM850 e as demais compatíveis com ASCII). Nelas, se o maior trecho
//! ASCII do termo não está nos bytes, o termo não está no texto, e o arquivo é descartado sem
//! validar a codificação, contar linhas nem montar prévia. Quando o trecho aparece, quem decide é
//! o motor completo.
use memchr::memmem::Finder;

use crate::app::content_reader::ResolvedEncoding;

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
    #[cfg(target_arch = "x86_64")]
    Pair {
        needle: Box<[u8]>,
        a: usize,
        b: usize,
    },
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
            #[cfg(target_arch = "x86_64")]
            if run.len() >= 2 && std::is_x86_feature_detected!("avx2") {
                let rank = |i: &usize| crate::core::matcher::ascii_freq_rank(run[*i]);
                let a = (0..run.len()).min_by_key(rank)?;
                let b = (0..run.len())
                    .filter(|&i| i != a)
                    .min_by_key(|&i| (run[i].eq_ignore_ascii_case(&run[a]), rank(&i)))?;
                return Some(Self {
                    kind: Kind::Pair {
                        needle: run.into(),
                        a,
                        b,
                    },
                    len: run.len(),
                });
            }
            let pattern = regex::escape(std::str::from_utf8(run).ok()?);
            Kind::AsciiInsensitive(
                regex::bytes::RegexBuilder::new(&pattern)
                    .case_insensitive(true)
                    .unicode(false)
                    .build()
                    .ok()?,
            )
        };
        Some(Self {
            kind,
            len: run.len(),
        })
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
            #[cfg(target_arch = "x86_64")]
            // SAFETY: Pair is only constructed after runtime feature detection.
            Kind::Pair { needle, a, b } => unsafe { pair_search(haystack, needle, *a, *b) },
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

/// Compare two uncommon bytes at 32 possible starts. OR 0x20 may also fold
/// punctuation, so every surviving window is checked with exact ASCII rules.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn pair_search(h: &[u8], n: &[u8], a: usize, b: usize) -> bool {
    use std::arch::x86_64::*;
    if h.len() < n.len() {
        return false;
    }
    let count = h.len() - n.len() + 1;
    let lower = _mm256_set1_epi8(32);
    let first = _mm256_set1_epi8((n[a] | 32) as i8);
    let second = _mm256_set1_epi8((n[b] | 32) as i8);
    let mut pos = 0;
    while count - pos >= 32 {
        // SAFETY: both offsets are within n, and all 32 complete windows fit in h.
        let x = unsafe { _mm256_loadu_si256(h.as_ptr().add(pos + a).cast()) };
        // SAFETY: as above.
        let y = unsafe { _mm256_loadu_si256(h.as_ptr().add(pos + b).cast()) };
        let u = _mm256_cmpeq_epi8(_mm256_or_si256(x, lower), first);
        let v = _mm256_cmpeq_epi8(_mm256_or_si256(y, lower), second);
        let mut mask = _mm256_movemask_epi8(_mm256_and_si256(u, v)) as u32;
        while mask != 0 {
            let i = pos + mask.trailing_zeros() as usize;
            if h[i..i + n.len()].eq_ignore_ascii_case(n) {
                return true;
            }
            mask &= mask - 1;
        }
        pos += 32;
    }
    (pos..count)
        .any(|i| h[i + a].eq_ignore_ascii_case(&n[a]) && h[i..i + n.len()].eq_ignore_ascii_case(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(needle: &str, match_case: bool, data: &[u8]) -> RawScan {
        RawPrefilter::new(needle, match_case)
            .unwrap()
            .scan(data, || true)
    }

    #[test]
    fn ascii_pair_matches_reference_at_every_alignment() {
        for word in [
            "xX",
            "0A",
            "a@d",
            "B[b",
            "cod-estabel",
            "Äbcd",
            "GT_files_718",
        ] {
            let filter = RawPrefilter::new(word, false).unwrap();
            let run = word.trim_start_matches('Ä').as_bytes();
            for i in 0..100 {
                let mut data = vec![b'!'; i];
                data.extend(run.to_ascii_uppercase());
                data.extend(vec![b'#'; 99 - i]);
                for j in 0..=run.len() {
                    if j > 0 {
                        data[i + j - 1] ^= 0x10;
                    }
                    assert_eq!(
                        filter.is_match(&data),
                        data.windows(run.len()).any(|s| s.eq_ignore_ascii_case(run))
                    );
                }
            }
        }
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
        assert_eq!(
            scan("notificação", false, "uma NOTIFICAÇÃO".as_bytes()),
            RawScan::Hit
        );
        assert_eq!(
            scan("notificação", true, "uma Notificação".as_bytes()),
            RawScan::Miss
        );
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
