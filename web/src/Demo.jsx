import { useEffect, useMemo, useRef, useState } from 'react'
import iconPng from '../../assets/branding/icon-256.png'
import shotMemory from '../../img/3.png'
import shotDisk from '../../img/4.png'
import {
  items,
  libraryPath,
  prompts as promptData,
  stats,
  templates as templateData,
} from './demoData'
import AppIcon from './demoIcons'
import { AgentPanel, Graph, Prompts, Templates } from './demoPanels'
import { buildTagColors, Detail, Home, Overview, Sidebar } from './demoViews'
import { localizeTag, localizeType } from './demoTranslations'
import { useI18n } from './i18n.jsx'
import './demo.css'

const HOME_TAB = { id: 'tab-home', kind: 'home', titleZh: '主页', titleEn: 'Home', icon: 'library' }

const PAGE_TABS = {
  library: { titleZh: '总览', titleEn: 'Overview', icon: 'table' },
  graph: { titleZh: '关系图', titleEn: 'Graph', icon: 'network' },
  templates: { titleZh: '模板', titleEn: 'Templates', icon: 'file-text' },
  prompts: { titleZh: '提示词', titleEn: 'Prompts', icon: 'sparkles' },
}

const NAV_ITEMS = [
  { kind: 'library', icon: 'table', labelZh: '总览页', labelEn: 'Overview' },
  { kind: 'graph', icon: 'network', labelZh: '关系图', labelEn: 'Graph' },
  { kind: 'templates', icon: 'file-text', labelZh: '模板', labelEn: 'Templates' },
  { kind: 'prompts', icon: 'sparkles', labelZh: '提示词', labelEn: 'Prompts' },
]

function buildReply(text, paper, isEn) {
  const lower = text.toLowerCase()
  const wantsSearch =
    text.includes('30 篇') || /30\s+(?:classic\s+)?(?:llm\s+)?papers?/.test(lower)
  const wantsNotes =
    text.includes('总结') ||
    text.includes('笔记') ||
    text.includes('notes.md') ||
    text.includes('阅读当前打开的论文') ||
    /summari[sz]e|summary|write (?:a )?note|notes\.md|read the current/.test(lower)
  const wantsMetadata =
    text.includes('DOI') ||
    text.includes('元数据') ||
    /metadata|\bdoi\b/.test(lower)
  const wantsLibrary = text.includes('书库') || /library/.test(lower)

  if (wantsSearch) {
    return {
      text: isEn
        ? 'Found 30 classic LLM papers and imported the records into the demo library.'
        : '已找到 30 篇 LLM 经典论文，并将记录导入演示书库。',
      tools: [
        { name: 'search_papers', result: '30 results' },
        { name: 'library_import', result: '30 records' },
        { name: 'metadata_fetch', result: isEn ? 'done' : '完成' },
      ],
    }
  }

  if (wantsNotes) {
    return paper
      ? {
          text: isEn
            ? `Read “${paper.title}” and wrote structured notes to notes.md.`
            : `已读取《${paper.title}》，并把结构化笔记写入 notes.md。`,
          tools: [
            { name: 'read_paper', result: paper.key },
            { name: 'note_write', result: 'notes.md' },
          ],
        }
      : {
          text: isEn
            ? 'Open a paper first, then ask me to summarize it and write notes.'
            : '请先打开一篇论文，再让我总结并写入笔记。',
          tools: [],
        }
  }

  if (wantsMetadata) {
    if (wantsLibrary) {
      return {
        text: isEn
          ? 'Scan complete: 3 records are missing a DOI and 2 are missing a year in the demo library.'
          : '扫描完成：演示书库中有 3 条记录缺少 DOI，2 条记录缺少年份。',
        tools: [
          { name: 'library_scan', result: '24 records' },
          { name: 'metadata_check', result: '5 issues' },
        ],
      }
    }
    return paper
      ? {
          text: isEn
            ? `Fetched metadata and links for “${paper.title}” and wrote them to the record.`
            : `已抓取《${paper.title}》的元数据与链接，并写入记录。`,
          tools: [
            { name: 'metadata_fetch', result: paper.key },
            { name: 'metadata_write', result: 'records.json' },
          ],
        }
      : {
          text: isEn
            ? 'Scan complete: 3 records are missing a DOI and 2 are missing a year in the demo library.'
            : '扫描完成：演示书库中有 3 条记录缺少 DOI，2 条记录缺少年份。',
          tools: [
            { name: 'library_scan', result: '24 records' },
            { name: 'metadata_check', result: '5 issues' },
          ],
        }
  }

  return {
    text: isEn
      ? 'This is an online demo: Agent tool calls and results are simulated and will not modify your local library.'
      : '这是在线演示：Agent 的工具调用与结果均为模拟，不会修改本地书库。',
    tools: [{ name: 'demo', result: 'ok' }],
  }
}

export default function Demo() {
  const { isEn, lang, t } = useI18n()
  const [tabs, setTabs] = useState([HOME_TAB])
  const [activeId, setActiveId] = useState(HOME_TAB.id)
  const [selectedId, setSelectedId] = useState(items[0].id)
  const [query, setQuery] = useState('')
  const [tagFilter, setTagFilter] = useState('')
  const [searchMenuOpen, setSearchMenuOpen] = useState(false)
  const [sort, setSort] = useState('added')
  const [sidebarOpen, setSidebarOpen] = useState(true)
  const [agentOpen, setAgentOpen] = useState(true)
  const [agentInput, setAgentInput] = useState('')
  const [messages, setMessages] = useState([])
  const [prompts, setPrompts] = useState(promptData)
  const [templates, setTemplates] = useState(templateData)
  const [toast, setToast] = useState('')
  const [appScale, setAppScale] = useState(1)
  const [sidebarWidth, setSidebarWidth] = useState(248)
  const [agentWidth, setAgentWidth] = useState(404)
  const [resizing, setResizing] = useState(null)
  const toastTimer = useRef(null)
  const agentTimers = useRef(new Set())
  const searchRef = useRef(null)
  const stageRef = useRef(null)

  const activeTab = tabs.find((tab) => tab.id === activeId) || tabs[0] || HOME_TAB
  const selectedItem = items.find((item) => item.id === selectedId) || items[0]
  const tagColors = useMemo(() => buildTagColors(items), [])
  const sidebarItems = useMemo(
    () => [...items].sort((a, b) => a.key.localeCompare(b.key)),
    [],
  )
  const tagCounts = useMemo(() => {
    const counts = new Map()
    for (const item of items) {
      for (const tag of item.tags) {
        counts.set(tag, (counts.get(tag) || 0) + 1)
      }
    }
    return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
  }, [])

  const visibleItems = useMemo(() => {
    const needle = query.trim().toLowerCase()
    let list = tagFilter
      ? items.filter((item) => item.tags.includes(tagFilter))
      : [...items]
    if (needle) {
      list = list.filter((item) =>
        [
          item.title,
          item.key,
          item.typeLabel,
          localizeType(item.typeLabel, lang),
          item.year,
          item.publication,
          item.publisher,
          ...item.tags,
          ...item.tags.map((tag) => localizeTag(tag, lang)),
          ...item.creators.map((creator) => `${creator.first} ${creator.last}`),
        ]
          .join(' ')
          .toLowerCase()
          .includes(needle),
      )
    }

    if (sort === 'year') {
      list.sort((a, b) => String(b.year).localeCompare(String(a.year)))
    } else if (sort === 'title') {
      list.sort((a, b) => a.title.localeCompare(b.title))
    }
    return list
  }, [lang, query, sort, tagFilter])

  useEffect(() => {
    const query900 = window.matchMedia('(max-width: 900px)')
    const sync = () => {
      if (query900.matches) {
        setSidebarOpen(false)
        setAgentOpen(false)
      } else {
        setSidebarOpen(true)
        setAgentOpen(true)
      }
    }
    sync()
    query900.addEventListener('change', sync)
    return () => query900.removeEventListener('change', sync)
  }, [])

  useEffect(() => {
    const stage = stageRef.current
    if (!stage) return

    const media = window.matchMedia('(max-width: 900px)')
    const update = () => {
      if (media.matches) {
        setAppScale(1)
      } else {
        setAppScale(Math.min(1, stage.clientWidth / 1400))
      }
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

  useEffect(() => {
    function onKeyDown(event) {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f') {
        event.preventDefault()
        searchRef.current?.focus()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  useEffect(
    () => () => {
      clearTimeout(toastTimer.current)
      for (const timer of agentTimers.current) {
        clearTimeout(timer)
      }
    },
    [],
  )

  function beginResize(panel, event) {
    event.preventDefault()
    const startX = event.clientX
    const startWidth = panel === 'sidebar' ? sidebarWidth : agentWidth
    setResizing(panel)
    document.body.style.cursor = 'col-resize'
    document.body.style.userSelect = 'none'

    function onMove(moveEvent) {
      const delta = (moveEvent.clientX - startX) / appScale
      if (panel === 'sidebar') {
        setSidebarWidth(Math.min(480, Math.max(170, startWidth + delta)))
      } else {
        setAgentWidth(Math.min(720, Math.max(300, startWidth - delta)))
      }
    }

    function onUp() {
      setResizing(null)
      document.body.style.cursor = ''
      document.body.style.userSelect = ''
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', onUp)
    }

    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
  }

  function showToast(message) {
    setToast(message)
    clearTimeout(toastTimer.current)
    toastTimer.current = setTimeout(() => setToast(''), 1800)
  }

  function titleFor(tab) {
    if (tab.kind === 'home') {
      return t('主页', 'Home')
    }
    if (tab.kind === 'library' && query.trim()) {
      return t(`搜索 · ${query.trim()}`, `Search · ${query.trim()}`)
    }
    const page = PAGE_TABS[tab.kind]
    if (page) {
      return t(page.titleZh, page.titleEn)
    }
    return tab.title
  }

  function openPage(kind) {
    const existing = tabs.find((tab) => tab.kind === kind)
    if (existing) {
      setActiveId(existing.id)
    } else {
      const meta = PAGE_TABS[kind]
      const tab = { id: `tab-${kind}`, kind, title: meta.titleZh, icon: meta.icon }
      setTabs((current) => [...current, tab])
      setActiveId(tab.id)
    }
    if (window.matchMedia('(max-width: 900px)').matches) {
      setSidebarOpen(false)
    }
  }

  function openItem(item) {
    setSelectedId(item.id)
    const existing = tabs.find((tab) => tab.kind === 'item' && tab.itemId === item.id)
    if (existing) {
      setActiveId(existing.id)
    } else {
      const tab = {
        id: `tab-item-${item.id}`,
        kind: 'item',
        itemId: item.id,
        title: item.title,
        icon: 'book-open',
      }
      setTabs((current) => [...current, tab])
      setActiveId(tab.id)
    }
    if (window.matchMedia('(max-width: 900px)').matches) {
      setSidebarOpen(false)
      setAgentOpen(false)
    }
  }

  function closeTab(id) {
    const index = tabs.findIndex((tab) => tab.id === id)
    let next = tabs.filter((tab) => tab.id !== id)
    if (next.length === 0) {
      next = [HOME_TAB]
    }
    setTabs(next)
    if (activeId === id) {
      setActiveId(next[Math.max(0, Math.min(index - 1, next.length - 1))].id)
    }
  }

  function goHome() {
    const home = tabs.find((tab) => tab.kind === 'home')
    if (home) {
      setActiveId(home.id)
    } else {
      setTabs((current) => [...current, HOME_TAB])
      setActiveId(HOME_TAB.id)
    }
  }

  function applyTag(tag) {
    setTagFilter(tag)
    setQuery('')
    setSearchMenuOpen(false)
    openPage('library')
  }

  function cycleSort() {
    setSort((current) => (current === 'added' ? 'year' : current === 'year' ? 'title' : 'added'))
  }

  function addTemplate() {
    const index = templates.length + 1
    setTemplates((current) => [
      ...current,
      isEn
        ? { name: `Untitled template ${index}.md`, title: `Untitled template ${index}` }
        : { name: `未命名模板 ${index}.md`, title: `未命名模板 ${index}` },
    ])
    showToast(t('已新建模板', 'Template created'))
  }

  function addPrompt() {
    setPrompts((current) => [
      ...current,
      {
        title: isEn ? `New prompt ${current.length + 1}` : `新提示词 ${current.length + 1}`,
        text: t(
          '在这里输入你的常用指令，然后插入右侧 Agent。',
          'Write a reusable instruction here, then insert it into the Agent.',
        ),
      },
    ])
    showToast(t('已新建提示词', 'Prompt created'))
  }

  function insertPrompt(text) {
    setAgentInput(text)
    setAgentOpen(true)
    showToast(t('提示词已插入 Agent 对话框', 'Prompt inserted into the Agent composer'))
  }

  function runAgent(text) {
    const prompt = text.trim()
    if (!prompt) return

    const stamp = `${Date.now()}-${Math.random().toString(16).slice(2)}`
    const reply = buildReply(prompt, selectedItem, isEn)

    setMessages((current) => [
      ...current,
      { id: `u-${stamp}`, role: 'user', text: prompt },
      {
        id: `a-${stamp}`,
        role: 'agent',
        text: t('正在运行…', 'Running…'),
        tools: reply.tools,
        pending: true,
      },
    ])
    setAgentInput('')
    setAgentOpen(true)

    const timer = setTimeout(() => {
      setMessages((current) =>
        current.map((message) =>
          message.id === `a-${stamp}`
            ? { ...message, text: reply.text, pending: false }
            : message,
        ),
      )
      agentTimers.current.delete(timer)
    }, 900)
    agentTimers.current.add(timer)
  }

  function handleSuggestion(suggestion) {
    setAgentInput(suggestion.prompt)
    setAgentOpen(true)
    requestAnimationFrame(() => {
      document.querySelector('.app-composer textarea')?.focus()
    })
  }

  let content = null
  if (activeTab.kind === 'home') {
    content = (
      <Home
        items={items}
        stats={stats}
        libraryPath={libraryPath}
        onOpenLibrary={() => openPage('library')}
        onOpenItem={openItem}
        onToast={showToast}
      />
    )
  } else if (activeTab.kind === 'library') {
    content = (
      <Overview
        items={visibleItems}
        total={items.length}
        selectedId={selectedId}
        query={query}
        tagFilter={tagFilter}
        onOpenItem={openItem}
        onClearQuery={() => setQuery('')}
        onClearTag={() => setTagFilter('')}
        sort={sort}
        onSort={cycleSort}
        onToast={showToast}
      />
    )
  } else if (activeTab.kind === 'graph') {
    content = (
      <Graph
        items={items}
        selectedId={selectedId}
        onOpenItem={openItem}
        onToast={showToast}
      />
    )
  } else if (activeTab.kind === 'templates') {
    content = <Templates templates={templates} onNew={addTemplate} onToast={showToast} />
  } else if (activeTab.kind === 'prompts') {
    content = (
      <Prompts prompts={prompts} onInsert={insertPrompt} onNew={addPrompt} onToast={showToast} />
    )
  } else if (activeTab.kind === 'item') {
    const item = items.find((entry) => entry.id === activeTab.itemId)
    content = item ? (
      <Detail
        key={item.id}
        item={item}
        tagColors={tagColors}
        onTag={applyTag}
        onAgent={(text) => {
          runAgent(text)
          showToast(t('已交给 Agent', 'Sent to the Agent'))
        }}
        onToast={showToast}
      />
    ) : null
  }

  const compactTabs = tabs.length > 6

  return (
    <section className="demo-section" id="demo" aria-label={t('OpenLiterature 在线演示', 'OpenLiterature live demo')}>
      <div className="demo-inner">
        <div className="demo-heading">
          <h2>
            <span className="demo-heading-dot" aria-hidden="true" />
            {t('在线演示', 'Live demo')}
          </h2>
          <p>{t('点击侧栏、标签页、表格和 Agent 建议，直接体验。', 'Click the sidebar, tabs, table, and Agent suggestions to explore it directly.')}</p>
        </div>

        {/* Mirrors src/app.rs::render: top bar + body(sidebar, workspace, agent, resize handles). */}
        <div className="app-stage" ref={stageRef} style={{ '--app-scale': appScale }}>
          <div className="app-window">
          <header className="app-topbar">
            <div className="app-brand">
              <img src={iconPng} alt="" width="24" height="24" />
              <span>OpenLiterature</span>
            </div>

            <div className="app-nav">
              {NAV_ITEMS.map((nav) => {
                const active = activeTab.kind === nav.kind
                const label = t(nav.labelZh, nav.labelEn)
                return (
                  <button
                    type="button"
                    key={nav.kind}
                    className={`app-icon-button app-nav-button ${active ? 'active' : ''}`}
                    title={label}
                    aria-label={label}
                    onClick={() => openPage(nav.kind)}
                  >
                    <AppIcon name={nav.icon} size={15} />
                  </button>
                )
              })}
            </div>

            <div className="app-drag-spacer" />

            <label className="app-search">
              <AppIcon name="search" size={13} />
              <input
                ref={searchRef}
                value={query}
                aria-label={t('搜索标题、作者、标签', 'Search titles, authors, and tags')}
                placeholder={t('搜索标题、作者、标签...', 'Search titles, authors, and tags...')}
                onFocus={() => setSearchMenuOpen(true)}
                onKeyDown={(event) => {
                  if (event.key === 'Escape') {
                    setSearchMenuOpen(false)
                  }
                }}
                onChange={(event) => {
                  const value = event.target.value
                  setQuery(value)
                  if (value.trim() && !tabs.some((tab) => tab.kind === 'library')) {
                    openPage('library')
                  }
                }}
              />
              <kbd>Ctrl F</kbd>
            </label>

            <div className="app-drag-spacer" />

            <div className="app-topbar-actions">
              <button
                type="button"
                className="app-icon-button"
                title={t('设置', 'Settings')}
                onClick={() => showToast(t('演示：设置面板', 'Demo: settings'))}
              >
                <AppIcon name="settings" size={15} />
              </button>
              <button
                type="button"
                className={`app-icon-button ${sidebarOpen ? 'active' : ''}`}
                title={t('显示或隐藏左侧边栏', 'Show or hide the left sidebar')}
                aria-pressed={sidebarOpen}
                onClick={() => setSidebarOpen((value) => !value)}
              >
                <AppIcon name="panel-left" size={15} />
              </button>
              <button
                type="button"
                className={`app-icon-button ${agentOpen ? 'active' : ''}`}
                title={t('显示或隐藏右侧边栏', 'Show or hide the right sidebar')}
                aria-pressed={agentOpen}
                onClick={() => setAgentOpen((value) => !value)}
              >
                <AppIcon name="panel-right" size={15} />
              </button>
            </div>

            <span className="app-topbar-divider" />

            <div className="app-window-controls">
              <button type="button" title={t('最小化', 'Minimize')} onClick={() => showToast(t('演示：窗口保持打开', 'Demo: the window stays open'))}>
                <AppIcon name="window-minimize" size={12} />
              </button>
              <button type="button" title={t('最大化', 'Maximize')} onClick={() => showToast(t('演示：窗口保持打开', 'Demo: the window stays open'))}>
                <AppIcon name="window-maximize" size={12} />
              </button>
              <button type="button" className="close" title={t('关闭窗口', 'Close window')} onClick={() => showToast(t('演示：窗口保持打开', 'Demo: the window stays open'))}>
                <AppIcon name="x" size={12} />
              </button>
            </div>
          </header>

          <div
            className="app-body"
            style={{
              '--sidebar-width': `${sidebarWidth}px`,
              '--agent-width': `${agentWidth}px`,
            }}
          >
            {sidebarOpen && (
              <Sidebar
                items={sidebarItems}
                selectedId={selectedId}
                onOpenItem={openItem}
                onToast={showToast}
              />
            )}

            <div className="app-workspace">
              <div className="app-tabbar">
                <div className="app-tabs">
                  {tabs.map((tab) => {
                    const active = tab.id === activeId
                    const title = titleFor(tab)
                    const width = compactTabs
                      ? 132
                      : Math.min(220, Math.max(92, title.length * 7 + 58))
                    return (
                      <div
                        key={tab.id}
                        className={`app-tab ${active ? 'active' : ''}`}
                        style={{ width }}
                        role="button"
                        tabIndex={0}
                        onClick={() => setActiveId(tab.id)}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter' || event.key === ' ') {
                            event.preventDefault()
                            setActiveId(tab.id)
                          }
                        }}
                      >
                        {(!compactTabs || active) && (
                          <AppIcon name={tab.icon} size={10} />
                        )}
                        <span>{title}</span>
                        {(!compactTabs || active) && (
                          <button
                            type="button"
                            className="app-tab-close"
                            aria-label={t('关闭标签页', 'Close tab')}
                            onClick={(event) => {
                              event.stopPropagation()
                              closeTab(tab.id)
                            }}
                          >
                            <AppIcon name="x" size={9} />
                          </button>
                        )}
                      </div>
                    )
                  })}
                </div>
                <button type="button" className="app-tab-new" title={t('新建标签页', 'New tab')} onClick={goHome}>
                  <AppIcon name="plus" size={12} />
                </button>
              </div>

              <main className="app-main">{content}</main>
            </div>

            {agentOpen && (
              <AgentPanel
                messages={messages}
                input={agentInput}
                setInput={setAgentInput}
                onSend={() => runAgent(agentInput)}
                onSuggestion={handleSuggestion}
                onClose={() => setAgentOpen(false)}
                onToast={showToast}
              />
            )}

            {sidebarOpen && (
              <div
                className={`app-resize-handle sidebar ${resizing === 'sidebar' ? 'dragging' : ''}`}
                onPointerDown={(event) => beginResize('sidebar', event)}
              />
            )}
            {agentOpen && (
              <div
                className={`app-resize-handle agent ${resizing === 'agent' ? 'dragging' : ''}`}
                onPointerDown={(event) => beginResize('agent', event)}
              />
            )}
          </div>

          {searchMenuOpen && (
            <div className="app-search-menu">
              <div
                className="app-search-backdrop"
                onClick={() => setSearchMenuOpen(false)}
              />
              <div className="app-search-panel">
                <div className="app-search-panel-head">
                  <AppIcon name="tag" size={12} className="app-accent-icon" />
                  <span>{t('按标签筛选', 'Filter by tag')}</span>
                  <em>{tagCounts.length}</em>
                </div>
                <div className="app-search-tags">
                  {tagFilter && (
                    <button
                      type="button"
                      className="app-search-tag"
                      onClick={() => {
                        setTagFilter('')
                        setSearchMenuOpen(false)
                      }}
                    >
                      <AppIcon name="x" size={10} />
                      <span>{t('清除标签筛选', 'Clear tag filter')}</span>
                    </button>
                  )}
                  {tagCounts.map(([tag, count]) => (
                    <button
                      type="button"
                      key={tag}
                      className={`app-search-tag ${tagFilter === tag ? 'active' : ''}`}
                      onClick={() => applyTag(tag)}
                    >
                      <AppIcon name="tag" size={11} />
                      <span>{localizeTag(tag, lang)}</span>
                      <em>{count}</em>
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}

          {toast && (
            <div className="app-toast" role="status">
              {toast}
            </div>
          )}
          </div>
        </div>

        <div className="demo-charts">
          <p className="demo-charts-label">{t('性能对比', 'PERFORMANCE')}</p>
          {[
            {
              src: shotMemory,
              alt: t(
                'OpenLiterature 与 Zotero 内存占用对比',
                'OpenLiterature vs. Zotero memory usage',
              ),
              width: 3173,
              height: 1055,
            },
            {
              src: shotDisk,
              alt: t(
                'OpenLiterature 与 Zotero 磁盘占用对比',
                'OpenLiterature vs. Zotero disk usage',
              ),
              width: 2380,
              height: 978,
            },
          ].map((chart) => (
            <figure className="demo-chart" key={chart.src}>
              <div className="demo-chart-scroll">
                <img
                  src={chart.src}
                  alt={chart.alt}
                  width={chart.width}
                  height={chart.height}
                  loading="lazy"
                  decoding="async"
                />
              </div>
              <figcaption>{chart.alt}</figcaption>
            </figure>
          ))}
        </div>
      </div>
    </section>
  )
}
