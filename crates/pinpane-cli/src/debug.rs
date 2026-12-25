//! Developer experiments from Phase 0 (plan §21): `pinpane debug capture|poke|ax|js`.

/// Spike E1: capture a window and print FPS, frame size, CPU and memory once a second.
pub fn capture(id: pinpane_core::WindowId, secs: u64) -> Result<(), pinpane_core::Error> {
    let cap = pinpane_core::macos::capture::start(id, 30, None, None)?;
    println!("capturing window {} for {secs} s at max 30 FPS", id.0);
    report(&cap, secs);
    Ok(())
}

/// Spike E7: show the system window picker, then capture the picked window through the picker's
/// own filter, without the window lookup that needs Screen Recording permission.
pub fn pick_capture(secs: u64) -> Result<(), pinpane_core::Error> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_foundation::{NSDate, NSRunLoop};
    use pinpane_core::macos::{capture, picker};

    println!(
        "Screen Recording permission: {}",
        pinpane_core::macos::screen_capture_allowed()
    );
    let mtm = MainThreadMarker::new().expect("debug commands run on the main thread");
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let (tx, rx) = std::sync::mpsc::channel();
    picker::pick(
        Box::new(move |picked| {
            let _ = tx.send(picked);
        }),
        "dev.pinpane.app",
    );
    println!("pick a window in the macOS picker…");
    let picked = loop {
        if let Ok(picked) = rx.try_recv() {
            break picked;
        }
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.1));
    };
    let picked = picked?.ok_or_else(|| pinpane_core::Error::Platform("no window picked".into()))?;
    let cap = capture::start_picked(&picked, 30, None, None)?;
    println!(
        "capturing picked window {} ({}) for {secs} s at max 30 FPS",
        picked.info.id.0, picked.info.app_name
    );
    report(&cap, secs);
    Ok(())
}

fn report(cap: &pinpane_core::macos::capture::Capture, secs: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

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
}

/// Spike E5: post one input event to a window's app and report whether focus moved.
pub fn poke(args: &[String]) -> Result<(), pinpane_core::Error> {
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

/// Spike E8: one Accessibility action on a window, with the frontmost app before and after.
pub fn ax(id: u64, action: &str, fx: f64, fy: f64) -> Result<(), pinpane_core::Error> {
    use pinpane_core::macos::{ax, input};
    if action == "has" {
        // What the closed-window check sees (overlay `source_gone`).
        let mut window = pinpane_core::macos::window_info(pinpane_core::WindowId(id))?;
        let bounds = pinpane_core::macos::window_bounds(window.id)?;
        println!("window server bounds: {bounds:?}");
        window.bounds = bounds.unwrap_or(window.bounds);
        println!("app has the window: {:?}", ax::has_window(&window));
        return Ok(());
    }
    let action = match action {
        "raise" => ax::Ax::Raise,
        "hit" => ax::Ax::Hit { fx, fy },
        "press" => ax::Ax::Press { fx, fy },
        "scroll" => ax::Ax::Scroll { fx, fy },
        _ => {
            return Err(pinpane_core::Error::Platform(
                "usage: pinpane debug ax <ID> raise | has | hit|press|scroll [FX FY]".into(),
            ));
        }
    };
    let window = pinpane_core::macos::window_info(pinpane_core::WindowId(id))?;
    let before = input::frontmost_app();
    let report = ax::run(&window, action)?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = input::frontmost_app();
    println!("{report}");
    println!("frontmost app before: {before}, after: {after}");
    Ok(())
}

/// User + system CPU seconds used by this process.
fn cpu_time() -> f64 {
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    let secs = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    secs(u.ru_utime) + secs(u.ru_stime)
}

/// Peak resident memory in MB (macOS reports ru_maxrss in bytes).
fn peak_rss_mb() -> f64 {
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    u.ru_maxrss as f64 / 1_048_576.0
}

/// Debug-only: which process macOS charges permissions to. Uses a private libSystem function
/// looked up at runtime, so it is never compiled into release builds (plan §11.2).
#[cfg(debug_assertions)]
pub fn responsible_process() -> String {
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

/// Spike E11: run JavaScript in the active tab of a Chromium browser window.
pub fn js(id: u64, code: &str) -> Result<(), pinpane_core::Error> {
    let w = pinpane_core::macos::window_info(pinpane_core::WindowId(id))?;
    let start = std::time::Instant::now();
    let out = crate::video::Bridge::default().run_js(&w, None, code)?.0;
    println!("{out} ({} ms)", start.elapsed().as_millis());
    Ok(())
}
