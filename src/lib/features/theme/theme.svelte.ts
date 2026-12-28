import {
  loadDarkVariant,
  loadTheme,
  saveDarkVariant,
  saveTheme,
  type DarkVariant,
} from "$lib/services/storage";
import { appearance } from "./appearance.svelte";

export type ThemeMode = "dark" | "light" | "system" | "nebula";
export type ResolvedTheme = "dark" | "light";
type VisualTheme = "dark" | "light" | "nebula";

export interface TransitionState {
  id: number;
  active: boolean;
  phase: "idle" | "expanding" | "fading";
  originX: number;
  originY: number;
  targetBg: string;
}

function getThemeBg(t: VisualTheme): string {
  if (t === "light") return "#eeeef1";
  if (t === "nebula") {
    return "radial-gradient(circle at var(--theme-ox, 50%) var(--theme-oy, 50%), #133c48 0%, #071426 38%, #02040a 100%)";
  }
  return "#000000";
}

function createTheme() {
  const saved = loadTheme();

  // Media query — resolved once, never changes
  const mq =
    typeof window !== "undefined"
      ? window.matchMedia("(prefers-color-scheme: dark)")
      : null;

  function resolveEffective(targetMode: ThemeMode): ResolvedTheme {
    if (targetMode === "system") {
      return mq?.matches ? "dark" : "light";
    }
    if (targetMode === "nebula") {
      return "dark";
    }
    return targetMode;
  }

  function resolveVisual(
    targetMode: ThemeMode,
    targetResolved: ResolvedTheme,
  ): VisualTheme {
    return targetMode === "nebula" ? "nebula" : targetResolved;
  }

  function applyTheme(t: ResolvedTheme, currentMode: ThemeMode = mode) {
    const root = document.documentElement;
    root.setAttribute("data-theme", t);
    root.setAttribute(
      "data-dark-variant",
      currentMode === "nebula"
        ? "nebula"
        : t === "dark"
          ? darkVariant
          : "standard",
    );
  }

  const initialResolved = resolveEffective(saved);
  let mode = $state<ThemeMode>(saved);
  let resolved = $state<ResolvedTheme>(initialResolved);
  let darkVariant = $state<DarkVariant>(loadDarkVariant());
  let transitionSeq = 0;
  let transition = $state<TransitionState>({
    id: 0,
    active: false,
    phase: "idle",
    originX: 50,
    originY: 50,
    targetBg: "",
  });

  if (typeof document !== "undefined") {
    applyTheme(initialResolved, saved);
  }

  function cancelTransition() {
    if (!transition.active) return;
    transitionSeq += 1;
    transition = {
      id: transitionSeq,
      active: false,
      phase: "idle",
      originX: 0,
      originY: 0,
      targetBg: "",
    };
  }

  // Re-sync after startup profile preferences run so startup restore applies
  // immediately without flashing the plain dark theme.
  function init() {
    const nextMode = loadTheme();
    const nextVariant = loadDarkVariant();
    const nextResolved = resolveEffective(nextMode);
    mode = nextMode;
    darkVariant = nextVariant;
    resolved = nextResolved;
    cancelTransition();
    if (typeof document !== "undefined") {
      applyTheme(nextResolved, nextMode);
    }
  }

  // Listen for OS theme changes (only matters when mode === "system")
  if (mq) {
    mq.addEventListener("change", (e: MediaQueryListEvent) => {
      if (mode === "system") {
        resolved = e.matches ? "dark" : "light";
        cancelTransition();
        applyTheme(resolved, mode);
      }
    });
  }

  function setTheme(
    newMode: ThemeMode,
    clickOrigin?: { x: number; y: number },
  ) {
    const oldVisual = resolveVisual(mode, resolved);
    mode = newMode;
    resolved = resolveEffective(newMode);
    const nextVisual = resolveVisual(newMode, resolved);
    saveTheme(newMode);

    if (oldVisual !== nextVisual) {
      if (clickOrigin && !appearance.reducedMotion) {
        // Animated transition from the clicked element
        transitionSeq += 1;
        transition = {
          id: transitionSeq,
          active: true,
          phase: "expanding",
          originX: clickOrigin.x,
          originY: clickOrigin.y,
          targetBg: getThemeBg(nextVisual),
        };
      } else {
        // Instant switch (startup restore, system change, reduced motion)
        cancelTransition();
        applyTheme(resolved, mode);
      }
    }
  }

  function setDarkVariant(variant: DarkVariant) {
    darkVariant = variant;
    saveDarkVariant(variant);
    applyTheme(resolved, mode);
  }

  // Called by layout when expand animation completes
  function onExpandComplete(id: number) {
    if (!transition.active || transition.id !== id) return;
    applyTheme(resolved, mode);
    transition = {
      ...transition,
      phase: "fading",
    };
  }

  // Called by layout when fade animation completes
  function onTransitionComplete(id: number) {
    if (transition.id !== id) return;
    transition = {
      id,
      active: false,
      phase: "idle",
      originX: 0,
      originY: 0,
      targetBg: "",
    };
  }

  return {
    get mode() {
      return mode;
    },
    get resolved() {
      return resolved;
    },
    get isNebula() {
      return mode === "nebula";
    },
    get darkVariant() {
      return darkVariant;
    },
    get transition() {
      return transition;
    },
    init,
    setTheme,
    setDarkVariant,
    onExpandComplete,
    onTransitionComplete,
  };
}

export const theme = createTheme();
