use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use futures::StreamExt;
use tauri::Manager;

use crate::cache_crypto;
use crate::commands::comics::comic_first_page_bytes;
use crate::commands::thumbnail_win::{
    clean_cover_art_bytes_to_jpeg, decode_bytes_wic_to_jpeg, decode_image_wic_to_jpeg,
    encode_dynamic_image_fast_jpeg, extract_audio_cover_fast, extract_raw_embedded_jpeg_fast,
    extract_shell_thumbnail_to_jpeg,
};
use crate::constants::{DOCUMENT_EXTS_RUST, FFMPEG_THUMB_TIMEOUT, THUMB_SHORT_SIDE};
use crate::types::{MediaKind, ThumbState};
use crate::util::{
    canonicalize_path, decode_image_bytes, format_data_url, linear_light_filter, open_image_auto,
    run_ffmpeg_to_stdout, IMAGE_MAX_ALLOC, IMAGE_MAX_DIMENSION,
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
/// Guards the background full-directory recount scheduled by the first write.
static CACHE_SCAN_ACTIVE: AtomicBool = AtomicBool::new(false);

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

const FFMPEG_MAX_THUMB_BYTES: usize = 4 * 1024 * 1024;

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

/// Persist an encrypted thumbnail + `.src` record to disk. Called by
/// `ThumbDiskWriter` on the dedicated background writer thread.
pub(crate) fn persist_thumb_blocking(
    thumb_path: &Path,
    jpeg_bytes: &[u8],
    orig_path: &Path,
    hash: &str,
    known_sources: &std::sync::RwLock<HashSet<String>>,
) -> Result<(), String> {
    if let Some(dir) = thumb_path.parent() {
        let already_known = known_sources
            .read()
            .ok()
            .is_some_and(|set| set.contains(hash));
        if !already_known {
            let source = dir.join(format!("{hash}.{SOURCE_EXT}"));
            if !source.is_file() {
                cache_crypto::write_sealed(&source, orig_path.to_string_lossy().as_bytes())?;
            }
            if let Ok(mut set) = known_sources.write() {
                if set.len() >= 16_384 {
                    set.clear();
                }
                set.insert(hash.to_string());
            }
        }
    }
    cache_crypto::write_sealed(thumb_path, jpeg_bytes)
}

/// Decrypt a cached thumbnail. Confirmed corrupt entries are dropped so the
/// next request rebuilds them; missing/transient I/O errors are left untouched.
pub fn read_thumb(thumb_path: &Path) -> Option<Vec<u8>> {
    match cache_crypto::read_sealed_outcome(thumb_path) {
        cache_crypto::ReadSealedOutcome::Ok(bytes) => Some(bytes),
        cache_crypto::ReadSealedOutcome::Corrupt => {
            let _ = fs::remove_file(thumb_path);
            None
        }
        cache_crypto::ReadSealedOutcome::Missing => None,
    }
}

fn generate_video_frame_bytes(
    path: &str,
    size: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Option<Vec<u8>>, String> {
    let scale = format!("scale={size}:{size}:force_original_aspect_ratio=decrease:flags=area");
    let at_one_second = run_ffmpeg_to_stdout(
        &[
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
            "-c:v",
            "mjpeg",
            "-q:v",
            "3",
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        FFMPEG_THUMB_TIMEOUT,
        true,
        cancel,
        FFMPEG_MAX_THUMB_BYTES,
    )?;
    if at_one_second.is_some() {
        return Ok(at_one_second);
    }

    // Short clips or files whose first keyframe is past 1s produce no frame
    // at the 1s keyframe seek. Fall back to the first decodable frame.
    run_ffmpeg_to_stdout(
        &[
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
            "-c:v",
            "mjpeg",
            "-q:v",
            "3",
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        FFMPEG_THUMB_TIMEOUT,
        true,
        cancel,
        FFMPEG_MAX_THUMB_BYTES,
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

fn generate_video_preview_frame_bytes(
    path: &str,
    time_secs: f64,
    width: u32,
    keyframe_only: bool,
) -> Result<Option<Vec<u8>>, String> {
    let seek = format!("{time_secs:.3}");
    let scale = format!("scale={width}:-2:flags=bilinear,format=yuvj420p");
    if keyframe_only {
        // Keyframe-only seeking keeps hover previews fast on long-GOP and
        // high-resolution sources; the frame may be from a nearby keyframe.
        run_ffmpeg_to_stdout(
            &[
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
                "-c:v",
                "mjpeg",
                "-q:v",
                "7",
                "-f",
                "image2pipe",
                "pipe:1",
            ],
            FFMPEG_PREVIEW_TIMEOUT,
            false,
            None,
            FFMPEG_MAX_THUMB_BYTES,
        )
    } else {
        run_ffmpeg_to_stdout(
            &[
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
                "-c:v",
                "mjpeg",
                "-q:v",
                "7",
                "-f",
                "image2pipe",
                "pipe:1",
            ],
            FFMPEG_PREVIEW_ACCURATE_TIMEOUT,
            false,
            None,
            FFMPEG_MAX_THUMB_BYTES,
        )
    }
}

fn generate_ffmpeg_image_frame_bytes(
    path: &str,
    size: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Option<Vec<u8>>, String> {
    let mut scale = format!("scale={size}:{size}:force_original_aspect_ratio=decrease:flags=area");
    if let Some(filter) = linear_light_filter(path) {
        scale = format!("{scale},{filter}");
    }
    run_ffmpeg_to_stdout(
        &[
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
            "-c:v",
            "mjpeg",
            "-q:v",
            "3",
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        FFMPEG_THUMB_TIMEOUT,
        true,
        cancel,
        FFMPEG_MAX_THUMB_BYTES,
    )
}

fn try_extract_audio_cover_art_bytes(
    path: &str,
    size: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Option<Vec<u8>>, String> {
    // Always scale embedded cover art to the thumbnail bound so multi-megabyte
    // album covers never bloat the encrypted cache or WebView2 decode memory.
    let scale = format!("scale={size}:{size}:force_original_aspect_ratio=decrease:flags=area");
    run_ffmpeg_to_stdout(
        &[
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
            "-vf",
            &scale,
            "-c:v",
            "mjpeg",
            "-q:v",
            "4",
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        FFMPEG_THUMB_TIMEOUT,
        true,
        cancel,
        FFMPEG_MAX_THUMB_BYTES,
    )
}

// Extract embedded JPEG preview from RAW file directly to memory
fn try_extract_raw_preview_bytes(
    path: &str,
    cancel: Option<&AtomicBool>,
) -> Result<Option<Vec<u8>>, String> {
    let stream_idx = crate::util::find_embedded_jpeg_stream(path);
    let idx = match stream_idx {
        Some(i) => i,
        None => return Ok(None),
    };

    run_ffmpeg_to_stdout(
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            path,
            "-map",
            &format!("0:v:{idx}"),
            "-c:v",
            "copy",
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        FFMPEG_THUMB_TIMEOUT,
        true,
        cancel,
        16 * 1024 * 1024,
    )
}

// FFmpeg thumbnail (pure in-memory piping — returns JPEG bytes without writing disk)
fn thumbnail_bytes_via_ffmpeg(
    path: &str,
    kind: &MediaKind,
    size: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>, String> {
    let result = if kind.is_video {
        generate_video_frame_bytes(path, size, cancel)
    } else if kind.is_ffmpeg_image || (kind.is_image && !kind.is_raw) {
        generate_ffmpeg_image_frame_bytes(path, size, cancel)
    } else if kind.is_raw {
        // Fast path: extract embedded JPEG preview into memory, decode + scale via WIC
        if let Ok(Some(raw_jpeg)) = try_extract_raw_preview_bytes(path, cancel) {
            if let Ok(scaled) = decode_bytes_wic_to_jpeg(&raw_jpeg, size) {
                return Ok(scaled);
            }
            if let Ok(img) = decode_image_bytes(&raw_jpeg) {
                return encode_dynamic_image_fast_jpeg(&img, size);
            }
        }
        generate_ffmpeg_image_frame_bytes(path, size, cancel)
    } else if kind.is_audio {
        match try_extract_audio_cover_art_bytes(path, size, cancel) {
            Ok(Some(bytes)) => Ok(Some(bytes)),
            Err(e) if e == "cancelled" => Err(e),
            // No waveform fallback — placeholder icon shown by frontend
            _ => Ok(None),
        }
    } else {
        return Err("Unsupported media type for thumbnail".into());
    };
    match result {
        Ok(Some(bytes)) if !bytes.is_empty() => Ok(bytes),
        Ok(_) => {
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

/// Fast canonicalization: caches canonicalized parent directories within a
/// lookup batch so scanning a folder of 1,000 files makes 1 `fs::canonicalize`
/// syscall instead of 1,000.
fn fast_canonicalize_path(
    canon_cache: &mut HashMap<PathBuf, PathBuf>,
    path: &str,
) -> Result<PathBuf, String> {
    let p = Path::new(path);
    if let (Some(parent), Some(file_name)) = (p.parent(), p.file_name()) {
        if !parent.as_os_str().is_empty() {
            if let Some(canon_parent) = canon_cache.get(parent) {
                return Ok(canon_parent.join(file_name));
            }
            if let Ok(canon_parent) = fs::canonicalize(parent) {
                if canon_cache.len() >= 512 {
                    canon_cache.clear();
                }
                canon_cache.insert(parent.to_path_buf(), canon_parent.clone());
                return Ok(canon_parent.join(file_name));
            }
        }
    }
    canonicalize_path(path)
}

/// Check if an exact cached thumbnail exists, or if a larger canonical/legacy
/// library preset (`384`/`512`) is already cached — reusing the larger JPEG
/// avoids duplicate decoding and preserves existing caches across upgrades.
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
    } else if thumb_size == 384 {
        let candidate = thumb_path_for(cache_dir, hash, mtime, file_len, 512);
        if candidate.is_file() {
            return Some(candidate);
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

struct ThumbJob {
    canonical: String,
    ext: String,
    kind: MediaKind,
    hash: String,
    mtime: u64,
    file_len: u64,
    thumb_size: u32,
}

enum ThumbLookup {
    Ready(String),
    Generate(ThumbJob),
}

enum PreviewLookup {
    Cached(Vec<u8>),
    Generate {
        canonical: String,
        cache_key: String,
        preview_path: PathBuf,
    },
}

/// Resolve metadata and look for a cache hit. Runs on a blocking thread so
/// filesystem I/O never stalls the async runtime.
fn prepare_thumbnail(
    cache_dir: &Path,
    path: &str,
    thumb_size: u32,
    canon_cache: &mut HashMap<PathBuf, PathBuf>,
) -> Result<ThumbLookup, String> {
    // Callers control this value over IPC; keep it inside a sane range instead
    // of trusting it for cache keys and image resizes.
    let thumb_size = clamp_thumb_size(thumb_size);
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let kind = MediaKind::from_ext(&ext);

    if !kind.is_image && !kind.is_video && !kind.is_audio && !kind.is_document && !kind.is_comic {
        return Ok(ThumbLookup::Ready(String::new()));
    }

    // Fast canonicalization (1 syscall per folder instead of per file).
    let canonical = fast_canonicalize_path(canon_cache, path)?;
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
        return cached_document_thumbnail(cache_dir, &hash, mtime, file_len, thumb_size)
            .map(ThumbLookup::Ready);
    }

    // Fast path 1: disk cache hit (zero worker threads, zero file read, zero base64!).
    if let Some(existing) =
        find_existing_cached_thumb(cache_dir, &hash, mtime, file_len, thumb_size)
    {
        return Ok(ThumbLookup::Ready(thumb_file_name(&existing)));
    }

    Ok(ThumbLookup::Generate(ThumbJob {
        canonical: canon_str,
        ext,
        kind,
        hash,
        mtime,
        file_len,
        thumb_size,
    }))
}

fn prepare_thumbnail_batch(
    cache_dir: &Path,
    paths: Vec<String>,
    thumb_size: u32,
) -> Vec<(String, Result<ThumbLookup, String>)> {
    let mut canon_cache = HashMap::new();
    paths
        .into_iter()
        .map(|path| {
            let lookup = prepare_thumbnail(cache_dir, &path, thumb_size, &mut canon_cache);
            (path, lookup)
        })
        .collect()
}

// Generate and cache a thumbnail for a path that missed the disk cache.
// Returns the on-disk cached `.vyt` filename (served via `vyuthumb://` with
// an in-memory fast path) or an empty string when the file has no thumbnail.
async fn generate_thumbnail(
    state: &ThumbState,
    cache_dir: &Path,
    job: ThumbJob,
    priority: u8,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }

    let ThumbJob {
        canonical: canon_str,
        ext,
        kind,
        hash,
        mtime,
        file_len,
        thumb_size,
    } = job;

    let thumb_path_outer = thumb_path_for(cache_dir, &hash, mtime, file_len, thumb_size);
    let expected_name = thumb_file_name(&thumb_path_outer);

    // Fast path 1b: already in RAM or queued for async disk persistence.
    if state.mem_cache.get(&expected_name).is_some()
        || state.disk_writer.has_pending(&expected_name)
    {
        return Ok(expected_name);
    }

    // Fast path 2: negative cache hit (coverless audio / permanently unthumbnailable).
    let neg_key = format!("{hash}_{mtime}_{file_len}");
    if let Ok(neg) = state.negative_cache.read() {
        if neg.contains(&neg_key) {
            return Ok(String::new());
        }
    }

    // In-flight deduplication keyed by exact source version + size so an edit
    // never attaches to a stale generation still running.
    let inflight_key = format!("{hash}_{mtime}_{file_len}_{thumb_size}");
    if let Some(rx) = state.inflight.register(&inflight_key).await {
        return rx.await.unwrap_or(Ok(String::new()));
    }

    let path_c = canon_str.clone();
    let ext_c = ext;
    let kind_c = kind.clone();
    let cancel_c = Arc::clone(&cancel);
    let thumb_path_c = thumb_path_outer.clone();

    let pool = state.pool_for_kind(&kind);
    let job_result = match tokio::time::timeout(
        THUMBNAIL_JOB_TIMEOUT,
        pool.run_with_priority(priority, Arc::clone(&cancel_c), move || -> Result<Option<(String, Vec<u8>)>, String> {
            if cancel_c.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }

            // Double-check disk cache inside worker in case a peer just finished it.
            if thumb_path_c.is_file() {
                return Ok(Some((thumb_file_name(&thumb_path_c), Vec::new())));
            }

            let orig = Path::new(&path_c);

            // Decode + downscale + JPEG encode purely in memory. Encrypted disk
            // persistence runs asynchronously on `state.disk_writer` so the
            // frontend paints the thumbnail immediately from RAM.
            let produced_bytes: Option<Vec<u8>> = if kind_c.is_comic {
                let page_bytes = comic_first_page_bytes(&path_c)?;
                let jpeg = decode_bytes_wic_to_jpeg(&page_bytes, thumb_size).or_else(|_| {
                    let img = decode_image_bytes(&page_bytes)?;
                    encode_dynamic_image_fast_jpeg(&img, thumb_size)
                })?;
                Some(jpeg)
            } else if kind_c.is_audio {
                match extract_audio_cover_fast(orig, &ext_c) {
                    Some(Ok(cover_bytes)) => {
                        let jpeg = clean_cover_art_bytes_to_jpeg(&cover_bytes, thumb_size)
                            .or_else(|_| decode_bytes_wic_to_jpeg(&cover_bytes, thumb_size))
                            .or_else(|_| {
                                let img = decode_image_bytes(&cover_bytes)?;
                                encode_dynamic_image_fast_jpeg(&img, thumb_size)
                            })?;
                        Some(jpeg)
                    }
                    Some(Err(())) => {
                        // Definitively no cover art in ID3/FLAC/MP4/WAV.
                        None
                    }
                    None => {
                        // Unhandled container (e.g., OGG/WMA): low-priority FFmpeg fallback.
                        let bytes = thumbnail_bytes_via_ffmpeg(
                            &path_c,
                            &kind_c,
                            thumb_size,
                            Some(&cancel_c),
                        )?;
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
                    Some(jpeg)
                } else {
                    if cancel_c.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    // Tier 2: Optimized low-priority keyframe-only FFmpeg pipe fallback.
                    let bytes = thumbnail_bytes_via_ffmpeg(
                        &path_c,
                        &kind_c,
                        thumb_size,
                        Some(&cancel_c),
                    )?;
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
                    Some(jpeg)
                } else if let Ok(jpeg) = extract_shell_thumbnail_to_jpeg(&path_c, thumb_size, false)
                {
                    Some(jpeg)
                } else {
                    if cancel_c.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    let bytes = thumbnail_bytes_via_ffmpeg(
                        &path_c,
                        &kind_c,
                        thumb_size,
                        Some(&cancel_c),
                    )?;
                    Some(bytes)
                }
            } else if kind_c.is_ffmpeg_image {
                // GIF/HEIC/HEIF: try SIMD WIC or Shell first before spawning FFmpeg.
                if let Ok(jpeg) = decode_image_wic_to_jpeg(orig, thumb_size) {
                    Some(jpeg)
                } else if let Ok(jpeg) = extract_shell_thumbnail_to_jpeg(&path_c, thumb_size, false)
                {
                    Some(jpeg)
                } else {
                    if cancel_c.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    let bytes = thumbnail_bytes_via_ffmpeg(
                        &path_c,
                        &kind_c,
                        thumb_size,
                        Some(&cancel_c),
                    )?;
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
                    Some(jpeg)
                } else {
                    // Tier 2: Pure-Rust in-process decoder (WebP, AVIF, etc.) + fused
                    // single-pass integer box downscale + WIC SIMD JPEG encode.
                    let use_ffmpeg_for_large = !is_jpeg && file_len > 50 * 1024 * 1024;
                    if !use_ffmpeg_for_large {
                        let decoded = open_jpeg_scaled(orig, thumb_size).or_else(|_| {
                            open_image_auto(orig)
                                .map_err(|e| format!("Failed to open image: {e}"))
                        });
                        match decoded {
                            Ok(img) => Some(encode_dynamic_image_fast_jpeg(&img, thumb_size)?),
                            Err(_) => {
                                if cancel_c.load(Ordering::Relaxed) {
                                    return Err("cancelled".into());
                                }
                                let bytes = thumbnail_bytes_via_ffmpeg(
                                    &path_c,
                                    &kind_c,
                                    thumb_size,
                                    Some(&cancel_c),
                                )?;
                                Some(bytes)
                            }
                        }
                    } else {
                        if cancel_c.load(Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        let bytes = thumbnail_bytes_via_ffmpeg(
                            &path_c,
                            &kind_c,
                            thumb_size,
                            Some(&cancel_c),
                        )?;
                        Some(bytes)
                    }
                }
            };

            match produced_bytes {
                Some(bytes) if !bytes.is_empty() => {
                    Ok(Some((thumb_file_name(&thumb_path_c), bytes)))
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
        Some((file_name, bytes)) => {
            if !bytes.is_empty() {
                let shared = Arc::new(bytes);
                state.mem_cache.insert(file_name.clone(), Arc::clone(&shared));
                let cache_dir_for_write = cache_dir.to_path_buf();
                state.disk_writer.enqueue(
                    file_name.clone(),
                    thumb_path_outer,
                    PathBuf::from(canon_str),
                    hash,
                    shared,
                    move |written_len| record_cache_write(written_len, &cache_dir_for_write),
                );
            }
            file_name
        }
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

/// Single-path helper used by tests and benchmarks.
#[cfg(test)]
async fn thumbnail_for_path_inner(
    state: &ThumbState,
    cache_dir: &Path,
    path: &str,
    thumb_size: u32,
) -> Result<String, String> {
    let cache_dir_c = cache_dir.to_path_buf();
    let path_c = path.to_string();
    let lookup = tauri::async_runtime::spawn_blocking(move || {
        let mut canon_cache = HashMap::new();
        prepare_thumbnail(&cache_dir_c, &path_c, thumb_size, &mut canon_cache)
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))??;
    match lookup {
        ThumbLookup::Ready(result) => Ok(result),
        ThumbLookup::Generate(job) => {
            generate_thumbnail(state, cache_dir, job, 0, Arc::new(AtomicBool::new(false))).await
        }
    }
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

    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    let path_c = path.clone();
    let cache_dir_c = cache_dir.clone();
    let lookup = tauri::async_runtime::spawn_blocking(move || -> Result<PreviewLookup, String> {
        let canonical = canonicalize_path(&path_c)?;
        let canonical_str = canonical.to_string_lossy().to_string();
        let hash = path_hash(&canonical_str);
        let (mtime, file_len) = source_stamp(&canonical);
        let cache_key = preview_cache_key(&hash, mtime, file_len, bucket, width);
        let preview_path = cache_dir_c.join(format!("{cache_key}.{THUMB_EXT}"));
        if preview_path.is_file() {
            if let Some(bytes) = read_thumb(&preview_path) {
                return Ok(PreviewLookup::Cached(bytes));
            }
        }
        Ok(PreviewLookup::Generate {
            canonical: canonical_str,
            cache_key,
            preview_path,
        })
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))??;
    let (canonical_str, cache_key, preview_path) = match lookup {
        PreviewLookup::Cached(bytes) => return Ok(format_data_url(&bytes)),
        PreviewLookup::Generate {
            canonical,
            cache_key,
            preview_path,
        } => (canonical, cache_key, preview_path),
    };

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
        // Try an accurate frame first, but bail out quickly. Long-GOP or very
        // high-resolution sources fall back to a nearby keyframe. A failed or
        // timed-out attempt must not abort the fallback chain.
        let mut bytes = if prefer_fast {
            None
        } else {
            generate_video_preview_frame_bytes(&path_c, time_secs, width, false)
                .ok()
                .flatten()
        };
        if bytes.is_none() {
            bytes = generate_video_preview_frame_bytes(&path_c, time_secs, width, true)
                .ok()
                .flatten();
        }
        // Near the end of a video the next keyframe may be past EOF; step back.
        if bytes.is_none() && time_secs > 10.0 {
            bytes = generate_video_preview_frame_bytes(&path_c, time_secs - 10.0, width, true)
                .ok()
                .flatten();
        }
        // Absolute last resort: the first decodable frame, so the hover frame
        // never collapses into a timestamp-only tooltip.
        if bytes.is_none() {
            bytes = generate_video_preview_frame_bytes(&path_c, 0.0, width, true)
                .ok()
                .flatten();
        }
        if bytes.is_none() {
            bytes = generate_video_preview_frame_bytes(&path_c, 0.0, width, false)
                .ok()
                .flatten();
        }
        let Some(bytes) = bytes.filter(|b| !b.is_empty()) else {
            return Ok(Vec::new());
        };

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

enum ThumbTaskEvent {
    Lookup(Vec<(String, Result<ThumbLookup, String>)>),
    Thumb(String, Result<String, String>),
}

const LOOKUP_TARGET_CHUNKS: usize = 16;
const LOOKUP_MIN_CHUNK_SIZE: usize = 64;

fn lookup_chunk_size(total: usize) -> usize {
    (total / LOOKUP_TARGET_CHUNKS).max(LOOKUP_MIN_CHUNK_SIZE)
}

fn spawn_lookup_chunks<'a>(
    events: &mut FuturesUnordered<BoxFuture<'a, ThumbTaskEvent>>,
    cache_dir: &Path,
    paths: &[String],
    thumb_size: u32,
) {
    let chunk_size = lookup_chunk_size(paths.len());
    for chunk in paths.chunks(chunk_size) {
        let chunk = chunk.to_vec();
        let cache_dir_c = cache_dir.to_path_buf();
        events.push(Box::pin(async move {
            let fallback = chunk.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                prepare_thumbnail_batch(&cache_dir_c, chunk, thumb_size)
            })
            .await;
            let outcomes = match result {
                Ok(outcomes) => outcomes,
                Err(e) => fallback
                    .into_iter()
                    .map(|path| (path, Err(format!("Thread join error: {e}"))))
                    .collect(),
            };
            ThumbTaskEvent::Lookup(outcomes)
        }));
    }
}

/// Cancel one or more in-flight thumbnail batches (e.g. when the user scrolled
/// past a viewport). Queued jobs are dropped immediately before touching disk or CPU.
#[tauri::command]
pub fn cancel_thumbnail_batches(
    state: tauri::State<'_, ThumbState>,
    batch_ids: Vec<u64>,
) {
    state.cancel_batches(&batch_ids);
}

struct BatchCleanupGuard<'a> {
    state: &'a ThumbState,
    batch_id: Option<u64>,
}

impl Drop for BatchCleanupGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.batch_id {
            self.state.finish_batch(id);
        }
    }
}

/// Streaming thumbnail command — emits each thumbnail over a Tauri `Channel`
/// the exact millisecond it finishes, eliminating head-of-line batch stalls.
/// Supports priority scheduling (`"high"` vs `"low"`) and batch cancellation.
#[tauri::command]
pub async fn stream_thumbnails(
    app: tauri::AppHandle,
    state: tauri::State<'_, ThumbState>,
    paths: Vec<String>,
    size: Option<u32>,
    priority: Option<String>,
    batch_id: Option<u64>,
    on_event: tauri::ipc::Channel<ThumbStreamItem>,
) -> Result<(), String> {
    let thumb_size = size.unwrap_or(THUMB_SHORT_SIDE);
    let prio: u8 = if priority.as_deref() == Some("low") { 1 } else { 0 };
    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    let state_ref: &ThumbState = &state;
    let cancel = match batch_id {
        Some(id) => state_ref.register_batch(id),
        None => Arc::new(AtomicBool::new(false)),
    };
    let _cleanup = BatchCleanupGuard {
        state: state_ref,
        batch_id,
    };

    let mut events: FuturesUnordered<BoxFuture<'_, ThumbTaskEvent>> = FuturesUnordered::new();
    spawn_lookup_chunks(&mut events, &cache_dir, &paths, thumb_size);

    while let Some(event) = events.next().await {
        match event {
            ThumbTaskEvent::Lookup(outcomes) => {
                for (path, lookup) in outcomes {
                    if cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    match lookup {
                        Ok(ThumbLookup::Ready(thumb)) => {
                            if on_event.send(ThumbStreamItem { path, thumb }).is_err() {
                                cancel.store(true, Ordering::Relaxed);
                            }
                        }
                        Ok(ThumbLookup::Generate(job)) => {
                            let cache_dir_c = cache_dir.clone();
                            let cancel_c = Arc::clone(&cancel);
                            events.push(Box::pin(async move {
                                let result = generate_thumbnail(
                                    state_ref,
                                    &cache_dir_c,
                                    job,
                                    prio,
                                    cancel_c,
                                )
                                .await;
                                ThumbTaskEvent::Thumb(path, result)
                            }));
                        }
                        Err(_) => {
                            if on_event
                                .send(ThumbStreamItem {
                                    path,
                                    thumb: String::new(),
                                })
                                .is_err()
                            {
                                cancel.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
            ThumbTaskEvent::Thumb(path, result) => {
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                if let Err(ref e) = result {
                    if e == "cancelled" {
                        continue;
                    }
                }
                let thumb = result.unwrap_or_default();
                if on_event.send(ThumbStreamItem { path, thumb }).is_err() {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        }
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
    let cancel = Arc::new(AtomicBool::new(false));

    let mut events: FuturesUnordered<BoxFuture<'_, ThumbTaskEvent>> = FuturesUnordered::new();
    spawn_lookup_chunks(&mut events, &cache_dir, &paths, thumb_size);

    let mut results = HashMap::new();
    while let Some(event) = events.next().await {
        match event {
            ThumbTaskEvent::Lookup(outcomes) => {
                for (path, lookup) in outcomes {
                    match lookup {
                        Ok(ThumbLookup::Ready(thumb)) => {
                            results.insert(path, thumb);
                        }
                        Ok(ThumbLookup::Generate(job)) => {
                            let cache_dir_c = cache_dir.clone();
                            let cancel_c = Arc::clone(&cancel);
                            events.push(Box::pin(async move {
                                let result = generate_thumbnail(
                                    state_ref,
                                    &cache_dir_c,
                                    job,
                                    0,
                                    cancel_c,
                                )
                                .await;
                                ThumbTaskEvent::Thumb(path, result)
                            }));
                        }
                        Err(_) => {
                            results.insert(path, String::new());
                        }
                    }
                }
            }
            ThumbTaskEvent::Thumb(path, result) => {
                results.insert(path, result.unwrap_or_default());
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

fn remove_thumb_entries(
    cache_dir: &Path,
    path: &str,
    state: Option<&ThumbState>,
) -> Result<u64, String> {
    let hashes = match canonicalize_path(path) {
        Ok(canonical) => vec![path_hash(&canonical.to_string_lossy())],
        // The source is already gone; cached names use its verbatim form.
        Err(_) => vec![path_hash(&format!("{VERBATIM_PREFIX}{path}")), path_hash(path)],
    };
    if let Some(st) = state {
        for h in &hashes {
            st.disk_writer.invalidate_hash_prefix(h);
            st.mem_cache.remove_by_hash_prefix(h);
            if let Ok(mut ks) = st.known_sources.write() {
                ks.remove(h);
            }
        }
    }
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
    let state = app.try_state::<ThumbState>();
    remove_thumb_entries(&cache_dir, path, state.as_deref()).unwrap_or(0)
}

/// Remove every cached thumbnail for one source path. Used when a protected
/// document is closed so its rendered pages do not outlive the viewer session.
#[tauri::command]
pub async fn remove_thumbnail(
    app: tauri::AppHandle,
    state: tauri::State<'_, ThumbState>,
    path: String,
) -> Result<u64, String> {
    let cache_dir = thumb_cache_dir(&app).to_path_buf();
    let hashes = match canonicalize_path(&path) {
        Ok(canonical) => vec![path_hash(&canonical.to_string_lossy())],
        Err(_) => vec![path_hash(&format!("{VERBATIM_PREFIX}{path}")), path_hash(&path)],
    };
    for h in &hashes {
        state.disk_writer.invalidate_hash_prefix(h);
        state.mem_cache.remove_by_hash_prefix(h);
        if let Ok(mut ks) = state.known_sources.write() {
            ks.remove(h);
        }
    }
    tauri::async_runtime::spawn_blocking(move || remove_thumb_entries(&cache_dir, &path, None))
        .await
        .map_err(|e| format!("Thread join error: {e}"))?
}

// Record cache entry
fn record_cache_write(written_bytes: u64, cache_dir: &Path) {
    let prev = CACHE_USED.fetch_add(written_bytes, Ordering::AcqRel);
    if prev == u64::MAX {
        // First write (or first after an invalidation) — the sentinel wrapped.
        // Measure the cache directory in the background so a thumbnail worker
        // never blocks on the initial size scan.
        schedule_cache_scan(cache_dir);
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

fn schedule_cache_scan(cache_dir: &Path) {
    if CACHE_SCAN_ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let dir = cache_dir.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("vyu-thumb-cache-scan".into())
        .spawn(move || {
            let actual = compute_cache_size(&dir);
            CACHE_USED.store(actual, Ordering::Release);
            if actual > cache_limit_bytes() {
                try_evict_cache(&dir);
            }
            CACHE_SCAN_ACTIVE.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        let actual = compute_cache_size(cache_dir);
        CACHE_USED.store(actual, Ordering::Release);
        if actual > cache_limit_bytes() {
            try_evict_cache(cache_dir);
        }
        CACHE_SCAN_ACTIVE.store(false, Ordering::Release);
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
    if let Some(state) = app.try_state::<ThumbState>() {
        state.disk_writer.clear_all();
        state.mem_cache.clear();
        if let Ok(mut neg) = state.negative_cache.write() {
            neg.clear();
        }
        if let Ok(mut ks) = state.known_sources.write() {
            ks.clear();
        }
    }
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
/// Only files last written before `started` go, so running jobs are left alone.
pub fn remove_plaintext_thumbs(cache_dir: &Path, started: SystemTime) {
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
        let leftover = plain
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified < started);
        if old_source || leftover {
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
    fn extreme_aspect_ratios_never_upscale_or_overallocate() {
        use crate::commands::thumbnail_win::compute_short_side_dims;
        // 100x4000 at 384 must NOT upscale width to 384 (which would produce 384x15360!)
        let (w, h) = compute_short_side_dims(100, 4000, 384);
        assert!(w <= 100 && h <= 768, "got {w}x{h}");
        // 10x10000 at 384 must cap at 768 long side
        let (w2, h2) = compute_short_side_dims(10, 10000, 384);
        assert!(w2 <= 10 && h2 <= 768, "got {w2}x{h2}");
        // Normal 4K 16:9 stays crisp at 683x384
        assert_eq!(compute_short_side_dims(3840, 2160, 384), (683, 384));
        // Small image never upscales
        assert_eq!(compute_short_side_dims(200, 150, 384), (200, 150));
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

        // Canonical 384px reuses legacy 512px entries seamlessly.
        let legacy_512 = thumb_path_for(&dir, "fedcba9876543210", mtime, file_len, 512);
        store_thumb(&legacy_512, b"\xff\xd8\xff\xd9", Path::new("C:\\b.jpg")).unwrap();
        let reused_512 = find_existing_cached_thumb(&dir, "fedcba9876543210", mtime, file_len, 384);
        assert_eq!(reused_512.as_deref(), Some(legacy_512.as_path()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lookup_chunks_bound_blocking_task_count() {
        assert_eq!(lookup_chunk_size(10_000), 625);
        assert_eq!(lookup_chunk_size(100), 64);
        assert_eq!(lookup_chunk_size(0), 64);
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
        // The temp folder can be a short 8.3 path, which never matches a stored one.
        let root = fs::canonicalize(test_dir("thumb-rename")).unwrap();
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

        remove_plaintext_thumbs(&dir, SystemTime::now() - Duration::from_secs(60));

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

        let reset_cold = |state: &ThumbState| {
            state.disk_writer.drain();
            state.disk_writer.clear_all();
            state.mem_cache.clear();
            if let Ok(mut neg) = state.negative_cache.write() {
                neg.clear();
            }
            if let Ok(mut ks) = state.known_sources.write() {
                ks.clear();
            }
            let _ = fs::remove_dir_all(&bench_cache);
            fs::create_dir_all(&bench_cache).unwrap();
        };

        let run_pass = |label: &str, size: u32, paths: &[String], drain_disk: bool| {
            let t0 = std::time::Instant::now();
            let (ok_count, total_ipc_bytes): (usize, usize) = rt.block_on(async {
                let mut futs: FuturesUnordered<_> = paths
                    .iter()
                    .map(|p| {
                        let p_c = p.clone();
                        let state_ref = &state;
                        let cache_ref = bench_cache.as_path();
                        async move {
                            thumbnail_for_path_inner(state_ref, cache_ref, &p_c, size).await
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
            let ready_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let drain_str = if drain_disk {
                state.disk_writer.drain();
                format!(" drain={:.1}ms", t0.elapsed().as_secs_f64() * 1000.0)
            } else {
                String::new()
            };
            println!(
                "[{label}] count={} ok={} ready={:.1}ms ({:.1} thumbs/s){drain_str} ipc_payload={:.1}KB",
                paths.len(),
                ok_count,
                ready_ms,
                (paths.len() as f64) / (ready_ms / 1000.0).max(0.0001),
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
            reset_cold(&state);
            run_pass(&format!("COLD_384_{cat}"), 384, &subset, true);
        }

        // Full mixed corpus at canonical 384 (cold ready + drain, then warm RAM+disk)
        reset_cold(&state);
        run_pass("FULL_COLD_384_LIB", 384, &files, true);
        run_pass("FULL_WARM_384_LIB", 384, &files, false);

        // Simulate ThumbnailBar opening right after Library (same canonical 384!)
        run_pass("BAR_AFTER_LIB_384", 384, &files, false);

        reset_cold(&state);
        let _ = fs::remove_dir_all(&bench_cache);
    }
}
