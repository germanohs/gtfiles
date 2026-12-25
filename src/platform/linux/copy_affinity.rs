//! Prefer performance cores for large local transfers and metadata-heavy Btrfs
//! copies on hybrid Linux CPUs. Only the copy worker pool changes affinity.
//! Never widen the caller's CPU mask or change the process-wide scheduler.
use libc::cpu_set_t;
use std::mem::size_of;

fn parse_cpus(list: &str) -> Option<Vec<usize>> {
    let mut cpus = Vec::new();
    for part in list.trim().split(',') {
        let (start, end) = part.split_once('-').unwrap_or((part, part));
        let start = start.parse::<usize>().ok()?;
        let end = end.parse::<usize>().ok()?;
        if start > end || end >= libc::CPU_SETSIZE as usize {
            return None;
        }
        cpus.extend(start..=end);
    }
    Some(cpus)
}

pub(crate) fn performance_cpus() -> Option<Vec<usize>> {
    if std::env::var_os("GT_DISABLE_COPY_AFFINITY").is_some() {
        return None;
    }
    let list = std::fs::read_to_string("/sys/bus/event_source/devices/cpu_core/cpus").ok()?;
    parse_cpus(&list)
}

// The fallback for a failed thread spawn runs on the caller, so restoring
// affinity on drop matters even though the normal workers are short-lived.
pub(crate) struct Restore(cpu_set_t, std::marker::PhantomData<*mut ()>);

pub(crate) fn prefer(cpus: &[usize], workers: usize) -> Option<Restore> {
    // SAFETY: both masks have the ABI size expected by libc. PID 0 addresses
    // only this thread. CPU indices are checked before indexing the bitset.
    unsafe {
        let mut old: cpu_set_t = std::mem::zeroed();
        let mut selected: cpu_set_t = std::mem::zeroed();
        let size = size_of::<cpu_set_t>();
        if libc::sched_getaffinity(0, size, &mut old) != 0 {
            return None;
        }
        for &cpu in cpus {
            if cpu < libc::CPU_SETSIZE as usize && libc::CPU_ISSET(cpu, &old) {
                libc::CPU_SET(cpu, &mut selected);
            }
        }
        let count = libc::CPU_COUNT(&selected);
        if count < workers as i32
            || count == libc::CPU_COUNT(&old)
            || libc::sched_setaffinity(0, size, &selected) != 0
        {
            return None;
        }
        Some(Restore(old, std::marker::PhantomData))
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        // SAFETY: Restore is not Send and holds this thread's original mask.
        unsafe {
            libc::sched_setaffinity(0, size_of::<cpu_set_t>(), &self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_list_is_checked_before_indexing() {
        assert_eq!(parse_cpus("0-2,6,9-10\n"), Some(vec![0, 1, 2, 6, 9, 10]));
        for bad in ["", "2-1", "2-", "1,invalid", "0-99999999"] {
            assert_eq!(parse_cpus(bad), None);
        }
    }

    #[test]
    fn worker_restores_inherited_affinity() {
        // SAFETY: `cpu_set_t` só tem inteiros, e o tamanho informado é o de `set`.
        let mask = || unsafe {
            let mut set = std::mem::zeroed();
            assert_eq!(
                libc::sched_getaffinity(0, size_of::<cpu_set_t>(), &mut set),
                0
            );
            (0..libc::CPU_SETSIZE as usize)
                .filter(|&i| libc::CPU_ISSET(i, &set))
                .collect::<Vec<_>>()
        };
        let before = mask();
        assert!(prefer(&[], 1).is_none());
        if before.len() > 1 {
            assert!(prefer(&before[..1], 2).is_none());
            assert_eq!(mask(), before);
            let Some(_guard) = prefer(&before[..1], 1) else {
                return;
            };
            assert!(prefer(&before[1..], 1).is_none());
            assert_eq!(mask(), before[..1]);
        }
        assert_eq!(mask(), before);
    }
}
