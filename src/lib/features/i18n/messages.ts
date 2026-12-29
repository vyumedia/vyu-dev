import { DEFAULT_LOCALE, type LocaleCode } from "./locales";

export type MessageDict = Record<string, string>;

// Every namespace is a folder of one JSON file per locale. Keeping namespaces
// separate makes translation diffs reviewable and lets features own their copy.
// English is bundled eagerly as the immediate fallback; other locales are
// fetched on demand as per-namespace chunks.
const englishModules = import.meta.glob<{ default: MessageDict }>(
  "./messages/*/en.json",
  { eager: true },
);

const localeModules = import.meta.glob<{ default: MessageDict }>([
  "./messages/*/*.json",
  "!./messages/*/en.json",
]);

function buildEnglish(): MessageDict {
  const result: MessageDict = {};

  for (const [path, module] of Object.entries(englishModules)) {
    const match = path.match(/^\.\/messages\/([^/]+)\/en\.json$/);
    if (!match) continue;
    const namespace = match[1];
    const values = module.default ?? {};
    for (const [key, value] of Object.entries(values)) {
      result[`${namespace}.${key}`] = value;
    }
  }

  return result;
}

export const messages: Partial<Record<LocaleCode, MessageDict>> = {
  [DEFAULT_LOCALE]: buildEnglish(),
};

const loaded = new Set<LocaleCode>([DEFAULT_LOCALE]);
const inFlight = new Map<LocaleCode, Promise<void>>();

export function loadLocale(code: LocaleCode): Promise<void> {
  if (loaded.has(code)) return Promise.resolve();
  const pending = inFlight.get(code);
  if (pending) return pending;

  const entries: Array<[string, () => Promise<{ default: MessageDict }>]> = [];
  for (const [path, load] of Object.entries(localeModules)) {
    const match = path.match(/^\.\/messages\/([^/]+)\/([^/]+)\.json$/);
    if (!match || match[2] !== code) continue;
    entries.push([match[1], load]);
  }

  if (entries.length === 0) {
    loaded.add(code);
    return Promise.resolve();
  }

  const dict: MessageDict = {};
  const task = Promise.all(
    entries.map(async ([namespace, load]) => {
      const module = await load();
      for (const [key, value] of Object.entries(module.default ?? {})) {
        dict[`${namespace}.${key}`] = value;
      }
    }),
  )
    .then(() => {
      messages[code] = dict;
      loaded.add(code);
    })
    .finally(() => {
      inFlight.delete(code);
    });

  inFlight.set(code, task);
  return task;
}
