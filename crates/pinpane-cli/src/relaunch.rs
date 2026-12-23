//! Run through Pinpane.app when started from a terminal.
//!
//! macOS gives permissions to the app that launched a process. Started from a terminal, even the
//! binary inside Pinpane.app would use the terminal's permissions (plan §8.5). So the CLI starts
//! the app through LaunchServices with the same arguments, waits for it, then prints its output
//! and returns its exit code. shortcut: output appears when the app exits, not live; the Phase 3
//! daemon with IPC replaces this.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering};

/// Exit code the relaunched app reports. 1 until a command sets it, so a crash reads as failure.
static STATUS: AtomicI32 = AtomicI32::new(1);
static STATUS_FILE: OnceLock<PathBuf> = OnceLock::new();

pub fn set_status(code: u8) {
    STATUS.store(code.into(), Ordering::Relaxed);
}

/// Path of the enclosing Pinpane.app, if this binary is inside one.
pub fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = exe.parent()?.parent()?.parent()?; // <bundle>/Contents/MacOS/pinpane
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

/// Returns `Some(exit code)` after running the command through the app, or `None` when this
/// process should run the command itself.
pub fn through_app_if_needed(status_file: Option<&Path>) -> Option<u8> {
    if let Some(path) = status_file {
        // We are the relaunched app: report the exit code however the process ends,
        // including NSApplication's terminate, which calls exit() directly.
        let _ = STATUS_FILE.set(path.to_path_buf());
        unsafe { libc::atexit(write_status) };
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            STATUS.store(101, Ordering::Relaxed);
            default_hook(info);
        }));
        return None;
    }
    // Not bundled (e.g. `cargo run`), or already started by launchd (Finder, `open`): run here.
    let bundle = bundle_path()?;
    if unsafe { libc::getppid() } == 1 {
        return None;
    }
    Some(run_through(&bundle))
}

extern "C" fn write_status() {
    if let Some(path) = STATUS_FILE.get() {
        let _ = std::fs::write(path, STATUS.load(Ordering::Relaxed).to_string());
    }
}

fn run_through(bundle: &Path) -> u8 {
    // $TMPDIR, not the working directory: protected folders (~/Documents…) make the launch fail.
    let dir = std::env::temp_dir().join(format!("pinpane-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("error: cannot create {}: {e}", dir.display());
        return 1;
    }
    let (out, err, status) = (dir.join("stdout"), dir.join("stderr"), dir.join("status"));
    let launched = Command::new("/usr/bin/open")
        .args(["-W", "-n", "--stdout"])
        .arg(&out)
        .arg("--stderr")
        .arg(&err)
        .arg(bundle)
        .arg("--args")
        .args(std::env::args_os().skip(1))
        .arg("--status-file")
        .arg(&status)
        .output();

    // `open` prints its own errors (e.g. -10810). Drop only "Unable to block": it means the app
    // finished before `open` could wait for it, which is harmless.
    if let Ok(o) = &launched {
        String::from_utf8_lossy(&o.stderr)
            .lines()
            .filter(|l| !l.starts_with("Unable to block"))
            .for_each(|l| eprintln!("{l}"));
    }

    print_file(&out, false);
    print_file(&err, true);
    let code = match (launched, std::fs::read_to_string(&status)) {
        (_, Ok(code)) => code.trim().parse().unwrap_or(1),
        (Ok(o), Err(_)) if !o.status.success() => 1, // `open` printed why above
        _ => {
            eprintln!("error: Pinpane.app ended without reporting a result");
            1
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    code
}

fn print_file(path: &Path, to_stderr: bool) {
    if let Ok(text) = std::fs::read_to_string(path) {
        if to_stderr {
            eprint!("{text}")
        } else {
            print!("{text}")
        }
    }
}
