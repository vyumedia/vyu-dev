// What the settings preview panel shows for each setting: an animated scene
// (drawn by SettingsDemo.svelte), its looping states, and a plain-language
// explanation. Settings without an explanation show their row hint instead.

export type SettingsScene =
  | "window"
  | "scale"
  | "density"
  | "checker"
  | "transition"
  | "cover"
  | "resume"
  | "autoplay"
  | "sleep"
  | "speed"
  | "seek"
  | "seek-share"
  | "brightness"
  | "sync"
  | "device"
  | "levels"
  | "volume"
  | "speech"
  | "background-audio"
  | "crop"
  | "confirm"
  | "backup"
  | "folder"
  | "date"
  | "format"
  | "quality"
  | "progress"
  | "overwrite"
  | "trash"
  | "cover-art"
  | "tags"
  | "library"
  | "blur"
  | "mask"
  | "hover"
  | "list"
  | "desktop"
  | "startup"
  | "open-file"
  | "context-menu"
  | "battery"
  | "storage"
  | "update"
  | "filter"
  | "palette"
  | "glass"
  | "text"
  | "focus"
  | "motion"
  | "player"
  | "targets"
  | "scrollbar"
  | "keys"
  | "pan"
  | "limit"
  | "stereo"
  | "wave"
  | "flash"
  | "cue"
  | "declutter"
  | "tabs"
  | "sections"
  | "profiles"
  | "reset"
  | "inherit"
  | "pulse";

export interface SettingsDemo {
  scene: SettingsScene;
  /** One label per state: an i18n key, or literal text such as "2×". Empty
   * means the scene still plays its two states, without a caption. */
  frames: string[];
  /** Per-state numbers; the meaning belongs to the scene. */
  values?: number[];
  /** Per-state text drawn inside the scene. */
  text?: string[];
  explain?: string;
}

export const OFF = "settings.preview.off";
export const ON = "settings.preview.on";
const OFF_ON = [OFF, ON];

const GREETINGS = {
  frames: ["English", "Español", "日本語"],
  text: ["Hello!", "¡Hola!", "こんにちは"],
};

export const SETTINGS_DEMOS = {
  "appearance.language": { scene: "speech", ...GREETINGS },
  "appearance.theme": {
    scene: "window",
    frames: [
      "settings.appearance.theme.dark",
      "settings.appearance.theme.light",
      "settings.appearance.theme.nebula",
    ],
    text: ["dark", "light", "nebula"],
  },
  "appearance.oled": {
    scene: "window",
    frames: OFF_ON,
    text: ["dark", "black"],
    explain: "settings.explain.oled",
  },
  "appearance.scale": {
    scene: "scale",
    frames: ["80%", "100%", "150%"],
    values: [0.72, 1, 1.4],
  },
  "appearance.density": {
    scene: "density",
    frames: [
      "settings.appearance.density.comfortable",
      "settings.appearance.density.compact",
    ],
    values: [22, 14],
  },
  "appearance.transparency": {
    scene: "checker",
    frames: OFF_ON,
    explain: "settings.explain.transparency",
  },
  "appearance.transition": {
    scene: "transition",
    frames: [
      "settings.appearance.transition.slide",
      "settings.appearance.transition.fade",
      "settings.appearance.transition.none",
    ],
    text: ["slide", "fade", "none"],
  },
  "appearance.quickHide": {
    scene: "cover",
    frames: OFF_ON,
    explain: "settings.explain.quickHide",
  },
  "appearance.quickHide.image": { scene: "cover", frames: OFF_ON },
  "playback.resume": {
    scene: "resume",
    frames: OFF_ON,
    values: [0, 0.6],
    explain: "settings.explain.resume",
  },
  "playback.threshold": {
    scene: "resume",
    frames: ["0:10", "5:00"],
    values: [0, 0.6],
    explain: "settings.explain.threshold",
  },
  "playback.autoplay": { scene: "autoplay", frames: OFF_ON },
  "playback.sleep": {
    scene: "sleep",
    frames: ["0:01", "0:00"],
    explain: "settings.explain.sleep",
  },
  "playback.sleep.length": { scene: "sleep", frames: ["0:01", "0:00"] },
  "playback.defaultSpeed": {
    scene: "speed",
    frames: ["0.5×", "1×", "2×"],
    values: [3, 1.5, 0.75],
  },
  "playback.seekStep": {
    scene: "seek",
    frames: ["5 s", "30 s"],
    values: [0.08, 0.4],
    explain: "settings.explain.seekStep",
  },
  "playback.relativeSeek": {
    scene: "seek-share",
    frames: OFF_ON,
    values: [0.1, 0.2],
    explain: "settings.explain.relativeSeek",
  },
  "playback.hdr": {
    scene: "brightness",
    frames: [
      "settings.playback.hdr.sdr",
      "settings.playback.hdr.balanced",
      "settings.playback.hdr.full",
    ],
    values: [0.75, 1.1, 1.5],
    explain: "settings.explain.hdr",
  },
  "playback.audioDelay": {
    scene: "sync",
    frames: ["0 ms", "+200 ms"],
    explain: "settings.explain.audioDelay",
  },
  "playback.outputDevice": { scene: "device", frames: [] },
  "playback.replayGain": {
    scene: "levels",
    frames: OFF_ON,
    explain: "settings.explain.replayGain",
  },
  "playback.volumeBoost": {
    scene: "volume",
    frames: ["100%", "200%"],
    values: [0.5, 1],
    explain: "settings.explain.volumeBoost",
  },
  "playback.defaultVolume": {
    scene: "volume",
    frames: ["30%", "80%"],
    values: [0.3, 0.8],
  },
  "playback.audioLanguage": { scene: "speech", ...GREETINGS },
  "playback.subtitleLanguage": { scene: "speech", ...GREETINGS },
  "playback.backgroundAudio": {
    scene: "background-audio",
    frames: OFF_ON,
    explain: "settings.explain.backgroundAudio",
  },
  "editor.rememberEdits": {
    scene: "crop",
    frames: OFF_ON,
    explain: "settings.explain.rememberEdits",
  },
  "editor.confirmApply": {
    scene: "confirm",
    frames: OFF_ON,
    explain: "settings.explain.confirmApply",
  },
  "editor.backup": {
    scene: "backup",
    frames: OFF_ON,
    explain: "settings.explain.backup",
  },
  "editor.backup.folder": { scene: "folder", frames: [] },
  "editor.keepDate": {
    scene: "date",
    frames: OFF_ON,
    text: ["2026", "2019"],
    explain: "settings.explain.keepDate",
  },
  "editor.imageFormat": {
    scene: "format",
    frames: ["JPG", "PNG", "WebP"],
    values: [0.4, 1, 0.3],
    explain: "settings.explain.imageFormat",
  },
  "editor.imageQuality": {
    scene: "quality",
    frames: ["20%", "90%"],
    values: [0.25, 0.8],
    explain: "settings.explain.quality",
  },
  "editor.videoFormat": {
    scene: "format",
    frames: ["MP4", "WebM", "MKV"],
    values: [0.5, 0.4, 0.5],
    explain: "settings.explain.videoFormat",
  },
  "editor.videoQuality": {
    scene: "quality",
    frames: ["settings.editor.quality.fast", "settings.editor.quality.quality"],
    values: [0.25, 0.8],
    explain: "settings.explain.quality",
  },
  "process.quality": {
    scene: "quality",
    frames: [
      "settings.process.quality.fast",
      "settings.process.quality.quality",
    ],
    values: [0.25, 0.8],
    explain: "settings.explain.quality",
  },
  "process.gpu": {
    scene: "progress",
    frames: OFF_ON,
    values: [2.2, 0.8],
    explain: "settings.explain.gpu",
  },
  "process.ffmpeg": {
    scene: "format",
    frames: ["MOV", "MP4"],
    values: [1, 0.5],
    explain: "settings.explain.ffmpeg",
  },
  "process.output": { scene: "folder", frames: [] },
  "process.openOutput": { scene: "folder", frames: OFF_ON },
  "process.overwrite": {
    scene: "overwrite",
    frames: OFF_ON,
    explain: "settings.explain.overwrite",
  },
  "process.deleteOriginal": {
    scene: "trash",
    frames: OFF_ON,
    explain: "settings.explain.deleteOriginal",
  },
  "process.coverArt": {
    scene: "cover-art",
    frames: [
      "settings.process.coverArt.cover",
      "settings.process.coverArt.waveform",
    ],
    explain: "settings.explain.coverArt",
  },
  "process.metadata": {
    scene: "tags",
    frames: OFF_ON,
    explain: "settings.explain.metadata",
  },
  "library.previewQuality": {
    scene: "quality",
    frames: ["settings.library.preview.fast", "settings.library.preview.sharp"],
    values: [0.25, 0.8],
    explain: "settings.explain.previewQuality",
  },
  "library.fileTypes": {
    scene: "library",
    frames: OFF_ON,
    text: ["images", "all"],
    explain: "settings.explain.fileTypes",
  },
  "library.showFolders": {
    scene: "library",
    frames: OFF_ON,
    text: ["all", "folders"],
  },
  "library.privacy.mode": {
    scene: "blur",
    frames: OFF_ON,
    values: [0, 6],
    explain: "settings.explain.privacy",
  },
  "library.privacy.blur": {
    scene: "blur",
    frames: ["30%", "90%"],
    values: [2, 7],
  },
  "library.privacy.hideNames": {
    scene: "mask",
    frames: OFF_ON,
    text: ["IMG_2041.jpg", "Beach.png", "Trip.mp4"],
  },
  "library.privacy.hidePaths": {
    scene: "mask",
    frames: OFF_ON,
    text: ["C:\\Photos", "C:\\Photos\\2024", "D:\\Videos"],
  },
  "library.privacy.hideMetadata": {
    scene: "mask",
    frames: OFF_ON,
    text: ["2024-05-12", "f/2.8 · ISO 200", "48.85, 2.35"],
  },
  "library.privacy.revealHover": { scene: "hover", frames: OFF_ON },
  "library.history": {
    scene: "list",
    frames: [],
    values: [4, 0],
    explain: "settings.explain.clearHistory",
  },
  "library.recents": {
    scene: "list",
    frames: OFF_ON,
    values: [0, 4],
    explain: "settings.explain.recents",
  },
  "library.recents.limit": {
    scene: "list",
    frames: ["2", "4"],
    values: [2, 4],
  },
  "library.recents.retention": {
    scene: "list",
    frames: [],
    values: [4, 2],
    explain: "settings.explain.retention",
  },
  "library.recents.clear": {
    scene: "list",
    frames: [],
    values: [4, 0],
    explain: "settings.explain.clearRecents",
  },
  "system.alwaysOnTop": {
    scene: "desktop",
    frames: OFF_ON,
    text: ["behind", "front"],
  },
  "system.startupView": {
    scene: "startup",
    frames: [
      "settings.system.startupView.empty",
      "settings.system.startupView.library",
      "settings.system.startupView.lastFile",
    ],
  },
  "system.defaultMediaApp": {
    scene: "open-file",
    frames: [],
    explain: "settings.explain.defaultApp",
  },
  "system.contextMenu": {
    scene: "context-menu",
    frames: OFF_ON,
    explain: "settings.explain.contextMenu",
  },
  "system.startOnLogin": {
    scene: "desktop",
    frames: OFF_ON,
    text: ["none", "open"],
  },
  "system.launchMinimized": {
    scene: "desktop",
    frames: OFF_ON,
    text: ["open", "minimized"],
  },
  "system.tray.showIcon": {
    scene: "desktop",
    frames: OFF_ON,
    text: ["open", "open-tray"],
    explain: "settings.explain.trayIcon",
  },
  "system.tray.closeToTray": {
    scene: "desktop",
    frames: OFF_ON,
    text: ["none", "tray"],
    explain: "settings.explain.closeToTray",
  },
  "system.hardwareAcceleration": {
    scene: "progress",
    frames: OFF_ON,
    values: [2.2, 0.8],
    explain: "settings.explain.hardwareAcceleration",
  },
  "system.batterySaver": {
    scene: "battery",
    frames: OFF_ON,
    values: [0.25, 0.75],
    explain: "settings.explain.batterySaver",
  },
  "system.cacheCleaner": {
    scene: "storage",
    frames: OFF_ON,
    values: [0.8, 0.06],
    explain: "settings.explain.cacheCleaner",
  },
  "system.cache": {
    scene: "storage",
    frames: [],
    values: [0.8, 0.06],
    explain: "settings.explain.cache",
  },
  "system.version": { scene: "update", frames: [] },
  "system.checkUpdates": { scene: "update", frames: OFF_ON },
  // Sections explained as a whole, from their header.
  "section.keybinds": {
    scene: "keys",
    frames: [],
    explain: "settings.explain.keybinds",
  },
  "section.debug": {
    scene: "pulse",
    frames: [],
    explain: "settings.explain.debug",
  },
  "section.danger": {
    scene: "reset",
    frames: [],
    explain: "settings.explain.danger",
  },
  // Accessibility dialog.
  "accessibility.vision.colorBlind": {
    scene: "palette",
    frames: OFF_ON,
    explain: "settings.explain.colorBlind",
  },
  "accessibility.vision.highContrast": {
    scene: "window",
    frames: OFF_ON,
    text: ["soft", "contrast"],
  },
  "accessibility.vision.grayscale": {
    scene: "filter",
    frames: OFF_ON,
    text: ["none", "grayscale(1)"],
  },
  "accessibility.vision.reduceTransparency": {
    scene: "glass",
    frames: OFF_ON,
  },
  "accessibility.vision.boldText": {
    scene: "text",
    frames: OFF_ON,
    text: ["normal", "bold"],
  },
  "accessibility.vision.textSpacing": {
    scene: "text",
    frames: OFF_ON,
    text: ["normal", "spaced"],
  },
  "accessibility.vision.focusRings": {
    scene: "focus",
    frames: OFF_ON,
    explain: "settings.explain.focusRings",
  },
  "accessibility.vision.reduceMotion": {
    scene: "motion",
    frames: OFF_ON,
    explain: "settings.explain.reduceMotion",
  },
  "accessibility.vision.largeControls": {
    scene: "player",
    frames: OFF_ON,
    text: ["small", "large"],
  },
  "accessibility.hearing.volumeLimit": {
    scene: "limit",
    frames: OFF_ON,
    values: [1, 0.6],
    explain: "settings.explain.volumeLimit",
  },
  "accessibility.hearing.mono": {
    scene: "stereo",
    frames: OFF_ON,
    values: [0.9, 0.2, 0.55, 0.55],
    explain: "settings.explain.mono",
  },
  "accessibility.hearing.balance": {
    scene: "stereo",
    frames: ["L", "R"],
    values: [0.9, 0.25, 0.25, 0.9],
    explain: "settings.explain.balance",
  },
  "accessibility.hearing.limitPeaks": {
    scene: "wave",
    frames: OFF_ON,
    text: ["peaks", "even"],
    explain: "settings.explain.limitPeaks",
  },
  "accessibility.hearing.boostDialogue": {
    scene: "wave",
    frames: OFF_ON,
    text: ["quiet", "even"],
    explain: "settings.explain.boostDialogue",
  },
  "accessibility.hearing.visualAlerts": {
    scene: "flash",
    frames: OFF_ON,
    explain: "settings.explain.visualAlerts",
  },
  "accessibility.hearing.audioCues": {
    scene: "cue",
    frames: OFF_ON,
    explain: "settings.explain.audioCues",
  },
  "accessibility.motor.largeTargets": {
    scene: "targets",
    frames: OFF_ON,
    values: [0.7, 1.15],
  },
  "accessibility.motor.largeScrollbars": {
    scene: "scrollbar",
    frames: OFF_ON,
    values: [4, 14],
  },
  "accessibility.motor.largeTimeline": {
    scene: "player",
    frames: OFF_ON,
    text: ["thin", "thick"],
  },
  "accessibility.motor.alwaysShowControls": {
    scene: "player",
    frames: OFF_ON,
    text: ["hidden", "shown"],
    explain: "settings.explain.alwaysShowControls",
  },
  "accessibility.motor.shortcutSheet": {
    scene: "keys",
    frames: [],
  },
  "accessibility.motor.reducePan": {
    scene: "pan",
    frames: OFF_ON,
    values: [-56, -16],
    explain: "settings.explain.reducePan",
  },
  "accessibility.cognitive.reduceUi": {
    scene: "declutter",
    frames: OFF_ON,
    explain: "settings.explain.reduceUi",
  },
  "accessibility.app.rememberLastTab": {
    scene: "tabs",
    frames: OFF_ON,
    values: [0, 2],
  },
  "accessibility.app.hideDangerZone": {
    scene: "sections",
    frames: OFF_ON,
  },
  "accessibility.app.export": {
    scene: "folder",
    frames: [],
    text: ["in"],
  },
  "accessibility.app.import": {
    scene: "folder",
    frames: [],
    text: ["out"],
  },
  "accessibility.app.resetAll": {
    scene: "reset",
    frames: [],
  },
  "accessibility.app.inheritWindows": {
    scene: "inherit",
    frames: OFF_ON,
    explain: "settings.explain.inheritWindows",
  },
  "profiles.rememberLast": {
    scene: "profiles",
    frames: OFF_ON,
    text: ["first", "last"],
  },
  "profiles.startup": {
    scene: "profiles",
    frames: [],
    text: ["first", "last"],
  },
  "profiles.confirmSwitch": {
    scene: "confirm",
    frames: OFF_ON,
  },
  "profiles.libraryIsolation": {
    scene: "profiles",
    frames: OFF_ON,
    text: ["shared", "separate"],
    explain: "settings.explain.libraryIsolation",
  },
  "profiles.universalAccessibility": {
    scene: "profiles",
    frames: OFF_ON,
    text: ["separate", "shared"],
    explain: "settings.explain.universalAccessibility",
  },
} satisfies Record<string, SettingsDemo>;

export type SettingsDemoId = keyof typeof SETTINGS_DEMOS;
