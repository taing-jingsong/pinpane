//! Saved settings (F17, plan §14): `~/Library/Application Support/Pinpane/config.toml`.
//! Optional; read at every open, so edits apply without a restart. Command-line flags win.

use std::path::PathBuf;

use pinpane_core::Error;
use serde::{Deserialize, Serialize};

/// Shown by `pinpane config` when there is no file.
pub const EXAMPLE: &str = "\
[general]
restore = false  # reopen the floating windows that were open when Pinpane stopped

[window]
width = 480      # maximum initial size of a new floating window, in points (at least 50)
height = 480
opacity = 1.0    # 0.1 to 1
fade = false     # turn almost transparent while the pointer is over the window

[video]
pip = true       # Float Video uses Picture in Picture (false: crop, like --no-pip)
";

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub general: General,
    pub window: Window,
    pub video: Video,
}

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    pub restore: bool,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Window {
    pub width: f64,
    pub height: f64,
    pub opacity: f64,
    pub fade: bool,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Video {
    pub pip: bool,
}

impl Default for Window {
    fn default() -> Self {
        Window {
            width: 480.0,
            height: 480.0,
            opacity: 1.0,
            fade: false,
        }
    }
}

impl Default for Video {
    fn default() -> Self {
        Video { pip: true }
    }
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/Pinpane/config.toml")
}

/// The settings in effect: the file's, or the defaults when there is none.
pub fn load() -> Result<Config, Error> {
    let path = path();
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).map_err(|e| Error::Platform(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(Error::Platform(format!("{}: {e}", path.display()))),
    }
}

fn parse(text: &str) -> Result<Config, String> {
    let c: Config = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_string())?;
    let w = &c.window;
    // Same limits as the flags; written so NaN fails too.
    if !(w.width >= 50.0 && w.height >= 50.0) {
        return Err("[window] width and height must be at least 50".into());
    }
    if !(w.opacity >= 0.1 && w.opacity <= 1.0) {
        return Err("[window] opacity must be from 0.1 to 1".into());
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_checks() {
        assert_eq!(parse("").unwrap(), Config::default());
        assert_eq!(parse(EXAMPLE).unwrap(), Config::default());
        assert!(
            parse("[general]\nrestore = true\n")
                .unwrap()
                .general
                .restore
        );
        let c = parse("[window]\nwidth = 300\n[video]\npip = false\n").unwrap();
        assert_eq!(
            (c.window.width, c.window.height, c.video.pip),
            (300.0, 480.0, false)
        );
        assert!(parse("[window]\nwidth = 10\n").is_err());
        assert!(parse("[window]\nopacity = 0\n").is_err());
        assert!(
            parse("[window]\nwidht = 300\n")
                .unwrap_err()
                .contains("widht")
        );
        assert!(parse("[window\n").is_err());
    }
}
