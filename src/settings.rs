//! User settings (~/.config/inkdown/settings.ini) and the Preferences dialog.
use std::path::PathBuf;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::theme;

const GROUP: &str = "View";

pub struct Settings {
    /// Rich view built from separate blocks instead of one continuous text surface.
    /// Read once at startup, so only one renderer is ever loaded.
    pub blocks: bool,
    pub theme: String,
    /// The view a new tab opens in: "rich", "split" or "text".
    pub mode: String,
    /// Reopen the tabs from last time when Inkdown starts.
    pub restore_tabs: bool,
}

const MODES: [(&str, &str); 3] = [("rich", "Rich"), ("split", "Split"), ("text", "Text")];

fn path() -> PathBuf {
    glib::user_config_dir().join("inkdown").join("settings.ini")
}

pub fn load() -> Settings {
    let kf = glib::KeyFile::new();
    // A missing or unreadable file just means defaults.
    let _ = kf.load_from_file(path(), glib::KeyFileFlags::NONE);
    Settings {
        blocks: kf.string(GROUP, "layout").is_ok_and(|v| v == "blocks"),
        theme: kf.string(GROUP, "theme").map(String::from).unwrap_or_else(|_| "GitHub".into()),
        mode: kf.string(GROUP, "mode").map(String::from).unwrap_or_else(|_| "rich".into()),
        restore_tabs: kf.boolean(GROUP, "restore-tabs").unwrap_or(true),
    }
}

impl Settings {
    fn save(&self) -> Result<(), String> {
        let kf = glib::KeyFile::new();
        kf.set_string(GROUP, "layout", if self.blocks { "blocks" } else { "continuous" });
        kf.set_string(GROUP, "theme", &self.theme);
        kf.set_string(GROUP, "mode", &self.mode);
        kf.set_boolean(GROUP, "restore-tabs", self.restore_tabs);
        std::fs::create_dir_all(path().parent().expect("has a parent")).map_err(|e| e.to_string())?;
        kf.save_to_file(path()).map_err(|e| e.to_string())
    }
}

/// Show Preferences over `parent`. A theme change re-renders every window at once.
pub fn present(parent: &adw::ApplicationWindow) {
    let dialog = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::new();
    dialog.add(&page);
    let saved = |dialog: &adw::PreferencesDialog, change: &dyn Fn(&mut Settings)| {
        let mut s = load();
        change(&mut s);
        if let Err(e) = s.save() {
            dialog.add_toast(adw::Toast::new(&format!("Couldn't save settings: {e}")));
        }
    };

    let layout = adw::ComboRow::builder()
        .title("Layout")
        .subtitle("Continuous text selects and copies across the whole page. Applies after restarting Inkdown.")
        .model(&gtk::StringList::new(&["Continuous text", "Blocks"]))
        .selected(u32::from(load().blocks))
        .build();
    layout.connect_selected_notify(glib::clone!(
        #[weak] dialog,
        move |row| {
            saved(&dialog, &|s| s.blocks = row.selected() == 1);
            dialog.add_toast(adw::Toast::new("Restart Inkdown to switch the layout"));
        }
    ));
    let mode = adw::ComboRow::builder()
        .title("Default View")
        .subtitle("How new tabs open a file")
        .model(&gtk::StringList::new(&MODES.map(|(_, label)| label)))
        .selected(MODES.iter().position(|(name, _)| *name == load().mode).unwrap_or(0) as u32)
        .build();
    mode.connect_selected_notify(glib::clone!(
        #[weak] dialog,
        move |row| saved(&dialog, &|s| s.mode = MODES[row.selected() as usize].0.into())
    ));
    let restore = adw::SwitchRow::builder()
        .title("Reopen Tabs from Last Time")
        .subtitle("Files you open are added to them")
        .active(load().restore_tabs)
        .build();
    restore.connect_active_notify(glib::clone!(
        #[weak] dialog,
        move |row| saved(&dialog, &|s| s.restore_tabs = row.is_active())
    ));
    let opening = adw::PreferencesGroup::builder().title("Opening").build();
    opening.add(&mode);
    opening.add(&restore);
    page.add(&opening);

    let view = adw::PreferencesGroup::builder().title("Rich View").build();
    view.add(&layout);
    page.add(&view);

    let (themes, errors) = theme::all();
    let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
    let current = theme::current().name.clone();
    let theme_row = adw::ComboRow::builder()
        .title("Theme")
        .model(&gtk::StringList::new(&names))
        .selected(names.iter().position(|n| *n == current).unwrap_or(0) as u32)
        .build();
    let names: Vec<String> = names.into_iter().map(String::from).collect();
    theme_row.connect_selected_notify(glib::clone!(
        #[weak] dialog,
        #[weak] parent,
        move |row| {
            let Some(name) = names.get(row.selected() as usize) else { return };
            saved(&dialog, &|s| s.theme = name.clone());
            theme::set(name);
            for window in parent.application().map(|a| a.windows()).unwrap_or_default() {
                let _ = window.activate_action("win.restyle", None);
            }
        }
    ));
    let dir = theme::user_dir();
    let folder = adw::ActionRow::builder()
        .title("Your Themes")
        .subtitle(dir.display().to_string().replacen(&glib::home_dir().display().to_string(), "~", 1))
        .activatable(true)
        .build();
    folder.add_suffix(&gtk::Image::from_icon_name("folder-open-symbolic"));
    folder.connect_activated(glib::clone!(
        #[weak] dialog,
        move |_| {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return dialog.add_toast(adw::Toast::new(&format!("Couldn't create the folder: {e}")));
            }
            let root = dialog.root();
            gtk::FileLauncher::new(Some(&gio::File::for_path(&dir))).launch(
                root.as_ref().and_then(|r| r.downcast_ref::<gtk::Window>()),
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    ));
    let appearance = adw::PreferencesGroup::builder()
        .title("Appearance")
        .description("Add a theme by copying theme/github.theme from the Inkdown sources into your themes folder, then reopen Preferences.")
        .build();
    appearance.add(&theme_row);
    appearance.add(&folder);
    page.add(&appearance);

    for e in errors {
        dialog.add_toast(adw::Toast::new(&format!("Theme skipped: {e}")));
    }
    dialog.present(Some(parent));
}
