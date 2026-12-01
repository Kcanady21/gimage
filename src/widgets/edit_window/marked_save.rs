// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;

use super::imp::LpEditWindow as EditWindowImpl;
use super::*;
use crate::markup::save::{self, DecodedSource};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MarkedFormat {
    /// The source MIME type has not been read yet.
    #[default]
    Uninitialized,
    /// A non-JPEG/PNG source whose output waits for the decoded pixels.
    Checking,
    /// A JPEG or PNG source: the marked copy keeps its own format.
    Original,
    Jpeg,
    Png,
}

impl MarkedFormat {
    /// What the source MIME type alone can decide.
    fn for_source(mime: Option<&str>) -> Self {
        match save::marked_output_mime(mime, false) {
            None => Self::Original,
            // An unknown type has no pixels to inspect: M3b's PNG fallback.
            Some(_) if mime.is_none() => Self::Png,
            Some(_) => Self::Checking,
        }
    }

    fn for_decoded(source: &DecodedSource) -> Self {
        match source.output_mime() {
            Some("image/jpeg") => Self::Jpeg,
            _ => Self::Png,
        }
    }

    fn mime(self) -> Option<&'static str> {
        match self {
            Self::Jpeg => Some("image/jpeg"),
            Self::Png => Some("image/png"),
            Self::Uninitialized | Self::Original | Self::Checking => None,
        }
    }
}

impl EditWindowImpl {
    /// Decide how a marked copy is written. JPEG and PNG are known from the
    /// MIME type; everything else needs the decoded alpha channel, so the
    /// source is decoded once here and the same decode is used by the save.
    pub(super) fn check_marked_format(&self) {
        let obj = self.obj();

        if self.marked_format.get() == MarkedFormat::Uninitialized {
            let mime = obj.original_image().metadata().mime_type();
            self.marked_format
                .set(MarkedFormat::for_source(mime.as_deref()));
        }

        if self.marked_format.get() != MarkedFormat::Checking || self.marked_checking.get() {
            return;
        }

        // Nothing is saved until there are marks, so wait for the first one.
        if !obj.markup_state().has_marks() {
            return;
        }

        let Some(source) = obj.original_image().file() else {
            self.marked_format.set(MarkedFormat::Png);
            return;
        };

        self.marked_checking.set(true);
        glib::spawn_future_local(glib::clone!(
            #[weak]
            obj,
            async move {
                let imp = obj.imp();
                let result = save::decode_marked_source(&source, &gio::Cancellable::new()).await;
                imp.marked_checking.set(false);

                match result {
                    Ok(decoded) => {
                        let format = MarkedFormat::for_decoded(&decoded);
                        tracing::debug!(
                            "Marked save output: {}, {} source, transparency={}",
                            format.mime().unwrap_or("original"),
                            decoded.mime_type(),
                            decoded.has_transparency(),
                        );
                        imp.marked_source.replace(Some(decoded));
                        imp.marked_format.set(format);
                    }
                    Err(err) => {
                        tracing::warn!("Could not inspect the source for the marked save: {err:?}");
                        // The save decodes again and reports the error.
                        imp.marked_format.set(MarkedFormat::Png);
                    }
                }

                imp.update_save_state(false);
            }
        ));
    }

    fn has_marks(&self) -> bool {
        self.obj().markup_state().has_marks()
    }

    /// The extension for a marked copy that changes format, when it does.
    pub(super) fn marked_extension(&self) -> Option<&'static OsStr> {
        if !self.has_marks() {
            return None;
        }

        match self.marked_format.get() {
            MarkedFormat::Jpeg => Some(OsStr::new("jpg")),
            MarkedFormat::Png => Some(OsStr::new("png")),
            MarkedFormat::Uninitialized | MarkedFormat::Original | MarkedFormat::Checking => None,
        }
    }

    /// Whether a marked save writes a different format, so the original
    /// cannot be replaced.
    fn changes_format(&self) -> bool {
        self.has_marks() && self.marked_format.get() != MarkedFormat::Original
    }

    pub(super) fn awaiting_marked_format(&self) -> bool {
        self.has_marks()
            && matches!(
                self.marked_format.get(),
                MarkedFormat::Uninitialized | MarkedFormat::Checking
            )
    }

    pub(super) fn can_overwrite(&self) -> bool {
        self.can_trash.get() && !self.changes_format()
    }

    pub(super) fn sync_overwrite_rows(&self) {
        let unsupported = self.changes_format();
        self.save_overwrite.set_visible(!unsupported);
        self.overwrite_unsupported.set_visible(unsupported);

        if unsupported
            && let Some(label) = self
                .overwrite_unsupported
                .child()
                .and_downcast::<gtk::Label>()
        {
            let text = if self.marked_format.get() == MarkedFormat::Png {
                gettext("This format can't be saved over. Save As writes a PNG.")
            } else {
                gettext("This format can't be saved over. Save As writes a JPEG.")
            };
            label.set_label(&text);
        }
    }

    pub(super) fn copy_extension<'a>(&self, original: &'a std::path::Path) -> Option<&'a OsStr> {
        self.marked_extension().or_else(|| original.extension())
    }

    /// The save dialog confirmed this exact path. Never change it afterward.
    pub(super) fn valid_copy_destination(&self, file: &gio::File) -> bool {
        let Some(extension) = self.marked_extension() else {
            return true;
        };

        let matches = file.basename().is_some_and(|name| {
            name.extension().is_some_and(|value| {
                value.eq_ignore_ascii_case(extension)
                    || (extension == "jpg" && value.eq_ignore_ascii_case("jpeg"))
            })
        });
        if matches {
            return true;
        }

        let message = if extension == "png" {
            gettext("This image is saved as PNG. Choose a filename ending in .png.")
        } else {
            gettext("This image is saved as JPEG. Choose a filename ending in .jpg.")
        };
        self.obj().window_show_error(
            &gettext("Failed to Save Image"),
            &message,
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
        let target = self.marked_format.get().mime();
        self.set_saving_status(Some(gettext("Editing Image")));

        // The format check decoded the source; use that decode. A retry after
        // a failed save has none and decodes again.
        let result = match self.marked_source.take() {
            Some(decoded) => {
                save::render_decoded(
                    current_file,
                    decoded,
                    operations,
                    &strokes,
                    target,
                    &cancellable,
                )
                .await
            }
            None => {
                save::render_marked(current_file, operations, &strokes, target, &cancellable).await
            }
        };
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
