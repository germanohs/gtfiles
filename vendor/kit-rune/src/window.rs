//! A janela volta para onde a pessoa a deixou.

use rune::{App, WindowPlacement};

use crate::View;

/// Posição, tamanho e escala, como ficam gravados.
type Place = ((i32, i32), (u32, u32), f64);

/// Abre a janela em `saved` e grava o lugar dela ao sair.
///
/// No Windows voltam a posição e o tamanho; se o monitor foi desligado, o sistema escolhe o lugar.
/// No Linux volta só o tamanho, porque no Wayland o app não escolhe nem conhece a posição.
pub(crate) fn remember<S: View>(app: App<S>, saved: Option<Place>) -> App<S> {
    let app = app
        .on_placement(|s, at, _tx| {
            // Maximizada, continua valendo o lugar de antes.
            if !(at.maximized || at.minimized || at.full_screen) {
                s.ui_mut().placement = Some(at);
            }
            false
        })
        .on_quit(|s, _tx| {
            let ui = s.ui_mut();
            let at = ui.placement();
            let _ = (ui.prefs).set("window", &(at.position, at.content_size, at.scale));
        });
    let Some((position, content_size, scale)) = saved else {
        return app;
    };
    app.window_placement(WindowPlacement {
        position,
        content_size,
        scale,
        ..Default::default()
    })
}
