<script lang="ts">
  import { untrack } from "svelte";
  import CropOverlay from "$lib/features/editing/CropOverlay.svelte";
  import DrawOverlay from "$lib/features/markup/DrawOverlay.svelte";
  import Controls from "$lib/components/Controls.svelte";
  import OcrTextLayer from "./OcrTextLayer.svelte";
  import { library } from "$lib/features/library/library.svelte";
  import { editing } from "$lib/features/editing/editing.svelte";
  import { markup } from "$lib/features/markup/markup.svelte";
  import { gifPlayer } from "$lib/features/media/gifPlayer.svelte";
  import { getFileExt } from "$lib/services/files";

  let {
    fileSrc,
    filePath,
    isRemote,
    fileName,
    imageEl = $bindable(null),
    onImageLoad,
    onImageError,
    frameStyle,
    innerStyle,
    controlsStyle,
    timelineProps,
    playbackProps,
    cropContainerEl = $bindable(null),
    slideshowActive,
    slideshowTransition,
    currentIndex,
  }: {
    fileSrc: string;
    filePath: string;
    isRemote: boolean;
    fileName: string;
    imageEl: HTMLImageElement | null;
    onImageLoad: (e: Event) => void;
    onImageError: (e: Event) => void;
    frameStyle: string;
    innerStyle: string;
    controlsStyle: string;
    timelineProps: Record<string, unknown>;
    playbackProps: Record<string, unknown>;
    cropContainerEl: HTMLElement | null;
    slideshowActive: boolean;
    slideshowTransition: string;
    currentIndex: number;
  } = $props();

  let gifCanvas = $state<HTMLCanvasElement | null>(null);
  const isGif = $derived(!isRemote && getFileExt(filePath) === "gif");
  const editingOnImage = $derived(
    editing.cropMode ||
      markup.drawActive ||
      markup.selectActive ||
      markup.removeActive,
  );

  $effect(() => {
    const canvas = gifCanvas;
    const src = fileSrc;
    if (!canvas || !src) return;
    return untrack(() =>
      gifPlayer.load(
        src,
        canvas,
        () => Number(playbackProps.playbackSpeed) || 1,
      ),
    );
  });
</script>

<div class="media-container" bind:this={cropContainerEl} style={frameStyle}>
  {#key slideshowActive && slideshowTransition !== "none" ? currentIndex : fileSrc}
    <div
      class="image-clip {slideshowActive && slideshowTransition !== 'none'
        ? `transition-${slideshowTransition}`
        : ''}"
    >
      <div class="image-frame" style={innerStyle}>
        <img
          bind:this={imageEl}
          src={fileSrc}
          alt={library.displayFileName(fileName)}
          decoding="async"
          onload={onImageLoad}
          onerror={onImageError}
          class:gif-hidden={isGif && gifPlayer.active}
          style="display: block; max-width: none; max-height: none;"
        />
        {#if isGif}
          <canvas
            class="gif-canvas"
            class:gif-hidden={!gifPlayer.active}
            bind:this={gifCanvas}
            aria-hidden="true"
          ></canvas>
        {/if}
        <OcrTextLayer
          sourcePath={filePath}
          mediaEl={imageEl}
          enabled={!isRemote}
        />
      </div>
    </div>
  {/key}
  <CropOverlay containerEl={cropContainerEl} mediaEl={imageEl} />
  <DrawOverlay containerEl={cropContainerEl} mediaEl={imageEl} />
  {#if gifPlayer.active && !editingOnImage}
    <div class="video-controls" style={controlsStyle}>
      <Controls
        fullscreen={false}
        timelineProps={gifPlayer.timelineProps(timelineProps)}
        playbackProps={gifPlayer.playbackProps(playbackProps)}
      />
    </div>
  {/if}
</div>

<style>
  .media-container {
    position: relative;
    flex: none;
  }
  .image-clip {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    clip-path: var(--media-clip);
  }
  .image-frame {
    flex: none;
    position: relative;
  }
  .gif-canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }
  /* Opacity keeps the image as the target for clicks and the context menu. */
  .gif-hidden {
    opacity: 0;
  }
</style>
