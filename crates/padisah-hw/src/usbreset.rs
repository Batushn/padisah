//! Last-resort recovery: reset the controller's USB connection.
//!
//! Very rarely the Mikro MK3 stops accepting output reports (its LEDs and
//! display freeze, every write times out) while input still works. A USB
//! reset brings it back without unplugging. Linux only; elsewhere this is a
//! no-op and the app simply reconnects.

/// Reset the USB device behind a hidraw path such as `/dev/hidraw1`.
#[cfg(target_os = "linux")]
pub fn reset(hid_path: &str) -> bool {
    use std::os::fd::AsRawFd;
    let Some(name) = std::path::Path::new(hid_path).file_name() else {
        return false;
    };
    let Ok(mut dir) = std::fs::canonicalize(format!(
        "/sys/class/hidraw/{}/device",
        name.to_string_lossy()
    )) else {
        return false;
    };
    // walk up to the USB device (the directory with busnum / devnum)
    let node = loop {
        let read = |f: &str| {
            std::fs::read_to_string(dir.join(f))
                .ok()?
                .trim()
                .parse::<u32>()
                .ok()
        };
        if let (Some(bus), Some(dev)) = (read("busnum"), read("devnum")) {
            break format!("/dev/bus/usb/{bus:03}/{dev:03}");
        }
        if !dir.pop() {
            return false;
        }
    };
    let Ok(file) = std::fs::OpenOptions::new().write(true).open(&node) else {
        log::warn!("cannot open {node} for a USB reset (permissions?)");
        return false;
    };
    // USBDEVFS_RESET = _IO('U', 20)
    use std::ffi::c_ulong;
    const USBDEVFS_RESET: c_ulong = ((b'U' as c_ulong) << 8) | 20;
    unsafe extern "C" {
        fn ioctl(fd: std::ffi::c_int, request: c_ulong, ...) -> std::ffi::c_int;
    }
    let ok = unsafe { ioctl(file.as_raw_fd(), USBDEVFS_RESET, 0) } == 0;
    log::warn!(
        "USB reset of {node}: {}",
        if ok { "done" } else { "failed" }
    );
    ok
}

#[cfg(not(target_os = "linux"))]
pub fn reset(_hid_path: &str) -> bool {
    false
}
