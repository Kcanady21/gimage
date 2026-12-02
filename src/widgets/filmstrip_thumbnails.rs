// SPDX-License-Identifier: GPL-3.0-or-later
//! Thumbnails for the filmstrip.
//!
//! Thumbnails are read from, and written to, the freedesktop thumbnail cache
//! (`$XDG_CACHE_HOME/thumbnails`). A cache miss is decoded through glycin's
//! sandbox at a small size and written back as the spec describes: a PNG with
//! `Thumb::URI` and `Thumb::MTime`, written to a temporary file with mode 0600
//! and renamed.
//! Failed decodes are recorded in `fail/gimage-<version>/`.
//!
//! The cache is read directly: the URI's MD5 names the file and its
//! `Thumb::MTime`/`Thumb::URI` are checked here. GIO does expose
//! `thumbnail::path-large` and `thumbnail::is-valid-large` when a thumbnail
//! exists, and the direct read gives the same answers, so it is kept. GIO
//! accepts the thumbnails Gimage writes (`is-valid-large: TRUE`), so Gimbal
//! Files shows them too. This follows Gimbal Files'
//! `crates/fm-core/src/preview.rs`.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use gio::prelude::*;
use gtk::gdk_pixbuf;

use crate::config;
use crate::deps::*;

/// Edge, in device pixels, of a thumbnail written to the shared cache.
///
/// This is the size of the `large` cache and leaves room for a 72 px cell on
/// a 3× display. The filmstrip scales it down for the cell.
const CACHE_EDGE: u32 = 256;

const CACHE_ATTRIBUTES: &str = "time::modified";

/// The freedesktop thumbnail cache directories we use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheKind {
    Normal,
    Large,
}

impl CacheKind {
    fn directory(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Large => "large",
        }
    }
}

/// Decoded thumbnail pixels, ready for a `GdkTexture` and a cache write.
#[derive(Debug, Clone)]
pub struct ThumbnailImage {
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    pub has_alpha: bool,
    pub bytes: Vec<u8>,
}

impl ThumbnailImage {
    /// A single transparent pixel, used to mark a failed decode.
    fn transparent() -> Self {
        Self {
            width: 1,
            height: 1,
            stride: 4,
            has_alpha: true,
            bytes: vec![0, 0, 0, 0],
        }
    }

    /// Build the texture on the main thread.
    pub fn into_texture(self) -> gdk::Texture {
        let format = if self.has_alpha {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        };
        let bytes = glib::Bytes::from_owned(self.bytes);
        gdk::MemoryTexture::new(self.width, self.height, format, &bytes, self.stride).upcast()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ThumbnailError {
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

enum LoadError {
    Cancelled,
    Failed {
        message: String,
        /// glycin reported the failure as a cancellation.
        cancelled: bool,
    },
}

impl LoadError {
    fn failure(message: String) -> Self {
        Self::Failed {
            message,
            cancelled: false,
        }
    }
}

impl From<anyhow::Error> for LoadError {
    fn from(error: anyhow::Error) -> Self {
        Self::failure(error.to_string())
    }
}

/// What to do with a finished load attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadOutcome {
    Loaded,
    Cancelled,
    Failed,
}

/// The error-to-outcome rule: a job whose cancellable is cancelled is
/// cancelled, whatever error its decoder returned. Only a real decode error
/// from a live job is a failure (and may write a failure marker).
fn classify_outcome(
    cancellable_cancelled: bool,
    result: &Result<ThumbnailImage, LoadError>,
) -> LoadOutcome {
    if cancellable_cancelled {
        return LoadOutcome::Cancelled;
    }

    match result {
        Ok(_) => LoadOutcome::Loaded,
        Err(LoadError::Cancelled) => LoadOutcome::Cancelled,
        Err(LoadError::Failed {
            cancelled: true, ..
        }) => LoadOutcome::Cancelled,
        Err(LoadError::Failed {
            cancelled: false, ..
        }) => LoadOutcome::Failed,
    }
}

fn glycin_error(context: &str, error: glycin::Error) -> LoadError {
    if glycin_error_is_cancelled(&error) {
        LoadError::Cancelled
    } else {
        LoadError::failure(format!("{context}: {error}"))
    }
}

fn glycin_error_is_cancelled(error: &glycin::Error) -> bool {
    error.is_cancelled()
        || error
            .failed_image_source()
            .is_some_and(|error| error.matches(gio::IOErrorEnum::Cancelled))
}

/// Load a thumbnail for `file`, or decode and cache one.
pub async fn load_thumbnail(
    file: &gio::File,
    cancellable: &gio::Cancellable,
) -> Result<ThumbnailImage, ThumbnailError> {
    load_thumbnail_at(file, cancellable, &thumbnail_root()).await
}

/// Like [`load_thumbnail`], with the cache root supplied so tests can use a
/// temporary directory.
async fn load_thumbnail_at(
    file: &gio::File,
    cancellable: &gio::Cancellable,
    root: &Path,
) -> Result<ThumbnailImage, ThumbnailError> {
    let result = load_thumbnail_inner(file, cancellable, root).await;

    match classify_outcome(cancellable.is_cancelled(), &result) {
        LoadOutcome::Loaded => {
            let Ok(image) = result else {
                unreachable!("a loaded outcome has an image");
            };
            Ok(image)
        }
        LoadOutcome::Cancelled => {
            tracing::debug!("Thumbnail cancelled for {}", file.uri());
            Err(ThumbnailError::Cancelled)
        }
        LoadOutcome::Failed => {
            let Err(LoadError::Failed { message, .. }) = result else {
                unreachable!("a failed outcome has a message");
            };
            tracing::debug!("No thumbnail for {}: {message}", file.uri());
            write_failure_marker(file, root).await;
            Err(ThumbnailError::Failed(message))
        }
    }
}

async fn load_thumbnail_inner(
    file: &gio::File,
    cancellable: &gio::Cancellable,
    root: &Path,
) -> Result<ThumbnailImage, LoadError> {
    let uri = file.uri().to_string();

    let info = file
        .query_info_future(
            CACHE_ATTRIBUTES,
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::LOW,
        )
        .await
        .map_err(|error| {
            if cancellable.is_cancelled() {
                LoadError::Cancelled
            } else {
                LoadError::failure(format!("querying file info: {error}"))
            }
        })?;

    if cancellable.is_cancelled() {
        return Err(LoadError::Cancelled);
    }

    let mtime = info.attribute_uint64(gio::FILE_ATTRIBUTE_TIME_MODIFIED.as_str());

    if mtime > 0 && failure_marker_matches(root, &uri, mtime).await? {
        return Err(LoadError::failure("recorded decode failure".into()));
    }

    // The freedesktop cache is read directly (GIO exposes the same information
    // through `thumbnail::path*` when a thumbnail exists): the URI's MD5 names
    // the file, and its `Thumb::MTime`/`Thumb::URI` have to match the source.
    for kind in [CacheKind::Large, CacheKind::Normal] {
        let path = thumbnail_cache_path_in(root, kind, &uri);
        if !path.is_file() {
            continue;
        }
        match read_cached_png(path.clone(), &uri, mtime).await {
            Ok(Some(image)) => {
                tracing::debug!("Using cached thumbnail {}", path.display());
                return Ok(image);
            }
            Ok(None) => {}
            Err(error) => tracing::debug!("Ignoring cached thumbnail: {error}"),
        }
    }

    decode_thumbnail(file, &uri, mtime, cancellable, root).await
}

async fn decode_thumbnail(
    file: &gio::File,
    uri: &str,
    mtime: u64,
    cancellable: &gio::Cancellable,
    root: &Path,
) -> Result<ThumbnailImage, LoadError> {
    let mut loader = glycin::Loader::new(file.clone());
    loader.apply_transformations(true);
    loader.cancellable(cancellable.clone());
    loader.accepted_memory_formats(
        glycin::MemoryFormatSelection::R8g8b8a8 | glycin::MemoryFormatSelection::R8g8b8,
    );

    let mut image = loader
        .load()
        .await
        .map_err(|error| glycin_error("decoding", error))?;

    if cancellable.is_cancelled() {
        return Err(LoadError::Cancelled);
    }

    let (width, height) = (image.details().width(), image.details().height());
    let (target_width, target_height) = fit_within(width, height, CACHE_EDGE, CACHE_EDGE);

    // `FrameRequest::scale` is a hint. Loaders may ignore it (image-rs does),
    // but SVGs and any future loader can honour it.
    let frame = image
        .specific_frame(
            glycin::FrameRequest::new().scale(target_width.max(1), target_height.max(1)),
        )
        .await
        .map_err(|error| glycin_error("rendering", error))?;

    if cancellable.is_cancelled() {
        return Err(LoadError::Cancelled);
    }

    let has_alpha = match frame.memory_format() {
        glycin::MemoryFormat::R8g8b8a8 => true,
        glycin::MemoryFormat::R8g8b8 => false,
        format => {
            return Err(LoadError::failure(format!(
                "unsupported memory format {format:?}"
            )));
        }
    };

    let image = ThumbnailImage {
        width: frame.width() as i32,
        height: frame.height() as i32,
        stride: frame.stride() as usize,
        has_alpha,
        bytes: frame.buf_slice().to_vec(),
    };

    let cache_image = image.clone();
    let cache_uri = uri.to_string();
    let path = thumbnail_cache_path_in(root, CacheKind::Large, uri);
    let write_result =
        gio::spawn_blocking(move || write_thumbnail_png(&path, &cache_image, &cache_uri, mtime))
            .await;

    match write_result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!("Failed to write thumbnail cache: {error}"),
        Err(error) => tracing::warn!("Thumbnail cache worker failed: {error:?}"),
    }

    Ok(image)
}

async fn read_cached_png(path: PathBuf, uri: &str, mtime: u64) -> Result<Option<ThumbnailImage>> {
    let uri = uri.to_string();
    gio::spawn_blocking(move || read_png_if_current(&path, &uri, mtime))
        .await
        .map_err(|_| anyhow!("thumbnail worker panicked"))?
}

fn read_png_if_current(path: &Path, uri: &str, mtime: u64) -> Result<Option<ThumbnailImage>> {
    let pixbuf = gdk_pixbuf::Pixbuf::from_file(path)
        .with_context(|| format!("reading cached thumbnail {}", path.display()))?;

    if !thumbnail_mtime_matches(pixbuf.option("tEXt::Thumb::MTime").as_deref(), mtime) {
        return Ok(None);
    }
    if pixbuf.option("tEXt::Thumb::URI").as_deref() != Some(uri) {
        return Ok(None);
    }

    Ok(Some(pixbuf_to_image(pixbuf)?))
}

fn pixbuf_to_image(pixbuf: gdk_pixbuf::Pixbuf) -> Result<ThumbnailImage> {
    let pixbuf = if pixbuf.n_channels() == 3 {
        pixbuf.add_alpha(false, 0, 0, 0)?
    } else if pixbuf.n_channels() == 4 {
        pixbuf
    } else {
        bail!("cached thumbnail has {} channels", pixbuf.n_channels());
    };

    Ok(ThumbnailImage {
        width: pixbuf.width(),
        height: pixbuf.height(),
        stride: pixbuf.rowstride() as usize,
        has_alpha: true,
        bytes: pixbuf.read_pixel_bytes().as_ref().to_vec(),
    })
}

async fn failure_marker_matches(root: &Path, uri: &str, mtime: u64) -> Result<bool, LoadError> {
    let path = failure_marker_path_in(root, uri);
    if !path.is_file() {
        return Ok(false);
    }

    let matches = gio::spawn_blocking(move || {
        let pixbuf = gdk_pixbuf::Pixbuf::from_file(&path).ok()?;
        let recorded = pixbuf.option("tEXt::Thumb::MTime")?;
        Some(thumbnail_mtime_matches(Some(recorded.as_str()), mtime))
    })
    .await
    .map_err(|_| LoadError::failure("thumbnail worker panicked".into()))?;

    Ok(matches.unwrap_or(false))
}

async fn write_failure_marker(file: &gio::File, root: &Path) {
    let uri = file.uri().to_string();
    let Ok(info) = file.query_info(
        gio::FILE_ATTRIBUTE_TIME_MODIFIED,
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    ) else {
        return;
    };
    let mtime = info.attribute_uint64(gio::FILE_ATTRIBUTE_TIME_MODIFIED.as_str());
    let path = failure_marker_path_in(root, &uri);

    let _ = gio::spawn_blocking(move || {
        write_thumbnail_png(&path, &ThumbnailImage::transparent(), &uri, mtime)
    })
    .await;
}

/// The MD5 of a file URI, as the thumbnail spec names cache files.
pub fn thumbnail_uri_md5(uri: &str) -> String {
    let mut checksum =
        glib::Checksum::new(glib::ChecksumType::Md5).expect("MD5 is available in GLib");
    checksum.update(uri.as_bytes());
    checksum
        .string()
        .map(|value| value.to_string())
        .unwrap_or_default()
}

fn thumbnail_root() -> PathBuf {
    glib::user_cache_dir().join("thumbnails")
}

fn thumbnail_cache_path_in(root: &Path, kind: CacheKind, uri: &str) -> PathBuf {
    root.join(kind.directory())
        .join(format!("{}.png", thumbnail_uri_md5(uri)))
}

fn failure_marker_path_in(root: &Path, uri: &str) -> PathBuf {
    root.join("fail")
        .join(format!("gimage-{}", config::VERSION))
        .join(format!("{}.png", thumbnail_uri_md5(uri)))
}

/// Check a thumbnail's recorded `Thumb::MTime` against the file's mtime.
pub fn thumbnail_mtime_matches(recorded: Option<&str>, mtime: u64) -> bool {
    recorded
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|recorded| recorded == mtime)
}

/// Scale `width`×`height` to fit within `max_width`×`max_height`.
///
/// Small images are not enlarged.
pub fn fit_within(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }

    let scale = f64::min(
        max_width as f64 / width as f64,
        max_height as f64 / height as f64,
    )
    .min(1.);

    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

/// Write a thumbnail as the freedesktop spec describes: PNG with `Thumb::URI`
/// and `Thumb::MTime`, a temporary file first and a rename to publish it.
pub fn write_thumbnail_png(
    path: &Path,
    image: &ThumbnailImage,
    uri: &str,
    mtime: u64,
) -> Result<()> {
    let parent = path
        .parent()
        .context("thumbnail path has no parent directory")?;
    create_private_dirs(parent)?;

    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_stem()
            .map(|stem| stem.to_string_lossy())
            .unwrap_or_default(),
        std::process::id()
    ));

    // The spec asks for 0600: thumbnails can show private images. Create the
    // temporary file ourselves so the mode is private from the first byte,
    // then let the PNG writer fill it and publish it with the rename.
    let _ = fs::remove_file(&temporary);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .with_context(|| format!("creating {}", temporary.display()))?;

    let bytes = glib::Bytes::from_owned(image.bytes.clone());
    let pixbuf = gdk_pixbuf::Pixbuf::from_bytes(
        &bytes,
        gdk_pixbuf::Colorspace::Rgb,
        image.has_alpha,
        8,
        image.width,
        image.height,
        image.stride as i32,
    );

    let mtime = mtime.to_string();
    let options = [
        ("tEXt::Thumb::URI", uri),
        ("tEXt::Thumb::MTime", mtime.as_str()),
    ];

    if let Err(error) = pixbuf.savev(&temporary, "png", &options) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    if let Err(error) = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600)) {
        let _ = fs::remove_file(&temporary);
        return Err(error).with_context(|| format!("setting mode on {}", temporary.display()));
    }

    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error).with_context(|| format!("publishing {}", path.display()));
    }

    Ok(())
}

fn create_private_dirs(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .with_context(|| format!("creating {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Scratch {
        path: PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            static SEQUENCE: AtomicU64 = AtomicU64::new(0);
            let path = PathBuf::from("/tmp").join(format!(
                "gimage-filmstrip-test-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn uri_md5_is_the_known_lowercase_hash() {
        assert_eq!(
            thumbnail_uri_md5("file:///tmp/x.jpg"),
            "9478120950ea845c23e08653a1bb15a4"
        );
        assert_eq!(
            thumbnail_uri_md5("file:///tmp/a b.png"),
            "00f489498344fac9d291b97296847d1e"
        );
    }

    #[test]
    fn cache_paths_name_the_large_cache_and_the_fail_directory() {
        let root = thumbnail_root();
        let path = thumbnail_cache_path_in(&root, CacheKind::Large, "file:///tmp/x.jpg");
        assert!(path.ends_with("thumbnails/large/9478120950ea845c23e08653a1bb15a4.png"));

        let path = thumbnail_cache_path_in(&root, CacheKind::Normal, "file:///tmp/x.jpg");
        assert!(path.ends_with("thumbnails/normal/9478120950ea845c23e08653a1bb15a4.png"));

        let path =
            failure_marker_path_in(&PathBuf::from("/tmp/cache/thumbnails"), "file:///tmp/x.jpg");
        assert!(path.ends_with(format!(
            "thumbnails/fail/gimage-{}/9478120950ea845c23e08653a1bb15a4.png",
            config::VERSION
        )));
    }

    #[test]
    fn cancelled_outcome_wins_over_any_error() {
        // A cancelled cancellable is cancelled whatever the decoder returned.
        assert_eq!(
            classify_outcome(
                true,
                &Err(LoadError::Failed {
                    message: "Operation was explicitly canceled".into(),
                    cancelled: false,
                })
            ),
            LoadOutcome::Cancelled
        );
        // glycin may also flag the error itself, before the cancellable is seen.
        assert_eq!(
            classify_outcome(
                false,
                &Err(LoadError::Failed {
                    message: "canceled".into(),
                    cancelled: true,
                })
            ),
            LoadOutcome::Cancelled
        );
        // A real decode failure in a live job is a failure.
        assert_eq!(
            classify_outcome(
                false,
                &Err(LoadError::Failed {
                    message: "Format error decoding Jpeg".into(),
                    cancelled: false,
                })
            ),
            LoadOutcome::Failed
        );
    }

    #[test]
    fn a_cancelled_load_writes_no_failure_marker() {
        let scratch = Scratch::new();
        let source = scratch.path.join("image.jpg");
        fs::write(&source, b"not really a jpeg").unwrap();
        let root = scratch.path.join("thumbnails");

        let cancellable = gio::Cancellable::new();
        cancellable.cancel();

        // A private context: the default one is owned by another test thread
        // when cargo runs the suite with --test-threads=1.
        let context = glib::MainContext::new();
        let result = context
            .with_thread_default(|| {
                context.block_on(load_thumbnail_at(
                    &gio::File::for_path(&source),
                    &cancellable,
                    &root,
                ))
            })
            .expect("set the test's thread-default main context");

        assert!(matches!(result, Err(ThumbnailError::Cancelled)));
        assert!(
            !root.join("fail").exists(),
            "a cancelled decode must not leave a failure marker"
        );
    }

    #[test]
    fn mtime_check_requires_a_recorded_and_equal_value() {
        assert!(thumbnail_mtime_matches(Some("1700000000"), 1_700_000_000));
        assert!(!thumbnail_mtime_matches(Some("1700000001"), 1_700_000_000));
        assert!(!thumbnail_mtime_matches(
            Some("not a number"),
            1_700_000_000
        ));
        assert!(!thumbnail_mtime_matches(None, 1_700_000_000));
    }

    #[test]
    fn fit_within_scales_down_but_never_up() {
        assert_eq!(fit_within(800, 400, 256, 256), (256, 128));
        assert_eq!(fit_within(400, 800, 256, 256), (128, 256));
        assert_eq!(fit_within(100, 50, 256, 256), (100, 50));
        assert_eq!(fit_within(0, 0, 256, 256), (1, 1));
    }

    #[test]
    fn written_thumbnails_round_trip_with_both_text_keys() {
        let scratch = Scratch::new();
        let path = scratch.path.join("nested").join("thumb.png");
        let uri = "file:///tmp/a b.png";
        let image = ThumbnailImage {
            width: 2,
            height: 2,
            stride: 8,
            has_alpha: true,
            bytes: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        };

        write_thumbnail_png(&path, &image, uri, 1_700_000_000).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the thumbnail is private (0600)");

        let pixbuf = gdk_pixbuf::Pixbuf::from_file(&path).unwrap();
        assert_eq!(pixbuf.option("tEXt::Thumb::URI").as_deref(), Some(uri));
        assert_eq!(
            pixbuf.option("tEXt::Thumb::MTime").as_deref(),
            Some("1700000000")
        );
        assert!(thumbnail_mtime_matches(
            pixbuf.option("tEXt::Thumb::MTime").as_deref(),
            1_700_000_000
        ));

        let read = read_png_if_current(&path, uri, 1_700_000_000)
            .unwrap()
            .expect("the freshly written thumbnail is current");
        assert_eq!((read.width, read.height), (2, 2));
        assert_eq!(read.bytes, image.bytes);

        assert!(
            read_png_if_current(&path, uri, 1_700_000_001)
                .unwrap()
                .is_none(),
            "a different mtime invalidates the cache entry"
        );
        assert!(
            read_png_if_current(&path, "file:///tmp/other.png", 1_700_000_000)
                .unwrap()
                .is_none(),
            "a different URI invalidates the cache entry"
        );

        assert!(!scratch.path.join(".thumb.png.0.tmp").exists());
    }
}
