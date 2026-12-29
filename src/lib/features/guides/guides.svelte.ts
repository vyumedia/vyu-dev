import { loadGuideProgress, saveGuideProgress } from "$lib/services/storage";
import { showToast } from "$lib/components/toast.svelte";
import { locale } from "$lib/features/i18n/locale.svelte";
import { LATEST } from "./releases";
import type { SETTINGS_DEMOS } from "$lib/features/settings/settingsDemos";

type Step = {
  scene: keyof typeof SETTINGS_DEMOS | "pages" | "fullscreen";
  title: string;
  body: string;
  /** The control this step talks about. The first visible match is used. */
  target?: string;
};
const edit: Step = {
  scene: "editor.rememberEdits",
  title: "dialogs.help.features.editing.title",
  body: "guides.edit",
  target: ".viewer",
};
const pages: Step = {
  scene: "pages",
  title: "shell.viewer.pdf.goToPage",
  body: "guides.pages",
  target: ".pdf-info-page",
};
// Icon names belong to the Help dialog, which lists the tours.
export const topics = {
  welcome: {
    label: "guides.basics",
    about: "guides.about.welcome",
    icon: "folder",
    accent: "green",
  },
  image: {
    label: "dialogs.dialog.properties.typeImage",
    about: "guides.about.image",
    icon: "image",
    accent: "blue",
  },
  video: {
    label: "dialogs.dialog.properties.typeVideo",
    about: "guides.about.video",
    icon: "film",
    accent: "red",
  },
  audio: {
    label: "dialogs.about.formats.audio",
    about: "guides.about.audio",
    icon: "music",
    accent: "yellow",
  },
  pdf: {
    label: "settings.keybinds.category.pdf",
    about: "guides.about.pdf",
    icon: "fileText",
    accent: "red",
  },
  comic: {
    label: "dialogs.dialog.properties.typeComic",
    about: "guides.about.comic",
    icon: "book",
    accent: "yellow",
  },
  library: {
    label: "settings.sections.library",
    about: "guides.about.library",
    icon: "grid",
    accent: "green",
  },
  editor: {
    label: "settings.sections.editor",
    about: "guides.about.editor",
    icon: "pencil",
    accent: "blue",
  },
};
export type Topic = keyof typeof topics;
export const topicIds = Object.keys(topics) as Topic[];
export const steps: Record<Topic, Step[]> = {
  welcome: [
    {
      scene: "editor.backup.folder",
      title: "dialogs.help.start.open.title",
      body: "dialogs.help.start.open.body",
      target: ".empty-icon-frame, .open-file-btn",
    },
    {
      scene: "library.fileTypes",
      title: "dialogs.help.start.library.title",
      body: "guides.library",
      target: ".app-dropdown-toggle",
    },
    {
      scene: "fullscreen",
      title: "dialogs.help.start.fullscreen.title",
      body: "dialogs.help.start.fullscreen.body",
      target: ".bottombar-right .fs-btn:last-of-type",
    },
  ],
  image: [
    {
      scene: "appearance.transition",
      title: "dialogs.help.start.browse.title",
      body: "guides.browse",
      target: ".nav-btn.tooltip-left, .nav-btn",
    },
    {
      scene: "accessibility.motor.reducePan",
      title: "settings.debug.overlay.zoom",
      body: "guides.zoom",
      target: ".zoom-anchor",
    },
    edit,
  ],
  video: [
    {
      scene: "playback.relativeSeek",
      title: "settings.keybinds.actions.jumpToTime.label",
      body: "guides.seek",
      target: ".progress-bar",
    },
    {
      scene: "playback.seekStep",
      title: "dialogs.help.features.clips.title",
      body: "guides.clips",
      target: ".add-ts-btn",
    },
    {
      scene: "playback.resume",
      title: "dialogs.help.features.markers.title",
      body: "guides.markers",
      target: ".add-ts-btn",
    },
  ],
  audio: [
    {
      scene: "playback.replayGain",
      title: "dialogs.help.features.audio.title",
      body: "guides.sound",
      target: ".audio-thumb-wrapper, .audio-modern-thumbnail",
    },
    {
      scene: "playback.autoplay",
      title: "media.bar.queue",
      body: "guides.queue",
      target: ".queue-btn",
    },
  ],
  pdf: [
    pages,
    {
      scene: "appearance.theme",
      title: "shell.viewer.pdf.nightMode",
      body: "guides.night",
      target: ".pdf-page-panel-head-actions, .pdf-page-label",
    },
    edit,
  ],
  comic: [
    pages,
    {
      scene: "pages",
      title: "shell.viewer.pdf.bookmarkPage",
      body: "guides.bookmark",
      target: ".pdf-page-label",
    },
  ],
  library: [
    {
      scene: "library.fileTypes",
      title: "dialogs.help.start.library.title",
      body: "dialogs.help.start.library.body",
      target: ".lib-view-toggle",
    },
    {
      scene: "library.privacy.mode",
      title: "settings.library.privacy.mode.label",
      body: "settings.explain.privacy",
    },
  ],
  editor: [
    {
      scene: "editor.rememberEdits",
      title: "dialogs.help.features.editing.title",
      body: "dialogs.help.features.editing.body",
      target: ".edit-actions-bar",
    },
    {
      scene: "editor.backup",
      title: "settings.editor.backup.label",
      body: "settings.explain.backup",
    },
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
  const completed = $derived(
    topicIds.filter((id) => progress.done.includes(id)).length,
  );
  /** Skipping a tour hides its tips; only reaching the end completes it. */
  function finish(reachedEnd = false) {
    if (active && active !== "setup" && active !== "news") {
      if (!progress.seen.includes(active)) progress.seen.push(active);
      if (reachedEnd && !progress.done.includes(active)) {
        progress.done.push(active);
        if (completed === topicIds.length)
          showToast({ message: locale.t("guides.unlocked"), color: "green" });
      }
    }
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
    done: (topic: Topic) => progress.done.includes(topic),
    get completed() {
      return completed;
    },
    /** Finishing every tour is what unlocks the Nebula theme. */
    get nebulaUnlocked() {
      return completed === topicIds.length;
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
