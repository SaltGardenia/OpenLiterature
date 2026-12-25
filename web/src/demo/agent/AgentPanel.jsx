import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { humanSchedule } from '../data'
import { MarkdownBlocks } from '../markdown'
import { useDemo } from '../state'
import { contextLimit, modelLabel, permissionLabel } from './engine'
import { useAgentRunner } from './useAgentRunner'

const SUGGESTIONS = [
  {
    zh: '找 30 篇 LLM 经典论文并补齐元数据',
    en: 'Find 30 classic LLM papers and fill in their metadata',
    promptZh:
      '找 30 篇 LLM 经典论文，导入书库并补齐标题、作者、年份、会议和 DOI；与现有书库比对，最后核对总数。',
    promptEn:
      'Find 30 classic LLM papers, import them into the library, fill in title, authors, year, venue and DOI, compare with existing items, and verify the total.',
  },
  {
    zh: '总结当前论文并写一篇笔记',
    en: 'Summarize the current paper and write a note',
    promptZh:
      '读取当前打开的论文，按模板结构写一篇精读笔记并追加到 notes.md，最后给出一句话结论。',
    promptEn:
      'Read the currently open paper, write structured notes following the template, append them to notes.md, and end with a one-sentence takeaway.',
  },
  {
    zh: '检查书库缺失的 DOI 与年份',
    en: 'Check the library for missing DOIs and years',
    promptZh:
      '检查书库中缺少 DOI、年份或作者的条目，先联网核实，再补齐可以确认的字段；无法确认的列出来让我决定。',
    promptEn:
      'Check for items missing a DOI, year or authors. Verify online and fill in confirmed values; list uncertain ones for me to decide.',
  },
]

export default function AgentPanel() {
  const { state, dispatch, t, itemMap } = useDemo()
  const { send, stop } = useAgentRunner()
  const [modelOpen, setModelOpen] = useState(false)
  const [permissionOpen, setPermissionOpen] = useState(false)
  const scrollRef = useRef(null)
  const textRef = useRef(null)
  const agent = state.agent

  const limit = contextLimit(state)
  const used = useMemo(() => {
    const chars = agent.messages.reduce((sum, message) => {
      const tools = (message.tools || []).reduce((value, tool) => value + JSON.stringify(tool.args || {}).length + String(tool.result || '').length, 0)
      return sum + String(message.text || '').length + String(message.thinking || '').length + tools
    }, 0)
    return Math.round((chars + 6200) / 4)
  }, [agent.messages])

  useEffect(() => {
    const node = scrollRef.current
    if (node) node.scrollTop = node.scrollHeight
  }, [agent.messages, agent.running])

  useEffect(() => {
    function onExternalPrompt(event) {
      if (event.detail) send(String(event.detail))
    }
    window.addEventListener('openliterature-demo-agent', onExternalPrompt)
    return () => window.removeEventListener('openliterature-demo-agent', onExternalPrompt)
  })

  const selectedProvider = state.providers.find((provider) => provider.id === agent.model.providerId)
  const conversation = agent.activeConversationId
    ? agent.conversations.find((entry) => entry.id === agent.activeConversationId)
    : null
  const references = agent.references || []

  function submit() {
    send()
    setModelOpen(false)
    setPermissionOpen(false)
  }

  return (
    <aside className="app-agent">
      <div className="app-agent-header">
        <span className="app-agent-title">Agent</span>
        {conversation && <span className="app-agent-conv">{conversation.title}</span>}
        <div className="app-agent-spacer" />
        <button type="button" className={`app-icon-button ${agent.historyOpen ? 'active' : ''}`} title={t('历史对话', 'Chat history')} onClick={() => dispatch({ type: 'AGENT_TOGGLE_HISTORY' })}>
          <Icon name="clock" size={12} />
        </button>
        <button type="button" className="app-icon-button" title={t('Agent 设置', 'Agent settings')} onClick={() => dispatch({ type: 'OPEN_PAGE', kind: 'models' })}>
          <Icon name="settings" size={12} />
        </button>
        <button type="button" className="app-icon-button" title={t('新对话', 'New chat')} onClick={() => dispatch({ type: 'AGENT_NEW' })}>
          <Icon name="plus" size={12} />
        </button>
        <button type="button" className="app-icon-button" title={t('关闭右侧边栏', 'Close right sidebar')} onClick={() => dispatch({ type: 'SET_AGENT_OPEN', value: false })}>
          <Icon name="x" size={11} />
        </button>
      </div>

      {agent.historyOpen && (
        <div className="app-agent-history">
          <div className="app-agent-history-head">
            <span>{t('历史对话', 'Conversations')}</span>
            <em>{agent.conversations.length}</em>
            <button type="button" className="app-icon-button" onClick={() => dispatch({ type: 'AGENT_TOGGLE_HISTORY' })}>
              <Icon name="x" size={9} />
            </button>
          </div>
          {agent.conversations.length === 0 ? (
            <div className="app-agent-history-empty">{t('还没有历史对话', 'No conversations yet')}</div>
          ) : (
            agent.conversations.map((entry) => (
              <button
                type="button"
                key={entry.id}
                className={`app-agent-history-row ${entry.id === agent.activeConversationId ? 'active' : ''}`}
                onClick={() => dispatch({ type: 'AGENT_LOAD_CONVERSATION', id: entry.id })}
              >
                <Icon name="clock" size={10} />
                <span>{entry.title}</span>
                <em>{entry.messages.length}</em>
              </button>
            ))
          )}
        </div>
      )}

      <div className="app-agent-transcript" ref={scrollRef}>
        {agent.messages.length === 0 ? (
          <div className="app-agent-empty">
            <span className="app-agent-empty-icon">
              <Icon name="sparkles" size={21} />
            </span>
            <strong>{t('整理你的文献库', 'Organize your library')}</strong>
            <p>{t('检索、下载、导入、补元数据、写笔记。每一步都会显示工具调用和结果。', 'Search, download, import, enrich metadata, and write notes. Every step shows its tool calls and results.')}</p>
            <div className="app-agent-suggestions">
              {SUGGESTIONS.map((suggestion) => (
                <button
                  type="button"
                  key={suggestion.zh}
                  className="app-agent-suggestion"
                  onClick={() => {
                    send(t(suggestion.promptZh, suggestion.promptEn))
                    textRef.current?.focus()
                  }}
                >
                  {t(suggestion.zh, suggestion.en)}
                </button>
              ))}
            </div>
          </div>
        ) : (
          agent.messages.map((message) => <AgentMessage key={message.id} message={message} />)
        )}
        {agent.running && (
          <div className="app-agent-running">
            <i />
            <span>{t('正在执行', 'Working')}</span>
            <em>step {Math.max(1, agent.step)}</em>
          </div>
        )}
      </div>

      <div className="app-composer">
        {references.length > 0 && (
          <div className="app-agent-references">
            {references.map((reference) => (
              <span className="app-agent-reference" key={reference.id || reference.title}>
                <Icon name="paperclip" size={9} />
                {reference.label || reference.title}
                <button
                  type="button"
                  onClick={() =>
                    dispatch({
                      type: 'AGENT_SET_REFERENCES',
                      references: references.filter((entry) => entry !== reference),
                    })
                  }
                >
                  <Icon name="x" size={8} />
                </button>
              </span>
            ))}
          </div>
        )}
        <div className="app-composer-box">
          <textarea
            ref={textRef}
            rows="2"
            value={agent.input}
            placeholder={t('让 agent 检索、下载、补齐元数据或写笔记…', 'Ask the agent to search, download, enrich metadata, or write notes…')}
            aria-label={t('给 Agent 发送消息', 'Send a message to the Agent')}
            onChange={(event) => dispatch({ type: 'AGENT_INPUT', value: event.target.value })}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && !event.shiftKey) {
                event.preventDefault()
                if (!agent.running) submit()
              }
            }}
          />
          <div className="app-composer-footer">
            <div className="app-composer-popover-wrap">
              <button type="button" className="app-model-pill" onClick={() => { setModelOpen((value) => !value); setPermissionOpen(false) }}>
                <Icon name="sparkles" size={9} />
                <span>{modelLabel(state)}</span>
                <Icon name="chevron-down" size={8} />
              </button>
              {modelOpen && (
                <div className="app-composer-popover model">
                  <div className="app-popover-label">{t('模型', 'MODEL')}</div>
                  {state.providers.map((provider) => (
                    <div key={provider.id} className="app-popover-group">
                      <div className="app-popover-provider">{provider.name}</div>
                      {provider.models.map((model) => {
                        const selected = agent.model.providerId === provider.id && agent.model.modelId === model
                        return (
                          <button
                            type="button"
                            key={model}
                            className={`app-popover-row ${selected ? 'active' : ''}`}
                            onClick={() => {
                              dispatch({ type: 'AGENT_MODEL', value: { providerId: provider.id, modelId: model } })
                              dispatch({ type: 'SET_MODEL', providerId: provider.id, modelId: model })
                              setModelOpen(false)
                            }}
                          >
                            <span>{model}</span>
                            {selected && <Icon name="check" size={10} />}
                          </button>
                        )
                      })}
                    </div>
                  ))}
                  <div className="app-composer-popover-hint">{t('模型选择只影响当前对话与新建任务。', 'Model selection affects this conversation and new tasks.')}</div>
                </div>
              )}
            </div>
            <div className="app-composer-popover-wrap">
              <button type="button" className="app-permission-pill" onClick={() => { setPermissionOpen((value) => !value); setModelOpen(false) }}>
                <Icon name={agent.permission === 'read' ? 'eye' : agent.permission === 'full' ? 'unlock' : 'settings'} size={9} />
                <span>{permissionLabel(agent.permission, t)}</span>
                <Icon name="chevron-down" size={8} />
              </button>
              {permissionOpen && (
                <div className="app-composer-popover permission">
                  <div className="app-popover-label">{t('权限模式', 'PERMISSION')}</div>
                  {[
                    { value: 'read', zh: '只读', en: 'Read only', detailZh: '读取书库和网页，不写入', detailEn: 'Read library and web, no writes' },
                    { value: 'workspace', zh: '工作区内修改', en: 'Workspace write', detailZh: '允许修改书库文件', detailEn: 'Allow library file changes' },
                    { value: 'full', zh: '完全权限', en: 'Full access', detailZh: '允许 shell 与 MCP 工具', detailEn: 'Allow shell and MCP tools' },
                  ].map((mode) => (
                    <button
                      type="button"
                      key={mode.value}
                      className={`app-popover-row permission ${agent.permission === mode.value ? 'active' : ''}`}
                      onClick={() => {
                        dispatch({ type: 'AGENT_PERMISSION', value: mode.value })
                        setPermissionOpen(false)
                      }}
                    >
                      <span>
                        <b>{t(mode.zh, mode.en)}</b>
                        <small>{t(mode.detailZh, mode.detailEn)}</small>
                      </span>
                      {agent.permission === mode.value && <Icon name="check" size={10} />}
                    </button>
                  ))}
                  <div className="app-composer-popover-hint">{t('新会话会重置为工作区内修改。', 'New conversations reset to Workspace write.')}</div>
                </div>
              )}
            </div>
            <div className="app-agent-spacer" />
            <span className="app-context-meter" title={t('当前模型上下文窗口', 'Current model context window')}>
              ctx {formatTokens(used)}/{formatTokens(limit)}
            </span>
            {agent.running ? (
              <button type="button" className="app-send stop" title={t('停止', 'Stop')} onClick={stop}>
                <i />
              </button>
            ) : (
              <button type="button" className="app-send" title={t('发送 · Enter', 'Send · Enter')} disabled={!agent.input.trim()} onClick={submit}>
                <Icon name="arrow-up" size={12} />
              </button>
            )}
          </div>
        </div>
      </div>
    </aside>
  )
}

function AgentMessage({ message }) {
  const { dispatch, t, state } = useDemo()
  const [thinkingOpen, setThinkingOpen] = useState(false)
  if (message.role === 'user') {
    return (
      <div className="app-message user">
        <div className="app-message-bubble">{message.text}</div>
      </div>
    )
  }
  const automation = message.automationId
    ? state.automations.find((entry) => entry.id === message.automationId)
    : null
  return (
    <div className="app-message assistant">
      {message.thinking && (
        <div className="app-thinking">
          <button type="button" className="app-thinking-head" onClick={() => setThinkingOpen((value) => !value)}>
            <Icon name={thinkingOpen ? 'chevron-down' : 'chevron-right'} size={9} />
            {t('思考过程', 'Thinking')}
            {message.pending && <i />}
          </button>
          {thinkingOpen && <div className="app-thinking-body">{message.thinking}</div>}
        </div>
      )}
      {(message.tools || []).length > 0 && (
        <div className="app-tools">
          {message.tools.map((tool, index) => (
            <div className={`app-tool ${tool.pending ? 'pending' : ''} ${tool.stopped ? 'stopped' : ''}`} key={`${tool.name}-${index}`}>
              <i className={tool.pending ? 'pending' : ''} />
              <span>{tool.name}</span>
              <em>{tool.pending ? t('运行中…', 'Running…') : tool.result}</em>
              {!tool.pending && tool.duration && <b>{tool.duration}</b>}
            </div>
          ))}
        </div>
      )}
      {automation && (
        <button
          type="button"
          className="app-agent-automation-card"
          onClick={() => dispatch({ type: 'OPEN_PAGE', kind: 'automations' })}
        >
          <span className="app-agent-automation-icon">
            <Icon name="clock" size={13} />
          </span>
          <span className="app-agent-automation-main">
            <b>{automation.title}</b>
            <small>{humanSchedule(automation.scheduleRule)} · {automation.recurring ? t('持续运行', 'Recurring') : t('单次任务', 'One-shot')}</small>
          </span>
          <span className="app-agent-automation-open">
            {t('去到定时任务', 'Open automations')}
            <Icon name="chevron-right" size={9} />
          </span>
        </button>
      )}
      {message.text && (
        <div className="app-message-content">
          <MarkdownBlocks markdown={message.text} />
        </div>
      )}
      {message.pending && !message.text && (
        <div className="app-message-placeholder">
          <i />
          {t('正在思考…', 'Thinking…')}
        </div>
      )}
    </div>
  )
}

function formatTokens(value) {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}m`
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}k`
  return String(value)
}
