import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { MarkdownBlock, MarkdownBlocks, markdownPreview, parseBlocks, replaceBlock } from '../markdown'
import { useDemo } from '../state'

export default function NotePage({ tab }) {
  const { state, dispatch, itemMap, t } = useDemo()
  const isTemplate = tab?.kind === 'template'
  const template = isTemplate ? state.templates.find((entry) => entry.name === tab.name) : null
  const item = !isTemplate ? itemMap.get(tab?.key) : null
  const fileName = isTemplate ? tab?.name : tab?.file || 'notes.md'
  const fileEntry = !isTemplate ? item?.files.find((file) => file.name === fileName) : null
  const isMainNote = !isTemplate && fileName === 'notes.md'
  const initial = isTemplate
    ? template?.content || ''
    : isMainNote
      ? item?.note || ''
      : fileEntry?.content || ''
  const [text, setText] = useState(initial)
  const [mode, setMode] = useState(isTemplate ? 'read' : 'read')
  const [activeBlock, setActiveBlock] = useState(null)
  const [draft, setDraft] = useState('')
  const [saveState, setSaveState] = useState('saved')
  const saveTimer = useRef(null)
  const textRef = useRef(initial)
  const blocks = useMemo(() => parseBlocks(text), [text])

  useEffect(() => {
    const content = isTemplate
      ? template?.content || ''
      : isMainNote
        ? item?.note || ''
        : fileEntry?.content || ''
    setText(content)
    textRef.current = content
    setMode('read')
    setActiveBlock(null)
    return () => clearTimeout(saveTimer.current)
  }, [isTemplate, isMainNote, item?.key, tab?.file, tab?.name, template?.name])

  function persist(value) {
    textRef.current = value
    setText(value)
    setSaveState('dirty')
    clearTimeout(saveTimer.current)
    saveTimer.current = setTimeout(() => {
      flush(value)
    }, 800)
  }

  function flush(value = textRef.current) {
    clearTimeout(saveTimer.current)
    if (isTemplate) {
      dispatch({ type: 'UPDATE_TEMPLATE', name: template.name, patch: { content: value } })
    } else if (isMainNote) {
      dispatch({ type: 'UPDATE_NOTE', key: item.key, note: value })
    } else {
      dispatch({
        type: 'UPDATE_ITEM',
        key: item.key,
        patch: {
          files: item.files.map((file) =>
            file.name === fileName ? { ...file, content: value, size: value.length } : file,
          ),
        },
      })
    }
    setSaveState('saved')
  }

  if (!isTemplate && !item) {
    return (
      <div className="app-page-empty">
        <Icon name="file-text" size={24} />
        <p>{t('笔记所属条目已不存在', 'The item for this note no longer exists')}</p>
      </div>
    )
  }

  function activate(block) {
    if (mode !== 'edit') return
    if (activeBlock === block.id) return
    if (activeBlock) commitBlock()
    setActiveBlock(block.id)
    setDraft(block.raw)
  }

  function commitBlock() {
    if (!activeBlock) return
    const block = parseBlocks(textRef.current).find((entry) => entry.id === activeBlock)
    if (block && draft !== block.raw) {
      const next = replaceBlock(textRef.current, block, draft)
      persist(next)
    }
    setActiveBlock(null)
    setDraft('')
  }

  function updateDraft(value) {
    setDraft(value)
    const block = parseBlocks(textRef.current).find((entry) => entry.id === activeBlock)
    if (!block) return
    const next = replaceBlock(textRef.current, block, value)
    textRef.current = next
    setText(next)
    setSaveState('dirty')
    clearTimeout(saveTimer.current)
    saveTimer.current = setTimeout(() => flush(next), 800)
  }

  function navigateWiki(path) {
    if (!path) return
    const match = path.match(/items\/([^/]+)\/(?:notes?|pdf)?/)
    if (match) {
      dispatch({ type: 'OPEN_NOTE', key: match[1] })
      return
    }
    if (path.endsWith('.md')) {
      dispatch({ type: 'OPEN_NOTE', key: item?.key, file: path.split('/').pop() })
    }
  }

  function onClick(event) {
    const link = event.target.closest('[data-wikilink]')
    if (!link) return
    event.preventDefault()
    navigateWiki(link.getAttribute('data-wikilink'))
  }

  const pdf = item?.files.find((file) => file.kind === 'pdf')
  const title = isTemplate ? template.name : item.title
  const noteStyle = {
    '--note-font': `"${state.settings.font || 'IBM Plex Sans'}", "Microsoft YaHei UI", sans-serif`,
    '--note-size': `${state.settings.fontSize || 15}px`,
    '--note-leading': state.settings.lineHeight || 1.7,
  }
  const compact = tab?.compact

  return (
    <div className="app-note-workspace">
      <div className={`app-note-toolbar ${compact ? 'compact' : ''}`}>
        {!compact && (
          <button
            type="button"
            className="app-icon-button"
            title={t('返回条目', 'Back to item')}
            onClick={() => {
              if (isTemplate) {
                dispatch({ type: 'OPEN_PAGE', kind: 'templates' })
              } else {
                dispatch({ type: 'CLOSE_TAB', id: tab.id })
                dispatch({ type: 'OPEN_ITEM', key: item.key })
              }
            }}
          >
            <Icon name="arrow-left" size={13} />
          </button>
        )}
        <Icon name="file-text" size={13} className="app-note-file-icon" />
        <div className="app-note-title-wrap">
          <strong>{title}</strong>
          <span>{fileName} · {isTemplate ? t('模板文件', 'template file') : t('条目文件夹', 'item folder')}</span>
        </div>
        <div className="app-detail-spacer" />
        {saveState === 'dirty' && <span className="app-save-state dirty">{t('未保存', 'Unsaved')}</span>}
        {saveState === 'saved' && !compact && <span className="app-save-state">{t('已保存', 'Saved')}</span>}
        <div className="app-segmented small">
          <button type="button" className={mode === 'read' ? 'active' : ''} onClick={() => { commitBlock(); setMode('read') }}>
            {t('阅读', 'Read')}
          </button>
          <button type="button" className={mode === 'edit' ? 'active' : ''} onClick={() => setMode('edit')}>
            {t('编辑', 'Edit')}
          </button>
        </div>
        {!compact && !isTemplate && pdf && (
          <button type="button" className="app-small-button" onClick={() => dispatch({ type: 'OPEN_READING', key: item.key })}>
            <Icon name="columns" size={10} />
            {t('阅读模式', 'Reading mode')}
          </button>
        )}
        {!compact && (
          <button type="button" className="app-small-button" onClick={() => flush()} disabled={saveState === 'saved'}>
            <Icon name="save" size={10} />
            {t('保存', 'Save')}
          </button>
        )}
      </div>

      <div className="app-note-scroll" style={noteStyle} onClick={onClick}>
        {mode === 'edit' ? (
          <div className="app-note-editor">
            {blocks.map((block) =>
              activeBlock === block.id ? (
                <div className="app-block-editor" key={block.id}>
                  <textarea
                    autoFocus
                    value={draft}
                    onChange={(event) => updateDraft(event.target.value)}
                    onBlur={commitBlock}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
                        event.preventDefault()
                        commitBlock()
                      }
                      if (event.key === 'Escape') {
                        setActiveBlock(null)
                        setDraft('')
                      }
                    }}
                  />
                  <span className="app-block-hint">{markdownPreview(draft, 80)}</span>
                </div>
              ) : (
                <MarkdownBlock
                  key={block.id}
                  block={block}
                  item={item}
                  active={false}
                  onClick={() => activate(block)}
                />
              ),
            )}
            {blocks.length === 0 && (
              <textarea
                className="app-note-empty-editor"
                autoFocus
                placeholder={t('开始写笔记…', 'Start writing…')}
                onChange={(event) => persist(event.target.value)}
              />
            )}
            <button
              type="button"
              className="app-note-add-block"
              onClick={() => {
                const next = `${textRef.current}\n\n`
                persist(next)
              }}
            >
              <Icon name="plus" size={10} />
              {t('添加段落', 'Add block')}
            </button>
          </div>
        ) : text.trim() ? (
          <MarkdownBlocks markdown={text} item={item} className="app-note-read" />
        ) : (
          <div className="app-note-empty-read">
            <Icon name="file-text" size={24} />
            <p>{t('这个 Markdown 文件还是空的', 'This Markdown file is empty')}</p>
            <button type="button" className="app-small-button" onClick={() => setMode('edit')}>
              {t('开始编辑', 'Start editing')}
            </button>
          </div>
        )}
      </div>
    </div>
  )
}

export function NoteReadPane({ item, note, showToolbar = false }) {
  const { t } = useDemo()
  return (
    <div className="app-note-read-pane">
      {showToolbar && (
        <div className="app-note-toolbar compact">
          <Icon name="file-text" size={12} className="app-note-file-icon" />
          <div className="app-note-title-wrap">
            <strong>{item.title}</strong>
            <span>notes.md · {t('条目文件夹', 'item folder')}</span>
          </div>
          <div className="app-detail-spacer" />
          <span className="app-save-state">{t('已保存', 'Saved')}</span>
          <div className="app-segmented small">
            <button type="button" className="active">{t('阅读', 'Read')}</button>
            <button type="button">{t('编辑', 'Edit')}</button>
          </div>
        </div>
      )}
      <div className="app-note-scroll">
        <MarkdownBlocks markdown={note} item={item} className="app-note-read" />
      </div>
    </div>
  )
}
