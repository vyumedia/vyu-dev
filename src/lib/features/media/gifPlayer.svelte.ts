const FALLBACK_DELAY_MS = 100;

/** Frame start times in seconds plus the total, or null for a still or damaged GIF. */
function readTimeline(
  bytes: Uint8Array,
): { starts: number[]; duration: number } | null {
  if (bytes[0] !== 0x47 || bytes[1] !== 0x49 || bytes[2] !== 0x46) return null;
  const tableSize = (flags: number) =>
    flags & 0x80 ? 3 * (1 << ((flags & 7) + 1)) : 0;
  let pos = 13 + tableSize(bytes[10]);
  const skipSubBlocks = () => {
    while (pos < bytes.length && bytes[pos] !== 0) pos += bytes[pos] + 1;
    pos++;
  };

  const starts: number[] = [];
  let total = 0;
  let delay = 0;
  while (pos < bytes.length) {
    const block = bytes[pos];
    if (block === 0x21) {
      if (bytes[pos + 1] === 0xf9) {
        delay = (bytes[pos + 4] | (bytes[pos + 5] << 8)) * 10;
      }
      pos += 2;
      skipSubBlocks();
    } else if (block === 0x2c) {
      starts.push(total / 1000);
      // Browsers slow near-zero delays down to 100ms.
      total += delay > 10 ? delay : FALLBACK_DELAY_MS;
      delay = 0;
      pos += 10 + tableSize(bytes[pos + 9]) + 1;
      skipSubBlocks();
    } else {
      break;
    }
  }
  return starts.length > 1 ? { starts, duration: total / 1000 } : null;
}

/**
 * Plays the open GIF on a canvas, since an <img> cannot be paused or seeked.
 * The <img> stays in place for everything else and is the fallback.
 */
function createGifPlayer() {
  let active = $state(false);
  let playing = $state(false);
  let currentSecs = $state(0);
  let durationSecs = $state(0);
  let seek: ((secs: number) => void) | null = null;
  let step: ((direction: -1 | 1) => void) | null = null;
  let resume: (() => void) | null = null;
  let stopScrubbing: (() => void) | null = null;

  /** Starts playback and returns its cleanup. */
  function load(
    url: string,
    canvas: HTMLCanvasElement,
    getSpeed: () => number,
  ): () => void {
    const abort = new AbortController();
    let decoder: ImageDecoder | null = null;
    let raf = 0;

    async function start() {
      const response = await fetch(url, { signal: abort.signal });
      const data = await response.arrayBuffer();
      const timeline = readTimeline(new Uint8Array(data));
      const context = canvas.getContext("2d");
      if (abort.signal.aborted || !timeline || !context) return;

      const dec = new ImageDecoder({
        data,
        type: "image/gif",
        preferAnimation: true,
      });
      decoder = dec;
      await Promise.all([dec.completed, dec.tracks.ready]);
      if (abort.signal.aborted) return;
      const frameCount = Math.min(
        timeline.starts.length,
        dec.tracks.selectedTrack?.frameCount ?? 0,
      );
      if (frameCount < 2) return;
      const repeats = dec.tracks.selectedTrack?.repetitionCount ?? Infinity;

      const duration = timeline.duration;
      let drawn = -1;
      let decoding = false;
      let loops = 0;
      let last = 0;

      function frameAt(secs: number): number {
        let low = 0;
        let high = frameCount - 1;
        while (low < high) {
          const mid = (low + high + 1) >> 1;
          if (timeline!.starts[mid] <= secs) low = mid;
          else high = mid - 1;
        }
        return low;
      }

      // One decode at a time; frames that come too late are skipped.
      async function draw(): Promise<void> {
        if (decoding) return;
        decoding = true;
        try {
          let index = frameAt(currentSecs);
          while (index !== drawn) {
            const { image } = await dec.decode({ frameIndex: index });
            if (abort.signal.aborted) {
              image.close();
              return;
            }
            if (drawn < 0) {
              canvas.width = image.displayWidth;
              canvas.height = image.displayHeight;
            }
            context!.clearRect(0, 0, canvas.width, canvas.height);
            context!.drawImage(image, 0, 0);
            image.close();
            drawn = index;
            index = frameAt(currentSecs);
          }
        } finally {
          decoding = false;
        }
      }

      function fail(error: unknown) {
        if (abort.signal.aborted) return;
        console.error("GIF playback failed:", error);
        cleanup();
      }

      function tick(now: number) {
        if (!playing) return;
        // A long gap means the window was hidden, so do not jump ahead.
        const elapsed = Math.min(250, now - last) / 1000;
        last = now;
        let next = currentSecs + elapsed * getSpeed();
        if (next >= duration) {
          if (loops >= repeats) {
            currentSecs = duration;
            playing = false;
            draw().catch(fail);
            return;
          }
          loops++;
          next %= duration;
        }
        currentSecs = next;
        draw().catch(fail);
        raf = requestAnimationFrame(tick);
      }

      currentSecs = 0;
      await draw();
      if (abort.signal.aborted) return;
      durationSecs = duration;
      seek = (secs) => {
        currentSecs = Math.max(0, Math.min(duration, secs));
        draw().catch(fail);
      };
      step = (direction) => {
        playing = false;
        const index = frameAt(currentSecs) + direction;
        seek?.(timeline.starts[Math.max(0, Math.min(frameCount - 1, index))]);
      };
      resume = () => {
        if (currentSecs >= duration) {
          currentSecs = 0;
          loops = 0;
        }
        cancelAnimationFrame(raf);
        playing = true;
        last = performance.now();
        raf = requestAnimationFrame(tick);
      };
      active = true;
      resume();
    }

    function cleanup() {
      if (abort.signal.aborted) return;
      abort.abort();
      cancelAnimationFrame(raf);
      stopScrubbing?.();
      decoder?.close();
      seek = null;
      step = null;
      resume = null;
      active = false;
      playing = false;
      currentSecs = 0;
      durationSecs = 0;
    }

    if (typeof ImageDecoder !== "undefined") {
      start().catch((error) => {
        if (abort.signal.aborted) return;
        console.error("GIF playback unavailable:", error);
        cleanup();
      });
    }
    return cleanup;
  }

  function toggle() {
    if (playing) playing = false;
    else resume?.();
  }

  function startScrubbing(e: MouseEvent) {
    if (e.button !== 0 || !active) return;
    e.preventDefault();
    e.stopPropagation();
    stopScrubbing?.();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const wasPlaying = playing;
    playing = false;
    const move = (ev: MouseEvent) => {
      const ratio = (ev.clientX - rect.left) / rect.width;
      seek?.(Math.max(0, Math.min(1, ratio)) * durationSecs);
    };
    const stop = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      stopScrubbing = null;
    };
    const up = () => {
      stop();
      if (wasPlaying) resume?.();
    };
    stopScrubbing = stop;
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    move(e);
  }

  return {
    /** True while an animated GIF is open and controllable. */
    get active() {
      return active;
    },
    get durationSecs() {
      return durationSecs;
    },
    toggle,
    stepFrame(direction: -1 | 1) {
      step?.(direction);
    },
    load,
    /** The shared media controls' props, pointed at the GIF. */
    timelineProps(base: Record<string, unknown>): Record<string, unknown> {
      return {
        ...base,
        progress: durationSecs > 0 ? (currentSecs / durationSecs) * 100 : 0,
        currentTimeSecs: currentSecs,
        durationSecs,
        previewPath: "",
        startScrubbing,
      };
    },
    playbackProps(base: Record<string, unknown>): Record<string, unknown> {
      return { ...base, isGif: true, playing, togglePlay: toggle };
    },
  };
}

export const gifPlayer = createGifPlayer();
