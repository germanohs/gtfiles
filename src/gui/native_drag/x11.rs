use eframe::egui;
use std::time::{Duration, Instant};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{Event, xproto::*},
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: Cookies {
        XdndAware, XdndSelection, XdndEnter, XdndLeave, XdndPosition, XdndStatus,
        XdndActionCopy, XdndDrop, XdndFinished, TARGETS, Uri: b"text/uri-list",
    }
}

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

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// A conexão separada deixa a seleção XdndSelection e suas mensagens fora da fila do winit.
fn run(origin: Window, uris: &str, ctx: &egui::Context) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let a = Atoms::new(&conn)?.reply()?;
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
    conn.set_selection_owner(src, a.XdndSelection, CURRENT_TIME)?
        .check()?;
    if conn.get_selection_owner(a.XdndSelection)?.reply()?.owner != src {
        return Ok(());
    }
    let send = |to: Window, kind: Atom, data: [u32; 5]| -> Result<()> {
        let event = ClientMessageEvent::new(32, to, kind, data);
        conn.send_event(false, to, EventMask::NO_EVENT, event)?;
        conn.flush()?;
        Ok(())
    };
    let mut target = NONE;
    let mut accepted = false;
    let mut waiting = false;
    let mut dropped = None;
    let mut released = None;
    let mut last_pos = None;
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(120) {
        while let Some(event) = conn.poll_for_event()? {
            match event {
                Event::ClientMessage(m) if m.window == src && m.data.as_data32()[0] == target => {
                    if m.type_ == a.XdndFinished && dropped.is_some() {
                        return Ok(());
                    }
                    if m.type_ == a.XdndStatus {
                        let data = m.data.as_data32();
                        accepted = data[1] & 1 != 0 && data[4] == a.XdndActionCopy;
                        waiting = false;
                    }
                }
                Event::SelectionRequest(r) if r.selection == a.XdndSelection => {
                    let mut prop = if r.property == NONE {
                        r.target
                    } else {
                        r.property
                    };
                    if r.target == a.Uri {
                        conn.change_property8(
                            PropMode::REPLACE,
                            r.requestor,
                            prop,
                            a.Uri,
                            uris.as_bytes(),
                        )?;
                    } else if r.target == a.TARGETS {
                        conn.change_property32(
                            PropMode::REPLACE,
                            r.requestor,
                            prop,
                            AtomEnum::ATOM,
                            &[a.TARGETS, a.Uri],
                        )?;
                    } else {
                        prop = NONE
                    }
                    conn.send_event(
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
                    conn.flush()?;
                }
                Event::SelectionClear(_) => return Ok(()),
                _ => {}
            }
        }
        if let Some(time) = dropped {
            if Instant::now().duration_since(time) > Duration::from_secs(10) {
                break;
            }
        } else if let Some(time) = released {
            // Depois de soltar, só a última janela pode aceitar. O ponteiro
            // pode estar sobre outro aplicativo quando a resposta chegar.
            if !waiting && accepted {
                send(target, a.XdndDrop, [src, 0, CURRENT_TIME, 0, 0])?;
                dropped = Some(Instant::now());
            } else if !waiting || Instant::now().duration_since(time) > Duration::from_millis(500) {
                send(target, a.XdndLeave, [src, 0, 0, 0, 0])?;
                break;
            }
        } else {
            let p = conn.query_pointer(root)?.reply()?;
            if ctx.input(|i| i.key_down(egui::Key::Escape)) {
                if target != NONE {
                    send(target, a.XdndLeave, [src, 0, 0, 0, 0])?
                }
                break;
            }
            // Percorre também as janelas filhas (decorações do gerenciador de janelas).
            let mut child = p.child;
            let mut next = NONE;
            let mut version = 0;
            while child != NONE && child != origin {
                let info = conn
                    .get_property(false, child, a.XdndAware, AtomEnum::ATOM, 0, 1)?
                    .reply()?;
                if let Some(v) = info
                    .value32()
                    .and_then(|mut values| values.next())
                    .filter(|v| *v >= 3)
                {
                    next = child;
                    version = v.min(5);
                    break;
                }
                child = conn.query_pointer(child)?.reply()?.child;
            }
            if next != target {
                if target != NONE {
                    send(target, a.XdndLeave, [src, 0, 0, 0, 0])?
                }
                target = next;
                accepted = false;
                waiting = false;
                last_pos = None;
                if target != NONE {
                    send(target, a.XdndEnter, [src, version << 24, a.Uri, 0, 0])?
                }
            }
            let pos = ((p.root_x as u16 as u32) << 16) | p.root_y as u16 as u32;
            if !p.mask.contains(KeyButMask::BUTTON1) {
                if target == NONE {
                    break;
                }
                released = Some(Instant::now());
            }
            if target != NONE && (!waiting || released.is_some()) && last_pos != Some(pos) {
                send(
                    target,
                    a.XdndPosition,
                    [src, 0, pos, CURRENT_TIME, a.XdndActionCopy],
                )?;
                last_pos = Some(pos);
                waiting = true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
