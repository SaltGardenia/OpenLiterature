import { useEffect, useMemo, useRef, useState } from 'react'
import DemoIcon from './demoIcons'
import { agentSuggestions, graphEdges, graphNodes, papers } from './demoData'

export function Graph({ selectedPaper, onOpenPaper, showToast }) {
  const [seed, setSeed] = useState(0)

  const nodes = useMemo(
    () =>
      graphNodes.map((node, index) => ({
        ...node,
        x: node.x + Math.sin((seed + index) * 1.7) * 12,
        y: node.y + Math.cos((seed + index) * 1.3) * 9,
      })),
    [seed],
  )

  const nodeMap = useMemo(() => new Map(nodes.map((node) => [node.id, node])), [nodes])
  const degrees = useMemo(() => {
    const map = new Map()
    for (const [from, to] of graphEdges) {
      map.set(from, (map.get(from) || 0) + 1)
      map.set(to, (map.get(to) || 0) + 1)
    }
    return map
  }, [])

  return (
    <div className="demo-graph">
      <div className="demo-graph-info">
        <strong>关系图谱</strong>
        <span>
          {nodes.length} 个节点 · {graphEdges.length} 条关联 · 点击节点打开论文
        </span>
        <button
          type="button"
          className="demo-graph-refresh"
          onClick={() => {
            setSeed((value) => value + 1)
            showToast('已重新排布关系图')
          }}
        >
          <DemoIcon name="refresh" size={11} />
          重新排布
        </button>
      </div>

      <svg className="demo-graph-svg" viewBox="0 0 900 460" role="img" aria-label="OpenLiterature 文献关系图">
        {graphEdges.map(([from, to]) => {
          const a = nodeMap.get(from)
          const b = nodeMap.get(to)
          if (!a || !b) return null
          return (
            <line
              key={`${from}-${to}`}
              x1={a.x}
              y1={a.y}
              x2={b.x}
              y2={b.y}
              stroke="rgba(37, 99, 235, 0.16)"
              strokeWidth="1"
            />
          )
        })}

        {nodes.map((node) => {
          const paper = papers.find((item) => item.id === node.id)
          const active = selectedPaper?.id === node.id
          const radius = 8 + Math.min(degrees.get(node.id) || 0, 6)
          return (
            <g
              key={node.id}
              className={`demo-node ${active ? 'active' : ''}`}
              role="button"
              tabIndex={0}
              aria-label={`打开 ${paper?.title || node.short}`}
              onClick={() => paper && onOpenPaper(paper)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' || event.key === ' ') {
                  event.preventDefault()
                  if (paper) onOpenPaper(paper)
                }
              }}
            >
              <title>{paper?.title || node.short}</title>
              <circle cx={node.x} cy={node.y} r={radius} />
              <text x={node.x} y={node.y + radius + 13} textAnchor="middle">
                {node.short}
              </text>
            </g>
          )
        })}
      </svg>
    </div>
  )
}

export function Templates({ templates, activeId, onSelect, onNew, showToast }) {
  const active = templates.find((item) => item.id === activeId) || templates[0]

  return (
    <div className="demo-templates">
      <div className="demo-page-head">
        <span className="demo-page-title">模板</span>
        <span className="demo-count">{templates.length} TEMPLATES</span>
        <button type="button" className="demo-primary-button" onClick={onNew}>
          <DemoIcon name="plus" size={11} />
          新建模板
        </button>
      </div>
      <p className="demo-page-desc">模板保存在书库根目录的 templates 文件夹，可直接编辑。</p>

      <div className="demo-templates-grid">
        <div className="demo-template-list">
          {templates.map((template) => (
            <div
              key={template.id}
              className={`demo-template-row ${template.id === active?.id ? 'active' : ''}`}
            >
              <button type="button" className="demo-template-main" onClick={() => onSelect(template.id)}>
                <DemoIcon name="doc" size={13} />
                <span>{template.name}</span>
              </button>
              <button
                type="button"
                className="demo-icon-button"
                title="编辑模板"
                onClick={() => showToast(`演示：编辑 ${template.name}`)}
              >
                <DemoIcon name="pencil" size={11} />
              </button>
            </div>
          ))}
        </div>

        <div className="demo-template-preview">
          <p className="demo-pre-title">templates / {active?.name}</p>
          <h3>{active?.name.replace(/\.md$/, '')}</h3>
          {active?.sections.map((section) => (
            <div key={section.heading}>
              <h4>{section.heading}</h4>
              <p>{section.body}</p>
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}

export function Prompts({ prompts, onInsert, onNew }) {
  return (
    <div className="demo-prompts">
      <div className="demo-page-head">
        <span className="demo-page-title">提示词</span>
        <span className="demo-count">{prompts.length} PROMPTS</span>
        <button type="button" className="demo-primary-button" onClick={onNew}>
          <DemoIcon name="plus" size={11} />
          新建提示词
        </button>
      </div>
      <p className="demo-page-desc">把常用指令保存成卡片，一键插入右侧 Agent。</p>

      <div className="demo-prompt-grid">
        {prompts.map((prompt, index) => (
          <article className="demo-prompt-card" key={prompt.id}>
            <div className="demo-prompt-title">
              <span>{String(index + 1).padStart(2, '0')}</span>
              {prompt.title}
            </div>
            <p className="demo-prompt-text">{prompt.text}</p>
            <button type="button" className="demo-prompt-insert" onClick={() => onInsert(prompt.text)}>
              <DemoIcon name="spark" size={10} />
              插入 Agent
            </button>
          </article>
        ))}
      </div>
    </div>
  )
}

export function AgentPanel({ messages, input, setInput, onSend, onSuggestion, selectedPaper, onClose }) {
  const scrollRef = useRef(null)

  useEffect(() => {
    const node = scrollRef.current
    if (node) {
      node.scrollTop = node.scrollHeight
    }
  }, [messages])

  return (
    <aside className="demo-agent">
      <div className="demo-agent-head">
        <span className="demo-agent-spark">
          <DemoIcon name="spark" size={13} />
        </span>
        <span className="demo-agent-title">Agent</span>
        <span className="demo-demo-chip">演示</span>
        <span className="demo-agent-model">marvis · deepseek-v4-1-flash</span>
        <button type="button" className="demo-icon-button" title="收起 Agent" onClick={onClose}>
          <DemoIcon name="close" size={11} />
        </button>
      </div>

      <div className="demo-agent-messages" ref={scrollRef}>
        {messages.length === 0 ? (
          <div className="demo-agent-empty">
            <span className="demo-avatar">
              <DemoIcon name="spark" size={18} />
            </span>
            <strong>整理你的文献库</strong>
            <p>检索、下载、导入、补全元数据、写笔记，每一步都会显示工具调用和结果。</p>
            <div className="demo-suggestions">
              {agentSuggestions.map((suggestion) => (
                <button
                  type="button"
                  key={suggestion}
                  className="demo-suggestion"
                  onClick={() => onSuggestion(suggestion)}
                >
                  {suggestion}
                </button>
              ))}
            </div>
          </div>
        ) : (
          messages.map((message) => (
            <div className={`demo-msg ${message.role}`} key={message.id}>
              <div className="demo-bubble">{message.text}</div>
              {message.tools?.map((tool) => (
                <div className="demo-tool" key={`${message.id}-${tool.name}`}>
                  <span className={`demo-tool-dot ${message.pending ? 'pending' : ''}`} />
                  <span>{tool.name}</span>
                  <span className="demo-tool-result">{message.pending ? '运行中…' : tool.result}</span>
                </div>
              ))}
            </div>
          ))
        )}
      </div>

      <div className="demo-agent-input">
        {selectedPaper && (
          <div className="demo-context">
            <DemoIcon name="doc" size={10} />
            <span>{selectedPaper.title}</span>
          </div>
        )}
        <div className="demo-agent-form">
          <textarea
            rows="1"
            value={input}
            placeholder="让 agent 检索、下载、补齐元数据或写笔记…"
            aria-label="给 Agent 发送消息"
            onChange={(event) => setInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && !event.shiftKey) {
                event.preventDefault()
                onSend()
              }
            }}
          />
          <button
            type="button"
            className="demo-send"
            title="发送"
            disabled={!input.trim()}
            onClick={onSend}
          >
            <DemoIcon name="send" size={12} />
          </button>
        </div>
        <div className="demo-agent-foot">
          <span>marvis · deepseek-v4-1-flash</span>
          <span>ctx 42.1k / 128k</span>
        </div>
      </div>
    </aside>
  )
}
