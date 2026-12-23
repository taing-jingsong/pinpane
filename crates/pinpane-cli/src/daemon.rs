//! The background process (plan §13): `Pinpane.app daemon`, started by the CLI on demand.
//!
//! The main thread runs the AppKit event loop (floating windows live there). A listener thread
//! accepts connections on the socket from `ipc::socket_path()`, one thread per connection.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use pinpane_core::Error;
use serde_json::{Value, json};

use crate::ipc::{self, Command, MAX_LINE, Request, Response, VERSION};

pub fn run() -> Result<(), Error> {
    let io = |what: &str, e: std::io::Error| Error::Platform(format!("{what}: {e}"));
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| Error::Platform("the daemon must run on the main thread".into()))?;

    // One daemon per user: the lock is released when this process ends, even by a crash.
    let lock_path = ipc::dir().join("pinpane.lock");
    let lock = File::create(&lock_path).map_err(|e| io("cannot create the lock file", e))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(()); // another daemon runs; the CLI connects to it
    }

    // A leftover socket from a crashed daemon refuses connections: replace it.
    let path = ipc::socket_path();
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| io("cannot create the socket", e))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .map_err(|e| io("cannot restrict the socket", e))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || serve(stream));
        }
    });

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let _lock = lock;
    app.run(); // ends the process through terminate
    Ok(())
}

fn serve(stream: UnixStream) {
    if !same_user(&stream) {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    if BufReader::new((&stream).take(MAX_LINE))
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let command = parse(&line);
    let stop = matches!(command, Ok(Command::Stop));
    let result = command.and_then(handle);
    let mut reply = serde_json::to_string(&Response {
        version: VERSION,
        result,
    })
    .expect("plain data serializes");
    reply.push('\n');
    let _ = (&stream).write_all(reply.as_bytes());

    if stop {
        DispatchQueue::main().exec_async(|| {
            let _ = fs::remove_file(ipc::socket_path());
            let mtm = MainThreadMarker::new().expect("main queue");
            NSApplication::sharedApplication(mtm).terminate(None);
        });
    }
}

/// Checks the version before the command, so a newer CLI gets a clear message.
fn parse(line: &str) -> Result<Command, Error> {
    let bad = |e: serde_json::Error| Error::Platform(format!("bad request: {e}"));
    let value: Value = serde_json::from_str(line).map_err(bad)?;
    match value.get("version").and_then(Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        v => {
            return Err(Error::Platform(format!(
                "protocol version {} not supported; this Pinpane speaks {VERSION}. \
                 Run `pinpane stop` to restart it",
                v.map_or("(missing)".into(), |v| v.to_string())
            )));
        }
    }
    serde_json::from_value::<Request>(value)
        .map(|r| r.command)
        .map_err(bad)
}

fn handle(command: Command) -> Result<Value, Error> {
    match command {
        Command::Ping | Command::Stop => Ok(json!({ "pid": std::process::id() })),
    }
}

/// The socket's folder is private already; this also refuses other users' processes (plan §18).
fn same_user(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    unsafe {
        libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) == 0 && uid == libc::getuid()
    }
}
