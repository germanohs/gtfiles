//! Arrasto para outros programas no X11, pelo protocolo XDND.
use eframe::egui;
use std::time::{Duration, Instant};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{Event, xproto::*},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: Cookies {
        XdndAware, XdndSelection, XdndEnter, XdndLeave, XdndPosition, XdndStatus,
        XdndActionCopy, XdndActionPrivate, XdndDrop, XdndFinished, TARGETS,
        Uri: b"text/uri-list",
    }
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) fn start(origin: Window, uris: String, ctx: egui::Context) -> bool {
    std::thread::Builder::new()
        .name("gt-xdnd".into())
        .spawn(move || {
            if let Err(err) = run(origin, &uris, &ctx) {
                eprintln!("XDND: {err}");
            }
            ctx.request_repaint();
        })
        .is_ok()
}

fn run(origin: Window, uris: &str, ctx: &egui::Context) -> Result<()> {
    let Some(mut drag) = Drag::new(origin, uris)? else {
        return Ok(());
    };
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(120) {
        if drag.answer_events()? || drag.step(ctx)? {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

struct Drag<'a> {
    /// Conexão separada: a seleção XdndSelection e suas mensagens ficam fora da fila do winit.
    conn: RustConnection,
    atoms: Atoms,
    root: Window,
    /// A janela do GT Files, que não é destino.
    origin: Window,
    /// Janela invisível, dona da seleção.
    src: Window,
    uris: &'a str,
    target: Window,
    /// O destino aceita a cópia (última resposta dele).
    accepted: bool,
    /// Falta a resposta do destino à última posição.
    waiting: bool,
    last_pos: Option<u32>,
    released: Option<Instant>,
    dropped: Option<Instant>,
}

impl<'a> Drag<'a> {
    /// `None` quando outro programa ficou com a seleção.
    fn new(origin: Window, uris: &'a str) -> Result<Option<Self>> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        let src = conn.generate_id()?;
        conn.create_window(
            0,
            src,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )?
        .check()?;
        conn.set_selection_owner(src, atoms.XdndSelection, CURRENT_TIME)?
            .check()?;
        if conn
            .get_selection_owner(atoms.XdndSelection)?
            .reply()?
            .owner
            != src
        {
            return Ok(None);
        }
        Ok(Some(Self {
            conn,
            atoms,
            root,
            origin,
            src,
            uris,
            target: NONE,
            accepted: false,
            waiting: false,
            last_pos: None,
            released: None,
            dropped: None,
        }))
    }

    /// Mensagem do protocolo para o destino atual.
    fn send(&self, kind: Atom, data: [u32; 5]) -> Result<()> {
        let event = ClientMessageEvent::new(32, self.target, kind, data);
        self.conn
            .send_event(false, self.target, EventMask::NO_EVENT, event)?;
        self.conn.flush()?;
        Ok(())
    }

    fn leave(&self) -> Result<()> {
        if self.target == NONE {
            return Ok(());
        }
        self.send(self.atoms.XdndLeave, [self.src, 0, 0, 0, 0])
    }

    /// Trata o que chegou do destino. `true` quando o arrasto terminou.
    fn answer_events(&mut self) -> Result<bool> {
        while let Some(event) = self.conn.poll_for_event()? {
            match event {
                Event::ClientMessage(m)
                    if m.window == self.src && m.data.as_data32()[0] == self.target =>
                {
                    if m.type_ == self.atoms.XdndFinished && self.dropped.is_some() {
                        return Ok(true);
                    }
                    if m.type_ == self.atoms.XdndStatus {
                        let data = m.data.as_data32();
                        // `Private` também só pede uma cópia dos dados: é a resposta do winit.
                        let copies = [self.atoms.XdndActionCopy, self.atoms.XdndActionPrivate];
                        self.accepted = data[1] & 1 != 0 && copies.contains(&data[4]);
                        self.waiting = false;
                    }
                }
                Event::SelectionRequest(r) if r.selection == self.atoms.XdndSelection => {
                    self.answer_selection(&r)?;
                }
                Event::SelectionClear(_) => return Ok(true),
                _ => {}
            }
        }
        Ok(false)
    }

    /// Entrega a lista de arquivos (ou os formatos oferecidos) a quem pediu.
    fn answer_selection(&self, r: &SelectionRequestEvent) -> Result<()> {
        let mut prop = if r.property == NONE {
            r.target
        } else {
            r.property
        };
        if r.target == self.atoms.Uri {
            self.conn.change_property8(
                PropMode::REPLACE,
                r.requestor,
                prop,
                self.atoms.Uri,
                self.uris.as_bytes(),
            )?;
        } else if r.target == self.atoms.TARGETS {
            self.conn.change_property32(
                PropMode::REPLACE,
                r.requestor,
                prop,
                AtomEnum::ATOM,
                &[self.atoms.TARGETS, self.atoms.Uri],
            )?;
        } else {
            prop = NONE
        }
        self.conn.send_event(
            false,
            r.requestor,
            EventMask::NO_EVENT,
            SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: r.time,
                requestor: r.requestor,
                selection: r.selection,
                target: r.target,
                property: prop,
            },
        )?;
        self.conn.flush()?;
        Ok(())
    }

    /// Um passo do gesto. `true` quando ele terminou.
    fn step(&mut self, ctx: &egui::Context) -> Result<bool> {
        if let Some(time) = self.dropped {
            return Ok(time.elapsed() > Duration::from_secs(10));
        }
        if let Some(time) = self.released {
            return self.finish_release(time);
        }
        self.follow_pointer(ctx)
    }

    /// Depois de soltar, só a última janela pode aceitar. O ponteiro pode estar sobre outro
    /// aplicativo quando a resposta chegar.
    fn finish_release(&mut self, released: Instant) -> Result<bool> {
        if !self.waiting && self.accepted {
            self.send(self.atoms.XdndDrop, [self.src, 0, CURRENT_TIME, 0, 0])?;
            self.dropped = Some(Instant::now());
        } else if !self.waiting || released.elapsed() > Duration::from_millis(500) {
            self.leave()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Avisa a janela sob o ponteiro. `true` quando não há mais o que arrastar.
    fn follow_pointer(&mut self, ctx: &egui::Context) -> Result<bool> {
        let p = self.conn.query_pointer(self.root)?.reply()?;
        if ctx.input(|i| i.key_down(egui::Key::Escape)) {
            self.leave()?;
            return Ok(true);
        }
        let (next, version) = self.aware_window(p.child)?;
        if next != self.target {
            self.leave()?;
            self.target = next;
            self.accepted = false;
            self.waiting = false;
            self.last_pos = None;
            if self.target != NONE {
                self.send(
                    self.atoms.XdndEnter,
                    [self.src, version << 24, self.atoms.Uri, 0, 0],
                )?
            }
        }
        let pos = ((p.root_x as u16 as u32) << 16) | p.root_y as u16 as u32;
        if !p.mask.contains(KeyButMask::BUTTON1) {
            if self.target == NONE {
                return Ok(true);
            }
            self.released = Some(Instant::now());
        }
        if self.target != NONE
            && (!self.waiting || self.released.is_some())
            && self.last_pos != Some(pos)
        {
            self.send(
                self.atoms.XdndPosition,
                [self.src, 0, pos, CURRENT_TIME, self.atoms.XdndActionCopy],
            )?;
            self.last_pos = Some(pos);
            self.waiting = true;
        }
        Ok(false)
    }

    /// A janela sob o ponteiro que entende o protocolo e a versão dele. Percorre também as
    /// janelas filhas (decorações do gerenciador de janelas).
    fn aware_window(&self, mut child: Window) -> Result<(Window, u32)> {
        while child != NONE && child != self.origin {
            let info = self
                .conn
                .get_property(false, child, self.atoms.XdndAware, AtomEnum::ATOM, 0, 1)?
                .reply()?;
            if let Some(v) = info
                .value32()
                .and_then(|mut values| values.next())
                .filter(|v| *v >= 3)
            {
                return Ok((child, v.min(5)));
            }
            child = self.conn.query_pointer(child)?.reply()?.child;
        }
        Ok((NONE, 0))
    }
}
