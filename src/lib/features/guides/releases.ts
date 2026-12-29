// Release notes shown inside the app, newest first. Keep them in step with
// release/CHANGELOG.md, which is the public English version. Icon names come
// from HelpIcon.svelte.
interface ReleaseItem {
  icon: string;
  title: string;
  body: string;
  /** Shown in What's New after an update. Keep it to four per release. */
  highlight?: boolean;
}

interface Release {
  version: string;
  groups: { label?: string; items: ReleaseItem[] }[];
}

export const RELEASES: [Release, ...Release[]] = [
  {
    version: "0.2.1",
    groups: [
      {
        label: "changelog.group.improved",
        items: [
          {
            icon: "activity",
            title: "changelog.v021.startup.title",
            body: "changelog.v021.startup.body",
            highlight: true,
          },
          {
            icon: "film",
            title: "changelog.v021.window.title",
            body: "changelog.v021.window.body",
            highlight: true,
          },
          {
            icon: "sparkle",
            title: "changelog.v021.nebula.title",
            body: "changelog.v021.nebula.body",
            highlight: true,
          },
        ],
      },
      {
        label: "changelog.group.fixed",
        items: [
          {
            icon: "sliders",
            title: "changelog.v021.polish.title",
            body: "changelog.v021.polish.body",
            highlight: true,
          },
        ],
      },
    ],
  },
  {
    version: "0.2.0",
    groups: [
      {
        label: "changelog.group.new",
        items: [
          {
            icon: "fileText",
            title: "changelog.formats.title",
            body: "changelog.formats.body",
            highlight: true,
          },
          {
            icon: "sparkle",
            title: "changelog.nebula.title",
            body: "changelog.nebula.body",
            highlight: true,
          },
          {
            icon: "film",
            title: "changelog.gif.title",
            body: "changelog.gif.body",
            highlight: true,
          },
          {
            icon: "playCircle",
            title: "changelog.tours.title",
            body: "changelog.tours.body",
          },
          {
            icon: "download",
            title: "changelog.export.title",
            body: "changelog.export.body",
          },
        ],
      },
      {
        label: "changelog.group.improved",
        items: [
          {
            icon: "shield",
            title: "changelog.privacy.title",
            body: "changelog.privacy.body",
            highlight: true,
          },
          {
            icon: "sliders",
            title: "changelog.settings.title",
            body: "changelog.settings.body",
          },
          {
            icon: "folder",
            title: "changelog.defaults.title",
            body: "changelog.defaults.body",
          },
        ],
      },
      {
        label: "changelog.group.fixed",
        items: [
          {
            icon: "music",
            title: "changelog.audio.title",
            body: "changelog.audio.body",
          },
          {
            icon: "activity",
            title: "changelog.startup.title",
            body: "changelog.startup.body",
          },
        ],
      },
    ],
  },
  {
    version: "0.1.0",
    groups: [
      {
        items: [
          {
            icon: "grid",
            title: "changelog.first.title",
            body: "changelog.first.body",
          },
        ],
      },
    ],
  },
];

export const LATEST = RELEASES[0];
