// SPDX-License-Identifier: GPL-3.0-or-later
//! The filmstrip: a horizontal row of thumbnails above the image.

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::Properties;

use super::filmstrip_model::{FilmstripItem, FilmstripModel};
use super::filmstrip_thumbnails;
use super::filmstrip_thumbnails::{ThumbnailError, ThumbnailImage};
use crate::application::LpApplication;
use crate::deps::*;
use crate::file_model::LpFileModel;

/// Cell edge in logical pixels at 100 %.
const CELL_SIZE: i32 = 72;
/// Gap between cells in logical pixels at 100 % (from the strip's CSS).
const CELL_SPACING: i32 = 6;
/// Horizontal padding of the strip in logical pixels at 100 % (from its CSS).
const STRIP_PADDING: i32 = 12;
/// Cell inner padding in logical pixels at 100 % (from the strip's CSS).
const CELL_PADDING: i32 = 3;
/// Cell corner radius in logical pixels at 100 % (from the strip's CSS).
const CELL_RADIUS: i32 = 8;

/// The strip's sizes at one interface scale.
///
/// Every value is a multiple of the 100 % size, rounded independently. The
/// centring and thumbnail-range maths use the same numbers as the CSS, so a
/// scale change cannot leave the maths and the layout disagreeing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FilmstripMetrics {
    pub cell: i32,
    pub spacing: i32,
    pub padding: i32,
    pub cell_padding: i32,
    pub strip_height: i32,
}

impl FilmstripMetrics {
    pub fn for_scale(scale: f64) -> Self {
        let scaled = |base: i32| ((f64::from(base) * scale).round() as i32).max(1);
        let cell = scaled(CELL_SIZE);
        let padding = scaled(STRIP_PADDING);

        Self {
            cell,
            spacing: scaled(CELL_SPACING),
            padding,
            cell_padding: scaled(CELL_PADDING),
            strip_height: cell + 2 * padding,
        }
    }

    pub fn step(self) -> i32 {
        self.cell + self.spacing
    }
}

/// Thumbnails decoded at once.
const MAX_ACTIVE_THUMBNAILS: usize = 4;
/// Thumbnails kept in memory; older ones are reloaded from the disk cache.
const MAX_CACHED_THUMBNAILS: usize = 64;
/// Thumbnails requested either side of the current image.
const PREFETCH_RADIUS: u32 = 3;
/// Duration of the centring animation in milliseconds.
const CENTER_ANIMATION_DURATION: u32 = 250;

/// The strip's CSS for one set of metrics.
fn filmstrip_css(metrics: FilmstripMetrics) -> String {
    let radius = ((f64::from(CELL_RADIUS) * f64::from(metrics.cell) / f64::from(CELL_SIZE)).round()
        as i32)
        .max(1);
    let small_radius =
        ((5.0 * f64::from(metrics.cell) / f64::from(CELL_SIZE)).round() as i32).max(1);

    format!(
        "\
.filmstrip {{
    background-color: alpha(@window_bg_color, 0.92);
    border-bottom: 1px solid alpha(@borders, 0.5);
}}
window.gimage-window:not(.fullscreen) .filmstrip {{
    background-color: transparent;
}}
.filmstrip-list {{
    padding: {padding}px;
    border-spacing: {spacing}px;
    background: transparent;
}}
.filmstrip-cell {{
    min-width: {cell}px;
    min-height: {cell}px;
    border-radius: {radius}px;
    padding: {cell_padding}px;
    background-color: alpha(currentColor, 0.08);
}}
.filmstrip-cell.selected {{
    background-color: @accent_bg_color;
}}
.filmstrip-placeholder {{
    background-color: alpha(currentColor, 0.06);
    border-radius: {small_radius}px;
}}
.filmstrip-picture {{
    border-radius: {small_radius}px;
}}
",
        padding = metrics.padding,
        spacing = metrics.spacing,
        cell = metrics.cell,
        radius = radius,
        cell_padding = metrics.cell_padding,
        small_radius = small_radius,
    )
}

/// The adjustment value that puts `position`'s cell in the middle of the
/// viewport, clamped to the scroll range.
fn centre_value(
    position: u32,
    metrics: FilmstripMetrics,
    page_size: f64,
    lower: f64,
    upper: f64,
) -> f64 {
    let item_left = f64::from(metrics.padding) + f64::from(position) * f64::from(metrics.step());
    let centre = item_left + f64::from(metrics.cell) / 2.;
    let maximum = (upper - page_size).max(lower);
    (centre - page_size / 2.).clamp(lower, maximum)
}

/// The catalog positions whose thumbnails the strip wants: everything in the
/// horizontal viewport plus `PREFETCH_RADIUS` on each side.
fn visible_range(
    value: f64,
    page_size: f64,
    n_items: u32,
    metrics: FilmstripMetrics,
) -> Option<(u32, u32)> {
    if page_size <= 1. || n_items == 0 {
        return None;
    }

    let step = f64::from(metrics.step());
    let padding = f64::from(metrics.padding);
    let first = (((value - padding) / step).floor().max(0.)) as u32;
    let last = (((value + page_size - padding) / step).ceil().max(0.)) as u32;
    let first = first.saturating_sub(PREFETCH_RADIUS);
    let last = last
        .saturating_add(PREFETCH_RADIUS)
        .min(n_items.saturating_sub(1));

    Some((first, last))
}

#[derive(Clone)]
struct CellWidgets {
    list_item: glib::WeakRef<gtk::ListItem>,
    stack: gtk::Stack,
    picture: gtk::Picture,
}

struct QueuedThumbnail {
    item: FilmstripItem,
    generation: u64,
}

struct ActiveRequest<T> {
    id: u64,
    value: T,
}

/// The thumbnails currently being decoded, keyed by URI and tagged with a
/// request id. Cancelling drops the entry immediately; a late result whose id
/// no longer matches is discarded, so it can never overwrite a newer request
/// for the same file. Kept free of GTK types so it can be unit-tested.
struct RequestStore<T> {
    next_id: u64,
    entries: std::collections::HashMap<String, ActiveRequest<T>>,
}

impl<T> Default for RequestStore<T> {
    fn default() -> Self {
        Self {
            next_id: 0,
            entries: std::collections::HashMap::new(),
        }
    }
}

impl<T> RequestStore<T> {
    fn begin(&mut self, uri: &str, value: T) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.entries
            .insert(uri.to_string(), ActiveRequest { id, value });
        id
    }

    /// Remove an active request at once and return its value (the cancellable).
    fn cancel(&mut self, uri: &str) -> Option<T> {
        self.entries.remove(uri).map(|request| request.value)
    }

    /// Remove `id` if it is still the active request for `uri`.
    fn finish(&mut self, uri: &str, id: u64) -> bool {
        if self
            .entries
            .get(uri)
            .is_some_and(|request| request.id == id)
        {
            self.entries.remove(uri);
            true
        } else {
            false
        }
    }

    fn contains(&self, uri: &str) -> bool {
        self.entries.contains_key(uri)
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn keys(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.values().map(|request| &request.value)
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::LazyLock;

    use super::*;

    #[derive(Properties)]
    #[properties(wrapper_type = super::LpFilmstrip)]
    pub struct LpFilmstrip {
        #[property(get, set = Self::set_show_filmstrip, explicit_notify)]
        pub(super) show_filmstrip: Cell<bool>,
        #[property(get)]
        pub(super) available: Cell<bool>,
        #[property(get)]
        pub(super) shown: Cell<bool>,

        pub(super) scrolled: OnceCell<gtk::ScrolledWindow>,
        pub(super) revealer: OnceCell<gtk::Revealer>,
        pub(super) list_view: OnceCell<gtk::ListView>,
        pub(super) selection: OnceCell<gtk::SingleSelection>,
        pub(super) model: RefCell<Option<FilmstripModel>>,
        pub(super) current_file: RefCell<Option<gio::File>>,

        pub(super) overlay_mode: Cell<bool>,
        pub(super) overlay_offset: Cell<i32>,
        pub(super) settings_loaded: Cell<bool>,
        pub(super) style_installed: Cell<bool>,
        pub(super) metrics: Cell<FilmstripMetrics>,
        pub(super) style_provider: OnceCell<gtk::CssProvider>,
        pub(super) hovered: Cell<bool>,
        pub(super) last_width: Cell<i32>,
        pub(super) pending_center: Cell<Option<u32>>,
        pub(super) center_retry_scheduled: Cell<bool>,
        pub(super) content_change_scheduled: Cell<bool>,
        pub(super) recenter_scheduled: Cell<bool>,
        pub(super) settled_log_source: Cell<Option<glib::SourceId>>,

        pub(super) generation: Cell<u64>,
        pub(super) queue: RefCell<VecDeque<QueuedThumbnail>>,
        pub(super) active: RefCell<RequestStore<gio::Cancellable>>,
        pub(super) wanted: RefCell<HashSet<String>>,
        pub(super) cached: RefCell<VecDeque<String>>,

        pub(super) bindings: RefCell<HashMap<usize, Vec<glib::Binding>>>,
        pub(super) bound: RefCell<HashMap<usize, String>>,
        pub(super) cells: RefCell<HashMap<usize, CellWidgets>>,
        pub(super) center_animation: OnceCell<adw::TimedAnimation>,
    }

    impl Default for LpFilmstrip {
        fn default() -> Self {
            Self {
                show_filmstrip: Cell::new(true),
                available: Cell::new(false),
                shown: Cell::new(false),
                scrolled: OnceCell::new(),
                revealer: OnceCell::new(),
                list_view: OnceCell::new(),
                selection: OnceCell::new(),
                model: RefCell::new(None),
                current_file: RefCell::new(None),
                overlay_mode: Cell::new(false),
                overlay_offset: Cell::new(0),
                settings_loaded: Cell::new(false),
                style_installed: Cell::new(false),
                metrics: Cell::new(FilmstripMetrics::for_scale(1.0)),
                style_provider: OnceCell::new(),
                hovered: Cell::new(false),
                last_width: Cell::new(0),
                pending_center: Cell::new(None),
                center_retry_scheduled: Cell::new(false),
                content_change_scheduled: Cell::new(false),
                recenter_scheduled: Cell::new(false),
                settled_log_source: Cell::new(None),
                generation: Cell::new(0),
                queue: RefCell::new(VecDeque::new()),
                active: RefCell::new(RequestStore::default()),
                wanted: RefCell::new(HashSet::new()),
                cached: RefCell::new(VecDeque::new()),
                bindings: RefCell::new(HashMap::new()),
                bound: RefCell::new(HashMap::new()),
                cells: RefCell::new(HashMap::new()),
                center_animation: OnceCell::new(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LpFilmstrip {
        const NAME: &'static str = "LpFilmstrip";
        type Type = super::LpFilmstrip;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for LpFilmstrip {
        fn properties() -> &'static [glib::ParamSpec] {
            Self::derived_properties()
        }

        fn set_property(&self, id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            self.derived_set_property(id, value, pspec)
        }

        fn property(&self, id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            self.derived_property(id, pspec)
        }

        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: LazyLock<Vec<glib::subclass::Signal>> = LazyLock::new(|| {
                vec![
                    glib::subclass::Signal::builder("open-file")
                        .param_types([gio::File::static_type()])
                        .build(),
                ]
            });
            SIGNALS.as_ref()
        }

        fn constructed(&self) {
            let obj = self.obj();
            self.parent_constructed();

            obj.add_css_class("filmstrip");

            let metrics = FilmstripMetrics::for_scale(crate::ui_scale::current());
            self.metrics.set(metrics);

            if !self.style_installed.get() {
                self.style_installed.set(true);
                let provider = gtk::CssProvider::new();
                provider.load_from_string(&filmstrip_css(metrics));
                gtk::style_context_add_provider_for_display(
                    &obj.display(),
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
                self.style_provider.set(provider).ok();
            }

            let list_view = gtk::ListView::builder()
                .orientation(gtk::Orientation::Horizontal)
                .show_separators(false)
                .single_click_activate(true)
                .build();
            list_view.add_css_class("filmstrip-list");
            list_view.set_hexpand(true);
            // Fill, not Center: GtkWidget's allocation code measures a
            // HALIGN_FILL/VALIGN_CENTER child vertically for the allocated
            // width, and this horizontal list's minimum width is its whole
            // content width (gtk/gtkwidget.c:3961-3987). Filling avoids that
            // debug warning; the cells centre themselves.
            list_view.set_valign(gtk::Align::Fill);

            let selection = gtk::SingleSelection::builder()
                .autoselect(false)
                .can_unselect(false)
                .build();

            let factory = gtk::SignalListItemFactory::new();
            factory.connect_setup(glib::clone!(
                #[weak]
                obj,
                move |_, object| {
                    if let Some(list_item) = object.downcast_ref::<gtk::ListItem>() {
                        obj.imp().setup_cell(list_item);
                    }
                }
            ));
            factory.connect_bind(glib::clone!(
                #[weak]
                obj,
                move |_, object| {
                    if let Some(list_item) = object.downcast_ref::<gtk::ListItem>() {
                        obj.imp().bind_cell(list_item);
                    }
                }
            ));
            factory.connect_unbind(glib::clone!(
                #[weak]
                obj,
                move |_, object| {
                    if let Some(list_item) = object.downcast_ref::<gtk::ListItem>() {
                        obj.imp().unbind_cell(list_item);
                    }
                }
            ));
            factory.connect_teardown(glib::clone!(
                #[weak]
                obj,
                move |_, object| {
                    if let Some(list_item) = object.downcast_ref::<gtk::ListItem>() {
                        obj.imp().teardown_cell(list_item);
                    }
                }
            ));
            list_view.set_factory(Some(&factory));
            list_view.set_model(Some(&selection));

            // EXTERNAL keeps the strip scrollable without showing a scrollbar;
            // NEVER would give the list its full natural width and defeat
            // virtualisation.
            let scrolled = gtk::ScrolledWindow::builder()
                .child(&list_view)
                .hscrollbar_policy(gtk::PolicyType::External)
                .vscrollbar_policy(gtk::PolicyType::Never)
                .build();
            scrolled.add_css_class("filmstrip-scroller");
            scrolled.set_vexpand(false);
            scrolled.set_size_request(-1, self.metrics.get().strip_height);

            // A vertical wheel or touchpad scroll moves the strip, never the
            // image below it. Ctrl does nothing to the strip, and Alt (normally
            // caught by the window first) changes the interface scale.
            // Horizontal gestures stay with the scrolled window for kinetic
            // touch scrolling.
            let scroll_controller =
                gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            scroll_controller.connect_scroll(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |event, _, dy| {
                    match crate::scroll_route::intent(event.current_event_state()) {
                        crate::scroll_route::ScrollIntent::InterfaceScale => {
                            crate::ui_scale::scroll_step(dy, event.unit());
                            glib::Propagation::Stop
                        }
                        // Ctrl+scroll over the strip does nothing to the strip.
                        crate::scroll_route::ScrollIntent::Zoom => glib::Propagation::Stop,
                        crate::scroll_route::ScrollIntent::Pan => {
                            if let Some(scrolled) = obj.imp().scrolled.get() {
                                let adjustment = scrolled.hadjustment();
                                let step = f64::from(obj.imp().metrics.get().step());
                                adjustment.set_value(adjustment.value() + dy * step);
                            }
                            glib::Propagation::Stop
                        }
                    }
                }
            ));
            scrolled.add_controller(scroll_controller);

            let adjustment = scrolled.hadjustment();
            adjustment.connect_value_changed(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().refresh_visible_range()
            ));
            adjustment.connect_page_size_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.imp().refresh_visible_range();
                    obj.imp().apply_pending_center();
                }
            ));
            adjustment.connect_upper_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.imp().refresh_visible_range();
                    obj.imp().apply_pending_center();
                }
            ));

            let revealer = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::None)
                .overflow(gtk::Overflow::Hidden)
                .child(&scrolled)
                .build();
            obj.set_child(Some(&revealer));

            list_view.connect_activate(glib::clone!(
                #[weak]
                obj,
                move |_, position| obj.imp().activate_position(position)
            ));

            let motion = gtk::EventControllerMotion::new();
            motion.connect_enter(glib::clone!(
                #[weak]
                obj,
                move |_, _, _| obj.imp().hovered.set(true)
            ));
            motion.connect_leave(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().hovered.set(false)
            ));
            obj.add_controller(motion);

            obj.connect_map(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.imp().center_current(false);
                    // The first centre can run before the list knows its final
                    // upper bound; the same post-layout re-centre used after a
                    // rename fixes it.
                    obj.imp().schedule_recenter_after_content_change();
                    let obj = obj.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
                        obj.imp().log_settled_state()
                    });
                }
            ));

            self.scrolled.set(scrolled).ok();
            self.revealer.set(revealer).ok();
            self.list_view.set(list_view).ok();
            self.selection.set(selection).ok();

            obj.update_visibility();
        }
    }

    impl WidgetImpl for LpFilmstrip {
        fn root(&self) {
            self.parent_root();

            if self.settings_loaded.get() {
                return;
            }
            self.settings_loaded.set(true);

            let show = LpApplication::default()
                .settings()
                .boolean("show-filmstrip");

            if self.show_filmstrip.get() != show {
                self.show_filmstrip.set(show);
                self.obj().update_visibility();
                self.obj().notify_show_filmstrip();
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);

            if self.last_width.get() != width {
                self.last_width.set(width);
                if width > 0 && height > 0 {
                    self.center_current(false);
                    self.apply_pending_center();
                    self.refresh_visible_range();
                }
            }
        }
    }

    impl BinImpl for LpFilmstrip {}

    impl LpFilmstrip {
        fn set_show_filmstrip(&self, show: bool) {
            if self.show_filmstrip.get() == show {
                return;
            }

            self.show_filmstrip.set(show);
            self.obj().update_visibility();

            if self.settings_loaded.get()
                && let Err(error) = LpApplication::default()
                    .settings()
                    .set_boolean("show-filmstrip", show)
            {
                tracing::warn!("Failed to save show-filmstrip: {error}");
            }

            self.obj().notify_show_filmstrip();
        }

        fn setup_cell(&self, list_item: &gtk::ListItem) {
            let stack = gtk::Stack::new();
            stack.set_transition_type(gtk::StackTransitionType::Crossfade);
            stack.set_hexpand(true);
            stack.set_vexpand(true);

            let placeholder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            placeholder.add_css_class("filmstrip-placeholder");

            let picture = gtk::Picture::new();
            picture.set_content_fit(gtk::ContentFit::Contain);
            picture.set_can_shrink(true);
            picture.set_hexpand(true);
            picture.set_vexpand(true);
            picture.add_css_class("filmstrip-picture");

            let broken = gtk::Image::from_icon_name("image-missing-symbolic");
            broken.set_icon_size(gtk::IconSize::Large);
            broken.set_hexpand(true);
            broken.set_vexpand(true);

            stack.add_named(&placeholder, Some("placeholder"));
            stack.add_named(&picture, Some("thumbnail"));
            stack.add_named(&broken, Some("broken"));
            stack.set_visible_child_name("placeholder");

            let cell = gtk::Box::new(gtk::Orientation::Vertical, 0);
            cell.add_css_class("filmstrip-cell");
            cell.set_valign(gtk::Align::Center);
            cell.set_overflow(gtk::Overflow::Hidden);
            cell.append(&stack);

            list_item.set_child(Some(&cell));
            list_item.set_activatable(true);

            list_item.connect_selected_notify(glib::clone!(
                #[weak]
                cell,
                move |list_item| {
                    if list_item.is_selected() {
                        cell.add_css_class("selected");
                    } else {
                        cell.remove_css_class("selected");
                    }
                }
            ));

            self.cells.borrow_mut().insert(
                list_item.as_ptr() as usize,
                CellWidgets {
                    list_item: list_item.downgrade(),
                    stack,
                    picture,
                },
            );
        }

        fn bind_cell(&self, list_item: &gtk::ListItem) {
            let key = list_item.as_ptr() as usize;
            let Some(cell) = self.cells.borrow().get(&key).cloned() else {
                return;
            };
            let Some(item) = list_item.item().and_downcast::<FilmstripItem>() else {
                return;
            };

            let paintable_binding = item
                .bind_property("paintable", &cell.picture, "paintable")
                .sync_create()
                .build();
            let state_binding = item
                .bind_property("state", &cell.stack, "visible-child-name")
                .sync_create()
                .build();

            let old = self
                .bindings
                .borrow_mut()
                .insert(key, vec![paintable_binding, state_binding]);
            for binding in old.into_iter().flatten() {
                binding.unbind();
            }

            let uri = item.file().uri().to_string();
            self.bound.borrow_mut().insert(key, uri.clone());
            self.wanted.borrow_mut().insert(uri);
        }

        fn unbind_cell(&self, list_item: &gtk::ListItem) {
            let key = list_item.as_ptr() as usize;

            if let Some(bindings) = self.bindings.borrow_mut().remove(&key) {
                for binding in bindings {
                    binding.unbind();
                }
            }

            let uri = self.bound.borrow_mut().remove(&key);
            if let Some(uri) = uri {
                self.wanted.borrow_mut().remove(&uri);
                if !self
                    .bound
                    .borrow()
                    .values()
                    .any(|bound_uri| bound_uri == &uri)
                {
                    self.cancel_thumbnail(&uri);
                }
            }
        }

        fn teardown_cell(&self, list_item: &gtk::ListItem) {
            let key = list_item.as_ptr() as usize;
            self.cells.borrow_mut().remove(&key);
        }

        fn request_thumbnail(&self, item: &FilmstripItem) {
            let uri = item.file().uri().to_string();

            if item.paintable().is_some() || item.failed() {
                return;
            }
            if self.active.borrow().contains(&uri) {
                return;
            }
            if self
                .queue
                .borrow()
                .iter()
                .any(|queued| queued.item.file().uri().as_str() == uri)
            {
                return;
            }

            self.queue.borrow_mut().push_back(QueuedThumbnail {
                item: item.clone(),
                generation: self.generation.get(),
            });
            self.pump();
        }

        fn pump(&self) {
            loop {
                if self.active.borrow().len() >= MAX_ACTIVE_THUMBNAILS {
                    break;
                }

                let Some(job) = self.queue.borrow_mut().pop_front() else {
                    break;
                };
                if job.generation != self.generation.get() {
                    continue;
                }
                if job.item.paintable().is_some() || job.item.failed() {
                    continue;
                }

                let item = job.item;
                let uri = item.file().uri().to_string();
                let cancellable = gio::Cancellable::new();
                let request_id = self.active.borrow_mut().begin(&uri, cancellable.clone());

                glib::spawn_future_local(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        let file = item.file();
                        let result =
                            filmstrip_thumbnails::load_thumbnail(&file, &cancellable).await;
                        obj.thumbnail_ready(item, uri, request_id, result, cancellable);
                    }
                ));
            }
        }

        fn thumbnail_ready(
            &self,
            item: FilmstripItem,
            uri: String,
            request_id: u64,
            result: Result<ThumbnailImage, ThumbnailError>,
            cancellable: gio::Cancellable,
        ) {
            // A cancelled request was already dropped from `active`; its late
            // result must not touch the item. If a newer request for the same
            // URI is active, its id differs, so this one is discarded too.
            if !self.active.borrow_mut().finish(&uri, request_id) {
                return;
            }

            if !cancellable.is_cancelled() && !matches!(result, Err(ThumbnailError::Cancelled)) {
                match result {
                    Ok(image) => {
                        item.set_paintable(Some(image.into_texture().upcast::<gdk::Paintable>()));
                        self.remember_thumbnail(&uri);
                    }
                    Err(error) => {
                        tracing::debug!("Thumbnail failed for {uri}: {error}");
                        item.set_failed(true);
                    }
                }
            }

            self.pump();
        }

        fn remember_thumbnail(&self, uri: &str) {
            let mut cached = self.cached.borrow_mut();
            cached.push_back(uri.to_string());

            while cached.len() > MAX_CACHED_THUMBNAILS {
                let wanted = self.wanted.borrow();
                let Some(position) = cached
                    .iter()
                    .position(|cached_uri| !wanted.contains(cached_uri))
                else {
                    break;
                };
                drop(wanted);

                if let Some(old_uri) = cached.remove(position)
                    && let Some(item) = self
                        .model
                        .borrow()
                        .as_ref()
                        .and_then(|model| model.item_for_uri(&old_uri))
                {
                    item.set_paintable(None::<gdk::Paintable>);
                }
            }
        }

        fn cancel_thumbnail(&self, uri: &str) {
            // Drop the active entry immediately so scrolling back can start a
            // fresh request; a late result from this one is rejected by id.
            if let Some(cancellable) = self.active.borrow_mut().cancel(uri) {
                cancellable.cancel();
            }
            self.queue
                .borrow_mut()
                .retain(|queued| queued.item.file().uri().as_str() != uri);
            self.pump();
        }

        fn cancel_all_thumbnails(&self) {
            for cancellable in self.active.borrow().values() {
                cancellable.cancel();
            }
            self.active.borrow_mut().clear();
            self.queue.borrow_mut().clear();
        }

        /// Apply a new interface scale to the strip's cell sizes and geometry.
        pub(super) fn set_scale(&self, scale: f64) {
            let metrics = FilmstripMetrics::for_scale(scale);
            if self.metrics.get() == metrics {
                return;
            }

            self.metrics.set(metrics);

            if let Some(provider) = self.style_provider.get() {
                provider.load_from_string(&filmstrip_css(metrics));
            }
            if let Some(scrolled) = self.scrolled.get() {
                scrolled.set_size_request(-1, metrics.strip_height);
            }

            // The cell widths changed, so the list has to lay out again before
            // the centre can be exact. The content-change path already waits
            // for that layout; reuse it.
            self.center_current(false);
            self.schedule_recenter_after_content_change();
            self.refresh_visible_range();
            self.schedule_settled_log();

            tracing::debug!(
                "Filmstrip scale: {scale:.2}, cell={}, spacing={}, strip-height={}",
                metrics.cell,
                metrics.spacing,
                metrics.strip_height,
            );
        }

        pub(super) fn set_file_model(&self, file_model: &LpFileModel) {
            self.generation.set(self.generation.get().saturating_add(1));
            self.cancel_all_thumbnails();
            self.bound.borrow_mut().clear();
            self.wanted.borrow_mut().clear();
            self.cached.borrow_mut().clear();

            let model = FilmstripModel::new(file_model);
            model.connect_items_changed(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |_, _, _, _| obj.model_content_changed()
            ));
            self.model.replace(Some(model));

            let available = file_model.n_files() > 1;
            if self.available.get() != available {
                self.available.set(available);
                self.obj().notify_available();
            }
            let was_shown = self.shown.get();
            self.obj().update_visibility();

            if was_shown && self.shown.get() {
                self.attach_model();
            }
        }

        pub(super) fn attach_model(&self) {
            let Some(selection) = self.selection.get() else {
                return;
            };
            let Some(model) = self.model.borrow().clone() else {
                return;
            };

            selection.set_model(Some(&model));
            selection.set_selected(gtk::INVALID_LIST_POSITION);
            self.sync_current_file();
            self.refresh_visible_range();
        }

        pub(super) fn detach_model(&self) {
            if let Some(selection) = self.selection.get() {
                selection.set_model(None::<&FilmstripModel>);
            }
            self.bound.borrow_mut().clear();
            self.wanted.borrow_mut().clear();
            self.cancel_all_thumbnails();
        }

        pub(super) fn refresh_visible_range(&self) {
            if !self.shown.get() {
                return;
            }
            // A pending centre means the adjustment still describes the
            // pre-jump viewport. Requesting thumbnails for it would start
            // decodes for cells that are about to leave the screen.
            if self.pending_center.get().is_some() {
                return;
            }
            if self
                .center_animation
                .get()
                .is_some_and(|animation| animation.state() == adw::AnimationState::Playing)
            {
                return;
            }

            let Some(scrolled) = self.scrolled.get() else {
                return;
            };
            let adjustment = scrolled.hadjustment();
            let page_size = adjustment.page_size();
            if page_size <= 1. {
                return;
            }

            let Some(model) = self.model.borrow().clone() else {
                return;
            };
            if model.n_items() == 0 {
                return;
            }

            let Some((first, last)) = visible_range(
                adjustment.value(),
                page_size,
                model.n_items(),
                self.metrics.get(),
            ) else {
                return;
            };

            tracing::trace!(
                "Filmstrip visible range: value={:.1}, page-size={:.1}, items={first}..={last}",
                adjustment.value(),
                page_size,
            );

            let mut visible = HashSet::new();
            for index in first..=last {
                if let Some(item) = model.item(index).and_downcast::<FilmstripItem>() {
                    visible.insert(item.file().uri().to_string());
                }
            }

            // Drop work from the previous range before touching the active
            // requests: each cancel pumps the queue, and a stale entry left in
            // it would start a decode for a cell that is no longer visible.
            self.queue
                .borrow_mut()
                .retain(|queued| visible.contains(queued.item.file().uri().as_str()));

            let active: Vec<String> = self.active.borrow().keys();
            for uri in active {
                if !visible.contains(&uri) {
                    self.cancel_thumbnail(&uri);
                }
            }

            for index in first..=last {
                if let Some(item) = model.item(index).and_downcast::<FilmstripItem>() {
                    self.request_thumbnail(&item);
                }
            }
        }

        /// The strip model's own `items-changed`. The selection and the list
        /// have not seen this change yet: `GtkSingleSelection` connected its
        /// handler only in `attach_model`, after this one. Even reading the
        /// layout here would run GTK's list code on a half-updated tile tree,
        /// and setting the selection or calling `scroll_to` used to crash in
        /// `gtk_list_item_manager_ensure_items` (`gtk/gtklistitemmanager.c:1436`).
        /// Only `available` is kept in step at once; the rest is coalesced into
        /// one idle, after every handler of the change has run.
        fn model_content_changed(&self) {
            let available = self
                .model
                .borrow()
                .as_ref()
                .is_some_and(|model| model.n_items() > 1);

            if self.available.get() != available {
                self.available.set(available);
                self.obj().notify_available();
            }

            self.schedule_content_change();
            self.schedule_settled_log();
        }

        /// One idle for a whole model change: a rename is a removal plus an
        /// insertion, and acting on each would move the strip twice.
        fn schedule_content_change(&self) {
            if self.content_change_scheduled.replace(true) {
                return;
            }

            let obj = self.obj().clone();
            glib::idle_add_local_once(move || {
                obj.imp().content_change_scheduled.set(false);
                obj.imp().apply_content_change();
            });
        }

        /// The model change is over: the selection and the list have applied
        /// it and the tile tree is consistent, so the selection, the scroll
        /// position and the thumbnails may be updated.
        fn apply_content_change(&self) {
            self.obj().update_visibility();

            if !self.shown.get() || !self.available.get() {
                return;
            }

            // While the strip was hidden there is no model on the selection;
            // `attach_model` syncs once its own idle has run.
            let attached = self
                .selection
                .get()
                .is_some_and(|selection| selection.model().is_some());
            if !attached {
                return;
            }

            self.sync_current_file();
            self.refresh_visible_range();
            self.schedule_recenter_after_content_change();
        }

        /// `GtkListView` re-anchors the adjustment after the remove and insert
        /// of a rename, which can move a centred strip by half a cell or more.
        /// Re-centre once more, without animation, after that layout.
        fn schedule_recenter_after_content_change(&self) {
            if self.recenter_scheduled.replace(true) {
                return;
            }

            // One idle after the content change is still before the list's
            // next layout, where it restores the adjustment from its own
            // anchor. Wait for that layout, then centre without animation.
            let obj = self.obj().clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
                obj.imp().recenter_scheduled.set(false);
                obj.imp().center_current(false);
                // A centre whose item now sits just outside the viewport is
                // deferred; this applies it after the list has laid it out.
                obj.imp().apply_pending_center();
                obj.imp().refresh_visible_range();
            });
        }

        fn sync_current_file(&self) {
            let current = self.current_file.borrow().clone();
            self.set_current_file(current.as_ref());
        }

        pub(super) fn set_current_file(&self, file: Option<&gio::File>) {
            let Some(selection) = self.selection.get() else {
                return;
            };
            let Some(file) = file else {
                selection.set_selected(gtk::INVALID_LIST_POSITION);
                self.pending_center.set(None);
                return;
            };

            let position = self
                .model
                .borrow()
                .as_ref()
                .and_then(|model| model.position_of(file));

            let Some(position) = position else {
                selection.set_selected(gtk::INVALID_LIST_POSITION);
                self.pending_center.set(None);
                return;
            };

            if selection.model().is_some() {
                selection.set_selected(position);
            }
            if self.shown.get() {
                self.center(position, true, false);
                self.request_around(position);
            }
        }

        fn request_around(&self, position: u32) {
            let model = self.model.borrow().clone();
            let Some(model) = model else {
                return;
            };

            let first = position.saturating_sub(PREFETCH_RADIUS);
            let last = position.saturating_add(PREFETCH_RADIUS);

            for index in first..=last {
                if let Some(item) = model.item(index).and_downcast::<FilmstripItem>() {
                    self.request_thumbnail(&item);
                }
            }
        }

        pub(super) fn center_current(&self, animated: bool) {
            let Some(selection) = self.selection.get() else {
                return;
            };
            let selected = selection.selected();
            if selected != gtk::INVALID_LIST_POSITION {
                self.center(selected, animated, false);
            }
        }

        /// Apply a centre once the adjustment has a real size and upper bound.
        pub(super) fn apply_pending_center(&self) {
            self.apply_pending_center_after(false);
        }

        fn apply_pending_center_after(&self, after_layout: bool) {
            let Some(position) = self.pending_center.get() else {
                return;
            };
            if self.center(position, false, after_layout) {
                // The centre may have been applied without changing the value,
                // in which case no value notification asks for the new
                // viewport's thumbnails.
                self.refresh_visible_range();
            } else if !after_layout {
                self.schedule_center_retry();
            }
        }

        /// Retry a deferred centre on the next idle, once the list has laid out
        /// the item it needs to anchor on.
        fn schedule_center_retry(&self) {
            if self.center_retry_scheduled.replace(true) {
                return;
            }

            let obj = self.obj().clone();
            glib::idle_add_local_once(move || {
                obj.imp().center_retry_scheduled.set(false);
                obj.imp().apply_pending_center_after(true);
            });
        }

        fn defer_center(&self, position: u32) {
            self.pending_center.set(Some(position));
        }

        /// Centre `position`, returning `false` when the list has not allocated
        /// the item yet and a retry is needed.
        ///
        /// `GtkListView` restores the adjustment from its anchor item on every
        /// allocation (`gtk_list_base_update_adjustments`,
        /// `gtk/gtklistbase.c:2121-2173`). Setting the adjustment directly
        /// leaves the anchor on the old item, so the next layout puts the value
        /// back. `scroll_to` moves the anchor first; only then can the value be
        /// set. During the first layout the item has no allocation yet, so
        /// `scroll_to` is a no-op; such a centre is deferred to an idle.
        fn center(&self, position: u32, animated: bool, after_layout: bool) -> bool {
            let (Some(scrolled), Some(list_view)) = (self.scrolled.get(), self.list_view.get())
            else {
                self.defer_center(position);
                return false;
            };
            let adjustment = scrolled.hadjustment();
            if adjustment.page_size() <= 1. {
                self.defer_center(position);
                return false;
            }

            let metrics = self.metrics.get();
            let step = f64::from(metrics.step());
            let item_left = f64::from(metrics.padding) + f64::from(position) * step;
            let item_right = item_left + f64::from(metrics.cell);

            // Move the list's own anchor to the item before touching the
            // adjustment. The idle retry already did this and only needs to
            // set the value, now that the list has allocated the item.
            if !after_layout {
                list_view.scroll_to(position, gtk::ListScrollFlags::NONE, None);
            }

            let value = adjustment.value();
            let page_size = adjustment.page_size();
            if !after_layout && (item_right <= value || item_left >= value + page_size) {
                // `scroll_to` has not had a layout to move the anchor yet.
                self.defer_center(position);
                return false;
            }

            self.pending_center.set(None);
            self.center_retry_scheduled.set(false);

            let target = centre_value(
                position,
                metrics,
                page_size,
                adjustment.lower(),
                adjustment.upper(),
            );
            let selected = self
                .selection
                .get()
                .map(|selection| selection.selected())
                .unwrap_or(gtk::INVALID_LIST_POSITION);

            if !animated || (value - target).abs() < 0.5 {
                self.center_animation().pause();
                adjustment.set_value(target);
                tracing::debug!(
                    "Filmstrip centre applied: position={position}, selected={selected}, \
                     value={:.1}, page-size={:.1}, upper={:.1}, target={target:.1}",
                    adjustment.value(),
                    adjustment.page_size(),
                    adjustment.upper(),
                );
                return true;
            }

            // The animation sets the adjustment value frame by frame. Each
            // value change updates the list's anchor to the item at the new
            // viewport centre (gtk/gtklistbase.c:183-261), so it survives the
            // next allocation.
            let animation = self.center_animation();
            animation.pause();
            animation.set_value_from(value);
            animation.set_value_to(target);
            animation.play();
            tracing::debug!(
                "Filmstrip centre animating: position={position}, selected={selected}, \
                 value={value:.1}, page-size={page_size:.1}, upper={:.1}, target={target:.1}",
                adjustment.upper(),
            );
            true
        }

        /// Log after two quiet seconds, including when a series of file
        /// events arrives across more than one main-loop iteration.
        fn schedule_settled_log(&self) {
            if !tracing::enabled!(tracing::Level::TRACE) {
                return;
            }
            if let Some(source) = self.settled_log_source.take() {
                source.remove();
            }

            let obj = self.obj().downgrade();
            let source =
                glib::timeout_add_local_once(std::time::Duration::from_secs(2), move || {
                    if let Some(obj) = obj.upgrade() {
                        obj.imp().settled_log_source.take();
                        obj.imp().log_settled_state();
                    }
                });
            self.settled_log_source.set(Some(source));
        }

        /// The settled state one second after map, from the cells that are
        /// actually bound. Kept at `trace` for centring and window-size checks.
        fn log_settled_state(&self) {
            let Some(selection) = self.selection.get() else {
                return;
            };
            let Some(scrolled) = self.scrolled.get() else {
                return;
            };
            let adjustment = scrolled.hadjustment();

            let current = self
                .model
                .borrow()
                .as_ref()
                .zip(self.current_file.borrow().as_ref())
                .and_then(|(model, file)| model.position_of(file));
            // A GtkListItem can change position without being rebound.
            // Read its position and CSS class together, after the list settles.
            let cells = self.cells.borrow();
            let bound = self.bound.borrow();
            let cells = bound
                .keys()
                .filter_map(|key| cells.get(key))
                .filter_map(|cell| {
                    let item = cell.list_item.upgrade()?;
                    let row = item.child()?;
                    Some((item.position(), row.has_css_class("selected")))
                });
            let (mut first, mut last, mut bound_count) = (None, None, 0);
            let mut highlighted = Vec::new();
            for (position, selected) in cells {
                first = Some(first.map_or(position, |first: u32| first.min(position)));
                last = Some(last.map_or(position, |last: u32| last.max(position)));
                if selected {
                    highlighted.push(position);
                }
                bound_count += 1;
            }
            highlighted.sort_unstable();
            let catalog = selection.n_items();

            let (width, height, monitor, headerbar) = self
                .obj()
                .root()
                .and_downcast::<gtk::Window>()
                .map(|window| {
                    let monitor = window
                        .surface()
                        .and_then(|surface| {
                            gdk::Display::default()
                                .and_then(|display| display.monitor_at_surface(&surface))
                        })
                        .map(|monitor| {
                            let geometry = monitor.geometry();
                            (geometry.width(), geometry.height())
                        });
                    let headerbar = window
                        .downcast_ref::<crate::widgets::LpWindow>()
                        .map(|window| window.image_window().headerbar().height())
                        .unwrap_or(0);
                    (window.width(), window.height(), monitor, headerbar)
                })
                .unwrap_or((0, 0, None, 0));

            let metrics = self.metrics.get();
            tracing::trace!(
                "Filmstrip settled: scale={:.2}, headerbar={headerbar}, strip-height={}, \
                 cell={}, current={current:?}, selected={}, value={:.1}, \
                 page-size={:.1}, highlighted={highlighted:?}, catalog={catalog}, \
                 bound={first:?}..={last:?} ({bound_count} cells), window={width}x{height}, monitor={monitor:?}",
                crate::ui_scale::current(),
                metrics.strip_height,
                metrics.cell,
                selection.selected(),
                adjustment.value(),
                adjustment.page_size(),
            );
        }

        fn center_animation(&self) -> &adw::TimedAnimation {
            self.center_animation.get_or_init(|| {
                let obj = self.obj().to_owned();
                let target = adw::CallbackAnimationTarget::new(glib::clone!(
                    #[weak]
                    obj,
                    move |value| {
                        if let Some(scrolled) = obj.imp().scrolled.get() {
                            scrolled.hadjustment().set_value(value);
                        }
                    }
                ));

                let animation = adw::TimedAnimation::builder()
                    .duration(CENTER_ANIMATION_DURATION)
                    .widget(&obj)
                    .target(&target)
                    .value_to(0.)
                    .build();

                animation.connect_done(glib::clone!(
                    #[weak]
                    obj,
                    move |_| obj.imp().refresh_visible_range()
                ));

                animation
            })
        }

        fn activate_position(&self, position: u32) {
            let Some(item) = self
                .model
                .borrow()
                .as_ref()
                .and_then(|model| model.item(position))
                .and_downcast::<FilmstripItem>()
            else {
                return;
            };

            let file = item.file();
            self.obj()
                .emit_by_name::<()>("open-file", &[&file.to_value()]);
        }
    }
}

glib::wrapper! {
    pub struct LpFilmstrip(ObjectSubclass<imp::LpFilmstrip>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Buildable, gtk::ConstraintTarget, gtk::Accessible;
}

impl LpFilmstrip {
    pub fn connect_open_file<F: Fn(&Self, &gio::File) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("open-file", false, move |values| {
            let obj = values.first()?.get::<Self>().ok()?;
            let file = values.get(1)?.get::<gio::File>().ok()?;
            f(&obj, &file);
            None
        })
    }

    pub fn set_file_model(&self, file_model: &LpFileModel) {
        self.imp().set_file_model(file_model);
    }

    pub fn set_current_file(&self, file: Option<&gio::File>) {
        self.imp().current_file.replace(file.cloned());
        self.imp().set_current_file(file);
    }

    pub fn toggle(&self) {
        self.set_show_filmstrip(!self.show_filmstrip());
    }

    pub fn preferred_height(&self) -> i32 {
        self.imp().metrics.get().strip_height
    }

    /// Apply a new interface scale to the strip.
    pub fn set_scale(&self, scale: f64) {
        self.imp().set_scale(scale);
    }

    pub fn is_overlay(&self) -> bool {
        self.imp().overlay_mode.get()
    }

    /// Switch between taking its own space below the header bar (windowed)
    /// and overlaying the image below the revealed header bar (fullscreen).
    pub fn set_overlay(&self, overlay: bool, offset: i32) {
        self.imp().overlay_mode.set(overlay);
        self.imp().overlay_offset.set(offset);
        self.set_margin_top(if overlay { offset } else { 0 });
    }

    /// Follow the overlay controls' fade in fullscreen; stay fully visible in
    /// a window.
    pub fn set_control_opacity(&self, opacity: f64, fullscreen: bool) {
        if fullscreen && self.imp().overlay_mode.get() {
            self.set_opacity(opacity);
            self.set_can_target(opacity > 0.5);
            if opacity <= 0.5 {
                self.imp().hovered.set(false);
            }
        } else {
            self.set_opacity(1.);
            self.set_can_target(true);
        }
    }

    pub fn is_overlay_active(&self) -> bool {
        self.imp().overlay_mode.get() && self.shown() && self.opacity() > 0.5
    }

    pub fn contains_pointer(&self) -> bool {
        self.imp().hovered.get()
    }

    fn update_visibility(&self) {
        let shown = self.show_filmstrip() && self.available();

        if !shown {
            self.imp().hovered.set(false);
            self.imp().pending_center.set(None);
        }

        // Keep the child's visibility in sync even when `shown` did not change:
        // on construction it is false, and a visible GtkRevealer with the NONE
        // transition still measures its child at full height
        // (gtk/gtkrevealer.c:181-184, 606-630). Left alone, the empty strip
        // reserves a 96 px band. Hiding the child gives the strip a zero
        // measure, so it cannot push the image down.
        if let Some(revealer) = self.imp().revealer.get() {
            revealer.set_reveal_child(shown);
            revealer.set_visible(shown);
        }
        if let Some(scrolled) = self.imp().scrolled.get() {
            scrolled.set_visible(shown);
        }
        if shown {
            self.add_css_class("filmstrip");
        } else {
            self.remove_css_class("filmstrip");
        }

        let (min_height, natural_height, _, _) = self.measure(gtk::Orientation::Vertical, -1);
        tracing::debug!(
            "Filmstrip visibility: shown={shown}, measured height min={min_height}, \
             natural={natural_height}"
        );

        if self.imp().shown.get() == shown {
            return;
        }

        self.imp().shown.set(shown);

        if shown {
            let obj = self.to_owned();
            glib::idle_add_local_once(move || {
                obj.imp().attach_model();
                obj.imp().center_current(false);
                obj.imp().apply_pending_center();
            });
        } else {
            self.imp().detach_model();
        }

        self.notify_shown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_range_covers_the_viewport_plus_prefetch() {
        let metrics = FilmstripMetrics::for_scale(1.0);
        // About five cells fit in 400 px, plus three either side.
        assert_eq!(visible_range(0., 400., 2000, metrics), Some((0, 8)));

        // Ten cells in, the range is centred on the viewport.
        assert_eq!(visible_range(780., 400., 2000, metrics), Some((6, 18)));
    }

    #[test]
    fn visible_range_is_clamped_to_the_catalog() {
        let metrics = FilmstripMetrics::for_scale(1.0);
        assert_eq!(visible_range(0., 400., 5, metrics), Some((0, 4)));
        assert_eq!(visible_range(0., 1., 5, metrics), None);
        assert_eq!(visible_range(0., 400., 0, metrics), None);
    }

    #[test]
    fn metrics_scale_the_cell_and_the_strip() {
        assert_eq!(
            FilmstripMetrics::for_scale(1.0),
            FilmstripMetrics {
                cell: 72,
                spacing: 6,
                padding: 12,
                cell_padding: 3,
                strip_height: 96,
            }
        );
        assert_eq!(
            FilmstripMetrics::for_scale(1.5),
            FilmstripMetrics {
                cell: 108,
                spacing: 9,
                padding: 18,
                cell_padding: 5,
                strip_height: 144,
            }
        );
        assert_eq!(
            FilmstripMetrics::for_scale(2.0),
            FilmstripMetrics {
                cell: 144,
                spacing: 12,
                padding: 24,
                cell_padding: 6,
                strip_height: 192,
            }
        );
    }

    #[test]
    fn the_scaled_range_steps_by_the_scaled_cell() {
        let half = FilmstripMetrics::for_scale(0.5);
        let double = FilmstripMetrics::for_scale(2.0);

        // The cell plus spacing is 39 px at 50 % and 156 px at 200 %.
        assert_eq!(half.step(), 39);
        assert_eq!(double.step(), 156);

        // At 200 % the same 400 px viewport covers about three cells.
        assert_eq!(visible_range(0., 400., 2000, double), Some((0, 6)));
    }

    #[test]
    fn the_centre_uses_the_scaled_cell() {
        // These are the live runs' values for position 9 of 41.
        assert_eq!(
            centre_value(9, FilmstripMetrics::for_scale(1.0), 776., 0., 3602.),
            362.
        );
        assert_eq!(
            centre_value(9, FilmstripMetrics::for_scale(1.5), 764., 0., 5362.),
            743.
        );
        assert_eq!(
            centre_value(9, FilmstripMetrics::for_scale(2.0), 752., 0., 7080.),
            1124.
        );
    }

    #[test]
    fn the_centre_is_clamped_at_both_ends() {
        let metrics = FilmstripMetrics::for_scale(1.0);

        // First cell in a wide viewport: the target would be negative.
        assert_eq!(centre_value(0, metrics, 1000., 0., 3602.), 0.);
        // Last cell: the target would be past the maximum scroll.
        assert_eq!(centre_value(40, metrics, 2000., 0., 3602.), 1602.);
    }

    #[test]
    fn a_source_models_change_precedes_the_selection_applying_it() {
        // GTK needs a display. Without one this test proves nothing, so say so
        // instead of failing a headless `cargo test`.
        if gtk::init().is_err() {
            eprintln!("skipping: GTK could not open a display");
            return;
        }

        let model = gtk::StringList::new(&["a", "b", "c", "d", "e"]);
        let selection = gtk::SingleSelection::builder()
            .autoselect(false)
            .can_unselect(false)
            .build();

        // Connect before the selection gets the model, as the strip's own
        // handler is: it then runs before GtkSingleSelection has applied the
        // change and still points `selected` at the old position. This is why
        // the strip defers its selection and scroll work to an idle instead of
        // acting during this signal.
        let seen_by_source = std::rc::Rc::new(std::cell::Cell::new(u32::MAX));
        let probe = seen_by_source.clone();
        let selection_for_probe = selection.clone();
        model.connect_items_changed(move |_, _, _, _| {
            probe.set(selection_for_probe.selected());
        });

        selection.set_model(Some(&model));
        selection.set_selected(2);

        // A handler on the selection runs after it applied the change, as the
        // list's own handler does; the strip's idle comes after this too.
        let seen_by_selection = std::rc::Rc::new(std::cell::Cell::new(u32::MAX));
        let probe = seen_by_selection.clone();
        selection.connect_items_changed(move |selection, _, _, _| {
            probe.set(selection.selected());
        });

        // Inserting before the selected item moves it from 2 to 3.
        model.splice(1, 0, &["x"]);

        assert_eq!(model.n_items(), 6);
        assert_eq!(seen_by_source.get(), 2);
        assert_eq!(seen_by_selection.get(), 3);
        assert_eq!(
            selection
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|item| item.string()),
            Some(glib::GString::from("c"))
        );
    }

    #[test]
    fn cancelling_a_request_drops_it_immediately() {
        let mut requests = RequestStore::<u32>::default();
        let id = requests.begin("file:///a.jpg", 1);

        assert!(requests.contains("file:///a.jpg"));
        assert_eq!(requests.cancel("file:///a.jpg"), Some(1));
        assert!(!requests.contains("file:///a.jpg"));

        // The cancelled decode's late result is rejected.
        assert!(!requests.finish("file:///a.jpg", id));
    }

    #[test]
    fn a_late_result_cannot_overwrite_a_newer_request() {
        let mut requests = RequestStore::<u32>::default();
        let first = requests.begin("file:///a.jpg", 1);
        requests.cancel("file:///a.jpg");
        let second = requests.begin("file:///a.jpg", 2);

        assert!(!requests.finish("file:///a.jpg", first));
        assert!(requests.contains("file:///a.jpg"));

        assert!(requests.finish("file:///a.jpg", second));
        assert!(!requests.contains("file:///a.jpg"));
        assert_eq!(requests.len(), 0);
    }

    #[test]
    fn starting_a_second_request_replaces_the_first() {
        let mut requests = RequestStore::<u32>::default();
        let first = requests.begin("file:///a.jpg", 1);
        let second = requests.begin("file:///a.jpg", 2);

        assert_ne!(first, second);
        assert_eq!(requests.len(), 1);
        assert!(!requests.finish("file:///a.jpg", first));
        assert!(requests.finish("file:///a.jpg", second));
    }
}
