//! The open windows and tabs (~/.local/state/inkdown/session.ini), reopened at the next start.
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::{Mode, WINDOWS, Window};

/// One window: its file tabs in order, and which one is selected.
#[derive(Debug, PartialEq)]
pub struct Saved {
    pub tabs: Vec<(PathBuf, Mode)>,
    pub selected: usize,
}

thread_local! {
    /// Set while Quit closes every window, so the last one doesn't save itself alone.
    static QUITTING: Cell<bool> = const { Cell::new(false) };
}

fn path() -> PathBuf {
    // What glib::user_state_dir() does; that binding needs glib's v2_72 feature.
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    state.unwrap_or_else(|| glib::home_dir().join(".local/state")).join("inkdown").join("session.ini")
}

/// Where `selected` lands among the `kept` indices: itself, or the next kept one (else the last).
fn reselect(kept: &[usize], selected: usize) -> usize {
    kept.iter().filter(|&&i| i < selected).count().min(kept.len().saturating_sub(1))
}

fn serialize(windows: &[Saved]) -> glib::KeyFile {
    let kf = glib::KeyFile::new();
    for (w, saved) in windows.iter().enumerate() {
        let group = format!("window {w}");
        kf.set_integer(&group, "selected", saved.selected as i32);
        // shortcut: a non-UTF-8 path is dropped (KeyFile is UTF-8); store bytes if anyone hits it.
        for (t, (file, mode)) in saved.tabs.iter().filter_map(|(p, m)| Some((p.to_str()?, m))).enumerate() {
            kf.set_string(&group, &format!("tab {t}"), file);
            kf.set_string(&group, &format!("mode {t}"), mode.name());
        }
    }
    kf
}

/// The saved windows, keeping only the files `exists` accepts; windows left empty are dropped.
fn parse(kf: &glib::KeyFile, exists: impl Fn(&Path) -> bool) -> Vec<Saved> {
    let mut windows = Vec::new();
    for group in kf.groups().iter() {
        let group = group.as_str();
        let (mut kept, mut tabs) = (Vec::new(), Vec::new());
        for t in 0.. {
            let Ok(file) = kf.string(group, &format!("tab {t}")) else { break };
            let file = PathBuf::from(file.as_str());
            if exists(&file) {
                let mode = kf.string(group, &format!("mode {t}")).ok().and_then(|m| Mode::from_name(&m));
                kept.push(t);
                tabs.push((file, mode.unwrap_or_default()));
            }
        }
        if !tabs.is_empty() {
            let selected = kf.integer(group, "selected").unwrap_or(0).max(0) as usize;
            windows.push(Saved { selected: reselect(&kept, selected), tabs });
        }
    }
    windows
}

fn snapshot(win: &Window) -> Saved {
    let selected = win.tab_view.selected_page().map_or(0, |p| win.tab_view.page_position(&p) as usize);
    let (mut kept, mut tabs) = (Vec::new(), Vec::new());
    for (i, tab) in win.tabs().iter().enumerate() {
        if let Some(path) = tab.file.borrow().as_ref().and_then(|f| f.path()) {
            kept.push(i);
            tabs.push((path, tab.mode.get()));
        }
    }
    Saved { selected: reselect(&kept, selected), tabs }
}

fn save() {
    let windows: Vec<Saved> =
        WINDOWS.with_borrow(|ws| ws.iter().map(|w| snapshot(w)).filter(|s| !s.tabs.is_empty()).collect());
    let path = path();
    let written = std::fs::create_dir_all(path.parent().expect("has a parent"))
        .map_err(|e| e.to_string())
        .and_then(|_| serialize(&windows).save_to_file(&path).map_err(|e| e.to_string()));
    if let Err(e) = written {
        eprintln!("inkdown: couldn't save the session: {e}");
    }
}

/// A window is closing (its tabs not yet released): the last one to close is the session.
pub fn window_closing() {
    if !QUITTING.get() && WINDOWS.with_borrow(|w| w.len()) == 1 {
        save();
    }
}

/// Ctrl+Q: save every window, then close them (each tab saves its last edits as it closes).
pub fn quit(app: &adw::Application) {
    save();
    QUITTING.set(true);
    app.windows().iter().for_each(|w| w.close());
    // A window that kept unsaved edits stays open; closing it later saves the session again.
    QUITTING.set(false);
}

/// Reopen the saved windows; false when there was nothing to reopen.
pub fn restore(app: &adw::Application, blocks: bool) -> bool {
    let kf = glib::KeyFile::new();
    if kf.load_from_file(path(), glib::KeyFileFlags::NONE).is_err() {
        return false;
    }
    let windows = parse(&kf, Path::exists);
    for saved in &windows {
        let win: Rc<Window> = Window::new(app, blocks);
        for (file, mode) in &saved.tabs {
            let tab = win.add_tab();
            // Read from disk like any open, so the tab shows the file as it is now.
            tab.open(gio::File::for_path(file));
            tab.set_mode(*mode);
        }
        win.tab_view.set_selected_page(&win.tab_view.nth_page(saved.selected as i32));
        // Syncs the header's view switch even when the selection didn't change.
        win.tab_switched();
        win.window.present();
    }
    !windows.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_skips_missing_files() {
        let windows = vec![
            Saved {
                tabs: vec![
                    (PathBuf::from("/tmp/a b/notes; v2.md"), Mode::Split),
                    (PathBuf::from("/tmp/été/日本語.md"), Mode::Text),
                    (PathBuf::from("/tmp/ leading\\back.md"), Mode::Rich),
                ],
                selected: 1,
            },
            Saved { tabs: vec![(PathBuf::from("/tmp/x.md"), Mode::Text)], selected: 0 },
        ];
        let kf = glib::KeyFile::new();
        kf.load_from_data(&serialize(&windows).to_data(), glib::KeyFileFlags::NONE).unwrap();
        assert_eq!(parse(&kf, |_| true), windows);

        // The selected tab is gone: the next one takes its place; an emptied window is dropped.
        let parsed = parse(&kf, |p| !p.ends_with("日本語.md") && !p.ends_with("x.md"));
        assert_eq!(
            parsed,
            vec![Saved {
                tabs: vec![
                    (PathBuf::from("/tmp/a b/notes; v2.md"), Mode::Split),
                    (PathBuf::from("/tmp/ leading\\back.md"), Mode::Rich),
                ],
                selected: 1,
            }]
        );
        // The last tab, selected, is gone: the selection falls back to the new last.
        assert_eq!(reselect(&[0, 1], 2), 1);
        assert_eq!(reselect(&[], 0), 0);
    }
}
