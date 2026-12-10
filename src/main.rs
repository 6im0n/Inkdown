#[cfg(feature = "bench")]
mod bench;
mod blocksel;
mod flow;
mod mermaid;
mod render;
mod search;
mod session;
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
    #[cfg(feature = "bench")]
    bench::start();
    let settings = settings::load();
    let blocks = settings.blocks;
    let restore = settings.restore_tabs;
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.add_main_option("version", glib::Char::from(b'v'), glib::OptionFlags::NONE, glib::OptionArg::None, "Show the version", None);
    app.connect_handle_local_options(|_, options| {
        if options.contains("version") {
            println!("Inkdown {}", env!("CARGO_PKG_VERSION"));
            return std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS);
        }
        std::ops::ControlFlow::Continue(())
    });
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
            // Close each window rather than app.quit(), which skips saving the tabs' last edits.
            .activate(|app: &adw::Application, _, _| session::quit(app))
            .build();
        app.add_action_entries([quit]);
        for (action, keys) in [
            ("win.find", &["<Ctrl>f"][..]),
            ("win.replace", &["<Ctrl>h"]),
            ("win.find-next", &["<Ctrl>g"]),
            ("win.find-prev", &["<Ctrl><Shift>g"]),
            ("win.outline", &["F9"]),
            ("win.open", &["<Ctrl>o"]),
            ("win.open-tab", &["<Ctrl>t"]),
            ("win.save", &["<Ctrl>s"]),
            ("win.preferences", &["<Ctrl>comma"]),
            ("win.close-tab", &["<Ctrl>w"]),
            ("app.quit", &["<Ctrl>q"]),
        ] {
            app.set_accels_for_action(action, keys);
        }
    });
    app.connect_activate(move |app| {
        // Only at start: a second `inkdown` while this one runs just adds an empty window.
        if restore && app.windows().is_empty() && session::restore(app, blocks) {
            return;
        }
        let win = Window::new(app, blocks);
        win.add_tab();
        win.window.present();
    });
    // Files from the command line, or from a second `inkdown FILE` while one is running.
    app.connect_open(move |app, files, _| {
        // At start, the files join the tabs from last time.
        if restore && app.windows().is_empty() {
            session::restore(app, blocks);
        }
        let win = app.active_window().and_then(|w| Window::of(&w)).unwrap_or_else(|| Window::new(app, blocks));
        win.open_files(files);
        win.window.present();
        #[cfg(feature = "bench")]
        bench::run(&win);
    });
    app.run()
}

thread_local! {
    /// The only strong references to windows and tabs; they leave when they close.
    static WINDOWS: RefCell<Vec<Rc<Window>>> = RefCell::default();
    /// Global, not per window: a tab dragged to another window keeps its state.
    static TABS: RefCell<Vec<Rc<Tab>>> = RefCell::default();
}

/// Mouse-wheel notches glide to their target instead of jumping: a light momentum.
/// GTK still handles the wheel event (its overlay scrollbar keeps animating forever if it
/// never sees it); its jump is turned into a glide before anything is drawn. Touchpads keep
/// GTK's own kinetic scrolling; Ctrl/Shift+wheel keep their default.
fn smooth_wheel(scroll: &gtk::ScrolledWindow) {
    let adj = scroll.vadjustment();
    let target = Rc::new(Cell::new(0.0));
    // Where a wheel notch started, until GTK has moved the adjustment for it.
    let wheel_from = Rc::new(Cell::new(None::<f64>));
    let anim = adw::TimedAnimation::builder()
        .widget(scroll)
        .duration(220)
        .easing(adw::Easing::EaseOutCubic)
        .target(&adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak]
            adj,
            move |v| adj.set_value(v)
        )))
        .build();
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    wheel.connect_scroll(glib::clone!(
        #[weak]
        adj,
        #[strong]
        wheel_from,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |c, _, _| {
            let mods = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
            if c.unit() == gdk::ScrollUnit::Wheel && !c.current_event_state().intersects(mods) {
                wheel_from.set(Some(adj.value()));
                // At an edge GTK doesn't move; forget the notch once the event is done.
                let wheel_from = wheel_from.clone();
                glib::idle_add_local_once(move || wheel_from.set(None));
            }
            glib::Propagation::Proceed
        }
    ));
    scroll.add_controller(wheel);
    adj.connect_value_changed(move |adj| {
        let Some(from) = wheel_from.take() else { return };
        // Notches during a glide add up from where it is heading.
        let base = if anim.state() == adw::AnimationState::Playing { target.get() } else { from };
        target.set((base + adj.value() - from).clamp(adj.lower(), adj.upper() - adj.page_size()));
        adj.set_value(from);
        anim.set_value_from(from);
        anim.set_value_to(target.get());
        anim.play();
    });
}

/// The tab whose page child is `child`.
fn tab_of(child: &gtk::Widget) -> Option<Rc<Tab>> {
    TABS.with_borrow(|tabs| tabs.iter().find(|t| t.root.upcast_ref::<gtk::Widget>() == child).cloned())
}

/// The tab showing `file`, in any window.
fn tab_showing(file: &gio::File) -> Option<Rc<Tab>> {
    TABS.with_borrow(|tabs| tabs.iter().find(|t| t.file.borrow().as_ref().is_some_and(|f| f.equal(file))).cloned())
}

/// A window: the header bar and the tabs. Its actions go to the selected tab.
struct Window {
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    modes: adw::ToggleGroup,
    outline_toggle: gtk::ToggleButton,
    /// Ties the outline button to the selected tab's sidebar.
    outline_binding: RefCell<Option<glib::Binding>>,
    tab_view: adw::TabView,
    blocks: bool,
}

impl Window {
    fn new(app: &adw::Application, blocks: bool) -> Rc<Self> {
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

        let title = adw::WindowTitle::new("Inkdown", "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&outline_toggle);
        header.pack_start(
            &gtk::Button::builder()
                .icon_name("document-open-symbolic")
                .tooltip_text("Open in This Tab (Ctrl+O)")
                .action_name("win.open")
                .build(),
        );
        header.pack_start(
            &gtk::Button::builder()
                .icon_name("tab-new-symbolic")
                .tooltip_text("Open in New Tab (Ctrl+T)")
                .action_name("win.open-tab")
                .build(),
        );
        let tabs_section = gio::Menu::new();
        tabs_section.append(Some("Close All Tabs"), Some("win.close-all-tabs"));
        let app_section = gio::Menu::new();
        app_section.append(Some("Preferences"), Some("win.preferences"));
        app_section.append(Some("About Inkdown"), Some("win.about"));
        let menu = gio::Menu::new();
        menu.append_section(None, &tabs_section);
        menu.append_section(None, &app_section);
        header.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .tooltip_text("Main Menu")
                .menu_model(&menu)
                .primary(true)
                .build(),
        );
        header.pack_end(&modes);

        let tab_view = adw::TabView::new();
        // The editor needs these for start/end of text.
        tab_view.remove_shortcuts(
            adw::TabViewShortcuts::CONTROL_HOME
                | adw::TabViewShortcuts::CONTROL_END
                | adw::TabViewShortcuts::CONTROL_SHIFT_HOME
                | adw::TabViewShortcuts::CONTROL_SHIFT_END,
        );
        let tab_bar = adw::TabBar::builder().view(&tab_view).build();
        let toolbar = adw::ToolbarView::builder().content(&tab_view).build();
        toolbar.add_top_bar(&header);
        toolbar.add_top_bar(&tab_bar);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Inkdown")
            .default_width(1100)
            .default_height(800)
            .content(&toolbar)
            .build();

        let win = Rc::new(Window {
            window,
            title,
            modes,
            outline_toggle,
            outline_binding: RefCell::default(),
            tab_view,
            blocks,
        });
        WINDOWS.with_borrow_mut(|w| w.push(win.clone()));
        win.connect_signals();
        win.add_actions();
        win
    }

    fn of(window: &gtk::Window) -> Option<Rc<Self>> {
        WINDOWS.with_borrow(|w| w.iter().find(|w| w.window.upcast_ref::<gtk::Window>() == window).cloned())
    }

    /// The selected tab.
    fn tab(&self) -> Option<Rc<Tab>> {
        tab_of(&self.tab_view.selected_page()?.child())
    }

    fn tabs(&self) -> Vec<Rc<Tab>> {
        (0..self.tab_view.n_pages()).filter_map(|i| tab_of(&self.tab_view.nth_page(i).child())).collect()
    }

    fn connect_signals(self: &Rc<Self>) {
        // Ctrl+1/2/3 by physical key: on AZERTY and other layouts the digits need Shift, so an
        // accelerator on "1" never fires. Any key carrying 1, 2 or 3 (numpad too) counts.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |keys, _, code, state| {
                let mods = state & gtk::accelerator_get_default_mod_mask();
                if !mods.contains(gdk::ModifierType::CONTROL_MASK)
                    || !(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK).contains(mods)
                {
                    return glib::Propagation::Proceed;
                }
                let digit = WidgetExt::display(&win.window).map_keycode(code).unwrap_or_default().into_iter()
                    .filter(|(key, _)| key.group() as u32 == keys.group())
                    .find_map(|(_, keyval)| keyval.to_unicode().filter(|c| ('1'..='3').contains(c)));
                let Some(digit) = digit else { return glib::Propagation::Proceed };
                let mode = [Mode::Rich, Mode::Split, Mode::Text][digit as usize - '1' as usize];
                win.modes.set_active_name(Some(mode.name()));
                glib::Propagation::Stop
            }
        ));
        self.window.add_controller(keys);
        self.modes.connect_active_name_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |modes| {
                let mode = modes.active_name().and_then(|n| Mode::from_name(&n));
                if let (Some(tab), Some(mode)) = (win.tab(), mode)
                    && tab.mode.get() != mode
                {
                    tab.set_mode(mode);
                }
            }
        ));
        self.tab_view.connect_selected_page_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.tab_switched()
        ));
        // Opened here or dragged in from another window.
        self.tab_view.connect_page_attached(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, page, _| {
                if let Some(tab) = tab_of(&page.child()) {
                    tab.window.replace(Rc::downgrade(&win));
                }
            }
        ));
        // The last tab was closed or dragged away: the window goes too.
        self.tab_view.connect_page_detached(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |view, _, _| {
                if view.n_pages() == 0 {
                    win.window.close();
                }
            }
        ));
        self.tab_view.connect_close_page(|view, page| {
            let tab = tab_of(&page.child());
            let closing = tab.as_ref().is_none_or(|t| t.flush());
            if closing && let Some(tab) = tab {
                tab.release();
            }
            view.close_page_finish(page, closing);
            glib::Propagation::Stop
        });
        // A tab dropped outside every window opens in a new one. Not connect_create_window:
        // that binding returns a borrowed view that GTK then unrefs, freeing it too early.
        self.tab_view.connect_closure(
            "create-window",
            false,
            glib::closure_local!(
                #[weak(rename_to = win)]
                self,
                #[upgrade_or_default]
                move |_: adw::TabView| -> Option<adw::TabView> {
                    let app = win.window.application()?.downcast::<adw::Application>().ok()?;
                    let new = Window::new(&app, win.blocks);
                    new.window.present();
                    Some(new.tab_view.clone())
                }
            ),
        );
        self.window.connect_close_request(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                let tabs = win.tabs();
                if let Some(unsaved) = tabs.iter().find(|t| !t.flush()) {
                    if let Some(page) = unsaved.page() {
                        win.tab_view.set_selected_page(&page);
                    }
                    return glib::Propagation::Stop;
                }
                session::window_closing();
                tabs.iter().for_each(|t| t.release());
                WINDOWS.with_borrow_mut(|w| w.retain(|w| !Rc::ptr_eq(w, &win)));
                glib::Propagation::Proceed
            }
        ));
    }

    fn add_actions(self: &Rc<Self>) {
        let tab_action = |name: &str, f: fn(&Rc<Tab>)| {
            let weak = Rc::downgrade(self);
            gio::ActionEntry::<adw::ApplicationWindow>::builder(name)
                .activate(move |_, _, _| {
                    if let Some(tab) = weak.upgrade().and_then(|w| w.tab()) {
                        f(&tab)
                    }
                })
                .build()
        };
        let win_action = |name: &str, f: fn(&Rc<Window>)| {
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
            tab_action("find", |t| t.search.open(false)),
            tab_action("replace", |t| t.search.open(true)),
            tab_action("find-next", |t| t.search.next()),
            tab_action("find-prev", |t| t.search.prev()),
            tab_action("save", |t| t.save_now()),
            win_action("outline", |w| w.outline_toggle.set_active(!w.outline_toggle.is_active())),
            win_action("open", |w| w.open_dialog(false)),
            win_action("open-tab", |w| w.open_dialog(true)),
            win_action("close-tab", |w| {
                if let Some(page) = w.tab_view.selected_page() {
                    w.tab_view.close_page(&page);
                }
            }),
            // Ends on an empty tab, so the window stays open; each tab saves its edits as it closes.
            win_action("close-all-tabs", |w| {
                let keep = w.add_tab();
                w.tab_view.close_other_pages(&w.tab_view.page(&keep.root));
            }),
            win_action("preferences", |w| settings::present(&w.window)),
            win_action("about", |w| {
                adw::AboutDialog::builder()
                    .application_name("Inkdown")
                    .application_icon(APP_ID)
                    .version(env!("CARGO_PKG_VERSION"))
                    .website("https://github.com/6im0n/Inkdown")
                    .build()
                    .present(Some(&w.window));
            }),
            // Sent to every window by Preferences when the theme changes.
            win_action("restyle", |w| w.tabs().iter().for_each(|t| t.apply_theme())),
        ]);
    }

    /// Point the header at the selected tab.
    fn tab_switched(&self) {
        let Some(tab) = self.tab() else { return };
        if let Some(binding) = self.outline_binding.take() {
            binding.unbind();
        }
        let binding = tab
            .split_view
            .bind_property("show-sidebar", &self.outline_toggle, "active")
            .bidirectional()
            .sync_create()
            .build();
        self.outline_binding.replace(Some(binding));
        self.modes.set_active_name(Some(tab.mode.get().name()));
        self.refresh_title();
    }

    fn refresh_title(&self) {
        let Some(tab) = self.tab() else { return };
        let (title, folder) = tab.label().unwrap_or_else(|| ("Inkdown".into(), String::new()));
        self.title.set_title(&title);
        self.title.set_subtitle(&folder);
        self.window.set_title(Some(&title));
    }

    fn add_tab(self: &Rc<Self>) -> Rc<Tab> {
        let tab = Tab::new(self.blocks);
        TABS.with_borrow_mut(|t| t.push(tab.clone()));
        let page = self.tab_view.append(&tab.root);
        page.set_title("New Tab");
        self.tab_view.set_selected_page(&page);
        // Focus the page now that it is in the window.
        tab.set_mode(tab.mode.get());
        tab
    }

    /// Open each file in a tab: one already open is selected, an empty selected tab is reused.
    fn open_files(self: &Rc<Self>, files: &[gio::File]) {
        for file in files {
            if let Some(tab) = tab_showing(file) {
                tab.select();
                continue;
            }
            let tab = match self.tab() {
                Some(tab) if tab.file.borrow().is_none() => tab,
                _ => self.add_tab(),
            };
            tab.open(file.clone());
        }
    }

    /// Show `file` in the selected tab instead of its current file; a file already open
    /// elsewhere gets its tab selected, so two tabs never autosave the same file.
    fn open_here(self: &Rc<Self>, file: gio::File) {
        match (tab_showing(&file), self.tab()) {
            (Some(tab), _) => tab.select(),
            (None, Some(tab)) => tab.open(file),
            (None, None) => self.add_tab().open(file),
        }
    }

    /// Ask for files: one for the selected tab, or several for new tabs.
    fn open_dialog(self: &Rc<Self>, new_tab: bool) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Markdown"));
        filter.add_mime_type("text/markdown");
        for suffix in ["md", "markdown", "mdx", "txt"] {
            filter.add_suffix(suffix);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder().filters(&filters).build();
        let weak = Rc::downgrade(self);
        if new_tab {
            dialog.set_title("Open in New Tabs");
            dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
                if let (Some(win), Ok(files)) = (weak.upgrade(), result) {
                    let files: Vec<gio::File> = files.iter::<gio::File>().filter_map(Result::ok).collect();
                    win.open_files(&files);
                }
            });
        } else {
            dialog.set_title("Open in This Tab");
            dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
                if let (Some(win), Ok(file)) = (weak.upgrade(), result) {
                    win.open_here(file);
                }
            });
        }
    }
}

/// One open file: editor, rich view, outline, search, autosave and live reload.
struct Tab {
    /// The page's child in the window's tab view.
    root: gtk::Box,
    /// The window showing the tab; changes when the tab is dragged to another window.
    window: RefCell<std::rc::Weak<Window>>,
    stack: gtk::Stack,
    split_view: adw::OverlaySplitView,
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

impl Tab {
    fn new(blocks: bool) -> Rc<Self> {
        let buffer = sourceview5::Buffer::new(None);
        // Loading GtkSourceView's language list takes ~70 ms: do it after the first paint.
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            buffer,
            move || buffer.set_language(sourceview5::LanguageManager::default().language("markdown").as_ref())
        ));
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
        toasts.set_vexpand(true);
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
        smooth_wheel(&editor_scroll);
        smooth_wheel(&preview_scroll);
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
        // A terminal line; only the command is selectable, so copying it leaves the prompt out.
        let command = gtk::Box::builder().css_classes(["terminal-hint", "monospace"]).halign(gtk::Align::Center).build();
        command.append(&gtk::Label::builder().label("$ ").css_classes(["prompt"]).build());
        command.append(&gtk::Label::builder().label("inkdown FILE.md").selectable(true).build());
        let actions = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        actions.append(&open_button);
        actions.append(&gtk::Label::builder().label("or from a terminal").css_classes(["dim-label"]).margin_top(12).build());
        actions.append(&command);
        let empty = adw::StatusPage::builder()
            .icon_name("text-x-generic-symbolic")
            .title("Open a Markdown File")
            .child(&actions)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&split_view, Some("doc"));

        let banner = adw::Banner::builder()
            .title("The file changed on disk while you were editing. Reload it, or press Ctrl+S to keep your version.")
            .button_label("Reload")
            .build();

        let mode = Rc::new(Cell::new(Mode::from_name(&settings::load().mode).unwrap_or_default()));
        let search = search::Search::new(&editor, &preview, &preview_scroll, rich.clone(), mode.clone());

        // Search floats over the top-right corner of the content, like an IDE find widget.
        search.bar.set_halign(gtk::Align::End);
        search.bar.set_valign(gtk::Align::Start);
        search.bar.add_css_class("floating-search");
        let content = gtk::Overlay::builder().child(&stack).build();
        content.add_overlay(&search.bar);
        toasts.set_child(Some(&content));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&banner);
        root.append(&toasts);

        let tab = Rc::new(Tab {
            root,
            window: RefCell::default(),
            stack,
            split_view,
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
        tab.connect_signals();
        tab.apply_theme();
        tab
    }

    fn connect_signals(self: &Rc<Self>) {
        self.buffer.connect_changed(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            move |_| {
                tab.debounce(|t| &t.render_timer, RENDER_DELAY_MS, |t| t.render());
                tab.debounce(|t| &t.save_timer, AUTOSAVE_DELAY_MS, |t| t.sync());
            }
        ));
        self.buffer.connect_modified_changed(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            move |_| tab.update_title()
        ));
        self.outline.connect_row_activated(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            move |_, row| tab.go_to_heading(row.index() as usize)
        ));
        self.banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            move |_| tab.reload_from_disk()
        ));
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            move |_| tab.apply_theme()
        ));
        self.root.connect_scale_factor_notify(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            move |_| {
                tab.rich.reset();
                tab.render();
            }
        ));
    }

    /// Save pending edits now; false, with the banner shown, when they can't be saved.
    fn flush(self: &Rc<Self>) -> bool {
        if self.buffer.is_modified() {
            self.sync();
        }
        if self.buffer.is_modified() {
            // Never drop unsaved edits silently: the banner explains how to resolve.
            self.banner.set_revealed(true);
            self.toast("Unsaved changes: reload or press Ctrl+S, then close again");
            return false;
        }
        true
    }

    /// The tab is closing: stop watching the file and drop the last strong reference.
    fn release(self: &Rc<Self>) {
        if let Some(monitor) = self.monitor.take() {
            monitor.cancel();
        }
        TABS.with_borrow_mut(|tabs| tabs.retain(|t| !Rc::ptr_eq(t, self)));
    }

    fn page(&self) -> Option<adw::TabPage> {
        let win = self.window.borrow().upgrade()?;
        let page = win.tab_view.page(&self.root);
        Some(page)
    }

    /// Bring this tab to the front of its window.
    fn select(&self) {
        if let (Some(win), Some(page)) = (self.window.borrow().upgrade(), self.page()) {
            win.tab_view.set_selected_page(&page);
            win.window.present();
        }
    }

    /// Run `f` once, `ms` after the last call for the same `slot`.
    fn debounce(
        self: &Rc<Self>,
        slot: fn(&Tab) -> &RefCell<Option<glib::SourceId>>,
        ms: u64,
        f: fn(&Rc<Tab>),
    ) {
        if let Some(id) = slot(self).take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if let Some(tab) = weak.upgrade() {
                // The source is finishing; forget it so nobody removes it twice.
                slot(&tab).take();
                f(&tab);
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
            scale: self.root.scale_factor(),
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
            return;
        }
        let parent = self.root.root().and_downcast::<gtk::Window>();
        if glib::Uri::peek_scheme(href).is_some() {
            gtk::UriLauncher::new(href).launch(parent.as_ref(), gio::Cancellable::NONE, |_| {});
        } else if let Some(dir) = self.base_dir() {
            let path = dir.join(href.split('#').next().unwrap_or(href));
            gtk::FileLauncher::new(Some(&gio::File::for_path(path))).launch(
                parent.as_ref(),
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

    /// File name (with • when unsaved) and its folder; None before a file is open.
    fn label(&self) -> Option<(String, String)> {
        let file = self.file.borrow().clone()?;
        let name = file.basename().map(|p| p.display().to_string()).unwrap_or_default();
        let dirty = if self.buffer.is_modified() { " •" } else { "" };
        let dir = file.parent().and_then(|p| p.path()).map(|p| p.display().to_string()).unwrap_or_default();
        let home = glib::home_dir().display().to_string();
        Some((format!("{name}{dirty}"), dir.replacen(&home, "~", 1)))
    }

    fn update_title(&self) {
        let Some((title, folder)) = self.label() else { return };
        if let Some(page) = self.page() {
            page.set_title(&title);
            page.set_tooltip(&glib::markup_escape_text(&folder));
        }
        if let Some(win) = self.window.borrow().upgrade() {
            win.refresh_title();
        }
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
