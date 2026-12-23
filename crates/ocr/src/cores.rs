//! The fast cores of a phone, and keeping a thread on them.

use std::sync::OnceLock;

/// Processor numbers with at least half the fastest one's capacity. Empty
/// when the kernel does not say.
pub fn fast() -> &'static [usize] {
    static FAST: OnceLock<Vec<usize>> = OnceLock::new();
    FAST.get_or_init(|| {
        let capacity: Vec<(usize, u32)> = (0..libc::CPU_SETSIZE as usize)
            .map_while(|cpu| {
                let path = format!("/sys/devices/system/cpu/cpu{cpu}/cpu_capacity");
                let text = std::fs::read_to_string(path).ok()?;
                Some((cpu, text.trim().parse().ok()?))
            })
            .collect();
        let most = capacity.iter().map(|&(_, c)| c).max().unwrap_or(0);
        capacity
            .iter()
            .filter(|&&(_, c)| c * 2 >= most)
            .map(|&(cpu, _)| cpu)
            .collect()
    })
}

/// Keeps the calling thread, and threads it starts, on the fast cores;
/// dropping it lets the thread go where it could before.
pub struct Pinned(Option<libc::cpu_set_t>);

const SIZE: usize = std::mem::size_of::<libc::cpu_set_t>();

impl Pinned {
    pub fn to_fast() -> Self {
        if fast().is_empty() {
            return Self(None);
        }
        // SAFETY: a cpu_set_t is a plain bit set, for which zero is empty;
        // 0 is the calling thread.
        unsafe {
            let mut before: libc::cpu_set_t = std::mem::zeroed();
            if libc::sched_getaffinity(0, SIZE, &mut before) != 0 {
                return Self(None);
            }
            let mut wanted: libc::cpu_set_t = std::mem::zeroed();
            for &cpu in fast() {
                libc::CPU_SET(cpu, &mut wanted);
            }
            let pinned = libc::sched_setaffinity(0, SIZE, &wanted) == 0;
            Self(pinned.then_some(before))
        }
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        if let Some(before) = &self.0 {
            // SAFETY: as above, with the set the kernel gave us.
            unsafe {
                libc::sched_setaffinity(0, SIZE, before);
            }
        }
    }
}
