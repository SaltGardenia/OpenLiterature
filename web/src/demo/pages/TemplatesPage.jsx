import { useEffect, useMemo, useState } from 'react'
import Icon from '../Icon'
import { MarkdownBlocks } from '../markdown'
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
  border: '1px solid var(--border, #d9d9e0)',
  borderRadius: 10,
  background: 'var(--panel, #fbfbfc)',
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

function ensureMarkdownName(name) {
  const trimmed = String(name || '').trim()
  if (!trimmed) return ''
  return /\.(md|markdown)$/i.test(trimmed) ? trimmed : `${trimmed}.md`
}

export default function TemplatesPage() {
  const { state, dispatch, t } = useDemo()
  const templates = useMemo(() => state.templates.filter((template) => !template.deleted), [state.templates])
  const [selectedName, setSelectedName] = useState(state.defaultTemplate || templates[0]?.name || '')
  const [creating, setCreating] = useState(false)
  const [newName, setNewName] = useState('')
  const [newContent, setNewContent] = useState('')
  const [createError, setCreateError] = useState('')
  const [renaming, setRenaming] = useState(null)
  const [renameDraft, setRenameDraft] = useState('')
  const [renameError, setRenameError] = useState('')
  const [confirmDelete, setConfirmDelete] = useState(null)

  const selected = templates.find((template) => template.name === selectedName) || templates[0] || null
  const defaultTemplate = state.defaultTemplate

  useEffect(() => {
    if (!templates.length) {
      if (selectedName) setSelectedName('')
      return
    }
    if (!templates.some((template) => template.name === selectedName)) {
      setSelectedName(state.defaultTemplate && templates.some((template) => template.name === state.defaultTemplate) ? state.defaultTemplate : templates[0].name)
    }
  }, [templates, selectedName, state.defaultTemplate])

  function openTemplate(name) {
    setSelectedName(name)
    dispatch({ type: 'OPEN_TEMPLATE', name })
  }

  function createTemplate() {
    const name = ensureMarkdownName(newName)
    if (!name) {
      setCreateError(t('请填写模板名称', 'Enter a template name'))
      return
    }
    if (state.templates.some((template) => template.name === name)) {
      setCreateError(t('同名模板已存在', 'A template with this name already exists'))
      return
    }
    dispatch({ type: 'ADD_TEMPLATE', name, content: newContent })
    dispatch({ type: 'NOTICE', text: t(`已新建模板「${name}」`, `Template “${name}” created`), kind: 'success' })
    setSelectedName(name)
    setCreating(false)
    setNewName('')
    setNewContent('')
    setCreateError('')
  }

  function commitRename() {
    if (!renaming) return
    const nextName = ensureMarkdownName(renameDraft)
    if (!nextName) {
      setRenameError(t('名称不能为空', 'Name cannot be empty'))
      return
    }
    if (nextName === renaming.name) {
      setRenaming(null)
      return
    }
    if (state.templates.some((template) => template.name === nextName)) {
      setRenameError(t('同名模板已存在', 'A template with this name already exists'))
      return
    }
    dispatch({ type: 'RENAME_TEMPLATE', oldName: renaming.name, name: nextName })
    if (selectedName === renaming.name) setSelectedName(nextName)
    setRenaming(null)
    setRenameError('')
    dispatch({ type: 'NOTICE', text: t(`已重命名为「${nextName}」`, `Renamed to “${nextName}”`), kind: 'success' })
  }

  function toggleDefault(template) {
    const isDefault = defaultTemplate === template.name
    dispatch({ type: 'SET_DEFAULT_TEMPLATE', name: isDefault ? '' : template.name })
    dispatch({
      type: 'NOTICE',
      text: isDefault
        ? t(`已取消默认模板「${template.name}」`, `Cleared default template “${template.name}”`)
        : t(`已将「${template.name}」设为默认模板`, `“${template.name}” is now the default template`),
      kind: 'success',
    })
  }

  function removeTemplate() {
    if (!confirmDelete) return
    const name = confirmDelete.name
    dispatch({ type: 'UPDATE_TEMPLATE', name, patch: { deleted: true } })
    if (defaultTemplate === name) dispatch({ type: 'SET_DEFAULT_TEMPLATE', name: '' })
    if (selectedName === name) {
      const remaining = templates.filter((template) => template.name !== name)
      setSelectedName(remaining[0]?.name || '')
    }
    setConfirmDelete(null)
    dispatch({ type: 'NOTICE', text: t(`已删除模板「${name}」`, `Template “${name}” deleted`), kind: 'success' })
  }

  return (
    <div className="app-page app-templates-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div className="app-page-head" style={{ display: 'flex', alignItems: 'flex-end', gap: 16, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            NOTE TEMPLATES
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 24, lineHeight: 1.2, fontWeight: 600 }}>
            {t('模板', 'Templates')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 680, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '模板保存在书库根目录的 templates 文件夹；设为默认后，新建条目会自动复制它的结构（不填入内容）。',
              'Templates live in the library’s templates folder. The default one is copied into every new entry’s note without filling it in.',
            )}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8 }}>
          <span className="app-pill">{templates.length} {t('个模板', 'templates')}</span>
          <button type="button" className="app-btn primary" onClick={() => setCreating(true)}>
            <Icon name="plus" size={11} />
            {t('新建模板', 'New template')}
          </button>
        </div>
      </div>

      <div className="app-templates-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 30px' }}>
        <div style={{ display: 'grid', gridTemplateColumns: '280px minmax(0, 1fr)', gap: 14, alignItems: 'start' }}>
          <div className="app-template-list" style={{ display: 'flex', flexDirection: 'column', gap: 6, minWidth: 0 }}>
            {templates.length === 0 && (
              <div style={{ ...CARD, padding: '18px 14px', color: 'var(--faint, #9b9ba5)', fontSize: 13, lineHeight: 1.6 }}>
                {t(
                  '还没有模板。点击“新建模板”创建，或在 templates 文件夹添加 Markdown 文件。',
                  'No templates yet. Create one here or add Markdown files to the templates folder.',
                )}
              </div>
            )}

            {templates.map((template) => {
              const active = selected?.name === template.name
              const isDefault = defaultTemplate === template.name
              if (renaming?.name === template.name) {
                return (
                  <div
                    key={template.name}
                    style={{
                      padding: 8,
                      border: '1px solid var(--accent, #2f6fdd)',
                      borderRadius: 8,
                      background: 'var(--panel-alt, #f0f0f3)',
                    }}
                  >
                    <div style={{ display: 'flex', alignItems: 'center', gap: 5 }}>
                      <Icon name="file-text" size={12} />
                      <input
                        className="app-field-input"
                        autoFocus
                        style={{ ...INPUT, height: 26, fontSize: 13 }}
                        value={renameDraft}
                        onChange={(event) => setRenameDraft(event.target.value)}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter') commitRename()
                          if (event.key === 'Escape') {
                            setRenaming(null)
                            setRenameError('')
                          }
                        }}
                      />
                      <button type="button" className="app-icon-button" onClick={commitRename} title={t('确认重命名', 'Confirm rename')}>
                        <Icon name="check" size={10} />
                      </button>
                      <button
                        type="button"
                        className="app-icon-button"
                        onClick={() => {
                          setRenaming(null)
                          setRenameError('')
                        }}
                        title={t('取消', 'Cancel')}
                      >
                        <Icon name="x" size={9} />
                      </button>
                    </div>
                    {renameError && <div style={{ marginTop: 5, color: 'var(--red, #c44545)', fontSize: 11.1 }}>{renameError}</div>}
                  </div>
                )
              }
              return (
                <div
                  key={template.name}
                  role="button"
                  tabIndex={0}
                  className={`app-template-row ${active ? 'active' : ''}`}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 7,
                    padding: '8px 9px',
                    border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)'}`,
                    borderRadius: 8,
                    background: active ? 'var(--accent-soft, #e7effc)' : 'var(--panel, #fbfbfc)',
                    cursor: 'pointer',
                  }}
                  onClick={() => setSelectedName(template.name)}
                  onDoubleClick={() => openTemplate(template.name)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      setSelectedName(template.name)
                    }
                  }}
                >
                  <Icon name="file-text" size={12} />
                  <button
                    type="button"
                    onClick={(event) => {
                      event.stopPropagation()
                      openTemplate(template.name)
                    }}
                    title={t('在标签页中打开模板', 'Open template in a tab')}
                    style={{
                      flex: 1,
                      minWidth: 0,
                      padding: 0,
                      border: 0,
                      background: 'transparent',
                      color: 'var(--text-strong, #141418)',
                      fontSize: 14.3,
                      fontWeight: 600,
                      textAlign: 'left',
                      overflow: 'hidden',
                      textOverflow: 'ellipsis',
                      whiteSpace: 'nowrap',
                      cursor: 'pointer',
                    }}
                  >
                    {template.name}
                  </button>
                  {isDefault && (
                    <span className="app-pill active" style={{ height: 18, padding: '0 6px', fontSize: 10.4 }}>
                      {t('默认', 'Default')}
                    </span>
                  )}
                  <button
                    type="button"
                    className="app-icon-button"
                    title={isDefault ? t('取消默认模板', 'Clear default template') : t('设为默认模板', 'Set as default template')}
                    onClick={(event) => {
                      event.stopPropagation()
                      toggleDefault(template)
                    }}
                  >
                    <Icon name={isDefault ? 'check' : 'plus'} size={10} />
                  </button>
                  <button
                    type="button"
                    className="app-icon-button"
                    title={t('重命名模板', 'Rename template')}
                    onClick={(event) => {
                      event.stopPropagation()
                      setRenaming(template)
                      setRenameDraft(template.name)
                      setRenameError('')
                    }}
                  >
                    <Icon name="pencil" size={10} />
                  </button>
                  <button
                    type="button"
                    className="app-icon-button"
                    title={t('删除模板', 'Delete template')}
                    onClick={(event) => {
                      event.stopPropagation()
                      setConfirmDelete(template)
                    }}
                  >
                    <Icon name="trash" size={10} />
                  </button>
                </div>
              )
            })}

            <div style={{ padding: '8px 2px', ...HINT, fontSize: 11.1 }}>
              {t('单击选择预览，双击或点击文件名打开编辑标签。', 'Single click previews; double-click or click the name to open an editor tab.')}
            </div>
          </div>

          <div style={{ minWidth: 0 }}>
            {selected ? (
              <div className="app-card app-template-preview" style={{ ...CARD, overflow: 'hidden' }}>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '11px 14px', borderBottom: '1px solid var(--border-soft, #e9e9ef)' }}>
                  <Icon name="file-text" size={13} />
                  <strong style={{ ...MONO, color: 'var(--text-strong, #141418)', fontSize: 14.3 }}>{selected.name}</strong>
                  {defaultTemplate === selected.name && <span className="app-pill active" style={{ height: 20, fontSize: 11.1 }}>{t('默认模板', 'DEFAULT')}</span>}
                  <span className="app-count-mono">{selected.content.length} {t('字符', 'chars')}</span>
                  <span style={{ flex: 1 }} />
                  <button type="button" className="app-btn" style={{ height: 26, fontSize: 13 }} onClick={() => toggleDefault(selected)}>
                    <Icon name={defaultTemplate === selected.name ? 'check' : 'plus'} size={10} />
                    {defaultTemplate === selected.name ? t('取消默认', 'Clear default') : t('设为默认', 'Set default')}
                  </button>
                  <button type="button" className="app-btn primary" style={{ height: 26, fontSize: 13 }} onClick={() => openTemplate(selected.name)}>
                    <Icon name="pencil" size={10} />
                    {t('在标签页中编辑', 'Edit in tab')}
                  </button>
                </div>
                <div style={{ padding: '12px 16px 4px', background: 'var(--panel-alt, #f0f0f3)', borderBottom: '1px solid var(--border-soft, #e9e9ef)' }}>
                  <span style={{ ...SECTION_LABEL }}>{t('模板预览', 'TEMPLATE PREVIEW')}</span>
                  <p style={{ ...HINT, fontSize: 11.1, marginTop: 3 }}>
                    {t('新建条目会把模板原文复制为 notes.md，只复制结构不填内容。', 'New entries copy the template verbatim into notes.md: structure only, no content.')}
                  </p>
                </div>
                <div
                  className="app-template-preview-body"
                  style={{
                    padding: '16px 20px 24px',
                    minHeight: 300,
                    fontFamily: `"${state.settings.font || 'IBM Plex Sans'}", "Microsoft YaHei UI", sans-serif`,
                    fontSize: state.settings.fontSize || 15,
                    lineHeight: state.settings.lineHeight || 1.7,
                    color: 'var(--text, #33333a)',
                  }}
                >
                  {selected.content.trim() ? (
                    <MarkdownBlocks markdown={selected.content} />
                  ) : (
                    <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 6, minHeight: 240, color: 'var(--faint, #9b9ba5)' }}>
                      <Icon name="file-text" size={26} />
                      <span style={{ fontSize: 14.3 }}>{t('模板还是空的', 'This template is empty')}</span>
                      <button type="button" className="app-btn" style={{ height: 26, fontSize: 13 }} onClick={() => openTemplate(selected.name)}>
                        {t('打开编辑器', 'Open editor')}
                      </button>
                    </div>
                  )}
                </div>
              </div>
            ) : (
              <div className="app-page-empty" style={{ minHeight: 320, ...CARD }}>
                <Icon name="file-text" size={28} />
                <p style={{ margin: 0 }}>{t('选择一个模板查看预览', 'Select a template to preview')}</p>
                <span style={{ fontSize: 13 }}>{t('或新建一个模板开始整理笔记结构。', 'Or create a template to structure your notes.')}</span>
              </div>
            )}
          </div>
        </div>
      </div>

      {creating && (
        <div className="app-modal-backdrop" onClick={() => setCreating(false)}>
          <div className="app-modal" style={{ width: 540 }} onClick={(event) => event.stopPropagation()}>
            <div className="app-modal-head" style={{ color: 'var(--accent, #2f6fdd)' }}>
              <Icon name="file-text" size={13} />
              {t('新建模板', 'New template')}
            </div>
            <p style={{ margin: '8px 0 0', color: 'var(--muted, #6e6e78)', fontSize: 13 }}>
              {t('模板保存到 templates 文件夹；文件名会自动补上 .md。', 'Saved to the templates folder; .md is appended automatically.')}
            </p>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 9, marginTop: 11 }}>
              <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('名称', 'Name')}</span>
                <input
                  className="app-field-input"
                  autoFocus
                  style={INPUT}
                  value={newName}
                  placeholder={t('论文精读模板', 'Paper reading template')}
                  onChange={(event) => {
                    setNewName(event.target.value)
                    setCreateError('')
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') createTemplate()
                    if (event.key === 'Escape') setCreating(false)
                  }}
                />
              </div>
              <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('内容', 'Content')}</span>
                <textarea
                  className="app-field-input"
                  rows={9}
                  style={{ ...INPUT, height: 'auto', padding: '8px 9px', resize: 'vertical', lineHeight: 1.6, ...MONO, fontSize: 13.7 }}
                  value={newContent}
                  placeholder={'### 论文题目\n\n### 研究背景与动机\n\n### 核心方法\n\n### 结论\n'}
                  onChange={(event) => setNewContent(event.target.value)}
                />
              </div>
              {createError && <div style={{ color: 'var(--red, #c44545)', fontSize: 12.4 }}>{createError}</div>}
            </div>
            <div className="app-modal-actions">
              <button type="button" className="app-btn" onClick={() => setCreating(false)}>
                {t('取消', 'Cancel')}
              </button>
              <button type="button" className="app-btn primary" onClick={createTemplate}>
                <Icon name="plus" size={11} />
                {t('创建模板', 'Create template')}
              </button>
            </div>
          </div>
        </div>
      )}

      {confirmDelete && (
        <div className="app-modal-backdrop" onClick={() => setConfirmDelete(null)}>
          <div className="app-modal" onClick={(event) => event.stopPropagation()}>
            <div className="app-modal-head">
              <Icon name="trash" size={13} />
              {t('删除模板', 'Delete template')}
            </div>
            <p>
              {t('确定删除模板「', 'Delete template “')}
              <strong>{confirmDelete.name}</strong>
              {t('」？此操作不可撤销。', '”? This cannot be undone.')}
            </p>
            {confirmDelete.path && <code>{confirmDelete.path}</code>}
            <div className="app-modal-actions">
              <button type="button" className="app-btn" onClick={() => setConfirmDelete(null)}>
                {t('取消', 'Cancel')}
              </button>
              <button type="button" className="app-btn danger" onClick={removeTemplate}>
                <Icon name="trash" size={11} />
                {t('永久删除', 'Delete')}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
