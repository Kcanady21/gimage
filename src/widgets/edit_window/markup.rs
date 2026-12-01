// SPDX-License-Identifier: GPL-3.0-or-later

use super::imp::LpEditWindow as EditWindowImpl;
use super::*;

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

pub(super) fn install_history_actions(klass: &mut <EditWindowImpl as ObjectSubclass>::Class) {
    klass.install_action("edit.undo", None, |obj, _, _| obj.markup_state().undo());
    klass.install_action("edit.redo", None, |obj, _, _| obj.markup_state().redo());
}

impl EditWindowImpl {
    pub(super) fn connect_markup(&self) {
        let obj = self.obj();
        let control = gdk::ModifierType::CONTROL_MASK;
        for (modifiers, action) in [
            (control, "edit.undo"),
            (control | gdk::ModifierType::SHIFT_MASK, "edit.redo"),
        ] {
            self.shortcut_controller.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(gdk::Key::Z, modifiers)),
                Some(gtk::NamedAction::new(action)),
            ));
        }

        self.page_toggle.connect_active_name_notify(glib::clone!(
            #[weak]
            obj,
            move |toggle| {
                let page = match toggle.active_name().as_deref() {
                    Some("markup") => EditPage::Markup,
                    _ => EditPage::Crop,
                };
                obj.imp().select_page(page);
            },
        ));

        obj.markup_state().connect_notify_local(
            None,
            glib::clone!(
                #[weak]
                obj,
                move |_, _| obj.imp().update_save_state(false)
            ),
        );
    }

    pub(super) fn show_initial_page(&self) {
        self.markup_page.set_child(Some(&self.obj().edit_markup()));
        self.page_toggle
            .set_active_name(Some(self.initial_page.get().name()));
    }

    fn select_page(&self, page: EditPage) {
        let obj = self.obj();
        if page == EditPage::Markup {
            // Commit the pending selection before showing the cropped preview.
            obj.edit_crop().apply_crop();
        }
        self.page_stack.set_visible_child_name(page.name());
    }

    pub(super) fn sync_markup_operations(&self, operations: Option<Arc<Operations>>) {
        let obj = self.obj();
        obj.edit_crop()
            .markup_overlay()
            .set_operations(operations.clone());
        obj.edit_markup().set_operations(operations);
    }

    pub(super) fn sync_history_actions(&self, saving: bool) {
        let obj = self.obj();
        let state = obj.markup_state();
        obj.action_set_enabled("edit.undo", !saving && state.can_undo());
        obj.action_set_enabled("edit.redo", !saving && state.can_redo());
    }
}

impl LpEditWindow {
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

    pub(in crate::widgets) fn is_markup_page(&self) -> bool {
        self.imp().page_stack.visible_child_name().as_deref() == Some(EditPage::Markup.name())
    }
}
