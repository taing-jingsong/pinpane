//! Session restore (F19): the floating windows open when Pinpane stops, in `sessions.json` next
//! to the config file, reopened at the next start when the config says `restore = true`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use pinpane_core::{Display, Error, Rect, WindowId, WindowInfo};
use serde::{Deserialize, Serialize};

/// One floating window, found again by its source's app and title (window IDs change).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub app: String,
    /// Preferred over `app` when both sides have one. Missing in lists from before v0.11.
    #[serde(default)]
    pub bundle_id: Option<String>,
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
    /// The display `region` was on, as it was then. Missing in lists from before v0.11.
    #[serde(default)]
    pub display: Option<Display>,
}

pub fn path() -> PathBuf {
    crate::config::path().with_file_name("sessions.json")
}

/// `sessions.json`, and whether it may be written.
pub struct Store {
    path: PathBuf,
    /// Off when the file holds something that could be neither read nor backed up.
    writable: bool,
    /// What the file holds now, once known: an unchanged list isn't written again.
    written: Option<Vec<Saved>>,
}

/// What `Store::open` found.
pub struct Start {
    pub store: Store,
    /// Saved windows that aren't open: `merge` keeps them in the file.
    pub pending: Vec<Saved>,
    /// Whether to reopen `pending` now, or only keep it for the next start.
    pub reopen: bool,
    /// For the log.
    pub problems: Vec<String>,
}

impl Store {
    /// Reads the file at startup. `restore` is the config's setting, or why the config is invalid:
    /// then nobody knows whether the list is wanted, so it is kept.
    pub fn open(path: PathBuf, restore: Result<bool, Error>) -> Start {
        let mut problems = vec![];
        let (list, writable) = match read(&path) {
            Ok(list) => (list, true),
            Err(Unreadable::BackedUp(what)) => {
                problems.push(what);
                (vec![], true)
            }
            Err(Unreadable::Kept(what)) => {
                problems.push(format!(
                    "{what}; floating windows are not saved until Pinpane restarts"
                ));
                (vec![], false)
            }
        };
        let pending = match restore {
            Ok(false) => vec![],
            _ => list,
        };
        if let Err(e) = &restore {
            problems.push(format!(
                "{e}; not restoring, {} saved windows kept for the next start",
                pending.len()
            ));
        }
        Start {
            store: Store {
                path,
                writable,
                written: None,
            },
            reopen: matches!(restore, Ok(true)) && !pending.is_empty(),
            pending,
            problems,
        }
    }

    /// Writes `list` if it changed and the file may be written.
    pub fn save(&mut self, list: Vec<Saved>) -> io::Result<()> {
        if !self.writable || self.written.as_ref() == Some(&list) {
            return Ok(());
        }
        write(&self.path, &list)?;
        self.written = Some(list);
        Ok(())
    }
}

/// Why the file gave no list. Says no window titles: it goes to the log.
enum Unreadable {
    /// Broken, but a copy is safe.
    BackedUp(String),
    /// Must not be overwritten.
    Kept(String),
}

/// The saved list; empty when there is no file.
fn read(path: &Path) -> Result<Vec<Saved>, Unreadable> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => {
            return Err(Unreadable::Kept(format!(
                "cannot read {}: {e}",
                path.display()
            )));
        }
    };
    serde_json::from_slice(&bytes).map_err(|e| {
        // Not `e` itself: it can quote the file.
        let what = format!("{} is broken at line {}", path.display(), e.line());
        match back_up(path) {
            Ok(to) => Unreadable::BackedUp(format!("{what}; copied to {}", to.display())),
            Err(e) => Unreadable::Kept(format!("{what} and cannot be backed up: {e}")),
        }
    })
}

/// Keeps the file's content under the first free name, `sessions.json.bak1`, `.bak2`…
fn back_up(path: &Path) -> io::Result<PathBuf> {
    for n in 1.. {
        let to = path.with_extension(format!("json.bak{n}"));
        // A hard link never replaces an existing file, and `write` puts a new file at `path`, so
        // the old content stays here.
        match std::fs::hard_link(path, &to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            done => return done.map(|()| to),
        }
    }
    unreachable!("some name is free")
}

/// What `sessions.json` should hold, by session id: the `open` windows, ones kept in `saved`
/// whose source closed (`gone`) unless floated again under a new session, and `pending` restores
/// unless the same view is listed already (the user floated it by hand).
/// shortcut: of two pending windows with the same app, title and crop, the second is left out while
/// only the first is open; count them if that ever loses one.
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
    let same_view = |a: &Saved, b: &Saved| {
        let same_display = match (&a.display, &b.display) {
            (Some(a), Some(b)) => a.uuid == b.uuid,
            _ => true,
        };
        a.app == b.app
            && a.title == b.title
            && a.crop == b.crop
            && a.region == b.region
            && same_display
    };
    let pending = pending
        .iter()
        .filter(|p| !saved.values().any(|s| same_view(s, p)));
    saved.values().chain(pending).cloned().collect()
}

fn write(path: &Path, list: &[Saved]) -> io::Result<()> {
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

/// Why `find` or `find_region` found nothing.
#[derive(Debug, PartialEq)]
pub enum NotFound {
    /// The app has no windows.
    Missing,
    /// It has windows, and none is surely the saved one. Or the region's display isn't there.
    Unclear,
}

fn same_app(saved: &Saved, w: &WindowInfo) -> bool {
    match (&saved.bundle_id, &w.bundle_id) {
        (Some(a), Some(b)) => a == b,
        _ => saved.app == w.app_name,
    }
}

/// Whether a window with the saved app and title is open.
pub fn has_title(saved: &Saved, windows: &[WindowInfo]) -> bool {
    windows
        .iter()
        .any(|w| same_app(saved, w) && w.title == saved.title)
}

/// The window `saved` showed: the one with its app and title. If no title matches, the app's only
/// window: a guess, since titles change often. Skips a view in `taken` (window and crop, already
/// floated).
pub fn find(
    saved: &Saved,
    windows: &[WindowInfo],
    taken: &[(WindowId, Option<Rect>)],
) -> Result<WindowId, NotFound> {
    let all: Vec<&WindowInfo> = windows.iter().filter(|w| same_app(saved, w)).collect();
    if all.is_empty() {
        return Err(NotFound::Missing);
    }
    let titled: Vec<&WindowInfo> = all
        .iter()
        .copied()
        .filter(|w| w.title == saved.title)
        .collect();
    let candidates = if titled.is_empty() { all } else { titled };
    match candidates.as_slice() {
        [only] if !taken.contains(&(only.id, saved.crop)) => Ok(only.id),
        _ => Err(NotFound::Unclear),
    }
}

/// Where the saved `region` is now: moved along with its display `then`. Unclear if that display
/// isn't connected or the region no longer fits on it. Without `then` (saved before v0.11),
/// `region` as it is.
pub fn find_region(
    region: Rect,
    then: Option<&Display>,
    displays: &[Display],
) -> Result<Rect, NotFound> {
    let Some(then) = then else {
        return Ok(region);
    };
    let mut same = displays.iter().filter(|d| d.uuid == then.uuid);
    let (Some(now), None) = (same.next(), same.next()) else {
        return Err(NotFound::Unclear);
    };
    let (now, then) = (now.bounds, then.bounds);
    let r = Rect {
        x: region.x + (now.x - then.x),
        y: region.y + (now.y - then.y),
        ..region
    };
    let fits = r.x >= now.x
        && r.y >= now.y
        && r.x + r.width <= now.x + now.width
        && r.y + r.height <= now.y + now.height;
    fits.then_some(r).ok_or(NotFound::Unclear)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, app: &str, title: &str) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            title: title.into(),
            app_name: app.into(),
            bundle_id: None,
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
            bundle_id: None,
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
            display: None,
        };
        let two = [window(1, "Code", "main.rs"), window(2, "Code", "README.md")];
        assert_eq!(find(&saved, &two, &[]), Ok(WindowId(2)));
        // Floated already: main.rs is not a stand-in for it.
        let taken = [(WindowId(2), None)];
        assert_eq!(find(&saved, &two, &taken), Err(NotFound::Unclear));
        let renamed = [window(1, "Code", "x"), window(3, "Code", "y")];
        assert_eq!(find(&saved, &renamed, &[]), Err(NotFound::Unclear)); // don't guess
        let one = [window(2, "Code", "README.md")];
        assert_eq!(
            find(&saved, &one, &taken),
            Err(NotFound::Unclear) // floated already, not missing
        );
        assert_eq!(
            find(&saved, &[window(4, "Code", "other")], &[]),
            Ok(WindowId(4))
        );
        assert_eq!(
            find(&saved, &[window(5, "Safari", "README.md")], &[]),
            Err(NotFound::Missing)
        );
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

    fn saved(title: &str) -> Saved {
        let r = Rect {
            x: 0.0,
            y: 0.0,
            width: 480.0,
            height: 300.0,
        };
        Saved {
            app: "Code".into(),
            bundle_id: None,
            title: title.into(),
            frame: r,
            opacity: 1.0,
            click_through: false,
            crop: None,
            bubble: false,
            fade: false,
            region: None,
            display: None,
        }
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn two_crops_come_back_to_one_window() {
        let windows = [window(1, "Code", "a"), window(2, "Code", "b")];
        let crop = |x| Saved {
            crop: Some(rect(x, 0.0, 50.0, 50.0)),
            ..saved("a")
        };
        let taken = [(WindowId(1), crop(0.0).crop)];
        assert_eq!(find(&crop(50.0), &windows, &taken), Ok(WindowId(1)));
        assert_eq!(
            find(&crop(0.0), &windows, &taken),
            Err(NotFound::Unclear) // the same view
        );
    }

    #[test]
    fn windows_with_one_title_are_unclear() {
        let windows = [window(1, "Code", "a"), window(2, "Code", "a")];
        assert_eq!(find(&saved("a"), &windows, &[]), Err(NotFound::Unclear));
        // Not told apart by one being floated either.
        let taken = [(WindowId(1), None)];
        assert_eq!(find(&saved("a"), &windows, &taken), Err(NotFound::Unclear));
    }

    #[test]
    fn prefers_the_bundle_id() {
        let id = |id: &str| Some(id.to_string());
        let old = saved("a");
        let new = Saved {
            bundle_id: id("com.code"),
            ..saved("a")
        };
        let w = |bundle_id, app| WindowInfo {
            bundle_id,
            ..window(1, app, "a")
        };
        let renamed = [w(id("com.code"), "Code 2")];
        assert_eq!(find(&new, &renamed, &[]), Ok(WindowId(1)));
        assert_eq!(find(&old, &renamed, &[]), Err(NotFound::Missing));
        let other = [w(id("com.other"), "Code")];
        assert_eq!(find(&new, &other, &[]), Err(NotFound::Missing));
        assert!(!has_title(&new, &other));
        assert_eq!(find(&old, &other, &[]), Ok(WindowId(1)));
        assert_eq!(find(&new, &[w(None, "Code")], &[]), Ok(WindowId(1)));
    }

    #[test]
    fn regions_follow_their_display() {
        let display = |uuid: &str, x, y, width, height| Display {
            uuid: uuid.into(),
            bounds: rect(x, y, width, height),
        };
        let main = display("main", 0.0, 0.0, 1800.0, 1169.0);
        let then = display("side", 1800.0, 0.0, 1920.0, 1080.0);
        let r = rect(1900.0, 100.0, 400.0, 300.0);
        let find = |now: &[Display]| find_region(r, Some(&then), now);

        assert_eq!(find(&[main.clone(), then.clone()]), Ok(r));
        // Moved to the left of and above the main display.
        let moved = display("side", -1920.0, -1080.0, 1920.0, 1080.0);
        let at = rect(-1820.0, -980.0, 400.0, 300.0);
        assert_eq!(find(&[main.clone(), moved]), Ok(at));
        // Swapped: the main display is now where the side one was.
        let swapped = [
            display("side", 0.0, 0.0, 1920.0, 1080.0),
            display("main", 1920.0, 0.0, 1800.0, 1169.0),
        ];
        assert_eq!(find(&swapped), Ok(rect(100.0, 100.0, 400.0, 300.0)));
        // Unplugged, with another display in its place.
        let other = display("other", 1800.0, 0.0, 1920.0, 1080.0);
        assert_eq!(find(&[main.clone(), other]), Err(NotFound::Unclear));
        assert_eq!(find(&[]), Err(NotFound::Unclear));
        // Too small now.
        let small = display("side", 1800.0, 0.0, 480.0, 270.0);
        assert_eq!(find(&[main.clone(), small]), Err(NotFound::Unclear));
        // Can't be told apart.
        assert_eq!(find(&[then.clone(), then.clone()]), Err(NotFound::Unclear));
        // Saved by an older version.
        assert_eq!(find_region(r, None, &[main]), Ok(r));
    }

    #[test]
    fn reads_lists_from_before_v0_11() {
        let json = r#"[{"app": "Screen region", "title": "t", "opacity": 1.0, "click_through": false,
            "frame": {"x": 0, "y": 0, "width": 50, "height": 50}, "crop": null, "bubble": false,
            "region": {"x": 9, "y": 9, "width": 50, "height": 50}}]"#;
        let list: Vec<Saved> = serde_json::from_str(json).unwrap();
        assert_eq!((&list[0].bundle_id, &list[0].display), (&None, &None));
        // Floated again by hand, it has a display and replaces the old entry.
        let new = Saved {
            display: Some(Display {
                uuid: "main".into(),
                bounds: rect(0.0, 0.0, 1800.0, 1169.0),
            }),
            ..list[0].clone()
        };
        let open = vec![(1, new.clone())];
        let merged = merge(&mut BTreeMap::new(), open, &BTreeSet::new(), &list);
        assert_eq!(merged, [new]);
    }

    #[test]
    fn merge_lists_a_pending_window_once() {
        let pending = [saved("a"), saved("b")];
        let mut kept = BTreeMap::new();
        for _ in 0..3 {
            // "a" was floated by hand; "b" still waits.
            let open = vec![(1, saved("a"))];
            let list = merge(&mut kept, open, &BTreeSet::new(), &pending);
            assert_eq!(list, [saved("a"), saved("b")]);
        }
        // Another crop of the same window is another view.
        let crop = Saved {
            crop: Some(saved("a").frame),
            ..saved("a")
        };
        let list = merge(
            &mut kept,
            vec![(1, crop.clone())],
            &BTreeSet::new(),
            &pending,
        );
        assert_eq!(list, [crop, saved("a"), saved("b")]);
    }

    /// An empty folder of its own, removed at the end.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("pinpane-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            Dir(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join("sessions.json")
        }
        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join(name)).unwrap()
        }
        fn lock(&self, on: bool) {
            use std::os::unix::fs::PermissionsExt;
            let mode = if on { 0o500 } else { 0o700 };
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            self.lock(false);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn bad_config() -> Result<bool, Error> {
        Err(Error::Platform("config.toml: line 1".into()))
    }

    #[test]
    fn opens_missing_and_valid_files() {
        let dir = Dir::new("valid");
        let start = Store::open(dir.file(), Ok(true));
        assert!(start.pending.is_empty() && !start.reopen && start.problems.is_empty());

        write(&dir.file(), &[saved("a")]).unwrap();
        let start = Store::open(dir.file(), Ok(true));
        assert_eq!(start.pending, [saved("a")]);
        assert!(start.reopen);

        // Restore off: the file follows the windows open now.
        let mut start = Store::open(dir.file(), Ok(false));
        assert!(start.pending.is_empty() && !start.reopen);
        start.store.save(vec![]).unwrap();
        assert_eq!(read(&dir.file()).ok().unwrap(), []);
    }

    #[test]
    fn invalid_config_keeps_the_list() {
        let dir = Dir::new("config");
        write(&dir.file(), &[saved("old")]).unwrap();
        let mut start = Store::open(dir.file(), bad_config());
        assert!(!start.reopen);
        assert_eq!(start.problems.len(), 1);
        // The user fixes the config and floats a window, without a restart.
        let open = vec![(1, saved("new"))];
        let list = merge(&mut BTreeMap::new(), open, &BTreeSet::new(), &start.pending);
        start.store.save(list).unwrap();
        let next = Store::open(dir.file(), Ok(true));
        assert_eq!(next.pending, [saved("new"), saved("old")]);
    }

    #[test]
    fn broken_file_is_backed_up_once_per_name() {
        let dir = Dir::new("broken");
        std::fs::write(dir.0.join("sessions.json.bak1"), "older").unwrap();
        std::fs::write(dir.file(), r#"[{"app": "Secret title"#).unwrap();
        let mut start = Store::open(dir.file(), Ok(true));
        assert!(start.pending.is_empty());
        assert!(start.problems[0].contains("bak2") && !start.problems[0].contains("Secret"));
        start.store.save(vec![saved("new")]).unwrap();
        assert_eq!(dir.read("sessions.json.bak1"), "older");
        assert_eq!(dir.read("sessions.json.bak2"), r#"[{"app": "Secret title"#);
        assert_eq!(read(&dir.file()).ok().unwrap(), [saved("new")]);
    }

    #[test]
    fn never_writes_over_what_it_could_not_back_up() {
        let dir = Dir::new("locked");
        std::fs::write(dir.file(), "broken").unwrap();
        dir.lock(true); // no new files: the backup fails
        let mut start = Store::open(dir.file(), Ok(true));
        dir.lock(false); // writing would work again
        for title in ["new", "newer"] {
            start.store.save(vec![saved(title)]).unwrap();
        }
        assert_eq!(dir.read("sessions.json"), "broken");
        assert_eq!(start.problems.len(), 1);

        // Unreadable: a folder in the file's place.
        let dir = Dir::new("unreadable");
        std::fs::create_dir(dir.file()).unwrap();
        let start = Store::open(dir.file(), Ok(true));
        assert!(!start.store.writable && start.problems.len() == 1);
    }

    #[test]
    fn save_retries_after_a_failed_write() {
        let dir = Dir::new("retry");
        let mut store = Store::open(dir.file(), Ok(true)).store;
        dir.lock(true);
        assert!(store.save(vec![saved("a")]).is_err());
        dir.lock(false);
        store.save(vec![saved("a")]).unwrap();
        assert_eq!(read(&dir.file()).ok().unwrap(), [saved("a")]);
    }
}
