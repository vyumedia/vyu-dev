import { eqStore } from "$lib/features/equalizer/equalizer-store.svelte";

/** Bakes the current playback speed and volume into exports. Off on launch. */
function createPlaybackExport() {
  let enabled = $state(false);

  // The equalizer's gain is the only way to play louder than the source.
  function gainDb(): number {
    return eqStore.bypass ? 0 : eqStore.outputGain;
  }

  return {
    get enabled() {
      return enabled;
    },
    toggle() {
      enabled = !enabled;
    },
    /** Linear gain for a slider volume, where full volume keeps the source level. */
    gain(volume: number): number {
      return Math.pow(volume, 1.5) * Math.pow(10, gainDb() / 20);
    },
    /** Short summary for the tooltip, such as "2x, 50%, +3 dB". */
    summary(speed: number, volume: number, hasAudio: boolean): string {
      const parts = [`${speed}x`];
      if (hasAudio) {
        parts.push(`${Math.round(volume * 100)}%`);
        const db = gainDb();
        if (db !== 0) parts.push(`${db > 0 ? "+" : ""}${db} dB`);
      }
      return parts.join(", ");
    },
  };
}

export const playbackExport = createPlaybackExport();
