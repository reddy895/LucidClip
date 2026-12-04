//! Screenshot capture, thumbnail generation, and persistence.

use std::fs;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::Utc;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::clipboard::media::validate_image_size;
use crate::database::{DbPool, DbScreenshotEntry, ScreenshotRepo, SettingsRepo};
use crate::errors::{AppError, Result};
use crate::platform::{self, CapturedImage, ScreenBounds};
use crate::storage::AppPaths;

/// Thumbnail bounding box. Aspect ratio is preserved.
const THUMBNAIL_WIDTH: u32 = 320;
const THUMBNAIL_HEIGHT: u32 = 180;

/// Maximum accepted capture dimension to reject obviously invalid input.
const MAX_CAPTURE_DIMENSION: u32 = 32_768;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Fullscreen,
    Region(CaptureRegion),
}

/// Which stored file the frontend is asking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenshotVariant {
    Thumbnail,
    Original,
}

impl ScreenshotVariant {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "thumbnail" => Ok(Self::Thumbnail),
            "original" => Ok(Self::Original),
            other => Err(AppError::InvalidInput(format!(
                "Unsupported screenshot image variant: {other}"
            ))),
        }
    }
}

/// Screenshot metadata enriched with current file availability.
#[derive(Debug, Clone, Serialize)]
pub struct ScreenshotGalleryEntry {
    #[serde(flatten)]
    pub entry: DbScreenshotEntry,
    pub thumbnail_available: bool,
    pub original_available: bool,
}

/// A validated image payload safe to hand to the webview.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScreenshotImageData {
    pub mime_type: String,
    pub data_url: String,
}

impl ScreenshotImageData {
    pub fn new(mime_type: impl Into<String>, data_url: impl Into<String>) -> Self {
        Self {
            mime_type: mime_type.into(),
            data_url: data_url.into(),
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.mime_type.is_empty() && self.data_url.starts_with("data:")
    }
}

impl CaptureMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            CaptureMode::Fullscreen => "fullscreen",
            CaptureMode::Region(_) => "region",
        }
    }
}

pub struct ScreenshotService<'a> {
    pool: &'a DbPool,
    repo: ScreenshotRepo<'a>,
    paths: &'a AppPaths,
}

impl<'a> ScreenshotService<'a> {
    pub fn new(pool: &'a DbPool, paths: &'a AppPaths) -> Self {
        Self {
            pool,
            repo: ScreenshotRepo::new(pool),
            paths,
        }
    }

    /// Capture from the operating system and persist the result.
    pub fn capture(&self, mode: CaptureMode) -> Result<DbScreenshotEntry> {
        let bounds = platform::virtual_screen_bounds()?;
        let region = match mode {
            CaptureMode::Fullscreen => CaptureRegion {
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
            },
            CaptureMode::Region(region) => {
                validate_region(&bounds, region)?;
                region
            }
        };

        let image =
            platform::capture_screen_region(region.x, region.y, region.width, region.height)?;

        self.store(image, mode.as_str(), Some(region))
    }

    /// Crop a stored screenshot, persist the selection as a region capture,
    /// and optionally remove the source image used for selection.
    pub fn crop(
        &self,
        source_id: &str,
        region: CaptureRegion,
        remove_source: bool,
    ) -> Result<DbScreenshotEntry> {
        let source = self
            .repo
            .find_by_id(source_id)?
            .ok_or_else(|| AppError::NotFound(format!("Screenshot {source_id} not found")))?;

        let source_path = self
            .paths
            .resolve_media_file(Path::new(&source.original_path))?;
        let dynamic = image::open(source_path)?;
        let (source_width, source_height) = dynamic.dimensions();
        validate_crop_region(source_width, source_height, region)?;

        let cropped = dynamic
            .crop_imm(
                region.x as u32,
                region.y as u32,
                region.width,
                region.height,
            )
            .to_rgba8();

        let absolute_region = CaptureRegion {
            x: source.region_x.unwrap_or(0).saturating_add(region.x),
            y: source.region_y.unwrap_or(0).saturating_add(region.y),
            width: region.width,
            height: region.height,
        };

        let entry = self.store(
            CapturedImage {
                width: region.width,
                height: region.height,
                rgba: cropped.into_raw(),
            },
            "region",
            Some(absolute_region),
        )?;

        if remove_source {
            if let Err(err) = self.delete(source_id) {
                eprintln!(
                    "[LucidClip Screenshots] Failed to remove crop source {source_id}: {err}"
                );
            }
        }

        Ok(entry)
    }

    /// Persist an already captured image, generate a thumbnail, and insert metadata.
    pub fn store(
        &self,
        image: CapturedImage,
        capture_type: &str,
        region: Option<CaptureRegion>,
    ) -> Result<DbScreenshotEntry> {
        validate_image_size(image.width, image.height)?;

        let rgba = RgbaImage::from_raw(image.width, image.height, image.rgba).ok_or_else(|| {
            AppError::Screenshot("Captured image buffer does not match its dimensions".into())
        })?;

        let id = format!("shot_{}", Utc::now().timestamp_micros());
        let original_path = self.paths.originals_dir.join(format!("{id}.png"));
        let thumbnail_path = self.paths.thumbnails_dir.join(format!("{id}.png"));

        let dynamic = DynamicImage::ImageRgba8(rgba);
        dynamic.save_with_format(&original_path, ImageFormat::Png)?;

        let thumbnail = dynamic.thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
        if let Err(err) = thumbnail.save_with_format(&thumbnail_path, ImageFormat::Png) {
            remove_file_if_exists(&original_path);
            return Err(err.into());
        }

        let file_size = match fs::metadata(&original_path) {
            Ok(metadata) => metadata.len(),
            Err(err) => {
                remove_file_if_exists(&original_path);
                remove_file_if_exists(&thumbnail_path);
                return Err(err.into());
            }
        };

        let entry = DbScreenshotEntry {
            id,
            original_path: original_path.to_string_lossy().into_owned(),
            thumbnail_path: thumbnail_path.to_string_lossy().into_owned(),
            width: image.width,
            height: image.height,
            file_size,
            ocr_text: None,
            created_at: Utc::now().timestamp_millis(),
            pinned: false,
            favorite: false,
            capture_type: capture_type.to_string(),
            region_x: region.map(|r| r.x),
            region_y: region.map(|r| r.y),
            region_width: region.map(|r| r.width),
            region_height: region.map(|r| r.height),
        };

        if let Err(err) = self.repo.insert(&entry) {
            remove_file_if_exists(&original_path);
            remove_file_if_exists(&thumbnail_path);
            return Err(err);
        }

        Ok(entry)
    }

    pub fn list(&self) -> Result<Vec<DbScreenshotEntry>> {
        self.repo.list_all()
    }

    /// List screenshots with file health, regenerating missing thumbnails
    /// whenever the original image is still present.
    pub fn list_gallery(&self) -> Result<Vec<ScreenshotGalleryEntry>> {
        self.repo
            .list_all()?
            .into_iter()
            .map(|entry| {
                let original_available = self
                    .paths
                    .resolve_media_file(Path::new(&entry.original_path))
                    .is_ok();
                let thumbnail_available = self.ensure_thumbnail(&entry).is_ok();

                Ok(ScreenshotGalleryEntry {
                    entry,
                    thumbnail_available,
                    original_available,
                })
            })
            .collect()
    }

    /// Load a validated thumbnail or original image as a data URL.
    pub fn load_image(&self, id: &str, variant: ScreenshotVariant) -> Result<ScreenshotImageData> {
        let entry = self
            .repo
            .find_by_id(id)?
            .ok_or_else(|| AppError::NotFound(format!("Screenshot {id} not found")))?;

        let path = match variant {
            ScreenshotVariant::Thumbnail => self.ensure_thumbnail(&entry)?,
            ScreenshotVariant::Original => {
                let candidate = if entry.original_path.trim().is_empty() {
                    self.paths.originals_dir.join(format!("{}.png", entry.id))
                } else {
                    PathBuf::from(&entry.original_path)
                };
                self.paths.resolve_media_file(&candidate)?
            }
        };

        image_data_url(&path)
    }

    fn ensure_thumbnail(&self, entry: &DbScreenshotEntry) -> Result<PathBuf> {
        let candidate = if entry.thumbnail_path.trim().is_empty() {
            self.paths.thumbnails_dir.join(format!("{}.png", entry.id))
        } else {
            PathBuf::from(&entry.thumbnail_path)
        };
        self.paths.validate_media_path(&candidate)?;

        if let Ok(existing) = self.paths.resolve_media_file(&candidate) {
            if let Ok(meta) = fs::metadata(&existing) {
                if meta.len() > 0 {
                    return Ok(existing);
                }
            }
        }

        let original_candidate = if entry.original_path.trim().is_empty() {
            self.paths.originals_dir.join(format!("{}.png", entry.id))
        } else {
            PathBuf::from(&entry.original_path)
        };
        let original = self.paths.resolve_media_file(&original_candidate)?;
        let source = image::open(&original)?;
        let thumbnail = source.thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
        let target_path = self.paths.normalize_media_path(&candidate);

        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::Storage(format!(
                    "Failed to create thumbnail directory {}: {err}",
                    parent.display()
                ))
            })?;
        }

        thumbnail.save_with_format(&target_path, ImageFormat::Png)?;
        self.paths.resolve_media_file(&target_path)
    }

    pub fn get(&self, id: &str) -> Result<Option<DbScreenshotEntry>> {
        self.repo.find_by_id(id)
    }

    /// Resolve the validated original file for a screenshot row.
    pub fn original_file(&self, id: &str) -> Result<PathBuf> {
        let entry = self
            .repo
            .find_by_id(id)?
            .ok_or_else(|| AppError::NotFound(format!("Screenshot {id} not found")))?;
        self.paths
            .resolve_media_file(Path::new(&entry.original_path))
    }

    /// Resolve the validated thumbnail file for a screenshot row.
    pub fn thumbnail_file(&self, id: &str) -> Result<PathBuf> {
        let entry = self
            .repo
            .find_by_id(id)?
            .ok_or_else(|| AppError::NotFound(format!("Screenshot {id} not found")))?;
        self.paths
            .resolve_media_file(Path::new(&entry.thumbnail_path))
    }

    pub fn toggle_pin(&self, id: &str) -> Result<bool> {
        self.repo.toggle_pin(id)
    }

    pub fn toggle_favorite(&self, id: &str) -> Result<bool> {
        self.repo.toggle_favorite(id)
    }

    /// Delete the database row first, then best-effort remove the image files.
    ///
    /// Removing files after the row means a failed unlink can only leave an
    /// orphaned file behind; it can never leave a gallery record pointing at
    /// missing images.
    pub fn delete(&self, id: &str) -> Result<bool> {
        let entry = self.repo.find_by_id(id)?;
        let Some(entry) = entry else {
            return Ok(false);
        };

        let deleted = self.repo.delete(id)?;
        if deleted {
            remove_owned_file(self.paths, &entry.original_path, "original");
            remove_owned_file(self.paths, &entry.thumbnail_path, "thumbnail");
        }

        Ok(deleted)
    }

    /// Purge unpinned, non-favorite screenshots older than configured `screenshots.retentionDays`.
    pub fn enforce_retention(&self) -> Result<usize> {
        let retention_days = SettingsRepo::new(self.pool)
            .get("app_settings")?
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|value| value.pointer("/screenshots/retentionDays").and_then(serde_json::Value::as_u64))
            .map(|days| days.min(3_650) as u32)
            .unwrap_or(60);

        if retention_days == 0 {
            return Ok(0);
        }

        let cutoff = Utc::now().timestamp_millis() - i64::from(retention_days) * 24 * 60 * 60 * 1_000;
        let expired = self.repo.purge_older_than(cutoff)?;
        let count = expired.len();
        for entry in expired {
            remove_owned_file(self.paths, &entry.original_path, "original");
            remove_owned_file(self.paths, &entry.thumbnail_path, "thumbnail");
        }
        Ok(count)
    }
}

pub fn image_data_url(path: &Path) -> Result<ScreenshotImageData> {
    let bytes = fs::read(path).map_err(|err| {
        AppError::Storage(format!(
            "Failed to read screenshot image {}: {err}",
            path.display()
        ))
    })?;

    if bytes.is_empty() {
        return Err(AppError::CorruptImage(format!(
            "Screenshot image {} is empty (0 bytes)",
            path.display()
        )));
    }

    // Inspect magic bytes to confirm valid image header
    let detected_mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .as_deref()
        {
            Some("jpg") | Some("jpeg") => "image/jpeg",
            Some("webp") => "image/webp",
            _ => "image/png",
        }
    };

    Ok(ScreenshotImageData {
        mime_type: detected_mime.to_string(),
        data_url: format!("data:{detected_mime};base64,{}", STANDARD.encode(bytes)),
    })
}

fn remove_file_if_exists(path: &Path) {
    if let Err(err) = fs::remove_file(path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            eprintln!("[LucidClip Screenshots] Failed to clean up image file: {err}");
        }
    }
}

/// Delete a row-owned file only when the stored path is inside the app data
/// directory. Malformed or tampered database rows cannot delete arbitrary files.
fn remove_owned_file(paths: &AppPaths, candidate: &str, label: &str) {
    let path = Path::new(candidate);
    if !paths.owns_media_path(path) {
        eprintln!(
            "[LucidClip Screenshots] Refusing to remove {label} outside the app data directory: {candidate}"
        );
        return;
    }
    let normalized = paths.normalize_media_path(path);
    remove_file_if_exists(&normalized);
}

fn validate_crop_region(
    source_width: u32,
    source_height: u32,
    region: CaptureRegion,
) -> Result<()> {
    if region.width == 0 || region.height == 0 {
        return Err(AppError::InvalidInput(
            "Screenshot region must have a positive width and height".into(),
        ));
    }

    if region.x < 0 || region.y < 0 {
        return Err(AppError::InvalidInput(
            "Screenshot region cannot start outside the image".into(),
        ));
    }

    let right = region.x as u64 + region.width as u64;
    let bottom = region.y as u64 + region.height as u64;

    if right > source_width as u64 || bottom > source_height as u64 {
        return Err(AppError::InvalidInput(
            "Screenshot region extends past the source image".into(),
        ));
    }

    Ok(())
}

pub fn validate_region(bounds: &ScreenBounds, region: CaptureRegion) -> Result<()> {
    if region.width == 0 || region.height == 0 {
        return Err(AppError::InvalidInput(
            "Screenshot region must have a positive width and height".into(),
        ));
    }

    if region.width > MAX_CAPTURE_DIMENSION || region.height > MAX_CAPTURE_DIMENSION {
        return Err(AppError::InvalidInput(
            "Screenshot region is larger than the supported maximum".into(),
        ));
    }

    let right = region.x as i64 + region.width as i64;
    let bottom = region.y as i64 + region.height as i64;
    let bounds_right = bounds.x as i64 + bounds.width as i64;
    let bounds_bottom = bounds.y as i64 + bounds.height as i64;

    if region.x < bounds.x || region.y < bounds.y || right > bounds_right || bottom > bounds_bottom
    {
        return Err(AppError::InvalidInput(
            "Screenshot region is outside the visible desktop".into(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::run_migrations;
    use crate::storage::AppPaths;

    fn test_image(width: u32, height: u32) -> CapturedImage {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            rgba.extend_from_slice(&[32, 48, 64, 255]);
        }
        CapturedImage {
            width,
            height,
            rgba,
        }
    }

    #[test]
    fn region_validation_rejects_empty_and_out_of_bounds_requests() {
        let bounds = ScreenBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };

        assert!(validate_region(
            &bounds,
            CaptureRegion {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            }
        )
        .is_ok());

        assert!(validate_region(
            &bounds,
            CaptureRegion {
                x: 0,
                y: 0,
                width: 0,
                height: 10
            }
        )
        .is_err());

        assert!(validate_region(
            &bounds,
            CaptureRegion {
                x: 1900,
                y: 0,
                width: 100,
                height: 100
            }
        )
        .is_err());
    }

    #[test]
    fn store_persists_original_thumbnail_and_metadata() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-shot-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        let entry = service
            .store(test_image(64, 48), "fullscreen", None)
            .unwrap();

        assert_eq!(entry.width, 64);
        assert_eq!(entry.height, 48);
        assert_eq!(entry.capture_type, "fullscreen");
        assert!(Path::new(&entry.original_path).is_file());
        assert!(Path::new(&entry.thumbnail_path).is_file());
        assert_eq!(service.list().unwrap().len(), 1);

        assert!(service.delete(&entry.id).unwrap());
        assert!(!Path::new(&entry.original_path).exists());
        assert!(!Path::new(&entry.thumbnail_path).exists());
        assert!(service.list().unwrap().is_empty());

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn store_rejects_invalid_or_oversized_image_dimensions() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-shot-size-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        assert!(service
            .store(
                CapturedImage {
                    width: 0,
                    height: 0,
                    rgba: Vec::new(),
                },
                "fullscreen",
                None,
            )
            .is_err());
        assert!(service
            .store(
                CapturedImage {
                    width: 10_001,
                    height: 10_000,
                    rgba: Vec::new(),
                },
                "fullscreen",
                None,
            )
            .is_err());
        assert!(service.list().unwrap().is_empty());

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn gallery_serialization_omits_absolute_file_paths() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-shot-serde-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        let entry = service
            .store(test_image(20, 20), "fullscreen", None)
            .unwrap();
        let id = entry.id.clone();
        let value = serde_json::to_value(ScreenshotGalleryEntry {
            entry,
            thumbnail_available: true,
            original_available: true,
        })
        .unwrap();

        assert_eq!(value["id"], id);
        assert!(value.get("original_path").is_none());
        assert!(value.get("thumbnail_path").is_none());
        assert_eq!(value["thumbnail_available"], true);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn gallery_regenerates_a_missing_thumbnail_and_loads_it() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-gallery-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        let entry = service
            .store(test_image(64, 48), "fullscreen", None)
            .unwrap();
        fs::remove_file(&entry.thumbnail_path).unwrap();

        let gallery = service.list_gallery().unwrap();
        assert_eq!(gallery.len(), 1);
        assert!(gallery[0].thumbnail_available);
        assert!(gallery[0].original_available);
        assert!(Path::new(&entry.thumbnail_path).is_file());

        let image = service
            .load_image(&entry.id, ScreenshotVariant::Thumbnail)
            .unwrap();
        assert_eq!(image.mime_type, "image/png");
        assert!(image.data_url.starts_with("data:image/png;base64,"));

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn gallery_reports_missing_files_without_crashing() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-missing-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        let entry = DbScreenshotEntry {
            id: "shot_missing".into(),
            original_path: paths
                .originals_dir
                .join("shot_missing.png")
                .to_string_lossy()
                .into_owned(),
            thumbnail_path: paths
                .thumbnails_dir
                .join("shot_missing.png")
                .to_string_lossy()
                .into_owned(),
            width: 10,
            height: 10,
            file_size: 0,
            ocr_text: None,
            created_at: Utc::now().timestamp_millis(),
            pinned: false,
            favorite: false,
            capture_type: "fullscreen".into(),
            region_x: None,
            region_y: None,
            region_width: None,
            region_height: None,
        };
        service.repo.insert(&entry).unwrap();

        let gallery = service.list_gallery().unwrap();
        assert_eq!(gallery.len(), 1);
        assert!(!gallery[0].thumbnail_available);
        assert!(!gallery[0].original_available);
        assert!(matches!(
            service.load_image("shot_missing", ScreenshotVariant::Original),
            Err(AppError::NotFound(_))
        ));
        assert!(service.delete("shot_missing").unwrap());
        assert!(service.list().unwrap().is_empty());

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rows_outside_the_screenshot_root_are_not_read_or_deleted() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-outside-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let outside = root
            .parent()
            .unwrap()
            .join(format!("lucidclip-outside-shot-{}.png", std::process::id()));
        fs::write(&outside, b"keep").unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        let entry = DbScreenshotEntry {
            id: "shot_outside".into(),
            original_path: outside.to_string_lossy().into_owned(),
            thumbnail_path: outside.to_string_lossy().into_owned(),
            width: 10,
            height: 10,
            file_size: 4,
            ocr_text: None,
            created_at: Utc::now().timestamp_millis(),
            pinned: false,
            favorite: false,
            capture_type: "fullscreen".into(),
            region_x: None,
            region_y: None,
            region_width: None,
            region_height: None,
        };
        service.repo.insert(&entry).unwrap();

        let gallery = service.list_gallery().unwrap();
        assert!(!gallery[0].original_available);
        assert!(!gallery[0].thumbnail_available);
        assert!(matches!(
            service.load_image("shot_outside", ScreenshotVariant::Original),
            Err(AppError::InvalidInput(_))
        ));
        assert!(service.delete("shot_outside").unwrap());
        assert!(outside.is_file());

        fs::remove_file(outside).ok();
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn crop_persists_region_metadata_and_can_remove_the_source() {
        let root = std::env::temp_dir().join(format!(
            "lucidclip-crop-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs_exist().unwrap();

        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();
        let service = ScreenshotService::new(&pool, &paths);

        let source_region = CaptureRegion {
            x: 100,
            y: 200,
            width: 64,
            height: 48,
        };
        let source = service
            .store(test_image(64, 48), "fullscreen", Some(source_region))
            .unwrap();

        let selection = CaptureRegion {
            x: 8,
            y: 4,
            width: 20,
            height: 16,
        };
        let cropped = service.crop(&source.id, selection, true).unwrap();

        assert_eq!(cropped.width, 20);
        assert_eq!(cropped.height, 16);
        assert_eq!(cropped.capture_type, "region");
        assert_eq!(cropped.region_x, Some(108));
        assert_eq!(cropped.region_y, Some(204));
        assert!(Path::new(&cropped.original_path).is_file());
        assert!(service.get(&source.id).unwrap().is_none());
        assert_eq!(service.list().unwrap().len(), 1);

        fs::remove_dir_all(&root).ok();
    }
}
