//! O arquivo compactado de um documento Office.
use flate2::bufread::DeflateDecoder;
use rawzip::{
    CompressionMethod, FileReader, ZipArchive, ZipArchiveEntryWayfinder, ZipReader, ZipVerifier,
};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use crate::app::content_reader::ContentReadError;

/// O arquivo compactado e as partes dele, pelo nome.
pub(super) struct OfficePackage {
    archive: ZipArchive<FileReader>,
    parts: HashMap<String, ZipPart>,
}

impl OfficePackage {
    pub(super) fn open(path: &Path) -> Result<Self, ContentReadError> {
        let mut buffer = vec![0u8; rawzip::RECOMMENDED_BUFFER_SIZE];
        let archive = ZipArchive::from_file(File::open(path)?, &mut buffer).map_err(zip_err)?;
        let mut parts = HashMap::new();
        let mut entries = archive.entries(&mut buffer);
        while let Some(entry) = entries.next_entry().map_err(zip_err)? {
            if entry.is_dir() {
                continue;
            }
            if let Ok(normalized) = entry.file_path().try_normalize() {
                let name = normalized.as_ref().to_string();
                parts.entry(name).or_insert(ZipPart {
                    wayfinder: entry.wayfinder(),
                    method: entry.compression_method(),
                    encrypted: entry.flags().is_encrypted(),
                });
            }
        }
        Ok(Self { archive, parts })
    }

    pub(super) fn find(&self, name: &str) -> Option<&ZipPart> {
        self.parts.get(name)
    }

    /// As partes `prefixo1.xml`, `prefixo2.xml`…, na ordem do número.
    pub(super) fn numbered(&self, prefix: &str) -> Vec<&ZipPart> {
        let mut found: Vec<_> = self
            .parts
            .iter()
            .filter_map(|(name, part)| Some((part_number(name, prefix)?, name, part)))
            .collect();
        found.sort_by_key(|&(number, name, _)| (number, name));
        found.into_iter().map(|(_, _, part)| part).collect()
    }

    pub(super) fn read(&self, part: &ZipPart) -> Result<ZipPartReader<'_>, ContentReadError> {
        if part.encrypted {
            return Err(zip_err_msg());
        }
        let entry = self.archive.get_entry(part.wayfinder).map_err(zip_err)?;
        match part.method {
            CompressionMethod::STORE => {
                let reader = entry.reader();
                Ok(ZipPartReader::Stored(entry.verifying_reader(reader)))
            }
            CompressionMethod::DEFLATE => {
                let reader = BufReader::with_capacity(64 * 1024, entry.reader());
                let decoder = DeflateDecoder::new(reader);
                Ok(ZipPartReader::Deflated(entry.verifying_reader(decoder)))
            }
            _ => Err(zip_err_msg()),
        }
    }
}

/// O número de uma parte `prefixo<número>.xml`.
fn part_number(name: &str, prefix: &str) -> Option<u32> {
    let number = name.strip_prefix(prefix)?.strip_suffix(".xml")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.parse().unwrap_or(u32::MAX))
}

pub(super) struct ZipPart {
    wayfinder: ZipArchiveEntryWayfinder,
    method: CompressionMethod,
    encrypted: bool,
}

pub(super) enum ZipPartReader<'a> {
    Stored(ZipVerifier<ZipReader<&'a FileReader>>),
    Deflated(ZipVerifier<DeflateDecoder<BufReader<ZipReader<&'a FileReader>>>>),
}

impl Read for ZipPartReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stored(r) => r.read(buf),
            Self::Deflated(r) => r.read(buf),
        }
    }
}

fn zip_err_msg() -> ContentReadError {
    ContentReadError::InvalidData(
        t!("O arquivo Office está corrompido, criptografado ou não usa o formato XML compactado compatível.", "The Office file is corrupted, encrypted or does not use the supported compressed XML format.")
            .to_string(),
    )
}

fn zip_err(_: rawzip::Error) -> ContentReadError {
    zip_err_msg()
}
