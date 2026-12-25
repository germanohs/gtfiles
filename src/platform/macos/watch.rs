//! Mudanças na pasta aberta. O controlador consulta a fila no ciclo de atualização da janela.
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr;

pub struct Watch {
    queue: OwnedFd,
    // O registro de EVFILT_VNODE dura enquanto o descritor da pasta estiver aberto.
    _directory: File,
}

impl Watch {
    pub fn start(path: &Path) -> Option<Self> {
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_EVTONLY | libc::O_DIRECTORY | libc::O_CLOEXEC)
            .open(path)
            .ok()?;
        // SAFETY: um retorno não negativo é um novo descritor da fila.
        let raw = unsafe { libc::kqueue() };
        if raw < 0 {
            return None;
        }
        // SAFETY: o descritor acabou de ser aberto e passa a pertencer a `queue`.
        let queue = unsafe { OwnedFd::from_raw_fd(raw) };
        // SAFETY: a fila permanece aberta e o terceiro argumento de F_SETFD é inteiro.
        if unsafe { libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return None;
        }
        let change = libc::kevent {
            ident: directory.as_raw_fd() as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE
                | libc::NOTE_ATTRIB
                | libc::NOTE_DELETE
                | libc::NOTE_RENAME
                | libc::NOTE_REVOKE,
            data: 0,
            udata: ptr::null_mut(),
        };
        // SAFETY: uma inscrição válida. Sem buffer de saída, kevent só registra a mudança.
        let result = unsafe { libc::kevent(raw, &change, 1, ptr::null_mut(), 0, ptr::null()) };
        (result == 0).then_some(Self {
            queue,
            _directory: directory,
        })
    }

    pub fn changed(&mut self) -> bool {
        let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
        let timeout = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: há espaço para um evento. O tempo zero evita bloquear a interface.
        unsafe {
            libc::kevent(
                self.queue.as_raw_fd(),
                ptr::null(),
                0,
                event.as_mut_ptr(),
                1,
                &timeout,
            ) > 0
        }
    }
}
