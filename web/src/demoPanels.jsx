import { useEffect, useMemo, useRef, useState } from 'react'
import AppIcon from './demoIcons'
import { agentPrompts, agentSuggestions } from './demoData'
import {
  localizeAgentSuggestion,
  localizePrompt,
  localizeTemplate,
} from './demoTranslations'
import { useI18n } from './i18n.jsx'

function buildGraph(items, forces) {
  const ordered = [...items].sort((a, b) => a.key.localeCompare(b.key))
  const nodes = ordered.map((item) => ({ ...item }))
  const byKey = new Map(nodes.map((node) => [node.key, node]))
  const indexOf = new Map(nodes.map((node, index) => [node.key, index]))
  const edges = []
  const seen = new Set()

  for (const item of ordered) {
    for (const link of item.noteLinks) {
      if (!byKey.has(link.key) || link.key === item.key) continue
      const a = indexOf.get(item.key)
      const b = indexOf.get(link.key)
      const pair = [Math.min(a, b), Math.max(a, b)]
      const id = pair.join('|')
      if (seen.has(id)) continue
      seen.add(id)
      edges.push(pair)
    }
  }

  const degree = new Map()
  for (const [a, b] of edges) {
    degree.set(a, (degree.get(a) || 0) + 1)
    degree.set(b, (degree.get(b) || 0) + 1)
  }

  // Port of `layout()` in src/ui/graph_view.rs. The source uses these
  // Obsidian-like defaults: center 0.52, repel 10, attract 1, distance 250.
  const goldenAngle = 2.3999631
  const positions = nodes.map((_, index) => {
    const angle = index * goldenAngle
    const radius =
      nodes.length <= 10
        ? 0.18
        : 0.06 + 0.32 * Math.sqrt((index + 0.5) / nodes.length)
    return [0.5 + radius * Math.cos(angle), 0.5 + radius * Math.sin(angle)]
  })

  const ideal = (0.55 / Math.sqrt(nodes.length)) * Math.min(2, Math.max(0.25, forces.distance / 250))
  const repel = Math.max(0, forces.repel) * 0.00022
  const attract = Math.max(0, forces.attract) * 0.0042
  const center = Math.max(0, forces.center) * 0.01346

  for (let step = 0; step < 360; step += 1) {
    const displacement = nodes.map(() => [0, 0])

    for (let i = 0; i < nodes.length; i += 1) {
      for (let j = i + 1; j < nodes.length; j += 1) {
        const dx = positions[i][0] - positions[j][0]
        const dy = positions[i][1] - positions[j][1]
        const distance = Math.max(0.001, Math.sqrt(dx * dx + dy * dy))
        const force = ((ideal * ideal) / distance) * repel
        const ux = dx / distance
        const uy = dy / distance
        displacement[i][0] += ux * force
        displacement[i][1] += uy * force
        displacement[j][0] -= ux * force
        displacement[j][1] -= uy * force
      }
    }

    for (const [a, b] of edges) {
      const dx = positions[a][0] - positions[b][0]
      const dy = positions[a][1] - positions[b][1]
      const distance = Math.max(0.001, Math.sqrt(dx * dx + dy * dy))
      const force = ((distance * distance) / ideal) * attract
      const ux = dx / distance
      const uy = dy / distance
      displacement[a][0] -= ux * force
      displacement[a][1] -= uy * force
      displacement[b][0] += ux * force
      displacement[b][1] += uy * force
    }

    for (let i = 0; i < nodes.length; i += 1) {
      displacement[i][0] += (0.5 - positions[i][0]) * center
      displacement[i][1] += (0.5 - positions[i][1]) * center
      positions[i][0] = Math.min(0.91, Math.max(0.09, positions[i][0] + displacement[i][0]))
      positions[i][1] = Math.min(0.91, Math.max(0.09, positions[i][1] + displacement[i][1]))
    }
  }

  return {
    nodes: nodes.map((node, index) => ({
      ...node,
      x: positions[index][0],
      y: positions[index][1],
      degree: degree.get(index) || 0,
      label: node.title,
    })),
    edges: edges.map(([a, b]) => [nodes[a], nodes[b]]),
  }
}

// Mirrors src/ui/graph_view.rs (layout ported from its `layout()` function).
export function Graph({ items, selectedId, onOpenItem, onToast }) {
  const { t } = useI18n()
  const [zoom, setZoom] = useState(1)
  const [settingsOpen, setSettingsOpen] = useState(true)
  const [arrows, setArrows] = useState(false)
  const [textOpacity, setTextOpacity] = useState(1)
  const [nodeScale, setNodeScale] = useState(1)
  const [linkWidth, setLinkWidth] = useState(1)
  const [centerForce, setCenterForce] = useState(0.52)
  const [repelForce, setRepelForce] = useState(10)
  const [attractForce, setAttractForce] = useState(1)
  const [distance, setDistance] = useState(250)
  const forces = useMemo(
    () => ({
      center: centerForce,
      repel: repelForce,
      attract: attractForce,
      distance,
    }),
    [centerForce, repelForce, attractForce, distance],
  )
  const graph = useMemo(() => buildGraph(items, forces), [items, forces])

  return (
    <div className="app-graph">
      <svg className="app-graph-edges" viewBox="0 0 100 100" preserveAspectRatio="none">
        <defs>
          <marker
            id="app-graph-arrow"
            viewBox="0 0 10 10"
            refX="9"
            refY="5"
            markerWidth="5"
            markerHeight="5"
            orient="auto-start-reverse"
          >
            <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--app-border)" />
          </marker>
        </defs>
        {graph.edges.map(([a, b]) => (
          <line
            key={`${a.key}-${b.key}`}
            x1={a.x * 100}
            y1={a.y * 100}
            x2={b.x * 100}
            y2={b.y * 100}
            strokeWidth={linkWidth}
            markerEnd={arrows ? 'url(#app-graph-arrow)' : undefined}
          />
        ))}
      </svg>

      <div className="app-graph-layer" style={{ transform: `scale(${zoom})` }}>
        {graph.nodes.map((node) => {
          const diameter = Math.min(22, 10 + Math.sqrt(node.degree) * 3) * nodeScale
          return (
            <button
              type="button"
              key={node.key}
              className={`app-graph-node ${selectedId === node.id ? 'active' : ''}`}
              style={{ left: `${node.x * 100}%`, top: `${node.y * 100}%`, marginTop: -diameter / 2 }}
              title={node.title}
              onClick={() => onOpenItem(node)}
            >
              <span
                className="app-graph-dot"
                style={{ width: diameter, height: diameter }}
              />
              <span className="app-graph-label" style={{ opacity: textOpacity }}>{node.label}</span>
            </button>
          )
        })}
      </div>

      <div className="app-graph-info">
        <strong>{t('关系图谱', 'Relationship graph')}</strong>
        <span>
          {t(
            `${graph.nodes.length} 个节点 · ${graph.edges.length} 条双链 · 0 个未解析`,
            `${graph.nodes.length} nodes · ${graph.edges.length} links · 0 unresolved`,
          )}
        </span>
        <span>{t('滚轮缩放 · 拖动节点 · 按住空白移动画布', 'Scroll to zoom · drag nodes · drag empty space to pan')}</span>
      </div>

      <div className="app-graph-controls">
        <button type="button" onClick={() => setZoom((value) => Math.max(0.45, Math.round((value - 0.2) * 10) / 10))}>
          −
        </button>
        <span>{Math.round(zoom * 100)}%</span>
        <button type="button" onClick={() => setZoom((value) => Math.min(2.6, Math.round((value + 0.2) * 10) / 10))}>
          +
        </button>
        <button type="button" title={t('重置缩放', 'Reset zoom')} onClick={() => setZoom(1)}>
          <AppIcon name="refresh" size={11} />
        </button>
        <i />
        <button
          type="button"
          title={t('外观与力度', 'Appearance and forces')}
          className={settingsOpen ? 'active' : ''}
          onClick={() => setSettingsOpen((value) => !value)}
        >
          <AppIcon name="settings" size={11} />
        </button>
      </div>

      {settingsOpen && (
        <div className="app-graph-settings">
          <div className="app-graph-settings-head">
            <span>{t('外观', 'Appearance')}</span>
            <button type="button" onClick={() => setSettingsOpen(false)}>
              <AppIcon name="x" size={9} />
            </button>
          </div>

          <div className="app-graph-toggle-row">
            <span>{t('箭头', 'Arrows')}</span>
            <button
              type="button"
              className={`app-graph-toggle ${arrows ? 'on' : ''}`}
              onClick={() => setArrows((value) => !value)}
            >
              <i />
            </button>
          </div>

          <GraphSlider label={t('文本透明度', 'Text opacity')} value={textOpacity.toFixed(2)} min={0} max={1} step={0.05} onChange={setTextOpacity} />
          <GraphSlider label={t('节点大小', 'Node size')} value={`${nodeScale.toFixed(2)}x`} min={0.5} max={2.5} step={0.1} onChange={setNodeScale} />
          <GraphSlider label={t('连线粗细', 'Link width')} value={`${linkWidth.toFixed(2)}x`} min={0.5} max={4} step={0.1} onChange={setLinkWidth} />

          <button type="button" className="app-graph-replay" onClick={() => onToast(t('已重新播放布局', 'Layout animation replayed'))}>
            {t('播放动画', 'Replay animation')}
          </button>

          <hr className="app-divider" />
          <strong className="app-graph-settings-title">{t('力度', 'Forces')}</strong>
          <GraphSlider label={t('图谱向心力', 'Center force')} value={centerForce.toFixed(2)} min={0} max={1} step={0.01} onChange={setCenterForce} />
          <GraphSlider label={t('节点间排斥力', 'Node repulsion')} value={repelForce.toFixed(2)} min={1} max={30} step={0.5} onChange={setRepelForce} />
          <GraphSlider label={t('相连节点吸引力', 'Link attraction')} value={attractForce.toFixed(2)} min={0} max={3} step={0.05} onChange={setAttractForce} />
          <GraphSlider label={t('连线长度', 'Link distance')} value={String(distance)} min={60} max={480} step={10} onChange={setDistance} />
        </div>
      )}
    </div>
  )
}

function GraphSlider({ label, value, min, max, step, onChange }) {
  return (
    <label className="app-graph-slider">
      <span>
        <em>{label}</em>
        <b>{value}</b>
      </span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={typeof value === 'string' ? Number.parseFloat(value) : value}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </label>
  )
}

// Mirrors OpenLiterature::render_templates_page (src/app.rs).
export function Templates({ templates, onNew, onToast }) {
  const { lang, t } = useI18n()

  return (
    <div className="app-page-pad">
      <div className="app-page-head">
        <div className="app-page-heading">
          <h2>{t('模板', 'Templates')}</h2>
          <p>{t('模板保存在书库根目录的 templates 文件夹，可直接编辑。', 'Templates live in the templates folder at the library root and can be edited directly.')}</p>
        </div>
        <div className="app-page-spacer" />
        <button type="button" className="app-primary-button" onClick={onNew}>
          <AppIcon name="plus" size={11} />
          {t('新建模板', 'New template')}
        </button>
      </div>
      <div className="app-page-gap" />
      <div className="app-template-list">
        {templates.map((template) => {
          const localized = localizeTemplate(template, lang)
          return (
            <div
              className="app-template-row"
              key={template.name}
              role="button"
              tabIndex={0}
              onClick={() => onToast(t(`演示：打开 ${template.name}`, `Demo: open ${localized.name}`))}
              onKeyDown={(event) => {
                if (event.key === 'Enter' || event.key === ' ') {
                  event.preventDefault()
                  onToast(t(`演示：打开 ${template.name}`, `Demo: open ${localized.name}`))
                }
              }}
            >
              <AppIcon name="file-text" size={12} className="app-accent-icon" />
              <span>{localized.name}</span>
              <button
                type="button"
                className="app-icon-button"
                title={t('重命名模板', 'Rename template')}
                onClick={(event) => {
                  event.stopPropagation()
                  onToast(t(`演示：重命名 ${template.name}`, `Demo: rename ${localized.name}`))
                }}
              >
                <AppIcon name="pencil" size={11} />
              </button>
            </div>
          )
        })}
      </div>
    </div>
  )
}

// Mirrors OpenLiterature::render_prompts_page (src/app.rs).
export function Prompts({ prompts, onInsert, onNew, onToast }) {
  const { lang, t } = useI18n()

  return (
    <div className="app-page-pad">
      <div className="app-page-head">
        <div className="app-page-heading">
          <h2>{t('提示词', 'Prompts')}</h2>
          <p>{t('把常用指令保存成卡片，一键插入右侧 Agent。', 'Save reusable instructions as cards and insert them into the Agent with one click.')}</p>
        </div>
        <div className="app-page-spacer" />
        <button type="button" className="app-primary-button" onClick={onNew}>
          <AppIcon name="plus" size={11} />
          {t('新建提示词', 'New prompt')}
        </button>
      </div>
      <div className="app-page-gap" />
      <div className="app-prompt-grid">
        {prompts.map((prompt) => {
          const localized = localizePrompt(prompt, lang)
          return (
            <article className="app-prompt-card" key={prompt.title}>
              <div className="app-prompt-head">
                <AppIcon name="sparkles" size={12} className="app-accent-icon" />
                <h3>{localized.title}</h3>
                <button
                  type="button"
                  className="app-icon-button"
                  title={t('编辑提示词', 'Edit prompt')}
                  onClick={() => onToast(t(`演示：编辑 ${prompt.title}`, `Demo: edit ${localized.title}`))}
                >
                  <AppIcon name="pencil" size={11} />
                </button>
              </div>
              <p>{localized.text}</p>
              <div className="app-prompt-footer">
                <button type="button" className="app-primary-button small" onClick={() => onInsert(localized.text)}>
                  <AppIcon name="arrow-up" size={10} />
                  {t('插入 Agent', 'Insert into Agent')}
                </button>
              </div>
            </article>
          )
        })}
      </div>
    </div>
  )
}

// Mirrors AgentPanel::render (src/agent/panel.rs): header, transcript, composer.
export function AgentPanel({
  messages,
  input,
  setInput,
  onSend,
  onSuggestion,
  onClose,
  onToast,
}) {
  const { lang, t } = useI18n()
  const scrollRef = useRef(null)

  useEffect(() => {
    const node = scrollRef.current
    if (node) {
      node.scrollTop = node.scrollHeight
    }
  }, [messages])

  const suggestions = agentSuggestions.map((title, index) =>
    localizeAgentSuggestion(title, agentPrompts[index], index, lang),
  )

  return (
    <aside className="app-agent">
      <div className="app-agent-header">
        <span className="app-agent-title">Agent</span>
        <div className="app-agent-spacer" />
        <button type="button" className="app-icon-button" title={t('历史对话', 'Chat history')} onClick={() => onToast(t('演示：历史对话', 'Demo: chat history'))}>
          <AppIcon name="clock" size={12} />
        </button>
        <button type="button" className="app-icon-button" title={t('Agent 设置', 'Agent settings')} onClick={() => onToast(t('演示：Agent 设置', 'Demo: Agent settings'))}>
          <AppIcon name="settings" size={12} />
        </button>
        <button type="button" className="app-icon-button" title={t('新对话', 'New chat')} onClick={() => onToast(t('演示：新对话', 'Demo: new chat'))}>
          <AppIcon name="plus" size={12} />
        </button>
        <button type="button" className="app-icon-button" title={t('关闭右侧边栏', 'Close right sidebar')} onClick={onClose}>
          <AppIcon name="x" size={11} />
        </button>
      </div>

      <div className="app-agent-transcript" ref={scrollRef}>
        {messages.length === 0 ? (
          <div className="app-agent-empty">
            <span className="app-agent-empty-icon">
              <AppIcon name="sparkles" size={21} />
            </span>
            <strong>{t('整理你的文献库', 'Organize your library')}</strong>
            <p>{t('检索、下载、导入、补元数据、写笔记。每一步都会显示工具调用和结果。', 'Search, download, import, enrich metadata, and write notes. Every step shows its tool calls and results.')}</p>
            <div className="app-agent-suggestions">
              {suggestions.map((suggestion) => (
                <button
                  type="button"
                  key={suggestion.title}
                  className="app-agent-suggestion"
                  onClick={() => onSuggestion(suggestion)}
                >
                  {suggestion.title}
                </button>
              ))}
            </div>
          </div>
        ) : (
          messages.map((message) => (
            <div className={`app-message ${message.role}`} key={message.id}>
              <div className="app-message-bubble">{message.text}</div>
              {message.tools?.map((tool) => (
                <div className="app-tool" key={`${message.id}-${tool.name}`}>
                  <i className={message.pending ? 'pending' : ''} />
                  <span>{tool.name}</span>
                  <em>{message.pending ? t('运行中…', 'Running…') : tool.result}</em>
                </div>
              ))}
            </div>
          ))
        )}
      </div>

      <div className="app-composer">
        <div className="app-composer-box">
          <textarea
            rows="1"
            value={input}
            placeholder={t('让 agent 检索、下载、补齐元数据或写笔记…', 'Ask the agent to search, download, enrich metadata, or write notes…')}
            aria-label={t('给 Agent 发送消息', 'Send a message to the Agent')}
            onChange={(event) => setInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && !event.shiftKey) {
                event.preventDefault()
                onSend()
              }
            }}
          />
          <div className="app-composer-footer">
            <button type="button" className="app-model-pill" onClick={() => onToast(t('演示：切换模型', 'Demo: switch model'))}>
              <AppIcon name="sparkles" size={9} />
              <span>marvis · deepseek-v4-1-flash-261017</span>
              <AppIcon name="chevron-down" size={8} />
            </button>
            <div className="app-agent-spacer" />
            <button
              type="button"
              className="app-send"
              title={t('发送 · Enter', 'Send · Enter')}
              disabled={!input.trim()}
              onClick={onSend}
            >
              <AppIcon name="arrow-up" size={12} />
            </button>
          </div>
        </div>
      </div>
    </aside>
  )
}
