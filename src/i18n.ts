/** App language. Texts live in src/lang, one file per language; en.ts is the source. */

import { useSettings } from "./api";
import { de } from "./lang/de";
import { en, type Messages } from "./lang/en";
import { ksh } from "./lang/ksh";
import { saar } from "./lang/saar";

/** Shown in the picker untranslated. Same codes as `i18n.rs`. */
export const LANGS = { en: "English", de: "Deutsch", ksh: "Kölsch", saar: "Saarlännisch" } as const;
export type Lang = keyof typeof LANGS;
const MESSAGES: Record<Lang, Messages> = { en, de, ksh, saar };

export type { Messages };

/** Texts of the chosen language. Repaints the component when the language changes. */
export function useT(): Messages {
  const [settings] = useSettings();
  return MESSAGES[settings?.uiLanguage as Lang] ?? en;
}
