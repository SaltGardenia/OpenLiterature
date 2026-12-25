import { useEffect, useRef, useState } from 'react'
import Icon from '../Icon'
import { MarkdownBlocks } from '../markdown'
import { useDemo } from '../state'
import { PdfWorkspace } from './PdfPage'

export default function ReadingPage({ tab }) {
  const { state, dispatch, itemMap, t } = useDemo()
  const item = itemMap.get(tab?.key)
  const noteStyle = {
    '--note-font': `"${state.settings.font || 'IBM Plex Sans'}", "Microsoft YaHei UI", sans-serif`,
    '--note-size': `${state.settings.fontSize || 15}px`,
    '--note-leading': state.settings.lineHeight || 1.7,
  }
  const [split, setSplit] = useState(50)
  const [mode, setMode] = useState('read')
  const [text, setText] = useState(item?.note || '')
  const [saveState, setSaveState] = useState('saved')
  const timer = useRef(null)
  const textRef = useRef(item?.note || '')
  const dragging = useRef(false)

  useEffect(() => {
    const content = item?.note || ''
    setText(content)
    textRef.current = content
    setMode('read')
    return () => clearTimeout(timer.current)
  }, [item?.key])

  useEffect(() => {
    function move(event) {
      if (!dragging.current) return
      const win = document.querySelector('.app-window')?.getBoundingClientRect()
      const left = win?.left || 0
      const width = win?.width || window.innerWidth
      const next = Math.min(72, Math.max(28, ((event.clientX - left) / width) * 100))
      setSplit(next)
    }
    function up() {
      dragging.current = false
      document.body.classList.remove('app-resizing')
    }
    window.addEventListener('mousemove', move)
    window.addEventListener('mouseup', up)
    return () => {
      window.removeEventListener('mousemove', move)
      window.removeEventListener('mouseup', up)
    }
  }, [])

  function followWikiLink(event) {
    const link = event.target.closest('[data-wikilink]')
    if (!link) return
    const path = link.getAttribute('data-wikilink') || ''
    const match = path.match(/items\/([^/]+)\//)
    if (match) {
      event.preventDefault()
      dispatch({ type: 'OPEN_NOTE', key: match[1] })
    }
  }

  if (!item) {
    return (
      <div className="app-page-empty">
        <Icon name="file-text" size={24} />
        <p>{t('条目已不存在', 'This item no longer exists')}</p>
      </div>
    )
  }

  function persist(value) {
    textRef.current = value
    setText(value)
    setSaveState('dirty')
    clearTimeout(timer.current)
    timer.current = setTimeout(() => {
      dispatch({ type: 'UPDATE_NOTE', key: item.key, note: value })
      setSaveState('saved')
    }, 800)
  }

  function save() {
    clearTimeout(timer.current)
    dispatch({ type: 'UPDATE_NOTE', key: item.key, note: textRef.current })
    setSaveState('saved')
  }

  return (
    <div className="app-reading-workspace">
      <div className="app-reading-pdf" style={{ width: `${split}%` }}>
        <PdfWorkspace
          item={item}
          compact
          onBack={() => dispatch({ type: 'OPEN_ITEM', key: item.key })}
        />
      </div>
      <div
        className="app-reading-divider"
        onMouseDown={() => {
          dragging.current = true
          document.body.classList.add('app-resizing')
        }}
      >
        <span />
      </div>
      <div className="app-reading-note" style={{ width: `${100 - split - 0.5}%` }}>
        <div className="app-reading-note-head">
          <Icon name="file-text" size={13} className="app-note-file-icon" />
          <div className="app-note-title-wrap">
            <strong>{item.title}</strong>
            <span>notes.md · {t('与 PDF 并排阅读', 'Read alongside the PDF')}</span>
          </div>
          <div className="app-detail-spacer" />
          {saveState === 'dirty' && <span className="app-save-state dirty">{t('未保存', 'Unsaved')}</span>}
          {saveState === 'saved' && <span className="app-save-state">{t('已保存', 'Saved')}</span>}
          <div className="app-segmented small">
            <button type="button" className={mode === 'read' ? 'active' : ''} onClick={() => setMode('read')}>{t('阅读', 'Read')}</button>
            <button type="button" className={mode === 'edit' ? 'active' : ''} onClick={() => setMode('edit')}>{t('编辑', 'Edit')}</button>
          </div>
          <button type="button" className="app-small-button" onClick={save} disabled={saveState === 'saved'}>
            <Icon name="save" size={10} />
            {t('保存', 'Save')}
          </button>
        </div>
        <div className="app-reading-note-body" style={noteStyle} onClick={followWikiLink}>
          {mode === 'edit' ? (
            <textarea
              className="app-reading-note-editor"
              value={text}
              onChange={(event) => persist(event.target.value)}
              spellCheck={false}
            />
          ) : (
            <MarkdownBlocks markdown={text} item={item} className="app-note-read" />
          )}
        </div>
      </div>
    </div>
  )
}

export function ImagePage({ tab }) {
  const { dispatch, itemMap, t } = useDemo()
  const item = itemMap.get(tab?.key)
  const [zoom, setZoom] = useState(1)
  if (!item) {
    return (
      <div className="app-page-empty">
        <Icon name="image" size={24} />
        <p>{t('图片所属条目已不存在', 'The item for this image no longer exists')}</p>
      </div>
    )
  }
  const file = item.files.find((entry) => entry.name === tab.file)
  const source = file?.preview || item.previewPages?.[0]?.image

  return (
    <div className="app-image-page">
      <div className="app-image-toolbar">
        <button type="button" className="app-icon-button" onClick={() => dispatch({ type: 'OPEN_ITEM', key: item.key })}>
          <Icon name="arrow-left" size={13} />
        </button>
        <Icon name="image" size={13} />
        <strong>{tab.file}</strong>
        <span className="app-count-mono">{t('条目图片', 'Item image')}</span>
        <div className="app-detail-spacer" />
        <div className="app-pdf-zoom">
          <button type="button" onClick={() => setZoom((value) => Math.max(0.25, value - 0.25))}>−</button>
          <span>{Math.round(zoom * 100)}%</span>
          <button type="button" onClick={() => setZoom((value) => Math.min(4, value + 0.25))}>+</button>
        </div>
      </div>
      <div className="app-image-stage">
        <img src={source} alt={tab.file} style={{ width: `${Math.min(100, 46 * zoom)}%` }} />
      </div>
    </div>
  )
}
