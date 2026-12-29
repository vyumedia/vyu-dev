use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex as StdMutex, RwLock};
use tokio::sync::{oneshot, Mutex, Semaphore};

use crate::constants::{
    AUDIO_EXTS_RUST, COMIC_EXTS_RUST, DOCUMENT_EXTS_RUST, FFMPEG_IMAGE_EXTS_RUST,
    IMAGE_EXTS_RUST, RAW_IMAGE_EXTS_RUST, VIDEO_EXTS_RUST,
};

#[derive(serde::Serialize)]
pub struct MediaProperties {
    pub container: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub pixel_format: Option<String>,
    pub color_space: Option<String>,
    pub color_primaries: Option<String>,
    pub color_transfer: Option<String>,
    pub bit_depth: Option<String>,
    pub frame_rate: Option<String>,
    pub bit_rate: Option<String>,
    pub sample_rate: Option<String>,
    pub channels: Option<String>,
    pub channel_layout: Option<String>,
    pub exif: Option<ExifInfo>,
}

#[derive(serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExifInfo {
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<String>,
    pub aperture: Option<String>,
    pub shutter: Option<String>,
    pub focal_length: Option<String>,
    pub date_taken: Option<String>,
    pub gps: Option<String>,
}

#[derive(serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioTagInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<String>,
    pub genre: Option<String>,
    pub track: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaTrack {
    pub index: usize,
    pub kind: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<u64>,
    pub channel_layout: Option<String>,
    pub is_default: bool,
    pub bitmap: bool,
    pub supported: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaTrackCatalog {
    pub audio: Vec<MediaTrack>,
    pub subtitles: Vec<MediaTrack>,
    pub frame_rate: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioLoudnessInfo {
    /// Gain in dB to apply for a -18 LUFS reference.
    pub gain_db: f64,
    /// Linear true-peak amplitude (1.0 = full scale), when known.
    pub peak: Option<f64>,
    pub source: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTextRun {
    pub text: String,
    pub font: Option<String>,
    pub size: Option<f32>,
    pub color: Option<String>,
    pub outline_color: Option<String>,
    pub outline_width: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCueImage {
    pub path: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAnchor {
    /// Numpad layout: 1 bottom-left, 2 bottom-center, ... 9 top-right.
    pub alignment: u8,
    /// Horizontal position as a percentage of the subtitle canvas.
    pub x: f32,
    /// Vertical position as a percentage of the subtitle canvas.
    pub y: f32,
    pub max_width: Option<f32>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCue {
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub lines: Vec<Vec<SubtitleTextRun>>,
    #[serde(default)]
    pub images: Vec<SubtitleCueImage>,
    #[serde(default)]
    pub anchor: Option<SubtitleAnchor>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub font_size: Option<f32>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDocument {
    /// "text" or "bitmap".
    pub kind: String,
    pub cues: Vec<SubtitleCue>,
    /// Cached bitmap images owned by this document; pinned while active.
    pub images: Vec<String>,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub play_res_x: u32,
    pub play_res_y: u32,
    /// On-disk text subtitle file for burn-in; absent for bitmap cues.
    #[serde(default)]
    pub source_path: Option<String>,
}

#[derive(serde::Deserialize, Clone)]
pub struct ClipSegment {
    pub start: f64,
    pub end: f64,
}

#[derive(serde::Serialize)]
pub struct ClipProcessResult {
    pub outputs: Vec<String>,
    pub deleted_original: bool,
    pub output_dir: String,
}

#[derive(serde::Serialize)]
pub struct CutResult {
    pub output_path: String,
    pub replaced: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedWindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(serde::Serialize)]
pub struct FixResult {
    pub success: bool,
    pub output_path: String,
    pub error: String,
}

#[derive(serde::Serialize)]
pub struct BatchStatItem {
    pub path: String,
    pub size: u64,
    pub mtime_ms: f64,
    pub birthtime_ms: f64,
}

struct PriorityJob {
    /// Lower numeric value = higher priority (0 = visible, 1 = lookahead/background).
    priority: u8,
    /// Monotonic sequence number. High-priority jobs are popped LIFO (newest
    /// viewport first); low-priority jobs are popped FIFO.
    seq: u64,
    cancel: Arc<AtomicBool>,
    task: Box<dyn FnOnce() + Send + 'static>,
}

impl PartialEq for PriorityJob {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.seq == other.seq
    }
}
impl Eq for PriorityJob {}

impl PartialOrd for PriorityJob {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

impl Ord for PriorityJob {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        // Reverse priority so 0 (high) > 1 (low) in Rust's max-heap.
        other
            .priority
            .cmp(&self.priority)
            .then_with(|| {
                if self.priority == 0 {
                    // Newer high-priority viewport requests jump ahead of older ones.
                    self.seq.cmp(&other.seq)
                } else {
                    other.seq.cmp(&self.seq)
                }
            })
    }
}

struct PoolQueue {
    heap: BinaryHeap<PriorityJob>,
    closed: bool,
}

/// Bounded, below-normal-priority, cancellation-aware priority thread pool whose
/// workers initialize COM STA and WIC once at startup so thumbnail jobs never
/// stall the UI or throttle the PC.
pub struct ThumbWorkerPool {
    queue: Arc<(StdMutex<PoolQueue>, Condvar)>,
    next_seq: AtomicU64,
}

impl ThumbWorkerPool {
    pub fn new(name_prefix: &'static str, threads: usize) -> Self {
        let queue = Arc::new((
            StdMutex::new(PoolQueue {
                heap: BinaryHeap::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        for i in 0..threads.max(1) {
            let queue_c = Arc::clone(&queue);
            let _ = std::thread::Builder::new()
                .name(format!("{name_prefix}-{i}"))
                .spawn(move || {
                    crate::commands::thumbnail_win::set_below_normal_thread_priority();
                    crate::commands::thumbnail_win::ensure_thread_com();
                    loop {
                        let job = {
                            let (lock, cvar) = &*queue_c;
                            let mut guard = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => break,
                            };
                            loop {
                                if let Some(item) = guard.heap.pop() {
                                    if item.cancel.load(Ordering::Relaxed) {
                                        // Drop cancelled task immediately without waking CPU.
                                        continue;
                                    }
                                    break Some(item);
                                }
                                if guard.closed {
                                    break None;
                                }
                                guard = match cvar.wait(guard) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                            }
                        };
                        match job {
                            Some(item) => {
                                if !item.cancel.load(Ordering::Relaxed) {
                                    (item.task)();
                                }
                            }
                            None => break,
                        }
                    }
                });
        }
        Self {
            queue,
            next_seq: AtomicU64::new(1),
        }
    }

    pub async fn run_with_priority<F, R>(
        &self,
        priority: u8,
        cancel: Arc<AtomicBool>,
        f: F,
    ) -> Result<R, String>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_string());
        }
        let (tx, rx) = oneshot::channel();
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        {
            let (lock, cvar) = &*self.queue;
            let mut guard = lock
                .lock()
                .map_err(|_| "Thumbnail worker pool poisoned".to_string())?;
            if guard.closed {
                return Err("Thumbnail worker pool closed".to_string());
            }
            guard.heap.push(PriorityJob {
                priority,
                seq,
                cancel,
                task: Box::new(move || {
                    let _ = tx.send(f());
                }),
            });
            cvar.notify_one();
        }
        rx.await
            .map_err(|_| "cancelled".to_string())
    }
}

/// Bounded in-memory cache of compressed JPEG thumbnails keyed by flat `.vyt`
/// filename. Eliminates the disk read + AES-GCM decrypt round trip when
/// WebView2 fetches a freshly generated or recently viewed thumbnail via
/// `vyuthumb://`.
pub struct ThumbMemCache {
    max_bytes: usize,
    inner: StdMutex<ThumbMemCacheInner>,
}

struct ThumbMemCacheInner {
    map: HashMap<String, Arc<Vec<u8>>>,
    order: VecDeque<String>,
    total_bytes: usize,
}

impl ThumbMemCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            inner: StdMutex::new(ThumbMemCacheInner {
                map: HashMap::new(),
                order: VecDeque::new(),
                total_bytes: 0,
            }),
        }
    }

    pub fn get(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        let guard = self.inner.lock().ok()?;
        guard.map.get(name).cloned()
    }

    pub fn insert(&self, name: String, bytes: Arc<Vec<u8>>) {
        let len = bytes.len();
        if len == 0 || len > self.max_bytes / 4 {
            return;
        }
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        if let Some(prev) = guard.map.insert(name.clone(), bytes) {
            guard.total_bytes = guard.total_bytes.saturating_sub(prev.len());
        } else {
            guard.order.push_back(name);
        }
        guard.total_bytes = guard.total_bytes.saturating_add(len);
        while guard.total_bytes > self.max_bytes {
            let Some(oldest) = guard.order.pop_front() else {
                break;
            };
            if let Some(removed) = guard.map.remove(&oldest) {
                guard.total_bytes = guard.total_bytes.saturating_sub(removed.len());
            }
        }
    }

    pub fn remove_by_hash_prefix(&self, hash: &str) {
        let prefix = format!("{hash}_");
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let keys: Vec<String> = guard
            .map
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        for key in keys {
            if let Some(removed) = guard.map.remove(&key) {
                guard.total_bytes = guard.total_bytes.saturating_sub(removed.len());
            }
        }
        guard.order.retain(|k| !k.starts_with(&prefix));
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.map.clear();
            guard.order.clear();
            guard.total_bytes = 0;
        }
    }
}

struct PendingDiskWrite {
    file_name: String,
    thumb_path: PathBuf,
    orig_path: PathBuf,
    hash: String,
    jpeg_bytes: Arc<Vec<u8>>,
    epoch: u64,
    on_written: Box<dyn FnOnce(u64) + Send + 'static>,
}

struct DiskWriterQueue {
    items: VecDeque<PendingDiskWrite>,
    queued_bytes: usize,
    active: bool,
}

/// Single below-normal-priority background writer for encrypted `.src` + `.vyt`
/// persistence. Keeps pending JPEGs accessible in RAM via `pending` until
/// committed to disk, and synchronizes commits against `clear`/`remove` via
/// `commit_lock` + `epoch` so stale writes can never reappear after a clear.
pub struct ThumbDiskWriter {
    queue: Arc<(StdMutex<DiskWriterQueue>, Condvar)>,
    pending: Arc<RwLock<HashMap<String, Arc<Vec<u8>>>>>,
    commit_lock: Arc<StdMutex<()>>,
    epoch: Arc<AtomicU64>,
    known_sources: Arc<RwLock<HashSet<String>>>,
}

const MAX_PENDING_WRITE_JOBS: usize = 96;
const MAX_PENDING_WRITE_BYTES: usize = 6 * 1024 * 1024;

impl ThumbDiskWriter {
    pub fn new(known_sources: Arc<RwLock<HashSet<String>>>) -> Self {
        let queue = Arc::new((
            StdMutex::new(DiskWriterQueue {
                items: VecDeque::new(),
                queued_bytes: 0,
                active: false,
            }),
            Condvar::new(),
        ));
        let pending: Arc<RwLock<HashMap<String, Arc<Vec<u8>>>>> =
            Arc::new(RwLock::new(HashMap::new()));
        let commit_lock = Arc::new(StdMutex::new(()));
        let epoch = Arc::new(AtomicU64::new(1));

        let q_c = Arc::clone(&queue);
        let p_c = Arc::clone(&pending);
        let c_c = Arc::clone(&commit_lock);
        let e_c = Arc::clone(&epoch);
        let ks_c = Arc::clone(&known_sources);

        let _ = std::thread::Builder::new()
            .name("vyu-thumb-writer".into())
            .spawn(move || {
                crate::commands::thumbnail_win::set_below_normal_thread_priority();
                loop {
                    let job = {
                        let (lock, cvar) = &*q_c;
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        while guard.items.is_empty() {
                            guard.active = false;
                            cvar.notify_all();
                            guard = match cvar.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        let item = guard.items.pop_front().unwrap();
                        guard.queued_bytes = guard.queued_bytes.saturating_sub(item.jpeg_bytes.len());
                        guard.active = true;
                        item
                    };

                    // Serialize commit against clear/remove invalidation barriers.
                    let _commit_guard = c_c.lock();
                    if job.epoch == e_c.load(Ordering::Acquire) {
                        let still_pending = p_c
                            .read()
                            .ok()
                            .is_some_and(|m| m.contains_key(&job.file_name));
                        if still_pending {
                            if crate::commands::thumbnail::persist_thumb_blocking(
                                &job.thumb_path,
                                &job.jpeg_bytes,
                                &job.orig_path,
                                &job.hash,
                                &ks_c,
                            )
                            .is_ok()
                            {
                                (job.on_written)(job.jpeg_bytes.len() as u64);
                            }
                            if let Ok(mut map) = p_c.write() {
                                map.remove(&job.file_name);
                            }
                        }
                    } else if let Ok(mut map) = p_c.write() {
                        map.remove(&job.file_name);
                    }
                }
            });

        Self {
            queue,
            pending,
            commit_lock,
            epoch,
            known_sources,
        }
    }

    pub fn get_pending(&self, file_name: &str) -> Option<Arc<Vec<u8>>> {
        self.pending.read().ok()?.get(file_name).cloned()
    }

    pub fn has_pending(&self, file_name: &str) -> bool {
        self.pending
            .read()
            .ok()
            .is_some_and(|m| m.contains_key(file_name))
    }

    /// Queue an encrypted disk write. Falls back to synchronous commit if the
    /// bounded queue is saturated so memory stays strictly capped.
    pub fn enqueue(
        &self,
        file_name: String,
        thumb_path: PathBuf,
        orig_path: PathBuf,
        hash: String,
        jpeg_bytes: Arc<Vec<u8>>,
        on_written: impl FnOnce(u64) + Send + 'static,
    ) {
        let len = jpeg_bytes.len();
        let current_epoch = self.epoch.load(Ordering::Acquire);
        {
            let (lock, cvar) = &*self.queue;
            if let Ok(mut guard) = lock.lock() {
                if guard.items.len() < MAX_PENDING_WRITE_JOBS
                    && guard.queued_bytes.saturating_add(len) <= MAX_PENDING_WRITE_BYTES
                {
                    if let Ok(mut map) = self.pending.write() {
                        map.insert(file_name.clone(), Arc::clone(&jpeg_bytes));
                    }
                    guard.queued_bytes = guard.queued_bytes.saturating_add(len);
                    guard.items.push_back(PendingDiskWrite {
                        file_name,
                        thumb_path,
                        orig_path,
                        hash,
                        jpeg_bytes,
                        epoch: current_epoch,
                        on_written: Box::new(on_written),
                    });
                    // `drain` waits on the same condvar, so waking one could miss the writer.
                    cvar.notify_all();
                    return;
                }
            }
        }

        let _commit_guard = self.commit_lock.lock();
        if current_epoch == self.epoch.load(Ordering::Acquire)
            && crate::commands::thumbnail::persist_thumb_blocking(
                &thumb_path,
                &jpeg_bytes,
                &orig_path,
                &hash,
                &self.known_sources,
            )
            .is_ok()
        {
            on_written(len as u64);
        }
    }

    /// Invalidate any pending writes for a source hash before removing disk files.
    pub fn invalidate_hash_prefix(&self, hash: &str) {
        let _commit_guard = self.commit_lock.lock();
        let prefix = format!("{hash}_");
        if let Ok(mut map) = self.pending.write() {
            map.retain(|k, _| !k.starts_with(&prefix));
        }
    }

    /// Discard all pending writes and synchronize against any in-progress commit.
    pub fn clear_all(&self) {
        let _commit_guard = self.commit_lock.lock();
        self.epoch.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut map) = self.pending.write() {
            map.clear();
        }
        let (lock, _) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.items.clear();
            guard.queued_bytes = 0;
        }
    }

    /// Wait until all currently queued disk writes have committed.
    pub fn drain(&self) {
        let (lock, cvar) = &*self.queue;
        let Ok(mut guard) = lock.lock() else {
            return;
        };
        while !guard.items.is_empty() || guard.active {
            guard = match cvar.wait(guard) {
                Ok(g) => g,
                Err(_) => return,
            };
        }
    }
}

/// Thumbnail manager state
pub struct ThumbState {
    pub image_sem: Semaphore,
    pub video_sem: Semaphore,
    pub audio_sem: Semaphore,
    pub fast_pool: ThumbWorkerPool,
    pub slow_pool: ThumbWorkerPool,
    pub preview_sem: Semaphore,
    pub inflight: InFlightRegistry,
    pub preview_inflight: PreviewInFlightRegistry,
    pub negative_cache: RwLock<HashSet<String>>,
    pub known_sources: Arc<RwLock<HashSet<String>>>,
    pub mem_cache: ThumbMemCache,
    pub disk_writer: ThumbDiskWriter,
    pub batch_cancels: StdMutex<HashMap<u64, Arc<AtomicBool>>>,
}

impl ThumbState {
    pub fn new() -> Self {
        // Hardware-adaptive, below-normal-priority worker pools:
        // stays quiet and cool on 2-4 thread laptops (2 fast / 1 slow) while
        // scaling cleanly up to 4 fast / 2 slow on multi-core desktops.
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let fast_threads = (cores / 2).clamp(2, 4);
        let slow_threads = (cores / 4).clamp(1, 2);
        let known_sources = Arc::new(RwLock::new(HashSet::new()));
        let disk_writer = ThumbDiskWriter::new(Arc::clone(&known_sources));
        Self {
            image_sem: Semaphore::new(4),
            video_sem: Semaphore::new(2),
            audio_sem: Semaphore::new(2),
            fast_pool: ThumbWorkerPool::new("vyu-thumb-fast", fast_threads),
            slow_pool: ThumbWorkerPool::new("vyu-thumb-slow", slow_threads),
            preview_sem: Semaphore::new(1),
            inflight: InFlightRegistry::new(),
            preview_inflight: PreviewInFlightRegistry::new(),
            negative_cache: RwLock::new(HashSet::new()),
            known_sources,
            // 12 MiB compressed JPEG cache holds ~400-800 thumbnails in RAM.
            mem_cache: ThumbMemCache::new(12 * 1024 * 1024),
            disk_writer,
            batch_cancels: StdMutex::new(HashMap::new()),
        }
    }

    pub fn pool_for_kind(&self, kind: &MediaKind) -> &ThumbWorkerPool {
        if kind.is_video || kind.is_comic || kind.is_ffmpeg_image {
            &self.slow_pool
        } else {
            &self.fast_pool
        }
    }

    pub fn register_batch(&self, batch_id: u64) -> Arc<AtomicBool> {
        let token = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.batch_cancels.lock() {
            map.insert(batch_id, Arc::clone(&token));
        }
        token
    }

    pub fn finish_batch(&self, batch_id: u64) {
        if let Ok(mut map) = self.batch_cancels.lock() {
            map.remove(&batch_id);
        }
    }

    pub fn cancel_batches(&self, batch_ids: &[u64]) {
        if let Ok(mut map) = self.batch_cancels.lock() {
            for id in batch_ids {
                if let Some(token) = map.remove(id) {
                    token.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

/// In-flight dedup for cached thumbnail paths
pub struct InFlightRegistry {
    map: Mutex<HashMap<String, Vec<oneshot::Sender<Result<String, String>>>>>,
}

impl InFlightRegistry {
    pub fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }

    /// Register or await in-flight
    pub async fn register(&self, key: &str) -> Option<oneshot::Receiver<Result<String, String>>> {
        let mut map = self.map.lock().await;
        if let Some(senders) = map.get_mut(key) {
            let (tx, rx) = oneshot::channel();
            senders.push(tx);
            Some(rx)
        } else {
            map.insert(key.to_string(), Vec::new());
            None
        }
    }

    /// Signal waiters
    pub async fn complete(&self, key: &str, result: Result<String, String>) {
        let mut map = self.map.lock().await;
        if let Some(senders) = map.remove(key) {
            for sender in senders {
                let _ = sender.send(result.clone());
            }
        }
    }

    /// Remove without signalling (failure path)
    pub async fn cancel(&self, key: &str) {
        self.map.lock().await.remove(key);
    }
}

/// In-flight dedup for hover video preview frames (raw JPEG bytes)
pub struct PreviewInFlightRegistry {
    map: Mutex<HashMap<String, Vec<oneshot::Sender<Result<Arc<Vec<u8>>, String>>>>>,
}

impl PreviewInFlightRegistry {
    pub fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }

    pub async fn register(
        &self,
        key: &str,
    ) -> Option<oneshot::Receiver<Result<Arc<Vec<u8>>, String>>> {
        let mut map = self.map.lock().await;
        if let Some(senders) = map.get_mut(key) {
            let (tx, rx) = oneshot::channel();
            senders.push(tx);
            Some(rx)
        } else {
            map.insert(key.to_string(), Vec::new());
            None
        }
    }

    pub async fn complete(&self, key: &str, result: Result<Vec<u8>, String>) {
        let shared = result.map(Arc::new);
        let mut map = self.map.lock().await;
        if let Some(senders) = map.remove(key) {
            for sender in senders {
                let _ = sender.send(shared.clone());
            }
        }
    }

    pub async fn cancel(&self, key: &str) {
        self.map.lock().await.remove(key);
    }
}

/// Media kind boolean helpers
#[derive(Clone)]
pub struct MediaKind {
    pub is_image: bool,
    pub is_video: bool,
    pub is_audio: bool,
    pub is_document: bool,
    pub is_comic: bool,
    pub is_ffmpeg_image: bool,
    pub is_raw: bool,
}

impl MediaKind {
    pub fn from_ext(ext: &str) -> Self {
        let mut kind = Self {
            is_image: false,
            is_video: false,
            is_audio: false,
            is_document: false,
            is_comic: false,
            is_ffmpeg_image: false,
            is_raw: false,
        };

        if RAW_IMAGE_EXTS_RUST.contains(&ext) {
            kind.is_image = true;
            kind.is_raw = true;
        } else if FFMPEG_IMAGE_EXTS_RUST.contains(&ext) {
            kind.is_image = true;
            kind.is_ffmpeg_image = true;
        } else if IMAGE_EXTS_RUST.contains(&ext) {
            kind.is_image = true;
        } else if VIDEO_EXTS_RUST.contains(&ext) {
            kind.is_video = true;
        } else if AUDIO_EXTS_RUST.contains(&ext) {
            kind.is_audio = true;
        } else if DOCUMENT_EXTS_RUST.contains(&ext) {
            kind.is_document = true;
        } else if COMIC_EXTS_RUST.contains(&ext) {
            kind.is_comic = true;
        }

        kind
    }
}

// ── PDF Annotation types ──

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DrawPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreehandStrokeData {
    pub points: Vec<DrawPoint>,
    pub color: String,
    pub thickness: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeStrokeData {
    pub shape: String,
    pub cx: f64,
    pub cy: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    pub fill: bool,
    pub color: String,
    pub thickness: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineStrokeData {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub is_path: bool,
    pub points: Vec<DrawPoint>,
    pub line_type: String,
    pub color: String,
    pub thickness: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightStrokeData {
    pub mode: String,
    pub points: Vec<DrawPoint>,
    pub x1: Option<f64>,
    pub y1: Option<f64>,
    pub x2: Option<f64>,
    pub y2: Option<f64>,
    pub color: String,
    pub thickness: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStrokeData {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub color: String,
    pub font_family: String,
    pub font_size: f64,
    pub rotation: f64,
    pub box_extra_width: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub align: String,
    pub bg_color: String,
    pub bg_enabled: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type")]
pub enum MarkupStrokeData {
    #[serde(rename = "freehand")]
    Freehand(FreehandStrokeData),
    #[serde(rename = "shape")]
    Shape(ShapeStrokeData),
    #[serde(rename = "line")]
    Line(LineStrokeData),
    #[serde(rename = "highlight")]
    Highlight(HighlightStrokeData),
    #[serde(rename = "text")]
    Text(TextStrokeData),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfPageAnnotations {
    pub page_num: u32,
    pub width: f64,
    pub height: f64,
    pub strokes: Vec<MarkupStrokeData>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyMarkupRequest {
    pub file_path: String,
    pub view_rotation: i32,
    pub pages: Vec<PdfPageAnnotations>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactedPageImage {
    pub page_num: u32,
    pub data_base64: String,
    pub width: u32,
    pub height: u32,
    pub width_pt: f64,
    pub height_pt: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactPdfRequest {
    pub file_path: String,
    pub clear_metadata: bool,
    pub pages: Vec<RedactedPageImage>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_media_kind_image() {
        let kind = MediaKind::from_ext("jpg");
        assert!(kind.is_image);
        assert!(!kind.is_video);
        assert!(!kind.is_audio);
        assert!(!kind.is_document);
        assert!(!kind.is_ffmpeg_image);
        assert!(!kind.is_raw);
    }

    #[test]
    fn test_media_kind_video() {
        let kind = MediaKind::from_ext("mp4");
        assert!(!kind.is_image);
        assert!(kind.is_video);
        assert!(!kind.is_audio);
        assert!(!kind.is_document);
    }

    #[test]
    fn test_media_kind_audio() {
        let kind = MediaKind::from_ext("mp3");
        assert!(!kind.is_image);
        assert!(!kind.is_video);
        assert!(kind.is_audio);
        assert!(!kind.is_document);
    }

    #[test]
    fn test_media_kind_document() {
        let kind = MediaKind::from_ext("pdf");
        assert!(!kind.is_image);
        assert!(!kind.is_video);
        assert!(!kind.is_audio);
        assert!(kind.is_document);
        assert!(!kind.is_comic);
    }

    #[test]
    fn test_media_kind_comic() {
        for ext in ["cbz", "cbr"] {
            let kind = MediaKind::from_ext(ext);
            assert!(kind.is_comic);
            assert!(!kind.is_document);
            assert!(!kind.is_image);
        }
    }

    #[test]
    fn test_media_kind_added_aliases() {
        assert!(MediaKind::from_ext("jfif").is_image);
        assert!(MediaKind::from_ext("ico").is_image);
        assert!(MediaKind::from_ext("m4b").is_audio);
        assert!(MediaKind::from_ext("tga").is_ffmpeg_image);
        assert!(MediaKind::from_ext("rmvb").is_video);
        assert!(MediaKind::from_ext("ape").is_audio);
    }

    #[test]
    fn test_media_kind_ffmpeg_image() {
        let kind = MediaKind::from_ext("psd");
        assert!(kind.is_image);
        assert!(kind.is_ffmpeg_image);
        assert!(!kind.is_raw);
    }

    #[test]
    fn test_media_kind_raw() {
        let kind = MediaKind::from_ext("dng");
        assert!(kind.is_image);
        assert!(!kind.is_ffmpeg_image);
        assert!(kind.is_raw);
    }

    #[test]
    fn test_media_kind_unknown() {
        let kind = MediaKind::from_ext("xyz");
        assert!(!kind.is_image);
        assert!(!kind.is_video);
        assert!(!kind.is_audio);
        assert!(!kind.is_document);
        assert!(!kind.is_ffmpeg_image);
        assert!(!kind.is_raw);
    }

    #[test]
    fn test_media_kind_case_sensitive() {
        let kind = MediaKind::from_ext("JPG");
        assert!(!kind.is_image);
    }
}
