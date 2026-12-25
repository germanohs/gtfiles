//! O que mais de um assunto usa: arquivos de exemplo, operações com valores padrão e espera.
use flate2::Compression;
use flate2::write::DeflateEncoder;
use rawzip::{CompressionMethod, ZipArchiveWriter};
use std::fs::{self, File};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
pub use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use gt_files::app::controller::{EventOutcome, ExplorerController};
use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::core::operation_progress::{CancelToken, OperationResult};

/// No Windows o link precisa saber se aponta para pasta ou para arquivo.
#[cfg(windows)]
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
    if target.as_ref().is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(unix)]
pub fn set_read_only(path: &Path, read_only: bool) {
    let mode = if read_only { 0o444 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(windows)]
pub fn set_read_only(path: &Path, read_only: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions).unwrap();
}

/// 60 arquivos em seis ramos e uma pasta vazia.
pub fn sample_tree(root: &Path) {
    for d in 0..6 {
        let sub = root.join(format!("pasta-{d}")).join("subpasta");
        fs::create_dir_all(&sub).unwrap();
        for f in 0..10 {
            fs::write(
                sub.join(format!("arquivo-{f}.txt")),
                format!("Dados de teste {d}/{f} com acentuação."),
            )
            .unwrap();
        }
    }
    fs::create_dir_all(root.join("pasta.vazia")).unwrap();
}

pub fn create_zip_package(path: &Path, parts: &[(&str, &str)]) {
    let file = File::create(path).expect("create zip");
    let mut archive = ZipArchiveWriter::new(file);
    for (name, xml) in parts {
        let (mut entry, config) = archive
            .new_file(*name)
            .compression_method(CompressionMethod::DEFLATE)
            .start()
            .expect("start entry");
        let encoder = DeflateEncoder::new(&mut entry, Compression::default());
        let mut writer = config.wrap(encoder);
        writer.write_all(xml.as_bytes()).expect("write xml");
        let (encoder, descriptor) = writer.finish().expect("finish wrapper");
        encoder.finish().expect("finish deflate");
        entry.finish(descriptor).expect("finish entry");
    }
    archive.finish().expect("finish zip");
}

pub fn create_minimal_pdf(path: &Path, text: &str) {
    let content = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET\n");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{}endstream",
            content.len(),
            content
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = vec![0usize];
    for (idx, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{}\nendobj\n", idx + 1, obj));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()));
    for off in offsets.iter().skip(1) {
        out.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        offsets.len()
    ));
    fs::write(path, out.as_bytes()).expect("write pdf");
}

pub fn copy(paths: &[PathBuf], dest: &Path, mode: CopyConflictMode) -> OperationResult {
    FileOperationService::copy::<fn(_)>(paths, dest, 4, 4, CancelToken::new(), 1, mode, None)
}

pub fn mv(paths: &[PathBuf], dest: &Path, mode: CopyConflictMode) -> OperationResult {
    FileOperationService::move_items::<fn(_)>(paths, dest, 4, 4, CancelToken::new(), 1, mode, None)
}

pub fn delete(paths: &[PathBuf]) -> OperationResult {
    FileOperationService::delete::<fn(_)>(paths, 8, 8, CancelToken::new(), 1, None)
}

/// Espera a listagem ou a pesquisa pedida ao controlador terminar.
pub fn wait(ctrl: &mut ExplorerController) -> EventOutcome {
    let start = Instant::now();
    loop {
        let (_, out) = ctrl.poll_events();
        if out.directory_loaded {
            return out;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(2));
    }
}
