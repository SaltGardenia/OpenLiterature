import { createContext, useContext, useEffect, useMemo, useState } from 'react'

const STORAGE_KEY = 'openliterature-site-lang'
const LanguageContext = createContext(null)

function storedLanguage() {
  try {
    return window.localStorage.getItem(STORAGE_KEY) === 'en' ? 'en' : 'zh'
  } catch {
    return 'zh'
  }
}

export function LanguageProvider({ children }) {
  const [lang, setLang] = useState(storedLanguage)

  useEffect(() => {
    document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en'
    try {
      window.localStorage.setItem(STORAGE_KEY, lang)
    } catch {
      // Storage can be unavailable in private or embedded contexts.
    }
  }, [lang])

  const value = useMemo(
    () => ({
      lang,
      isEn: lang === 'en',
      setLang,
      t: (zh, en) => (lang === 'en' ? en : zh),
    }),
    [lang],
  )

  return <LanguageContext.Provider value={value}>{children}</LanguageContext.Provider>
}

export function useI18n() {
  return useContext(LanguageContext)
}
