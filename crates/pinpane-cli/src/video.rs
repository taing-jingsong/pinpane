//! `open --video`: ask a Chromium browser, through Apple Events JavaScript, where the video sits
//! in its window (spike E11), turn that into a crop, and drive its media bar.

use pinpane_core::macos::overlay::MediaButton;
use pinpane_core::{Error, Rect, WindowInfo};

/// Picks the largest visible `<video>` in the viewport, runs `ACTION` on it (`v`; may set `b`),
/// and returns "none", "drm", or [`State`] as JSON. Rect values are CSS pixels.
const SCRIPT: &str = r#"(() => {
  let v = null, rect = null, area = 0, b = false;
  for (const e of document.querySelectorAll('video')) {
    const r = e.getBoundingClientRect();
    const x = Math.max(r.left, 0), y = Math.max(r.top, 0);
    const w = Math.min(r.right, innerWidth) - x, h = Math.min(r.bottom, innerHeight) - y;
    if (w > 0 && h > 0 && w * h > area) { area = w * h; v = e; rect = [x, y, w, h]; }
  }
  if (!v) return 'none';
  if (v.mediaKeys) return 'drm';
  ACTION;
  return JSON.stringify({rect, iw: innerWidth, ih: innerHeight, paused: v.paused,
    muted: v.muted, time: v.currentTime, duration: v.duration, blocked: b});
})()"#;

/// The video, as the page reported it.
#[derive(Debug, serde::Deserialize)]
pub struct State {
    rect: [f64; 4],
    iw: f64,
    ih: f64,
    pub paused: bool,
    pub muted: bool,
    time: f64,
    /// `None` for live streams (NaN and Infinity become null in JSON).
    duration: Option<f64>,
    /// `play()` was refused: the page has had no user interaction yet (spike E11).
    pub blocked: bool,
}

impl State {
    /// The crop that shows only the video in a window with `bounds`.
    pub fn crop(&self, bounds: Rect) -> Rect {
        to_crop(bounds, self.rect, self.iw, self.ih)
    }

    /// "1:23 / 4:56", or "1:23" for a live stream.
    pub fn clock(&self) -> String {
        let fmt = |t: f64| {
            let t = t.max(0.0) as u64;
            match (t / 3600, t / 60 % 60, t % 60) {
                (0, m, s) => format!("{m}:{s:02}"),
                (h, m, s) => format!("{h}:{m:02}:{s:02}"),
            }
        };
        match self.duration {
            Some(d) => format!("{} / {}", fmt(self.time), fmt(d)),
            None => fmt(self.time),
        }
    }
}

/// JavaScript for a media bar button, acting on `v` (see [`SCRIPT`]).
pub fn action(button: MediaButton) -> &'static str {
    match button {
        MediaButton::Back => "v.currentTime -= 10",
        MediaButton::Forward => "v.currentTime += 10",
        // A refused play() leaves `paused` set right away; the promise rejects later.
        MediaButton::PlayPause => {
            "if (v.paused) { v.play().catch(() => {}); b = v.paused } else v.pause()"
        }
        MediaButton::Mute => "v.muted = !v.muted",
    }
}

/// Finds the video in `w`'s active tab, runs `action` on it (see [`action`]; "" for none) and
/// returns its state. Fails for other browsers, pages without a visible video and DRM video.
pub fn state(w: &WindowInfo, action: &str) -> Result<State, Error> {
    if !crate::CHROMIUM.contains(&w.app_name.as_str()) {
        return Err(Error::Platform(format!(
            "--video works with Chromium browsers ({}); {} is not one",
            crate::CHROMIUM.join(", "),
            w.app_name
        )));
    }
    match run_js(w, &SCRIPT.replace("ACTION", action))?.as_str() {
        "drm" => Err(Error::Platform(
            "this video is copy-protected (DRM): macOS blanks it in captures, so it can't float"
                .into(),
        )),
        "none" => Err(Error::Platform(format!(
            "no visible video in the active tab of {} (videos inside embedded players are not \
             seen yet)",
            w.app_name
        ))),
        json => serde_json::from_str(json)
            .map_err(|e| Error::Platform(format!("unexpected answer from the page ({e}): {json}"))),
    }
}

/// CSS pixels in the viewport → points from the window's top-left. The page zoom is the window
/// width over the viewport width; everything above the viewport is browser toolbar.
fn to_crop(window: Rect, [x, y, width, height]: [f64; 4], iw: f64, ih: f64) -> Rect {
    let zoom = window.width / iw;
    let top = window.height - ih * zoom;
    Rect {
        x: x * zoom,
        y: top + y * zoom,
        width: width * zoom,
        height: height * zoom,
    }
}

/// Runs JavaScript in the active tab of the browser window `w` and returns its result as text.
/// The window is found by its bounds, since the browser's own window ids are not CGWindowIDs.
pub fn run_js(w: &WindowInfo, code: &str) -> Result<String, Error> {
    let b = w.bounds;
    let app = w.app_name.replace('"', "");
    // The app name goes into the source: AppleScript resolves `execute` only for a named app.
    let script = format!(
        r#"on run argv
  tell application "{app}"
    repeat with w in windows
      if (bounds of w) = {{{x}, {y}, {r}, {b}}} then return execute active tab of w javascript (item 1 of argv)
    end repeat
    error "no {app} window at that position"
  end tell
end run"#,
        x = b.x as i64,
        y = b.y as i64,
        r = (b.x + b.width) as i64,
        b = (b.y + b.height) as i64,
    );
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script, code])
        .output()
        .map_err(|e| Error::Platform(format!("osascript: {e}")))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(Error::Platform(if err.ends_with("(-1743)") {
        format!(
            "Pinpane may not control {app}. Allow it in System Settings → Privacy & Security → \
             Automation → Pinpane → {app}"
        )
    } else if err.ends_with("(12)") {
        format!(
            "{app} does not allow JavaScript from Apple Events. Turn it on in {app}: \
             View → Developer → Allow JavaScript from Apple Events"
        )
    } else {
        // "214:256: execution error: <message> (-2700)" → "<message> (-2700)"
        err.split_once("execution error: ")
            .map_or(err.clone(), |(_, m)| m.to_string())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_rect_becomes_crop_below_toolbar() {
        // E11 window: 500×375 points, 87-point toolbar.
        let window = Rect {
            x: 320.0,
            y: 361.0,
            width: 500.0,
            height: 375.0,
        };
        let r = to_crop(window, [0.0, 10.0, 500.0, 281.0], 500.0, 288.0);
        assert_eq!((r.x, r.y, r.width, r.height), (0.0, 97.0, 500.0, 281.0));
        // Page zoomed to 50%: twice the CSS pixels, same points.
        let r = to_crop(window, [0.0, 20.0, 1000.0, 562.0], 1000.0, 576.0);
        assert_eq!((r.x, r.y, r.width, r.height), (0.0, 97.0, 500.0, 281.0));
    }

    #[test]
    fn state_parses_and_formats_time() {
        let page = r#"{"rect":[0,0,500,281],"iw":500,"ih":288,"paused":true,"muted":false,"time":3725.4,"duration":null,"blocked":false}"#;
        let s: State = serde_json::from_str(page).unwrap();
        assert_eq!(s.clock(), "1:02:05");
        let s = State {
            duration: Some(296.0),
            time: 83.9,
            ..s
        };
        assert_eq!(s.clock(), "1:23 / 4:56");
    }
}
