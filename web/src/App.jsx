import { Fragment, useCallback, useEffect, useRef, useState } from 'react'
import siteCopy from './content/site-copy.json'
import iconSvg from '../../assets/branding/icon.svg'
import iconPng from '../../img/icon-256.png'
import badgeWindows from '../../img/badge-windows.svg'
import badgeMacos from '../../img/badge-macos.svg'
import badgeLinux from '../../img/badge-linux.svg'
import badgeLicense from '../../img/badge-license.svg'
import badgeRust from '../../img/badge-rust.svg'
import badgeQq from '../../img/badge-qq.svg'
import Demo from './demo/DemoApp'
import { useI18n } from './i18n.jsx'

const REPO = 'https://github.com/SaltGardenia/OpenLiterature'
const RELEASE_DOWNLOAD = `${REPO}/releases/latest/download`
const MAC_ARM64 = 'OpenLiterature-macos-arm64.dmg'
const MAC_X64 = 'OpenLiterature-macos-x64.dmg'

const downloadBadges = [
  {
    id: 'windows',
    src: badgeWindows,
    alt: 'Download for Windows',
    file: 'OpenLiterature-windows-x64-setup.exe',
  },
  {
    id: 'macos',
    src: badgeMacos,
    alt: 'Download for macOS',
    file: MAC_ARM64,
  },
  {
    id: 'linux',
    src: badgeLinux,
    alt: 'Download for Linux',
    file: 'OpenLiterature-linux-x64.deb',
  },
]

function pickMacDownloadFile() {
  try {
    const canvas = document.createElement('canvas')
    const gl = canvas.getContext('webgl')
    const info = gl?.getExtension('WEBGL_debug_renderer_info')
    const renderer = info
      ? String(gl.getParameter(info.UNMASKED_RENDERER_WEBGL))
      : ''
    if (/intel/i.test(renderer) && !/apple/i.test(renderer)) return MAC_X64
  } catch {
    // Privacy modes can hide WebGL details; Apple Silicon is the safer default.
  }
  return MAC_ARM64
}

function downloadHref(badge, macFile) {
  return `${RELEASE_DOWNLOAD}/${badge.id === 'macos' ? macFile : badge.file}`
}

const metaBadges = [
  {
    src: badgeLicense,
    alt: 'License: Apache-2.0',
    href: `${REPO}/blob/dev/LICENSE`,
  },
  { src: badgeRust, alt: 'Built with Rust 2024' },
  { src: badgeQq, alt: 'QQ Group: 1067469631' },
]

function parseScenes(raw) {
  const lines = raw.replace(/\r\n/g, '\n').split('\n')
  const sections = []
  let intro = ''
  let started = false
  let current = null

  for (const line of lines) {
    if (!started) {
      if (line.startsWith('### ')) {
        intro = line.slice(4).trim()
        started = true
      }
      continue
    }

    if (line.startsWith('### ')) {
      current = { title: line.slice(4).trim(), items: [] }
      sections.push(current)
      continue
    }

    if (current && line.startsWith('- ')) {
      current.items.push(line.slice(2).trim())
    }
  }

  return { intro, sections }
}

const docs = {
  zh: parseScenes(siteCopy.zh),
  en: parseScenes(siteCopy.en),
}

function parseTagline(raw) {
  const lines = raw.replace(/\r\n/g, '\n').split('\n')
  const tagline = []

  for (const line of lines) {
    if (line.startsWith('### ')) break

    const match = line.match(/^>\s?(.*)$/)
    if (match && match[1].trim()) {
      tagline.push(match[1].trim())
    }
  }

  return tagline
}

const taglines = {
  zh: parseTagline(siteCopy.zh),
  en: parseTagline(siteCopy.en),
}

function InlineText({ text }) {
  return text.split(/(`[^`]+`)/g).map((part, index) => {
    if (part.startsWith('`') && part.endsWith('`')) {
      return <code key={index}>{part.slice(1, -1)}</code>
    }
    return <Fragment key={index}>{part}</Fragment>
  })
}

function sceneNumber(index) {
  return String(index + 1).padStart(2, '0')
}

function sceneTitle(title) {
  return title.replace(/^\d+[、.]\s*/, '')
}

function LanguageSwitch() {
  const { lang, setLang, t } = useI18n()

  return (
    <div className="lang-switch" role="group" aria-label={t('语言', 'Language')}>
      <button
        type="button"
        className={lang === 'zh' ? 'active' : ''}
        aria-pressed={lang === 'zh'}
        onClick={() => setLang('zh')}
      >
        中文
      </button>
      <button
        type="button"
        className={lang === 'en' ? 'active' : ''}
        aria-pressed={lang === 'en'}
        onClick={() => setLang('en')}
      >
        EN
      </button>
    </div>
  )
}

function SiteHeader() {
  const { t } = useI18n()

  return (
    <header className="topbar">
      <div className="topbar-inner">
        <a className="brand" href="#top" aria-label={t('OpenLiterature 首页', 'OpenLiterature home')}>
          <img className="brand-icon" src={iconSvg} alt="" width="30" height="30" />
          <span className="brand-name">OpenLiterature</span>
        </a>

        <nav className="topnav" aria-label={t('主导航', 'Main navigation')}>
          <LanguageSwitch />
          <a className="topnav-external" href={REPO} target="_blank" rel="noreferrer">
            GitHub
            <svg viewBox="0 0 12 12" aria-hidden="true">
              <path d="M3 9 9 3M4 3h5v5" />
            </svg>
          </a>
        </nav>
      </div>
    </header>
  )
}

function Hero({ onDownload, macFile }) {
  const { lang, t } = useI18n()
  const tagline = taglines[lang]

  return (
    <section className="hero" id="top">
      <img
        className="hero-icon"
        src={iconPng}
        alt={t('OpenLiterature 图标', 'OpenLiterature icon')}
        width="88"
        height="88"
      />
      <h1>OpenLiterature</h1>

      <div className="badge-row hero-downloads">
        {downloadBadges.map((badge) => (
          <a key={badge.id} href={downloadHref(badge, macFile)} onClick={onDownload}>
            <img src={badge.src} alt={badge.alt} height="28" />
          </a>
        ))}
      </div>

      <div className="badge-row hero-meta">
        {metaBadges.map((badge) =>
          badge.href ? (
            <a key={badge.alt} href={badge.href} target="_blank" rel="noreferrer">
              <img src={badge.src} alt={badge.alt} height="28" />
            </a>
          ) : (
            <img key={badge.alt} src={badge.src} alt={badge.alt} height="28" />
          ),
        )}
      </div>

      {tagline.length > 0 && (
        <p className="hero-tagline">
          {tagline.map((line, index) => (
            <span className="hero-tagline-line" key={line}>
              {line}
              {lang === 'en' && index < tagline.length - 1 ? ' ' : null}
            </span>
          ))}
        </p>
      )}
    </section>
  )
}

function SceneIndex({ mobile = false }) {
  const { lang, t } = useI18n()
  const { sections } = docs[lang]

  return (
    <nav
      className={mobile ? 'scene-index-mobile' : 'scene-index'}
      aria-label={t('场景目录', 'Scene index')}
    >
      <p className="index-label">{t('场景', 'Scenes')}</p>
      <ol>
        {sections.map((section, index) => (
          <li key={section.title}>
            <a href={`#scene-${index + 1}`}>
              <span className="index-number">{sceneNumber(index)}</span>
              <span className="index-title">{sceneTitle(section.title)}</span>
            </a>
          </li>
        ))}
      </ol>
    </nav>
  )
}

function Scenes() {
  const { lang, t } = useI18n()
  const { intro, sections } = docs[lang]

  return (
    <section className="scenes" id="scenes">
      <div className="scenes-inner">
        <h2 className="scenes-intro">{intro}</h2>

        <details className="scene-disclosure">
          <summary>{t('场景目录', 'Scene index')}</summary>
          <SceneIndex mobile />
        </details>

        <div className="scenes-layout">
          <aside className="scene-aside">
            <SceneIndex />
          </aside>

          <div className="scene-list">
            {sections.map((section, index) => (
              <article
                className="scene"
                id={`scene-${index + 1}`}
                key={section.title}
              >
                <h3>
                  <span className="scene-number">{sceneNumber(index)}</span>
                  <span>{sceneTitle(section.title)}</span>
                </h3>
                <ul>
                  {section.items.map((item) => (
                    <li key={item}>
                      <InlineText text={item} />
                    </li>
                  ))}
                </ul>
              </article>
            ))}
          </div>
        </div>
      </div>
    </section>
  )
}

function Download({ onDownload, macFile }) {
  const { t } = useI18n()

  return (
    <section className="download" id="download">
      <div className="download-inner">
        <h2>{t('下载', 'Download')}</h2>

        <div className="badge-row download-badges">
          {downloadBadges.map((badge) => (
            <a key={badge.id} href={downloadHref(badge, macFile)} onClick={onDownload}>
              <img src={badge.src} alt={badge.alt} height="28" />
            </a>
          ))}
        </div>

        <div className="badge-row download-meta">
          {metaBadges.map((badge) =>
            badge.href ? (
              <a key={badge.alt} href={badge.href} target="_blank" rel="noreferrer">
                <img src={badge.src} alt={badge.alt} height="28" />
              </a>
            ) : (
              <img key={badge.alt} src={badge.src} alt={badge.alt} height="28" />
            ),
          )}
        </div>
      </div>
    </section>
  )
}

function Footer() {
  const { t } = useI18n()

  return (
    <footer className="footer">
      <div className="footer-inner">
        <a className="footer-brand" href="#top">
          <img src={iconSvg} alt="" width="22" height="22" />
          <span>OpenLiterature</span>
        </a>
        <div className="footer-links">
          <a href={REPO} target="_blank" rel="noreferrer">
            GitHub
          </a>
          <a href={`${REPO}/blob/dev/LICENSE`} target="_blank" rel="noreferrer">
            Apache-2.0
          </a>
          <a href="#top">{t('回到顶部', 'Back to top')}</a>
        </div>
      </div>
    </footer>
  )
}

function StarPrompt({ open, onClose }) {
  const { t } = useI18n()
  const primaryRef = useRef(null)

  useEffect(() => {
    if (!open) return undefined
    const previous = document.activeElement
    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    primaryRef.current?.focus()

    function onKeyDown(event) {
      if (event.key === 'Escape') onClose()
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      document.body.style.overflow = previousOverflow
      window.removeEventListener('keydown', onKeyDown)
      if (previous instanceof HTMLElement) previous.focus()
    }
  }, [open, onClose])

  if (!open) return null

  return (
    <div
      className="star-prompt-backdrop"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose()
      }}
    >
      <div
        className="star-prompt"
        role="dialog"
        aria-modal="true"
        aria-labelledby="star-prompt-title"
      >
        <button
          type="button"
          className="star-prompt-close"
          aria-label={t('关闭', 'Close')}
          onClick={onClose}
        >
          ×
        </button>
        <span className="star-prompt-mark" aria-hidden="true">
          ★
        </span>
        <h2 id="star-prompt-title">
          {t('给 OpenLiterature 点个 Star？', 'Star OpenLiterature on GitHub?')}
        </h2>
        <p>
          {t(
            '下载已开始。OpenLiterature 完全开源，如果它对你的研究有帮助，欢迎到 GitHub 为我们点一个 Star，让更多研究者发现它。',
            'Your download has started. OpenLiterature is fully open source — if it helps your research, a star on GitHub helps more people find it.',
          )}
        </p>
        <div className="star-prompt-actions">
          <a
            ref={primaryRef}
            className="star-prompt-primary"
            href={REPO}
            target="_blank"
            rel="noreferrer"
          >
            <span aria-hidden="true">★</span>
            {t('去 GitHub 点 Star', 'Star on GitHub')}
          </a>
          <button type="button" className="star-prompt-secondary" onClick={onClose}>
            {t('下次再说', 'Not now')}
          </button>
        </div>
        <span className="star-prompt-repo">SaltGardenia / OpenLiterature</span>
      </div>
    </div>
  )
}

export default function App() {
  const { t } = useI18n()
  const [macFile] = useState(pickMacDownloadFile)
  const [starPromptOpen, setStarPromptOpen] = useState(false)
  const starTimer = useRef(null)
  const closeStarPrompt = useCallback(() => setStarPromptOpen(false), [])

  useEffect(
    () => () => {
      if (starTimer.current) clearTimeout(starTimer.current)
    },
    [],
  )

  const startDownload = useCallback(() => {
    if (starTimer.current) clearTimeout(starTimer.current)
    starTimer.current = setTimeout(() => setStarPromptOpen(true), 900)
  }, [])

  return (
    <div className="site">
      <a className="skip-link" href="#scenes">
        {t('跳到场景', 'Skip to scenes')}
      </a>
      <SiteHeader />
      <main>
        <Hero onDownload={startDownload} macFile={macFile} />
        <Demo />
        <Scenes />
        <Download onDownload={startDownload} macFile={macFile} />
      </main>
      <Footer />
      <StarPrompt open={starPromptOpen} onClose={closeStarPrompt} />
    </div>
  )
}
