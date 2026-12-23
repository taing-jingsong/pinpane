//! Pinpane command-line interface (plan §12).

#[cfg(target_os = "macos")]
mod daemon;
#[cfg(target_os = "macos")]
mod debug;
#[cfg(target_os = "macos")]
mod ipc;
#[cfg(target_os = "macos")]
mod relaunch;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use pinpane_core::{Error, Selector, WindowId};

#[derive(Parser)]
#[command(
    name = "pinpane",
    version,
    about = "Pin a live view of any window on top of your desktop."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Internal: where the relaunched app reports its exit code (see relaunch.rs).
    #[arg(long, hide = true, global = true)]
    status_file: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// List windows that can be floated
    List {
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
        /// Include windows on other desktops (Spaces)
        #[arg(long)]
        all: bool,
    },
    /// Float a live view of a window, until you close it or the window closes
    Open(OpenArgs),
    /// Check permissions and setup
    Doctor,
    /// Start the background process (other commands start it when needed)
    Start,
    /// Stop the background process
    Stop,
    /// Internal: run as the background process, inside Pinpane.app (see daemon.rs)
    #[command(hide = true)]
    Daemon,
    /// Developer experiments from Phase 0 (plan §21)
    #[command(hide = true, subcommand)]
    Debug(DebugCommand),
}

#[derive(Args)]
struct OpenArgs {
    #[command(flatten)]
    source: Source,
    /// With several matching windows, take the first instead of failing
    #[arg(long)]
    first: bool,
    /// Maximum initial width, in points
    #[arg(long, default_value_t = 480.0, value_parser = positive)]
    width: f64,
    /// Maximum initial height, in points
    #[arg(long, default_value_t = 480.0, value_parser = positive)]
    height: f64,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct Source {
    /// Window ID, from `pinpane list`
    #[arg(long)]
    window_id: Option<u64>,
    /// App name, e.g. Safari (case-insensitive)
    #[arg(long)]
    app: Option<String>,
    /// Text contained in the window title (case-insensitive)
    #[arg(long)]
    title: Option<String>,
}

#[derive(Subcommand)]
enum DebugCommand {
    /// Capture a window and print FPS, CPU and memory each second (spike E1)
    Capture {
        id: u64,
        #[arg(default_value_t = 10)]
        seconds: u64,
    },
    /// Post one input event to a window's app (spike E5)
    Poke {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

fn positive(s: &str) -> Result<f64, String> {
    match s.parse::<f64>() {
        Ok(v) if v >= 50.0 => Ok(v),
        _ => Err("must be a number of at least 50".into()),
    }
}

/// Exit codes are part of the public interface (plan §12): never change them.
fn exit_code(err: &Error) -> u8 {
    match err {
        Error::PermissionDenied => 3,
        Error::WindowNotFound(_) => 4,
        Error::DaemonUnreachable(_) => 5,
        _ => 1,
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    // Commands that only talk to the daemon need no permissions, so they run right here.
    let local = matches!(cli.command, Command::Start | Command::Stop);
    #[cfg(target_os = "macos")]
    if !local && let Some(code) = relaunch::through_app_if_needed(cli.status_file.as_deref()) {
        return ExitCode::from(code);
    }

    match run(cli.command) {
        Ok(()) => {
            #[cfg(target_os = "macos")]
            relaunch::set_status(0);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            if matches!(err, Error::PermissionDenied) {
                eprintln!("Run `pinpane doctor` for details.");
            }
            let code = exit_code(&err);
            #[cfg(target_os = "macos")]
            relaunch::set_status(code);
            ExitCode::from(code)
        }
    }
}

#[cfg(target_os = "macos")]
fn run(command: Command) -> Result<(), Error> {
    use pinpane_core::macos;

    match command {
        Command::List { json, all } => {
            let windows = macos::list_windows(all)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&windows).expect("plain data serializes")
                );
            } else {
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
            Ok(())
        }
        Command::Open(args) => {
            let id = match (args.source.window_id, args.source.app, args.source.title) {
                (Some(id), _, _) => WindowId(id),
                (_, Some(app), _) => find(&Selector::App(app), args.first)?,
                (_, _, Some(title)) => find(&Selector::Title(title), args.first)?,
                _ => unreachable!("clap requires one source"),
            };
            // Closing the window ends the app via NSApplication's terminate: report success then.
            relaunch::set_status(0);
            macos::overlay::float(id, args.width, args.height)
        }
        Command::Doctor => doctor(),
        Command::Start => {
            let reply = ipc::request(ipc::Command::Ping, true)?;
            println!("Pinpane is running (pid {}).", reply["pid"]);
            Ok(())
        }
        Command::Stop => match ipc::request(ipc::Command::Stop, false) {
            Ok(reply) => {
                println!("Stopped Pinpane (pid {}).", reply["pid"]);
                Ok(())
            }
            Err(Error::DaemonUnreachable(_)) => {
                println!("Pinpane is not running.");
                Ok(())
            }
            Err(e) => Err(e),
        },
        Command::Daemon => daemon::run(),
        Command::Debug(DebugCommand::Capture { id, seconds }) => {
            debug::capture(WindowId(id), seconds)
        }
        Command::Debug(DebugCommand::Poke { args }) => debug::poke(&args),
    }
}

/// Finds a window on the current desktop first, then on other desktops: started from a
/// fullscreen terminal, the window you want is usually on another Space.
#[cfg(target_os = "macos")]
fn find(selector: &Selector, first: bool) -> Result<WindowId, Error> {
    use pinpane_core::macos::list_windows;
    match pinpane_core::select(&list_windows(false)?, selector, first) {
        Err(Error::WindowNotFound(_)) => {
            pinpane_core::select(&list_windows(true)?, selector, first).map(|w| w.id)
        }
        other => other.map(|w| w.id),
    }
}

#[cfg(target_os = "macos")]
fn doctor() -> Result<(), Error> {
    use pinpane_core::macos;

    let mark = |ok: bool| if ok { "ok     " } else { "MISSING" };
    let version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let screen = macos::screen_capture_allowed();
    println!("macOS             {version}");
    println!(
        "running as        {}",
        relaunch::bundle_path().map_or(
            "bare binary (permissions belong to the launching app)".into(),
            |p| p.display().to_string()
        )
    );
    println!(
        "[{}] Screen Recording  required: System Settings → Privacy & Security → Screen & System Audio Recording",
        mark(screen)
    );
    println!(
        "[{}] Accessibility     optional, experimental input only",
        mark(macos::input::post_access(false))
    );
    #[cfg(debug_assertions)]
    println!("responsible process  {}", debug::responsible_process());
    if screen {
        Ok(())
    } else {
        Err(Error::PermissionDenied)
    }
}

#[cfg(not(target_os = "macos"))]
fn run(_command: Command) -> Result<(), Error> {
    Err(Error::Platform("only macOS is supported so far".into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        super::Cli::command().debug_assert();
    }
}
