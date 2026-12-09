//! Rich-view block selection: drag across blocks (or Ctrl+A) to select whole blocks, Ctrl+C
//! copies their Markdown source. Selecting text inside a single block stays native.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, graphene};

use crate::render::Renderer;

const CLASS: &str = "block-selected";

pub struct BlockSelection {
    preview: gtk::Box,
    renderer: Rc<RefCell<Renderer>>,
    buffer: gtk::TextBuffer,
    /// Block under the last plain press: where a drag or Shift+click extends from.
    anchor: Cell<Option<usize>>,
    dragging: Cell<bool>,
    /// Selected blocks, inclusive, in document order.
    range: Cell<Option<(usize, usize)>>,
}

impl BlockSelection {
    /// `on_copy` gets the number of blocks copied.
    pub fn attach(
        preview: &gtk::Box,
        scroller: &gtk::ScrolledWindow,
        renderer: Rc<RefCell<Renderer>>,
        buffer: gtk::TextBuffer,
        on_copy: impl Fn(usize) + 'static,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            preview: preview.clone(),
            renderer,
            buffer,
            anchor: Cell::new(None),
            dragging: Cell::new(false),
            range: Cell::new(None),
        });
        // So Ctrl+C reaches us even when the press landed on something unfocusable (a picture).
        preview.set_focusable(true);

        // Capture phase + legacy controller: we watch the pointer without claiming it, so the
        // labels underneath keep their own text selection.
        let pointer = gtk::EventControllerLegacy::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        pointer.connect_event(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, event| {
                this.pointer(event);
                glib::Propagation::Proceed
            }
        ));
        preview.add_controller(pointer);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
                match key {
                    gdk::Key::a if ctrl => this.select_all(),
                    gdk::Key::c if ctrl && this.range.get().is_some() => on_copy(this.copy()),
                    gdk::Key::Escape if this.range.get().is_some() => this.clear(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        scroller.add_controller(keys);
        this
    }

    /// Drop the selection; the window calls this after each re-render (indices may have moved).
    pub fn clear(&self) {
        self.range.set(None);
        self.highlight();
    }

    fn pointer(&self, event: &gdk::Event) {
        match event.event_type() {
            gdk::EventType::ButtonPress => {
                if event.downcast_ref::<gdk::ButtonEvent>().map(|b| b.button()) != Some(gdk::BUTTON_PRIMARY) {
                    return;
                }
                let at = self.block_at(event);
                let shift = event.modifier_state().contains(gdk::ModifierType::SHIFT_MASK);
                match (shift, self.anchor.get(), at) {
                    (true, Some(anchor), Some(at)) => self.select(anchor, at),
                    _ => {
                        self.clear();
                        self.anchor.set(at);
                    }
                }
                self.dragging.set(true);
                if !self.preview.has_focus() {
                    self.preview.grab_focus();
                }
            }
            gdk::EventType::MotionNotify if self.dragging.get() => {
                if let (Some(anchor), Some(at)) = (self.anchor.get(), self.block_at(event)) {
                    // Inside the anchor block it is plain text selection; leaving it switches to blocks.
                    if at != anchor || self.range.get().is_some() {
                        self.select(anchor, at);
                    }
                }
            }
            gdk::EventType::ButtonRelease => self.dragging.set(false),
            _ => {}
        }
    }

    /// Index of the block under the event: the last block whose top is above the pointer.
    fn block_at(&self, event: &gdk::Event) -> Option<usize> {
        let (x, y) = event.position()?;
        let native = self.preview.native()?;
        let (tx, ty) = native.surface_transform();
        let point = graphene::Point::new((x - tx) as f32, (y - ty) as f32);
        let y = native.compute_point(&self.preview, &point)?.y();
        let mut found = None;
        for (i, block) in children(&self.preview).enumerate() {
            match block.compute_bounds(&self.preview) {
                Some(b) if b.y() > y => break,
                Some(_) => found = Some(i),
                None => {}
            }
        }
        // Above the first block (top padding) still means the first block.
        found.or_else(|| self.preview.first_child().map(|_| 0))
    }

    fn select(&self, a: usize, b: usize) {
        self.range.set(Some((a.min(b), a.max(b))));
        self.highlight();
    }

    fn select_all(&self) {
        let n = children(&self.preview).count();
        if n > 0 {
            self.select(0, n - 1);
        }
    }

    fn highlight(&self) {
        let range = self.range.get();
        for (i, block) in children(&self.preview).enumerate() {
            if range.is_some_and(|(lo, hi)| (lo..=hi).contains(&i)) {
                block.add_css_class(CLASS);
            } else {
                block.remove_css_class(CLASS);
            }
        }
    }

    /// Put the selected blocks' Markdown source on the clipboard; returns how many blocks.
    fn copy(&self) -> usize {
        let Some((lo, hi)) = self.range.get() else { return 0 };
        let (start, end) = self.buffer.bounds();
        let src = self.buffer.text(&start, &end, true);
        let renderer = self.renderer.borrow();
        let text = match (renderer.blocks.get(lo), renderer.blocks.get(hi)) {
            (Some(a), Some(b)) => src.get(a.start..b.end),
            _ => None,
        };
        let Some(text) = text else { return 0 };
        self.preview.clipboard().set_text(text.trim_end());
        hi - lo + 1
    }
}

fn children(parent: &gtk::Box) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(parent.first_child(), |w| w.next_sibling())
}
