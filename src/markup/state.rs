// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's markup document and its one history.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::LazyLock;

use glib::Properties;
use glib::prelude::*;
use glib::subclass::prelude::*;

use crate::deps::*;

use super::history::History;
use super::stroke::Stroke;

mod imp {
    use super::*;

    #[derive(Debug, Default, Properties)]
    #[properties(wrapper_type = super::MarkupState)]
    pub struct MarkupState {
        pub(super) history: RefCell<History<Stroke>>,
        #[property(get)]
        pub(super) has_marks: Cell<bool>,
        #[property(get)]
        pub(super) can_undo: Cell<bool>,
        #[property(get)]
        pub(super) can_redo: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MarkupState {
        const NAME: &'static str = "GimageMarkupState";
        type Type = super::MarkupState;
    }

    #[glib::derived_properties]
    impl ObjectImpl for MarkupState {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: LazyLock<Vec<glib::subclass::Signal>> =
                LazyLock::new(|| vec![glib::subclass::Signal::builder("changed").build()]);
            SIGNALS.as_ref()
        }
    }

    impl MarkupState {
        pub(super) fn update_properties(&self) {
            let history = self.history.borrow();
            let has_marks = !history.is_empty();
            let can_undo = history.can_undo();
            let can_redo = history.can_redo();
            drop(history);

            if self.has_marks.get() != has_marks {
                self.has_marks.set(has_marks);
                self.obj().notify_has_marks();
            }
            if self.can_undo.get() != can_undo {
                self.can_undo.set(can_undo);
                self.obj().notify_can_undo();
            }
            if self.can_redo.get() != can_redo {
                self.can_redo.set(can_redo);
                self.obj().notify_can_redo();
            }

            self.obj().emit_by_name::<()>("changed", &[]);
        }
    }
}

glib::wrapper! {
    pub struct MarkupState(ObjectSubclass<imp::MarkupState>);
}

impl Default for MarkupState {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl MarkupState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_stroke(&self, stroke: Stroke) {
        self.imp().history.borrow_mut().push(stroke);
        self.imp().update_properties();
    }

    pub fn erase(&self, indices: &BTreeSet<usize>) {
        if self.imp().history.borrow_mut().erase(indices) {
            self.imp().update_properties();
        }
    }

    pub fn undo(&self) {
        if self.imp().history.borrow_mut().undo() {
            self.imp().update_properties();
        }
    }

    pub fn redo(&self) {
        if self.imp().history.borrow_mut().redo() {
            self.imp().update_properties();
        }
    }

    pub fn visible_strokes(&self, erased: &BTreeSet<usize>) -> Vec<Stroke> {
        self.imp()
            .history
            .borrow()
            .items()
            .iter()
            .enumerate()
            .filter(|(index, _)| !erased.contains(index))
            .map(|(_, stroke)| stroke.clone())
            .collect()
    }

    pub fn strokes(&self) -> Vec<Stroke> {
        self.imp().history.borrow().items().to_vec()
    }
}
