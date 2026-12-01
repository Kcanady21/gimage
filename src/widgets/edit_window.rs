// Copyright (c) 2024-2026 Sophie Herold
// Copyright (c) 2025 Abhinandan Thakur
// Copyright (c) 2026 Maximiliano Sandoval
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glycin::Operations;

use super::LpImage;
use super::edit::LpEditCrop;
use super::edit::LpEditMarkup;
use crate::deps::*;
use crate::markup::MarkupState;
use crate::markup::save;
use crate::util::ErrorType;
use crate::util::gettext::*;
use crate::util::root::ParentWindow;

/// The two pages of the edit window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditPage {
    #[default]
    Crop,
    Markup,
}

impl EditPage {
    fn name(self) -> &'static str {
        match self {
            Self::Crop => "crop",
            Self::Markup => "markup",
        }
    }
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[properties(wrapper_type = super::LpEditWindow)]
    #[template(file = "edit_window.ui")]
    pub struct LpEditWindow {
        #[template_child]
        toolbar_view: TemplateChild<adw::ToolbarView>,
        #[template_child]
        page_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        crop_page: TemplateChild<adw::Bin>,
        #[template_child]
        markup_page: TemplateChild<adw::Bin>,
        #[template_child]
        page_toggle: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        cancel: TemplateChild<gtk::Button>,
        #[template_child]
        pub(crate) save: TemplateChild<gtk::MenuButton>,
        #[template_child]
        save_overwrite: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        overwrite_unsupported: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        saving_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        saving_status: TemplateChild<gtk::Label>,
        #[template_child]
        saving_info: TemplateChild<gtk::Revealer>,
        #[template_child]
        shortcut_controller: TemplateChild<gtk::ShortcutController>,

        #[property(get, construct_only)]
        original_image: OnceCell<LpImage>,
        #[property(get, construct_only)]
        pub edit_crop: OnceCell<LpEditCrop>,
        #[property(get, construct_only)]
        pub edit_markup: OnceCell<LpEditMarkup>,
        #[property(get, construct_only)]
        pub markup_state: OnceCell<MarkupState>,
        #[property(get, construct_only)]
        pub has_unsaved_changes: Cell<bool>,

        /// Whether the original format can be encoded by glycin on this
        /// desktop. `None` while the probe is running.
        pub(super) can_encode: Cell<Option<bool>>,
        /// The page requested when the window was created.
        pub(super) initial_page: Cell<EditPage>,

        /// Whether the original file can be trashed
        pub(super) can_trash: Cell<bool>,

        pub(super) operations: RefCell<Option<Arc<Operations>>>,
        save_cancellable: RefCell<Option<gio::Cancellable>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LpEditWindow {
        const NAME: &'static str = "LpEditWindow";
        type Type = super::LpEditWindow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            Self::bind_template(klass);

            klass.install_action("edit.save-copy", None, |obj, _, _| {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    obj,
                    async move { obj.imp().save_copy().await }
                ));
            });

            klass.install_action("edit.save-overwrite", None, |obj, _, _| {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    obj,
                    async move {
                        let _ = obj.imp().save_overwrite().await;
                    }
                ));
            });

            klass.install_action("edit.cancel", None, move |obj, _, _| {
                obj.imp().cancel();
            });

            klass.install_action("edit.undo", None, |obj, _, _| {
                obj.imp().undo();
            });

            klass.install_action("edit.redo", None, |obj, _, _| {
                obj.imp().redo();
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for LpEditWindow {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            glib::spawn_future_local(glib::clone!(
                #[weak]
                obj,
                async move {
                    let can_trash = obj.original_image().can_trash().await;
                    obj.imp().can_trash.replace(can_trash);
                    obj.action_set_enabled("edit.save-overwrite", can_trash);
                }
            ));

            self.shortcut_controller.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(
                    gdk::Key::S,
                    gdk::ModifierType::CONTROL_MASK,
                )),
                Some(gtk::NamedAction::new("edit.save-overwrite")),
            ));

            self.shortcut_controller.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(
                    gdk::Key::S,
                    gdk::ModifierType::CONTROL_MASK.union(gdk::ModifierType::SHIFT_MASK),
                )),
                Some(gtk::NamedAction::new("edit.save-copy")),
            ));

            self.shortcut_controller.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(
                    gdk::Key::Z,
                    gdk::ModifierType::CONTROL_MASK.union(gdk::ModifierType::SHIFT_MASK),
                )),
                Some(gtk::NamedAction::new("edit.redo")),
            ));

            self.shortcut_controller.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(
                    gdk::Key::Z,
                    gdk::ModifierType::CONTROL_MASK,
                )),
                Some(gtk::NamedAction::new("edit.undo")),
            ));

            self.shortcut_controller.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(
                    gdk::Key::Escape,
                    gdk::ModifierType::NO_MODIFIER_MASK,
                )),
                Some(gtk::NamedAction::new("edit.cancel")),
            ));
        }
    }

    impl WidgetImpl for LpEditWindow {
        fn root(&self) {
            self.parent_root();

            let obj = self.obj();

            self.crop_page.set_child(Some(&obj.edit_crop()));
            self.markup_page.set_child(Some(&obj.edit_markup()));

            obj.edit_crop()
                .selection()
                .connect_cropped_notify(glib::clone!(
                    #[weak]
                    obj,
                    move |_| obj.imp().update_save_state(false)
                ));

            self.page_toggle.connect_notify_local(
                Some("active-name"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |_, _| obj.imp().page_changed()
                ),
            );

            if let Some(state) = self.markup_state.get() {
                state.connect_local(
                    "changed",
                    false,
                    glib::clone!(
                        #[weak]
                        obj,
                        #[upgrade_or]
                        None,
                        move |_| {
                            obj.imp().update_save_state(false);
                            None
                        }
                    ),
                );
            }

            let mime_type = obj.original_image().metadata().mime_type();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                obj,
                async move {
                    let can_encode = match mime_type {
                        Some(mime_type) => {
                            save::can_encode(&mime_type, &gio::Cancellable::new()).await
                        }
                        None => false,
                    };

                    tracing::debug!("Can encode original format: {can_encode}");
                    obj.imp().can_encode.set(Some(can_encode));
                    obj.imp().update_save_state(false);
                }
            ));

            self.show_page(self.initial_page.get());
            self.update_save_state(false);
        }
    }
    impl BinImpl for LpEditWindow {}

    impl LpEditWindow {
        fn undo(&self) {
            let Some(state) = self.markup_state.get() else {
                return;
            };

            if state.undo().is_some() {
                if let Some(markup) = self.edit_markup.get() {
                    markup.queue_markup_draw();
                }
                self.update_save_state(false);
            }
        }

        fn redo(&self) {
            let Some(state) = self.markup_state.get() else {
                return;
            };

            if state.redo().is_some() {
                if let Some(markup) = self.edit_markup.get() {
                    markup.queue_markup_draw();
                }
                self.update_save_state(false);
            }
        }

        pub(super) fn show_page(&self, page: EditPage) {
            self.page_toggle.set_active_name(Some(page.name()));
            self.page_stack.set_visible_child_name(page.name());
        }

        fn page_changed(&self) {
            let page = match self.page_toggle.active_name().as_deref() {
                Some("markup") => EditPage::Markup,
                _ => EditPage::Crop,
            };

            if page == EditPage::Markup {
                // Commit a crop rectangle that is still on screen, so the
                // Markup page shows the picture the crop will leave.
                if let Some(crop) = self.edit_crop.get() {
                    crop.apply_crop();
                }
                if let Some(markup) = self.edit_markup.get() {
                    markup.set_operations(self.operations.borrow().clone());
                }
            }

            self.page_stack.set_visible_child_name(page.name());
        }

        /// MIME type the next marked save will use, or `None` for upstream's
        /// lossless path (no marks).
        fn save_target_mime(&self) -> Option<String> {
            let state = self.markup_state.get()?;
            if !state.has_marks() {
                return None;
            }

            let original = self.original_image.get()?.metadata().mime_type()?;

            if matches!(original.as_str(), "image/jpeg" | "image/png")
                || self.can_encode.get() != Some(false)
            {
                Some(original)
            } else {
                Some("image/png".to_string())
            }
        }

        /// Whether a marked save would fall back to PNG.
        fn falls_back_to_png(&self) -> bool {
            let Some(state) = self.markup_state.get() else {
                return false;
            };

            if !state.has_marks() {
                return false;
            }

            let original = self
                .original_image
                .get()
                .and_then(|image| image.metadata().mime_type());

            original.is_some_and(|mime| {
                !matches!(mime.as_str(), "image/jpeg" | "image/png")
                    && self.can_encode.get() == Some(false)
            })
        }

        pub(super) fn can_overwrite(&self) -> bool {
            if !self.can_trash.get() {
                return false;
            }

            let has_marks = self
                .markup_state
                .get()
                .is_some_and(|state| state.has_marks());

            !has_marks || self.can_encode.get() != Some(false)
        }

        /// Close editing view
        fn cancel(&self) {
            let obj = self.obj().to_owned();

            if let Some(cancellable) = obj.imp().save_cancellable.replace(None) {
                cancellable.cancel();
            }

            glib::spawn_future_local(async move {
                if obj.ensure_saved().await == glib::Propagation::Proceed {
                    obj.window_inspect(|w| w.show_image());
                }
            });
        }

        pub(super) async fn save_copy(&self) {
            let obj = self.obj();
            self.save.popdown();

            let fallback_png = self.falls_back_to_png();

            if let Some(current_file) = obj.original_image().file() {
                let cancellable = gio::Cancellable::new();
                if let Some(old_cancellable) =
                    self.save_cancellable.replace(Some(cancellable.clone()))
                {
                    old_cancellable.cancel();
                }

                let file_dialog = gtk::FileDialog::new();

                let suggested_file = if let Some(path) = current_file.path() {
                    if let Some(basename) = path.file_stem() {
                        let extension = if fallback_png {
                            Some(std::ffi::OsString::from("png"))
                        } else {
                            path.extension().map(ToOwned::to_owned)
                        };

                        let mut suggested_file = None;
                        for i in 1..20 {
                            let mut new_path = path.clone();
                            let mut new_filename = basename.to_os_string();

                            // Translators: Filename suffix, {} is replaced by a number
                            new_filename.push(ngettext(" (Edited)", " (Edited {})", i));

                            if let Some(ext) = &extension {
                                new_filename.push(".");
                                new_filename.push(ext);
                            }

                            new_path.set_file_name(new_filename);

                            let file = gio::File::for_path(&new_path);
                            let file_exists = file
                                .query_info_future(
                                    gio::FILE_ATTRIBUTE_STANDARD_NAME,
                                    gio::FileQueryInfoFlags::NONE,
                                    glib::Priority::DEFAULT,
                                )
                                .await
                                .is_ok();

                            if !file_exists {
                                suggested_file = Some(file);
                                break;
                            }
                        }

                        suggested_file.unwrap_or_else(|| current_file.clone())
                    } else {
                        current_file.clone()
                    }
                } else {
                    current_file.clone()
                };

                file_dialog.set_initial_file(Some(&suggested_file));

                match file_dialog.save_future(obj.try_window().as_ref()).await {
                    Err(err) => {
                        tracing::error!("{}", err);
                    }
                    Ok(new_file) => {
                        let new_file = if fallback_png {
                            Self::with_png_extension(new_file)
                        } else {
                            new_file
                        };

                        if self
                            .save(current_file, new_file.clone(), cancellable.clone())
                            .await
                        {
                            self.has_unsaved_changes.replace(false);
                            obj.window_inspect(|w| w.show_specific_image(new_file));
                        }
                    }
                }
            }
        }

        fn with_png_extension(file: gio::File) -> gio::File {
            let Some(path) = file.path() else {
                return file;
            };

            if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
            {
                return file;
            }

            let mut path = path;
            path.set_extension("png");
            gio::File::for_path(path)
        }

        pub(super) async fn save_overwrite(&self) -> Result<(), ()> {
            let obj = self.obj();
            self.save.popdown();

            if !self.can_overwrite() {
                tracing::error!("Overwrite is not available for this image");
                return Err(());
            }

            if let Some(original_file) = obj.original_image().file()
                && let Some(current_path) = original_file.path()
                && let Some(mut file_stem) = current_path.file_stem().map(|x| x.to_os_string())
            {
                let mut tmp_path = current_path.clone();
                file_stem.push(".tmp");
                if let Some(ext) = current_path.extension() {
                    file_stem.push(".");
                    file_stem.push(ext);
                }
                tmp_path.set_file_name(file_stem);

                let tmp_file = gio::File::for_path(&tmp_path);

                let cancellable = gio::Cancellable::new();
                if let Some(old_cancellable) =
                    self.save_cancellable.replace(Some(cancellable.clone()))
                {
                    old_cancellable.cancel();
                }

                tracing::debug!("Saving changes …");
                let written = self
                    .save(original_file.clone(), tmp_file.clone(), cancellable.clone())
                    .await;
                tracing::debug!("Image written: {written}");

                if written {
                    tracing::debug!("Moving image to trash '{}'", original_file.uri());
                    self.set_saving_status(Some(gettext("Moving Original to Trash")));
                    let trash_result = gio::CancellableFuture::new(
                        original_file.trash_future(glib::Priority::DEFAULT),
                        cancellable.clone(),
                    )
                    .await;

                    if trash_result.is_err() {
                        // Canceled
                        tracing::debug!("Trashing image canceled");
                        self.set_saving_status(None);
                        return Err(());
                    } else if let Ok(Err(err)) = trash_result {
                        obj.window_show_error(
                                    &gettext("Failed to save image."),
                                    &format!("Failed to move image {current_path:?} to trash and therefore couldn't save image: {err}"),
                                    ErrorType::General,
                                );
                        self.set_saving_status(None);
                        return Err(());
                    }

                    tracing::debug!("Moving '{}' to '{}'", tmp_file.uri(), original_file.uri());
                    self.set_saving_status(Some(gettext("Finalizing Save Operation")));
                    let move_result = gio::CancellableFuture::new(
                        tmp_file
                            .move_future(
                                &original_file,
                                gio::FileCopyFlags::NONE,
                                glib::Priority::DEFAULT,
                            )
                            .0,
                        cancellable.clone(),
                    )
                    .await;

                    if move_result.is_err() {
                        // Canceled
                        tracing::debug!("Moving image canceled");
                        self.set_saving_status(None);
                        return Err(());
                    } else if let Ok(Err(err)) = move_result {
                        obj.window_show_error(
                                        &gettext("Failed to save image."),
                                        &format!(
                                            "Failed to move image image to {current_path:?}: {err} move {:?} to {:?}", tmp_file.path().unwrap(), original_file.path().unwrap()
                                        ),
                                        ErrorType::General,
                                    );
                        self.set_saving_status(None);
                        return Err(());
                    }

                    self.has_unsaved_changes.replace(false);
                    obj.window_inspect(|w| w.show_specific_image(original_file));
                }
            }

            Ok(())
        }

        #[must_use]
        /// Saves image with operations applies
        ///
        /// Returns `true` if editing and saving was successful
        async fn save(
            &self,
            current_file: gio::File,
            new_file: gio::File,
            cancellable: gio::Cancellable,
        ) -> bool {
            let obj = self.obj();

            obj.edit_crop().apply_crop();

            let operations = obj.operations();
            let strokes = obj.markup_state().strokes();

            if !strokes.is_empty() {
                tracing::debug!(
                    "Marks: drawing {} stroke(s) onto the full-size image, then applying operations and encoding once",
                    strokes.len()
                );
                self.set_saving_status(Some(gettext("Editing Image")));
                let target = self.save_target_mime();

                let result = save::render_marked(
                    &current_file,
                    operations.as_deref(),
                    &strokes,
                    target.as_deref(),
                    &cancellable,
                )
                .await;

                match result {
                    Err(err) => {
                        tracing::warn!("Failed to save marked image: {err:?}");
                        obj.window_show_error(
                            &gettext("Failed to edit image."),
                            &format!(
                                "Failed to draw and encode the marked image:\n\n{err:?}\n\n{operations:#?}"
                            ),
                            ErrorType::Loader,
                        );
                    }
                    Ok(marked) => {
                        tracing::debug!(
                            "Saving marked {} image to '{}'",
                            marked.mime_type,
                            new_file.uri()
                        );
                        self.set_saving_status(Some(gettext("Saving Image")));

                        let save_result = gio::CancellableFuture::new(
                            new_file.replace_contents_future(
                                marked.data,
                                None,
                                true,
                                gio::FileCreateFlags::NONE,
                            ),
                            cancellable,
                        )
                        .await;

                        if save_result.is_err() {
                            tracing::debug!("Saving image canceled");
                        } else if let Ok(Err(err)) = save_result {
                            obj.window_show_error(
                                &gettext("Failed to Save Image"),
                                &format!("Failed to write file:\n\n{err:?}"),
                                ErrorType::General,
                            );
                        } else {
                            tracing::debug!("Image saved");
                            self.set_saving_status(None);
                            return true;
                        }
                    }
                }

                self.set_saving_status(None);
                return false;
            }

            tracing::debug!("No marks: using upstream's glycin Editor path (lossless)");
            self.set_saving_status(Some(gettext("Editing Image")));
            let mut editor = glycin::Editor::new(current_file);
            editor.cancellable(cancellable.clone());

            if let Some(operations) = operations {
                tracing::debug!("Computing edited image.");
                let result = match editor.edit().await {
                    Ok(editable_image) => editable_image.apply_complete(&operations).await,
                    Err(err) => Err(err),
                };
                match result {
                    Err(err) if err.is_cancelled() => {
                        tracing::debug!("Computing edited image canceled");
                    }
                    Err(err) => {
                        tracing::warn!("Failed to edit image: {err}");
                        obj.window_show_error(
                            &gettext("Failed to edit image."),
                            &format!("Failed to edit image:\n\n{err}\n\n{operations:#?}"),
                            ErrorType::Loader,
                        )
                    }
                    Ok(edit) => {
                        tracing::debug!("Saving edited image to '{}'", new_file.uri());
                        self.set_saving_status(Some(gettext("Saving Image")));

                        // TODO: Clone might be avoidable
                        let data = edit.data().to_vec();
                        let save_result = gio::CancellableFuture::new(
                            new_file.replace_contents_future(
                                data,
                                None,
                                true,
                                gio::FileCreateFlags::NONE,
                            ),
                            cancellable,
                        )
                        .await;

                        if save_result.is_err() {
                            tracing::debug!("Saving image canceled");
                        } else if let Ok(Err(err)) = save_result {
                            obj.window_show_error(
                                &gettext("Failed to Save Image"),
                                &format!("Failed to write file:\n\n{err:?}"),
                                ErrorType::General,
                            );
                        } else {
                            tracing::debug!("Image saved");
                            return true;
                        }
                    }
                }
            }

            self.set_saving_status(None);
            false
        }

        fn set_saving_status(&self, message: Option<String>) {
            let is_saving = message.is_some();
            self.saving_status.set_label(&message.unwrap_or_default());
            self.saving_revealer.set_reveal_child(is_saving);
            self.update_save_state(is_saving);

            if is_saving {
                // Show text and spinner delayed
                glib::timeout_add_local_once(
                    std::time::Duration::from_millis(
                        self.saving_revealer.transition_duration().into(),
                    ),
                    glib::clone!(
                        #[weak(rename_to=imp)]
                        self,
                        move || {
                            imp.saving_info.set_reveal_child(true);
                        }
                    ),
                );
            } else {
                self.saving_info.set_reveal_child(false);
            }
        }

        pub(super) fn is_save_sensitive(&self) -> bool {
            let obj = self.obj();

            self.operations
                .borrow()
                .as_ref()
                .is_some_and(|x| !x.operations().is_empty())
                || obj.edit_crop().selection().cropped()
                || self
                    .markup_state
                    .get()
                    .is_some_and(|state| state.has_marks())
        }

        pub fn update_save_state(&self, force_disabled: bool) {
            let obj = self.obj();

            if !force_disabled {
                self.has_unsaved_changes.replace(self.is_save_sensitive());
            }

            let enabled = self.is_save_sensitive() && !force_disabled;
            let has_marks = self
                .markup_state
                .get()
                .is_some_and(|state| state.has_marks());
            let overwrite_available = enabled && self.can_overwrite();
            let fallback_png = has_marks && self.can_encode.get() == Some(false);

            self.save.set_sensitive(enabled);
            self.save_overwrite.set_visible(!fallback_png);
            self.overwrite_unsupported.set_visible(fallback_png);
            obj.action_set_enabled("edit.save-overwrite", overwrite_available);
            obj.action_set_enabled("edit.save-copy", enabled);
        }
    }
}

glib::wrapper! {
    pub struct LpEditWindow(ObjectSubclass<imp::LpEditWindow>)
    @extends gtk::Widget, adw::Bin,
    @implements gtk::Buildable, gtk::Accessible, gtk::ConstraintTarget;
}

impl LpEditWindow {
    pub const REQUIRED_OPERATIONS: &[glycin::OperationId] = &[
        glycin::OperationId::Clip,
        glycin::OperationId::MirrorHorizontally,
        glycin::OperationId::Rotate,
    ];

    pub fn new(image: LpImage) -> Self {
        Self::new_on_page(image, EditPage::Crop)
    }

    pub fn new_on_page(image: LpImage, page: EditPage) -> Self {
        let state = MarkupState::new();

        let obj: Self = glib::Object::builder()
            .property("original_image", image.clone())
            .property("edit_crop", LpEditCrop::new(image.clone()))
            .property("edit_markup", LpEditMarkup::new(image, &state))
            .property("markup_state", &state)
            .build();

        obj.imp().initial_page.set(page);
        obj
    }

    pub fn show_page(&self, page: EditPage) {
        self.imp().show_page(page);
    }

    pub fn operations(&self) -> Option<Arc<glycin::Operations>> {
        self.imp().operations.borrow().clone()
    }

    pub fn set_operations(&self, operations: Option<Arc<glycin::Operations>>) {
        let imp = self.imp();
        imp.operations.replace(operations.clone());

        if let Some(crop) = imp.edit_crop.get() {
            crop.markup_overlay().set_operations(operations.clone());
        }
        if let Some(markup) = imp.edit_markup.get() {
            markup.set_operations(operations);
        }

        imp.update_save_state(false);
    }

    pub fn add_operation(&self, operation: glycin::Operation) {
        let imp = self.imp();

        let mut operations = imp
            .operations
            .borrow()
            .as_ref()
            .map(|x| x.operations().to_vec())
            .unwrap_or_default();

        operations.push(operation);

        self.set_operations(Some(Arc::new(Operations::new(operations))));
    }

    /// Returns if the window should proceed with closing
    pub async fn ensure_saved(&self) -> glib::Propagation {
        if self.has_unsaved_changes() {
            let dialog = adw::AlertDialog::new(
                Some(&gettext("Save Changes?")),
                Some(&gettext(
                    "There are unsaved image editing changes. Closing without saving will permanently lose these modifications.",
                )),
            );

            dialog.add_response("cancel", &gettext("Cancel"));
            dialog.add_response("discard", &gettext("Discard"));
            dialog.add_response("save", &gettext("Save"));

            dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);

            let res = dialog.choose_future(Some(self)).await;

            match res.as_str() {
                "cancel" => glib::Propagation::Stop,
                "close" => glib::Propagation::Stop,
                "discard" => {
                    self.imp().has_unsaved_changes.replace(false);
                    glib::Propagation::Proceed
                }
                "save" => {
                    if self.imp().can_overwrite() {
                        if self.imp().save_overwrite().await.is_ok() {
                            glib::Propagation::Proceed
                        } else {
                            glib::Propagation::Stop
                        }
                    } else {
                        // This format cannot be replaced. Offer Save Copy
                        // instead of silently overwriting it with PNG data.
                        self.imp().save_copy().await;
                        glib::Propagation::Stop
                    }
                }
                res => {
                    tracing::error!("Invalid dialog result: {res}");
                    glib::Propagation::Stop
                }
            }
        } else {
            glib::Propagation::Proceed
        }
    }
}
