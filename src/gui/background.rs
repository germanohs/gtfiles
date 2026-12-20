//! Consultas da interface que produzem uma só resposta. Substituir ou descartar a
//! consulta também descarta o canal, sem misturar respostas de janelas diferentes.
use eframe::egui;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub enum Request<T> {
    #[default]
    Idle,
    Pending(Receiver<Result<T, String>>),
    Done(Result<T, String>),
}

impl<T: Send + 'static> Request<T> {
    pub(super) fn start(
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let viewport = ctx.viewport_id();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("gt-ui".into())
            .spawn(move || {
                if tx.send(job()).is_ok() {
                    ctx.request_repaint_of(viewport);
                }
            }) {
            Ok(_) => Self::Pending(rx),
            Err(e) => Self::Done(Err(e.to_string())),
        }
    }

    pub(super) fn pending(&self) -> bool {
        matches!(self, Self::Pending(_))
    }

    /// Devolve true uma única vez, ao receber uma nova resposta.
    pub(super) fn poll(&mut self) -> bool {
        let Self::Pending(rx) = self else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(t!(
                "A operação foi interrompida.",
                "The operation was interrupted."
            )
            .into()),
        };
        *self = Self::Done(result);
        true
    }

    pub(super) fn take_result(&mut self) -> Option<Result<T, String>> {
        self.poll();
        if matches!(self, Self::Done(_))
            && let Self::Done(result) = std::mem::take(self)
        {
            Some(result)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nova_consulta_descarta_resultado_anterior_sem_bloquear() {
        let ctx = egui::Context::default();
        let (release, wait) = mpsc::channel();
        let mut request = Request::Done(Ok(1));
        assert!(!request.pending());
        request = Request::start(&ctx, move || Ok(wait.recv().unwrap()));
        assert!(request.take_result().is_none());
        assert!(request.pending());
        release.send(2).unwrap();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while request.pending() {
            assert!(std::time::Instant::now() < limit);
            request.poll();
            std::thread::yield_now();
        }
        assert_eq!(request.take_result(), Some(Ok(2)));
        assert!(request.take_result().is_none());
    }

    #[test]
    fn canal_fechado_nao_deixa_a_janela_esperando() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let mut request = Request::<()>::Pending(rx);
        assert!(request.take_result().unwrap().is_err());
        assert!(!request.pending());
    }
}
