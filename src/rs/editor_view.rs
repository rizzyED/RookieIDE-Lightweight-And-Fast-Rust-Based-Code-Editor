use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gdk::RGBA;
use glib::subclass::prelude::*;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use sourceview5::prelude::*;
use sourceview5::subclass::prelude::*;

type ActivateCallback = Rc<dyn Fn(i32, u32, i32)>;

#[derive(Default)]
struct GutterState {
    selected_start: i32,
    selected_end: i32,
    error_lines: HashSet<i32>,
    label_lines: HashSet<i32>,
    on_activate: Option<ActivateCallback>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct RookieGutterRenderer {
        pub(super) state: RefCell<GutterState>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RookieGutterRenderer {
        const NAME: &'static str = "RookieGutterRenderer";
        type Type = super::RookieGutterRenderer;
        type ParentType = sourceview5::GutterRenderer;
    }

    impl ObjectImpl for RookieGutterRenderer {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_size_request(8, -1);
            self.obj().set_xpad(1);
        }
    }

    impl WidgetImpl for RookieGutterRenderer {}

    impl GutterRendererImpl for RookieGutterRenderer {
        fn query_activatable(&self, _iter: &gtk::TextIter, _area: &gdk::Rectangle) -> bool {
            true
        }

        fn activate(
            &self,
            iter: &gtk::TextIter,
            _area: &gdk::Rectangle,
            button: u32,
            _state: gdk::ModifierType,
            n_presses: i32,
        ) {
            // Clone the callback out so the state isn't borrowed while it runs; the
            // callback may call back into set_*_lines().
            let cb = self.state.borrow().on_activate.clone();
            if let Some(cb) = cb {
                cb(iter.line(), button, n_presses);
            }
        }

        fn snapshot_line(
            &self,
            snapshot: &gtk::Snapshot,
            lines: &sourceview5::GutterLines,
            line: u32,
        ) {
            let w = self.obj().width() as f32;
            if w <= 0.0 {
                return;
            }

            let line_i = line as i32;
            let state = self.state.borrow();
            let is_error = state.error_lines.contains(&line_i);
            let is_selected = line_i >= state.selected_start && line_i <= state.selected_end;
            let is_labeled = state.label_lines.contains(&line_i);
            drop(state);

            if !is_error && !is_selected && !is_labeled {
                return;
            }

            let (y, h) = lines.line_yrange(line, sourceview5::GutterRendererAlignmentMode::Cell);
            if h <= 0 {
                return;
            }

            let y_f = y as f32;
            let h_f = h as f32;

            if is_error {
                let err_bg = RGBA::new(0.75, 0.11, 0.16, 0.90);
                snapshot.append_color(
                    &err_bg,
                    &graphene::Rect::new(0.0, y_f, w, h_f),
                );
            } else if is_selected {
                let sel_bg = RGBA::new(0.17, 0.36, 0.56, 0.85);
                snapshot.append_color(
                    &sel_bg,
                    &graphene::Rect::new(0.0, y_f, w, h_f),
                );
            }

            if is_labeled {
                let lbl_color = RGBA::new(0.90, 0.75, 0.48, 1.0);
                let marker_h = (h_f - 4.0).clamp(4.0, 12.0);
                let marker_y = y_f + (h_f - marker_h) * 0.5;
                let marker_w = (w - 2.0).max(3.0);
                snapshot.append_color(
                    &lbl_color,
                    &graphene::Rect::new(1.0, marker_y, marker_w, marker_h),
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct RookieGutterRenderer(ObjectSubclass<imp::RookieGutterRenderer>)
        @extends sourceview5::GutterRenderer, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl RookieGutterRenderer {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_selected_lines(&self, start: i32, end: i32) {
        let (s, e) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let mut st = self.imp().state.borrow_mut();
        if st.selected_start != s || st.selected_end != e {
            st.selected_start = s;
            st.selected_end = e;
            drop(st);
            self.queue_draw();
        }
    }

    pub fn set_error_lines(&self, lines: HashSet<i32>) {
        self.replace_line_set(|st| &mut st.error_lines, lines);
    }

    pub fn set_label_lines(&self, lines: HashSet<i32>) {
        self.replace_line_set(|st| &mut st.label_lines, lines);
    }

    pub fn set_on_activate<F: Fn(i32, u32, i32) + 'static>(&self, cb: F) {
        self.imp().state.borrow_mut().on_activate = Some(Rc::new(cb));
    }

    /// Swaps in a new line set and redraws, but only if it actually changed.
    fn replace_line_set(
        &self,
        select: fn(&mut GutterState) -> &mut HashSet<i32>,
        lines: HashSet<i32>,
    ) {
        let mut st = self.imp().state.borrow_mut();
        let slot = select(&mut st);
        if *slot != lines {
            *slot = lines;
            drop(st);
            self.queue_draw();
        }
    }
}

impl Default for RookieGutterRenderer {
    fn default() -> Self {
        Self::new()
    }
}
