import { useEffect, useMemo, useRef, useState } from 'react'
import iconSvg from '../../assets/branding/icon.svg'
import shotMemory from '../../img/3.png'
import shotDisk from '../../img/4.png'
import { collections, initialPrompts, initialTemplates, papers } from './demoData'
import DemoIcon from './demoIcons'
import { AgentPanel, Graph, Prompts, Templates } from './demoPanels'
import { Detail, Overview, Sidebar } from './demoViews'
import './demo.css'

const baseTabs = [
  { id: 'overview', label: '总览' },
  { id: 'graph', label: '关系图' },
  { id: 'templates', label: '模板' },
  { id: 'prompts', label: '提示词' },
]

function buildReply(text, paper) {
  if (text.includes('30 篇')) {
    return {
      text: '已找到 30 篇 LLM 经典论文，并将记录导入演示书库。',
      tools: [
        { name: 'search_papers', result: '30 results' },
        { name: 'library_import', result: '30 records' },
        { name: 'metadata_fetch', result: '完成' },
      ],
    }
  }

  if (text.includes('总结') || text.includes('笔记')) {
    return paper
      ? {
          text: `已读取《${paper.title}》，并把结构化笔记写入 notes.md。`,
          tools: [
            { name: 'read_paper', result: paper.id },
            { name: 'note_write', result: 'notes.md' },
          ],
        }
      : {
          text: '请先打开一篇论文，再让我总结并写入笔记。',
          tools: [],
        }
  }

  if (text.includes('书库')) {
    return {
      text: '扫描完成：演示书库中有 3 条记录缺少 DOI，2 条记录缺少年份。',
      tools: [
        { name: 'library_scan', result: '16 records' },
        { name: 'metadata_check', result: '5 issues' },
      ],
    }
  }

  if (text.includes('DOI') || text.includes('元数据')) {
    return paper
      ? {
          text: `已抓取《${paper.title}》的元数据与链接，并写入记录。`,
          tools: [
            { name: 'metadata_fetch', result: paper.id },
            { name: 'metadata_write', result: 'records.json' },
          ],
        }
      : {
          text: '扫描完成：演示书库中有 3 条记录缺少 DOI，2 条记录缺少年份。',
          tools: [
            { name: 'library_scan', result: '16 records' },
            { name: 'metadata_check', result: '5 issues' },
          ],
        }
  }

  return {
    text: '收到。演示模式下只模拟 Agent 的工具调用，不会修改本地书库。',
    tools: [{ name: 'demo', result: 'ok' }],
  }
}

export default function Demo() {
  const [activeTab, setActiveTab] = useState('overview')
  const [collection, setCollection] = useState('all')
  const [query, setQuery] = useState('')
  const [selectedPaper, setSelectedPaper] = useState(null)
  const [sidebarOpen, setSidebarOpen] = useState(true)
  const [agentOpen, setAgentOpen] = useState(true)
  const [agentInput, setAgentInput] = useState('')
  const [messages, setMessages] = useState([])
  const [templates, setTemplates] = useState(initialTemplates)
  const [activeTemplateId, setActiveTemplateId] = useState(initialTemplates[0].id)
  const [prompts, setPrompts] = useState(initialPrompts)
  const [toast, setToast] = useState('')
  const toastTimer = useRef(null)
  const agentTimers = useRef(new Set())

  const activeCollection = collections.find((item) => item.id === collection) || collections[0]

  const visiblePapers = useMemo(() => {
    const needle = query.trim().toLowerCase()
    return papers.filter(activeCollection.match).filter((paper) => {
      if (!needle) return true
      return [paper.title, paper.source, paper.publisher, String(paper.year), ...paper.tags]
        .join(' ')
        .toLowerCase()
        .includes(needle)
    })
  }, [activeCollection, query])

  useEffect(() => {
    const query900 = window.matchMedia('(max-width: 900px)')
    const sync = () => {
      if (query900.matches) {
        setSidebarOpen(false)
        setAgentOpen(false)
      }
    }
    sync()
    query900.addEventListener('change', sync)
    return () => query900.removeEventListener('change', sync)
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

  function showToast(message) {
    setToast(message)
    clearTimeout(toastTimer.current)
    toastTimer.current = setTimeout(() => setToast(''), 1800)
  }

  function runAgent(text) {
    const prompt = text.trim()
    if (!prompt) return

    const stamp = `${Date.now()}-${Math.random().toString(16).slice(2)}`
    const reply = buildReply(prompt, selectedPaper)

    setMessages((current) => [
      ...current,
      { id: `u-${stamp}`, role: 'user', text: prompt },
      {
        id: `a-${stamp}`,
        role: 'agent',
        text: '正在运行…',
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

  function sendAgent() {
    runAgent(agentInput)
  }

  function insertPrompt(text) {
    setAgentInput(text)
    setAgentOpen(true)
    showToast('已插入 Agent 输入框')
  }

  function openPaper(paper) {
    setSelectedPaper(paper)
    setActiveTab('paper')
    if (window.matchMedia('(max-width: 900px)').matches) {
      setSidebarOpen(false)
      setAgentOpen(false)
    }
  }

  function selectTab(tab) {
    setActiveTab(tab)
    if (window.matchMedia('(max-width: 900px)').matches) {
      setSidebarOpen(false)
    }
  }

  function selectCollection(next) {
    setCollection(next)
    setActiveTab('overview')
    if (window.matchMedia('(max-width: 900px)').matches) {
      setSidebarOpen(false)
    }
  }

  function addTemplate() {
    const id = `template-${Date.now()}`
    setTemplates((current) => [
      ...current,
      {
        id,
        name: '未命名模板.md',
        sections: [
          { heading: '新模板', body: '从这里开始编辑模板内容。' },
          { heading: '提示', body: '在真实应用中，模板会保存到书库的 templates 文件夹。' },
        ],
      },
    ])
    setActiveTemplateId(id)
    showToast('已新建模板')
  }

  function addPrompt() {
    setPrompts((current) => [
      ...current,
      {
        id: `prompt-${Date.now()}`,
        title: '新提示词',
        text: '在这里输入你的常用指令，然后插入右侧 Agent。',
      },
    ])
    showToast('已新建提示词')
  }

  let content = null
  if (activeTab === 'graph') {
    content = <Graph selectedPaper={selectedPaper} onOpenPaper={openPaper} showToast={showToast} />
  } else if (activeTab === 'templates') {
    content = (
      <Templates
        templates={templates}
        activeId={activeTemplateId}
        onSelect={setActiveTemplateId}
        onNew={addTemplate}
        showToast={showToast}
      />
    )
  } else if (activeTab === 'prompts') {
    content = <Prompts prompts={prompts} onInsert={insertPrompt} onNew={addPrompt} />
  } else if (activeTab === 'paper' && selectedPaper) {
    content = (
      <Detail
        key={selectedPaper.id}
        paper={selectedPaper}
        onAgent={(text) => {
          runAgent(text)
          showToast('已交给 Agent')
        }}
        showToast={showToast}
      />
    )
  } else {
    content = (
      <Overview
        items={visiblePapers}
        total={papers.length}
        selectedPaper={selectedPaper}
        onOpenPaper={openPaper}
        onClear={() => {
          setCollection('all')
          setQuery('')
        }}
        collectionLabel={activeCollection.label}
        query={query}
        showToast={showToast}
      />
    )
  }

  return (
    <section className="demo-section" id="demo" aria-label="OpenLiterature 在线演示">
      <div className="demo-inner">
        <div className="demo-heading">
          <h2>
            <span className="demo-heading-dot" aria-hidden="true" />
            在线演示
          </h2>
          <p>点击标签页、文献条目和 Agent 建议，直接体验。</p>
        </div>

        <div className="demo-window">
          <div className="demo-titlebar">
            <div className="demo-brand">
              <img src={iconSvg} alt="" width="22" height="22" />
              <span className="demo-brand-name">OpenLiterature</span>
              <span className="demo-mode-chip">演示</span>
            </div>

            <label className="demo-search">
              <DemoIcon name="search" size={12} />
              <input
                value={query}
                aria-label="搜索文献"
                placeholder="搜索标题、作者、标签..."
                onChange={(event) => {
                  setQuery(event.target.value)
                  if (activeTab !== 'overview') setActiveTab('overview')
                }}
              />
              <kbd>Ctrl F</kbd>
            </label>

            <div className="demo-titlebar-actions">
              <button
                type="button"
                className="demo-icon-button demo-optional"
                title="设置"
                onClick={() => showToast('演示：设置面板')}
              >
                <DemoIcon name="settings" size={13} />
              </button>
              <button
                type="button"
                className={`demo-icon-button ${sidebarOpen ? 'active' : ''}`}
                title="显示/隐藏侧栏"
                aria-pressed={sidebarOpen}
                onClick={() => setSidebarOpen((value) => !value)}
              >
                <DemoIcon name="panel-left" size={13} />
              </button>
              <button
                type="button"
                className={`demo-icon-button ${agentOpen ? 'active' : ''}`}
                title="显示/隐藏 Agent"
                aria-pressed={agentOpen}
                onClick={() => setAgentOpen((value) => !value)}
              >
                <DemoIcon name="panel-right" size={13} />
              </button>
              <div className="demo-window-controls demo-optional" aria-hidden="true">
                <span>—</span>
                <span>□</span>
                <span>×</span>
              </div>
            </div>
          </div>

          <div className="demo-tabs">
            {baseTabs.map((tab) => (
              <button
                type="button"
                key={tab.id}
                className={`demo-tab ${activeTab === tab.id ? 'active' : ''}`}
                onClick={() => selectTab(tab.id)}
              >
                {tab.label}
              </button>
            ))}

            {selectedPaper && (
              <div className={`demo-tab demo-paper-tab ${activeTab === 'paper' ? 'active' : ''}`}>
                <button
                  type="button"
                  className="demo-tab-main"
                  onClick={() => selectTab('paper')}
                  title={selectedPaper.title}
                >
                  <DemoIcon name="doc" size={10} />
                  <span>{selectedPaper.title}</span>
                </button>
                <button
                  type="button"
                  className="demo-tab-close"
                  aria-label="关闭论文标签页"
                  onClick={() => {
                    setSelectedPaper(null)
                    setActiveTab('overview')
                  }}
                >
                  <DemoIcon name="close" size={9} />
                </button>
              </div>
            )}

            <button
              type="button"
              className="demo-tab-add"
              title="打开最近文献"
              onClick={() => openPaper(papers[0])}
            >
              <DemoIcon name="plus" size={12} />
            </button>
          </div>

          <div className="demo-body">
            {sidebarOpen && (
              <Sidebar
                collection={collection}
                onCollection={selectCollection}
                onOpenPaper={openPaper}
                selectedPaper={selectedPaper}
                showToast={showToast}
              />
            )}

            <main className="demo-main">
              <div className="demo-content">{content}</div>
            </main>

            {agentOpen && (
              <AgentPanel
                messages={messages}
                input={agentInput}
                setInput={setAgentInput}
                onSend={sendAgent}
                onSuggestion={runAgent}
                selectedPaper={selectedPaper}
                onClose={() => setAgentOpen(false)}
              />
            )}
          </div>

          <div className="demo-status">
            <span>本地书库 · {papers.length} 篇文献 · 演示数据</span>
            <span>RUST · GPUI · 在线演示</span>
          </div>

          {toast && (
            <div className="demo-toast" role="status">
              {toast}
            </div>
          )}
        </div>

        <div className="demo-charts">
          <p className="demo-charts-label">性能对比</p>
          {[
            {
              src: shotMemory,
              alt: 'OpenLiterature 与 Zotero 内存占用对比',
              width: 3173,
              height: 1055,
            },
            {
              src: shotDisk,
              alt: 'OpenLiterature 与 Zotero 磁盘占用对比',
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
