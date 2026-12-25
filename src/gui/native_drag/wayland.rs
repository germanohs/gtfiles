//! Arrasto para outros programas no Wayland, na mesma conexão da janela.
use raw_window_handle::{WaylandDisplayHandle, WaylandWindowHandle};
use std::fs::File;
use std::io::Write;
use std::sync::Arc;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_data_device as device, wl_data_device_manager as manager, wl_data_offer as offer,
        wl_data_source as source, wl_pointer as pointer, wl_registry, wl_seat as seat,
        wl_surface::WlSurface,
    },
};

pub struct Drag {
    queue: EventQueue<State>,
    state: State,
    conn: Connection,
    manager: manager::WlDataDeviceManager,
    seat: seat::WlSeat,
    surface: WlSurface,
}

#[derive(Default)]
struct State {
    pointer: Option<pointer::WlPointer>,
    serial: Option<u32>,
    active: Option<(device::WlDataDevice, source::WlDataSource)>,
}

impl Drag {
    pub(super) fn new(display: WaylandDisplayHandle, window: WaylandWindowHandle) -> Option<Self> {
        // SAFETY: o eframe mantém a janela e o display vivos durante a execução do App.
        // Usamos a conexão em modo convidado e uma fila própria. Só o winit lê o socket.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        // SAFETY: a superfície é deste mesmo display e vive tanto quanto a janela.
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) }
                .ok()?;
        let conn = Connection::from_backend(backend);
        let surface = WlSurface::from_id(&conn, id).ok()?;
        let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let manager = globals.bind(&qh, 3..=3, ()).ok()?;
        let seat = globals.bind(&qh, 5..=7, ()).ok()?;
        conn.flush().ok()?;
        Some(Self {
            queue,
            state: State::default(),
            conn,
            manager,
            seat,
            surface,
        })
    }

    pub(super) fn pump(&mut self) -> bool {
        match self.queue.dispatch_pending(&mut self.state) {
            Ok(dispatched) => {
                if dispatched > 0 || self.state.active.is_some() {
                    let _ = self.conn.flush();
                }
            }
            Err(_) => {
                self.state.finish();
            }
        }
        self.state.active.is_some()
    }

    pub(super) fn start(&mut self, uris: String) -> bool {
        let Some(serial) = self.state.serial.take() else {
            return false;
        };
        if self.state.active.is_some() {
            return false;
        }
        let qh = self.queue.handle();
        let device = self.manager.get_data_device(&self.seat, &qh, ());
        let source = self
            .manager
            .create_data_source(&qh, Arc::<[u8]>::from(uris.into_bytes()));
        source.offer("text/uri-list".into());
        source.set_actions(manager::DndAction::Copy);
        device.start_drag(Some(&source), &self.surface, None, serial);
        self.state.active = Some((device, source));
        if self.conn.flush().is_err() {
            self.state.finish();
            return false;
        }
        true
    }
}

impl State {
    fn finish(&mut self) {
        if let Some((device, source)) = self.active.take() {
            source.destroy();
            device.release();
        }
    }
}

impl Drop for Drag {
    fn drop(&mut self) {
        self.state.finish();
        if let Some(pointer) = self.state.pointer.take() {
            pointer.release()
        }
        self.seat.release();
        let _ = self.conn.flush();
    }
}

delegate_noop!(State: ignore manager::WlDataDeviceManager);
delegate_noop!(State: ignore offer::WlDataOffer);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &seat::WlSeat,
        event: seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(seat::Capability::Pointer) {
                if state.pointer.is_none() {
                    state.pointer = Some(seat.get_pointer(qh, ()));
                }
            } else if let Some(pointer) = state.pointer.take() {
                state.serial = None;
                pointer.release();
            }
        }
    }
}

impl Dispatch<pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &pointer::WlPointer,
        event: pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // O protocolo exige o serial do pressionamento original (BTN_LEFT).
        if let pointer::Event::Button {
            serial,
            button: 0x110,
            state: button_state,
            ..
        } = event
        {
            state.serial =
                (button_state == WEnum::Value(pointer::ButtonState::Pressed)).then_some(serial);
        }
    }
}

impl Dispatch<device::WlDataDevice, ()> for State {
    event_created_child!(State,device::WlDataDevice,[device::EVT_DATA_OFFER_OPCODE => (offer::WlDataOffer,())]);
    fn event(
        _: &mut Self,
        _: &device::WlDataDevice,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // O winit continua responsável pelo recebimento de arquivos e pela seleção.
        if let device::Event::DataOffer { id } = event {
            id.destroy()
        }
    }
}

impl Dispatch<source::WlDataSource, Arc<[u8]>> for State {
    fn event(
        state: &mut Self,
        src: &source::WlDataSource,
        event: source::Event,
        uris: &Arc<[u8]>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            source::Event::Send { mime_type, fd } if mime_type == "text/uri-list" => {
                let bytes = uris.clone();
                std::thread::spawn(move || {
                    let _ = File::from(fd).write_all(&bytes);
                });
            }
            source::Event::Cancelled | source::Event::DndFinished
                if state.active.as_ref().is_some_and(|(_, s)| s == src) =>
            {
                state.finish()
            }
            _ => {}
        }
    }
}
