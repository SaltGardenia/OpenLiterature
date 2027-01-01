import { Fragment, useCallback, useEffect, useRef, useState } from 'react'
import siteCopy from './content/site-copy.json'
import iconSvg from '../../assets/branding/icon.svg'
import badgeWindows from '../../img/badge-windows.svg'
import badgeMacos from '../../img/badge-macos.svg'
import badgeLinux from '../../img/badge-linux.svg'
import shotLibrary from '../../img/showcase-library.webp'
import shotItem from '../../img/showcase-item.webp'
import shotGraph from '../../img/showcase-graph.webp'
import shotCitation from '../../img/showcase-citation.webp'
import shotStats from '../../img/showcase-stats.webp'
import shotAgent from '../../img/showcase-agent.webp'
import shotPrompts from '../../img/showcase-prompts.webp'
import shotAutomations from '../../img/showcase-automations.webp'
import shotHome from '../../img/showcase-home.webp'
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
        src={iconSvg}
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

const showcaseMore = {
  zh: [
    '在线文献库：arXiv / Google Scholar / Hugging Face / Papers with Code / Scopus / Papers.cool',
    'BibTeX 导出与引用格式化',
    'Markdown 笔记模板与默认模板',
    '书签管理与内置浏览器',
    'LaTeX 论文工作区、Office 与图片查看',
    '全文翻译（椰子翻译 / 鸭译）',
    '模型、技能与 MCP 接入配置',
    '回收站、标签体系、快捷键与命令面板',
  ],
  en: [
    'Online sources: arXiv, Google Scholar, Hugging Face, Papers with Code, Scopus, Papers.cool',
    'BibTeX export and citation formatting',
    'Markdown note templates and a default template',
    'Bookmark manager and built-in browser',
    'LaTeX paper workspace, Office and image viewers',
    'Full-paper translation (Coco and Duck translators)',
    'Model, skill and MCP configuration',
    'Trash, tagging, shortcuts and the command palette',
  ],
}

const showcaseItems = {
  zh: [
    {
      index: '01',
      stage: '文献库',
      title: '文献库总览',
      lead: '每一篇文献，都在该在的位置。',
      body: '标题、作者、类型、年份、标签同屏可见；左侧一栏管着本地文献库、收藏、集合与回收站，批量整理与拖拽归类都在原地完成。',
      points: [
        '表格 / 论文两种视图',
        '收藏、集合、回收站',
        '标签与批量编辑',
        '导入 PDF、BibTeX 与文件夹',
      ],
      image: shotLibrary,
      alt: 'OpenLiterature 文献库总览界面',
    },
    {
      index: '02',
      stage: '条目',
      title: '条目页',
      lead: '一篇论文的全部内容，都在一个页面里。',
      body: '元数据、附件、摘要与笔记并列；Paper / Code / Project 直达原文、代码与主页，Markdown 笔记、PDF 与配图统一收在条目自己的文件夹里。',
      points: [
        '元数据编辑与一键抓取',
        '笔记 / PDF / 附件同目录',
        '复制引用与阅读模式',
        '全文翻译入口',
      ],
      image: shotItem,
      alt: 'OpenLiterature 文献条目页界面',
    },
    {
      index: '03',
      stage: '关联',
      title: '双链关系图',
      lead: '先看脉络，再读细节。',
      body: '节点是文献，连线来自笔记里的双向链接；节点大小对应连接数，颜色标出阅读状态，点一下即可回到原文。',
      points: [
        '笔记双链自动建图',
        '阅读状态着色',
        '拖拽、缩放与节点定位',
      ],
      image: shotGraph,
      alt: 'OpenLiterature 双链关系图界面',
    },
    {
      index: '04',
      stage: '引用',
      title: '引用关系图',
      lead: '一篇论文的来路与去向。',
      body: '以种子文献为起点，从 OpenAlex 同步参考文献与施引文献，按年份排布；被引次数、来源与摘要就地展开，整张网络可以导出。',
      points: [
        '参考文献 + 施引文献',
        '按年份或引用量着色',
        '一键导出 JSON',
        '双击直达原文',
      ],
      image: shotCitation,
      alt: 'OpenLiterature 引用关系图界面',
    },
    {
      index: '05',
      stage: '统计',
      title: '文献库统计',
      lead: '把书库当成一个可以衡量的数据集。',
      body: '资产覆盖、元数据完整度、阅读状态、年份与主题标签实时算出，资料完整度与缺口一眼可见，缺 DOI、缺摘要的条目会被直接点出来。',
      points: [
        '完整度评分',
        'PDF / 笔记 / 摘要 / DOI 覆盖',
        '年份与标签分布',
        '阅读状态分布',
      ],
      image: shotStats,
      alt: 'OpenLiterature 文献库统计界面',
    },
    {
      index: '06',
      stage: 'Agent',
      title: 'Agent 对话',
      lead: '一句话，把整条流水线跑完。',
      body: '文献库和 Agent 并排：检索、下载、导入、补元数据、写笔记，每一步都显示工具调用与结果，跑完的东西直接落进书库。',
      points: [
        '工具调用全程可见',
        '与文献库同屏',
        '模型与权限可选',
        '以标签页常驻',
      ],
      image: shotAgent,
      alt: 'OpenLiterature Agent 对话界面',
    },
    {
      index: '07',
      stage: '提示词',
      title: '提示词卡片',
      lead: '高频指令做成卡片，一键插入。',
      body: '精读、补元数据、梳理相关工作、组会提纲、复现清单、审稿人视角——内置卡片开箱可用，也能按自己的规则随时新增和改写。',
      points: [
        '内置学术卡片',
        '一键插入 Agent',
        '自定义与编辑',
      ],
      image: shotPrompts,
      alt: 'OpenLiterature 提示词卡片界面',
    },
    {
      index: '08',
      stage: '自动化',
      title: '自动化任务',
      lead: '让 Agent 按时间表替你工作。',
      body: '一句话描述任务与节奏，Agent 按小时、天、周或自定义时间触发，检索、补元数据、写笔记，并把每一次运行记录留在原地。',
      points: [
        '每小时到自定义频率',
        '无限重复或指定结束日期',
        '模型与权限逐任务设定',
      ],
      image: shotAutomations,
      alt: 'OpenLiterature 自动化任务界面',
    },
    {
      index: '09',
      stage: '全景',
      title: '主页',
      lead: '所有入口，收在一页。',
      body: '书库概况、打开的标签页、全部视图、在线文献库、工具与设置排在同一屏，最近条目就列在下面；第一次打开就知道每个功能在哪里。',
      points: [
        '书库概况与最近条目',
        '一键打开全部视图',
        '在线文献库与工具入口',
        '设置与 Agent 能力入口',
      ],
      image: shotHome,
      alt: 'OpenLiterature 主页功能入口界面',
    },
  ],
  en: [
    {
      index: '01',
      stage: 'Library',
      title: 'Library overview',
      lead: 'Every paper, where it belongs.',
      body: 'Titles, authors, type, year and tags on one screen; the left rail holds the local library, favourites, collections and trash, while bulk edits and drag-to-collection happen in place.',
      points: [
        'Table and paper views',
        'Favourites, collections, trash',
        'Tags and bulk editing',
        'Import PDFs, BibTeX and folders',
      ],
      image: shotLibrary,
      alt: 'OpenLiterature library overview',
    },
    {
      index: '02',
      stage: 'Item',
      title: 'Item page',
      lead: 'Everything about one paper, on one page.',
      body: 'Metadata, attachments, abstract and notes side by side; Paper / Code / Project jump straight to the source, the repository and the homepage, while notes, PDFs and figures live in the item folder.',
      points: [
        'Metadata editing and one-click fetch',
        'Notes, PDFs and assets together',
        'Copy citation and reading mode',
        'Full-text translation entry',
      ],
      image: shotItem,
      alt: 'OpenLiterature item page',
    },
    {
      index: '03',
      stage: 'Connections',
      title: 'Backlink graph',
      lead: 'Read the shape before the detail.',
      body: 'Nodes are papers, edges are the bidirectional links inside notes; size follows link count, colour marks reading state, and one click returns to the source.',
      points: [
        'Graph built from note wikilinks',
        'Coloured by reading state',
        'Drag, zoom and jump to node',
      ],
      image: shotGraph,
      alt: 'OpenLiterature backlink graph',
    },
    {
      index: '04',
      stage: 'Citations',
      title: 'Citation graph',
      lead: 'Where a paper comes from, and where it leads.',
      body: 'Start from a seed paper and sync references and citing works from OpenAlex, arranged by year; cite counts, sources and abstracts unfold in place, and the whole network exports.',
      points: [
        'References plus citing works',
        'Colour by year or cite count',
        'Export the graph as JSON',
        'Double-click to open the source',
      ],
      image: shotCitation,
      alt: 'OpenLiterature citation graph',
    },
    {
      index: '05',
      stage: 'Analytics',
      title: 'Library analytics',
      lead: 'Treat the library as a dataset you can measure.',
      body: 'Asset coverage, metadata completeness, reading state, years and topic tags are computed live; the completeness score shows the gaps, and papers missing a DOI or an abstract are called out directly.',
      points: [
        'Completeness score',
        'PDF, note, abstract, DOI coverage',
        'Year and tag distribution',
        'Reading-state breakdown',
      ],
      image: shotStats,
      alt: 'OpenLiterature library analytics',
    },
    {
      index: '06',
      stage: 'Agent',
      title: 'Agent conversation',
      lead: 'One sentence runs the whole pipeline.',
      body: 'Library and agent side by side: search, download, import, fill metadata, write notes - every step shows its tool calls and results, and the output lands straight in the library.',
      points: [
        'Every tool call visible',
        'Side by side with the library',
        'Choice of model and permissions',
        'Lives in its own tab',
      ],
      image: shotAgent,
      alt: 'OpenLiterature agent conversation',
    },
    {
      index: '07',
      stage: 'Prompts',
      title: 'Prompt cards',
      lead: 'Save recurring instructions as cards.',
      body: 'Close reading, metadata repair, related work, group-meeting outlines, reproduction checklists, reviewer critique - the built-in cards work out of the box, and you can add your own at any time.',
      points: [
        'Built-in research cards',
        'One click into the agent',
        'Editable and extendable',
      ],
      image: shotPrompts,
      alt: 'OpenLiterature prompt cards',
    },
    {
      index: '08',
      stage: 'Automations',
      title: 'Scheduled automations',
      lead: 'Let the agent work to a schedule.',
      body: 'Describe a task and a cadence in one sentence; the agent fires hourly, daily, weekly or on your own schedule, runs the searches, fills the metadata and writes the notes, leaving a record of every run.',
      points: [
        'Hourly through custom cadence',
        'Repeat forever or until a date',
        'Per-task model and permissions',
      ],
      image: shotAutomations,
      alt: 'OpenLiterature scheduled automations',
    },
    {
      index: '09',
      stage: 'Overview',
      title: 'Home',
      lead: 'Every entry point on one page.',
      body: 'Library stats, open tabs, every view, the online sources, tools and settings share one screen, with recent items listed below - so the very first launch shows where everything lives.',
      points: [
        'Library stats and recent items',
        'Open any view in one click',
        'Online sources and tool entries',
        'Settings and agent capabilities',
      ],
      image: shotHome,
      alt: 'OpenLiterature home launchpad',
    },
  ],
}

function Showcase() {
  const { lang, t } = useI18n()
  const items = showcaseItems[lang]
  const [active, setActive] = useState(0)
  const [zoomed, setZoomed] = useState(null)
  const blockRefs = useRef([])
  const closeZoom = useCallback(() => setZoomed(null), [])

  // The right-hand screenshot stays put and swaps to whichever block is
  // crossing the middle of the viewport.
  useEffect(() => {
    setActive(0)
    const nodes = blockRefs.current.filter(Boolean)
    if (!nodes.length || typeof IntersectionObserver === 'undefined') return undefined

    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue
          const index = Number(entry.target.dataset.index)
          if (!Number.isNaN(index)) setActive(index)
        }
      },
      { rootMargin: '-50% 0px -50% 0px' },
    )

    nodes.forEach((node) => observer.observe(node))
    return () => observer.disconnect()
  }, [items])

  useEffect(() => {
    if (!zoomed) return undefined
    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'

    function onKeyDown(event) {
      if (event.key === 'Escape') closeZoom()
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      document.body.style.overflow = previousOverflow
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [zoomed, closeZoom])

  const activeItem = items[active] ?? items[0]

  return (
    <section className="showcase" id="showcase" aria-label={t('界面展示', 'Interface showcase')}>
      <div className="showcase-inner">
        <header className="showcase-head">
          <p className="showcase-eyebrow">{t('界面展示', 'Showcase')}</p>
          <h2>{t('从文献，到知识。', 'From papers to knowledge.')}</h2>
          <p className="showcase-sub">
            {t(
              '九个界面，从书库到条目、从引文网络到 Agent，把研究和写作的每一步都放进来。',
              'Nine screens that carry the whole path, from library and item pages to citation networks and the agent.',
            )}
          </p>
        </header>

        <div className="showcase-grid">
          <div className="showcase-text">
            {items.map((item, index) => (
              <article
                className={`showcase-block${index === active ? ' is-active' : ''}`}
                data-index={index}
                key={item.index}
                ref={(node) => {
                  blockRefs.current[index] = node
                }}
              >
                <p className="showcase-meta">
                  <span className="showcase-index">{item.index}</span>
                  <span className="showcase-stage">{item.stage}</span>
                </p>
                <h3>{item.title}</h3>
                <p className="showcase-lead">{item.lead}</p>
                <p className="showcase-body">{item.body}</p>

                <ul className="showcase-points">
                  {item.points.map((point) => (
                    <li key={point}>{point}</li>
                  ))}
                </ul>

                <figure className="showcase-inline">
                  <img
                    src={item.image}
                    alt={item.alt}
                    width="1264"
                    height="948"
                    loading="lazy"
                    decoding="async"
                  />
                  <button
                    type="button"
                    className="showcase-zoom"
                    onClick={() => setZoomed(item)}
                  >
                    {t('放大查看', 'View larger')}
                  </button>
                </figure>
              </article>
            ))}
          </div>

          <div className="showcase-media">
            <figure className="showcase-frame">
              {items.map((item, index) => (
                <img
                  key={item.index}
                  className={index === active ? 'is-active' : ''}
                  src={item.image}
                  alt={item.alt}
                  width="1264"
                  height="948"
                  decoding="async"
                />
              ))}
            </figure>

            <div className="showcase-media-bar">
              <span className="showcase-media-index">{activeItem.index}</span>
              <span className="showcase-media-title">{activeItem.title}</span>
              <button
                type="button"
                className="showcase-zoom"
                onClick={() => setZoomed(activeItem)}
              >
                {t('放大查看', 'View larger')}
              </button>
            </div>

            <div className="showcase-dots" role="presentation">
              {items.map((item, index) => (
                <span
                  key={item.index}
                  className={`showcase-dot${index === active ? ' is-active' : ''}`}
                />
              ))}
            </div>
          </div>

        </div>

        <div className="showcase-more">
          <p className="showcase-more-label">{t('还有', 'Also inside')}</p>
          <ul>
            {showcaseMore[lang].map((entry) => (
              <li key={entry}>{entry}</li>
            ))}
          </ul>
        </div>
      </div>

      {zoomed && (
        <div
          className="showcase-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label={zoomed.title}
          onClick={(event) => {
            if (event.target === event.currentTarget) closeZoom()
          }}
        >
          <figure className="showcase-lightbox-figure">
            <img src={zoomed.image} alt={zoomed.alt} />
          </figure>
          <button
            type="button"
            className="showcase-lightbox-close"
            onClick={closeZoom}
            aria-label={t('关闭', 'Close')}
          >
            ×
          </button>
        </div>
      )}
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
        <Showcase />
        <Scenes />
        <Download onDownload={startDownload} macFile={macFile} />
      </main>
      <Footer />
      <StarPrompt open={starPromptOpen} onClose={closeStarPrompt} />
    </div>
  )
}
