// Reuse the desktop application's translation catalogs so every language in
// the Settings dropdown behaves the same way in the online demo. Locale files
// are loaded on demand so the default Chinese/English demo stays lightweight.
const LOADERS = {
  'zh-TW': () => import('../../../locales/zh-TW.json').then((module) => module.default),
  ja: () => import('../../../locales/ja.json').then((module) => module.default),
  ko: () => import('../../../locales/ko.json').then((module) => module.default),
  fr: () => import('../../../locales/fr.json').then((module) => module.default),
  de: () => import('../../../locales/de.json').then((module) => module.default),
  es: () => import('../../../locales/es.json').then((module) => module.default),
  pt: () => import('../../../locales/pt.json').then((module) => module.default),
  ru: () => import('../../../locales/ru.json').then((module) => module.default),
}

const CATALOGS = new Map()

export async function loadCatalog(language) {
  if (language === 'zh' || language === 'en') return null
  if (CATALOGS.has(language)) return CATALOGS.get(language)
  const load = LOADERS[language]
  if (!load) return null
  const catalog = await load()
  CATALOGS.set(language, catalog)
  return catalog
}

export function translateDemo(language, zh, en) {
  if (language === 'zh') return zh
  if (language === 'en') return en
  return CATALOGS.get(language)?.[en] || en
}
