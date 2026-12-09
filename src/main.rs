mod blocksel;
mod flow;
mod mermaid;
mod render;
mod search;
mod settings;
mod terminal;
mod theme;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use sourceview5::prelude::*;

const APP_ID: &str = "dev.inkdown.Inkdown";
const RENDER_DELAY_MS: u64 = 30;
const AUTOSAVE_DELAY_MS: u64 = 1000;
const DISK_EVENT_DELAY_MS: u64 = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Rich,
    Split,
    Text,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Rich => "rich",
            Mode::Split => "split",
            Mode::Text => "text",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Mode::Rich, Mode::Split, Mode::Text].into_iter().find(|m| m.name() == name)
    }
}

/// The rich view: one continuous text surface (default), or separate block widgets.
/// Preferences picks one at startup, so the other is never built.
#[derive(Clone)]
pub enum Rich {
    Flow(Rc<flow::Flow>),
    Blocks {
        renderer: Rc<RefCell<render::Renderer>>,
        preview: gtk::Box,
        clamp: adw::Clamp,
        blocksel: Rc<blocksel::BlockSelection>,
    },
}

impl Rich {
    fn render(&self, src: &str, env: &render::Env) {
        match self {
            Rich::Flow(flow) => flow.render(src, env),
            Rich::Blocks { renderer, preview, blocksel, .. } => {
                renderer.borrow_mut().render(src, preview, env);
                blocksel.clear();
            }
        }
    }

    /// Drop every cache (theme, scale or file changed).
    fn reset(&self) {
        match self {
            Rich::Flow(flow) => flow.reset(),
            Rich::Blocks { renderer, .. } => renderer.borrow_mut().reset(),
        }
    }

    fn headings(&self) -> Vec<render::Heading> {
        match self {
            Rich::Flow(flow) => flow.headings(),
            Rich::Blocks { renderer, .. } => renderer.borrow().headings.clone(),
        }
    }
}

/// What to do so the buffer and the file on disk agree.
#[derive(Debug, PartialEq, Eq)]
enum Sync {
    /// Already equal.
    Equal,
    /// Disk changed, no local edits: load the disk version.
    Reload,
    /// Local edits, disk untouched since we last read/wrote it: write ours.
    Save,
    /// Both changed: ask the user.
    Conflict,
}

/// `known` is the disk content we last read or wrote.
fn decide(disk: &str, known: &str, buffer: &str) -> Sync {
    if disk == buffer {
        Sync::Equal
    } else if buffer == known {
        Sync::Reload
    } else if disk == known {
        Sync::Save
    } else {
        Sync::Conflict
    }
}

fn main() -> glib::ExitCode {
    let settings = settings::load();
    let blocks = settings.blocks;
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(move |app| {
        let display = gdk::Display::default().unwrap();
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        // An app-made provider ignores the dark scheme unless told; this drives the @media query.
        gtk::Settings::default()
            .unwrap()
            .bind_property("gtk-interface-color-scheme", &css, "prefers-color-scheme")
            .sync_create()
            .build();
        // Above APPLICATION (600) so code-block backgrounds beat the sourceview scheme.
        gtk::style_context_add_provider_for_display(&display, &css, 700);
        theme::install(&display);
        theme::set(&settings.theme);
        let quit = gio::ActionEntry::builder("quit")
            .activate(|app: &adw::Application, _, _| app.quit())
            .build();
        app.add_action_entries([quit]);
        for (action, keys) in [
            ("win.mode::rich", &["<Ctrl>1"][..]),
            ("win.mode::split", &["<Ctrl>2"]),
            ("win.mode::text", &["<Ctrl>3"]),
            ("win.find", &["<Ctrl>f"]),
            ("win.replace", &["<Ctrl>h"]),
            ("win.find-next", &["<Ctrl>g"]),
            ("win.find-prev", &["<Ctrl><Shift>g"]),
            ("win.outline", &["F9"]),
            ("win.open", &["<Ctrl>o"]),
            ("win.save", &["<Ctrl>s"]),
            ("win.preferences", &["<Ctrl>comma"]),
            ("window.close", &["<Ctrl>w"]),
            ("app.quit", &["<Ctrl>q"]),
        ] {
            app.set_accels_for_action(action, keys);
        }
    });
    app.connect_activate(move |app| Win::new(app, blocks).window.present());
    app.connect_open(move |app, files, _| {
        for file in files {
            let win = Win::new(app, blocks);
            win.open(file.clone());
            win.window.present();
        }
    });
    app.run()
}

struct Win {
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    modes: adw::ToggleGroup,
    outline_toggle: gtk::ToggleButton,
    outline: gtk::ListBox,
    /// (level, text) the outline rows show; rebuilding hundreds of rows per keystroke is slow.
    outline_items: RefCell<Vec<(u8, String)>>,
    paned: gtk::Paned,
    editor_scroll: gtk::ScrolledWindow,
    editor: sourceview5::View,
    buffer: sourceview5::Buffer,
    preview_scroll: gtk::ScrolledWindow,
    rich: Rich,
    banner: adw::Banner,
    toasts: adw::ToastOverlay,
    search: Rc<search::Search>,
    mode: Rc<Cell<Mode>>,
    file: RefCell<Option<gio::File>>,
    /// Disk content we last read or wrote (see `decide`).
    known: RefCell<String>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    render_timer: RefCell<Option<glib::SourceId>>,
    save_timer: RefCell<Option<glib::SourceId>>,
    disk_timer: RefCell<Option<glib::SourceId>>,
}

impl Win {
    fn new(app: &adw::Application, blocks: bool) -> Rc<Self> {
        let buffer = sourceview5::Buffer::new(None);
        buffer.set_language(sourceview5::LanguageManager::default().language("markdown").as_ref());
        let editor = sourceview5::View::builder()
            .buffer(&buffer)
            .monospace(true)
            .show_line_numbers(true)
            .highlight_current_line(true)
            .auto_indent(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(12)
            .bottom_margin(12)
            .left_margin(12)
            .right_margin(12)
            .build();
        let editor_scroll = gtk::ScrolledWindow::builder().child(&editor).hexpand(true).build();

        let toasts = adw::ToastOverlay::new();
        let preview_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .css_classes(["markdown-page"])
            .build();
        let rich = if blocks {
            let preview = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["markdown-body"])
                .build();
            let clamp = adw::Clamp::builder()
                .maximum_size(960)
                .tightening_threshold(720)
                .child(&preview)
                .build();
            // The automatic viewport gives content its minimum height, which is 0 for shrinkable pictures.
            let viewport = gtk::Viewport::builder()
                .vscroll_policy(gtk::ScrollablePolicy::Natural)
                .child(&clamp)
                .build();
            preview_scroll.set_child(Some(&viewport));
            let renderer = Rc::new(RefCell::new(render::Renderer::default()));
            let blocksel = blocksel::BlockSelection::attach(
                &preview,
                &preview_scroll,
                renderer.clone(),
                buffer.clone().upcast(),
                glib::clone!(
                    #[weak]
                    toasts,
                    move |n| {
                        let blocks = if n == 1 { "block" } else { "blocks" };
                        toasts.add_toast(adw::Toast::new(&format!("Copied {n} {blocks} as Markdown")));
                    }
                ),
            );
            Rich::Blocks { renderer, preview, clamp, blocksel }
        } else {
            let flow = flow::Flow::new();
            preview_scroll.set_child(Some(&flow.view));
            Rich::Flow(flow)
        };
        let preview: gtk::Widget = match &rich {
            Rich::Flow(flow) => flow.view.clone().upcast(),
            Rich::Blocks { preview, .. } => preview.clone().upcast(),
        };

        let paned = gtk::Paned::builder()
            .start_child(&editor_scroll)
            .end_child(&preview_scroll)
            // Half the default width; set_mode re-centres once the real width is known.
            .position(550)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();

        let outline = gtk::ListBox::builder()
            .css_classes(["navigation-sidebar"])
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let split_view = adw::OverlaySplitView::builder()
            .sidebar(&gtk::ScrolledWindow::builder().child(&outline).build())
            .content(&paned)
            .show_sidebar(false)
            .build();

        let open_button = gtk::Button::builder()
            .label("Open…")
            .action_name("win.open")
            .css_classes(["pill", "suggested-action"])
            .halign(gtk::Align::Center)
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name("text-x-generic-symbolic")
            .title("Open a Markdown File")
            .description("Or run <tt>inkdown FILE.md</tt>")
            .child(&open_button)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&split_view, Some("doc"));

        let modes = adw::ToggleGroup::new();
        for (mode, label, key) in [(Mode::Rich, "Rich", 1), (Mode::Split, "Split", 2), (Mode::Text, "Text", 3)] {
            modes.add(
                adw::Toggle::builder()
                    .name(mode.name())
                    .label(label)
                    .tooltip(format!("{label} (Ctrl+{key})"))
                    .build(),
            );
        }
        modes.set_active_name(Some(Mode::Rich.name()));

        let outline_toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text("Outline (F9)")
            .build();
        outline_toggle
            .bind_property("active", &split_view, "show-sidebar")
            .bidirectional()
            .sync_create()
            .build();

        let title = adw::WindowTitle::new("Inkdown", "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&outline_toggle);
        header.pack_start(
            &gtk::Button::builder()
                .icon_name("document-open-symbolic")
                .tooltip_text("Open (Ctrl+O)")
                .action_name("win.open")
                .build(),
        );
        let menu = gio::Menu::new();
        menu.append(Some("Preferences"), Some("win.preferences"));
        header.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .tooltip_text("Main Menu")
                .menu_model(&menu)
                .primary(true)
                .build(),
        );
        header.pack_end(&modes);

        let banner = adw::Banner::builder()
            .title("The file changed on disk while you were editing. Reload it, or press Ctrl+S to keep your version.")
            .button_label("Reload")
            .build();

        let mode = Rc::new(Cell::new(Mode::Rich));
        let search = search::Search::new(&editor, &preview, &preview_scroll, rich.clone(), mode.clone());

        // Search floats over the top-right corner of the content, like an IDE find widget.
        search.bar.set_halign(gtk::Align::End);
        search.bar.set_valign(gtk::Align::Start);
        search.bar.add_css_class("floating-search");
        let content = gtk::Overlay::builder().child(&stack).build();
        content.add_overlay(&search.bar);
        toasts.set_child(Some(&content));
        let toolbar = adw::ToolbarView::builder().content(&toasts).build();
        toolbar.add_top_bar(&header);
        toolbar.add_top_bar(&banner);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Inkdown")
            .default_width(1100)
            .default_height(800)
            .content(&toolbar)
            .build();

        let win = Rc::new(Win {
            window,
            title,
            stack,
            modes,
            outline_toggle,
            outline,
            outline_items: RefCell::default(),
            paned,
            editor_scroll,
            editor,
            buffer,
            preview_scroll,
            rich,
            banner,
            toasts,
            search,
            mode,
            file: RefCell::default(),
            known: RefCell::default(),
            monitor: RefCell::default(),
            render_timer: RefCell::default(),
            save_timer: RefCell::default(),
            disk_timer: RefCell::default(),
        });
        win.connect_signals();
        win.add_actions();
        win.apply_theme();
        win.set_mode(Mode::Rich);
        win
    }

    fn connect_signals(self: &Rc<Self>) {
        self.buffer.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| {
                win.debounce(|w| &w.render_timer, RENDER_DELAY_MS, |w| w.render());
                win.debounce(|w| &w.save_timer, AUTOSAVE_DELAY_MS, |w| w.sync());
            }
        ));
        self.buffer.connect_modified_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.update_title()
        ));
        self.modes.connect_active_name_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |modes| {
                if let Some(mode) = modes.active_name().and_then(|n| Mode::from_name(&n)) {
                    win.set_mode(mode);
                }
            }
        ));
        self.outline.connect_row_activated(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, row| win.go_to_heading(row.index() as usize)
        ));
        self.banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.reload_from_disk()
        ));
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.apply_theme()
        ));
        self.window.connect_scale_factor_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| {
                win.rich.reset();
                win.render();
            }
        ));
        // The only strong reference: the window keeps its Win alive, and GTK drops this
        // handler (and so the Win) when the window is destroyed. Every other handler is weak.
        self.window.connect_close_request(glib::clone!(
            #[strong(rename_to = win)]
            self,
            move |_| {
                if win.buffer.is_modified() {
                    win.sync();
                }
                if win.buffer.is_modified() {
                    // Never drop unsaved edits silently: the banner explains how to resolve.
                    win.banner.set_revealed(true);
                    win.toast("Unsaved changes: reload or press Ctrl+S, then close again");
                    return glib::Propagation::Stop;
                }
                if let Some(monitor) = win.monitor.take() {
                    monitor.cancel();
                }
                glib::Propagation::Proceed
            }
        ));
    }

    fn add_actions(self: &Rc<Self>) {
        let action = |name: &str, f: fn(&Rc<Win>)| {
            let weak = Rc::downgrade(self);
            gio::ActionEntry::<adw::ApplicationWindow>::builder(name)
                .activate(move |_, _, _| {
                    if let Some(win) = weak.upgrade() {
                        f(&win)
                    }
                })
                .build()
        };
        let weak = Rc::downgrade(self);
        let mode = gio::ActionEntry::<adw::ApplicationWindow>::builder("mode")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate(move |_, _, param| {
                if let (Some(win), Some(name)) = (weak.upgrade(), param.and_then(|p| p.str())) {
                    win.modes.set_active_name(Some(name));
                }
            })
            .build();
        self.window.add_action_entries([
            mode,
            action("find", |w| w.search.open(false)),
            action("replace", |w| w.search.open(true)),
            action("find-next", |w| w.search.next()),
            action("find-prev", |w| w.search.prev()),
            action("outline", |w| w.outline_toggle.set_active(!w.outline_toggle.is_active())),
            action("open", |w| w.open_dialog()),
            action("save", |w| w.save_now()),
            action("preferences", |w| settings::present(&w.window)),
            // Sent to every window by Preferences when the theme changes.
            action("restyle", |w| w.apply_theme()),
        ]);
    }

    /// Run `f` once, `ms` after the last call for the same `slot`.
    fn debounce(
        self: &Rc<Self>,
        slot: fn(&Win) -> &RefCell<Option<glib::SourceId>>,
        ms: u64,
        f: fn(&Rc<Win>),
    ) {
        if let Some(id) = slot(self).take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if let Some(win) = weak.upgrade() {
                // The source is finishing; forget it so nobody removes it twice.
                slot(&win).take();
                f(&win);
            }
        });
        slot(self).replace(Some(id));
    }

    fn set_mode(&self, mode: Mode) {
        self.mode.set(mode);
        self.editor_scroll.set_visible(mode != Mode::Rich);
        self.preview_scroll.set_visible(mode != Mode::Text);
        if mode == Mode::Split {
            let width = self.paned.width();
            if width > 0 && (self.paned.position() < 100 || self.paned.position() > width - 100) {
                self.paned.set_position(width / 2);
            }
        }
        if mode != Mode::Rich {
            self.editor.grab_focus();
        } else if let Rich::Flow(flow) = &self.rich {
            // So Ctrl+A / Ctrl+C work on the page right away.
            flow.view.grab_focus();
        }
        self.search.refresh();
    }

    fn text(&self) -> String {
        let (start, end) = self.buffer.bounds();
        self.buffer.text(&start, &end, true).into()
    }

    fn base_dir(&self) -> Option<PathBuf> {
        self.file.borrow().as_ref()?.parent()?.path()
    }

    fn render(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let on_run = Rc::new(move |code: &str| {
            if let Some(win) = weak.upgrade() {
                let cwd = win.base_dir().unwrap_or_else(glib::home_dir);
                if let Err(e) = terminal::run(code, &cwd) {
                    win.toast(&e);
                }
            }
        });
        let weak = Rc::downgrade(self);
        let on_link = Rc::new(move |href: &str| {
            if let Some(win) = weak.upgrade() {
                win.follow_link(href);
            }
        });
        let weak = Rc::downgrade(self);
        let on_task = Rc::new(move |offset| {
            if let Some(win) = weak.upgrade() {
                win.toggle_task(offset);
            }
        });
        let env = render::Env {
            base_dir: self.base_dir(),
            dark: adw::StyleManager::default().is_dark(),
            scale: self.window.scale_factor(),
            on_run,
            on_link,
            on_task,
        };
        self.rich.render(&self.text(), &env);
        self.rebuild_outline();
        self.search.refresh();
    }

    fn rebuild_outline(&self) {
        let items: Vec<(u8, String)> = self.rich.headings().into_iter().map(|h| (h.level, h.text)).collect();
        if *self.outline_items.borrow() == items {
            return;
        }
        self.outline.remove_all();
        for (level, text) in &items {
            let label = gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .margin_start(i32::from(level.saturating_sub(1)) * 12)
                .build();
            self.outline.append(&label);
        }
        *self.outline_items.borrow_mut() = items;
    }

    fn go_to_heading(&self, index: usize) {
        let Some(heading) = self.rich.headings().into_iter().nth(index) else { return };
        if self.mode.get() != Mode::Text {
            match &self.rich {
                Rich::Flow(flow) => flow.scroll_to(index),
                Rich::Blocks { clamp, .. } => {
                    let point = heading.widget.and_then(|w| w.compute_point(clamp, &gtk::graphene::Point::zero()));
                    if let Some(p) = point {
                        self.preview_scroll.vadjustment().set_value(f64::from(p.y()) - 8.0);
                    }
                }
            }
        }
        let offset = heading.offset;
        if self.mode.get() != Mode::Rich {
            let chars = self.text().get(..offset).map_or(0, |s| s.chars().count());
            let mut iter = self.buffer.iter_at_offset(chars as i32);
            self.buffer.place_cursor(&iter);
            self.editor.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
        }
    }

    /// Flip the task marker at byte `offset` of the source between `[ ]` and `[x]` (undoable).
    fn toggle_task(&self, offset: usize) {
        let text = self.text();
        let flipped = match text.get(offset..offset + 3) {
            Some("[ ]") => "[x]",
            Some("[x]" | "[X]") => "[ ]",
            // The preview is a render behind the source; the pending render redraws it.
            _ => return,
        };
        let at = text[..offset].chars().count() as i32;
        self.buffer.begin_user_action();
        let (mut s, mut e) = (self.buffer.iter_at_offset(at), self.buffer.iter_at_offset(at + 3));
        self.buffer.delete(&mut s, &mut e);
        self.buffer.insert(&mut s, flipped);
        self.buffer.end_user_action();
    }

    fn follow_link(&self, href: &str) {
        if let Some(slug) = href.strip_prefix('#') {
            let index = self.rich.headings().iter().position(|h| h.slug == slug);
            if let Some(i) = index {
                self.go_to_heading(i);
            }
        } else if glib::Uri::peek_scheme(href).is_some() {
            gtk::UriLauncher::new(href).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
        } else if let Some(dir) = self.base_dir() {
            let path = dir.join(href.split('#').next().unwrap_or(href));
            gtk::FileLauncher::new(Some(&gio::File::for_path(path))).launch(
                Some(&self.window),
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    }

    fn apply_theme(self: &Rc<Self>) {
        let scheme = if adw::StyleManager::default().is_dark() { "Adwaita-dark" } else { "Adwaita" };
        self.buffer.set_style_scheme(sourceview5::StyleSchemeManager::default().scheme(scheme).as_ref());
        self.rich.reset();
        self.render();
    }

    fn open_dialog(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Markdown"));
        filter.add_mime_type("text/markdown");
        for suffix in ["md", "markdown", "mdx", "txt"] {
            filter.add_suffix(suffix);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        gtk::FileDialog::builder()
            .title("Open Markdown File")
            .filters(&filters)
            .build()
            .open(
                Some(&self.window),
                gio::Cancellable::NONE,
                glib::clone!(
                    #[weak(rename_to = win)]
                    self,
                    move |result| {
                        if let Ok(file) = result {
                            win.open(file);
                        }
                    }
                ),
            );
    }

    fn open(self: &Rc<Self>, file: gio::File) {
        if self.buffer.is_modified() {
            self.sync();
            if self.buffer.is_modified() {
                self.toast("Resolve the unsaved changes first");
                return;
            }
        }
        let text = match file.load_contents(gio::Cancellable::NONE) {
            Ok((bytes, _)) => match String::from_utf8(bytes.to_vec()) {
                Ok(text) => text,
                // Autosave would corrupt a non-UTF-8 file, so refuse to open it.
                Err(_) => return self.toast("Not a UTF-8 text file"),
            },
            Err(e) => return self.toast(&format!("Couldn't open: {}", e.message())),
        };
        if let Some(monitor) = self.monitor.take() {
            monitor.cancel();
        }
        match file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            Ok(monitor) => {
                monitor.connect_changed(glib::clone!(
                    #[weak(rename_to = win)]
                    self,
                    move |_, _, _, _| win.debounce(|w| &w.disk_timer, DISK_EVENT_DELAY_MS, |w| w.sync())
                ));
                self.monitor.replace(Some(monitor));
            }
            Err(e) => self.toast(&format!("Live reload unavailable: {}", e.message())),
        }
        self.file.replace(Some(file));
        self.known.replace(text.clone());
        self.rich.reset();
        // set_text is not undoable, so a fresh file starts with an empty undo history.
        self.buffer.set_text(&text);
        self.buffer.place_cursor(&self.buffer.start_iter());
        self.buffer.set_modified(false);
        self.banner.set_revealed(false);
        self.stack.set_visible_child_name("doc");
        self.update_title();
        self.render();
    }

    /// Reconcile buffer and disk; called by autosave and by file-monitor events.
    fn sync(self: &Rc<Self>) {
        let Some(file) = self.file.borrow().clone() else { return };
        let disk = match file.load_contents(gio::Cancellable::NONE) {
            Ok((bytes, _)) => match String::from_utf8(bytes.to_vec()) {
                Ok(text) => text,
                Err(_) => return,
            },
            Err(e) if e.matches(gio::IOErrorEnum::NotFound) => {
                // Deleted (or mid-replace). Edits we haven't written need the user's call.
                if self.buffer.is_modified() {
                    self.banner.set_revealed(true);
                }
                return;
            }
            Err(_) => return,
        };
        let buffer = self.text();
        let action = decide(&disk, &self.known.borrow(), &buffer);
        match action {
            Sync::Equal => {
                self.known.replace(disk);
                self.buffer.set_modified(false);
                self.banner.set_revealed(false);
            }
            Sync::Reload => self.load_into_buffer(disk),
            Sync::Save => self.write(&file, buffer),
            Sync::Conflict => self.banner.set_revealed(true),
        }
    }

    fn reload_from_disk(self: &Rc<Self>) {
        let Some(file) = self.file.borrow().clone() else { return };
        match file.load_contents(gio::Cancellable::NONE) {
            Ok((bytes, _)) => match String::from_utf8(bytes.to_vec()) {
                Ok(text) => self.load_into_buffer(text),
                Err(_) => self.toast("The file on disk is not UTF-8 text"),
            },
            Err(e) => self.toast(&format!("Couldn't reload: {}", e.message())),
        }
    }

    /// Replace the buffer with `text` from disk, keeping cursor and scroll (undoable).
    fn load_into_buffer(&self, text: String) {
        let cursor = self.buffer.cursor_position();
        let adj = self.editor_scroll.vadjustment();
        let scroll = adj.value();
        // delete + insert instead of set_text, which is irreversible: Ctrl+Z can undo a reload.
        let (mut start, mut end) = self.buffer.bounds();
        self.buffer.begin_user_action();
        self.buffer.delete(&mut start, &mut end);
        self.buffer.insert(&mut start, &text);
        self.buffer.end_user_action();
        self.buffer.place_cursor(&self.buffer.iter_at_offset(cursor));
        // The text view revalidates lines in idle; restore scroll after that.
        glib::idle_add_local_once(move || adj.set_value(scroll));
        self.known.replace(text);
        self.buffer.set_modified(false);
        self.banner.set_revealed(false);
    }

    fn write(&self, file: &gio::File, text: String) {
        // replace_contents writes a temp file then renames it: never a half-written file.
        match file.replace_contents(
            text.as_bytes(),
            None,
            false,
            gio::FileCreateFlags::NONE,
            gio::Cancellable::NONE,
        ) {
            Ok(_) => {
                self.known.replace(text);
                self.buffer.set_modified(false);
                self.banner.set_revealed(false);
            }
            Err(e) => self.toast(&format!("Couldn't save: {}", e.message())),
        }
    }

    /// Ctrl+S: write now, also resolving a conflict in favour of the buffer.
    fn save_now(&self) {
        if let Some(file) = self.file.borrow().clone() {
            self.write(&file, self.text());
        }
    }

    fn update_title(&self) {
        let Some(file) = self.file.borrow().clone() else { return };
        let name = file.basename().map(|p| p.display().to_string()).unwrap_or_default();
        let dirty = if self.buffer.is_modified() { " •" } else { "" };
        self.title.set_title(&format!("{name}{dirty}"));
        let dir = file.parent().and_then(|p| p.path()).map(|p| p.display().to_string()).unwrap_or_default();
        let home = glib::home_dir().display().to_string();
        self.title.set_subtitle(&dir.replacen(&home, "~", 1));
        self.window.set_title(Some(&name));
    }

    fn toast(&self, message: &str) {
        self.toasts.add_toast(adw::Toast::new(message));
    }
}

#[cfg(test)]
mod tests {
    use super::{Sync, decide};

    #[test]
    fn decide_covers_every_case() {
        // Our own write echoing back through the file monitor.
        assert_eq!(decide("a", "old", "a"), Sync::Equal);
        // An agent edited the file and we have no local edits.
        assert_eq!(decide("agent", "a", "a"), Sync::Reload);
        // We typed and the disk is still what we last saw.
        assert_eq!(decide("a", "a", "typed"), Sync::Save);
        // Both changed: never overwrite either side.
        assert_eq!(decide("agent", "a", "typed"), Sync::Conflict);
    }
}
