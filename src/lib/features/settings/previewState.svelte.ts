// Tracks which setting the floating preview card explains and where it points.
// Shared by the Settings and Accessibility dialogs.
import type { SettingsDemoId } from "./settingsDemos";

export interface SettingsPreviewItem {
  id: SettingsDemoId;
  label: string;
  hint: string;
  section: string;
}

const DEMO_SELECTOR = "[data-settings-demo]";
const HOVER_DELAY_MS = 90;

export function createSettingsPreview() {
  let item = $state<SettingsPreviewItem | null>(null);
  // Viewport Y the card points at, kept inside the scrolling content.
  let anchorY = $state(0);
  let content: HTMLElement | null = null;
  let row: HTMLElement | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;

  function clearTimer() {
    if (timer) clearTimeout(timer);
    timer = null;
  }

  function reposition() {
    if (!content || !row?.isConnected) return;
    const view = content.getBoundingClientRect();
    const rect = row.getBoundingClientRect();
    const center = rect.top + rect.height / 2;
    anchorY = Math.min(view.bottom - 20, Math.max(view.top + 20, center));
  }

  function show(next: HTMLElement) {
    clearTimer();
    row?.classList.remove("previewing");
    row = next;
    row.classList.add("previewing");
    item = {
      id: row.dataset.settingsDemo as SettingsDemoId,
      // Section headers carry their label as text.
      label: row.dataset.settingsLabel ?? row.textContent?.trim() ?? "",
      hint: row.dataset.settingsHint ?? "",
      section:
        row
          .closest<HTMLElement>(".settings-section")
          ?.id.split("-section-")[1] ?? "",
    };
    reposition();
  }

  // Sections without per-row demos are explained by their header.
  function demoFor(target: EventTarget | null): HTMLElement | null {
    if (!(target instanceof Element)) return null;
    return (
      target.closest<HTMLElement>(DEMO_SELECTOR) ??
      target
        .closest(".settings-section")
        ?.querySelector<HTMLElement>(
          `.settings-section-header${DEMO_SELECTOR}`,
        ) ??
      null
    );
  }

  function candidates(root: ParentNode | null): HTMLElement[] {
    return [
      ...(root?.querySelectorAll<HTMLElement>(DEMO_SELECTOR) ?? []),
    ].filter((el) => el.offsetParent !== null && !el.closest("[inert]"));
  }

  function showFirst(root: ParentNode | null = content) {
    const first = candidates(root)[0];
    if (first) show(first);
  }

  // After scrolling, move on if the explained setting is no longer visible.
  function settle() {
    if (!content) return;
    const view = content.getBoundingClientRect();
    const inView = (el: HTMLElement) => {
      const rect = el.getBoundingClientRect();
      const center = rect.top + rect.height / 2;
      return center > view.top && center < view.bottom;
    };
    if (row?.isConnected && !row.closest("[inert]") && inView(row)) return;
    const next =
      candidates(content).find(inView) ??
      demoFor(
        document.elementFromPoint(
          view.left + view.width / 2,
          view.top + view.height / 2,
        ),
      );
    if (next && next !== row) show(next);
  }

  return {
    get item() {
      return item;
    },
    get anchorY() {
      return anchorY;
    },
    attach(element: HTMLElement | null) {
      content = element;
    },
    showFirst,
    settle,
    reposition,
    /** Reads the row text again, e.g. after a language change. */
    refresh() {
      if (row?.isConnected) show(row);
    },
    // The short delay keeps the card steady while the pointer crosses rows.
    pointerOver(event: PointerEvent) {
      clearTimer();
      const next = demoFor(event.target);
      if (!next || next === row) return;
      timer = setTimeout(() => {
        if (next.isConnected) show(next);
      }, HOVER_DELAY_MS);
    },
    focusIn(event: FocusEvent) {
      const next = demoFor(event.target);
      if (next && next !== row) show(next);
    },
    destroy: clearTimer,
  };
}
