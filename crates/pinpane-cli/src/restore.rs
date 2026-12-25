//! Session restore (F19): the floating windows open when Pinpane stops, in `sessions.json` next
//! to the config file, reopened at the next start when the config says `restore = true`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use pinpane_core::{Rect, WindowId, WindowInfo};
use serde::{Deserialize, Serialize};

/// One floating window, found again by its source's app and title (window IDs change).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub app: String,
    pub title: String,
    /// The floating window's frame, in screen points (AppKit's, origin bottom-left).
    pub frame: Rect,
    pub opacity: f64,
    pub click_through: bool,
    pub crop: Option<Rect>,
    pub bubble: bool,
    #[serde(default)]
    pub fade: bool,
    /// A screen region (F26), reopened as is instead of looking for a window.
    #[serde(default)]
    pub region: Option<Rect>,
}

pub fn path() -> PathBuf {
    crate::config::path().with_file_name("sessions.json")
}

/// The saved list; empty when there is none or it can't be read.
pub fn load() -> Vec<Saved> {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// What `sessions.json` should hold, by session id: the `open` windows, ones kept in `saved`
/// whose source closed (`gone`) unless floated again under a new session, and `pending` restores.
pub fn merge(
    saved: &mut BTreeMap<u32, Saved>,
    open: Vec<(u32, Saved)>,
    gone: &BTreeSet<u32>,
    pending: &[Saved],
) -> Vec<Saved> {
    saved.retain(|id, w| {
        open.iter().any(|(o, _)| o == id)
            || gone.contains(id)
                && !open
                    .iter()
                    .any(|(_, o)| o.app == w.app && o.title == w.title)
    });
    saved.extend(open);
    saved.values().chain(pending).cloned().collect()
}

pub fn save(list: &[Saved]) -> std::io::Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Written aside, then moved: a crash mid-write leaves the old list.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(list).expect("plain data serializes"),
    )?;
    std::fs::rename(tmp, path)
}

/// The window `saved` showed: same app and title, or else the app's only window. Skips `taken`
/// (already floated).
pub fn find(saved: &Saved, windows: &[WindowInfo], taken: &[WindowId]) -> Option<WindowId> {
    let free: Vec<&WindowInfo> = windows
        .iter()
        .filter(|w| w.app_name == saved.app && !taken.contains(&w.id))
        .collect();
    free.iter()
        .find(|w| w.title == saved.title)
        .or(match free.as_slice() {
            [only] => Some(only),
            _ => None,
        })
        .map(|w| w.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, app: &str, title: &str) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            title: title.into(),
            app_name: app.into(),
            process_id: 1,
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
        }
    }

    #[test]
    fn finds_by_app_and_title() {
        let saved = Saved {
            app: "Code".into(),
            title: "README.md".into(),
            frame: Rect {
                x: 0.0,
                y: 0.0,
                width: 480.0,
                height: 300.0,
            },
            opacity: 1.0,
            click_through: false,
            crop: None,
            bubble: false,
            fade: true,
            region: None,
        };
        let two = [window(1, "Code", "main.rs"), window(2, "Code", "README.md")];
        assert_eq!(find(&saved, &two, &[]), Some(WindowId(2)));
        assert_eq!(find(&saved, &two, &[WindowId(2)]), Some(WindowId(1))); // the only free one
        let renamed = [window(1, "Code", "x"), window(3, "Code", "y")];
        assert_eq!(find(&saved, &renamed, &[]), None); // which one? don't guess
        assert_eq!(
            find(&saved, &[window(4, "Code", "other")], &[]),
            Some(WindowId(4))
        );
        assert_eq!(find(&saved, &[window(5, "Safari", "README.md")], &[]), None);
        let json = serde_json::to_string(std::slice::from_ref(&saved)).unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<Saved>>(&json).unwrap(),
            std::slice::from_ref(&saved)
        );

        // merge: 1 open, 2 source gone, 3 closed by the user, 4 gone but floated again as 5.
        let named = |title: &str| Saved {
            title: title.into(),
            ..saved.clone()
        };
        let mut kept = BTreeMap::from([
            (1, named("a")),
            (2, named("b")),
            (3, named("c")),
            (4, named("d")),
        ]);
        let open = vec![(1, named("a")), (5, named("d"))];
        let list = merge(&mut kept, open, &BTreeSet::from([2, 4]), &[named("p")]);
        let titles: Vec<&str> = list.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["a", "b", "d", "p"]);
        assert_eq!(kept.keys().copied().collect::<Vec<_>>(), [1, 2, 5]);
    }
}
