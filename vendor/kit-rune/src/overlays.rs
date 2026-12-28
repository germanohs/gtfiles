//! O que aparece por cima da página: diálogos com o fundo desfocado, listas de seleção e avisos
//! com temporizador.

use std::time::Duration;

use rune::{Curve, Easing, El, Icon, Transition, Tx, el, icon};
use rune_kit::headless::ToastRegion;
use rune_kit::headless::toast::{ToastEvent, ToastStack};
use rune_kit::{ControlSize, Dialog, Kit, Select, SelectAppearance, StateColors, Toast};

use crate::portuguese::t;
use crate::{View, icons};

/// Põe o diálogo em `layer`, com o fundo desfocado e a entrada animada. O `body_padded(true)` dá o
/// respiro do conteúdo; num pedido de confirmação, que só tem `description`, ele fica de fora.
///
/// ```ignore
/// dialog(
///     Dialog::new("alerta", "Novo alerta")
///         .open(self.dialog)
///         .width(420.0)
///         .fit()
///         .on_close(|s: &mut App| s.dialog = false)
///         .body_padded(true)
///         .child(campos)
///         .footer(botoes),
///     k,
///     layer,
/// );
/// ```
pub fn dialog(d: Dialog, k: &Kit, layer: &mut Vec<El>) {
    const MOTION: Curve = Curve::tween(0.16, Easing::EASE);
    let first = layer.len();
    d.close_button(false).build(k, layer);
    if let [scrim, panel] = &mut layer[first..] {
        let fade = Transition::opacity();
        *scrim = std::mem::replace(scrim, el())
            .backdrop_blur(6.0)
            .transition(fade)
            .transition_motion(MOTION, MOTION);
        *panel = std::mem::replace(panel, el())
            .transition(fade.combined(Transition::scale(0.96)))
            .transition_motion(MOTION, MOTION);
    }
}

/// Um campo de seleção com a altura e o recuo dos outros campos, na largura toda.
pub fn select_field(select: Select, k: &Kit, layer: &mut Vec<El>) -> El {
    let select = select
        .appearance(SelectAppearance::Field)
        .control_size(ControlSize::Regular);
    select.fill().match_trigger_width().build(k, layer).pl(12.0)
}

/// Um aviso no canto da janela, mostrado com [`crate::Ui::notify`]. Ele some em 5 segundos, e o
/// tempo para enquanto o mouse está em cima. O de erro fica até a pessoa fechar.
#[derive(Clone)]
pub struct Notice {
    kind: Kind,
    title: String,
    detail: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Success,
    Info,
    Warning,
    Error,
}

impl Notice {
    fn new(kind: Kind, title: impl Into<String>) -> Self {
        Notice {
            kind,
            title: title.into(),
            detail: None,
        }
    }

    pub fn success(title: impl Into<String>) -> Self {
        Notice::new(Kind::Success, title)
    }

    pub fn info(title: impl Into<String>) -> Self {
        Notice::new(Kind::Info, title)
    }

    pub fn warning(title: impl Into<String>) -> Self {
        Notice::new(Kind::Warning, title)
    }

    pub fn error(title: impl Into<String>) -> Self {
        Notice::new(Kind::Error, title)
    }

    pub fn detail(mut self, text: impl Into<String>) -> Self {
        self.detail = Some(text.into());
        self
    }

    fn look(&self, k: &Kit) -> (&'static Icon, StateColors) {
        match self.kind {
            Kind::Success => (&icons::CHECK_CIRCLE, k.c.success),
            Kind::Info => (&icons::INFO, k.c.info),
            Kind::Warning => (&icons::WARNING, k.c.warning),
            Kind::Error => (&icons::X_CIRCLE, k.c.danger),
        }
    }
}

const SECONDS: f64 = 5.0;

/// Os avisos abertos, com o relógio da última mudança e o que a pessoa acabou de fechar.
#[derive(Default)]
pub(crate) struct Toasts {
    stack: ToastStack<Notice>,
    now: f64,
    closed: Option<u64>,
}

impl Toasts {
    pub(crate) fn show(&mut self, notice: Notice, tx: &mut Tx) {
        let key = format!(
            "{}\n{}",
            notice.title,
            notice.detail.as_deref().unwrap_or_default()
        );
        self.show_keyed(key, notice, tx);
    }

    pub(crate) fn dismiss(&mut self, key: &str, tx: &mut Tx) {
        if let Some(entry) = self.stack.entries().iter().find(|entry| entry.key == key) {
            let id = entry.id;
            self.step(tx, |now| ToastEvent::Dismissed { id: Some(id), now });
        }
    }

    pub(crate) fn show_keyed(&mut self, key: String, notice: Notice, tx: &mut Tx) {
        let secs = (notice.kind != Kind::Error).then_some(SECONDS);
        self.step(tx, |now| ToastEvent::Shown {
            key,
            options: notice,
            secs,
            now,
        });
    }

    /// Tira os vencidos e o que a pessoa fechou; `true` se algum saiu. Roda no `poll`, que vem logo
    /// depois de cada clique e traz o relógio certo para os que ficam.
    pub(crate) fn tick(&mut self, tx: &mut Tx) -> bool {
        let open = self.stack.entries().len();
        if let Some(id) = self.closed.take() {
            self.step(tx, |now| ToastEvent::Dismissed { id: Some(id), now });
        }
        if open > 0 {
            self.step(tx, |now| ToastEvent::Tick { now });
        }
        open != self.stack.entries().len()
    }

    fn step(&mut self, tx: &mut Tx, event: impl FnOnce(f64) -> ToastEvent<Notice>) {
        self.now = tx.clock();
        self.stack.step(event(self.now));
        if let Some(due) = self.stack.next_due() {
            tx.wake_after(Duration::from_secs_f64((due - self.now).max(0.0)));
        }
    }

    pub(crate) fn build<S: View>(&self, k: &Kit) -> Option<El> {
        if self.stack.entries().is_empty() {
            return None;
        }
        let toasts = self.stack.entries().iter().map(|entry| {
            let (glyph, state) = entry.options.look(k);
            let id = entry.id;
            let mut toast = Toast::new(format!("aviso-{id}"), &entry.options.title)
                .width(360.0)
                .wrap_title(true)
                .lead(icon(glyph, 20.0).color(state.icon))
                .role(if entry.options.kind == Kind::Error {
                    "alert"
                } else {
                    "status"
                })
                .progress_color(state.icon)
                .countdown(entry.timer, SECONDS, self.now)
                .on_close(move |s: &mut S| s.ui_mut().toasts.closed = Some(id));
            if let Some(detail) = &entry.options.detail {
                toast = toast.description(detail);
            }
            toast.build(k)
        });
        let region = ToastRegion::new()
            .label(t("Avisos", "Notices"))
            .toasts(toasts)
            .pin(None, None, Some(24.0), Some(24.0))
            .gap(12.0)
            .on_hover_change(|s: &mut S, over, tx| {
                s.ui_mut().toasts.step(tx, |now| {
                    if over {
                        ToastEvent::PointerOver { now }
                    } else {
                        ToastEvent::PointerLeft { now }
                    }
                });
            });
        Some(region.build())
    }
}
