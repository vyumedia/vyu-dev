import { rotatedSize } from "$lib/shared/rotatedSize";
import { viewer } from "./viewer.svelte";
import { editing } from "$lib/features/editing/editing.svelte";
import { markup } from "$lib/features/markup/markup.svelte";
import { markerStore } from "$lib/features/markers/markers.svelte";

export type ViewerStyleStore = ReturnType<typeof createViewerStyle>;

export function createViewerStyle(
  getSize: () => { width: number; height: number },
) {
  const imageScale = $derived(viewer.state.zoomLevel / 100);
  const cropClipPath = $derived.by(() => {
    const bounds = editing.previewCropBounds;
    if (!bounds) return "";
    return `inset(${(bounds.top * 100).toFixed(2)}% ${(bounds.right * 100).toFixed(2)}% ${(bounds.bottom * 100).toFixed(2)}% ${(bounds.left * 100).toFixed(2)}%)`;
  });
  const colorFilter = $derived.by(() => {
    const parts: string[] = [];
    const { brightness, contrast, saturation, hue } = editing.previewSnapshot;
    if (brightness !== 1) parts.push(`brightness(${brightness})`);
    if (contrast !== 1) parts.push(`contrast(${contrast})`);
    if (saturation !== 1) parts.push(`saturate(${saturation})`);
    if (hue !== 0) parts.push(`hue-rotate(${hue}deg)`);
    return parts.length ? ` filter: ${parts.join(" ")};` : "";
  });
  const frame = $derived.by(() => {
    const { width, height } = getSize();
    const box = rotatedSize(width, height, editing.previewSnapshot.rotation);
    return { width: box.width * imageScale, height: box.height * imageScale };
  });
  const frameStyle = $derived.by(() => {
    return `width: ${frame.width}px; height: ${frame.height}px; transform: translate(${viewer.state.translateX}px, ${viewer.state.translateY}px); --media-clip: ${cropClipPath || "none"};`;
  });
  const videoControlsStyle = $derived.by(() => {
    // Anchor to the visible portion when zoomed. Give tiny clips enough
    // space for the stacked transport row without scaling its hit targets.
    const { viewportWidth, viewportHeight, translateX, translateY } =
      viewer.state;
    const x = (viewportWidth - frame.width) / 2 + translateX;
    const y = (viewportHeight - frame.height) / 2 + translateY;
    const left = Math.max(0, x);
    const right = Math.min(viewportWidth, x + frame.width);
    const width = Math.min(viewportWidth, Math.max(300, right - left));
    const start = Math.max(
      0,
      Math.min(viewportWidth - width, (left + right - width) / 2),
    );
    const bottom = Math.min(viewportHeight, Math.max(120, y + frame.height));
    // The controls stay inside the viewer padding, but a zoomed frame fills
    // it. The vignette reaches the rest of the way to the frame edges.
    const bleedLeft = Math.max(0, start - x);
    const bleedRight = Math.max(0, x + frame.width - start - width);
    const bleedBottom = Math.max(0, y + frame.height - bottom);
    return `width: ${width}px; left: ${start - x}px; bottom: ${y + frame.height - bottom}px; --bleed-left: ${bleedLeft}px; --bleed-right: ${bleedRight}px; --bleed-bottom: ${bleedBottom}px;`;
  });
  const innerStyle = $derived.by(() => {
    const { rotation, flipped, flippedVertical } = editing.previewSnapshot;
    return `transform: scale(${imageScale}) rotate(${rotation}deg) scaleX(${flipped ? -1 : 1}) scaleY(${flippedVertical ? -1 : 1});${colorFilter}`;
  });
  const panCursor = $derived(viewer.getPanCursor());
  const fsCursor = $derived(
    markup.drawActive
      ? markup.cursorStyle
      : !viewer.state.fsControlsVisible && !markerStore.tsEditMenu.visible
        ? "none"
        : panCursor,
  );

  return {
    get frameStyle() {
      return frameStyle;
    },
    get videoControlsStyle() {
      return videoControlsStyle;
    },
    get innerStyle() {
      return innerStyle;
    },
    get panCursor() {
      return panCursor;
    },
    get fsCursor() {
      return fsCursor;
    },
  };
}
