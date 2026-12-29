<script lang="ts">
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import type { SettingsDemo } from "./settingsDemos";

  // Looping illustration for one setting. Every scene draws the state in
  // `frame`; CSS transitions animate between states, and `{#key frame}` groups
  // replay one-shot motion. Drawn in SVG so it follows the theme and adds no
  // video files to the app.
  let { demo, frame }: { demo: SettingsDemo; frame: number } = $props();

  const on = $derived(frame === 1);
  const value = $derived(demo.values?.[frame] ?? 0);
  const text = $derived(demo.text?.[frame] ?? "");
  const still = $derived(appearance.reducedMotion);

  const PALETTES: Record<string, string[]> = {
    // background, panel, text, accent
    dark: ["#1b1b1e", "#2b2b30", "#d6d6dc", "#4ade80"],
    light: ["#f4f4f6", "#dedee3", "#33333a", "#16a34a"],
    nebula: ["#060912", "#131a2b", "#b0e0ff", "#2fe3b4"],
    soft: ["#1b1b1e", "#242428", "#77777f", "#3f7a57"],
    contrast: ["#000000", "#3a3a40", "#ffffff", "#4ade80"],
    black: ["#000000", "#121214", "#d6d6dc", "#4ade80"],
  };
  const palette = $derived(
    text === "system" &&
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-color-scheme: light)").matches
      ? PALETTES.light
      : (PALETTES[text] ?? PALETTES.dark),
  );

  const TILES = [0, 1, 2, 3, 4, 5].map((i) => ({
    x: 30 + (i % 3) * 62,
    y: 20 + Math.floor(i / 3) * 50,
    kind: ["image", "folder", "video", "audio", "image", "folder"][i],
    night: i % 2 === 1,
  }));

  // Bar heights for the "wave" scene: too loud, too quiet, and evened out.
  const WAVES: Record<string, number[]> = {
    peaks: [22, 30, 26, 96, 28, 24, 88, 30, 26, 22, 100, 28],
    quiet: [10, 44, 50, 12, 9, 14, 48, 52, 46, 11, 10, 13],
    even: [34, 44, 40, 52, 42, 36, 50, 46, 42, 34, 52, 40],
  };

  const KEYS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map((i) => ({
    x: 40 + (i % 5) * 33 + (i > 4 ? 6 : 0),
    y: 30 + Math.floor(i / 5) * 32,
  }));

  function tileVisible(kind: string): boolean {
    if (text === "images") return kind === "image";
    if (text === "all") return kind !== "folder";
    return true;
  }
</script>

{#snippet photo(
  x: number,
  y: number,
  w: number,
  h: number,
  night: boolean = false,
)}
  <svg
    {x}
    {y}
    width={w}
    height={h}
    viewBox="0 0 80 50"
    preserveAspectRatio="xMidYMid slice"
  >
    <rect width="80" height="50" fill={night ? "#3a2a78" : "#3f8fd8"} />
    <circle
      cx={night ? 20 : 60}
      cy="14"
      r="7"
      fill={night ? "#e9e4ff" : "#ffd866"}
    />
    <path
      d="M0 50V36L20 20l16 14 14-10 30 22v4z"
      fill={night ? "#1c1546" : "#1f5a4c"}
    />
    <path d="M0 50v-6l26-8 54 10v4z" fill={night ? "#120d30" : "#2f7d5f"} />
  </svg>
{/snippet}

{#snippet timeline(width: number)}
  <rect class="dim" x="50" y="112" width="140" height="5" rx="2.5" />
  <rect class="acc move" x="50" y="112" {width} height="5" rx="2.5" />
{/snippet}

{#snippet player()}
  {@render photo(50, 14, 140, 88)}
{/snippet}

{#snippet doc(x: number, y: number, label: string)}
  <g transform="translate({x} {y})">
    <path
      class="card"
      d="M4 0h28l14 14v42a4 4 0 0 1-4 4H4a4 4 0 0 1-4-4V4a4 4 0 0 1 4-4z"
    />
    <path class="line" d="M32 0v14h14" />
    <text class="label" x="23" y="40">{label}</text>
  </g>
{/snippet}

{#snippet folder(x: number, y: number)}
  <path
    class="acc"
    transform="translate({x} {y})"
    d="M4 0h18l6 7h28a4 4 0 0 1 4 4v31a4 4 0 0 1-4 4H4a4 4 0 0 1-4-4V4a4 4 0 0 1 4-4z"
  />
{/snippet}

{#snippet appWindow()}
  <rect class="card" x="0" y="0" width="110" height="70" rx="6" />
  <path class="acc" d="M10 4l4 4-4 4-4-4z" />
  <path class="line" d="M0 15h110" />
  {@render photo(8, 21, 94, 42)}
{/snippet}

<svg class="demo" class:still viewBox="0 0 240 136" aria-hidden="true">
  {#if demo.scene === "window"}
    <g class="fills">
      <rect x="30" y="14" width="180" height="108" rx="8" fill={palette[0]} />
      <rect x="40" y="24" width="40" height="88" rx="5" fill={palette[1]} />
      <rect x="90" y="24" width="110" height="58" rx="5" fill={palette[1]} />
      <rect x="90" y="92" width="70" height="5" rx="2.5" fill={palette[2]} />
      <rect x="90" y="104" width="46" height="5" rx="2.5" fill={palette[2]} />
      <rect x="47" y="34" width="26" height="5" rx="2.5" fill={palette[3]} />
      <rect x="47" y="47" width="20" height="5" rx="2.5" fill={palette[2]} />
      <rect x="47" y="60" width="23" height="5" rx="2.5" fill={palette[2]} />
      <rect x="172" y="94" width="28" height="14" rx="4" fill={palette[3]} />
    </g>
  {:else if demo.scene === "scale"}
    <g class="pop" style:scale={value}>
      <rect class="card" x="75" y="38" width="90" height="60" rx="6" />
      <text class="label big" x="120" y="62">Aa</text>
      <rect class="acc" x="97" y="74" width="46" height="14" rx="4" />
    </g>
  {:else if demo.scene === "density"}
    {#each [0, 1, 2, 3, 4, 5, 6] as i (i)}
      <g class="slide" style:translate="0 {14 + i * value}px">
        <rect class="acc" x="56" y="0" width="9" height="9" rx="2" />
        <rect
          class="ink"
          x="74"
          y="2"
          width={[96, 74, 104, 82, 90, 66, 98][i]}
          height="5"
          rx="2.5"
        />
      </g>
    {/each}
  {:else if demo.scene === "checker"}
    <defs>
      <pattern
        id="settings-demo-checker"
        width="16"
        height="16"
        patternUnits="userSpaceOnUse"
      >
        <rect width="16" height="16" fill="#cfcfd4" />
        <path d="M0 0h8v8H0zM8 8h8v8H8z" fill="#9a9aa2" />
      </pattern>
    </defs>
    <rect fill="#111114" x="56" y="12" width="128" height="112" rx="6" />
    <rect
      class="fade"
      style:opacity={on ? 1 : 0}
      fill="url(#settings-demo-checker)"
      x="56"
      y="12"
      width="128"
      height="112"
      rx="6"
    />
    <path
      class="acc"
      d="M120 28l12 25 28 4-20 19 5 28-25-13-25 13 5-28-20-19 28-4z"
    />
  {:else if demo.scene === "transition"}
    <svg x="50" y="22" width="140" height="92" viewBox="0 0 140 92">
      {@render photo(0, 0, 140, 92, frame % 2 === 0)}
      {#key frame}
        <g class="enter-{text}">
          {@render photo(0, 0, 140, 92, frame % 2 === 1)}
        </g>
      {/key}
    </svg>
    <path class="ink" d="M36 60l-8 8 8 8M204 60l8 8-8 8" />
  {:else if demo.scene === "cover"}
    {@render photo(50, 22, 140, 92, true)}
    <g class="fade" style:opacity={on ? 1 : 0}>
      <rect fill="#050506" x="50" y="22" width="140" height="92" />
      <path
        class="stroke"
        d="M98 68q22-24 44 0-22 24-44 0zM104 86l32-36"
        opacity="0.8"
      />
    </g>
  {:else if demo.scene === "resume"}
    {@render player()}
    <rect class="dim" x="50" y="112" width="140" height="5" rx="2.5" />
    {#key frame}
      <rect
        class="acc play"
        style:--from="{value * 140 + 4}px"
        style:--to="{value * 140 + 40}px"
        x="50"
        y="112"
        height="5"
        rx="2.5"
      />
    {/key}
    <path class="ink" d="M134 122l4 5h-8z" />
  {:else if demo.scene === "autoplay"}
    {@render player()}
    {@render timeline(on ? 96 : 0)}
    <g class="fade" style:opacity={on ? 0 : 1}>
      <circle cx="120" cy="58" r="17" fill="#000000" opacity="0.6" />
      <path d="M115 49l14 9-14 9z" fill="#ffffff" />
    </g>
  {:else if demo.scene === "sleep"}
    {@render player()}
    {@render timeline(on ? 90 : 60)}
    <g class="fade" style:opacity={on ? 1 : 0}>
      <rect
        x="50"
        y="14"
        width="140"
        height="88"
        fill="#060610"
        opacity="0.86"
      />
      <path d="M128 72a18 18 0 1 1-4-32 15 15 0 0 0 4 32z" fill="#ffe9a8" />
    </g>
  {:else if demo.scene === "speed"}
    {@render player()}
    <rect class="dim" x="50" y="112" width="140" height="5" rx="2.5" />
    {#key frame}
      <circle
        class="acc run"
        style:animation-duration="{value}s"
        cx="50"
        cy="114.5"
        r="6"
      />
    {/key}
  {:else if demo.scene === "seek"}
    {@render player()}
    <rect class="dim" x="50" y="112" width="140" height="5" rx="2.5" />
    {#key frame}
      <circle
        class="acc hop"
        style:--to="{value * 140}px"
        cx="66"
        cy="114.5"
        r="6"
      />
    {/key}
  {:else if demo.scene === "seek-share"}
    <!-- A short and a long file: same distance, then the same share. -->
    {#each [{ width: 90, y: 42, share: 0.2 }, { width: 180, y: 88, share: value }] as bar (bar.y)}
      <rect class="dim" x="30" y={bar.y} width={bar.width} height="6" rx="3" />
      {#key frame}
        <circle
          class="acc hop"
          style:--to="{bar.share * bar.width}px"
          cx="30"
          cy={bar.y + 3}
          r="7"
        />
      {/key}
    {/each}
  {:else if demo.scene === "brightness"}
    <g class="fade" style:filter="brightness({value})">
      {@render photo(40, 18, 160, 100)}
    </g>
  {:else if demo.scene === "sync"}
    {@render photo(70, 12, 100, 58)}
    <rect class="dim" x="30" y="84" width="180" height="14" rx="3" />
    <rect class="dim" x="30" y="106" width="180" height="14" rx="3" />
    {#each [60, 110, 160] as x (x)}
      <rect class="ink" {x} y="84" width="12" height="14" rx="2" />
      <rect
        class="acc slide"
        style:translate="{on ? 0 : -14}px 0"
        {x}
        y="106"
        width="12"
        height="14"
        rx="2"
      />
    {/each}
  {:else if demo.scene === "device"}
    <g class="fade" style:opacity={on ? 0.28 : 1}>
      <rect class="card" x="52" y="34" width="44" height="68" rx="6" />
      <circle class="acc" cx="74" cy="80" r="13" />
      <circle class="acc" cx="74" cy="51" r="6" />
    </g>
    <g class="fade" style:opacity={on ? 1 : 0.28}>
      <path class="stroke" d="M138 82V68a28 28 0 0 1 56 0v14" />
      <rect class="acc" x="132" y="76" width="14" height="26" rx="5" />
      <rect class="acc" x="186" y="76" width="14" height="26" rx="5" />
    </g>
  {:else if demo.scene === "levels"}
    {#each [38, 92, 60] as h, i (i)}
      <rect
        class="acc grow"
        x={62 + i * 44}
        y="18"
        width="28"
        height="92"
        rx="4"
        style:scale="1 {(on ? 62 : h) / 92}"
      />
    {/each}
    <path class="line" d="M52 110h136" />
  {:else if demo.scene === "volume"}
    <path class="ink solid" d="M36 56h14l18-15v54L50 80H36z" />
    <path class="stroke ink" d="M78 54a20 20 0 0 1 0 28" />
    <path
      class="stroke ink fade"
      style:opacity={value > 0.6 ? 1 : 0.15}
      d="M87 45a32 32 0 0 1 0 46"
    />
    <rect class="dim" x="110" y="62" width="100" height="12" rx="4" />
    <rect
      class="acc move"
      x="110"
      y="62"
      width={value * 100}
      height="12"
      rx="4"
    />
  {:else if demo.scene === "speech"}
    {@render photo(40, 14, 160, 108, true)}
    <rect
      x="66"
      y="88"
      width="108"
      height="24"
      rx="5"
      fill="#000000"
      opacity="0.72"
    />
    {#key frame}
      <text class="label enter-fade" x="120" y="105" fill="#ffffff">{text}</text
      >
    {/key}
  {:else if demo.scene === "background-audio"}
    {#each TILES as tile (tile.x + "-" + tile.y)}
      {@render photo(tile.x, tile.y - 8, 56, 40, tile.night)}
    {/each}
    <rect class="card" x="70" y="106" width="100" height="22" rx="8" />
    {#each [0, 1, 2, 3, 4, 5, 6, 7] as i (i)}
      <rect
        class="acc bar"
        class:quiet={!on}
        style:animation-delay="{i * -0.17}s"
        x={86 + i * 9}
        y="110"
        width="4"
        height="14"
        rx="2"
      />
    {/each}
  {:else if demo.scene === "crop"}
    {@render photo(50, 22, 140, 92)}
    <g class="fade" style:opacity={on ? 1 : 0}>
      <path
        d="M50 22h140v92H50zM80 38v60h80V38z"
        fill="#000000"
        fill-rule="evenodd"
        opacity="0.6"
      />
      <rect class="stroke" x="80" y="38" width="80" height="60" />
    </g>
  {:else if demo.scene === "confirm"}
    {@render photo(50, 22, 140, 92)}
    <g class="pop" style:scale={on ? 1 : 0.8} style:opacity={on ? 1 : 0}>
      <rect class="card" x="74" y="42" width="92" height="52" rx="7" />
      <text class="label big" x="120" y="64">?</text>
      <rect class="dim" x="82" y="74" width="34" height="13" rx="4" />
      <rect class="acc" x="124" y="74" width="34" height="13" rx="4" />
    </g>
  {:else if demo.scene === "backup"}
    <g
      class="slide"
      style:translate="{on ? 44 : 0}px 0"
      style:opacity={on ? 0.75 : 0}
    >
      {@render doc(97, 38, "")}
      <path class="stroke" d="M111 70l6 6 12-13" />
    </g>
    <g class="slide" style:translate="{on ? -32 : 0}px 0">
      {@render doc(97, 38, "JPG")}
    </g>
  {:else if demo.scene === "folder"}
    {@const leaving = demo.text?.[0] === "out"}
    {@const stored = on !== leaving}
    {@render folder(140, 48)}
    <g
      class="slide"
      style:translate="{stored ? 100 : 0}px 0"
      style:opacity={stored ? 0 : 1}
    >
      {@render doc(46, 40, "")}
    </g>
    {#if demo.frames.length > 0}
      <g class="pop" style:scale={on ? 1 : 0.6} style:opacity={on ? 1 : 0}>
        <rect class="card" x="60" y="24" width="120" height="88" rx="7" />
        <path class="line" d="M60 42h120" />
        {@render photo(72, 54, 42, 44)}
        {@render photo(126, 54, 42, 44, true)}
      </g>
    {/if}
  {:else if demo.scene === "date"}
    <rect class="card" x="76" y="26" width="88" height="84" rx="8" />
    <path class="acc" d="M84 26h72a8 8 0 0 1 8 8v12H76V34a8 8 0 0 1 8-8z" />
    {#key frame}
      <text class="label big enter-fade" x="120" y="86">{text}</text>
    {/key}
  {:else if demo.scene === "format"}
    {#key frame}
      <g class="enter-fade">
        {@render doc(97, 20, demo.frames[frame] ?? "")}
      </g>
    {/key}
    <rect class="dim" x="60" y="104" width="120" height="8" rx="4" />
    <rect
      class="acc move"
      x="60"
      y="104"
      width={value * 120}
      height="8"
      rx="4"
    />
  {:else if demo.scene === "quality"}
    <svg x="50" y="12" width="140" height="88" viewBox="0 0 140 88">
      <g class="fade" style:filter="blur({on ? 0 : 3.5}px)">
        {@render photo(0, 0, 140, 88)}
      </g>
    </svg>
    <rect class="dim" x="50" y="112" width="140" height="8" rx="4" />
    <rect
      class="acc move"
      x="50"
      y="112"
      width={value * 140}
      height="8"
      rx="4"
    />
  {:else if demo.scene === "progress"}
    <rect class="card" x="96" y="22" width="48" height="48" rx="7" />
    <rect
      class="acc fade"
      style:opacity={on ? 1 : 0.25}
      x="108"
      y="34"
      width="24"
      height="24"
      rx="4"
    />
    <path
      class="line"
      d="M108 22v-7M120 22v-7M132 22v-7M108 77v-7M120 77v-7M132 77v-7M96 34h-7M96 46h-7M96 58h-7M151 34h-7M151 46h-7M151 58h-7"
    />
    <rect class="dim" x="40" y="100" width="160" height="10" rx="5" />
    {#key frame}
      <rect
        class="acc play"
        style:--from="0px"
        style:--to={on ? "160px" : "80px"}
        x="40"
        y="100"
        height="10"
        rx="5"
        style:animation-duration="{value}s"
      />
    {/key}
  {:else if demo.scene === "overwrite"}
    <g class="slide" style:translate="{on ? 0 : -34}px 0">
      {@render doc(97, 32, "JPG")}
    </g>
    <g class="slide" style:translate="{on ? 0 : 34}px 0">
      {@render doc(97, 32, on ? "JPG" : "(1)")}
    </g>
  {:else if demo.scene === "trash"}
    <g transform="translate(150 60)">
      <path class="card" d="M4 8h36l-4 44H8z" />
      <path class="stroke ink" d="M0 8h44M16 8V2h12v6" />
    </g>
    {@render doc(40, 32, "NEW")}
    <g
      class="slide"
      style:translate={on ? "50px 24px" : "0px 0px"}
      style:scale={on ? 0.3 : 1}
      style:opacity={on ? 0 : 0.7}
    >
      {@render doc(98, 32, "OLD")}
    </g>
  {:else if demo.scene === "cover-art"}
    <rect class="card" x="50" y="20" width="140" height="92" rx="6" />
    <g class="fade" style:opacity={on ? 0 : 1}>
      {@render photo(86, 32, 68, 68, true)}
    </g>
    <g class="fade" style:opacity={on ? 1 : 0}>
      {#each [14, 30, 48, 26, 56, 36, 20, 44, 28, 12] as h, i (i)}
        <rect
          class="acc"
          x={64 + i * 11.6}
          y={66 - h / 2}
          width="6"
          height={h}
          rx="3"
        />
      {/each}
    </g>
  {:else if demo.scene === "tags"}
    {@render doc(50, 38, "MP3")}
    {#each ["♪", "★", "2019"] as tag, i (tag)}
      <g
        class="slide"
        style:translate="{on ? 0 : 16}px 0"
        style:opacity={on ? 1 : 0.08}
        style:transition-delay="{i * 0.08}s"
      >
        <rect
          class="card"
          x="116"
          y={30 + i * 27}
          width="64"
          height="20"
          rx="6"
        />
        <text class="label" x="148" y={44 + i * 27}>{tag}</text>
      </g>
    {/each}
  {:else if demo.scene === "library"}
    {#each TILES as tile (tile.x + "-" + tile.y)}
      <g
        class="pop"
        style:scale={tileVisible(tile.kind) ? 1 : 0.7}
        style:opacity={tileVisible(tile.kind) ? 1 : 0.06}
      >
        {#if tile.kind === "folder"}
          {@render folder(tile.x - 2, tile.y)}
        {:else if tile.kind === "audio"}
          <rect
            class="card"
            x={tile.x}
            y={tile.y}
            width="56"
            height="42"
            rx="4"
          />
          <text class="label big" x={tile.x + 28} y={tile.y + 28}>♪</text>
        {:else}
          {@render photo(tile.x, tile.y, 56, 42, tile.night)}
          {#if tile.kind === "video"}
            <path d="M{tile.x + 22} {tile.y + 12}l16 9-16 9z" fill="#ffffff" />
          {/if}
        {/if}
      </g>
    {/each}
  {:else if demo.scene === "blur"}
    <g class="fade" style:filter="blur({value}px)">
      {#each TILES as tile (tile.x + "-" + tile.y)}
        {@render photo(tile.x, tile.y, 56, 42, tile.night)}
      {/each}
    </g>
  {:else if demo.scene === "mask"}
    {#each demo.text ?? [] as line, i (line)}
      {@render photo(44, 18 + i * 36, 40, 28, i === 1)}
      <text
        class="label start fade"
        style:opacity={on ? 0 : 1}
        x="96"
        y={36 + i * 36}>{line}</text
      >
      <text
        class="label start fade"
        style:opacity={on ? 1 : 0}
        x="96"
        y={36 + i * 36}>••••••••</text
      >
    {/each}
  {:else if demo.scene === "hover"}
    <svg x="60" y="16" width="120" height="82" viewBox="0 0 120 82">
      <g class="fade late" style:filter="blur({on ? 0 : 7}px)">
        {@render photo(0, 0, 120, 82)}
      </g>
    </svg>
    <path
      class="cursor slide"
      style:translate={on ? "124px 60px" : "190px 104px"}
      d="M0 0v17l5-4 3 7 3-1-3-7h6z"
    />
  {:else if demo.scene === "list"}
    <rect class="card" x="56" y="12" width="128" height="112" rx="7" />
    {#each [0, 1, 2, 3] as i (i)}
      <g
        class="slide"
        style:translate="{i < value ? 0 : 18}px 0"
        style:opacity={i < value ? 1 : 0}
        style:transition-delay="{i * 0.07}s"
      >
        {@render photo(66, 20 + i * 25, 28, 19, i % 2 === 1)}
        <rect
          class="ink"
          x="104"
          y={27 + i * 25}
          width={[62, 48, 68, 40][i]}
          height="5"
          rx="2.5"
        />
      </g>
    {/each}
  {:else if demo.scene === "desktop"}
    <rect class="card" x="24" y="8" width="192" height="120" rx="7" />
    <rect class="dim" x="24" y="112" width="192" height="16" />
    <path class="ink solid" d="M32 116h8v8h-8z" />
    {#if text === "behind" || text === "front"}
      <g class="slide" style:translate="86px 18px" style:scale="0.8">
        {@render appWindow()}
      </g>
      <rect
        class="fade other"
        style:opacity={on ? 0 : 1}
        x="58"
        y="40"
        width="104"
        height="62"
        rx="6"
      />
      <path
        class="fade other"
        style:opacity={on ? 1 : 0}
        d="M64 40h22v35h75v21a6 6 0 0 1-6 6H64a6 6 0 0 1-6-6V46a6 6 0 0 1 6-6z"
      />
    {:else}
      <g
        class="slide"
        style:translate={text.startsWith("open")
          ? "65px 26px"
          : text === "minimized"
            ? "50px 114px"
            : text === "tray"
              ? "196px 114px"
              : "65px 40px"}
        style:scale={text.startsWith("open") ? 1 : text === "none" ? 0.8 : 0.08}
        style:opacity={text.startsWith("open") ? 1 : 0}
      >
        {@render appWindow()}
      </g>
      <path
        class="acc fade"
        style:opacity={text.startsWith("open") || text === "minimized" ? 1 : 0}
        d="M54 115l5 5-5 5-5-5z"
      />
      <g
        class="pop"
        style:scale={text.endsWith("tray") ? 1 : 0.4}
        style:opacity={text.endsWith("tray") ? 1 : 0}
      >
        <circle class="acc" cx="202" cy="120" r="8" opacity="0.25" />
        <path class="acc" d="M202 115l5 5-5 5-5-5z" />
      </g>
    {/if}
  {:else if demo.scene === "startup"}
    <rect class="card" x="40" y="12" width="160" height="112" rx="7" />
    <path class="line" d="M40 30h160" />
    <path class="acc" d="M52 16l5 5-5 5-5-5z" />
    {#key frame}
      <g class="enter-fade">
        {#if frame === 0}
          <path class="acc" d="M120 60l17 17-17 17-17-17z" opacity="0.4" />
        {:else if frame === 1}
          {#each [0, 1, 2, 3, 4, 5] as i (i)}
            {@render photo(
              52 + (i % 3) * 48,
              40 + Math.floor(i / 3) * 40,
              40,
              32,
              i % 2 === 1,
            )}
          {/each}
        {:else}
          {@render photo(48, 38, 144, 78)}
        {/if}
      </g>
    {/key}
  {:else if demo.scene === "open-file"}
    <g class="fade" style:opacity={on ? 0.25 : 1}>
      {@render doc(40, 38, "JPG")}
    </g>
    <g
      class="slide"
      style:translate={on ? "104px 32px" : "60px 60px"}
      style:scale={on ? 1 : 0.2}
      style:opacity={on ? 1 : 0}
    >
      {@render appWindow()}
    </g>
    <path
      class="cursor"
      transform="translate(72 82)"
      d="M0 0v17l5-4 3 7 3-1-3-7h6z"
    />
  {:else if demo.scene === "context-menu"}
    {@render doc(40, 30, "JPG")}
    <rect class="card" x="84" y="42" width="112" height="82" rx="6" />
    {#each [0, 1, 2] as i (i)}
      <rect
        class="ink"
        x="96"
        y={54 + i * 14}
        width={[60, 78, 48][i]}
        height="4"
        rx="2"
        opacity="0.6"
      />
    {/each}
    <g class="fade" style:opacity={on ? 1 : 0}>
      <rect
        class="acc"
        x="88"
        y="98"
        width="104"
        height="21"
        rx="4"
        opacity="0.28"
      />
      <path class="acc" d="M102 103l5.5 5.5-5.5 5.5-5.5-5.5z" />
      <text class="label start" x="114" y="112">Vyu</text>
    </g>
    <path
      class="cursor"
      transform="translate(76 40)"
      d="M0 0v17l5-4 3 7 3-1-3-7h6z"
    />
  {:else if demo.scene === "battery"}
    <rect class="card" x="66" y="42" width="100" height="52" rx="9" />
    <rect class="ink" x="169" y="58" width="7" height="20" rx="3" />
    <rect
      class="acc move"
      x="73"
      y="49"
      width={value * 86}
      height="38"
      rx="5"
    />
  {:else if demo.scene === "storage"}
    <rect class="card" x="50" y="30" width="140" height="76" rx="9" />
    <circle class="acc" cx="172" cy="48" r="4" />
    <rect class="dim" x="66" y="70" width="108" height="16" rx="5" />
    <rect
      class="acc move"
      x="66"
      y="70"
      width={value * 108}
      height="16"
      rx="5"
    />
  {:else if demo.scene === "update"}
    <circle class="card" cx="120" cy="68" r="36" />
    <path
      class="stroke pop"
      style:rotate={on ? "360deg" : "0deg"}
      d="M138 62a19 19 0 1 0 1 11M139 51v12h-12"
    />
    <g class="pop" style:scale={on ? 1 : 0.3} style:opacity={on ? 1 : 0}>
      <circle class="acc" cx="150" cy="40" r="11" />
      <path
        d="M145 40l4 4 7-8"
        fill="none"
        stroke="#08130d"
        stroke-width="2.5"
      />
    </g>
  {:else if demo.scene === "filter"}
    <g class="fade" style:filter={text}>
      {@render photo(40, 18, 160, 100)}
    </g>
  {:else if demo.scene === "palette"}
    <!-- Two colors that look alike, then pushed apart. -->
    <g class="fills">
      {#each [0, 1, 2, 3, 4, 5] as i (i)}
        <rect
          x={51 + (i % 3) * 48}
          y={22 + Math.floor(i / 3) * 48}
          width="42"
          height="42"
          rx="7"
          fill={i % 2 === 0
            ? on
              ? "#2f86e8"
              : "#8f8a4a"
            : on
              ? "#ffb52e"
              : "#a08a4c"}
        />
      {/each}
    </g>
  {:else if demo.scene === "glass"}
    {@render photo(40, 14, 160, 108)}
    <rect
      class="fade"
      style:opacity={on ? 1 : 0.45}
      fill="#17171a"
      x="70"
      y="34"
      width="100"
      height="68"
      rx="8"
    />
    <rect x="84" y="50" width="60" height="6" rx="3" fill="#ffffff" />
    <rect x="84" y="65" width="72" height="6" rx="3" fill="#b9b9c0" />
    <rect x="84" y="80" width="48" height="6" rx="3" fill="#b9b9c0" />
  {:else if demo.scene === "text"}
    {#each ["Vyu 2026", "A B C D E", "1 2 3 4 5"] as line, i (line)}
      <text
        class="label big type"
        style:font-weight={text === "bold" ? 800 : 400}
        style:letter-spacing={text === "spaced" ? "3px" : "0px"}
        style:translate="0 {text === 'spaced' ? (i - 1) * 9 : 0}px"
        x="120"
        y={48 + i * 26}>{line}</text
      >
    {/each}
  {:else if demo.scene === "focus"}
    {#each [0, 1, 2] as i (i)}
      <rect class="card" x={38 + i * 58} y="50" width="48" height="36" rx="7" />
      <rect class="dim" x={50 + i * 58} y="65" width="24" height="6" rx="3" />
    {/each}
    {#key frame}
      <rect
        class="stroke tour"
        style:opacity={on ? 1 : 0.12}
        x="33"
        y="45"
        width="58"
        height="46"
        rx="11"
      />
    {/key}
  {:else if demo.scene === "motion"}
    {#each [0, 1, 2] as i (i)}
      <rect
        class="acc bob"
        class:quiet={on}
        style:animation-delay="{i * -0.35}s"
        x={56 + i * 50}
        y="54"
        width="28"
        height="28"
        rx="5"
      />
    {/each}
  {:else if demo.scene === "player"}
    {@const large = text === "large" || text === "thick"}
    {@render photo(40, 12, 160, 112, true)}
    <g class="fade late" style:opacity={text === "hidden" ? 0 : 1}>
      <rect
        x="40"
        y="84"
        width="160"
        height="40"
        fill="#000000"
        opacity="0.55"
      />
      <rect
        class="size"
        fill="#ffffff"
        opacity="0.35"
        x="52"
        y={text === "thick" ? 91 : 94}
        width="136"
        height={text === "thick" ? 9 : 3}
        rx="2"
      />
      <rect
        class="acc size"
        x="52"
        y={text === "thick" ? 91 : 94}
        width="70"
        height={text === "thick" ? 9 : 3}
        rx="2"
      />
      <g class="pop" style:scale={large && text === "large" ? 1.7 : 1}>
        <path d="M100 107v10M104 107v10" stroke="#ffffff" stroke-width="2.5" />
        <path d="M117 106l10 6-10 6z" fill="#ffffff" />
        <path d="M140 107v10M144 107v10" stroke="#ffffff" stroke-width="2.5" />
      </g>
    </g>
  {:else if demo.scene === "targets"}
    {#each [0, 1, 2] as i (i)}
      <g class="pop" style:scale={value}>
        <rect
          class={i === 1 ? "acc" : "card"}
          x={40 + i * 58}
          y="46"
          width="44"
          height="44"
          rx="8"
        />
      </g>
    {/each}
    <path
      class="cursor"
      transform="translate(120 68)"
      d="M0 0v17l5-4 3 7 3-1-3-7h6z"
    />
  {:else if demo.scene === "scrollbar"}
    <rect class="card" x="50" y="12" width="140" height="112" rx="7" />
    {#each [0, 1, 2, 3, 4] as i (i)}
      <rect
        class="ink"
        x="62"
        y={26 + i * 20}
        width={[84, 66, 92, 74, 58][i]}
        height="5"
        rx="2.5"
        opacity="0.7"
      />
    {/each}
    <rect
      class="acc size"
      x={184 - value}
      y="20"
      width={value}
      height="46"
      rx={value / 2}
    />
  {:else if demo.scene === "keys"}
    {#each KEYS as key, i (key.x + "-" + key.y)}
      <rect class="card" x={key.x} y={key.y} width="27" height="26" rx="5" />
      <rect
        class="acc press"
        style:animation-delay="{[0, 3, 6, 1, 4, 7, 2, 5, 8, 9][i] * 0.24}s"
        x={key.x}
        y={key.y}
        width="27"
        height="26"
        rx="5"
      />
    {/each}
    <rect class="card" x="76" y="94" width="92" height="20" rx="5" />
  {:else if demo.scene === "pan"}
    <svg x="50" y="16" width="140" height="92" viewBox="0 0 140 92">
      {#key frame}
        <g class="drag" style:--to="{value}px">
          {@render photo(0, 0, 210, 92)}
        </g>
      {/key}
    </svg>
    {#key frame}
      <path
        class="cursor drag"
        style:--to="-56px"
        transform="translate(150 74)"
        d="M0 0v17l5-4 3 7 3-1-3-7h6z"
      />
    {/key}
  {:else if demo.scene === "limit"}
    {#each [0.35, 0.55, 1, 0.8, 0.45, 0.95, 0.6] as level, i (i)}
      <rect
        class="acc grow"
        x={48 + i * 21}
        y="20"
        width="14"
        height="96"
        rx="3"
        style:scale="1 {Math.min(level, value)}"
      />
    {/each}
    <path class="stroke cap fade" style:opacity={on ? 1 : 0} d="M38 56h164" />
  {:else if demo.scene === "stereo"}
    {#each ["L", "R"] as side, i (side)}
      {@const level = demo.values?.[frame * 2 + i] ?? 0}
      <text class="label big" x={72 + i * 96} y="32">{side}</text>
      {#each [0.6, 1, 0.75, 0.9] as h, j (j)}
        <rect
          class="acc grow"
          x={46 + i * 96 + j * 14}
          y="42"
          width="9"
          height="76"
          rx="3"
          style:scale="1 {h * level}"
        />
      {/each}
    {/each}
  {:else if demo.scene === "wave"}
    {#each WAVES[text] ?? WAVES.even as h, i (i)}
      <rect
        class="acc middle"
        x={42 + i * 13.3}
        y="14"
        width="8"
        height="108"
        rx="4"
        style:scale="1 {h / 108}"
      />
    {/each}
  {:else if demo.scene === "flash"}
    {@render photo(40, 14, 160, 108)}
    <path d="M112 54l22 14-22 14z" fill="#ffffff" />
    {#if on}
      <rect
        class="stroke blink"
        x="42"
        y="16"
        width="156"
        height="104"
        rx="4"
      />
    {/if}
  {:else if demo.scene === "cue"}
    <rect class="card" x="58" y="46" width="44" height="44" rx="8" />
    <path class="ink solid" d="M74 58l14 10-14 10z" />
    {#if on}
      {#each [0, 1, 2] as i (i)}
        <path
          class="stroke ripple"
          style:animation-delay="{i * 0.18}s"
          d="M{124 + i * 18} {54 - i * 9}a{20 + i * 10} {20 +
            i * 10} 0 0 1 0 {28 + i * 18}"
        />
      {/each}
    {/if}
  {:else if demo.scene === "declutter"}
    {@render photo(40, 12, 160, 112)}
    <g class="fade" style:opacity={on ? 0 : 1}>
      <rect class="card" x="40" y="12" width="160" height="14" />
      <rect class="card" x="160" y="26" width="40" height="62" />
      <rect class="card" x="40" y="88" width="160" height="36" />
      {#each [0, 1, 2, 3, 4] as i (i)}
        {@render photo(46 + i * 30, 94, 26, 16, i % 2 === 1)}
        <rect
          class="dim"
          x="166"
          y={34 + i * 10}
          width="26"
          height="4"
          rx="2"
        />
      {/each}
      <rect class="acc" x="46" y="116" width="80" height="3" rx="1.5" />
    </g>
  {:else if demo.scene === "tabs"}
    <rect class="card" x="50" y="14" width="140" height="108" rx="7" />
    <path class="line" d="M96 14v108" />
    <rect
      class="acc slide"
      style:translate="0 {value * 22}px"
      x="57"
      y="26"
      width="32"
      height="14"
      rx="4"
      opacity="0.4"
    />
    {#each [0, 1, 2, 3] as i (i)}
      <rect class="ink" x="62" y={31 + i * 22} width="22" height="4" rx="2" />
      <rect
        class="dim"
        x="106"
        y={30 + i * 22}
        width={[70, 56, 64, 48][i]}
        height="6"
        rx="3"
      />
    {/each}
  {:else if demo.scene === "sections"}
    <rect class="card" x="66" y="14" width="108" height="108" rx="7" />
    {#each [0, 1, 2] as i (i)}
      <rect class="dim" x="76" y={24 + i * 24} width="88" height="16" rx="4" />
    {/each}
    <g
      class="slide"
      style:translate="{on ? 14 : 0}px 0"
      style:opacity={on ? 0 : 1}
    >
      <rect x="76" y="96" width="88" height="16" rx="4" fill="#ef4444" />
      <path d="M88 100l5 8h-10z" fill="#ffffff" />
    </g>
  {:else if demo.scene === "profiles"}
    {@const picking = text === "first" || text === "last"}
    {#each [{ x: 78, color: "#a855f7" }, { x: 162, color: "#38b6f5" }] as profile, i (profile.x)}
      {@const chosen = !picking || (text === "last") === (i === 1)}
      <g class="fade" style:opacity={chosen ? 1 : 0.3}>
        <circle cx={profile.x} cy="46" r="24" fill={profile.color} />
        <circle cx={profile.x} cy="40" r="7" fill="#ffffff" />
        <path d="M{profile.x - 13} 60a13 11 0 0 1 26 0z" fill="#ffffff" />
      </g>
      {#if picking}
        <path
          class="acc pop"
          style:scale={chosen ? 1 : 0.2}
          style:opacity={chosen ? 1 : 0}
          d="M{profile.x} 86l8 8-8 8-8-8z"
        />
      {:else}
        <g class="fade" style:opacity={text === "separate" ? 1 : 0}>
          {@render photo(profile.x - 25, 84, 50, 34, i === 1)}
        </g>
      {/if}
    {/each}
    {#if !picking}
      <g class="fade" style:opacity={text === "shared" ? 1 : 0}>
        <path class="line" d="M78 74l28 14M162 74l-28 14" />
        {@render photo(95, 84, 50, 34)}
      </g>
    {/if}
  {:else if demo.scene === "reset"}
    {#each [58, -44, 36] as offset, i (i)}
      <rect
        class="dim"
        x="50"
        y={34 + i * 30}
        width="140"
        height="5"
        rx="2.5"
      />
      <path
        class="acc slide"
        style:translate="{on ? 0 : offset}px 0"
        d="M120 {28.5 + i * 30}l8 8-8 8-8-8z"
      />
    {/each}
  {:else if demo.scene === "inherit"}
    <path
      d="M46 48h19v19H46zM68 48h19v19H68zM46 70h19v19H46zM68 70h19v19H68z"
      fill="#38a8f5"
    />
    <path
      class="stroke fade"
      style:opacity={on ? 1 : 0.15}
      d="M104 68h30M124 58l11 10-11 10"
    />
    <path
      class="acc fade"
      style:opacity={on ? 1 : 0.3}
      d="M174 46l23 23-23 23-23-23z"
    />
  {:else if demo.scene === "pulse"}
    <rect class="card" x="40" y="18" width="160" height="100" rx="8" />
    <path class="line" d="M40 68h160" opacity="0.4" />
    {#key frame}
      <path
        class="stroke trace"
        pathLength="1"
        d="M50 68h28l8-20 14 44 14-56 12 44 8-12h56"
      />
    {/key}
  {/if}
</svg>

<style>
  .demo {
    display: block;
    width: 100%;
    height: auto;
  }

  .acc {
    fill: var(--demo-accent);
  }

  .ink {
    fill: var(--text-muted);
  }

  .dim {
    fill: color-mix(in srgb, var(--text-primary) 14%, transparent);
  }

  .card,
  .other {
    fill: var(--bg-elevated);
    stroke: var(--border-subtle, var(--bg-border));
  }

  .other {
    fill: var(--text-dim);
  }

  .line {
    fill: none;
    stroke: var(--text-dim);
  }

  .stroke {
    fill: none;
    stroke: var(--demo-accent);
    stroke-width: 4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .stroke.ink {
    stroke: var(--text-muted);
  }

  .cursor {
    fill: #ffffff;
    stroke: #000000;
    stroke-linejoin: round;
  }

  .label {
    fill: var(--text-primary);
    font-family: var(--font-family);
    font-size: 12px;
    font-weight: 600;
    text-anchor: middle;
  }

  .label[fill] {
    fill: #ffffff;
  }

  .label.big {
    font-size: 18px;
  }

  .label.start {
    text-anchor: start;
    font-size: 11px;
    font-weight: 500;
  }

  .fills rect {
    transition: fill 0.5s ease;
  }

  .fade {
    transition:
      opacity 0.5s ease,
      filter 0.5s ease;
  }

  .late {
    transition-delay: 0.35s;
  }

  .move {
    transition: width 0.8s cubic-bezier(0.3, 0.8, 0.3, 1);
  }

  .slide,
  .pop {
    transition:
      translate 0.6s cubic-bezier(0.3, 0.9, 0.3, 1),
      scale 0.6s cubic-bezier(0.3, 0.9, 0.3, 1),
      rotate 0.8s ease,
      opacity 0.45s ease;
  }

  .pop {
    transform-box: fill-box;
    transform-origin: center;
  }

  .grow {
    transform-box: fill-box;
    transform-origin: bottom;
    transition: scale 0.7s cubic-bezier(0.3, 0.9, 0.3, 1);
  }

  .play {
    animation: demoPlay 1.8s linear both;
  }

  .run {
    animation: demoRun 1.5s linear infinite;
  }

  .hop {
    animation: demoHop 0.6s cubic-bezier(0.3, 0.9, 0.3, 1) 0.5s both;
  }

  .bar {
    transform-box: fill-box;
    transform-origin: center;
    animation: demoBar 0.7s ease-in-out infinite alternate;
  }

  .bar.quiet {
    animation: none;
    scale: 1 0.2;
    opacity: 0.35;
  }

  .enter-slide {
    animation: demoEnterSlide 0.55s cubic-bezier(0.3, 0.9, 0.3, 1) 0.4s both;
  }

  .enter-fade {
    animation: demoEnterFade 0.55s ease both;
  }

  .size {
    transition:
      y 0.5s cubic-bezier(0.3, 0.9, 0.3, 1),
      x 0.5s cubic-bezier(0.3, 0.9, 0.3, 1),
      width 0.5s cubic-bezier(0.3, 0.9, 0.3, 1),
      height 0.5s cubic-bezier(0.3, 0.9, 0.3, 1);
  }

  .type {
    transition:
      letter-spacing 0.5s ease,
      translate 0.5s ease;
  }

  .middle {
    transform-box: fill-box;
    transform-origin: center;
    transition: scale 0.7s cubic-bezier(0.3, 0.9, 0.3, 1);
  }

  .cap {
    stroke-width: 2.5;
    stroke-dasharray: 6 6;
  }

  .tour {
    stroke-width: 3;
    animation: demoTour 2.2s steps(1) both;
  }

  .bob {
    animation: demoBob 0.6s cubic-bezier(0.4, 0, 0.4, 1) infinite alternate;
  }

  .bob.quiet {
    animation: none;
  }

  .press {
    animation: demoPress 2.4s ease both;
  }

  .drag {
    animation: demoHop 1.2s cubic-bezier(0.4, 0, 0.3, 1) 0.4s both;
  }

  .blink {
    animation: demoBlink 0.9s ease 2 both;
  }

  .ripple {
    animation: demoEnterFade 0.7s ease both;
  }

  .trace {
    stroke-width: 3;
    stroke-dasharray: 1;
    animation: demoTrace 1.9s ease-in-out both;
  }

  @keyframes demoTour {
    33% {
      translate: 58px;
    }
    66%,
    100% {
      translate: 116px;
    }
  }

  @keyframes demoBob {
    from {
      translate: 0 22px;
    }
    to {
      translate: 0 -22px;
    }
  }

  @keyframes demoPress {
    0%,
    30%,
    100% {
      opacity: 0;
    }
    10% {
      opacity: 1;
    }
  }

  @keyframes demoBlink {
    0% {
      opacity: 0;
    }
    30% {
      opacity: 1;
    }
    100% {
      opacity: 0.25;
    }
  }

  @keyframes demoTrace {
    from {
      stroke-dashoffset: 1;
    }
    to {
      stroke-dashoffset: 0;
    }
  }

  .still * {
    animation-delay: 0s !important;
  }

  @keyframes demoPlay {
    from {
      width: var(--from);
    }
    to {
      width: var(--to);
    }
  }

  @keyframes demoRun {
    to {
      translate: 140px;
    }
  }

  @keyframes demoHop {
    to {
      translate: var(--to);
    }
  }

  @keyframes demoBar {
    from {
      scale: 1 0.25;
    }
    to {
      scale: 1 1;
    }
  }

  @keyframes demoEnterSlide {
    from {
      translate: 140px;
    }
  }

  @keyframes demoEnterFade {
    from {
      opacity: 0;
    }
  }
</style>
