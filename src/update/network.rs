//! Whether the internet connection is free of charge, for downloads 夜读
//! starts by itself. Anything unknown counts as not free.

#[cfg(windows)]
pub(super) fn is_unmetered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let ask = || -> windows::core::Result<bool> {
        let cost = NetworkInformation::GetInternetConnectionProfile()?.GetConnectionCost()?;
        Ok(cost.NetworkCostType()? == NetworkCostType::Unrestricted && !cost.Roaming()?)
    };
    ask().unwrap_or(false)
}

/// Network.framework calls a phone's hotspot and mobile data "expensive", and
/// a network in Low Data Mode "constrained".
#[cfg(target_os = "macos")]
pub(super) fn is_unmetered() -> bool {
    use std::ffi::c_void;
    use std::sync::mpsc;
    use std::time::Duration;

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_set_update_handler(
            monitor: *mut c_void,
            handler: &block2::Block<dyn Fn(*mut c_void)>,
        );
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn nw_path_monitor_cancel(monitor: *mut c_void);
        fn nw_path_get_status(path: *mut c_void) -> i32;
        fn nw_path_is_expensive(path: *mut c_void) -> bool;
        fn nw_path_is_constrained(path: *mut c_void) -> bool;
        fn nw_release(object: *mut c_void);
    }
    unsafe extern "C" {
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    }
    /// `nw_path_status_satisfied`
    const SATISFIED: i32 = 1;

    let (tx, rx) = mpsc::channel();
    let handler = block2::RcBlock::new(move |path: *mut c_void| {
        // SAFETY: the framework passes a path that lives as long as the call.
        let free = unsafe {
            nw_path_get_status(path) == SATISFIED
                && !nw_path_is_expensive(path)
                && !nw_path_is_constrained(path)
        };
        let _ = tx.send(free);
    });
    // SAFETY: the calls and their order are those of Apple's documentation.
    // The monitor copies the block, and is released only after it is cancelled.
    unsafe {
        let monitor = nw_path_monitor_create();
        if monitor.is_null() {
            return false;
        }
        nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
        nw_path_monitor_set_update_handler(monitor, &handler);
        nw_path_monitor_start(monitor);
        let free = rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false);
        nw_path_monitor_cancel(monitor);
        nw_release(monitor);
        free
    }
}

/// Flatpak brings the updates there.
#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn is_unmetered() -> bool {
    false
}
