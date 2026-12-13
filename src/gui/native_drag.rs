//! A janela é dona do gesto até o ponteiro cruzar a borda. Nesse momento
//! oferecemos apenas cópia ao destino, sem escrever na área de transferência.
mod wayland;
mod x11;

use eframe::egui;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::path::PathBuf;
use std::time::Duration;

pub enum NativeDrag {
    Wayland(Box<wayland::Drag>),
    X11(u32),
    Unavailable,
}

impl NativeDrag {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (Ok(display), Ok(window)) = (cc.display_handle(), cc.window_handle()) else {
            return Self::Unavailable;
        };
        match (display.as_raw(), window.as_raw()) {
            (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) => wayland::Drag::new(d, w)
                .map_or(Self::Unavailable, |drag| Self::Wayland(Box::new(drag))),
            (_, RawWindowHandle::Xlib(w)) => Self::X11(w.window as u32),
            (_, RawWindowHandle::Xcb(w)) => Self::X11(w.window.get()),
            _ => Self::Unavailable,
        }
    }

    pub fn pump(&mut self, ctx: &egui::Context) {
        if let Self::Wayland(drag) = self {
            let active = drag.pump();
            if active {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
    }

    pub fn start(&mut self, paths: &[PathBuf], ctx: &egui::Context) -> bool {
        let uris = crate::core::paths::paths_to_uri_list(paths);
        match self {
            Self::Wayland(drag) => {
                ctx.request_repaint();
                drag.start(uris)
            }
            Self::X11(window) => x11::start(*window, uris, ctx.clone()),
            Self::Unavailable => false,
        }
    }
}
