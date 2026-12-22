import { Fragment } from 'react'
import readme from '../../README.md?raw'
import iconSvg from '../../assets/branding/icon.svg'
import iconPng from '../../img/icon-256.png'
import shotMain from '../../img/1.png'
import shotGraph from '../../img/2.1.png'
import shotPaper from '../../img/2.2.png'
import shotTemplates from '../../img/2.3.png'
import shotPrompts from '../../img/2.4.png'
import shotMemory from '../../img/3.png'
import shotDisk from '../../img/4.png'
import badgeWindows from '../../img/badge-windows.svg'
import badgeMacos from '../../img/badge-macos.svg'
import badgeLinux from '../../img/badge-linux.svg'
import badgeLicense from '../../img/badge-license.svg'
import badgeRust from '../../img/badge-rust.svg'

const REPO = 'https://github.com/SaltGardenia/OpenLiterature'
const LATEST = `${REPO}/releases/latest`

const downloadBadges = [
  { src: badgeWindows, alt: 'Download for Windows' },
  { src: badgeMacos, alt: 'Download for macOS' },
  { src: badgeLinux, alt: 'Download for Linux' },
]

const metaBadges = [
  {
    src: badgeLicense,
    alt: 'License: Apache-2.0',
    href: `${REPO}/blob/dev/LICENSE`,
  },
  { src: badgeRust, alt: 'Built with Rust 2024' },
]

const shots = [
  {
    src: shotMain,
    alt: 'OpenLiterature 主界面',
    width: 2240,
    height: 1260,
    layout: 'full',
  },
  {
    src: shotGraph,
    alt: '关系图',
    width: 2240,
    height: 1260,
  },
  {
    src: shotPaper,
    alt: '论文条目页',
    width: 2240,
    height: 1260,
  },
  {
    src: shotTemplates,
    alt: '模板管理',
    width: 2240,
    height: 1260,
  },
  {
    src: shotPrompts,
    alt: '提示词卡片',
    width: 2240,
    height: 1260,
  },
  {
    src: shotMemory,
    alt: 'OpenLiterature 与 Zotero 内存占用对比',
    width: 3173,
    height: 1055,
    layout: 'chart',
  },
  {
    src: shotDisk,
    alt: 'OpenLiterature 与 Zotero 磁盘占用对比',
    width: 2380,
    height: 978,
    layout: 'chart',
  },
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
        const title = line.slice(4).trim()
        if (title.startsWith('很难想象')) {
          intro = title
          started = true
        }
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

const { intro, sections } = parseScenes(readme)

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
  return title.replace(/^\d+、/, '')
}

function SiteHeader() {
  return (
    <header className="topbar">
      <div className="topbar-inner">
        <a className="brand" href="#top" aria-label="OpenLiterature 首页">
          <img className="brand-icon" src={iconSvg} alt="" width="30" height="30" />
          <span className="brand-name">OpenLiterature</span>
        </a>

        <nav className="topnav" aria-label="主导航">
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

function Hero() {
  return (
    <section className="hero" id="top">
      <img
        className="hero-icon"
        src={iconPng}
        alt="OpenLiterature 图标"
        width="88"
        height="88"
      />
      <h1>OpenLiterature</h1>

      <div className="badge-row hero-downloads">
        {downloadBadges.map((badge) => (
          <a key={badge.alt} href={LATEST} target="_blank" rel="noreferrer">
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
    </section>
  )
}

function Screenshot({ shot }) {
  return (
    <figure className={`shot shot-${shot.layout || 'grid'}`}>
      <div className="shot-frame">
        <img
          src={shot.src}
          alt={shot.alt}
          width={shot.width}
          height={shot.height}
          loading={shot.layout === 'full' ? 'eager' : 'lazy'}
          decoding="async"
        />
      </div>
      <figcaption>
        <span className="shot-mark" aria-hidden="true" />
        {shot.alt}
      </figcaption>
    </figure>
  )
}

function Gallery() {
  const main = shots[0]
  const grid = shots.slice(1, 5)
  const charts = shots.slice(5)

  return (
    <section className="gallery" id="screens" aria-label="界面截图">
      <div className="gallery-inner">
        <Screenshot shot={main} />
        <div className="shot-grid">
          {grid.map((shot) => (
            <Screenshot key={shot.src} shot={shot} />
          ))}
        </div>
        <div className="chart-stack">
          {charts.map((shot) => (
            <Screenshot key={shot.src} shot={shot} />
          ))}
        </div>
      </div>
    </section>
  )
}

function SceneIndex({ mobile = false }) {
  return (
    <nav className={mobile ? 'scene-index-mobile' : 'scene-index'} aria-label="场景目录">
      <p className="index-label">场景</p>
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
  return (
    <section className="scenes" id="scenes">
      <div className="scenes-inner">
        <h2 className="scenes-intro">{intro}</h2>

        <details className="scene-disclosure">
          <summary>场景目录</summary>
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

function Download() {
  return (
    <section className="download" id="download">
      <div className="download-inner">
        <h2>下载</h2>

        <div className="badge-row download-badges">
          {downloadBadges.map((badge) => (
            <a key={badge.alt} href={LATEST} target="_blank" rel="noreferrer">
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
          <a href="#top">回到顶部</a>
        </div>
      </div>
    </footer>
  )
}

export default function App() {
  return (
    <div className="site">
      <a className="skip-link" href="#scenes">
        跳到场景
      </a>
      <SiteHeader />
      <main>
        <Hero />
        <Gallery />
        <Scenes />
        <Download />
      </main>
      <Footer />
    </div>
  )
}
