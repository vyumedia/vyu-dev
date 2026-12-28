import { invokeClearViewHistory } from "$lib/features/danger/api";
import { library } from "$lib/features/library/library.svelte";
import { markerStore } from "$lib/features/markers/markers.svelte";
import { queue } from "$lib/features/media/queue.svelte";
import { profiles } from "$lib/features/profiles/profiles.svelte";
import { invokeClearAllCaches } from "$lib/features/system/api";
import { systemPrefs } from "$lib/features/system/systemPrefs.svelte";
import { clearMetadataCaches } from "$lib/services/database";
import { clearHistoryStorage } from "$lib/services/storage";
import { invalidateAllThumbnails } from "$lib/services/thumbnailCache.svelte";

/**
 * Forget what was opened: recents, resume points, the last file, Up Next,
 * per-file loudness and disc colors, and every cached preview. Favorites,
 * collections, markers, clips and the user's files stay.
 */
export async function clearHistory(): Promise<void> {
  library.clearRecentFiles();
  queue.clear();
  systemPrefs.clearLastFile();
  markerStore.resumePoint = null;
  clearHistoryStorage();
  profiles.clearHistory();

  // Run both even if one fails, so a locked database cannot keep the previews.
  const results = await Promise.allSettled([
    invokeClearViewHistory(),
    invokeClearAllCaches(),
  ]);
  clearMetadataCaches();
  invalidateAllThumbnails();
  await library.loadResumeMarkers();

  const failed = results.find((result) => result.status === "rejected");
  if (failed) throw failed.reason;
}
