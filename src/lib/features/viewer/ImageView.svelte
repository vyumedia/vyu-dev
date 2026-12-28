<script lang="ts">
  import CropOverlay from "$lib/features/editing/CropOverlay.svelte";
  import DrawOverlay from "$lib/features/markup/DrawOverlay.svelte";
  import OcrTextLayer from "./OcrTextLayer.svelte";
  import { library } from "$lib/features/library/library.svelte";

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
    cropContainerEl: HTMLElement | null;
    slideshowActive: boolean;
    slideshowTransition: string;
    currentIndex: number;
  } = $props();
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
          style="display: block; max-width: none; max-height: none;"
        />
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
</style>
