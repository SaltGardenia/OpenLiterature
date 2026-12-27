import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import shotMemory from '../../../img/3.png'
import shotDisk from '../../../img/4.png'
import { useI18n } from '../i18n.jsx'
import Icon from './Icon'
import { DemoProvider, useDemo } from './state'
import { themeById, themeVars, toggleThemeId } from './themes'
import TopBar from './shell/TopBar'
import TabBar from './shell/TabBar'
import Sidebar from './shell/Sidebar'
import AgentPanel from './agent/AgentPanel'
import OverviewPage from './pages/OverviewPage'
import ItemPage from './pages/ItemPage'
import NotePage from './pages/NotePage'
import { PdfWorkspace } from './pages/PdfPage'
import ReadingPage, { ImagePage } from './pages/ReadingPage'
import HomePage, { StartPage } from './pages/HomePage'
import GraphPage from './pages/GraphPage'
import StatsPage from './pages/StatsPage'
import CitationPage from './pages/CitationPage'
import BibPage from './pages/BibPage'
import TranslatePage from './pages/TranslatePage'
import FullTranslatePage from './pages/FullTranslatePage'
import AutomationsPage from './pages/AutomationsPage'
import TemplatesPage from './pages/TemplatesPage'
import PromptsPage from './pages/PromptsPage'
import ModelsPage from './pages/ModelsPage'
import SkillsPage from './pages/SkillsPage'
import McpPage from './pages/McpPage'
import SettingsPage from './pages/SettingsPage'
import TrashPage from './pages/TrashPage'
import WebPage from './pages/WebPage'
import './demo-app.css'

export default function DemoApp() {
  return (
    <DemoProvider>
      <DemoSection />
    </DemoProvider>
  )
}

function DemoSection() {
  const { t } = useI18n()
  const stageRef = useRef(null)
  const [scale, setScale] = useState(1)

  useLayoutEffect(() => {
    const stage = stageRef.current
    if (!stage) return
    const media = window.matchMedia('(max-width: 900px)')
    const update = () => {
      if (media.matches) setScale(1)
      else setScale(Math.min(1.3, stage.clientWidth / 1400))
    }
    update()
    const observer = new ResizeObserver(update)
    observer.observe(stage)
    media.addEventListener('change', update)
    return () => {
      observer.disconnect()
      media.removeEventListener('change', update)
    }
  }, [])

  return (
    <section className="demo-section" id="demo" aria-label={t('OpenLiterature 在线演示', 'OpenLiterature live demo')}>
      <div className="demo-inner">
        <div className="demo-heading">
          <h2>
            <span className="demo-heading-dot" aria-hidden="true" />
            {t('在线演示', 'Live demo')}
          </h2>
          <p>
            {t('点击侧栏、标签页、表格和 Agent 建议，直接体验。', 'Click the sidebar, tabs, table, and Agent suggestions to explore it directly.')}
          </p>
        </div>

        <p className="demo-disclaimer">
          {t(
            '在线演示未完全复刻实际内容，建议下载体验。',
            'The live demo does not fully replicate the real app; download it for the full experience.',
          )}
        </p>

        <div className="app-stage" ref={stageRef} style={{ '--app-scale': scale }}>
          <div className="app-window">
            <DemoShell scale={scale} />
          </div>
        </div>

        <div className="demo-charts">
          <p className="demo-charts-label">{t('性能对比', 'PERFORMANCE')}</p>
          {[
            {
              src: shotMemory,
              alt: t('OpenLiterature 与 Zotero 内存占用对比', 'OpenLiterature vs. Zotero memory usage'),
              width: 3173,
              height: 1055,
            },
            {
              src: shotDisk,
              alt: t('OpenLiterature 与 Zotero 磁盘占用对比', 'OpenLiterature vs. Zotero disk usage'),
              width: 2380,
              height: 978,
            },
          ].map((chart) => (
            <figure className="demo-chart" key={chart.src}>
              <div className="demo-chart-scroll">
                <img src={chart.src} alt={chart.alt} width={chart.width} height={chart.height} loading="lazy" decoding="async" />
              </div>
              <figcaption>{chart.alt}</figcaption>
            </figure>
          ))}
        </div>
      </div>
    </section>
  )
}

function DemoShell({ scale }) {
  const { state, dispatch, itemMap, t } = useDemo()
  const [quickOpen, setQuickOpen] = useState(false)
  const [commandOpen, setCommandOpen] = useState(false)
  const [paletteQuery, setPaletteQuery] = useState('')
  const [paletteIndex, setPaletteIndex] = useState(0)
  const activeTab = state.tabs.find((tab) => tab.id === state.activeId) || null
  const reading = activeTab?.kind === 'reading'
  const item = activeTab?.key ? itemMap.get(activeTab.key) : null

  const commands = useMemo(
    () => [
      { id: 'home', label: t('打开主页', 'Open home'), keys: '⌘T', run: () => dispatch({ type: 'OPEN_PAGE', kind: 'home' }) },
      { id: 'overview', label: t('打开总览', 'Open overview'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'overview' }) },
      { id: 'stats', label: t('文献库统计视图', 'Library statistics'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'stats' }) },
      { id: 'graph', label: t('双链关系图', 'Backlink graph'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'graph' }) },
      { id: 'citation', label: t('引用关系图', 'Citation graph'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'citation' }) },
      { id: 'bib', label: t('导出 BibTeX', 'Export BibTeX'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'bib' }) },
      { id: 'translate', label: t('划词翻译', 'Selection translation'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'translate' }) },
      { id: 'fullTranslate', label: t('全篇翻译', 'Whole-document translation'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'fullTranslate' }) },
      { id: 'automations', label: t('自动化任务', 'Scheduled automations'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'automations' }) },
      { id: 'templates', label: t('模板', 'Templates'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'templates' }) },
      { id: 'prompts', label: t('提示词', 'Prompts'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'prompts' }) },
      { id: 'models', label: t('模型', 'Models'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'models' }) },
      { id: 'skills', label: t('技能', 'Skills'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'skills' }) },
      { id: 'mcp', label: t('MCP', 'MCP'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'mcp' }) },
      { id: 'settings', label: t('设置', 'Settings'), keys: '⌘,', run: () => dispatch({ type: 'OPEN_PAGE', kind: 'settings' }) },
      { id: 'trash', label: t('回收站', 'Trash'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'trash' }) },
      { id: 'start', label: t('打开开始页', 'Open start page'), run: () => dispatch({ type: 'OPEN_PAGE', kind: 'start' }) },
      { id: 'theme', label: t('切换深色/浅色主题', 'Toggle light/dark theme'), keys: '⌘⇧T', run: () => dispatch({ type: 'SET_THEME', value: toggleThemeId(state.theme) }) },
      { id: 'language', label: t('切换中英文界面', 'Toggle Chinese/English UI'), keys: '⌘⇧L', run: () => dispatch({ type: 'SET_LANGUAGE', value: state.language === 'zh' ? 'en' : 'zh' }) },
      { id: 'sidebar', label: t('显示/隐藏左侧边栏', 'Toggle left sidebar'), keys: '⌘B', run: () => dispatch({ type: 'SET_SIDEBAR', value: !state.sidebarOpen }) },
      { id: 'agent', label: t('显示/隐藏 Agent 侧栏', 'Toggle Agent sidebar'), keys: '⌘⌥B', run: () => dispatch({ type: 'SET_AGENT_OPEN', value: !state.agentOpen }) },
    ],
    [dispatch, state.agentOpen, state.language, state.sidebarOpen, state.theme, t],
  )

  const filteredCommands = useMemo(() => {
    const needle = paletteQuery.trim().toLowerCase()
    return needle ? commands.filter((command) => command.label.toLowerCase().includes(needle)) : commands
  }, [commands, paletteQuery])

  const quickResults = useMemo(() => {
    const needle = paletteQuery.trim().toLowerCase()
    const list = state.items.filter((entry) =>
      [entry.title, entry.year, ...entry.tags, ...entry.creators.map((creator) => `${creator.first} ${creator.last}`)]
        .join(' ')
        .toLowerCase()
        .includes(needle),
    )
    return list.slice(0, 9)
  }, [paletteQuery, state.items])

  useEffect(() => {
    const params = new URLSearchParams(window.location.search)
    const page = params.get('demo')
    const key = params.get('key') || state.items[0]?.key
    const pageKinds = new Set(['home', 'start', 'stats', 'graph', 'citation', 'bib', 'translate', 'fullTranslate', 'automations', 'templates', 'prompts', 'agentConfig', 'models', 'skills', 'mcp', 'settings', 'trash'])
    if (page && pageKinds.has(page)) dispatch({ type: 'OPEN_PAGE', kind: page })
    if (page === 'item' && key) dispatch({ type: 'OPEN_ITEM', key })
    if (page === 'note' && key) dispatch({ type: 'OPEN_NOTE', key })
    if (page === 'pdf' && key) dispatch({ type: 'OPEN_PDF', key })
    if (page === 'reading' && key) dispatch({ type: 'OPEN_READING', key })
    if (page === 'image' && key) dispatch({ type: 'OPEN_IMAGE', key, file: params.get('file') || 'images/first-page.png' })
    if (page === 'web') dispatch({ type: 'OPEN_WEB', site: params.get('site') || 'coolpaper' })
  }, [])

  useEffect(() => {
    setPaletteIndex(0)
  }, [paletteQuery, quickOpen, commandOpen])

  useEffect(() => {
    let timer = null
    if (state.notice) {
      timer = setTimeout(() => dispatch({ type: 'CLEAR_NOTICE' }), 2400)
    }
    return () => clearTimeout(timer)
  }, [state.notice, dispatch])

  useEffect(() => {
    function onKey(event) {
      const mod = event.metaKey || event.ctrlKey
      if (!mod) {
        if (event.key === 'Escape') {
          setQuickOpen(false)
          setCommandOpen(false)
        }
        return
      }
      const key = event.key.toLowerCase()
      if (key === 't' && !event.shiftKey && !event.altKey) {
        event.preventDefault()
        dispatch({ type: 'OPEN_PAGE', kind: 'home' })
      } else if (key === 'p' && event.shiftKey) {
        event.preventDefault()
        setPaletteQuery('')
        setCommandOpen(true)
      } else if (key === 'p') {
        event.preventDefault()
        setPaletteQuery('')
        setQuickOpen(true)
      } else if (key === 'b' && event.altKey) {
        event.preventDefault()
        dispatch({ type: 'SET_AGENT_OPEN', value: !state.agentOpen })
      } else if (key === 'b') {
        event.preventDefault()
        dispatch({ type: 'SET_SIDEBAR', value: !state.sidebarOpen })
      } else if (key === 'w') {
        event.preventDefault()
        if (activeTab && activeTab.kind !== 'start') dispatch({ type: 'CLOSE_TAB', id: activeTab.id })
      } else if (key === ',') {
        event.preventDefault()
        dispatch({ type: 'OPEN_PAGE', kind: 'settings' })
      } else if (key === 't' && event.shiftKey) {
        event.preventDefault()
        dispatch({ type: 'SET_THEME', value: toggleThemeId(state.theme) })
      } else if (key === 'l' && event.shiftKey) {
        event.preventDefault()
        dispatch({ type: 'SET_LANGUAGE', value: state.language === 'zh' ? 'en' : 'zh' })
      } else if (key === 'c' && event.shiftKey && item) {
        event.preventDefault()
        navigator.clipboard?.writeText(`${item.title} (${item.year})`).catch(() => {})
        dispatch({ type: 'NOTICE', text: t('已复制引用', 'Citation copied'), kind: 'success' })
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [activeTab, dispatch, item, state.agentOpen, state.language, state.sidebarOpen, state.theme, t])

  function runPalette() {
    if (quickOpen) {
      const entry = quickResults[paletteIndex]
      if (entry) {
        dispatch({ type: 'OPEN_ITEM', key: entry.key })
        setQuickOpen(false)
      }
      return
    }
    const command = filteredCommands[paletteIndex]
    if (command) {
      command.run()
      setCommandOpen(false)
    }
  }

  function onPaletteKey(event) {
    const list = quickOpen ? quickResults : filteredCommands
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      setPaletteIndex((value) => Math.min(list.length - 1, value + 1))
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      setPaletteIndex((value) => Math.max(0, value - 1))
    }
    if (event.key === 'Enter') {
      event.preventDefault()
      runPalette()
    }
    if (event.key === 'Escape') {
      setQuickOpen(false)
      setCommandOpen(false)
    }
  }

  function startResize(panel, event) {
    event.preventDefault()
    const startX = event.clientX
    const start = panel === 'sidebar' ? state.sidebarWidth : state.agentWidth
    document.body.classList.add('app-resizing')
    function move(moveEvent) {
      const delta = (moveEvent.clientX - startX) / scale
      if (panel === 'sidebar') {
        dispatch({ type: 'SET_SIDEBAR_WIDTH', value: Math.min(460, Math.max(180, start + delta)) })
      } else {
        dispatch({ type: 'SET_AGENT_WIDTH', value: Math.min(680, Math.max(300, start - delta)) })
      }
    }
    function up() {
      document.body.classList.remove('app-resizing')
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  const theme = themeById(state.theme)
  return (
    <div
      className={`app-app ${reading ? 'reading-mode' : ''}`}
      data-theme={theme.light ? 'light' : 'dark'}
      style={themeVars(theme)}
    >
      <TopBar
        onNotice={(text) =>
          dispatch({ type: 'NOTICE', text, kind: 'info' })
        }
      />
      <div className="app-body">
        {state.sidebarOpen && !reading && (
          <>
            <div className="app-sidebar-wrap" style={{ width: state.sidebarWidth }}>
              <Sidebar scale={scale} />
            </div>
            <div className="app-resizer" onPointerDown={(event) => startResize('sidebar', event)} />
          </>
        )}
        <div className="app-workspace-column">
          <TabBar scale={scale} />
          <main className="app-workspace">
            <PageView key={activeTab?.id || 'blank'} tab={activeTab} item={item} />
          </main>
        </div>
        {state.agentOpen && !reading && (
          <div className="app-resizer" onPointerDown={(event) => startResize('agent', event)} />
        )}
        <div
          className={`app-agent-wrap ${!state.agentOpen || reading ? 'agent-hidden' : ''}`}
          style={{ width: !state.agentOpen || reading ? 0 : state.agentWidth }}
        >
          <AgentPanel />
        </div>
      </div>

      {state.confirmDelete && (
        <div className="app-modal-backdrop" onClick={() => dispatch({ type: 'SET_CONFIRM_DELETE', value: null })}>
          <div className="app-modal" role="dialog" aria-modal="true" onClick={(event) => event.stopPropagation()}>
            <div className="app-modal-head">
              <Icon name="trash" size={14} />
              <strong>{t('移入回收站', 'Move to Trash')}</strong>
            </div>
            <p>
              {t(
                `确定要删除「${state.confirmDelete.name}」吗？内容会在回收站保留 7 天，之后自动永久删除。`,
                `Delete “${state.confirmDelete.name}”? It will stay in Trash for 7 days and is then permanently deleted.`,
              )}
            </p>
            <code>{state.confirmDelete.path}</code>
            <div className="app-modal-actions">
              <button type="button" className="app-btn ghost" onClick={() => dispatch({ type: 'SET_CONFIRM_DELETE', value: null })}>
                {t('取消', 'Cancel')}
              </button>
              <button
                type="button"
                className="app-btn danger"
                onClick={() => {
                  dispatch({
                    type: 'ADD_TRASH',
                    entry: {
                      type: state.confirmDelete.type,
                      name: state.confirmDelete.name,
                      kind: state.confirmDelete.kind,
                      preview: state.confirmDelete.preview,
                      path: state.confirmDelete.path,
                      itemKey: state.confirmDelete.itemKey || null,
                      item: state.confirmDelete.item || null,
                      size: state.confirmDelete.size || 0,
                    },
                  })
                  dispatch({ type: 'SET_CONFIRM_DELETE', value: null })
                }}
              >
                {t('移入回收站', 'Move to Trash')}
              </button>
            </div>
          </div>
        </div>
      )}

      {(quickOpen || commandOpen) && (
        <div className="app-palette-backdrop" onClick={() => { setQuickOpen(false); setCommandOpen(false) }}>
          <div className="app-palette" onClick={(event) => event.stopPropagation()}>
            <div className="app-palette-input">
              <Icon name={quickOpen ? 'search' : 'command'} size={13} />
              <input
                autoFocus
                value={paletteQuery}
                placeholder={quickOpen ? t('快速打开文献…', 'Quick open papers…') : t('输入命令…', 'Type a command…')}
                onChange={(event) => setPaletteQuery(event.target.value)}
                onKeyDown={onPaletteKey}
              />
              <kbd>{quickOpen ? '⌘P' : '⌘⇧P'}</kbd>
            </div>
            <div className="app-palette-list">
              {quickOpen ? (
                quickResults.length === 0 ? (
                  <div className="app-palette-empty">{t('没有匹配的文献', 'No matching papers')}</div>
                ) : (
                  quickResults.map((entry, index) => (
                    <button
                      type="button"
                      key={entry.key}
                      className={`app-palette-row ${index === paletteIndex ? 'active' : ''}`}
                      onMouseEnter={() => setPaletteIndex(index)}
                      onClick={() => {
                        dispatch({ type: 'OPEN_ITEM', key: entry.key })
                        setQuickOpen(false)
                      }}
                    >
                      <Icon name="book-open" size={12} />
                      <span>
                        <strong>{entry.title}</strong>
                        <small>{entry.publication || entry.tags.join(' · ') || entry.key}</small>
                      </span>
                      <em>{entry.year}</em>
                    </button>
                  ))
                )
              ) : filteredCommands.length === 0 ? (
                <div className="app-palette-empty">{t('没有匹配的命令', 'No matching commands')}</div>
              ) : (
                filteredCommands.map((command, index) => (
                  <button
                    type="button"
                    key={command.id}
                    className={`app-palette-row ${index === paletteIndex ? 'active' : ''}`}
                    onMouseEnter={() => setPaletteIndex(index)}
                    onClick={() => {
                      command.run()
                      setCommandOpen(false)
                    }}
                  >
                    <Icon name="command" size={12} />
                    <span><strong>{command.label}</strong></span>
                    {command.keys && <em>{command.keys}</em>}
                  </button>
                ))
              )}
            </div>
            <div className="app-palette-foot">
              <span>↑↓ {t('选择', 'Navigate')}</span>
              <span>↵ {t('打开', 'Open')}</span>
              <span>esc {t('关闭', 'Close')}</span>
            </div>
          </div>
        </div>
      )}

      {state.notice && <div className={`app-toast ${state.noticeKind}`}>{state.notice}</div>}
    </div>
  )
}

function PageView({ tab, item }) {
  if (!tab) {
    return <div className="app-blank-workspace" />
  }
  switch (tab.kind) {
    case 'home':
      return <HomePage />
    case 'start':
      return <StartPage tab={tab} />
    case 'overview':
      return <OverviewPage />
    case 'item':
      return <ItemPage tab={tab} />
    case 'note':
    case 'template':
      return <NotePage tab={tab} />
    case 'pdf':
      return (
        <PdfWorkspace
          item={item}
          onBack={() => dispatch({ type: 'OPEN_ITEM', key: item?.key })}
          onOpenReading={() => dispatch({ type: 'OPEN_READING', key: item?.key })}
        />
      )
    case 'reading':
      return <ReadingPage tab={tab} />
    case 'image':
      return <ImagePage tab={tab} />
    case 'graph':
      return <GraphPage />
    case 'stats':
      return <StatsPage />
    case 'citation':
      return <CitationPage />
    case 'bib':
      return <BibPage />
    case 'translate':
      return <TranslatePage />
    case 'fullTranslate':
      return <FullTranslatePage />
    case 'automations':
      return <AutomationsPage />
    case 'templates':
      return <TemplatesPage />
    case 'prompts':
      return <PromptsPage />
    case 'agentConfig':
    case 'models':
      return <ModelsPage />
    case 'skills':
      return <SkillsPage />
    case 'mcp':
      return <McpPage />
    case 'settings':
      return <SettingsPage />
    case 'trash':
      return <TrashPage />
    case 'web':
      return <WebPage tab={tab} />
    default:
      return <div className="app-blank-workspace" />
  }
}
