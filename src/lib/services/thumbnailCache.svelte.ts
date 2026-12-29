import { untrack } from "svelte";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  invokeCancelThumbnailBatches,
  invokeStreamThumbnails,
} from "$lib/features/media/api";
import {
  AUDIO_EXTS,
  COMIC_EXTS,
  DOCUMENT_EXTS,
  IMAGE_EXTS,
  VIDEO_EXTS,
} from "$lib/shared/constants";
import { isDiscPath } from "$lib/shared/mediaKind";
import { getFileExt } from "$lib/services/files";

// Single owner of thumbnail requests. Components ask for a path/size and read
// the reactive entry back; they never keep their own queues, in-flight sets or
// retry counters. Every queued key always reaches a terminal state (ready,
// locked or error), so a cell can never be left in the loading state by a
// dropped request.

export type ThumbEntry = {
  status: "ready" | "error" | "locked";
  dataUrl: string;
  /** Timestamp of the last state change, used to cool down failed requests. */
  at: number;
};

export type DocumentThumbnailResult =
  | { kind: "ready"; dataUrl: string }
  | { kind: "locked" }
  | { kind: "failed" };

export type DocumentThumbnailRenderer = (
  path: string,
  size: number,
) => Promise<DocumentThumbnailResult>;

const THUMB_EXTS: ReadonlySet<string> = new Set([
  ...IMAGE_EXTS,
  ...VIDEO_EXTS,
  ...AUDIO_EXTS,
  ...DOCUMENT_EXTS,
  ...COMIC_EXTS,
]);

const SLOW_EXTS: ReadonlySet<string> = new Set([
  ...VIDEO_EXTS,
  ...COMIC_EXTS,
  ...DOCUMENT_EXTS,
  "psd",
  "jxl",
  "dng",
  "cr2",
  "cr3",
  "nef",
  "nrw",
  "arw",
  "srf",
  "sr2",
  "raf",
  "rw2",
  "orf",
  "pef",
  "3fr",
  "fff",
  "kdc",
  "x3f",
  "tga",
  "dds",
  "exr",
  "hdr",
  "qoi",
  "jp2",
  "pcx",
  "ppm",
  "pgm",
  "pbm",
]);

export type ThumbPriority = "high" | "low";

/** Single canonical thumbnail resolution shared by library, strip, and tools. */
export const CANONICAL_THUMB_SIZE = 384;

// Entries hold lightweight ~60-byte vyuthumb:// URLs instead of ~30KB base64
// strings, so 4,000 entries use <0.4 MB of JS heap and avoid scroll eviction.
const MAX_ENTRIES = 4000;
// Smaller generation batches keep the backend priority queue responsive when
// scrolling rapidly while still amortizing IPC overhead.
const FAST_BATCH_SIZE = 12;
const SLOW_BATCH_SIZE = 3;
const MAX_FAST_CONCURRENT = 3;
const MAX_SLOW_CONCURRENT = 2;
const BATCH_TIMEOUT_MS = 25_000;
const MAX_ATTEMPTS = 5;
const RETRY_BASE_MS = 1000;
const RETRY_MAX_MS = 30_000;
const ERROR_RETRY_COOLDOWN_MS = 30_000;

const entries = $state<Record<string, ThumbEntry>>({});
const lru = new Map<string, true>();

let fastHighQueue: string[] = [];
let fastLowQueue: string[] = [];
let slowHighQueue: string[] = [];
let slowLowQueue: string[] = [];
const queued = new Map<string, ThumbPriority>();
const attempts = new Map<string, number>();
const retryTimers = new Map<string, ReturnType<typeof setTimeout>>();
const active = new Set<string>();
const pathEpochs = new Map<string, number>();
const surfaceDemand = new Map<string, Set<string>>();
let globalGeneration = 0;
let nextBatchId = 1;
const activeBatches = new Map<
  number,
  { priority: ThumbPriority; paths: Set<string>; cancelled: boolean }
>();
const waiters = new Set<() => void>();
let fastInflight = 0;
let slowInflight = 0;
let pending = $state(0);

function isSlowPath(path: string): boolean {
  return SLOW_EXTS.has(getFileExt(path));
}

function resolveBackendThumbUrl(raw: string, path: string): string {
  if (!raw) return "";
  if (
    raw.startsWith("data:") ||
    raw.startsWith("http://") ||
    raw.startsWith("https://") ||
    raw.startsWith("asset:") ||
    raw.startsWith("vyuthumb:")
  ) {
    return raw;
  }
  // Flat cache filenames (e.g. `abc_123_v3_384.vyt`) are decrypted by our
  // off-UI-thread `vyuthumb` protocol with `Cache-Control: immutable`.
  if (!raw.includes("\\") && !raw.includes("/")) {
    const url = convertFileSrc(raw, "vyuthumb");
    // Edits keep the original date by default, so a regenerated thumbnail can
    // have the same file name as the image the webview already cached.
    const epoch = getPathEpoch(path);
    return epoch > 0 ? `${url}?v=${epoch}` : url;
  }
  return convertFileSrc(raw);
}

function getPathEpoch(path: string): number {
  return globalGeneration * 1_000_000 + (pathEpochs.get(path) ?? 0);
}

function notifyWaiters(): void {
  if (waiters.size === 0) return;
  for (const fn of [...waiters]) fn();
}

let documentRenderer: DocumentThumbnailRenderer | null = null;

/** Register the frontend PDF renderer (the backend cannot decode PDFs). */
export function registerDocumentThumbnailRenderer(
  renderer: DocumentThumbnailRenderer,
): void {
  documentRenderer = renderer;
}

function keyFor(path: string, size: number): string {
  return `${path}\0${size}`;
}

/** Virtual disc entries have no thumbnail; mark them terminal immediately. */
function markUnsupported(path: string, size: number): void {
  const key = keyFor(path, size);
  if (entries[key]?.status === "ready") return;
  entries[key] = { status: "error", dataUrl: "", at: Date.now() };
  touch(key);
  trimCache();
}

/** Terminal failure: no retry, so the cell stops shimmering immediately. */
function failTerminal(key: string): void {
  if (entries[key]?.status === "ready") return;
  clearRetry(key);
  attempts.delete(key);
  entries[key] = { status: "error", dataUrl: "", at: Date.now() };
  touch(key);
  trimCache();
  notifyWaiters();
}

/** Password-protected documents get a lock badge and are never retried. */
function markLocked(key: string): void {
  clearRetry(key);
  attempts.delete(key);
  entries[key] = { status: "locked", dataUrl: "", at: Date.now() };
  touch(key);
  trimCache();
  notifyWaiters();
}

/** SVG previews are browser-native; the asset URL is the thumbnail. */
function completeAsset(path: string, size: number): string {
  const key = keyFor(path, size);
  const existing = entries[key];
  if (existing?.status === "ready") {
    touch(key);
    return existing.dataUrl;
  }
  const dataUrl = convertFileSrc(path);
  complete(key, dataUrl);
  return dataUrl;
}

function splitKey(key: string): [string, number] {
  const sep = key.lastIndexOf("\0");
  return [key.slice(0, sep), Number(key.slice(sep + 1))];
}

function isDocumentPath(path: string): boolean {
  return DOCUMENT_EXTS.includes(getFileExt(path));
}

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<T>((_, reject) => {
    timer = setTimeout(
      () => reject(new Error("Thumbnail request timed out")),
      ms,
    );
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}

function touch(key: string): void {
  lru.delete(key);
  lru.set(key, true);
}

function trimCache(): void {
  while (lru.size > MAX_ENTRIES) {
    const oldest = lru.keys().next().value;
    if (oldest === undefined) return;
    lru.delete(oldest);
    delete entries[oldest];
  }
}

function clearRetry(key: string): void {
  const timer = retryTimers.get(key);
  if (timer !== undefined) {
    clearTimeout(timer);
    retryTimers.delete(key);
  }
}

function complete(key: string, dataUrl: string): void {
  if (!dataUrl) return;
  clearRetry(key);
  attempts.delete(key);
  entries[key] = { status: "ready", dataUrl, at: Date.now() };
  touch(key);
  trimCache();
  notifyWaiters();
}

function fail(key: string): void {
  const status = entries[key]?.status;
  if (status === "ready" || status === "error" || status === "locked") return;
  const count = (attempts.get(key) ?? 0) + 1;
  if (count >= MAX_ATTEMPTS) {
    // Terminal: the UI renders a static placeholder instead of a shimmer.
    attempts.delete(key);
    entries[key] = { status: "error", dataUrl: "", at: Date.now() };
    touch(key);
    trimCache();
    notifyWaiters();
    return;
  }
  attempts.set(key, count);
  const delay = Math.min(RETRY_MAX_MS, RETRY_BASE_MS * 2 ** (count - 1));
  const existing = retryTimers.get(key);
  if (existing !== undefined) clearTimeout(existing);
  const timer = setTimeout(() => {
    retryTimers.delete(key);
    enqueue(key, "low");
  }, delay);
  retryTimers.set(key, timer);
}

function queueFor(slow: boolean, priority: ThumbPriority): string[] {
  if (slow) return priority === "high" ? slowHighQueue : slowLowQueue;
  return priority === "high" ? fastHighQueue : fastLowQueue;
}

function enqueue(
  key: string,
  priority: ThumbPriority = "high",
  deferPump = false,
): void {
  if (active.has(key) || retryTimers.has(key)) return;
  const entry = entries[key];
  if (
    entry?.status === "ready" ||
    entry?.status === "error" ||
    entry?.status === "locked"
  )
    return;

  const [path] = splitKey(key);
  const slow = isSlowPath(path);
  const existingPriority = queued.get(key);

  if (existingPriority !== undefined) {
    if (priority !== "high") return;
    if (existingPriority === "low") {
      // Promote from low queue to front of high queue.
      const lowQ = queueFor(slow, "low");
      const idx = lowQ.indexOf(key);
      if (idx !== -1) lowQ.splice(idx, 1);
      queued.set(key, "high");
      queueFor(slow, "high").unshift(key);
    } else {
      const highQ = queueFor(slow, "high");
      const idx = highQ.indexOf(key);
      if (idx > 0) {
        highQ.splice(idx, 1);
        highQ.unshift(key);
      }
    }
    if (!deferPump) pump();
    return;
  }

  queued.set(key, priority);
  if (priority === "high") {
    queueFor(slow, "high").unshift(key);
  } else {
    queueFor(slow, "low").push(key);
  }
  pending++;
  if (!deferPump) pump();
}

function popNextBatch(
  slow: boolean,
  maxBatch: number,
): { paths: string[]; size: number; priority: ThumbPriority } | null {
  const highQ = slow ? slowHighQueue : fastHighQueue;
  const lowQ = slow ? slowLowQueue : fastLowQueue;
  const source = highQ.length > 0 ? highQ : lowQ;
  const priority: ThumbPriority = highQ.length > 0 ? "high" : "low";

  while (source.length > 0) {
    const firstKey = source.shift()!;
    queued.delete(firstKey);
    const state = entries[firstKey]?.status;
    if (state === "ready" || state === "error" || state === "locked") {
      pending = Math.max(0, pending - 1);
      continue;
    }
    const [firstPath, size] = splitKey(firstKey);
    const paths = [firstPath];
    const rest: string[] = [];
    for (const key of source) {
      if (paths.length < maxBatch) {
        const [path, keySize] = splitKey(key);
        if (keySize === size) {
          queued.delete(key);
          const s = entries[key]?.status;
          if (s === "ready" || s === "error" || s === "locked") {
            pending = Math.max(0, pending - 1);
            continue;
          }
          paths.push(path);
          continue;
        }
      }
      rest.push(key);
    }
    if (slow) {
      if (priority === "high") slowHighQueue = rest;
      else slowLowQueue = rest;
    } else {
      if (priority === "high") fastHighQueue = rest;
      else fastLowQueue = rest;
    }
    return { paths, size, priority };
  }
  return null;
}

function pump(): void {
  while (
    fastInflight < MAX_FAST_CONCURRENT &&
    (fastHighQueue.length > 0 || fastLowQueue.length > 0)
  ) {
    const batch = popNextBatch(false, FAST_BATCH_SIZE);
    if (!batch) break;
    for (const path of batch.paths) active.add(keyFor(path, batch.size));
    void runBatch(batch.paths, batch.size, false, batch.priority);
  }

  while (
    slowInflight < MAX_SLOW_CONCURRENT &&
    (slowHighQueue.length > 0 || slowLowQueue.length > 0)
  ) {
    const batch = popNextBatch(true, SLOW_BATCH_SIZE);
    if (!batch) break;
    for (const path of batch.paths) active.add(keyFor(path, batch.size));
    void runBatch(batch.paths, batch.size, true, batch.priority);
  }
}

async function runBatch(
  paths: string[],
  size: number,
  slow: boolean,
  priority: ThumbPriority,
): Promise<void> {
  const batchEpochs = new Map<string, number>();
  for (const path of paths) batchEpochs.set(path, getPathEpoch(path));
  const batchId = nextBatchId++;
  const batchState = {
    priority,
    paths: new Set(paths),
    cancelled: false,
  };
  activeBatches.set(batchId, batchState);

  if (slow) slowInflight++;
  else fastInflight++;
  try {
    // Route ALL paths (including PDFs!) through the backend first so cached
    // PDF `.vyt` thumbnails return immediately without loading PDF.js.
    const settled = new Set<string>();
    const missingDocuments: string[] = [];

    await withTimeout(
      invokeStreamThumbnails(
        paths,
        size,
        ({ path, thumb }) => {
          settled.add(path);
          if (getPathEpoch(path) !== batchEpochs.get(path)) return;
          const key = keyFor(path, size);
          const url = resolveBackendThumbUrl(thumb, path);
          if (url) {
            complete(key, url);
          } else if (isDocumentPath(path)) {
            // Disk cache miss for a PDF — render via PDF.js below.
            missingDocuments.push(path);
          } else {
            // Terminal backend result (unsupported / coverless audio / corrupt).
            failTerminal(key);
          }
        },
        { priority, batchId },
      ),
      BATCH_TIMEOUT_MS,
    );

    if (!batchState.cancelled) {
      for (const path of paths) {
        if (settled.has(path)) continue;
        if (getPathEpoch(path) !== batchEpochs.get(path)) continue;
        if (isDocumentPath(path)) missingDocuments.push(path);
        else failTerminal(keyFor(path, size));
      }
    }

    if (missingDocuments.length > 0 && !batchState.cancelled) {
      const renderer = documentRenderer;
      if (!renderer) {
        for (const path of missingDocuments) {
          if (getPathEpoch(path) === batchEpochs.get(path)) {
            failTerminal(keyFor(path, size));
          }
        }
      } else {
        await Promise.all(
          missingDocuments.map(async (path) => {
            if (batchState.cancelled) return;
            const key = keyFor(path, size);
            const epoch = batchEpochs.get(path);
            try {
              const result = await renderer(path, size);
              if (getPathEpoch(path) !== epoch) return;
              if (result.kind === "ready" && result.dataUrl) {
                complete(key, result.dataUrl);
              } else if (result.kind === "locked") {
                markLocked(key);
              } else {
                failTerminal(key);
              }
            } catch {
              if (getPathEpoch(path) === epoch) failTerminal(key);
            }
          }),
        );
      }
    }
  } catch {
    if (!batchState.cancelled) {
      for (const path of paths) {
        if (getPathEpoch(path) === batchEpochs.get(path)) {
          fail(keyFor(path, size));
        }
      }
    }
  } finally {
    activeBatches.delete(batchId);
    if (slow) slowInflight--;
    else fastInflight--;
    for (const path of paths) {
      if (getPathEpoch(path) === batchEpochs.get(path)) {
        active.delete(keyFor(path, size));
      }
      pending = Math.max(0, pending - 1);
    }
    pump();
  }
}

/** Ready thumbnail for this path/size, or undefined. Reactive. */
export function getCached(
  path: string,
  size: number = CANONICAL_THUMB_SIZE,
): string | undefined {
  const entry = entries[keyFor(path, size)];
  if (entry?.status !== "ready") return undefined;
  return entry.dataUrl;
}

/** True once the request has failed for good; the cell is not loading. */
export function isThumbnailFailed(
  path: string,
  size: number = CANONICAL_THUMB_SIZE,
): boolean {
  return entries[keyFor(path, size)]?.status === "error";
}

/** True when the document needs a password; the cell shows a lock badge. */
export function isThumbnailLocked(
  path: string,
  size: number = CANONICAL_THUMB_SIZE,
): boolean {
  return entries[keyFor(path, size)]?.status === "locked";
}

/**
 * Drop every cached state for a path. Used when a protected document closes or
 * after an in-place edit.
 */
export function invalidatePath(path: string): void {
  const prefix = `${path}\0`;
  pathEpochs.set(path, (pathEpochs.get(path) ?? 0) + 1);
  if (pathEpochs.size > 4096) {
    // Keep per-path epoch table bounded over long sessions.
    const oldest = pathEpochs.keys().next().value;
    if (oldest !== undefined) pathEpochs.delete(oldest);
  }
  for (const key of Object.keys(entries)) {
    if (!key.startsWith(prefix)) continue;
    lru.delete(key);
    delete entries[key];
  }
  for (const key of [...retryTimers.keys()]) {
    if (!key.startsWith(prefix)) continue;
    clearRetry(key);
  }
  for (const key of [...attempts.keys()]) {
    if (!key.startsWith(prefix)) continue;
    attempts.delete(key);
  }
  for (const key of [...queued.keys()]) {
    if (!key.startsWith(prefix)) continue;
    queued.delete(key);
  }
  for (const targetQueue of [
    fastHighQueue,
    fastLowQueue,
    slowHighQueue,
    slowLowQueue,
  ]) {
    for (let i = targetQueue.length - 1; i >= 0; i--) {
      if (!targetQueue[i].startsWith(prefix)) continue;
      targetQueue.splice(i, 1);
      pending = Math.max(0, pending - 1);
    }
  }
  for (const key of [...active]) {
    if (!key.startsWith(prefix)) continue;
    active.delete(key);
  }
}

let resetCount = $state(0);

/** Changes when every thumbnail was dropped; views read it to ask again. */
export function thumbnailResets(): number {
  return resetCount;
}

/** Forget every thumbnail in O(N). Used after the cache folder was cleared. */
export function invalidateAllThumbnails(): void {
  globalGeneration += 1;
  pathEpochs.clear();
  const toCancel: number[] = [];
  for (const [id, batch] of activeBatches) {
    batch.cancelled = true;
    toCancel.push(id);
  }
  if (toCancel.length > 0) {
    void invokeCancelThumbnailBatches(toCancel).catch(() => {});
  }
  for (const key of Object.keys(entries)) {
    delete entries[key];
  }
  lru.clear();
  for (const timer of retryTimers.values()) clearTimeout(timer);
  retryTimers.clear();
  attempts.clear();
  queued.clear();
  fastHighQueue = [];
  fastLowQueue = [];
  slowHighQueue = [];
  slowLowQueue = [];
  active.clear();
  pending = 0;
  resetCount += 1;
}

/**
 * Update the desired viewport & lookahead paths for a UI surface (e.g.
 * `"library"` or `"thumbnail-bar"`). Drops stale queued lookahead work and
 * cancels obsolete low-priority backend batches immediately so scrolling never
 * backs up behind off-screen thumbnails.
 */
export function setViewportThumbnails(
  surfaceId: string,
  visiblePaths: readonly string[],
  lookaheadPaths: readonly string[] = [],
  size: number = CANONICAL_THUMB_SIZE,
): void {
  untrack(() => {
    if (visiblePaths.length === 0 && lookaheadPaths.length === 0) {
      surfaceDemand.delete(surfaceId);
    } else {
      const demand = new Set<string>();
      for (const p of visiblePaths) demand.add(p);
      for (const p of lookaheadPaths) demand.add(p);
      surfaceDemand.set(surfaceId, demand);
    }

    // Build combined desired set across all active surfaces.
    const keepPaths = new Set<string>();
    for (const set of surfaceDemand.values()) {
      for (const p of set) keepPaths.add(p);
    }

    // Prune stale low-priority queued items that no active surface wants.
    for (const lowQ of [fastLowQueue, slowLowQueue]) {
      for (let i = lowQ.length - 1; i >= 0; i--) {
        const key = lowQ[i];
        const [p] = splitKey(key);
        if (!keepPaths.has(p)) {
          lowQ.splice(i, 1);
          queued.delete(key);
          pending = Math.max(0, pending - 1);
        }
      }
    }

    // Cancel any in-flight low-priority backend batch that has zero overlap
    // with currently desired paths.
    const cancelIds: number[] = [];
    for (const [id, batch] of activeBatches) {
      if (batch.cancelled || batch.priority !== "low") continue;
      let stillNeeded = false;
      for (const p of batch.paths) {
        if (keepPaths.has(p)) {
          stillNeeded = true;
          break;
        }
      }
      if (!stillNeeded) {
        batch.cancelled = true;
        cancelIds.push(id);
      }
    }
    if (cancelIds.length > 0) {
      void invokeCancelThumbnailBatches(cancelIds).catch(() => {});
    }

    // Queue visible items at high priority (reverse so visiblePaths[0] is first)
    // and lookahead items at low priority, then pump once.
    for (let i = visiblePaths.length - 1; i >= 0; i--) {
      requestPath(visiblePaths[i], size, "high", true);
    }
    for (const p of lookaheadPaths) {
      requestPath(p, size, "low", true);
    }
    pump();
  });
}

/** Clear a surface's viewport demand when unmounted or hidden. */
export function clearViewportThumbnails(surfaceId: string): void {
  setViewportThumbnails(surfaceId, [], []);
}

/** True while any thumbnail work is queued or running. Reactive. */
export function isGenerating(): boolean {
  return pending > 0 || fastInflight > 0 || slowInflight > 0;
}

function requestPath(
  path: string,
  size: number,
  priority: ThumbPriority = "high",
  deferPump = false,
): string {
  if (isDiscPath(path)) {
    markUnsupported(path, size);
    return "";
  }
  const ext = getFileExt(path);
  if (ext === "svg") {
    // The asset protocol does not cover UNC shares; leave those with the
    // normal static placeholder instead of a broken image.
    if (path.startsWith("\\\\") || path.startsWith("//")) {
      markUnsupported(path, size);
      return "";
    }
    return completeAsset(path, size);
  }
  if (!THUMB_EXTS.has(ext)) {
    markUnsupported(path, size);
    return "";
  }
  const key = keyFor(path, size);
  const entry = entries[key];
  if (entry?.status === "ready") {
    touch(key);
    return entry.dataUrl;
  }
  if (entry?.status === "locked") return "";
  if (entry?.status === "error") {
    // A later visit to the same cells may retry, but never in a tight loop.
    if (Date.now() - entry.at >= ERROR_RETRY_COOLDOWN_MS) {
      lru.delete(key);
      delete entries[key];
      attempts.delete(key);
      enqueue(key, priority, deferPump);
    }
    return "";
  }
  enqueue(key, priority, deferPump);
  return "";
}

/**
 * Ask for a thumbnail and return the URL if it is already available.
 * Repeated calls are idempotent.
 */
export function requestThumbnail(
  path: string,
  size: number = CANONICAL_THUMB_SIZE,
  priority: ThumbPriority = "high",
): string {
  // Requests are imperative: never subscribe the calling effect to the cache,
  // or every completed thumbnail would re-trigger the whole folder prefetch.
  return untrack(() => requestPath(path, size, priority, false));
}

/** Queue several paths at once, pumping once so full batches are dispatched. */
export function requestThumbnails(
  paths: readonly string[],
  size: number = CANONICAL_THUMB_SIZE,
  priority: ThumbPriority = "high",
): void {
  untrack(() => {
    if (priority === "high") {
      // Iterate in reverse when unshifting so paths[0] lands at the very front.
      for (let i = paths.length - 1; i >= 0; i--) {
        requestPath(paths[i], size, "high", true);
      }
    } else {
      for (const path of paths) requestPath(path, size, "low", true);
    }
    pump();
  });
}

/** Read the current invalidation epoch for a path. */
export function getThumbnailEpoch(path: string): number {
  return getPathEpoch(path);
}

/** Store a thumbnail produced elsewhere (PDF.js render). */
export function setCached(
  path: string,
  size: number,
  dataUrl: string,
  expectedEpoch?: number,
): void {
  if (!dataUrl) return;
  if (expectedEpoch !== undefined && getPathEpoch(path) !== expectedEpoch) {
    return;
  }
  complete(keyFor(path, size), dataUrl);
}

/**
 * Resolve ready thumbnails for a batch through the shared queue. Failed and
 * locked entries are terminal too, so a caller cannot wait forever on a file
 * that cannot produce a preview. Event-driven (no polling loop).
 */
export function awaitThumbnails(
  paths: readonly string[],
  size = CANONICAL_THUMB_SIZE,
  onProgress?: (ready: number, total: number) => void,
  timeoutMs = 120_000,
): Promise<Record<string, string>> {
  const unique = [...new Set(paths)];
  return new Promise((resolve) => {
    if (unique.length === 0) {
      resolve({});
      return;
    }
    const results: Record<string, string> = {};
    const remaining = new Set(unique);
    let done = false;

    const finish = () => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      waiters.delete(check);
      resolve(results);
    };

    const check = () => {
      for (const path of [...remaining]) {
        const dataUrl = getCached(path, size);
        if (dataUrl) {
          results[path] = dataUrl;
          remaining.delete(path);
        } else if (
          isThumbnailFailed(path, size) ||
          isThumbnailLocked(path, size)
        ) {
          remaining.delete(path);
        }
      }
      onProgress?.(unique.length - remaining.size, unique.length);
      if (remaining.size === 0) {
        finish();
      }
    };

    const timer = setTimeout(finish, timeoutMs);
    waiters.add(check);
    requestThumbnails(unique, size);
    check();
  });
}
