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
