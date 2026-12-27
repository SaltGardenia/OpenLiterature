import { useState } from 'react'
import Icon from '../Icon'
import { useDemo } from '../state'

const MONO = {
  fontFamily: '"Lilex", ui-monospace, monospace',
}

const SECTION_LABEL = {
  color: 'var(--faint, #9b9ba5)',
  fontFamily: '"Lilex", ui-monospace, monospace',
  fontSize: 11.7,
  letterSpacing: '0.09em',
  textTransform: 'uppercase',
}

const CARD = {
  display: 'flex',
  flexDirection: 'column',
  gap: 8,
  minHeight: 212,
  padding: '12px 13px',
  border: '1px solid var(--border, #d9d9e0)',
  borderRadius: 9,
  background: 'var(--panel-alt, #f0f0f3)',
}

const INPUT = {
  width: '100%',
  height: 30,
  padding: '0 9px',
  border: '1px solid var(--border, #d9d9e0)',
  borderRadius: 6,
  background: 'var(--bg, #f5f5f8)',
  color: 'var(--text, #33333a)',
  fontSize: 14.3,
  outline: 'none',
}

const HINT = {
  margin: 0,
  color: 'var(--faint, #9b9ba5)',
  fontSize: 12.4,
  lineHeight: 1.6,
}

function copyText(text) {
  if (navigator.clipboard && navigator.clipboard.writeText) {
    return navigator.clipboard.writeText(text)
  }
  const area = document.createElement('textarea')
  area.value = text
  area.style.position = 'fixed'
  area.style.opacity = '0'
  document.body.appendChild(area)
  area.select()
  try {
    document.execCommand('copy')
  } finally {
    document.body.removeChild(area)
  }
  return Promise.resolve()
}

export default function PromptsPage() {
  const { state, dispatch, t, addTimer } = useDemo()
  const [editingId, setEditingId] = useState(null)
  const [titleDraft, setTitleDraft] = useState('')
  const [textDraft, setTextDraft] = useState('')
  const [confirmId, setConfirmId] = useState(null)
  const [creating, setCreating] = useState(false)
  const [newTitle, setNewTitle] = useState('')
  const [newText, setNewText] = useState('')
  const [formError, setFormError] = useState('')

  function startEdit(prompt) {
    setEditingId(prompt.id)
    setTitleDraft(prompt.title)
    setTextDraft(prompt.text)
    setConfirmId(null)
  }

  function saveEdit() {
    if (!editingId) return
    const title = titleDraft.trim()
    const text = textDraft.trim()
    if (!title || !text) {
      dispatch({ type: 'NOTICE', text: t('标题和内容不能为空', 'Title and content cannot be empty'), kind: 'warning' })
      return
    }
    dispatch({ type: 'UPDATE_PROMPT', id: editingId, patch: { title, text } })
    setEditingId(null)
    dispatch({ type: 'NOTICE', text: t('提示词已更新', 'Prompt updated'), kind: 'success' })
  }

  function copyPrompt(prompt) {
    copyText(prompt.text)
      .then(() => dispatch({ type: 'NOTICE', text: t('提示词已复制到剪贴板', 'Prompt copied to clipboard'), kind: 'success' }))
      .catch(() => dispatch({ type: 'NOTICE', text: t('复制失败，请手动选择文本', 'Copy failed; select the text manually'), kind: 'warning' }))
  }

  function sendToAgent(prompt) {
    dispatch({ type: 'SET_AGENT_OPEN', value: true })
    window.dispatchEvent(new CustomEvent('openliterature-demo-agent', { detail: prompt.text }))
    dispatch({ type: 'NOTICE', text: t('已发送到 Agent', 'Sent to the Agent'), kind: 'success' })
  }

  function deletePrompt(prompt) {
    dispatch({ type: 'DELETE_PROMPT', id: prompt.id })
    setConfirmId(null)
    if (editingId === prompt.id) setEditingId(null)
    dispatch({ type: 'NOTICE', text: t(`已删除提示词「${prompt.title}」`, `Prompt “${prompt.title}” deleted`), kind: 'success' })
  }

  function createPrompt() {
    const title = newTitle.trim()
    const text = newText.trim()
    if (!title || !text) {
      setFormError(t('请填写标题和内容', 'Enter a title and content'))
      return
    }
    dispatch({ type: 'ADD_PROMPT', title, text })
    setCreating(false)
    setNewTitle('')
    setNewText('')
    setFormError('')
    dispatch({ type: 'NOTICE', text: t(`已新建提示词「${title}」`, `Prompt “${title}” created`), kind: 'success' })
  }

  return (
    <div className="app-page app-prompts-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div className="app-page-head" style={{ display: 'flex', alignItems: 'flex-end', gap: 16, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 300 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            AGENT PROMPTS
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 24, lineHeight: 1.2, fontWeight: 600 }}>
            {t('提示词', 'Prompts')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 640, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t('把常用指令保存成卡片，一键发送到右侧 Agent。', 'Save frequent instructions as cards and send them to the Agent with one click.')}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8 }}>
          <span className="app-pill">{state.prompts.length} {t('张卡片', 'cards')}</span>
          <button type="button" className="app-btn primary" onClick={() => setCreating(true)}>
            <Icon name="plus" size={11} />
            {t('新建提示词', 'New prompt')}
          </button>
        </div>
      </div>

      <div className="app-prompts-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 30px' }}>
        {state.prompts.length === 0 ? (
          <div className="app-page-empty" style={{ minHeight: 300, border: '1px dashed var(--border, #d9d9e0)', borderRadius: 10 }}>
            <Icon name="sparkles" size={28} />
            <p style={{ margin: 0 }}>{t('还没有提示词', 'No prompts yet')}</p>
            <span style={{ fontSize: 13 }}>{t('新建第一张卡片，把常用指令保存下来。', 'Create the first card to save a reusable instruction.')}</span>
            <button type="button" className="app-btn primary" onClick={() => setCreating(true)}>
              <Icon name="plus" size={11} />
              {t('新建提示词', 'New prompt')}
            </button>
          </div>
        ) : (
          <div
            className="app-prompt-grid"
            style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(286px, 1fr))', gap: 12, alignItems: 'start' }}
          >
            {state.prompts.map((prompt) => {
              const editing = editingId === prompt.id
              const confirming = confirmId === prompt.id
              if (editing) {
                return (
                  <article
                    key={prompt.id}
                    className="app-card app-prompt-card editing"
                    style={{ ...CARD, borderColor: 'var(--accent, #2f6fdd)', minHeight: 260 }}
                  >
                    <div style={{ display: 'flex', alignItems: 'center', gap: 7 }}>
                      <Icon name="sparkles" size={12} />
                      <span style={SECTION_LABEL}>{t('编辑提示词', 'EDIT PROMPT')}</span>
                    </div>
                    <input
                      className="app-field-input"
                      autoFocus
                      style={{ ...INPUT, fontWeight: 600 }}
                      value={titleDraft}
                      onChange={(event) => setTitleDraft(event.target.value)}
                      placeholder={t('标题', 'Title')}
                      onKeyDown={(event) => {
                        if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) saveEdit()
                        if (event.key === 'Escape') setEditingId(null)
                      }}
                    />
                    <textarea
                      className="app-field-input"
                      style={{ ...INPUT, flex: 1, minHeight: 120, height: 'auto', padding: '7px 8px', resize: 'vertical', lineHeight: 1.6, fontSize: 13.7 }}
                      value={textDraft}
                      onChange={(event) => setTextDraft(event.target.value)}
                      placeholder={t('输入常用指令…', 'Write a reusable instruction…')}
                      onKeyDown={(event) => {
                        if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) saveEdit()
                        if (event.key === 'Escape') setEditingId(null)
                      }}
                    />
                    <div style={{ display: 'flex', alignItems: 'center', gap: 5 }}>
                      <span style={{ ...HINT, flex: 1, fontSize: 10.4 }}>{t('Ctrl+Enter 保存 · Esc 取消', 'Ctrl+Enter save · Esc cancel')}</span>
                      <button type="button" className="app-btn" style={{ height: 26, fontSize: 13 }} onClick={() => setEditingId(null)}>
                        {t('取消', 'Cancel')}
                      </button>
                      <button type="button" className="app-btn primary" style={{ height: 26, fontSize: 13 }} onClick={saveEdit}>
                        {t('保存', 'Save')}
                      </button>
                    </div>
                  </article>
                )
              }
              return (
                <article key={prompt.id} className="app-card app-prompt-card" style={CARD}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 7 }}>
                    <Icon name="sparkles" size={12} />
                    <h3
                      style={{
                        flex: 1,
                        minWidth: 0,
                        margin: 0,
                        overflow: 'hidden',
                        color: 'var(--text-strong, #141418)',
                        fontSize: 15,
                        fontWeight: 600,
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                      title={prompt.title}
                    >
                      {prompt.title}
                    </h3>
                    <button
                      type="button"
                      className="app-icon-button"
                      title={t('编辑提示词', 'Edit prompt')}
                      onClick={() => startEdit(prompt)}
                    >
                      <Icon name="pencil" size={11} />
                    </button>
                  </div>

                  <p
                    style={{
                      flex: 1,
                      minHeight: 0,
                      margin: 0,
                      overflow: 'hidden',
                      color: 'var(--text, #33333a)',
                      fontSize: 13.7,
                      lineHeight: 1.68,
                      display: '-webkit-box',
                      WebkitLineClamp: 6,
                      WebkitBoxOrient: 'vertical',
                    }}
                  >
                    {prompt.text}
                  </p>

                  <div style={{ display: 'flex', alignItems: 'center', gap: 4 }}>
                    <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{prompt.text.length} {t('字', 'chars')}</span>
                    <span style={{ flex: 1 }} />
                    {confirming ? (
                      <>
                        <span style={{ color: 'var(--red, #c44545)', fontSize: 11.7 }}>{t('删除？', 'Delete?')}</span>
                        <button type="button" className="app-btn" style={{ height: 24, padding: '0 7px', fontSize: 11.7 }} onClick={() => setConfirmId(null)}>
                          {t('取消', 'Cancel')}
                        </button>
                        <button type="button" className="app-btn danger" style={{ height: 24, padding: '0 7px', fontSize: 11.7 }} onClick={() => deletePrompt(prompt)}>
                          {t('删除', 'Delete')}
                        </button>
                      </>
                    ) : (
                      <>
                        <button type="button" className="app-icon-button" title={t('复制', 'Copy')} onClick={() => copyPrompt(prompt)}>
                          <Icon name="copy" size={11} />
                        </button>
                        <button type="button" className="app-icon-button" title={t('删除', 'Delete')} onClick={() => setConfirmId(prompt.id)}>
                          <Icon name="trash" size={11} />
                        </button>
                        <button
                          type="button"
                          className="app-btn primary"
                          style={{ height: 25, padding: '0 9px', fontSize: 12.4 }}
                          onClick={() => sendToAgent(prompt)}
                        >
                          <Icon name="arrow-up" size={10} />
                          {t('发送到 Agent', 'Send to Agent')}
                        </button>
                      </>
                    )}
                  </div>
                </article>
              )
            })}
          </div>
        )}
      </div>

      {creating && (
        <div className="app-modal-backdrop" onClick={() => setCreating(false)}>
          <div className="app-modal" style={{ width: 500 }} onClick={(event) => event.stopPropagation()}>
            <div className="app-modal-head" style={{ color: 'var(--accent, #2f6fdd)' }}>
              <Icon name="sparkles" size={13} />
              {t('新建提示词', 'New prompt')}
            </div>
            <p style={{ margin: '8px 0 0', color: 'var(--muted, #6e6e78)', fontSize: 13 }}>
              {t('提示词会保存到书库的 prompts 文件夹，并出现在卡片列表最前面。', 'Prompts are saved to the library’s prompts folder and appear first in the list.')}
            </p>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 9, marginTop: 11 }}>
              <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('标题', 'Title')}</span>
                <input
                  className="app-field-input"
                  autoFocus
                  style={INPUT}
                  value={newTitle}
                  placeholder={t('07 复现实验检查', '07 Reproducibility check')}
                  onChange={(event) => {
                    setNewTitle(event.target.value)
                    setFormError('')
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Escape') setCreating(false)
                  }}
                />
              </div>
              <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('内容', 'Content')}</span>
                <textarea
                  className="app-field-input"
                  rows={7}
                  style={{ ...INPUT, height: 'auto', padding: '8px 9px', resize: 'vertical', lineHeight: 1.6, fontSize: 13.7 }}
                  value={newText}
                  placeholder={t('在这里输入常用指令…', 'Write a reusable instruction here…')}
                  onChange={(event) => {
                    setNewText(event.target.value)
                    setFormError('')
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) createPrompt()
                    if (event.key === 'Escape') setCreating(false)
                  }}
                />
              </div>
              {formError && <div style={{ color: 'var(--red, #c44545)', fontSize: 12.4 }}>{formError}</div>}
            </div>
            <div className="app-modal-actions">
              <button type="button" className="app-btn" onClick={() => setCreating(false)}>
                {t('取消', 'Cancel')}
              </button>
              <button type="button" className="app-btn primary" onClick={createPrompt}>
                <Icon name="plus" size={11} />
                {t('创建提示词', 'Create prompt')}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
