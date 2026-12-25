//! Decide, pelos bytes do arquivo, se vale rodar o motor completo.
use std::fs::File;
use std::io::{self, Read};

use super::FindTextContentWorker;
use crate::app::content_prefilter::{RawPrefilter, RawScan};
use crate::app::content_reader::{
    ContentReadError, READ_BUFFER_SIZE, ResolvedEncoding, resolve_encoding,
};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::ContentEncoding;
use crate::platform::fs_ops::MappedFile;

/// Arquivo que cabe aqui é lido com uma chamada só e pesquisado na memória.
const FILE_BUFFER_SIZE: usize = 256 * 1024;
/// A partir deste tamanho o pré-filtro varre o arquivo mapeado, onde o sistema permite. Abaixo
/// disso, criar e desfazer o mapeamento custa mais que copiar os bytes.
const MMAP_MIN_BYTES: u64 = 128 * 1024;

#[derive(Clone, Copy)]
struct ByteFilter<'a> {
    filter: &'a RawPrefilter,
    encoding: (ResolvedEncoding, usize),
}

/// O que o pré-filtro concluiu sobre um arquivo aberto.
pub(super) enum Prefiltered {
    /// O termo não está no arquivo.
    NoMatch,
    /// O arquivo inteiro está nos primeiros bytes do buffer; o motor decide lendo dali.
    InBuffer(usize, Option<(ResolvedEncoding, usize)>),
    /// Continua usando o mapeamento em blocos, sem reler o arquivo via read.
    Mapped(MappedFile),
    /// O motor decide lendo o arquivo do disco.
    Stream,
}

pub(super) fn file_changed_error() -> ContentReadError {
    ContentReadError::Io(io::Error::other(t!(
        "O arquivo mudou de tamanho durante a pesquisa.",
        "The file changed size during the search."
    )))
}

impl FindTextContentWorker {
    /// Decide, olhando só os bytes, se vale rodar o motor completo no arquivo.
    pub(super) fn prefilter_file(
        &mut self,
        file: &mut File,
        whole: &mut Vec<u8>,
        cancel: &CancelToken,
    ) -> Result<Prefiltered, ContentReadError> {
        let len = file.metadata()?.len();
        // Tamanho zero não diz nada: os arquivos de /proc informam zero e têm conteúdo.
        if len == 0 {
            return Ok(Prefiltered::Stream);
        }

        if len >= MMAP_MIN_BYTES
            && self.map_large_files
            && self.prefilter.is_some()
            && let Some(map) = MappedFile::map(file, len)
        {
            return self.prefilter_mapped(file, map, cancel);
        }
        if len > FILE_BUFFER_SIZE as u64 && self.prefilter.is_none() {
            return Ok(Prefiltered::Stream);
        }
        self.prefilter_blocks(file, len, whole, cancel)
    }

    fn prefilter_mapped(
        &mut self,
        file: &File,
        map: MappedFile,
        cancel: &CancelToken,
    ) -> Result<Prefiltered, ContentReadError> {
        let data = map.bytes();
        // A detecção de codificação roda numa cópia: os bytes mapeados podem mudar.
        let sample_len = data.len().min(READ_BUFFER_SIZE);
        self.read_buffer[..sample_len].copy_from_slice(&data[..sample_len]);
        let outcome = match self.prefilter_for(&self.read_buffer[..sample_len]) {
            Ok(Some(pre)) => Ok(pre.filter.scan(data, || !cancel.is_cancelled())),
            Ok(None) => Ok(RawScan::Hit),
            Err(err) => Err(err),
        };
        if map.faulted() {
            return Err(file_changed_error());
        }
        match outcome? {
            RawScan::Hit => Ok(Prefiltered::Mapped(map)),
            RawScan::Miss => Ok(Prefiltered::NoMatch),
            // Arquivo encolhido para o meio de uma página lê zeros no resto dela, sem SIGBUS.
            RawScan::Nul if file.metadata()?.len() != data.len() as u64 => {
                Err(file_changed_error())
            }
            RawScan::Nul => Err(ContentReadError::BinaryFile),
            RawScan::Stopped => Err(ContentReadError::Cancelled),
        }
    }

    /// Lê o arquivo em blocos e para no primeiro que pode conter o termo.
    fn prefilter_blocks(
        &mut self,
        file: &mut File,
        len: u64,
        whole: &mut Vec<u8>,
        cancel: &CancelToken,
    ) -> Result<Prefiltered, ContentReadError> {
        if whole.len() < FILE_BUFFER_SIZE {
            whole.resize(FILE_BUFFER_SIZE, 0);
        }
        let mut filled = 0usize;
        let mut total = 0u64;
        let mut first_round = true;
        let mut filter = None;
        loop {
            let mut eof = false;
            while filled < whole.len() {
                if cancel.is_cancelled() {
                    return Err(ContentReadError::Cancelled);
                }
                let n = file.read(&mut whole[filled..])?;
                if n == 0 {
                    eof = true;
                    break;
                }
                filled += n;
                total += n as u64;
                // O tamanho informado já chegou: dispensa a leitura extra que só confirmaria o fim.
                if total >= len {
                    eof = true;
                    break;
                }
            }
            let whole_file = first_round && eof;
            if first_round {
                first_round = false;
                filter = self.prefilter_for(&whole[..filled.min(READ_BUFFER_SIZE)])?;
            }
            let hit = match filter {
                None => true,
                Some(pre) => match pre.filter.scan(&whole[..filled], || !cancel.is_cancelled()) {
                    RawScan::Hit => true,
                    RawScan::Miss => false,
                    RawScan::Nul => return Err(ContentReadError::BinaryFile),
                    RawScan::Stopped => return Err(ContentReadError::Cancelled),
                },
            };
            if hit {
                return Ok(if whole_file {
                    Prefiltered::InBuffer(filled, filter.map(|pre| pre.encoding))
                } else {
                    Prefiltered::Stream
                });
            }
            if eof {
                return Ok(Prefiltered::NoMatch);
            }
            let keep = filter.map_or(0, |pre| pre.filter.overlap()).min(filled);
            whole.copy_within(filled - keep..filled, 0);
            filled = keep;
        }
    }

    /// O pré-filtro, se ele vale para a codificação que a amostra indica.
    fn prefilter_for(&self, sample: &[u8]) -> Result<Option<ByteFilter<'_>>, ContentReadError> {
        let Some(pre) = self.prefilter.as_ref() else {
            return Ok(None);
        };
        // UTF-8 e Windows-1252 servem igualmente ao filtro, então a amostra não precisa ser
        // validada aqui para escolher entre as duas.
        let selection = if self.selection == ContentEncoding::AutoUtf8OrLatin1 {
            ContentEncoding::Automatic
        } else {
            self.selection
        };
        let encoding = resolve_encoding(sample, selection)?;
        Ok(RawPrefilter::applies_to(encoding.0).then_some(ByteFilter {
            filter: pre,
            encoding,
        }))
    }
}
