//! Search / replace bar, working in all three modes.
use std::cell::{Cell, RefCell};
use std::iter::successors;
use std::ops::Range;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, graphene, pango};
use sourceview5::prelude::*;

use crate::{Mode, Rich};

const MATCH_BG: &str = "#fde68a";
const CURRENT_BG: &str = "#fb923c";
// Forced dark text keeps the yellow/orange highlights readable on a dark theme too.
const MATCH_FG: &str = "#1f2328";
const TAG: &str = "inkdown-search";
const TAG_CURRENT: &str = "inkdown-search-current";
/// Room kept between the current preview match and the viewport edge.
const MARGIN: f64 = 80.0;

/// A preview widget with searchable text: a Label or a code TextView.
struct Holder {
    widget: gtk::Widget,
    text: String,
    /// Index of the preview's top-level child (a renderer block); 0 for the continuous view.
    block: usize,
}

/// A match in the preview, in document order.
struct Hit {
    holder: usize,
    range: Range<usize>,
    /// Ordinal of this match within its block, used to find it again in the source.
    k: usize,
}

pub struct Search {
    /// Floated by the window over the content's top-right corner.
    pub bar: gtk::SearchBar,
    entry: gtk::SearchEntry,
    count: gtk::Label,
    case: gtk::ToggleButton,
    revealer: gtk::Revealer,
    replace_entry: gtk::Entry,
    editor: sourceview5::View,
    buffer: sourceview5::Buffer,
    settings: sourceview5::SearchSettings,
    context: sourceview5::SearchContext,
    /// A Box of blocks, or the continuous view's TextView.
    preview: gtk::Widget,
    scroller: gtk::ScrolledWindow,
    rich: Rich,
    mode: Rc<Cell<Mode>>,
    holders: RefCell<Vec<Holder>>,
    hits: RefCell<Vec<Hit>>,
    /// Index into `hits` of the current match (Rich mode).
    current: Cell<usize>,
}

impl Search {
    pub fn new(
        editor: &sourceview5::View,
        preview: &gtk::Widget,
        preview_scroller: &gtk::ScrolledWindow,
        rich: Rich,
        mode: Rc<Cell<Mode>>,
    ) -> Rc<Self> {
        let entry = gtk::SearchEntry::builder()
            .search_delay(50)
            .placeholder_text("Find")
            .hexpand(true)
            .build();
        let icon_button = |icon: &str, name: &str| {
            let b = gtk::Button::builder().icon_name(icon).tooltip_text(name).build();
            b.update_property(&[gtk::accessible::Property::Label(name)]);
            b
        };
        let up = icon_button("go-up-symbolic", "Previous match");
        let down = icon_button("go-down-symbolic", "Next match");
        let count = gtk::Label::new(None);
        count.add_css_class("dim-label");
        let case = gtk::ToggleButton::builder().label("Aa").tooltip_text("Match case").build();
        case.update_property(&[gtk::accessible::Property::Label("Match case")]);
        let find_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        find_row.append(&entry);
        find_row.append(&up);
        find_row.append(&down);
        find_row.append(&count);
        find_row.append(&case);

        let replace_entry = gtk::Entry::builder().placeholder_text("Replace").hexpand(true).build();
        let replace_button = gtk::Button::with_label("Replace");
        let replace_all_button = gtk::Button::with_label("Replace All");
        let replace_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        replace_row.append(&replace_entry);
        replace_row.append(&replace_button);
        replace_row.append(&replace_all_button);
        let revealer = gtk::Revealer::builder().child(&replace_row).build();

        let rows = gtk::Box::new(gtk::Orientation::Vertical, 6);
        rows.append(&find_row);
        rows.append(&revealer);
        let bar = gtk::SearchBar::builder().child(&rows).build();
        bar.connect_entry(&entry);

        let buffer: sourceview5::Buffer =
            editor.buffer().downcast().expect("editor has a sourceview buffer");
        let settings = sourceview5::SearchSettings::builder()
            .wrap_around(true)
            .regex_enabled(false)
            .build();
        let context = sourceview5::SearchContext::new(&buffer, Some(&settings));
        context.set_highlight(false);

        let this = Rc::new(Self {
            bar,
            entry,
            count,
            case,
            revealer,
            replace_entry,
            editor: editor.clone(),
            buffer,
            settings,
            context,
            preview: preview.clone(),
            scroller: preview_scroller.clone(),
            rich,
            mode,
            holders: RefCell::default(),
            hits: RefCell::default(),
            current: Cell::new(0),
        });

        this.entry.connect_search_changed(glib::clone!(#[weak] this, move |_| this.on_changed()));
        this.entry.connect_next_match(glib::clone!(#[weak] this, move |_| this.next()));
        this.entry.connect_previous_match(glib::clone!(#[weak] this, move |_| this.prev()));
        up.connect_clicked(glib::clone!(#[weak] this, move |_| this.prev()));
        down.connect_clicked(glib::clone!(#[weak] this, move |_| this.next()));
        this.case.connect_toggled(glib::clone!(#[weak] this, move |_| this.on_changed()));
        replace_button.connect_clicked(glib::clone!(#[weak] this, move |_| this.replace()));
        replace_all_button.connect_clicked(glib::clone!(#[weak] this, move |_| {
            let _ = this.context.replace_all(&this.replace_entry.text());
        }));
        this.context.connect_occurrences_count_notify(glib::clone!(
            #[weak] this,
            move |_| this.update_count()
        ));
        this.bar.connect_search_mode_enabled_notify(glib::clone!(#[weak] this, move |bar| {
            this.context.set_highlight(bar.is_search_mode());
            this.sync();
            this.refresh();
        }));

        // Capture phase: the entry's own text widget would otherwise swallow Enter.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak] this,
            #[upgrade_or] glib::Propagation::Proceed,
            move |_, key, _, state| {
                if !matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter) {
                    return glib::Propagation::Proceed;
                }
                if state.contains(gdk::ModifierType::SHIFT_MASK) {
                    this.prev();
                } else {
                    this.next();
                }
                glib::Propagation::Stop
            }
        ));
        this.entry.add_controller(keys);

        // GtkSearchBar only closes on Esc from the find entry; this covers the replace row and buttons.
        let esc = gtk::EventControllerKey::new();
        esc.connect_key_pressed(glib::clone!(
            #[weak] this,
            #[upgrade_or] glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                this.bar.set_search_mode(false);
                if this.mode.get() == Mode::Rich {
                    this.preview.grab_focus();
                } else {
                    this.editor.grab_focus();
                }
                glib::Propagation::Stop
            }
        ));
        this.bar.add_controller(esc);

        this
    }

    /// Ctrl+F (replace = false) / Ctrl+H (replace = true): show the bar, focus the entry.
    pub fn open(&self, replace: bool) {
        // In Rich mode the editor is hidden, so its selection would be a stale surprise.
        if self.mode.get() != Mode::Rich
            && let Some((s, e)) = self.buffer.selection_bounds()
        {
            let selected = self.buffer.text(&s, &e, false);
            if selected.len() <= 100 && !selected.contains('\n') {
                self.entry.set_text(&selected);
            }
        }
        self.revealer.set_reveal_child(replace);
        self.bar.set_search_mode(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    pub fn next(&self) {
        self.step(true);
    }

    pub fn prev(&self) {
        self.step(false);
    }

    /// Called by the window after every preview re-render and after a mode switch.
    pub fn refresh(&self) {
        let open = self.bar.is_search_mode();
        if !open && self.holders.borrow().is_empty() {
            return; // closed, and nothing left painted in the preview
        }
        let mut holders = Vec::new();
        // shortcut: in the continuous view, text inside embedded tables isn't searched; walk the view's anchored children to add it.
        let roots: Vec<gtk::Widget> = if self.preview.is::<gtk::TextView>() {
            vec![self.preview.clone()]
        } else {
            successors(self.preview.first_child(), |c| c.next_sibling()).collect()
        };
        for (block, child) in roots.iter().enumerate() {
            collect(child, block, &mut holders);
        }
        let query = self.entry.text();
        let mut hits: Vec<Hit> = Vec::new();
        if open && self.mode.get() != Mode::Text {
            for (i, h) in holders.iter().enumerate() {
                for range in find_all(&h.text, &query, self.case.is_active()) {
                    let k = match hits.last() {
                        Some(last) if holders[last.holder].block == h.block => last.k + 1,
                        _ => 0,
                    };
                    hits.push(Hit { holder: i, range, k });
                }
            }
        }
        self.current.set(self.current.get().min(hits.len().saturating_sub(1)));
        let n = holders.len();
        *self.hits.borrow_mut() = hits;
        *self.holders.borrow_mut() = holders;
        for i in 0..n {
            self.paint(i);
        }
        if !open {
            self.holders.borrow_mut().clear();
        }
        self.update_count();
    }

    fn on_changed(&self) {
        self.sync();
        self.current.set(0);
        self.refresh();
        if self.entry.text().is_empty() {
            return;
        }
        if self.mode.get() == Mode::Rich {
            self.reveal();
        } else {
            // From the selection start, so a match that is already selected stays selected.
            let (s, _) = self.selection();
            self.jump(&s, true);
        }
    }

    fn sync(&self) {
        let query = self.entry.text();
        let on = self.bar.is_search_mode() && !query.is_empty();
        self.settings.set_search_text(on.then_some(query.as_str()));
        self.settings.set_case_sensitive(self.case.is_active());
    }

    fn step(&self, forward: bool) {
        if self.mode.get() != Mode::Rich {
            let (s, e) = self.selection();
            return self.jump(if forward { &e } else { &s }, forward);
        }
        let n = self.hits.borrow().len();
        if n == 0 {
            return;
        }
        let old = self.current.get();
        self.current.set(if forward { (old + 1) % n } else { (old + n - 1) % n });
        let holder = |i: usize| self.hits.borrow()[i].holder;
        self.paint(holder(old));
        self.paint(holder(self.current.get()));
        self.reveal();
        self.update_count();
    }

    fn jump(&self, from: &gtk::TextIter, forward: bool) {
        let found = if forward { self.context.forward(from) } else { self.context.backward(from) };
        if let Some((s, e, _)) = found {
            self.buffer.select_range(&s, &e);
            self.editor.scroll_to_mark(&self.buffer.get_insert(), 0.25, false, 0.0, 0.0);
        }
        self.update_count();
    }

    fn selection(&self) -> (gtk::TextIter, gtk::TextIter) {
        self.buffer.selection_bounds().unwrap_or_else(|| {
            let cursor = self.buffer.iter_at_mark(&self.buffer.get_insert());
            (cursor, cursor)
        })
    }

    fn update_count(&self) {
        let text = if self.entry.text().is_empty() {
            String::new()
        } else if self.mode.get() == Mode::Rich {
            match self.hits.borrow().len() {
                0 => "No results".into(),
                n => format!("{} of {n}", self.current.get() + 1),
            }
        } else {
            let n = self.context.occurrences_count();
            if n < 0 {
                return; // still scanning; the count notify calls us again
            }
            let (s, e) = self.selection();
            match n {
                0 => "No results".into(),
                n => format!("{} of {n}", self.context.occurrence_position(&s, &e).max(0)),
            }
        };
        self.count.set_text(&text);
    }

    /// (Re)apply highlights to holder `i`; also clears them when it has no hits.
    fn paint(&self, i: usize) {
        let hits = self.hits.borrow();
        let holder = &self.holders.borrow()[i];
        let (a, b) = (
            hits.partition_point(|h| h.holder < i),
            hits.partition_point(|h| h.holder <= i),
        );
        let current = (self.mode.get() == Mode::Rich).then(|| self.current.get());
        let spans = (a..b).map(|j| (hits[j].range.clone(), Some(j) == current));

        if let Some(label) = holder.widget.downcast_ref::<gtk::Label>() {
            if a == b {
                if label.attributes().is_some() {
                    label.set_attributes(None);
                }
                return;
            }
            let list = pango::AttrList::new();
            let color = |hex| pango::Color::parse(hex).expect("valid colour constant");
            let fg = color(MATCH_FG);
            for (range, is_current) in spans {
                let bg = color(if is_current { CURRENT_BG } else { MATCH_BG });
                for mut attr in [
                    pango::AttrColor::new_background(bg.red(), bg.green(), bg.blue()),
                    pango::AttrColor::new_foreground(fg.red(), fg.green(), fg.blue()),
                ] {
                    attr.set_start_index(range.start as u32);
                    attr.set_end_index(range.end as u32);
                    list.insert(attr);
                }
            }
            label.set_attributes(Some(&list));
        } else if let Some(view) = holder.widget.downcast_ref::<gtk::TextView>() {
            let buf = view.buffer();
            let table = buf.tag_table();
            if a == b && table.lookup(TAG).is_none() {
                return;
            }
            let tag = |name: &str, bg: &str| {
                let t = table.lookup(name).unwrap_or_else(|| {
                    let t = gtk::TextTag::builder()
                        .name(name)
                        .background(bg)
                        .foreground(MATCH_FG)
                        .build();
                    table.add(&t);
                    t
                });
                // Stay above syntax-highlighting tags, which may be created after ours.
                t.set_priority(table.size() - 1);
                t
            };
            let (all, cur) = (tag(TAG, MATCH_BG), tag(TAG_CURRENT, CURRENT_BG));
            let (start, end) = buf.bounds();
            buf.remove_tag(&all, &start, &end);
            buf.remove_tag(&cur, &start, &end);
            let at = |byte| buf.iter_at_offset(char_offset(&holder.text, byte));
            for (range, is_current) in spans {
                let tag = if is_current { &cur } else { &all };
                buf.apply_tag(tag, &at(range.start), &at(range.end));
            }
        }
    }

    /// Scroll the preview so the current match (not just its widget) is visible:
    /// a code block or paragraph can be taller than the viewport.
    fn reveal(&self) {
        let hits = self.hits.borrow();
        let holders = self.holders.borrow();
        let Some(hit) = hits.get(self.current.get()) else { return };
        let holder = &holders[hit.holder];
        let (y, height) = if let Some(label) = holder.widget.downcast_ref::<gtk::Label>() {
            let r = label.layout().index_to_pos(hit.range.start as i32);
            (label.layout_offsets().1 + r.y() / pango::SCALE, r.height() / pango::SCALE)
        } else if let Some(view) = holder.widget.downcast_ref::<gtk::TextView>() {
            let iter = view.buffer().iter_at_offset(char_offset(&holder.text, hit.range.start));
            let r = view.iter_location(&iter);
            (view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, r.y()).1, r.height())
        } else {
            return;
        };
        let point = graphene::Point::new(0.0, y as f32);
        let Some(p) = holder.widget.compute_point(&self.scroller, &point) else { return };
        // `p` is in viewport coordinates, so 0..page_size is what's on screen.
        let adj = self.scroller.vadjustment();
        let top = p.y() as f64 - MARGIN;
        let bottom = p.y() as f64 + height as f64 + MARGIN;
        if top < 0.0 {
            adj.set_value(adj.value() + top);
        } else if bottom > adj.page_size() {
            adj.set_value(adj.value() + bottom - adj.page_size());
        }
    }

    fn replace(&self) {
        let with = self.replace_entry.text();
        if self.mode.get() != Mode::Rich {
            let (mut s, mut e) = self.selection();
            // Only a known match: `replace` on a non-match fails without a GError.
            if self.context.occurrence_position(&s, &e) > 0
                && self.context.replace(&mut s, &mut e, &with).is_ok()
            {
                self.buffer.place_cursor(&e);
            }
            return self.next();
        }

        let hit = self.hits.borrow().get(self.current.get()).map(|h| (h.holder, h.k, h.range.clone()));
        let Some((holder, k, range)) = hit else { return };
        let src = self.buffer.text(&self.buffer.start_iter(), &self.buffer.end_iter(), true);
        let needle = self.entry.text();
        let m = match &self.rich {
            // Each rendered char maps to the source; only plain text maps exactly, and the
            // match must read the same there (so not across **bold** or an escape).
            Rich::Flow(flow) => {
                let text = &self.holders.borrow()[holder].text;
                let (a, b) = (char_offset(text, range.start), char_offset(text, range.end));
                let Some(m) = flow.source_range(a, b) else { return self.next() };
                let found = src.get(m.clone()).map(|s| find_all(s, &needle, self.case.is_active()));
                if !matches!(found.as_deref(), Some([r]) if *r == (0..m.len())) {
                    return self.next();
                }
                m
            }
            // The k-th match of the current block in the preview is taken to be the k-th
            // match in that block's source.
            Rich::Blocks { renderer, .. } => {
                let block = self.holders.borrow()[holder].block;
                let Some(range) = renderer.borrow().blocks.get(block).cloned() else { return };
                // `get` also guards against block ranges that are stale until the next render.
                let Some(block_src) = src.get(range.clone()) else { return };
                let found = find_all(block_src, &needle, self.case.is_active());
                let Some(m) = found.get(k).or(found.first()) else { return };
                range.start + m.start..range.start + m.end
            }
        };
        let (a, b) = (char_offset(&src, m.start), char_offset(&src, m.end));
        self.buffer.begin_user_action();
        let (mut s, mut e) = (self.buffer.iter_at_offset(a), self.buffer.iter_at_offset(b));
        self.buffer.delete(&mut s, &mut e);
        self.buffer.insert(&mut s, &with);
        self.buffer.end_user_action();
    }
}

/// Push the text holders under `widget`, in document order. TextViews are leaves.
fn collect(widget: &gtk::Widget, block: usize, out: &mut Vec<Holder>) {
    if !widget.is_visible() {
        return;
    }
    let text = if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        label.text().into()
    } else if let Some(view) = widget.downcast_ref::<gtk::TextView>() {
        let buf = view.buffer();
        // slice, not text: it keeps U+FFFC for embedded widgets, so char offsets match the buffer's.
        buf.slice(&buf.start_iter(), &buf.end_iter(), true).into()
    } else {
        for child in successors(widget.first_child(), |c| c.next_sibling()) {
            collect(&child, block, out);
        }
        return;
    };
    out.push(Holder { widget: widget.clone(), text, block });
}

/// Byte ranges of every non-overlapping match of `needle` in `hay`.
pub fn find_all(hay: &str, needle: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return hay.match_indices(needle).map(|(i, m)| i..i + m.len()).collect();
    }
    // Compare lowercased chars while walking the original, so ranges are in `hay`'s
    // own bytes even when lowercasing changes lengths (ẞ → ß, İ → i̇).
    let needle: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let mut out = Vec::new();
    let mut free_from = 0;
    for (i, _) in hay.char_indices() {
        if i < free_from {
            continue;
        }
        if let Some(len) = lowercase_prefix(&hay[i..], &needle) {
            out.push(i..i + len);
            free_from = i + len;
        }
    }
    out
}

/// Byte length of the prefix of `s` whose lowercase is exactly `needle`, if any.
fn lowercase_prefix(s: &str, needle: &[char]) -> Option<usize> {
    let mut k = 0;
    for (i, c) in s.char_indices() {
        for l in c.to_lowercase() {
            if needle.get(k) != Some(&l) {
                return None;
            }
            k += 1;
        }
        if k == needle.len() {
            return Some(i + c.len_utf8());
        }
    }
    None
}

/// Char offset (what GtkTextBuffer counts) of byte offset `byte` in `s`.
fn char_offset(s: &str, byte: usize) -> i32 {
    s[..byte].chars().count() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_sensitive() {
        assert_eq!(find_all("Foo foo FOO", "foo", true), vec![4..7]);
        assert_eq!(find_all("École école", "école", true), vec![7..13]);
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(find_all("Foo foo FOO", "foo", false), vec![0..3, 4..7, 8..11]);
        assert_eq!(find_all("École école", "ÉCOLE", false), vec![0..6, 7..13]);
    }

    #[test]
    fn lowercase_changing_byte_length() {
        // ẞ is 3 bytes, its lowercase ß is 2.
        assert_eq!(find_all("STRAẞE straße", "straße", false), vec![0..8, 9..16]);
        // İ is 2 bytes, its lowercase i̇ is 3: later offsets must not shift.
        assert_eq!(find_all("İx x", "X", false), vec![2..3, 4..5]);
        // Kelvin sign (3 bytes) lowercases to a plain k.
        assert_eq!(find_all("\u{212A}m km", "KM", false), vec![0..4, 5..7]);
        // Simple lowercasing, not full case folding: ß does not match "ss".
        assert!(find_all("Straße", "STRASSE", false).is_empty());
    }

    #[test]
    fn ranges_on_char_boundaries() {
        let hay = "ẞß İi̇ éÉ aA €";
        for needle in ["ß", "i", "é", "a", "€", " "] {
            for r in find_all(hay, needle, false) {
                let ok = hay.is_char_boundary(r.start) && hay.is_char_boundary(r.end);
                assert!(ok, "{needle:?} {r:?}");
            }
        }
    }

    #[test]
    fn non_overlapping() {
        assert_eq!(find_all("aaaa", "aa", true), vec![0..2, 2..4]);
        assert_eq!(find_all("aaaaa", "AA", false), vec![0..2, 2..4]);
    }

    #[test]
    fn empty_needle() {
        assert!(find_all("abc", "", true).is_empty());
        assert!(find_all("abc", "", false).is_empty());
        assert!(find_all("", "a", false).is_empty());
    }

    #[test]
    fn byte_to_char_offset() {
        let s = "aé€b"; // 1 + 2 + 3 + 1 bytes
        let got: Vec<i32> = [0, 1, 3, 6, 7].into_iter().map(|b| char_offset(s, b)).collect();
        assert_eq!(got, vec![0, 1, 2, 3, 4]);
    }
}
