import { createContext, useContext, type ReactNode } from "react";
import { en, type MessageKey } from "./en";
import { tr } from "./tr";
import type { Language } from "../ipc/types";

export type { MessageKey } from "./en";
export type Vars = Record<string, string | number>;
export type TFunction = (key: MessageKey, vars?: Vars) => string;

const DICTS: Record<Language, Record<MessageKey, string>> = { en, tr };
const LOCALES: Record<Language, string> = { en: "en-US", tr: "tr-TR" };

export function translate(lang: Language, key: MessageKey, vars?: Vars): string {
  const text = DICTS[lang][key] ?? en[key] ?? key;
  if (!vars) return text;
  return text.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

interface I18n {
  lang: Language;
  locale: string;
  t: TFunction;
}

const I18nContext = createContext<I18n>({
  lang: "en",
  locale: LOCALES.en,
  t: (key, vars) => translate("en", key, vars),
});

export function I18nProvider({ lang, children }: { lang: Language; children: ReactNode }) {
  const value: I18n = { lang, locale: LOCALES[lang], t: (key, vars) => translate(lang, key, vars) };
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18n {
  return useContext(I18nContext);
}
