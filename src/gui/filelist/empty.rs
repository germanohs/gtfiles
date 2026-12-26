//! Aviso de pasta vazia, de carregamento e de pesquisa sem resultado.
use kit_rune::prelude::*;
use kit_rune::rune_kit::Spinner;

use crate::gui::app::GtApp;

impl GtApp {
    pub(super) fn empty_state(&self, k: &Kit) -> El {
        let st = &self.ctrl.state;
        let tab = st.active_tab();
        if st.is_loading || st.is_searching {
            let title = if st.is_searching {
                t!("Pesquisando…", "Searching…")
            } else {
                t!("Carregando…", "Loading…")
            };
            return col()
                .w_full()
                .h_full()
                .center()
                .gap(12.0)
                .child(Spinner::new().size(32.0).color(k.c.text_accent).build(k))
                .child(text(title).font(k.ty.ui_medium))
                .child(
                    text(st.status.as_str())
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                );
        }
        if !tab.search_text.trim().is_empty() || tab.active_search_request.is_some() {
            return empty(
                k,
                &icon::MAGNIFYING_GLASS,
                t!("Nenhum resultado", "No results"),
                t!(
                    "Ajuste o filtro ou ative a pesquisa nas subpastas.",
                    "Adjust the filter or turn on search in subfolders."
                ),
            )
            .w_full();
        }
        empty(
            k,
            &icon::FOLDER_OPEN,
            t!("Pasta vazia", "Empty folder"),
            &tf!(
                "Arraste arquivos para cá ou use Colar ({}).",
                "Drag files here or use Paste ({}).",
                shortcut!("V")
            ),
        )
        .w_full()
    }
}
