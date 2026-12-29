<script module lang="ts">
  const iconPaths: Record<string, string[]> = {
    folder: [
      "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z",
    ],
    grid: ["M3 3h7v7H3z", "M14 3h7v7h-7z", "M14 14h7v7h-7z", "M3 14h7v7H3z"],
    keyboard: [
      "M4 6h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1z",
      "M7 10h1",
      "M11 10h1",
      "M15 10h1",
      "M8 14h8",
    ],
    image: [
      "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z",
      "M8.5 10a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z",
      "M21 15l-5-5L5 21",
    ],
    music: [
      "M9 18V5l12-2v13",
      "M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
      "M18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
    ],
    book: [
      "M2 4h6a4 4 0 0 1 4 4v12a3 3 0 0 0-3-3H2z",
      "M22 4h-6a4 4 0 0 0-4 4v12a3 3 0 0 1 3-3h7z",
    ],
    sparkle: ["M12 3l2.2 6.8L21 12l-6.8 2.2L12 21l-2.2-6.8L3 12l6.8-2.2z"],
    undo: ["M1 4v6h6", "M3.51 15a9 9 0 1 0 2.13-9.36L1 10"],
    bookmark: ["M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"],
    film: [
      "M4 3h16a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z",
      "M7 3v18",
      "M17 3v18",
      "M3 8h4",
      "M3 16h4",
      "M17 8h4",
      "M17 16h4",
    ],
    playCircle: ["M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z", "M10 8l6 4-6 4z"],
    pencil: ["M12 20h9", "M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4z"],
    sliders: [
      "M4 21v-7",
      "M4 10V3",
      "M12 21v-9",
      "M12 8V3",
      "M20 21v-5",
      "M20 12V3",
      "M1 14h6",
      "M9 8h6",
      "M17 16h6",
    ],
    shield: ["M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"],
    wifiOff: [
      "M1 1l22 22",
      "M16.72 11.06A10.94 10.94 0 0 1 19 12.55",
      "M5 12.55a10.94 10.94 0 0 1 5.16-2.39",
      "M10.71 5.05A16 16 0 0 1 22.58 9",
      "M1.42 9a15.91 15.91 0 0 1 4.7-2.88",
      "M8.53 16.11a6 6 0 0 1 6.95 0",
      "M12 20h.01",
    ],
    download: [
      "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4",
      "M7 10l5 5 5-5",
      "M12 15V3",
    ],
    sun: [
      "M12 17a5 5 0 1 0 0-10 5 5 0 0 0 0 10z",
      "M12 1v2",
      "M12 21v2",
      "M4.22 4.22l1.42 1.42",
      "M18.36 18.36l1.42 1.42",
      "M1 12h2",
      "M21 12h2",
      "M4.22 19.78l1.42-1.42",
      "M18.36 5.64l1.42-1.42",
    ],
    alertCircle: [
      "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z",
      "M12 8v4",
      "M12 16h.01",
    ],
    volumeOff: ["M11 5L6 9H2v6h4l5 4z", "M23 9l-6 6", "M17 9l6 6"],
    activity: ["M22 12h-4l-3 9L9 3l-3 9H2"],
    message: [
      "M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8z",
    ],
    fileText: [
      "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z",
      "M14 2v6h6",
      "M16 13H8",
      "M16 17H8",
      "M10 9H8",
    ],
  };
</script>

<script lang="ts">
  let { name }: { name: string } = $props();
</script>

<svg
  class="help-entry-icon"
  width="13"
  height="13"
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#each iconPaths[name] ?? [] as path}
    <path d={path} />
  {/each}
</svg>
