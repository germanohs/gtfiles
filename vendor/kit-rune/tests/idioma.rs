//! Trocar o idioma muda os textos na hora sem tirar o foco de quem usa o teclado, e as escolhas de
//! aparência voltam na próxima abertura.
//! Fica num arquivo próprio porque o idioma vale para o processo inteiro.

use kit_rune::prelude::*;
use kit_rune::rune::{Env, Key, KeyEvent, Runtime};

#[derive(Default)]
struct Demo {
    ui: Ui,
}

impl View for Demo {
    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn view(&self, k: &Kit, cx: &mut Cx<Self>, _layer: &mut Vec<El>) -> El {
        let title = t("Configurações", "Settings");
        let page = Page::new(title)
            .child(theme_picker(self, k))
            .child(accent_picker(self, k))
            .child(language_picker(self, k));
        Nav::new("Demo", &icon::GEAR, 0, |_: &mut Demo, _| {})
            .item(0, &icon::GEAR, title)
            .collapsible(self)
            .build(k, cx, page.build(k))
    }
}

fn open(ui: Ui) -> Runtime<Demo> {
    let env = Env {
        system_dark: false,
        scale: 1.0,
    };
    let mut rt = app("Demo", "br.ghs.Demo", Demo { ui }).headless_runtime((1200.0, 800.0), env);
    rt.frame(0.0);
    rt
}

fn focused(rt: &Runtime<Demo>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)?
        .accessible_name
}

fn arrow(rt: &mut Runtime<Demo>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn switching_the_language_keeps_the_focus_and_every_choice_is_remembered() {
    let mut rt = open(Ui::default());
    rt.click_by_role("radio", "Português");
    rt.frame(1.0 / 60.0);
    assert_eq!(focused(&rt).as_deref(), Some("Português"));

    arrow(&mut rt, Key::Right);
    assert_eq!(rt.state.ui.language(), Language::English);
    assert_eq!(focused(&rt).as_deref(), Some("English"));
    for (role, name) in [("link", "Settings"), ("radio", "Dark")] {
        assert_eq!(rt.find_all_by_role(role, name).len(), 1, "{role} {name}");
    }

    arrow(&mut rt, Key::Left);
    assert_eq!(focused(&rt).as_deref(), Some("Português"));

    // As escolhas voltam na próxima abertura.
    rt.click_by_role("radio", "Escuro");
    rt.click_by_role("radio", "Rosa");
    arrow(&mut rt, Key::Right);
    assert_eq!(focused(&rt).as_deref(), Some("Laranja"));
    rt.click("nav-toggle");
    let prefs = std::mem::replace(&mut rt.state.ui.prefs, Prefs::memory());
    let rt = open(Ui::restore(prefs, Language::English));
    let ui = &rt.state.ui;
    let chosen = (ui.scheme(), ui.accent(), ui.language());
    let orange = Some(0xCA5010);
    assert_eq!(chosen, (ColorScheme::Dark, orange, Language::Portuguese));
    let blue = kit_rune::theme::kit(true, None).c.bg_accent;
    assert_ne!(ui.kit().c.bg_accent, blue, "a cor vale desde a abertura");
    assert_eq!(rt.find_all_by_role("button", "Expandir menu").len(), 1);

    // Na primeira abertura valem as do app.
    let ui = Ui::restore(Prefs::memory(), Language::English);
    let first = (ui.scheme(), ui.accent(), ui.language());
    assert_eq!(first, (ColorScheme::System, None, Language::English));
}
