use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use futures::stream::FuturesUnordered;
use futures::StreamExt;
use tauri::Manager;

use crate::cache_crypto;
use crate::commands::comics::comic_first_page_image;
use crate::commands::thumbnail_win::{
    clean_cover_art_bytes_to_jpeg, decode_bytes_wic_to_jpeg, decode_image_wic_to_jpeg,
    encode_dynamic_image_fast_jpeg, extract_audio_cover_fast, extract_raw_embedded_jpeg_fast,
    extract_shell_thumbnail_to_jpeg,
};
use crate::constants::{
    DOCUMENT_EXTS_RUST, FFMPEG_THUMB_TIMEOUT, THUMB_SHORT_SIDE,
};
use crate::types::{MediaKind, ThumbState};
use crate::util::{
    canonicalize_path, decode_image_bytes, format_data_url, is_jpeg_file, linear_light_filter,
    open_image_auto, run_ffmpeg, run_ffmpeg_low_priority, IMAGE_MAX_ALLOC, IMAGE_MAX_DIMENSION,
};

const DEFAULT_MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const EVICTION_MARGIN: u64 = 10 * 1024 * 1024;
const PREVIEW_WIDTH: u32 = 128;
const PREVIEW_MIN_WIDTH: u32 = 64;
const PREVIEW_MAX_WIDTH: u32 = 320;
const PREVIEW_MAX_BUCKET: u32 = 1_000_000;
const FFMPEG_PREVIEW_TIMEOUT: Duration = Duration::from_secs(3);
const FFMPEG_PREVIEW_ACCURATE_TIMEOUT: Duration = Duration::from_millis(500);
/// Upper bound for a whole thumbnail job. FFmpeg work is already bounded, but a
/// malformed image or a stuck decoder could otherwise hold a caller (and a
/// semaphore permit) forever.
const THUMBNAIL_JOB_TIMEOUT: Duration = Duration::from_secs(30);
const THUMB_MIN_SIZE: u32 = 32;
const THUMB_MAX_SIZE: u32 = 1024;
/// Bump when thumbnail pixel handling or quality changes. Startup removes older entries.
const THUMB_VERSION: &str = "v3";
/// Bump when the frontend changes its preview bucket math or the backend
/// changes how preview frames are selected.
const PREVIEW_VERSION: &str = "pv2";
/// Encrypted JPEG. Names are `{path hash}_{source stamp hash}_{version}_{size}.vyt`.
const THUMB_EXT: &str = "vyt";
/// Encrypted source path, one `{path hash}.src` per source file.
const SOURCE_EXT: &str = "src";
/// Entries this young may belong to a job that is still running.
const SWEEP_MIN_AGE: Duration = Duration::from_secs(120);

fn clamp_thumb_size(size: u32) -> u32 {
    size.clamp(THUMB_MIN_SIZE, THUMB_MAX_SIZE)
}

/// Configurable cache cap (driven by System settings)
static CACHE_LIMIT_BYTES: AtomicU64 = AtomicU64::new(DEFAULT_MAX_CACHE_BYTES);
/// Total cache size tracker
static CACHE_USED: AtomicU64 = AtomicU64::new(u64::MAX);
static CACHE_EVICTING: AtomicBool = AtomicBool::new(false);

struct EvictionGuard(&'static AtomicBool);
impl Drop for EvictionGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

static CACHED_THUMB_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn thumb_cache_dir(app: &tauri::AppHandle) -> &Path {
    CACHED_THUMB_DIR.get_or_init(|| {
        let root = app
            .path()
            .app_cache_dir()
            .unwrap_or_else(|_| std::env::temp_dir());
        let dir = root.join("thumbnails");
        let _ = fs::create_dir_all(&dir);
        cache_crypto::init(&root.join("thumbnails.key"));
        dir
    })
}

// Scaled JPEG decode
fn open_jpeg_scaled(path: &Path, short_side: u32) -> Result<image::DynamicImage, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("jpg")
                || e.eq_ignore_ascii_case("jpeg")
                || e.eq_ignore_ascii_case("jfif")
        })
        .unwrap_or(false);
    if !ext {
        return Err("not a JPEG".into());
    }

    let file = fs::File::open(path).map_err(|e| format!("Cannot open JPEG: {e}"))?;
    let mut decoder = jpeg_decoder::Decoder::new(BufReader::new(file));

    decoder
        .read_info()
        .map_err(|e| format!("JPEG header read: {e}"))?;
    if let Some(info) = decoder.info() {
        let iw = info.width as u32;
        let ih = info.height as u32;
        let bpp = info.pixel_format.pixel_bytes() as u64;
        let estimated_bytes = (iw as u64).saturating_mul(ih as u64).saturating_mul(bpp);
        if iw > IMAGE_MAX_DIMENSION || ih > IMAGE_MAX_DIMENSION || estimated_bytes > IMAGE_MAX_ALLOC
        {
            return Err("JPEG dimensions or memory exceed the safe decode limit".into());
        }
    }

    // Pick largest IDCT factor (1/8, 1/4, 1/2, 1/1) that yields dimensions >= short_side
    let (w, h) = decoder
        .scale(short_side as u16, short_side as u16)
        .map_err(|e| format!("JPEG scale config: {e}"))?;

    let pixels = decoder.decode().map_err(|e| format!("JPEG decode: {e}"))?;

    let w = w as u32;
    let h = h as u32;

    image::RgbImage::from_raw(w, h, pixels)
        .map(image::DynamicImage::ImageRgb8)
        .ok_or_else(|| "JPEG decode produced invalid buffer".into())
}

fn path_hash(canonical: &str) -> String {
    cache_crypto::keyed_name(canonical.as_bytes())
}

/// Cache name without its size suffix. The modification time and source byte
/// length are hashed too, so a name cannot be matched to a known file by its
/// date and an edit that restores the old mtime still misses the old entry.
fn thumb_key(hash: &str, mtime: u64, file_len: u64, suffix: &str) -> String {
    let mut stamp_input = [0u8; 16];
    stamp_input[..8].copy_from_slice(&mtime.to_le_bytes());
    stamp_input[8..].copy_from_slice(&file_len.to_le_bytes());
    let stamp = cache_crypto::keyed_name(&stamp_input);
    format!("{hash}_{stamp}_{suffix}")
}

fn thumb_path_for(cache_dir: &Path, hash: &str, mtime: u64, file_len: u64, size: u32) -> PathBuf {
    let key = thumb_key(hash, mtime, file_len, &format!("{THUMB_VERSION}_{size}"));
    cache_dir.join(format!("{key}.{THUMB_EXT}"))
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e == ext)
}

/// `{hash}` from `{hash}_{stamp}_...` or `{hash}.src`.
fn entry_hash(path: &Path) -> Option<&str> {
    path.file_stem()?.to_str()?.split('_').next()
}

/// Encrypt a finished thumbnail into the cache. The source record is written
/// first so the startup sweep can always tell which file a thumbnail came from.
fn store_thumb(thumb_path: &Path, jpeg_bytes: &[u8], orig_path: &Path) -> Result<(), String> {
    if let (Some(dir), Some(hash)) = (thumb_path.parent(), entry_hash(thumb_path)) {
        let source = dir.join(format!("{hash}.{SOURCE_EXT}"));
        if !source.is_file() {
            cache_crypto::write_sealed(&source, orig_path.to_string_lossy().as_bytes())?;
        }
    }
    cache_crypto::write_sealed(thumb_path, jpeg_bytes)
}

/// Decrypt a cached thumbnail. Unreadable entries are dropped so the next
/// request rebuilds them.
pub fn read_thumb(thumb_path: &Path) -> Option<Vec<u8>> {
    let bytes = cache_crypto::read_sealed(thumb_path).filter(|bytes| !bytes.is_empty());
    if bytes.is_none() {
        let _ = fs::remove_file(thumb_path);
    }
    bytes
}

/// FFmpeg can only write a plain file. Keep it beside the cache entry for as
/// long as it takes to read back, and remove it on every exit path.
struct PlainOutput(PathBuf);

impl PlainOutput {
    fn beside(thumb_path: &Path) -> Self {
        Self(thumb_path.with_extension(format!("{}.jpg", uuid::Uuid::new_v4().simple())))
    }
}

impl Drop for PlainOutput {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// Encode + write thumbnail (single-pass fused integer area downscale + alpha flatten)
fn encode_and_save_thumbnail(
    img: &image::DynamicImage,
    thumb_path: &Path,
    short_side: u32,
    orig_path: &Path,
) -> Result<Vec<u8>, String> {
    let jpeg_bytes = encode_dynamic_image_fast_jpeg(img, short_side)?;
    store_thumb(thumb_path, &jpeg_bytes, orig_path)?;
    Ok(jpeg_bytes)
}

fn generate_video_frame(
    path: &str,
    thumb_path: &Path,
    size: u32,
) -> Result<Option<String>, String> {
    let scale = format!("scale={size}:{size}:force_original_aspect_ratio=decrease:flags=area");
    let out_str = thumb_path.to_string_lossy();
    let at_one_second = run_ffmpeg_low_priority(
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-analyzeduration",
            "1000000",
            "-probesize",
            "1000000",
            "-noaccurate_seek",
            "-skip_frame",
            "nokey",
            "-ss",
            "1",
            "-i",
            path,
            "-frames:v",
            "1",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &scale,
            "-q:v",
            "3",
            &out_str,
        ],
        thumb_path,
        FFMPEG_THUMB_TIMEOUT,
    )?;
    if matches!(at_one_second, Some(_)) {
        return Ok(at_one_second);
    }

    // Short clips or files whose first keyframe is past 1s produce no frame
    // at the 1s keyframe seek. Fall back to the first decodable frame.
    run_ffmpeg_low_priority(
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-analyzeduration",
            "1000000",
            "-probesize",
            "1000000",
            "-i",
            path,
            "-frames:v",
            "1",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &scale,
            "-q:v",
            "3",
            &out_str,
        ],
        thumb_path,
        FFMPEG_THUMB_TIMEOUT,
    )
}

fn preview_cache_key(hash: &str, mtime: u64, file_len: u64, bucket: u32, width: u32) -> String {
    thumb_key(
        hash,
        mtime,
        file_len,
        &format!("{PREVIEW_VERSION}_{bucket}_{width}"),
    )
}

fn generate_video_preview_frame(
    path: &str,
    out_path: &Path,
    time_secs: f64,
    width: u32,
    keyframe_only: bool,
) -> Result<Option<String>, String> {
    let seek = format!("{time_secs:.3}");
    let scale = format!("scale={width}:-2:flags=bilinear,format=yuvj420p");
    if keyframe_only {
        // Keyframe-only seeking keeps hover previews fast on long-GOP and
        // high-resolution sources; the frame may be from a nearby keyframe.
        run_ffmpeg(
            &[
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                &seek,
                "-noaccurate_seek",
                "-skip_frame",
                "nokey",
                "-i",
                path,
                "-frames:v",
                "1",
                "-an",
                "-sn",
                "-vf",
                &scale,
                "-q:v",
                "7",
                &out_path.to_string_lossy(),
            ],
            out_path,
            FFMPEG_PREVIEW_TIMEOUT,
        )
    } else {
        run_ffmpeg(
            &[
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                &seek,
                "-i",
                path,
                "-frames:v",
                "1",
                "-an",
                "-sn",
                "-vf",
                &scale,
                "-q:v",
                "7",
                &out_path.to_string_lossy(),
            ],
            out_path,
            FFMPEG_PREVIEW_ACCURATE_TIMEOUT,
        )
    }
}

fn generate_ffmpeg_image_frame(
    path: &str,
    thumb_path: &Path,
    size: u32,
) -> Result<Option<String>, String> {
    let mut scale = format!("scale={size}:{size}:force_original_aspect_ratio=decrease:flags=area");
    if let Some(filter) = linear_light_filter(path) {
        scale = format!("{scale},{filter}");
    }
    run_ffmpeg_low_priority(
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-i",
            path,
            "-frames:v",
            "1",
            "-vf",
            &scale,
            "-q:v",
            "3",
            &thumb_path.to_string_lossy(),
        ],
        thumb_path,
        FFMPEG_THUMB_TIMEOUT,
    )
}

fn try_extract_audio_cover_art(path: &str, thumb_path: &Path) -> Result<Option<String>, String> {
    let thumb_str = thumb_path.to_string_lossy();
    let result = run_ffmpeg_low_priority(
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-i",
            path,
            "-an",
            "-c:v",
            "copy",
            "-frames:v",
            "1",
            &thumb_str,
        ],
        thumb_path,
        FFMPEG_THUMB_TIMEOUT,
    )?;

    if result.is_some()
        && thumb_path.exists()
        && thumb_path.metadata().map(|m| m.len()).unwrap_or(0) > 0
        && is_jpeg_file(thumb_path)
    {
        return Ok(result);
    }
    let _ = fs::remove_file(thumb_path);

    // Embedded cover may be non-JPEG (e.g. PNG); re-encode so .jpg is valid JPEG.
    let encoded = run_ffmpeg_low_priority(
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-i",
            path,
            "-an",
            "-frames:v",
            "1",
            "-c:v",
            "mjpeg",
            "-q:v",
            "4",
            "-f",
            "image2",
            &thumb_str,
        ],
        thumb_path,
        FFMPEG_THUMB_TIMEOUT,
    )?;
    if encoded.is_some()
        && thumb_path.exists()
        && thumb_path.metadata().map(|m| m.len()).unwrap_or(0) > 0
    {
        return Ok(encoded);
    }
    let _ = fs::remove_file(thumb_path);
    Ok(None)
}

// Extract embedded JPEG preview from RAW file
fn try_extract_raw_preview(path: &str, thumb_path: &Path) -> Result<Option<String>, String> {
    let stream_idx = crate::util::find_embedded_jpeg_stream(path);
    let idx = match stream_idx {
        Some(i) => i,
        None => return Ok(None),
    };

    run_ffmpeg(
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            path,
            "-map",
            &format!("0:v:{idx}"),
            "-c:v",
            "copy",
            "-vframes",
            "1",
            "-q:v",
            "4",
            &thumb_path.to_string_lossy(),
        ],
        thumb_path,
        FFMPEG_THUMB_TIMEOUT,
    )
}

// FFmpeg thumbnail
fn thumbnail_via_ffmpeg(
    path: &str,
    thumb_path: &Path,
    kind: &MediaKind,
    size: u32,
) -> Result<Vec<u8>, String> {
    let output = PlainOutput::beside(thumb_path);
    let plain_path = output.0.as_path();
    let result = if kind.is_video {
        generate_video_frame(path, plain_path, size)
    } else if kind.is_ffmpeg_image || (kind.is_image && !kind.is_raw) {
        // ICO and a few other image containers can contain frames that the
        // `image` crate refuses (for example RGB PNG entries inside ICO). This
        // is also the fallback when the native decoder fails.
        generate_ffmpeg_image_frame(path, plain_path, size)
    } else if kind.is_raw {
        // Fast path: extract embedded JPEG preview, decode + scale via image crate
        let fast_result = try_extract_raw_preview(path, plain_path);
        if let Ok(Some(_)) = fast_result {
            match open_jpeg_scaled(plain_path, size).or_else(|_| {
                open_image_auto(plain_path)
                    .map_err(|e| format!("Failed to open embedded JPEG: {e}"))
            }) {
                Ok(img) => {
                    return encode_and_save_thumbnail(&img, thumb_path, size, Path::new(path));
                }
                Err(_) => {
                    let _ = fs::remove_file(plain_path);
                }
            }
        }
        generate_ffmpeg_image_frame(path, plain_path, size)
    } else if kind.is_audio {
        match try_extract_audio_cover_art(path, plain_path) {
            Ok(Some(_)) => Ok(Some(plain_path.to_string_lossy().to_string())),
            // No waveform fallback — placeholder icon shown by frontend
            _ => Ok(None),
        }
    } else {
        return Err("Unsupported media type for thumbnail".into());
    };
    match result {
        Ok(Some(_)) => {
            let bytes =
                fs::read(plain_path).map_err(|e| format!("Failed to read FFmpeg output: {e}"))?;
            if !bytes.is_empty() {
                store_thumb(thumb_path, &bytes, Path::new(path))?;
            }
            Ok(bytes)
        }
        Ok(None) => {
            if kind.is_audio {
                // Coverless audio is a normal, permanent state.
                Ok(Vec::new())
            } else {
                Err("FFmpeg thumbnail generation failed (no output)".into())
            }
        }
        Err(e) => Err(e),
    }
}

/// Fast canonicalization: caches canonicalized parent directories so scanning a
/// folder of 1,000 files makes 1 `fs::canonicalize` syscall instead of 1,000.
fn fast_canonicalize_path(state: &ThumbState, path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    if let (Some(parent), Some(file_name)) = (p.parent(), p.file_name()) {
        if !parent.as_os_str().is_empty() {
            if let Ok(cache) = state.dir_canon_cache.read() {
                if let Some(canon_parent) = cache.get(parent) {
                    return Ok(canon_parent.join(file_name));
                }
            }
            if let Ok(canon_parent) = fs::canonicalize(parent) {
                if let Ok(mut cache) = state.dir_canon_cache.write() {
                    if cache.len() >= 512 {
                        cache.clear();
                    }
                    cache.insert(parent.to_path_buf(), canon_parent.clone());
                }
                return Ok(canon_parent.join(file_name));
            }
        }
    }
    canonicalize_path(path)
}

/// Check if an exact cached thumbnail exists, or if a larger library preset
/// (`384`/`512`) is already cached when a smaller thumbnail bar size (`<= 128`)
/// is requested — reusing the larger JPEG avoids duplicate decoding and looks
/// crisper on HiDPI displays.
fn find_existing_cached_thumb(
    cache_dir: &Path,
    hash: &str,
    mtime: u64,
    file_len: u64,
    thumb_size: u32,
) -> Option<PathBuf> {
    let exact = thumb_path_for(cache_dir, hash, mtime, file_len, thumb_size);
    if exact.is_file() {
        return Some(exact);
    }
    if thumb_size <= 128 {
        for larger in [384u32, 512u32] {
            let candidate = thumb_path_for(cache_dir, hash, mtime, file_len, larger);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn source_stamp(path: &Path) -> (u64, u64) {
    fs::metadata(path)
        .map(|meta| {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            (mtime, meta.len())
        })
        .unwrap_or((0, 0))
}

/// Extract just the filename from a cache path for `vyuthumb://` serving.
#[inline]
fn thumb_file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

// PDFs are rendered by PDF.js in the frontend. Serve a previously stored
// render from the cache filename directly instead of reading/base64-encoding it.
fn cached_document_thumbnail(
    cache_dir: &Path,
    hash: &str,
    mtime: u64,
    file_len: u64,
    size: u32,
) -> Result<String, String> {
    if let Some(thumb_path) = find_existing_cached_thumb(cache_dir, hash, mtime, file_len, size) {
        return Ok(thumb_file_name(&thumb_path));
    }
    Ok(String::new())
}

// Inner thumbnail logic shared by single and batch commands.
// Returns the on-disk cached JPEG path (served via Tauri's zero-copy asset
// protocol) or an empty string when the file has no thumbnail.
async fn thumbnail_for_path(
    _app: &tauri::AppHandle,
    state: &ThumbState,
    cache_dir: &Path,
    path: &str,
    thumb_size: u32,
) -> Result<String, String> {
    thumbnail_for_path_inner(state, cache_dir, path, thumb_size).await
}

async fn thumbnail_for_path_inner(
    state: &ThumbState,
    cache_dir: &Path,
    path: &str,
    thumb_size: u32,
) -> Result<String, String> {
    // Callers control this value over IPC; keep it inside a sane range instead
    // of trusting it for cache keys and image resizes.
    let thumb_size = clamp_thumb_size(thumb_size);
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let kind = MediaKind::from_ext(&ext);

    if !kind.is_image && !kind.is_video && !kind.is_audio && !kind.is_document && !kind.is_comic {
        return Ok(String::new());
    }

    // Fast canonicalization (1 syscall per folder instead of per file).
    let canonical = fast_canonicalize_path(state, path)?;
    let src_meta = fs::metadata(&canonical).map_err(|e| format!("Cannot access file: {e}"))?;
    let mtime = src_meta
        .modified()
        .map_err(|e| format!("Cannot read mtime: {e}"))?
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let file_len = src_meta.len();
    let canon_str = canonical.to_string_lossy().to_string();
    let hash = path_hash(&canon_str);

    if kind.is_document {
        return cached_document_thumbnail(cache_dir, &hash, mtime, file_len, thumb_size);
    }

    // Fast path 1: disk cache hit (zero worker threads, zero file read, zero base64!).
    if let Some(existing) =
        find_existing_cached_thumb(cache_dir, &hash, mtime, file_len, thumb_size)
    {
        return Ok(thumb_file_name(&existing));
    }

    // Fast path 2: negative cache hit (coverless audio / permanently unthumbnailable).
    let neg_key = format!("{hash}_{mtime}_{file_len}");
    if let Ok(neg) = state.negative_cache.read() {
        if neg.contains(&neg_key) {
            return Ok(String::new());
        }
    }

    // Fast path 3: pure-Rust audio cover check before touching any worker thread
    // for coverless audio (takes ~0.05 ms, avoids thread dispatch & FFmpeg!).
    let inflight_key = format!("{hash}_{thumb_size}");
    if let Some(rx) = state.inflight.register(&inflight_key).await {
        return rx.await.unwrap_or(Ok(String::new()));
    }

    let path_c = canon_str;
    let cache_dir_c = cache_dir.to_path_buf();
    let ext_c = ext;
    let kind_c = kind.clone();
    let hash_c = hash;

    let pool = state.pool_for_kind(&kind);
    let job_result = match tokio::time::timeout(
        THUMBNAIL_JOB_TIMEOUT,
        pool.run(move || -> Result<Option<String>, String> {
            let thumb_path =
                thumb_path_for(&cache_dir_c, &hash_c, mtime, file_len, thumb_size);

            // Double-check disk cache inside worker in case a peer just finished it.
            if thumb_path.is_file() {
                return Ok(Some(thumb_file_name(&thumb_path)));
            }

            let orig = Path::new(&path_c);

            let produced_bytes: Option<Vec<u8>> = if kind_c.is_comic {
                let img = comic_first_page_image(&path_c)?;
                let bytes = encode_and_save_thumbnail(&img, &thumb_path, thumb_size, orig)?;
                Some(bytes)
            } else if kind_c.is_audio {
                match extract_audio_cover_fast(orig, &ext_c) {
                    Some(Ok(cover_bytes)) => {
                        // Trim any ugly transparent/letterbox bars and flatten alpha over black.
                        let jpeg = clean_cover_art_bytes_to_jpeg(&cover_bytes, thumb_size)
                            .or_else(|_| decode_bytes_wic_to_jpeg(&cover_bytes, thumb_size))
                            .or_else(|_| {
                                let img = decode_image_bytes(&cover_bytes)?;
                                encode_and_save_thumbnail(
                                    &img,
                                    &thumb_path,
                                    thumb_size,
                                    orig,
                                )
                            })?;
                        if !thumb_path.is_file() {
                            store_thumb(&thumb_path, &jpeg, orig)?;
                        }
                        Some(jpeg)
                    }
                    Some(Err(())) => {
                        // Definitively no cover art in ID3/FLAC/MP4/WAV.
                        None
                    }
                    None => {
                        // Unhandled container (e.g., OGG/WMA): low-priority FFmpeg fallback.
                        let bytes =
                            thumbnail_via_ffmpeg(&path_c, &thumb_path, &kind_c, thumb_size)?;
                        if bytes.is_empty() {
                            None
                        } else {
                            Some(bytes)
                        }
                    }
                }
            } else if kind_c.is_video {
                // Tier 1: Windows Shell (`IShellItemImageFactory` — hits thumbcache_*.db
                // or Media Foundation hardware decoder in 0.5–25 ms with zero FFmpeg).
                if let Ok(jpeg) = extract_shell_thumbnail_to_jpeg(&path_c, thumb_size, false) {
                    store_thumb(&thumb_path, &jpeg, orig)?;
                    Some(jpeg)
                } else {
                    // Tier 2: Optimized low-priority keyframe-only FFmpeg fallback.
                    let bytes =
                        thumbnail_via_ffmpeg(&path_c, &thumb_path, &kind_c, thumb_size)?;
                    if bytes.is_empty() {
                        None
                    } else {
                        Some(bytes)
                    }
                }
            } else if kind_c.is_raw {
                // Tier 1: Pure-Rust embedded JPEG preview scanner + WIC (~1 ms).
                let fast_raw = extract_raw_embedded_jpeg_fast(orig)
                    .and_then(|raw_jpg| decode_bytes_wic_to_jpeg(&raw_jpg, thumb_size).ok());
                if let Some(jpeg) = fast_raw {
                    store_thumb(&thumb_path, &jpeg, orig)?;
                    Some(jpeg)
                } else if let Ok(jpeg) = extract_shell_thumbnail_to_jpeg(&path_c, thumb_size, false)
                {
                    store_thumb(&thumb_path, &jpeg, orig)?;
                    Some(jpeg)
                } else {
                    let bytes =
                        thumbnail_via_ffmpeg(&path_c, &thumb_path, &kind_c, thumb_size)?;
                    Some(bytes)
                }
            } else if kind_c.is_ffmpeg_image {
                // GIF/HEIC/HEIF: try SIMD WIC or Shell first before spawning FFmpeg.
                if let Ok(jpeg) = decode_image_wic_to_jpeg(orig, thumb_size) {
                    store_thumb(&thumb_path, &jpeg, orig)?;
                    Some(jpeg)
                } else if let Ok(jpeg) = extract_shell_thumbnail_to_jpeg(&path_c, thumb_size, false)
                {
                    store_thumb(&thumb_path, &jpeg, orig)?;
                    Some(jpeg)
                } else {
                    let bytes =
                        thumbnail_via_ffmpeg(&path_c, &thumb_path, &kind_c, thumb_size)?;
                    Some(bytes)
                }
            } else {
                // Standard image (JPEG, PNG, WebP, BMP, TIFF, AVIF, ICO):
                let is_jpeg = matches!(ext_c.as_str(), "jpg" | "jpeg" | "jfif");
                let is_webp = ext_c == "webp";

                // Tier 1: Windows SIMD WIC for JPEG/PNG/BMP/TIFF/ICO (skips slow
                // out-of-proc UWP WebP WIC codec so WebP stays fast and low-RAM).
                let fast_img = if !is_webp {
                    decode_image_wic_to_jpeg(orig, thumb_size).ok()
                } else {
                    None
                };

                if let Some(jpeg) = fast_img {
                    store_thumb(&thumb_path, &jpeg, orig)?;
                    Some(jpeg)
                } else {
                    // Tier 2: Pure-Rust in-process decoder (WebP, AVIF, etc.) + fused
                    // single-pass integer box downscale, or FFmpeg for >50MB non-JPEG.
                    let use_ffmpeg_for_large = !is_jpeg && file_len > 50 * 1024 * 1024;
                    if !use_ffmpeg_for_large {
                        let decoded = open_jpeg_scaled(orig, thumb_size).or_else(|_| {
                            open_image_auto(orig)
                                .map_err(|e| format!("Failed to open image: {e}"))
                        });
                        match decoded {
                            Ok(img) => {
                                let bytes = encode_and_save_thumbnail(
                                    &img,
                                    &thumb_path,
                                    thumb_size,
                                    orig,
                                )?;
                                Some(bytes)
                            }
                            Err(_) => {
                                let bytes = thumbnail_via_ffmpeg(
                                    &path_c,
                                    &thumb_path,
                                    &kind_c,
                                    thumb_size,
                                )?;
                                Some(bytes)
                            }
                        }
                    } else {
                        let bytes = thumbnail_via_ffmpeg(
                            &path_c,
                            &thumb_path,
                            &kind_c,
                            thumb_size,
                        )?;
                        Some(bytes)
                    }
                }
            };

            match produced_bytes {
                Some(bytes) if !bytes.is_empty() => {
                    record_cache_write(bytes.len() as u64, &cache_dir_c);
                    Ok(Some(thumb_file_name(&thumb_path)))
                }
                _ => Ok(None),
            }
        }),
    )
    .await
    {
        Ok(Ok(Ok(result))) => result,
        Ok(Ok(Err(e))) => {
            state.inflight.cancel(&inflight_key).await;
            return Err(e);
        }
        Ok(Err(e)) => {
            state.inflight.cancel(&inflight_key).await;
            return Err(e);
        }
        Err(_) => {
            state.inflight.cancel(&inflight_key).await;
            return Err("Thumbnail generation timed out".into());
        }
    };

    let out_path = match job_result {
        Some(p) => p,
        None => {
            if let Ok(mut neg) = state.negative_cache.write() {
                if neg.len() >= 16_384 {
                    neg.clear();
                }
                neg.insert(neg_key);
            }
            String::new()
        }
    };

    state.inflight.complete(&inflight_key, Ok(out_path.clone())).await;
    Ok(out_path)
}

/// Single frame from a video at a bucketed timestamp, cached in the shared
/// thumbnail cache. Returns an empty string when a frame cannot be produced.
#[tauri::command]
pub async fn get_video_preview(
    app: tauri::AppHandle,
    state: tauri::State<'_, ThumbState>,
    path: String,
    bucket: u32,
    time_secs: f64,
    width: Option<u32>,
    fast: Option<bool>,
) -> Result<String, String> {
    let width = width
        .unwrap_or(PREVIEW_WIDTH)
        .clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH);
    if bucket > PREVIEW_MAX_BUCKET || !time_secs.is_finite() || time_secs < 0.0 {
        return Ok(String::new());
    }

    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    if !MediaKind::from_ext(&ext).is_video {
        return Ok(String::new());
    }

    let canonical = canonicalize_path(&path)?;
    let canonical_str = canonical.to_string_lossy().to_string();
    let hash = path_hash(&canonical_str);
    let (mtime, file_len) = source_stamp(&canonical);
    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    let cache_key = preview_cache_key(&hash, mtime, file_len, bucket, width);
    let preview_path = cache_dir.join(format!("{cache_key}.{THUMB_EXT}"));

    if preview_path.is_file() {
        if let Some(bytes) = read_thumb(&preview_path) {
            return Ok(format_data_url(&bytes));
        }
    }

    let inflight_key = format!("preview_{cache_key}");
    if let Some(rx) = state.preview_inflight.register(&inflight_key).await {
        return rx
            .await
            .unwrap_or(Ok(std::sync::Arc::new(vec![])))
            .map(|bytes| {
                if bytes.is_empty() {
                    String::new()
                } else {
                    format_data_url(&bytes[..])
                }
            });
    }

    let _permit = match state.preview_sem.acquire().await {
        Ok(permit) => permit,
        Err(e) => {
            state.preview_inflight.cancel(&inflight_key).await;
            return Err(format!("Semaphore error: {e}"));
        }
    };

    let path_c = canonical_str;
    let cache_dir_c = cache_dir.clone();
    let prefer_fast = fast.unwrap_or(false);
    let spawn_result = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let output = PlainOutput::beside(&preview_path);
        let plain_path = output.0.as_path();
        // Try an accurate frame first, but bail out quickly. Long-GOP or very
        // high-resolution sources fall back to a nearby keyframe. A failed or
        // timed-out attempt must not abort the fallback chain.
        let mut generated = if prefer_fast {
            None
        } else {
            generate_video_preview_frame(&path_c, plain_path, time_secs, width, false)
                .ok()
                .flatten()
        };
        if generated.is_none() {
            generated = generate_video_preview_frame(
                &path_c,
                plain_path,
                time_secs,
                width,
                true,
            )
            .ok()
            .flatten();
        }
        // Near the end of a video the next keyframe may be past EOF; step back.
        if generated.is_none() && time_secs > 10.0 {
            generated = generate_video_preview_frame(
                &path_c,
                plain_path,
                time_secs - 10.0,
                width,
                true,
            )
            .ok()
            .flatten();
        }
        // Absolute last resort: the first decodable frame, so the hover frame
        // never collapses into a timestamp-only tooltip.
        if generated.is_none() {
            generated = generate_video_preview_frame(&path_c, plain_path, 0.0, width, true)
                .ok()
                .flatten();
        }
        if generated.is_none() {
            generated = generate_video_preview_frame(&path_c, plain_path, 0.0, width, false)
                .ok()
                .flatten();
        }
        if generated.is_none() {
            return Ok(Vec::new());
        }

        let bytes =
            fs::read(plain_path).map_err(|e| format!("Failed to read preview frame: {e}"))?;
        if bytes.is_empty() {
            return Ok(Vec::new());
        }

        // The frame is already in memory, so a full disk only costs the cache.
        if store_thumb(&preview_path, &bytes, Path::new(&path_c)).is_ok() {
            record_cache_write(bytes.len() as u64, &cache_dir_c);
        }
        Ok(bytes)
    })
    .await;

    let bytes = match spawn_result {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(e)) => {
            state.preview_inflight.cancel(&inflight_key).await;
            return Err(e);
        }
        Err(e) => {
            state.preview_inflight.cancel(&inflight_key).await;
            return Err(format!("Thread join error: {e}"));
        }
    };

    state
        .preview_inflight
        .complete(&inflight_key, Ok(bytes.clone()))
        .await;
    if bytes.is_empty() {
        return Ok(String::new());
    }
    Ok(format_data_url(&bytes))
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbStreamItem {
    pub path: String,
    pub thumb: String,
}

/// Streaming thumbnail command — emits each thumbnail over a Tauri `Channel`
/// the exact millisecond it finishes, eliminating head-of-line batch stalls.
#[tauri::command]
pub async fn stream_thumbnails(
    app: tauri::AppHandle,
    state: tauri::State<'_, ThumbState>,
    paths: Vec<String>,
    size: Option<u32>,
    on_event: tauri::ipc::Channel<ThumbStreamItem>,
) -> Result<(), String> {
    let thumb_size = size.unwrap_or(THUMB_SHORT_SIDE);
    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    let state_ref: &ThumbState = &state;

    let mut tasks: FuturesUnordered<_> = paths
        .into_iter()
        .map(|path| {
            let app = app.clone();
            let cache_dir = cache_dir.clone();
            async move {
                let result =
                    thumbnail_for_path(&app, state_ref, &cache_dir, &path, thumb_size).await;
                (path, result)
            }
        })
        .collect();

    while let Some((path, result)) = tasks.next().await {
        let thumb = result.unwrap_or_default();
        // Keep draining after a page reload closes the channel: dropping the
        // remaining jobs would leave their in-flight entries registered forever.
        let _ = on_event.send(ThumbStreamItem { path, thumb });
    }
    Ok(())
}

/// Batch thumbnail command — process multiple paths in a single IPC call.
#[tauri::command]
pub async fn get_thumbnails(
    app: tauri::AppHandle,
    state: tauri::State<'_, ThumbState>,
    paths: Vec<String>,
    size: Option<u32>,
) -> Result<HashMap<String, String>, String> {
    let thumb_size = size.unwrap_or(THUMB_SHORT_SIDE);
    let cache_dir = thumb_cache_dir(&app).to_path_buf();

    let state_ref: &ThumbState = &state;

    let mut tasks: FuturesUnordered<_> = paths
        .into_iter()
        .map(|path| {
            let app = app.clone();
            let cache_dir = cache_dir.clone();
            async move {
                let result =
                    thumbnail_for_path(&app, state_ref, &cache_dir, &path, thumb_size).await;
                (path, result)
            }
        })
        .collect();

    let mut results = HashMap::new();
    while let Some((path, result)) = tasks.next().await {
        match result {
            Ok(data_url) => {
                results.insert(path, data_url);
            }
            Err(_) => {
                results.insert(path, String::new());
            }
        }
    }
    Ok(results)
}

/// Persist a frontend-rendered PDF thumbnail in the shared thumbnail cache.
#[tauri::command]
pub async fn store_thumbnail(
    app: tauri::AppHandle,
    path: String,
    size: u32,
    data_url: String,
) -> Result<(), String> {
    const MAX_THUMB_BYTES: usize = 8 * 1024 * 1024;
    if !(1..=2048).contains(&size) {
        return Err("Invalid thumbnail size".into());
    }

    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    if !DOCUMENT_EXTS_RUST.contains(&ext.as_str()) {
        return Err("Unsupported document type for stored thumbnail".into());
    }

    let payload = data_url
        .strip_prefix("data:image/jpeg;base64,")
        .ok_or("Expected a JPEG data URL")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.as_bytes())
        .map_err(|e| format!("Invalid thumbnail data: {e}"))?;
    if bytes.is_empty() || bytes.len() > MAX_THUMB_BYTES {
        return Err("Invalid thumbnail size".into());
    }

    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let canonical = canonicalize_path(&path)?;
        let path = canonical.to_string_lossy();
        let (mtime, file_len) = source_stamp(&canonical);
        let hash = path_hash(&path);
        let thumb_path = thumb_path_for(&cache_dir, &hash, mtime, file_len, size);

        store_thumb(&thumb_path, &bytes, &canonical)?;
        record_cache_write(bytes.len() as u64, &cache_dir);
        Ok(())
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

fn remove_thumb_entries(cache_dir: &Path, path: &str) -> Result<u64, String> {
    let hashes = match canonicalize_path(path) {
        Ok(canonical) => vec![path_hash(&canonical.to_string_lossy())],
        // The source is already gone; cached names use its verbatim form.
        Err(_) => vec![path_hash(&format!("{VERBATIM_PREFIX}{path}")), path_hash(path)],
    };
    let entries = fs::read_dir(cache_dir).map_err(|e| e.to_string())?;
    let mut freed = 0u64;
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if !entry_hash(&entry_path).is_some_and(|hash| hashes.iter().any(|h| h == hash)) {
            continue;
        }
        freed += entry.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = fs::remove_file(&entry_path);
    }
    if freed > 0 {
        // Force a recount on the next cache write instead of tracking deltas.
        CACHE_USED.store(u64::MAX, Ordering::Release);
    }
    Ok(freed)
}

/// Drop encoded thumbnails, previews, and the source record for one path after
/// an edit. The caller may restore the old mtime, so stale entries must go.
pub(crate) fn invalidate_thumbnail_cache_for_path(app: &tauri::AppHandle, path: &str) -> u64 {
    let cache_dir = thumb_cache_dir(app).to_path_buf();
    remove_thumb_entries(&cache_dir, path).unwrap_or(0)
}

/// Remove every cached thumbnail for one source path. Used when a protected
/// document is closed so its rendered pages do not outlive the viewer session.
#[tauri::command]
pub async fn remove_thumbnail(app: tauri::AppHandle, path: String) -> Result<u64, String> {
    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    tauri::async_runtime::spawn_blocking(move || remove_thumb_entries(&cache_dir, &path))
        .await
        .map_err(|e| format!("Thread join error: {e}"))?
}

// Record cache entry
fn record_cache_write(written_bytes: u64, cache_dir: &Path) {
    let prev = CACHE_USED.fetch_add(written_bytes, Ordering::AcqRel);
    if prev == u64::MAX {
        // First write — sentinel wrapped; correct immediately.
        let actual = compute_cache_size(cache_dir);
        CACHE_USED.store(actual, Ordering::Release);
        // Don't check eviction here — the next write will.
        return;
    }
    let new_val = prev.saturating_add(written_bytes);
    let limit = cache_limit_bytes();
    if new_val > limit + EVICTION_MARGIN
        && CACHE_EVICTING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        let guard = EvictionGuard(&CACHE_EVICTING);
        let dir = cache_dir.to_path_buf();
        let _ = std::thread::Builder::new().spawn(move || {
            let _guard = guard;
            // Recompute from disk (counter may have drifted).
            let actual = compute_cache_size(&dir);
            CACHE_USED.store(actual, Ordering::SeqCst);
            if actual > cache_limit_bytes() {
                try_evict_cache(&dir);
            }
        });
    }
}

// Cache folder size
fn compute_cache_size(cache_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        if has_ext(&entry.path(), THUMB_EXT) {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

pub fn cache_limit_bytes() -> u64 {
    CACHE_LIMIT_BYTES.load(Ordering::Relaxed)
}

// Evict oldest entries
fn try_evict_cache(cache_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut jpeg_entries: Vec<(PathBuf, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let p = entry.path();
        if has_ext(&p, THUMB_EXT) {
            if let Ok(meta) = entry.metadata() {
                total += meta.len();
                if let Ok(mtime) = meta.modified() {
                    jpeg_entries.push((p, mtime));
                }
            }
        }
    }
    let limit = cache_limit_bytes();
    if total <= limit {
        CACHE_USED.store(total, Ordering::Relaxed);
        return 0;
    }
    jpeg_entries.sort_by(|a, b| a.1.cmp(&b.1));
    let mut freed: u64 = 0;
    let target = total - limit;
    for (jpg_path, _) in &jpeg_entries {
        if freed >= target {
            break;
        }
        if let Ok(meta) = jpg_path.metadata() {
            freed += meta.len();
        }
        // The source record may be shared; the startup sweep drops unused ones.
        let _ = fs::remove_file(jpg_path);
    }
    CACHE_USED.store(total.saturating_sub(freed), Ordering::Relaxed);
    freed
}

/// Clear cache
#[tauri::command]
pub async fn clear_thumbnail_cache(app: tauri::AppHandle) -> Result<u64, String> {
    let cache_dir = thumb_cache_dir(&app);
    if !cache_dir.exists() {
        return Ok(0);
    }
    let mut freed: u64 = 0;
    let entries = fs::read_dir(cache_dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let p = entry.path();
        if [THUMB_EXT, SOURCE_EXT, "jpg", "tmp"].iter().any(|ext| has_ext(&p, ext)) {
            freed += entry.metadata().map(|m| m.len()).unwrap_or(0);
            let _ = fs::remove_file(&p);
        }
    }
    CACHE_USED.store(0, Ordering::Relaxed);
    Ok(freed)
}

/// True only when the source itself is missing. A file on an unplugged drive or
/// unreachable share is not gone, so its thumbnails stay.
fn source_is_gone(source: &Path, roots: &mut HashMap<PathBuf, bool>) -> bool {
    let missing = matches!(
        fs::symlink_metadata(source),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
    );
    if !missing {
        return false;
    }
    let Some(root) = source.ancestors().last() else {
        return true;
    };
    *roots
        .entry(root.to_path_buf())
        .or_insert_with(|| root.exists())
}

fn entry_is_settled(entry: &fs::DirEntry) -> bool {
    entry
        .metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > SWEEP_MIN_AGE)
}

/// Remove readable leftovers: thumbnails and source paths from versions that
/// did not encrypt them, and FFmpeg output or temp files from a crash.
pub fn remove_plaintext_thumbs(cache_dir: &Path) {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old_source = has_ext(&path, SOURCE_EXT)
            && path
                .file_stem()
                .is_some_and(|stem| stem.to_string_lossy().contains('_'));
        let plain = has_ext(&path, "jpg") || has_ext(&path, "tmp");
        if old_source || (plain && entry_is_settled(&entry)) {
            let _ = fs::remove_file(&path);
        }
    }
    let _ = fs::remove_file(cache_dir.join(".thumb-v3"));
}

/// Remove thumbnails that can no longer be used: the source was deleted, the
/// key changed, or the entry was made by an older thumbnail version.
pub fn sweep_thumb_cache(cache_dir: &Path) {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    let mut sources: HashMap<String, PathBuf> = HashMap::new();
    let mut thumbs: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let current = [format!("_{THUMB_VERSION}_"), format!("_{PREVIEW_VERSION}_")];
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry_is_settled(&entry) {
            continue;
        }
        let Some(hash) = entry_hash(&path).map(str::to_string) else {
            continue;
        };
        if has_ext(&path, SOURCE_EXT) {
            sources.insert(hash, path);
        } else if has_ext(&path, THUMB_EXT) {
            let name = path.to_string_lossy();
            if current.iter().any(|version| name.contains(version.as_str())) {
                thumbs.entry(hash).or_default().push(path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }

    // Includes thumbnails too young to sweep, which may share an older record.
    let in_use = hashes_with_thumbs(cache_dir);
    let mut roots = HashMap::new();
    for (hash, record) in &sources {
        let source = cache_crypto::read_sealed(record)
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let usable = source.is_some_and(|path| !source_is_gone(Path::new(&path), &mut roots));
        if usable && thumbs.remove(hash).is_some() {
            continue;
        }
        if !usable || !in_use.contains(hash) {
            let _ = fs::remove_file(record);
        }
    }
    // What is left has no usable source record.
    for path in thumbs.into_values().flatten() {
        let has_record = entry_hash(&path)
            .is_some_and(|hash| cache_dir.join(format!("{hash}.{SOURCE_EXT}")).is_file());
        if !has_record {
            let _ = fs::remove_file(path);
        }
    }
    CACHE_USED.store(u64::MAX, Ordering::Release);
}

fn hashes_with_thumbs(cache_dir: &Path) -> HashSet<String> {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return HashSet::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| has_ext(path, THUMB_EXT))
        .filter_map(|path| entry_hash(&path).map(str::to_string))
        .collect()
}

const VERBATIM_PREFIX: &str = r"\\?\";

fn strip_dir_prefix<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let dir = dir.trim_end_matches(['\\', '/']);
    if dir.is_empty() {
        return None;
    }
    let mut chars = path.char_indices();
    for expected in dir.chars() {
        let (_, actual) = chars.next()?;
        if !actual.eq_ignore_ascii_case(&expected) {
            return None;
        }
    }
    let offset = chars.next().map(|(index, _)| index).unwrap_or(path.len());
    let rest = &path[offset..];
    if rest.starts_with('\\') || rest.starts_with('/') {
        Some(rest.trim_start_matches(['\\', '/']))
    } else {
        None
    }
}

/// Migrate cache entries
#[tauri::command]
pub async fn migrate_thumbnail_cache(
    app: tauri::AppHandle,
    old_dir: String,
    new_dir: String,
) -> Result<usize, String> {
    let cache_dir = thumb_cache_dir(&app).to_path_buf();

    tauri::async_runtime::spawn_blocking(move || migrate_thumbs(&cache_dir, &old_dir, &new_dir))
        .await
        .map_err(|e| format!("Thread join error: {e}"))?
}

/// Carry thumbnails over to a renamed folder so they are not rebuilt.
fn migrate_thumbs(cache_dir: &Path, old_dir: &str, new_dir: &str) -> Result<usize, String> {
    // Cached names use canonical paths, which carry a `\\?\` prefix.
    let new_root = canonicalize_path(new_dir)?;
    let old_dir = old_dir.strip_prefix(VERBATIM_PREFIX).unwrap_or(old_dir);

    let entries = fs::read_dir(cache_dir).map_err(|e| format!("Failed to read cache: {e}"))?;
    let files: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();

    let mut moves: HashMap<String, PathBuf> = HashMap::new();
    for record in files.iter().filter(|path| has_ext(path, SOURCE_EXT)) {
        let Some(stored) = cache_crypto::read_sealed(record)
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            continue;
        };
        let stored = stored.strip_prefix(VERBATIM_PREFIX).unwrap_or(&stored);
        if let (Some(relative), Some(hash)) =
            (strip_dir_prefix(stored, old_dir), entry_hash(record))
        {
            moves.insert(hash.to_string(), new_root.join(relative));
        }
    }

    let mut migrated = 0usize;
    for thumb in files.iter().filter(|path| has_ext(path, THUMB_EXT)) {
        let Some(old_hash) = entry_hash(thumb) else {
            continue;
        };
        let (Some(source), Some(name)) =
            (moves.get(old_hash), thumb.file_name().and_then(|n| n.to_str()))
        else {
            continue;
        };
        let new_hash = path_hash(&source.to_string_lossy());
        let target = cache_dir.join(format!("{new_hash}{}", &name[old_hash.len()..]));
        if target.exists() {
            continue;
        }
        if let Some(bytes) = cache_crypto::read_sealed(thumb) {
            if store_thumb(&target, &bytes, source).is_ok() {
                migrated += 1;
            }
        }
    }

    Ok(migrated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_dir_prefix_respects_separators_and_case() {
        assert_eq!(
            strip_dir_prefix("C:\\Photos\\a.jpg", "C:\\Photos"),
            Some("a.jpg")
        );
        assert_eq!(
            strip_dir_prefix("c:\\photos\\sub\\a.jpg", "C:\\Photos\\"),
            Some("sub\\a.jpg")
        );
        assert_eq!(strip_dir_prefix("C:\\Photos2\\a.jpg", "C:\\Photos"), None);
        assert_eq!(strip_dir_prefix("C:\\Photos", "C:\\Photos"), None);
    }

    #[test]
    fn encodes_rgba_thumbnail_as_jpeg() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([240, 30, 60, 128]),
        ));
        let bytes =
            encode_dynamic_image_fast_jpeg(&img, 120).expect("RGBA thumbnails must encode");
        assert!(!bytes.is_empty());
        assert_eq!(&bytes[..2], &[0xff, 0xd8]);
    }

    #[test]
    fn fast_downscaler_flattens_alpha_over_black_and_preserves_aspect() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            400,
            200,
            image::Rgba([255, 255, 255, 0]),
        ));
        let bytes =
            encode_dynamic_image_fast_jpeg(&img, 120).expect("fast downscale should encode");
        assert_eq!(&bytes[..2], &[0xff, 0xd8]);
        let decoded = image::load_from_memory(&bytes).expect("valid JPEG output");
        assert_eq!(decoded.width(), 240);
        assert_eq!(decoded.height(), 120);
        let px = decoded.to_rgb8().get_pixel(120, 60).0;
        assert!(px[0] <= 2 && px[1] <= 2 && px[2] <= 2, "transparent pixels must flatten to black, got {px:?}");
    }

    #[test]
    fn reuses_larger_library_thumbnail_for_thumbnail_bar() {
        let dir = std::env::temp_dir().join("vyu-thumb-reuse-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let hash = "0123456789abcdef";
        let mtime = 1_700_000_000u64;
        let file_len = 1234u64;
        let lib_thumb = thumb_path_for(&dir, hash, mtime, file_len, 384);
        store_thumb(&lib_thumb, b"\xff\xd8\xff\xd9", Path::new("C:\\a.jpg")).unwrap();

        let reused = find_existing_cached_thumb(&dir, hash, mtime, file_len, 120);
        assert_eq!(reused.as_deref(), Some(lib_thumb.as_path()));

        // A 512px request must NOT reuse a smaller 384px cache entry.
        assert!(find_existing_cached_thumb(&dir, hash, mtime, file_len, 512).is_none());
        // A changed byte size must not match even when the mtime is restored.
        assert!(find_existing_cached_thumb(&dir, hash, mtime, file_len + 1, 120).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_cache_key_changes_with_source_size() {
        let a = preview_cache_key("hash", 10, 100, 4, 128);
        let b = preview_cache_key("hash", 10, 101, 4, 128);
        assert_ne!(a, b);
        let c = preview_cache_key("hash", 11, 100, 4, 128);
        assert_ne!(a, c);
    }

    fn age(path: &Path) {
        let old = SystemTime::now() - Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vyu-{name}-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn stored_thumbnails_are_unreadable_on_disk_and_readable_in_app() {
        let dir = test_dir("thumb-seal");
        let source = r"\\?\C:\Private\holiday.jpg";
        let hash = path_hash(source);
        let thumb = thumb_path_for(&dir, &hash, 1_700_000_000, 1234, 384);
        store_thumb(&thumb, b"\xff\xd8\xff picture", Path::new(source)).unwrap();

        assert_eq!(read_thumb(&thumb).as_deref(), Some(&b"\xff\xd8\xff picture"[..]));
        let files: Vec<_> = fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(files.len(), 2);
        for file in files {
            let raw = fs::read(file.path()).unwrap();
            assert!(!raw.starts_with(&[0xff, 0xd8]));
            assert!(!String::from_utf8_lossy(&raw).contains("holiday"));
            assert!(!file.file_name().to_string_lossy().contains("1700000000"));
        }

        fs::write(&thumb, b"damaged").unwrap();
        assert!(read_thumb(&thumb).is_none());
        assert!(!thumb.exists(), "damaged entries are dropped for a rebuild");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweep_removes_only_thumbnails_whose_source_is_gone() {
        let dir = test_dir("thumb-sweep");
        let kept = dir.join("kept.bin");
        fs::write(&kept, b"x").unwrap();
        let unplugged = ('D'..='Z')
            .map(|letter| format!("{letter}:\\"))
            .find(|root| !Path::new(root).exists())
            .map(|root| PathBuf::from(root).join("photo.jpg"));

        let store = |source: &Path| {
            let hash = path_hash(&source.to_string_lossy());
            let thumb = thumb_path_for(&dir, &hash, 1, 1, 384);
            store_thumb(&thumb, b"jpeg", source).unwrap();
            let record = dir.join(format!("{hash}.src"));
            age(&thumb);
            age(&record);
            (thumb, record)
        };
        let present = store(&kept);
        let deleted = store(&dir.join("deleted.bin"));
        let away = unplugged.as_deref().map(store);
        let orphan = store(&dir.join("orphan.bin"));
        fs::remove_file(&orphan.1).unwrap();
        let old_version = dir.join("abc_def_v2_384.vyt");
        fs::write(&old_version, b"x").unwrap();
        age(&old_version);

        sweep_thumb_cache(&dir);

        assert!(present.0.exists() && present.1.exists());
        assert!(!deleted.0.exists() && !deleted.1.exists());
        assert!(!orphan.0.exists() && !old_version.exists());
        if let Some((thumb, record)) = away {
            assert!(thumb.exists() && record.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn renamed_folders_keep_their_thumbnails() {
        let cache = test_dir("thumb-rename-cache");
        let root = test_dir("thumb-rename");
        let (old, new) = (root.join("Old"), root.join("New"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("a.jpg"), b"x").unwrap();
        let name = |file: &Path| {
            let canonical = fs::canonicalize(file).unwrap();
            let thumb = thumb_path_for(
                &cache,
                &path_hash(&canonical.to_string_lossy()),
                7,
                1,
                384,
            );
            (canonical, thumb)
        };
        let (source, thumb) = name(&old.join("a.jpg"));
        store_thumb(&thumb, b"jpeg", &source).unwrap();

        fs::rename(&old, &new).unwrap();
        let moved = migrate_thumbs(&cache, &old.to_string_lossy(), &new.to_string_lossy());

        assert_eq!(moved, Ok(1));
        let (_, renamed) = name(&new.join("a.jpg"));
        assert_eq!(read_thumb(&renamed).as_deref(), Some(&b"jpeg"[..]));
        let _ = fs::remove_dir_all(&cache);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn plaintext_from_older_versions_is_removed() {
        let dir = test_dir("thumb-plain");
        let thumb = thumb_path_for(&dir, "hash", 1, 1, 384);
        store_thumb(&thumb, b"jpeg", Path::new("C:\\a.jpg")).unwrap();
        for name in ["h_1_v3_384.jpg", "h_1_v3_384.src", "h.tmp"] {
            fs::write(dir.join(name), b"C:\\a.jpg").unwrap();
            age(&dir.join(name));
        }
        fs::write(dir.join("running.jpg"), b"x").unwrap();

        remove_plaintext_thumbs(&dir);

        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        let mut expected = vec![
            "hash.src".to_string(),
            "running.jpg".to_string(),
            thumb_file_name(&thumb),
        ];
        expected.sort();
        assert_eq!(left, expected);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trims_gray_letterbox_bars_from_audio_cover_art() {
        // 100x100 square with 20px light-gray bars top & bottom around colorful art
        let mut img = image::RgbaImage::from_pixel(100, 100, image::Rgba([220, 220, 220, 255]));
        for y in 20..80 {
            for x in 0..100 {
                img.put_pixel(x, y, image::Rgba([(x * 2) as u8, 40, (y * 2) as u8, 255]));
            }
        }
        let trimmed = crate::commands::thumbnail_win::trim_cover_letterbox_bars(
            &image::DynamicImage::ImageRgba8(img),
        );
        assert_eq!(trimmed.width(), 100);
        assert_eq!(trimmed.height(), 60);
    }

    #[test]
    #[ignore]
    fn bench_thumbnail_pipeline() {
        let corpus_dir = std::env::temp_dir().join("vyu-thumb-bench");
        assert!(corpus_dir.exists(), "Run corpus generator first");

        // Initialize bundled ffmpeg path
        let res_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        crate::util::init_ffmpeg_path(&res_dir);

        let mut files: Vec<String> = fs::read_dir(&corpus_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path().to_string_lossy().to_string())
            .collect();
        files.sort();

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        let bench_cache = std::env::temp_dir().join("vyu-thumb-bench-cache");
        let _ = fs::remove_dir_all(&bench_cache);
        fs::create_dir_all(&bench_cache).unwrap();

        let state = ThumbState::new();

        let run_pass = |label: &str, size: u32, paths: &[String]| {
            let t0 = std::time::Instant::now();
            let (ok_count, total_ipc_bytes): (usize, usize) = rt.block_on(async {
                let mut futs: FuturesUnordered<_> = paths
                    .iter()
                    .map(|p| {
                        let p_c = p.clone();
                        let state_ref = &state;
                        let cache_ref = bench_cache.as_path();
                        async move {
                            let r = thumbnail_for_path_inner(state_ref, cache_ref, &p_c, size).await;
                            r
                        }
                    })
                    .collect();
                let mut ok = 0usize;
                let mut ipc_bytes = 0usize;
                while let Some(res) = futs.next().await {
                    if let Ok(s) = res {
                        ipc_bytes += s.len();
                        if !s.is_empty() {
                            ok += 1;
                        }
                    }
                }
                (ok, ipc_bytes)
            });
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!(
                "[{label}] count={} ok={} elapsed={:.1}ms ({:.1} thumbs/s) ipc_payload={:.1}KB",
                paths.len(),
                ok_count,
                elapsed_ms,
                (paths.len() as f64) / (elapsed_ms / 1000.0).max(0.0001),
                (total_ipc_bytes as f64) / 1024.0
            );
        };

        // Per-category cold at size 384 (Library)
        for (cat, exts) in [
            ("JPEG", &["jpg"][..]),
            ("PNG", &["png"][..]),
            ("WEBP", &["webp"][..]),
            ("MP4", &["mp4"][..]),
            ("MKV", &["mkv"][..]),
            ("MP3_NOCOVER", &["nocover"][..]),
            ("MP3_COVER", &["cover_"][..]),
        ] {
            let subset: Vec<String> = files
                .iter()
                .filter(|f| {
                    let lower = f.to_lowercase();
                    exts.iter().any(|e| lower.contains(e))
                })
                .cloned()
                .collect();
            run_pass(&format!("COLD_384_{cat}"), 384, &subset);
        }

        // Clear cache and run full mixed corpus at 120 (ThumbnailBar) and 384 (Library)
        let _ = fs::remove_dir_all(&bench_cache);
        fs::create_dir_all(&bench_cache).unwrap();
        run_pass("FULL_COLD_120_BAR", 120, &files);
        run_pass("FULL_WARM_120_BAR", 120, &files);

        let _ = fs::remove_dir_all(&bench_cache);
        fs::create_dir_all(&bench_cache).unwrap();
        run_pass("FULL_COLD_384_LIB", 384, &files);
        run_pass("FULL_WARM_384_LIB", 384, &files);

        let _ = fs::remove_dir_all(&bench_cache);
    }
}
