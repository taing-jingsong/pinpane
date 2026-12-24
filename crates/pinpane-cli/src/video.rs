//! `open --video`: ask a Chromium browser, through Apple Events JavaScript, where the video sits
//! in its window (spike E11), turn that into a crop, and drive its media bar.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use pinpane_core::macos::overlay::MediaButton;
use pinpane_core::{Error, Rect, WindowInfo};

/// Runs `MARK` (sets or checks the page's mark, see [`state`]; "away" when it's not there), picks
/// the largest visible `<video>` in the viewport, runs `ACTION` on it (`v`; may set `b`), and
/// returns "none", "drm", or [`State`] as JSON. Rect values are CSS pixels.
const SCRIPT: &str = r#"(() => {
  MARK;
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
///
/// The page carries a mark, `mark`, so a tab switch can be noticed: with `claim` the page gets
/// it; without, `None` when the active tab doesn't have it (another tab is in front, or the page
/// was left), and `action` doesn't run.
pub fn state(
    bridge: &mut Bridge,
    w: &WindowInfo,
    mark: &str,
    claim: bool,
    action: &str,
) -> Result<Option<State>, Error> {
    if !crate::CHROMIUM.contains(&w.app_name.as_str()) {
        return Err(Error::Platform(format!(
            "--video works with Chromium browsers ({}); {} is not one",
            crate::CHROMIUM.join(", "),
            w.app_name
        )));
    }
    let mark = match claim {
        true => format!("window.__pinpane = '{mark}'"),
        false => format!("if (window.__pinpane !== '{mark}') return 'away'"),
    };
    let script = SCRIPT.replace("MARK", &mark).replace("ACTION", action);
    match bridge.run_js(w, &script)?.as_str() {
        "away" => Ok(None),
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
            .map(Some)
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

/// JavaScript for Automation run by one long-lived `osascript`: reads one request per line
/// (`{"app","x","y","w","h","code"}`), runs `code` in the active tab of the app's window with those
/// bounds, and answers one line: `{"ok": result}` or `{"err": message, "num": error number}`.
const BRIDGE: &str = r#"ObjC.import('Foundation');
function run() {
  const input = $.NSFileHandle.fileHandleWithStandardInput;
  const out = $.NSFileHandle.fileHandleWithStandardOutput;
  let buf = '';
  for (;;) {
    const data = input.availableData;
    if (data.length == 0) return;
    buf += $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding).js;
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, i); buf = buf.slice(i + 1);
      let reply;
      try {
        const q = JSON.parse(line);
        const w = Application(q.app).windows().find(w => {
          const b = w.bounds();
          return b.x == q.x && b.y == q.y && b.width == q.w && b.height == q.h;
        });
        if (!w) throw new Error('no ' + q.app + ' window at that position');
        const r = w.activeTab.execute({javascript: q.code});
        reply = {ok: r == null ? '' : String(r)};
      } catch (e) {
        reply = {err: String(e.message || e), num: e.errorNumber || 0};
      }
      out.writeData($(JSON.stringify(reply) + '\n').dataUsingEncoding($.NSUTF8StringEncoding));
    }
  }
}"#;

/// Runs JavaScript in browser tabs through one `osascript` process, started on first use and
/// again after it dies, so each call costs an Apple Event instead of a process launch.
#[derive(Default)]
pub struct Bridge(Option<(Child, ChildStdin, BufReader<ChildStdout>)>);

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Some((child, ..)) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(serde::Deserialize)]
struct Reply {
    ok: Option<String>,
    #[serde(default)]
    err: String,
    #[serde(default)]
    num: i64,
}

impl Bridge {
    /// Runs `code` in the active tab of the browser window `w` and returns its result as text.
    /// The window is found by its bounds, since the browser's own window ids are not CGWindowIDs.
    pub fn run_js(&mut self, w: &WindowInfo, code: &str) -> Result<String, Error> {
        let b = w.bounds;
        let mut line = serde_json::json!({
            "app": w.app_name,
            "x": b.x as i64,
            "y": b.y as i64,
            "w": b.width as i64,
            "h": b.height as i64,
            "code": code,
        })
        .to_string();
        line.push('\n');
        let reply = self
            .exchange(&line)
            .inspect_err(|_| *self = Bridge::default())?;
        let reply: Reply = serde_json::from_str(&reply)
            .map_err(|e| Error::Platform(format!("osascript answered {reply:?} ({e})")))?;
        let app = &w.app_name;
        // Number or text: AppleScript and JavaScript for Automation may number them differently.
        let denied = reply.num == -1743 || reply.err.contains("Not authorized");
        let js_off = reply.num == 12 || reply.err.contains("turned off");
        match (reply.ok, reply.num) {
            (Some(ok), _) => Ok(ok),
            _ if denied => Err(Error::Platform(format!(
                "Pinpane may not control {app}. Allow it in System Settings → Privacy & Security \
                 → Automation → Pinpane → {app}"
            ))),
            _ if js_off => Err(Error::Platform(format!(
                "{app} does not allow JavaScript from Apple Events. Turn it on in {app}: \
                 View → Developer → Allow JavaScript from Apple Events"
            ))),
            (None, num) => Err(Error::Platform(format!("{} ({num})", reply.err))),
        }
    }

    /// Sends one request line and reads the answer line, starting `osascript` if needed.
    fn exchange(&mut self, line: &str) -> Result<String, Error> {
        let fail = |e: std::io::Error| Error::Platform(format!("osascript: {e}"));
        if self.0.is_none() {
            let mut child = Command::new("/usr/bin/osascript")
                .args(["-l", "JavaScript", "-e", BRIDGE])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(fail)?;
            let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
            let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
                unreachable!("both are piped")
            };
            self.0 = Some((child, stdin, BufReader::new(stdout)));
        }
        let (_, stdin, stdout) = self.0.as_mut().expect("started above");
        stdin.write_all(line.as_bytes()).map_err(fail)?;
        let mut reply = String::new();
        if stdout.read_line(&mut reply).map_err(fail)? == 0 {
            return Err(Error::Platform("osascript quit unexpectedly".into()));
        }
        Ok(reply)
    }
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
