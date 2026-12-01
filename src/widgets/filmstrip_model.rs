// SPDX-License-Identifier: GPL-3.0-or-later
//! A `gio::ListModel` for the filmstrip, fed by `LpFileModel`.
//!
//! `LpFileModel` is an `IndexMap` with a `changed` signal, not a
//! `GListModel`. This adapter keeps a `Vec<FilmstripItem>` in the same order
//! and translates the signal's `FileEvent`s into `items-changed` emissions.

use std::cell::{Cell, OnceCell, RefCell};
use std::marker::PhantomData;

use gio::prelude::*;
use gio::subclass::prelude::*;

use crate::deps::*;
use crate::file_model::{FileEvent, LpFileModel};

/// One row of the filmstrip: the file and its loaded thumbnail, if any.
mod item_imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::FilmstripItem)]
    pub struct FilmstripItem {
        #[property(get, construct_only)]
        pub(super) file: OnceCell<gio::File>,
        #[property(get, set = Self::set_paintable, nullable)]
        pub(super) paintable: RefCell<Option<gdk::Paintable>>,
        #[property(get, set = Self::set_failed)]
        pub(super) failed: Cell<bool>,
        #[property(get = Self::state)]
        pub(super) _state: PhantomData<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FilmstripItem {
        const NAME: &'static str = "GimageFilmstripItem";
        type Type = super::FilmstripItem;
    }

    #[glib::derived_properties]
    impl ObjectImpl for FilmstripItem {}

    impl FilmstripItem {
        fn set_paintable(&self, paintable: Option<gdk::Paintable>) {
            self.paintable.replace(paintable);
            self.obj().notify_state();
        }

        fn set_failed(&self, failed: bool) {
            if self.failed.get() == failed {
                return;
            }
            self.failed.set(failed);
            self.obj().notify_state();
        }

        fn state(&self) -> String {
            if self.failed.get() {
                "broken".to_string()
            } else if self.paintable.borrow().is_some() {
                "thumbnail".to_string()
            } else {
                "placeholder".to_string()
            }
        }
    }
}

glib::wrapper! {
    pub struct FilmstripItem(ObjectSubclass<item_imp::FilmstripItem>);
}

impl FilmstripItem {
    fn new(file: &gio::File) -> Self {
        glib::Object::builder().property("file", file).build()
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FilmstripModel {
        pub(super) items: RefCell<Vec<FilmstripItem>>,
        pub(super) file_model: OnceCell<LpFileModel>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FilmstripModel {
        const NAME: &'static str = "GimageFilmstripModel";
        type Type = super::FilmstripModel;
        type Interfaces = (gio::ListModel,);
    }

    impl ObjectImpl for FilmstripModel {}

    impl ListModelImpl for FilmstripModel {
        fn item_type(&self) -> glib::Type {
            FilmstripItem::static_type()
        }

        fn n_items(&self) -> u32 {
            self.items.borrow().len() as u32
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.items
                .borrow()
                .get(position as usize)
                .map(|item| item.clone().upcast())
        }
    }
}

glib::wrapper! {
    pub struct FilmstripModel(ObjectSubclass<imp::FilmstripModel>)
        @implements gio::ListModel;
}

impl FilmstripModel {
    /// Build an adapter over `file_model` and follow its changes.
    pub fn new(file_model: &LpFileModel) -> Self {
        let model: Self = glib::Object::new();
        model.imp().file_model.set(file_model.clone()).ok();

        let mut items = Vec::with_capacity(file_model.n_files());
        let mut file = file_model.first();
        while let Some(current) = file {
            items.push(FilmstripItem::new(&current));
            file = file_model.after(&current);
        }
        *model.imp().items.borrow_mut() = items;

        file_model.connect_changed(glib::clone!(
            #[weak]
            model,
            move |event| model.apply_file_event(event)
        ));

        model
    }

    pub fn position_of(&self, file: &gio::File) -> Option<u32> {
        let uri = file.uri();
        self.imp()
            .items
            .borrow()
            .iter()
            .position(|item| item.file().uri() == uri)
            .map(|position| position as u32)
    }

    pub fn item_for_uri(&self, uri: &str) -> Option<FilmstripItem> {
        self.imp()
            .items
            .borrow()
            .iter()
            .find(|item| item.file().uri().as_str() == uri)
            .cloned()
    }

    fn apply_file_event(&self, event: &FileEvent) {
        let file_model = self.imp().file_model.get().cloned();

        // Plan against the current state. Applying and emitting one change at a
        // time below keeps `n_items()` in step with every `items-changed`
        // signal, which GTK's list item manager requires.
        let changes = {
            let items = self.imp().items.borrow();
            plan_event(&items, event, |file| {
                file_model.as_ref().and_then(|model| model.index_of(file))
            })
        };

        for change in changes {
            {
                let mut items = self.imp().items.borrow_mut();
                apply_change(&mut items, &change);
            }
            let (position, removed, added) = change.signal();
            self.items_changed(position, removed, added);
        }
    }
}

/// One concrete change to the item list, and the signal that describes it.
#[derive(Debug, Clone)]
enum Change {
    Insert { index: usize, file: gio::File },
    Remove { index: usize },
}

impl Change {
    fn signal(&self) -> (u32, u32, u32) {
        match self {
            Self::Insert { index, .. } => (*index as u32, 0, 1),
            Self::Remove { index } => (*index as u32, 1, 0),
        }
    }
}

/// Plan the changes for one file-model event without touching the list.
///
/// `index_of` is `LpFileModel::index_of`; it is a closure so this logic can be
/// tested without a running `LpFileModel`.
fn plan_event(
    items: &[FilmstripItem],
    event: &FileEvent,
    index_of: impl Fn(&gio::File) -> Option<usize>,
) -> Vec<Change> {
    let mut changes = Vec::new();

    match event {
        FileEvent::New(uri) => {
            let file = gio::File::for_uri(uri);
            if items.iter().any(|item| item.file().equal(&file)) {
                return changes;
            }
            let Some(index) = index_of(&file) else {
                return changes;
            };
            let index = index.min(items.len());
            changes.push(Change::Insert { index, file });
        }
        FileEvent::Removed(uri) => {
            let Some(index) = position_of(items, uri) else {
                return changes;
            };
            changes.push(Change::Remove { index });
        }
        FileEvent::Moved(old_uri, new_uri) => {
            let removed = position_of(items, old_uri);
            if let Some(index) = removed {
                changes.push(Change::Remove { index });
            }

            let file = gio::File::for_uri(new_uri);
            if items.iter().any(|item| item.file().equal(&file)) {
                return changes;
            }
            if let Some(index) = index_of(&file) {
                let remaining = items.len() - if removed.is_some() { 1 } else { 0 };
                let index = index.min(remaining);
                changes.push(Change::Insert { index, file });
            }
        }
    }

    changes
}

fn apply_change(items: &mut Vec<FilmstripItem>, change: &Change) {
    match change {
        Change::Insert { index, file } => {
            items.insert(*index, FilmstripItem::new(file));
        }
        Change::Remove { index } => {
            items.remove(*index);
        }
    }
}

fn position_of(items: &[FilmstripItem], uri: &str) -> Option<usize> {
    items
        .iter()
        .position(|item| item.file().uri().as_str() == uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(uris: &[&str]) -> Vec<FilmstripItem> {
        uris.iter()
            .map(|uri| FilmstripItem::new(&gio::File::for_uri(uri)))
            .collect()
    }

    fn filenames(items: &[FilmstripItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| item.file().uri().to_string())
            .collect()
    }

    /// Apply an event the way the model does (one change, one signal) and
    /// check that the item count matches each signal at the moment it is sent.
    fn apply_with_checked_signals(
        items: &mut Vec<FilmstripItem>,
        event: &FileEvent,
        index_of: impl Fn(&gio::File) -> Option<usize>,
    ) -> Vec<(u32, u32, u32)> {
        let changes = plan_event(items, event, index_of);
        let mut signals = Vec::new();

        for change in changes {
            let before = items.len();
            apply_change(items, &change);
            let signal = change.signal();
            let expected = before - signal.1 as usize + signal.2 as usize;
            assert_eq!(
                items.len(),
                expected,
                "items-changed {signal:?} must describe the model at that moment"
            );
            signals.push(signal);
        }

        signals
    }

    #[test]
    fn inserting_a_file_uses_the_models_sorted_position() {
        let mut items = items(&["file:///a.jpg", "file:///c.jpg"]);
        let sorted = ["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"];

        let changes = apply_with_checked_signals(
            &mut items,
            &FileEvent::New("file:///b.jpg".to_string()),
            |file| sorted.iter().position(|uri| *uri == file.uri().as_str()),
        );

        assert_eq!(changes, vec![(1, 0, 1)]);
        assert_eq!(
            filenames(&items),
            ["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"]
        );
    }

    #[test]
    fn removing_a_file_reports_its_position() {
        let mut items = items(&["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"]);

        let changes = apply_with_checked_signals(
            &mut items,
            &FileEvent::Removed("file:///b.jpg".to_string()),
            |_| None,
        );

        assert_eq!(changes, vec![(1, 1, 0)]);
        assert_eq!(filenames(&items), ["file:///a.jpg", "file:///c.jpg"]);
    }

    #[test]
    fn renaming_a_file_removes_the_old_uri_and_inserts_the_new_one() {
        let mut items = items(&["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"]);
        let sorted = ["file:///a.jpg", "file:///c.jpg", "file:///z.jpg"];

        let changes = apply_with_checked_signals(
            &mut items,
            &FileEvent::Moved("file:///b.jpg".to_string(), "file:///z.jpg".to_string()),
            |file| sorted.iter().position(|uri| *uri == file.uri().as_str()),
        );

        assert_eq!(changes, vec![(1, 1, 0), (2, 0, 1)]);
        assert_eq!(
            filenames(&items),
            ["file:///a.jpg", "file:///c.jpg", "file:///z.jpg"]
        );
    }

    #[test]
    fn renaming_to_a_name_that_sorts_before_the_old_position() {
        let mut items = items(&["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"]);
        let sorted = ["file:///a.jpg", "file:///aa.jpg", "file:///b.jpg"];

        let changes = apply_with_checked_signals(
            &mut items,
            &FileEvent::Moved("file:///c.jpg".to_string(), "file:///aa.jpg".to_string()),
            |file| sorted.iter().position(|uri| *uri == file.uri().as_str()),
        );

        assert_eq!(changes, vec![(2, 1, 0), (1, 0, 1)]);
        assert_eq!(
            filenames(&items),
            ["file:///a.jpg", "file:///aa.jpg", "file:///b.jpg"]
        );
    }

    #[test]
    fn renaming_to_a_non_image_only_removes_the_old_row() {
        let mut items = items(&["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"]);

        let changes = apply_with_checked_signals(
            &mut items,
            &FileEvent::Moved("file:///b.jpg".to_string(), "file:///b.jpg.txt".to_string()),
            |_| None,
        );

        assert_eq!(changes, vec![(1, 1, 0)]);
        assert_eq!(filenames(&items), ["file:///a.jpg", "file:///c.jpg"]);
    }

    #[test]
    fn the_current_file_index_follows_the_catalog_order() {
        let items = items(&["file:///a.jpg", "file:///b.jpg", "file:///c.jpg"]);
        let current = gio::File::for_uri("file:///b.jpg");

        assert_eq!(
            items.iter().position(|item| item.file().equal(&current)),
            Some(1)
        );
        assert_eq!(position_of(&items, "file:///c.jpg"), Some(2));
        assert_eq!(position_of(&items, "file:///missing.jpg"), None);
    }
}
