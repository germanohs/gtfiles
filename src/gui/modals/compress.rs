//! Compactação com o 7-Zip: nome, formato, nível e senha.
use std::path::PathBuf;

use kit_rune::prelude::*;
use kit_rune::rune_kit::Checkbox;

use super::{Modal, dismiss, footer};
use crate::app::archive::{ArchiveAction, CompressionFormat, CompressionOptions};
use crate::core::models::folder_display_name;
use crate::gui::app::GtApp;

const FORMATS: [(CompressionFormat, &str); 5] = [
    (CompressionFormat::SevenZ, "7z"),
    (CompressionFormat::Zip, "zip"),
    (CompressionFormat::Tar, "tar"),
    (CompressionFormat::Gzip, "gz"),
    (CompressionFormat::Xz, "xz"),
];
/// Níveis do `-mx`, na ordem dos rótulos do seletor.
const LEVELS: [u8; 5] = [0, 1, 5, 7, 9];
/// Os rótulos dos seletores cabem inteiros, e o diálogo ainda cabe na menor janela.
const CHOICE_W: f32 = 400.0;

/// O nome digitado fica em `GtApp::modal_text`.
pub struct Compress {
    paths: Vec<PathBuf>,
    format: CompressionFormat,
    level: u8,
    /// Em caixa: o campo é bem maior que os outros diálogos do `Modal`.
    password: Box<TextEdit>,
    encrypt_headers: bool,
}

impl Compress {
    fn accepts_password(&self) -> bool {
        matches!(
            self.format,
            CompressionFormat::SevenZ | CompressionFormat::Zip
        )
    }

    /// A senha fica no campo ao trocar de formato, mas só vai para quem a aceita.
    fn options(&self, name: &str) -> CompressionOptions {
        let password = &self.password.text;
        CompressionOptions {
            format: self.format,
            level: self.level,
            password: (self.accepts_password() && !password.is_empty())
                .then(|| password.to_string()),
            encrypt_headers: self.encrypt_headers,
            archive_name: Some(name.to_string()),
        }
    }
}

/// O nome do item ou, com vários, o da pasta em que eles estão.
fn suggested_name(paths: &[PathBuf]) -> String {
    match paths {
        [path] => folder_display_name(path),
        _ => paths
            .first()
            .and_then(|p| p.parent())
            .map(folder_display_name)
            .unwrap_or_else(|| t!("Arquivo", "File").into()),
    }
}

impl GtApp {
    pub(in crate::gui) fn compress_dialog(&mut self, paths: Vec<PathBuf>) {
        let name = suggested_name(&paths);
        let form = Compress {
            paths,
            format: CompressionFormat::SevenZ,
            level: 5,
            password: Box::new(TextEdit::default().secure()),
            encrypt_headers: false,
        };
        self.open_text_modal(Modal::Compress(form), &name, name.len());
    }

    fn compress_form(&mut self) -> Option<&mut Compress> {
        match &mut self.modal {
            Some(Modal::Compress(form)) => Some(form),
            _ => None,
        }
    }

    pub(super) fn compress_modal(&self, k: &Kit, form: &Compress, _layer: &mut Vec<El>) -> Dialog {
        let count = form.paths.len();
        let no_name = self.modal_text.text.trim().is_empty();
        let name_label = t!("Nome do arquivo", "File name");
        let name = TextInput::new(&self.modal_text)
            .label(name_label)
            .placeholder(t!("Nome", "Name"))
            .invalid(no_name)
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.modal_text)
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.start_compress())
            .build(k)
            .key("modal-text");
        let name_error = no_name.then(|| {
            t!(
                "Digite um nome para o arquivo.",
                "Enter a name for the file."
            )
        });
        let format_label = t!("Formato", "Format");
        let formats = SegmentedControl::new(
            &FORMATS.map(|(_, label)| label),
            FORMATS
                .iter()
                .position(|(format, _)| *format == form.format),
        )
        .key("compress-format")
        .label(format_label)
        .width(Some(CHOICE_W))
        .on_pick(|s: &mut GtApp, i, _| {
            if let Some(form) = s.compress_form() {
                form.format = FORMATS[i].0;
            }
        })
        .build(k);
        let level_label = t!("Nível", "Level");
        let levels = SegmentedControl::new(
            &[
                t!("Armazenar", "Store"),
                t!("Rápido", "Fast"),
                "Normal",
                t!("Máximo", "Maximum"),
                "Ultra",
            ],
            LEVELS.iter().position(|level| *level == form.level),
        )
        .key("compress-level")
        .label(level_label)
        .width(Some(CHOICE_W))
        .on_pick(|s: &mut GtApp, i, _| {
            if let Some(form) = s.compress_form() {
                form.level = LEVELS[i];
            }
        })
        .build(k);
        Dialog::new("modal", t!("Compactar com 7-Zip", "Compress with 7-Zip"))
            .description(tf!(
                "{count} item(ns) · o 7-Zip usa todos os núcleos (-mmt=on)",
                "{count} item(s) · 7-Zip uses all cores (-mmt=on)"
            ))
            .width(480.0)
            .fit()
            .body_padded(true)
            .body_scrollable(true)
            .child(
                col()
                    .w_full()
                    .gap(16.0)
                    .child(
                        Field::new()
                            .label(name_label)
                            .error_opt(name_error)
                            .control(name)
                            .build(k),
                    )
                    .child(Field::new().label(format_label).control(formats).build(k))
                    .child(Field::new().label(level_label).control(levels).build(k))
                    .child(password_fields(k, form)),
            )
            .footer(footer([
                dismiss(k, t!("Cancelar", "Cancel")),
                primary(k, t!("Compactar", "Compress"))
                    .disabled(no_name)
                    .on_press(|s: &mut GtApp| s.start_compress())
                    .build(k)
                    .key("confirm"),
            ]))
    }

    fn start_compress(&mut self) {
        let name = self.modal_text.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(Modal::Compress(form)) = self.modal.take() else {
            return;
        };
        self.close_modal();
        let options = form.options(&name);
        self.ctrl
            .start_archive(ArchiveAction::Compress, form.paths, options);
        self.show_ops_panel();
    }
}

/// A senha e, no 7z, a opção de esconder também os nomes.
fn password_fields(k: &Kit, form: &Compress) -> El {
    let label = t!("Senha (opcional)", "Password (optional)");
    let password = TextInput::new(&form.password)
        .label(label)
        .placeholder(t!("Senha", "Password"))
        .secure()
        .disabled(!form.accepts_password())
        .width(None)
        .on_edit_opt(|s: &mut GtApp| s.compress_form().map(|form| &mut *form.password))
        .on_submit(|s: &mut GtApp, _: &mut Tx| s.start_compress())
        .build(k)
        .key("compress-password");
    let encrypt = (form.format == CompressionFormat::SevenZ).then(|| {
        Checkbox::new(form.encrypt_headers)
            .label(t!("Criptografar nomes dos arquivos", "Encrypt file names"))
            .disabled(form.password.text.is_empty())
            .on_toggle(|s: &mut GtApp| {
                if let Some(form) = s.compress_form() {
                    form.encrypt_headers = !form.encrypt_headers;
                }
            })
            .build(k)
            .key("compress-names")
    });
    col()
        .w_full()
        .gap(12.0)
        .child(Field::new().label(label).control(password).build(k))
        .children(encrypt)
}

#[cfg(test)]
mod tests {
    use kit_rune::rune::{Key, Mods};

    use super::*;
    use crate::gui::app::tests::{Folder, open, press, settle};
    use crate::gui::details::tests::audit;

    #[test]
    fn a_senha_so_vai_para_os_formatos_que_a_aceitam() {
        let mut form = Compress {
            paths: Vec::new(),
            format: CompressionFormat::Zip,
            level: 9,
            password: Box::new(TextEdit::new("segredo")),
            encrypt_headers: false,
        };
        assert_eq!(form.options("a").password.as_deref(), Some("segredo"));
        form.format = CompressionFormat::Tar;
        assert_eq!(form.options("a").password, None);
        form.format = CompressionFormat::SevenZ;
        *form.password = TextEdit::default();
        assert_eq!(form.options("a").password, None);
    }

    #[test]
    fn o_nome_sugerido_vem_do_item_ou_da_pasta() {
        let path = |p: &str| PathBuf::from(p);
        assert_eq!(suggested_name(&[path("/tmp/foto.png")]), "foto.png");
        assert_eq!(
            suggested_name(&[path("/tmp/viagem/a"), path("/tmp/viagem/b")]),
            "viagem"
        );
    }

    #[test]
    fn o_formulario_compacta_a_selecao() {
        let dir = Folder::new("compactar");
        std::fs::write(dir.0.join("nota.txt"), "conteúdo").unwrap();
        let mut rt = open(&dir.0, (1200.0, 800.0), true);
        press(&mut rt, Key::Home, Mods::NONE);
        rt.click("compress");
        assert_eq!(rt.state.modal_text.text, "nota.txt");

        rt.click("modal-text");
        rt.update(|s, _| s.modal_text.replace_text(""));
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.state.modal.is_some(), "sem nome não começa");
        press(&mut rt, Key::Text("pacote".into()), Mods::NONE);

        rt.click("compress-format/segment1");
        rt.click("compress-level/segment0");
        rt.click("compress-password");
        press(&mut rt, Key::Text("segredo".into()), Mods::NONE);
        let form = rt.state.compress_form().unwrap();
        let options = form.options("x");
        assert!(options.format == CompressionFormat::Zip && options.level == 0);
        assert_eq!(options.password.as_deref(), Some("segredo"));

        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.state.modal.is_none());
        settle(&mut rt);
        if crate::platform::tools::find_7zip_executable().is_ok() {
            assert!(dir.0.join("pacote.zip").exists());
        }
    }

    #[test]
    fn acessibilidade_do_dialogo() {
        let dir = Folder::new("compactar-leitor");
        for (width, dark) in [(1200.0, true), (1200.0, false), (500.0, true)] {
            let mut rt = open(&dir.0, (width, 700.0), dark);
            rt.update(|s, _| s.compress_dialog(vec![dir.0.join("nota.txt")]));
            audit(&mut rt, "7z");
            rt.click("compress-format/segment2");
            rt.update(|s, _| s.modal_text.replace_text(""));
            audit(&mut rt, "tar sem nome");
            press(&mut rt, Key::Escape, Mods::NONE);
            assert!(rt.state.modal.is_none(), "Esc fecha");
        }
    }
}
