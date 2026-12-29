import { loadGuideProgress, saveGuideProgress } from "$lib/services/storage";
import { LATEST } from "./releases";
import type { SETTINGS_DEMOS } from "$lib/features/settings/settingsDemos";

type Step = [
  keyof typeof SETTINGS_DEMOS | "pages" | "fullscreen",
  string,
  string,
  ...string[],
];
const open: Step = [
  "editor.backup.folder",
  "dialogs.help.start.open.title",
  "dialogs.help.start.open.body",
  "open-file",
];
const library: Step = [
  "library.fileTypes",
  "dialogs.help.start.library.title",
  "dialogs.help.start.library.body",
  "toggle-library",
];
const edit: Step = [
  "editor.rememberEdits",
  "dialogs.help.features.editing.title",
  "dialogs.help.features.editing.body",
  "export-edits",
];
const pages: Step = [
  "pages",
  "shell.viewer.pdf.nextPage",
  "guides.pages",
  "pdf-previous-page",
  "pdf-next-page",
];
// Icon names belong to the Help dialog, which lists the tours.
export const topics = {
  welcome: {
    label: "guides.basics",
    about: "guides.about.welcome",
    icon: "folder",
  },
  image: {
    label: "dialogs.dialog.properties.typeImage",
    about: "guides.about.image",
    icon: "image",
  },
  video: {
    label: "dialogs.dialog.properties.typeVideo",
    about: "guides.about.video",
    icon: "film",
  },
  audio: {
    label: "dialogs.about.formats.audio",
    about: "guides.about.audio",
    icon: "music",
  },
  pdf: {
    label: "settings.keybinds.category.pdf",
    about: "guides.about.pdf",
    icon: "fileText",
  },
  comic: {
    label: "dialogs.dialog.properties.typeComic",
    about: "guides.about.comic",
    icon: "book",
  },
  library: {
    label: "settings.sections.library",
    about: "guides.about.library",
    icon: "grid",
  },
  editor: {
    label: "settings.sections.editor",
    about: "guides.about.editor",
    icon: "pencil",
  },
};
export type Topic = keyof typeof topics;
export const topicIds = Object.keys(topics) as Topic[];
export const steps: Record<Topic, Step[]> = {
  welcome: [
    open,
    library,
    [
      "fullscreen",
      "dialogs.help.start.fullscreen.title",
      "dialogs.help.start.fullscreen.body",
      "fullscreen",
    ],
    [
      "accessibility.motor.shortcutSheet",
      "dialogs.help.start.shortcuts.title",
      "dialogs.help.start.shortcuts.body",
      "show-shortcuts",
    ],
  ],
  image: [
    [
      "appearance.transition",
      "dialogs.help.start.browse.title",
      "dialogs.help.start.browse.body",
      "previous-file",
      "next-file",
    ],
    [
      "accessibility.motor.reducePan",
      "settings.debug.overlay.zoom",
      "guides.zoom",
      "zoom-in",
      "zoom-out",
      "zoom-reset",
    ],
    edit,
  ],
  video: [
    [
      "playback.seekStep",
      "settings.playback.seekStep.label",
      "guides.seek",
      "seek-backward",
      "seek-forward",
    ],
    [
      "playback.relativeSeek",
      "dialogs.help.features.clips.title",
      "dialogs.help.features.clips.body",
      "loop-start",
      "loop-end",
    ],
    [
      "playback.resume",
      "dialogs.help.features.markers.title",
      "dialogs.help.features.markers.body",
      "add-marker",
    ],
  ],
  audio: [
    [
      "playback.replayGain",
      "dialogs.help.features.audio.title",
      "dialogs.help.features.audio.body",
    ],
    [
      "playback.sleep",
      "dialogs.help.features.queue.title",
      "dialogs.help.features.queue.body",
      "toggle-sleep-timer",
    ],
  ],
  pdf: [
    pages,
    [
      "appearance.theme",
      "shell.viewer.pdf.nightMode",
      "guides.night",
      "pdf-night",
    ],
    edit,
  ],
  comic: [pages, ["pages", "shell.viewer.pdf.bookmarkPage", "guides.bookmark"]],
  library: [
    library,
    [
      "library.privacy.mode",
      "settings.library.privacy.mode.label",
      "settings.explain.privacy",
    ],
  ],
  editor: [
    edit,
    [
      "editor.backup",
      "settings.editor.backup.label",
      "settings.explain.backup",
    ],
  ],
};

function createGuides() {
  const progress = $state(loadGuideProgress());
  let active = $state<Topic | "setup" | "news" | null>(
    progress.firstRun ? "setup" : null,
  );
  let automatic = $state(false);
  let resumeStartup: (() => void) | undefined;
  function save() {
    saveGuideProgress(progress);
  }
  function play(topic: Topic, auto = false) {
    automatic = auto;
    active = topic;
  }
  function finish() {
    if (
      active &&
      active !== "setup" &&
      active !== "news" &&
      !progress.seen.includes(active)
    )
      progress.seen.push(active);
    active = null;
    automatic = false;
    resumeStartup?.();
    resumeStartup = undefined;
    save();
  }
  return {
    get active() {
      return active;
    },
    get automatic() {
      return automatic;
    },
    get enabled() {
      return progress.enabled;
    },
    set enabled(v: boolean) {
      progress.enabled = v;
      save();
    },
    seen: (topic: Topic) => progress.seen.includes(topic),
    get anySeen() {
      return progress.seen.length > 0;
    },
    reset() {
      progress.seen = [];
      progress.enabled = true;
      save();
    },
    setupShown() {
      if (progress.firstRun) {
        progress.firstRun = false;
        // New users have nothing to catch up on.
        progress.news = LATEST.version;
        save();
      }
    },
    /** An update brought release notes this user has not seen yet. */
    get newsPending() {
      return !progress.firstRun && progress.news !== LATEST.version;
    },
    showNews() {
      progress.news = LATEST.version;
      active = "news";
      save();
    },
    waitForSetup() {
      if (active === "setup" || active === "welcome")
        return new Promise<void>((resolve) => {
          resumeStartup = resolve;
        });
    },
    play,
    finish,
  };
}
export const guides = createGuides();
