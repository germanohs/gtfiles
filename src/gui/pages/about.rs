//! Página Sobre: versão, autor, licenças, compilação e ambiente.
use std::sync::LazyLock;

use kit_rune::prelude::*;
use kit_rune::rune::{ImageLimits, Pixels, raster_rgba_contain};
use kit_rune::rune_kit::Link;
use kit_rune::shell::Page;
use kit_rune::theme;

use crate::app::update_check::RELEASES;
use crate::build_info;
use crate::gui::app::GtApp;
use crate::gui::icons;

const PROJECT: &str = "https://github.com/germanohs/gtfiles";

/// O ícone do app, decodificado na primeira visita à página.
static LOGO: LazyLock<Option<Pixels>> = LazyLock::new(|| {
    let png = crate::gui::desktop::ICON_128;
    let (w, h, rgba) = raster_rgba_contain(png, 128, 128, ImageLimits::default()).ok()?;
    Some(Pixels::from_rgba(w, h, rgba))
});

/// Nome à esquerda e valor à direita, que quebra em qualquer ponto (caminhos são longos).
fn line(k: &Kit, name: &str, value: &str) -> El {
    row()
        .gap(16.0)
        .items_baseline()
        .child(
            text(name)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .w(104.0)
                .wrap(),
        )
        .child(text(value).grow(1.0).min_w(0.0).wrap_anywhere())
}

fn link(k: &Kit, label: &str, url: &'static str) -> El {
    Link::new(label)
        .trailing_icon(&icons::ARROW_SQUARE_OUT)
        .help(url)
        .on_press(move |_: &mut GtApp, tx: &mut Tx| {
            // Os endereços são fixos e válidos; sem navegador não há o que fazer aqui.
            let _ = tx.open_url(url);
        })
        .build(k)
        .min_h(24.0)
        .key(url)
}

impl GtApp {
    pub(in crate::gui) fn about_page(&self, k: &Kit) -> Page {
        let name = col()
            .gap(2.0)
            .child(
                text(build_info::APP_NAME)
                    .role("heading")
                    .font(theme::HEADING),
            )
            .child(
                text(tf!("Versão {}", "Version {}", build_info::APP_VERSION))
                    .color(k.c.text_accent),
            )
            .child(
                text(tf!("Build de {}", "Built on {}", build_info::BUILD_DATE))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            );
        let logo = LOGO
            .as_ref()
            .map(|icon| el().size(64.0, 64.0).pixels(icon).a11y_hidden());
        let app = panel(k).px(16.0).py(16.0).child(
            row()
                .gap(16.0)
                .items_center()
                .children(logo)
                .child(name.grow(1.0).min_w(0.0)),
        );

        let license = t!("Licença", "License");
        let project = card(k, t!("Projeto", "Project"), "")
            .child(line(k, t!("Autor", "Author"), "Germano Helmute"))
            .child(line(k, license, "MIT"))
            .child(line(k, t!("Ícones", "Icons"), "Phosphor Icons (MIT)"))
            .child(line(k, t!("Fonte", "Font"), "IBM Plex Sans (OFL 1.1)"))
            .child(
                row()
                    .gaps(8.0, 16.0)
                    .flex_wrap()
                    .child(link(k, t!("Página do projeto", "Project page"), PROJECT))
                    .child(link(
                        k,
                        t!("Versões publicadas", "Published releases"),
                        RELEASES,
                    )),
            );

        let (threads, io) = (self.threads, self.io_threads);
        let build = card(k, t!("Compilação e ambiente", "Build and environment"), "")
            .child(line(k, "Interface", "Rust + Rune (kit-rune)"))
            .child(line(
                k,
                t!("Compilador", "Compiler"),
                build_info::RUSTC_VERSION,
            ))
            .child(line(k, t!("Alvo", "Target"), build_info::BUILD_TARGET))
            .child(line(k, t!("Perfil", "Profile"), build_info::BUILD_PROFILE))
            .child(line(
                k,
                "CPU",
                &tf!(
                    "{threads} threads lógicas · E/S paralela até {io}",
                    "{threads} logical threads · parallel I/O up to {io}"
                ),
            ))
            .child(line(
                k,
                t!("Alocador", "Allocator"),
                crate::platform::tools::allocator_name(),
            ))
            .child(line(
                k,
                t!("Configuração", "Configuration"),
                &self.ctrl.state.config_path.to_string_lossy(),
            ));
        Page::new(t!("Sobre", "About"))
            .child(app)
            .child(project)
            .child(build)
            .child(
                text(t!(
                    "A versão e a data são carimbadas automaticamente a cada cargo build --release.",
                    "The version and the date are stamped automatically on every cargo build --release."
                ))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap(),
            )
    }
}

#[cfg(test)]
mod tests {
    use kit_rune::rune::A11yAuditOptions;

    use super::{LOGO, PROJECT};
    use crate::gui::app::tests::{Folder, open};
    use crate::gui::pages::Page;

    #[test]
    fn mostra_a_versao_e_abre_o_projeto_no_navegador() {
        let dir = Folder::new("sobre");
        for (dark, width) in [(false, 1200.0), (true, 500.0)] {
            let mut rt = open(&dir.0, (width, 800.0), dark);
            rt.update(|s, _| s.page = Page::About);
            rt.frame(1.0 / 60.0);
            assert!(LOGO.is_some());
            let version = crate::build_info::APP_VERSION;
            let shown = rt.elements();
            assert!(
                shown
                    .iter()
                    .any(|e| e.text.as_deref().is_some_and(|t| t.ends_with(version)))
            );
            rt.click(PROJECT);
            assert_eq!(rt.take_url_requests(), [PROJECT]);
            rt.settle_all();
            let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
            assert!(issues.is_empty(), "{issues:?}");
        }
    }
}
