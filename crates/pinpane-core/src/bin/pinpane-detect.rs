//! Spike: list floatable windows (plan §26 step 4).

fn main() {
    #[cfg(target_os = "macos")]
    match pinpane_core::macos::list_windows() {
        Ok(windows) => {
            println!(
                "{:>8}  {:>7}  {:>11}  {:<20}  TITLE",
                "ID", "PID", "SIZE", "APP"
            );
            for w in windows {
                let size = format!("{}x{}", w.bounds.width, w.bounds.height);
                println!(
                    "{:>8}  {:>7}  {:>11}  {:<20}  {}",
                    w.id.0, w.process_id, size, w.app_name, w.title
                );
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!(
                "diagnostics: pid {}, exe {:?}, screen capture preflight = {}",
                std::process::id(),
                std::env::current_exe().unwrap_or_default(),
                pinpane_core::macos::screen_capture_allowed()
            );
            #[cfg(debug_assertions)]
            eprintln!(
                "diagnostics: responsible process = {}",
                responsible_process()
            );
            std::process::exit(if matches!(e, pinpane_core::Error::PermissionDenied) {
                3
            } else {
                1
            });
        }
    }

    #[cfg(not(target_os = "macos"))]
    eprintln!("only macOS is implemented so far");
}

/// Debug-only: which process macOS charges permissions to. Uses a private libSystem function
/// looked up at runtime, so it is never compiled into release builds (plan §11.2).
#[cfg(all(target_os = "macos", debug_assertions))]
fn responsible_process() -> String {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn proc_pidpath(pid: c_int, buf: *mut c_void, size: u32) -> c_int;
    }
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
    unsafe {
        let f = dlsym(
            RTLD_DEFAULT,
            c"responsibility_get_pid_responsible_for_pid".as_ptr(),
        );
        if f.is_null() {
            return "unknown (function not found)".into();
        }
        let f: extern "C" fn(c_int) -> c_int = std::mem::transmute(f);
        let pid = f(std::process::id() as c_int);
        let mut buf = [0u8; 4096];
        let n = proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32);
        let path = String::from_utf8_lossy(&buf[..n.max(0) as usize]);
        format!("pid {pid} {path}")
    }
}
