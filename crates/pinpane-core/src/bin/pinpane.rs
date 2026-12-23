//! Pinpane spike CLI. A real CLI with clap replaces this in Phase 2 (plan §12).
//!
//! Usage: pinpane                       list windows
//!        pinpane capture <ID> [SECS]   capture a window, print stats each second (spike E1)
//!        pinpane float <ID>            float a live view of a window (spikes E3 + E4)
//!        pinpane poke <ID> click [FX FY] | click-tagged [FX FY] | scroll | key
//!                                      post one input event to a window's app (spike E5)

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "macos")]
    if args.first().map(String::as_str) == Some("capture") {
        let Some(id) = args.get(1).and_then(|a| a.parse().ok()) else {
            eprintln!("usage: pinpane capture <WINDOW_ID> [SECONDS]");
            std::process::exit(2);
        };
        let secs = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(10);
        if let Err(e) = capture(pinpane_core::WindowId(id), secs) {
            fail(e);
        }
        return;
    }

    #[cfg(target_os = "macos")]
    if args.first().map(String::as_str) == Some("float") {
        let Some(id) = args.get(1).and_then(|a| a.parse().ok()) else {
            eprintln!("usage: pinpane float <WINDOW_ID>");
            std::process::exit(2);
        };
        if let Err(e) = pinpane_core::macos::overlay::float(pinpane_core::WindowId(id)) {
            fail(e);
        }
        return;
    }

    #[cfg(target_os = "macos")]
    if args.first().map(String::as_str) == Some("poke") {
        if let Err(e) = poke(&args[1..]) {
            fail(e);
        }
        return;
    }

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
        Err(e) => fail(e),
    }

    #[cfg(not(target_os = "macos"))]
    eprintln!("only macOS is implemented so far");
}

#[cfg(target_os = "macos")]
fn fail(e: pinpane_core::Error) -> ! {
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

/// Spike E1: capture a window and print FPS, frame size, CPU and memory once a second.
#[cfg(target_os = "macos")]
fn capture(id: pinpane_core::WindowId, secs: u64) -> Result<(), pinpane_core::Error> {
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    let cap = pinpane_core::macos::capture::start(id, 30, None)?;
    println!("capturing window {} for {secs} s at max 30 FPS", id.0);
    println!(
        "{:>4}  {:>6}  {:>6}  {:>11}  {:>6}  {:>8}",
        "SEC", "FPS", "CALLS", "SIZE", "CPU%", "RSS MB"
    );

    let (mut frames, mut calls, mut cpu) = (0, 0, cpu_time());
    let mut tick = Instant::now();
    let start = tick;
    let (mut total_cpu, mut total_frames) = (0.0, 0);
    for sec in 1..=secs {
        std::thread::sleep(Duration::from_secs(1));
        let (f, c, now_cpu, now) = (
            cap.stats.frames.load(Relaxed),
            cap.stats.callbacks.load(Relaxed),
            cpu_time(),
            Instant::now(),
        );
        let wall = (now - tick).as_secs_f64();
        let (w, h) = cap.stats.last_size();
        println!(
            "{sec:>4}  {:>6.1}  {:>6}  {:>11}  {:>6.1}  {:>8.1}",
            (f - frames) as f64 / wall,
            c - calls,
            format!("{w}x{h}"),
            (now_cpu - cpu) / wall * 100.0,
            peak_rss_mb()
        );
        total_cpu += now_cpu - cpu;
        total_frames += f - frames;
        (frames, calls, cpu, tick) = (f, c, now_cpu, now);
    }
    let wall = start.elapsed().as_secs_f64();
    println!(
        "average: {:.1} FPS, {:.1}% CPU (this process only; capture work in WindowServer is not counted)",
        total_frames as f64 / wall,
        total_cpu / wall * 100.0
    );
    Ok(())
}

/// Spike E5: post one input event to a window's app and report whether focus moved.
#[cfg(target_os = "macos")]
fn poke(args: &[String]) -> Result<(), pinpane_core::Error> {
    use pinpane_core::macos::input::{self, Poke};
    let usage = || {
        pinpane_core::Error::Platform(
            "usage: pinpane poke <ID> click [FX FY] | click-tagged [FX FY] | scroll | key".into(),
        )
    };
    let id: u64 = args
        .first()
        .and_then(|a| a.parse().ok())
        .ok_or_else(usage)?;
    let frac = |i: usize| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(0.5);
    let action = match args.get(1).map(String::as_str) {
        Some("click") => Poke::Click {
            fx: frac(2),
            fy: frac(3),
            tag_window: false,
        },
        Some("click-tagged") => Poke::Click {
            fx: frac(2),
            fy: frac(3),
            tag_window: true,
        },
        Some("scroll") => Poke::Scroll { pixels: 300 },
        Some("key") => Poke::KeyX,
        _ => return Err(usage()),
    };
    let window = pinpane_core::macos::window_info(pinpane_core::WindowId(id))?;

    let before = input::frontmost_app();
    input::poke(&window, action)?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = input::frontmost_app();
    println!(
        "posted {action:?} to {} (pid {}); frontmost app before: {before}, after: {after}{}",
        window.app_name,
        window.process_id,
        if before == after {
            ""
        } else {
            "  <-- FOCUS CHANGED"
        }
    );
    Ok(())
}

/// User + system CPU seconds used by this process.
#[cfg(target_os = "macos")]
fn cpu_time() -> f64 {
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    let secs = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    secs(u.ru_utime) + secs(u.ru_stime)
}

/// Peak resident memory in MB (macOS reports ru_maxrss in bytes).
#[cfg(target_os = "macos")]
fn peak_rss_mb() -> f64 {
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    u.ru_maxrss as f64 / 1_048_576.0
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
