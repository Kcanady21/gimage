// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;

use super::imp::LpEditWindow as EditWindowImpl;
use super::*;
use crate::markup::save;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MarkedFormat {
    #[default]
    Checking,
    Original,
    PngFallback,
}

impl EditWindowImpl {
    pub(super) fn check_marked_format(&self) {
        let obj = self.obj();
        let mime = obj.original_image().metadata().mime_type();
        match mime.as_deref() {
            Some("image/jpeg" | "image/png") => self.marked_format.set(MarkedFormat::Original),
            None => self.marked_format.set(MarkedFormat::PngFallback),
            _ => {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    obj,
                    async move {
                        let mime = mime.expect("the original MIME type was supplied");
                        let supported = save::can_encode(&mime, &gio::Cancellable::new()).await;
                        tracing::debug!("Can encode original format {mime}: {supported}");
                        obj.imp().marked_format.set(if supported {
                            MarkedFormat::Original
                        } else {
                            MarkedFormat::PngFallback
                        });
                        obj.imp().update_save_state(false);
                    }
                ));
            }
        }
    }

    pub(super) fn falls_back_to_png(&self) -> bool {
        self.obj().markup_state().has_marks()
            && self.marked_format.get() == MarkedFormat::PngFallback
    }

    pub(super) fn awaiting_marked_format(&self) -> bool {
        self.obj().markup_state().has_marks() && self.marked_format.get() == MarkedFormat::Checking
    }

    pub(super) fn can_overwrite(&self) -> bool {
        self.can_trash.get() && !self.falls_back_to_png() && !self.awaiting_marked_format()
    }

    pub(super) fn sync_overwrite_rows(&self) {
        let fallback = self.falls_back_to_png();
        self.save_overwrite.set_visible(!fallback);
        self.overwrite_unsupported.set_visible(fallback);
    }

    pub(super) fn copy_extension<'a>(&self, original: &'a std::path::Path) -> Option<&'a OsStr> {
        if self.falls_back_to_png() {
            Some(OsStr::new("png"))
        } else {
            original.extension()
        }
    }

    /// The save dialog confirmed this exact path. Never change it afterward.
    pub(super) fn valid_copy_destination(&self, file: &gio::File) -> bool {
        if !self.falls_back_to_png()
            || file.basename().is_some_and(|name| {
                name.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
            })
        {
            return true;
        }

        self.obj().window_show_error(
            &gettext("Failed to Save Image"),
            &gettext("This image is saved as PNG. Choose a filename ending in .png."),
            ErrorType::General,
        );
        false
    }

    pub(super) async fn save_marked(
        &self,
        current_file: &gio::File,
        new_file: &gio::File,
        operations: Option<&Operations>,
        cancellable: gio::Cancellable,
    ) -> bool {
        let obj = self.obj();
        let strokes = obj.markup_state().strokes();
        let target = self.falls_back_to_png().then_some("image/png");
        self.set_saving_status(Some(gettext("Editing Image")));

        let result =
            save::render_marked(current_file, operations, &strokes, target, &cancellable).await;
        let saved = match result {
            Err(_) if cancellable.is_cancelled() => false,
            Err(err) => {
                tracing::warn!("Failed to save marked image: {err:?}");
                let title = if err.is::<save::ImageTooLarge>() {
                    gettext("Image Is Too Large for Markup")
                } else {
                    gettext("Failed to edit image.")
                };
                obj.window_show_error(
                    &title,
                    &format!(
                        "Failed to draw and encode the marked image:\n\n{err:?}\n\n{operations:#?}"
                    ),
                    ErrorType::Loader,
                );
                false
            }
            Ok(marked) => {
                tracing::debug!(
                    "Saving marked {} image to '{}'",
                    marked.mime_type,
                    new_file.uri()
                );
                self.set_saving_status(Some(gettext("Saving Image")));
                match gio::CancellableFuture::new(
                    new_file.replace_contents_future(
                        marked.data,
                        None,
                        true,
                        gio::FileCreateFlags::NONE,
                    ),
                    cancellable,
                )
                .await
                {
                    Err(_) => {
                        tracing::debug!("Saving marked image canceled");
                        false
                    }
                    Ok(Err(err)) => {
                        obj.window_show_error(
                            &gettext("Failed to Save Image"),
                            &format!("Failed to write file:\n\n{err:?}"),
                            ErrorType::General,
                        );
                        false
                    }
                    Ok(Ok(_)) => {
                        tracing::debug!("Image saved");
                        true
                    }
                }
            }
        };

        self.set_saving_status(None);
        saved
    }
}
