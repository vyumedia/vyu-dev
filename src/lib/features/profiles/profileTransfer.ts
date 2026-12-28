import { open, save } from "@tauri-apps/plugin-dialog";
import { readFile } from "@tauri-apps/plugin-fs";
import {
  invokeWriteFileAtomic,
  allowMediaPathSafe,
} from "$lib/features/media/api";
import { stringToBase64 } from "$lib/shared/base64";
import {
  PROFILE_ICONS,
  sanitizeProfileSettings,
  type ProfileIcon,
  type ProfileRecord,
} from "$lib/services/storage";
import { locale } from "$lib/features/i18n/locale.svelte";

const PROFILE_FILE_FORMAT = "vyu-profile";
const PROFILE_FILE_VERSION = 1;
const MAX_PROFILE_FILE_BYTES = 2 * 1024 * 1024;
const NETWORK_OR_REMOTE_RE = /^(?:[\\/]{2}|[a-z][a-z0-9+.-]+:)/i;
const JSON_PATH_SETTING_KEYS = new Set([
  "vyu-queue",
  "vyu-recent-files",
  "vyu-favorites",
  "vyu-collections",
  "vyu-collection-covers",
]);
// These belong to the device, never to an imported profile.
const DEVICE_ONLY_KEYS = new Set([
  "vyu-system-vlc-path",
  "vyu-system-spotify-path",
  "vyu-system-paint-path",
  "vyu-export-custom-apps",
]);

export interface ProfileFile {
  format: typeof PROFILE_FILE_FORMAT;
  version: typeof PROFILE_FILE_VERSION;
  name: string;
  color: string;
  icon: ProfileIcon;
  exportedAt: string;
  settings: Record<string, string>;
}

function isRemotePathValue(value: unknown): boolean {
  if (typeof value !== "string") return false;
  const path = value.trim();
  return path.length > 0 && NETWORK_OR_REMOTE_RE.test(path);
}

function stripRemotePaths(value: unknown): unknown {
  if (typeof value === "string") {
    return isRemotePathValue(value) ? undefined : value;
  }
  if (Array.isArray(value)) {
    const next: unknown[] = [];
    for (const item of value) {
      const cleaned = stripRemotePaths(item);
      if (cleaned !== undefined) next.push(cleaned);
    }
    return next;
  }
  if (value && typeof value === "object") {
    const next: Record<string, unknown> = {};
    for (const [key, item] of Object.entries(value)) {
      const cleaned = stripRemotePaths(item);
      if (cleaned !== undefined) next[key] = cleaned;
    }
    return next;
  }
  return value;
}

function sanitizeJsonPathSetting(value: string): string | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(value);
  } catch {
    return null;
  }
  const cleaned = stripRemotePaths(parsed);
  return cleaned === undefined ? null : JSON.stringify(cleaned);
}

export function sanitizeImportedProfileSettings(
  settings: Record<string, string>,
): Record<string, string> {
  const sanitized: Record<string, string> = {};
  for (const [key, value] of Object.entries(settings)) {
    if (DEVICE_ONLY_KEYS.has(key)) continue;
    if (JSON_PATH_SETTING_KEYS.has(key)) {
      const cleaned = sanitizeJsonPathSetting(value);
      if (cleaned !== null) sanitized[key] = cleaned;
      continue;
    }
    if (isRemotePathValue(value)) continue;
    sanitized[key] = value;
  }
  return sanitized;
}

function profileSlug(name: string): string {
  const slug = name
    .replace(/[^\w\- ]+/g, "")
    .trim()
    .replace(/\s+/g, "-")
    .toLowerCase();
  return slug || "profile";
}

function profileName(value: unknown, fallback: string): string {
  if (typeof value !== "string") return fallback;
  const trimmed = value.trim();
  return trimmed ? trimmed.slice(0, 32) : fallback;
}

function profileColor(value: unknown, fallback: string): string {
  return typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value)
    ? value
    : fallback;
}

function profileIcon(value: unknown): ProfileIcon {
  return typeof value === "string" &&
    PROFILE_ICONS.includes(value as ProfileIcon)
    ? (value as ProfileIcon)
    : "user";
}

export function parseProfileFile(text: string): ProfileFile {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error(locale.t("settings.profiles.file.invalidJson"));
  }

  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error(locale.t("settings.profiles.file.notVyu"));
  }

  const raw = parsed as Record<string, unknown>;
  if (
    raw.format !== PROFILE_FILE_FORMAT ||
    raw.version !== PROFILE_FILE_VERSION
  ) {
    throw new Error(locale.t("settings.profiles.file.unsupported"));
  }
  if (
    !raw.settings ||
    typeof raw.settings !== "object" ||
    Array.isArray(raw.settings)
  ) {
    throw new Error(locale.t("settings.profiles.file.missingSettings"));
  }

  return {
    format: PROFILE_FILE_FORMAT,
    version: PROFILE_FILE_VERSION,
    name: profileName(raw.name, locale.t("settings.profiles.file.defaultName")),
    color: profileColor(raw.color, "#a855f7"),
    icon: profileIcon(raw.icon),
    exportedAt:
      typeof raw.exportedAt === "string"
        ? raw.exportedAt
        : new Date().toISOString(),
    settings: sanitizeImportedProfileSettings(
      sanitizeProfileSettings(raw.settings),
    ),
  };
}

export async function importProfileFile(): Promise<ProfileFile | null> {
  const selected = await open({
    multiple: false,
    directory: false,
    filters: [
      { name: locale.t("settings.profiles.file.filter"), extensions: ["json"] },
    ],
  });
  if (!selected || Array.isArray(selected)) return null;

  await allowMediaPathSafe(selected);
  const bytes = await readFile(selected);
  if (bytes.byteLength > MAX_PROFILE_FILE_BYTES) {
    throw new Error(locale.t("settings.profiles.file.tooLarge"));
  }

  const text = new TextDecoder("utf-8").decode(bytes);
  return parseProfileFile(text);
}

export async function exportProfileFile(
  profile: ProfileRecord,
  settings: Record<string, string>,
): Promise<boolean> {
  const path = await save({
    defaultPath: `vyu-settings-${profileSlug(profile.name)}.json`,
    filters: [
      { name: locale.t("settings.profiles.file.filter"), extensions: ["json"] },
    ],
  });
  if (!path) return false;

  const payload: ProfileFile = {
    format: PROFILE_FILE_FORMAT,
    version: PROFILE_FILE_VERSION,
    name: profile.name,
    color: profile.color,
    icon: profile.icon,
    exportedAt: new Date().toISOString(),
    settings,
  };

  await invokeWriteFileAtomic(
    path,
    stringToBase64(`${JSON.stringify(payload, null, 2)}\n`),
  );
  return true;
}
