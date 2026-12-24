//! `open --video`: ask a Chromium browser, through Apple Events JavaScript, where the video sits
//! in its window (spike E11), and turn that into a crop.

use pinpane_core::{Error, Rect, WindowInfo};

/// Largest visible `<video>` in the viewport: "none", "drm", or "x,y,w,h,innerWidth,innerHeight"
/// in CSS pixels.
const FIND_VIDEO: &str = r#"(() => {
  let best = null, area = 0;
  for (const v of document.querySelectorAll('video')) {
    const r = v.getBoundingClientRect();
    const x = Math.max(r.left, 0), y = Math.max(r.top, 0);
    const w = Math.min(r.right, innerWidth) - x, h = Math.min(r.bottom, innerHeight) - y;
    if (w > 0 && h > 0 && w * h > area) { area = w * h; best = [v, x, y, w, h]; }
  }
  if (!best) return 'none';
  if (best[0].mediaKeys) return 'drm';
  return [best[1], best[2], best[3], best[4], innerWidth, innerHeight].join(',');
})()"#;

/// The crop that shows only the video in `w`, measured once.
/// shortcut: does not follow later scrolling or resizing; live follow comes with hover controls.
pub fn crop(w: &WindowInfo) -> Result<Rect, Error> {
    if !crate::CHROMIUM.contains(&w.app_name.as_str()) {
        return Err(Error::Platform(format!(
            "--video works with Chromium browsers ({}); {} is not one",
            crate::CHROMIUM.join(", "),
            w.app_name
        )));
    }
    let out = run_js(w, FIND_VIDEO)?;
    let n: Vec<f64> = out.split(',').filter_map(|v| v.parse().ok()).collect();
    match (out.as_str(), &n[..]) {
        ("drm", _) => Err(Error::Platform(
            "this video is copy-protected (DRM): macOS blanks it in captures, so it can't float"
                .into(),
        )),
        (_, &[x, y, width, height, iw, ih]) => Ok(to_crop(w.bounds, [x, y, width, height], iw, ih)),
        _ => Err(Error::Platform(format!(
            "no visible video in the active tab of {} (videos inside embedded players are not \
             seen yet)",
            w.app_name
        ))),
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
}
