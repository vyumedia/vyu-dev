// Locale state — reactive UI language, translation lookup and Intl helpers.
import { loadLanguage, saveLanguage } from "$lib/services/storage";
import {
  DEFAULT_LOCALE,
  LOCALES,
  isLanguagePreference,
  resolveLocale,
  type LanguagePreference,
  type LocaleCode,
} from "./locales";
import { loadLocale, messages, type MessageDict } from "./messages";

export type { LanguagePreference, LocaleCode };
export { LOCALES };

export type MessageParams = Record<string, string | number>;

function interpolate(template: string, params?: MessageParams): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    return value === undefined ? match : String(value);
  });
}

function createLocale() {
  const stored = loadLanguage();
  const initialPreference: LanguagePreference = isLanguagePreference(stored)
    ? stored
    : "system";
  const initialLocale = resolveLocale(initialPreference);
  let preference = $state<LanguagePreference>(initialPreference);
  let current = $state<LocaleCode>(initialLocale);
  // Bumped when a lazily loaded dictionary becomes available. Reading it in
  // dictionary() makes every t()/tp() call re-render after a locale loads.
  let revision = $state(0);
  const trackedLoads = new Map<LocaleCode, Promise<void>>();

  function ensureLocaleLoaded(code: LocaleCode): Promise<void> {
    if (code === DEFAULT_LOCALE || messages[code]) return Promise.resolve();
    const existing = trackedLoads.get(code);
    if (existing) return existing;

    const load = loadLocale(code)
      .then(() => {
        revision += 1;
      })
      .catch((error) => {
        console.error(`Failed to load locale "${code}":`, error);
      })
      .finally(() => {
        trackedLoads.delete(code);
      });
    trackedLoads.set(code, load);
    return load;
  }

  let ready: Promise<void> =
    initialLocale === DEFAULT_LOCALE
      ? Promise.resolve()
      : ensureLocaleLoaded(initialLocale);

  function dictionary(locale: LocaleCode): MessageDict {
    void revision;
    return messages[locale] ?? {};
  }

  function applyDocumentLang() {
    if (typeof document !== "undefined") {
      document.documentElement.lang = current;
    }
  }

  function lookup(key: string): string | undefined {
    const translated = dictionary(current)[key];
    if (translated !== undefined) return translated;
    return messages[DEFAULT_LOCALE]?.[key];
  }

  // Reads `current`, so any template calling t() re-renders on language change.
  function t(key: string, params?: MessageParams): string {
    return interpolate(lookup(key) ?? key, params);
  }

  // Plural-aware lookup. Keys use suffixes (_one, _few, _many, _other) and
  // fall back to _other, then the base key, then English.
  function tp(key: string, count: number, params?: MessageParams): string {
    const category = new Intl.PluralRules(current).select(count);
    const candidates = [`${key}_${category}`, `${key}_other`, key];
    let template: string | undefined;
    for (const candidate of candidates) {
      template = lookup(candidate);
      if (template !== undefined) break;
    }
    return interpolate(template ?? key, { count, ...params });
  }

  function setLocale(next: LanguagePreference) {
    preference = next;
    const resolved = resolveLocale(next);
    current = resolved;
    saveLanguage(next);
    applyDocumentLang();
    ready = ensureLocaleLoaded(resolved);
  }

  function init() {
    applyDocumentLang();
    if (current !== DEFAULT_LOCALE && !messages[current]) {
      ready = ensureLocaleLoaded(current);
    }
  }

  function formatNumber(
    value: number,
    options?: Intl.NumberFormatOptions,
  ): string {
    return new Intl.NumberFormat(current, options).format(value);
  }

  function formatDate(
    value: Date | number,
    options?: Intl.DateTimeFormatOptions,
  ): string {
    return new Intl.DateTimeFormat(current, options).format(value);
  }

  applyDocumentLang();

  return {
    get preference() {
      return preference;
    },
    get current() {
      return current;
    },
    get locale() {
      return LOCALES.find((entry) => entry.code === current) ?? LOCALES[0];
    },
    get ready() {
      return ready;
    },
    t,
    tp,
    setLocale,
    init,
    formatNumber,
    formatDate,
  };
}

export const locale = createLocale();
