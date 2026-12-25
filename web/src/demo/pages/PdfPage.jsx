import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { uid } from '../data'
import { useDemo } from '../state'
import { demoTranslate } from '../agent/engine'

const COLORS = ['#FFD400', '#FF6666', '#5FB236', '#2EA8E5', '#A28AE5', '#E56EEE', '#F19837', '#AAAAAA']
const TOOLS = [
  { id: 'select', label: 'T', titleZh: '选择', titleEn: 'Select' },
  { id: 'highlight', label: '▮', titleZh: '高亮', titleEn: 'Highlight' },
  { id: 'underline', label: 'U', titleZh: '下划线', titleEn: 'Underline' },
  { id: 'wavy', label: '≈', titleZh: '波浪线', titleEn: 'Wavy underline' },
  { id: 'note', label: '✎', titleZh: '便签', titleEn: 'Note' },
  { id: 'eraser', label: '⌫', titleZh: '橡皮', titleEn: 'Eraser' },
]
const TEXT_CACHE = new Map()

function usePageText(page) {
  const [text, setText] = useState(null)
  useEffect(() => {
    if (!page) {
      setText(null)
      return
    }
    const cached = TEXT_CACHE.get(page.text)
    if (cached) {
      setText(cached)
      return
    }
    let cancelled = false
    fetch(page.text)
      .then((response) => (response.ok ? response.json() : null))
      .then((data) => {
        if (cancelled || !data) return
        TEXT_CACHE.set(page.text, data)
        setText(data)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [page])
  return text
}

export function PdfWorkspace({ item, compact = false, onBack, onOpenReading }) {
  const { state, dispatch, t } = useDemo()
  const savedUi = state.ui.pdf?.[item?.key] || {}
  const [page, setPage] = useState(() => Math.max(0, Math.min(savedUi.page || 0, (item?.demoPages || 1) - 1)))
  const [zoom, setZoom] = useState(savedUi.zoom || (compact ? 1.1 : 1.4))
  const [mode, setMode] = useState(savedUi.mode || 'single')
  const [tool, setTool] = useState(savedUi.tool || 'select')
  const [color, setColor] = useState(savedUi.color || COLORS[0])
  const [width, setWidth] = useState(savedUi.width || 1)
  const [sideOpen, setSideOpen] = useState(Boolean(savedUi.sideOpen))
  const [filterColor, setFilterColor] = useState('')
  const [selection, setSelection] = useState(null)
  const [annotationPopup, setAnnotationPopup] = useState(null)
  const [translatePopup, setTranslatePopup] = useState(null)
  const [notice, setNotice] = useState('')
  const noticeTimer = useRef(null)

  const pdfFile = item?.files.find((file) => file.kind === 'pdf')
  const annotations = item?.annotations || []
  const pageCount = item?.demoPages || 0
  const totalPages = item?.pageCount || pageCount
  const currentPage = item?.previewPages?.[page]

  useEffect(() => {
    setSelection(null)
    setAnnotationPopup(null)
    setTranslatePopup(null)
  }, [item?.key])

  useEffect(() => {
    if (!item?.key) return
    dispatch({
      type: 'SET_UI',
      patch: {
        pdf: {
          ...(state.ui.pdf || {}),
          [item.key]: { page, zoom, mode, tool, color, width, sideOpen },
        },
      },
    })
  }, [page, zoom, mode, tool, color, width, sideOpen, item?.key])

  useEffect(() => {
    if (!notice) return
    clearTimeout(noticeTimer.current)
    noticeTimer.current = setTimeout(() => setNotice(''), 2200)
    return () => clearTimeout(noticeTimer.current)
  }, [notice])

  const pageAnnotations = useMemo(
    () => annotations.filter((annotation) => annotation.page === page),
    [annotations, page],
  )
  const visibleAnnotations = useMemo(
    () => annotations.filter((annotation) => !filterColor || annotation.color === filterColor),
    [annotations, filterColor],
  )

  function setAnnotations(next) {
    dispatch({ type: 'SET_ANNOTATIONS', key: item.key, annotations: next })
  }

  function addAnnotation(proposal) {
    const annotation = {
      id: uid('anno'),
      page,
      kind: tool === 'select' ? 'highlight' : tool,
      color,
      width,
      comment: '',
      created: Date.now(),
      ...proposal,
    }
    setAnnotations([...annotations, annotation])
    setAnnotationPopup(annotation)
    setSelection(null)
  }

  function handleSelection(selectionData) {
    setSelection(selectionData)
    if (tool === 'highlight' || tool === 'underline' || tool === 'wavy') {
      addAnnotation({ kind: tool, rects: selectionData.rects, text: selectionData.text })
      window.getSelection()?.removeAllRanges()
    }
  }

  function addNoteAt(point) {
    addAnnotation({
      kind: 'note',
      rects: [{ ...point, w: 0.018, h: 0.018 }],
      text: '',
    })
  }

  function deleteAnnotation(id) {
    setAnnotations(annotations.filter((annotation) => annotation.id !== id))
    setAnnotationPopup(null)
    setNotice(t('已删除注释', 'Annotation deleted'))
  }

  function updateAnnotation(id, patch) {
    setAnnotations(annotations.map((annotation) => (annotation.id === id ? { ...annotation, ...patch } : annotation)))
    setAnnotationPopup((current) => (current?.id === id ? { ...current, ...patch } : current))
  }

  function copyText(value) {
    navigator.clipboard?.writeText(value).catch(() => {})
    setNotice(t('已复制到剪贴板', 'Copied to clipboard'))
  }

  function askAI(text) {
    const prompt = t(
      `基于当前 PDF 第 ${page + 1} 页的这段内容，帮我解释它的含义、涉及的方法和可能的局限：\n\n> ${text.replace(/\n/g, '\n> ')}`,
      `Explain this passage from page ${page + 1}, including its meaning, method, and possible limitations:\n\n> ${text.replace(/\n/g, '\n> ')}`,
    )
    setSelection(null)
    dispatch({ type: 'SET_AGENT_OPEN', value: true })
    window.dispatchEvent(new CustomEvent('openliterature-demo-agent', { detail: prompt }))
    setNotice(
      compact
        ? t('已发送给 Agent，关闭阅读模式后查看回答', 'Sent to the Agent; leave reading mode to see the answer')
        : t('已发送给 Agent', 'Sent to the Agent'),
    )
  }

  function insertCitation() {
    if (!selection?.text) return
    const quote = `\n\n> ${selection.text.replace(/\n/g, '\n> ')}\n>\n> — ${item.title}，第 ${page + 1} 页\n`
    const marker = '\n---\n'
    const note = item.note.includes(marker) ? item.note.replace(marker, `${quote}${marker}`) : `${item.note}${quote}`
    dispatch({ type: 'UPDATE_NOTE', key: item.key, note })
    setSelection(null)
    setNotice(t('已插入引用条到 notes.md', 'Citation inserted into notes.md'))
  }

  function translateSelection() {
    const text = selection?.text || ''
    if (!text) return
    const service = state.translations.selection.service
    const engine = service === 'google' ? 'Google' : service === 'agent' ? t('Agent 模型', 'Agent model') : t('未选择服务', 'No service')
    const ready = service === 'google' || (service === 'agent' && Boolean(state.translations.selection.model))
    setTranslatePopup({
      text,
      status: ready ? 'loading' : 'blocked',
      result: ready
        ? ''
        : t(
            '尚未选择翻译服务。打开「工具 → 划词翻译」选择 Agent 模型或 Google 后再试。',
            'No translation service selected. Open Tools → Selection translation, choose an Agent model or Google, then retry.',
          ),
      engine,
    })
    setSelection(null)
    if (!ready) return
    setTimeout(() => {
      setTranslatePopup((current) =>
        current
          ? { ...current, status: 'done', result: demoTranslate(text, state.language) }
          : current,
      )
    }, 620)
  }

  if (!item || !pdfFile) {
    return (
      <div className="app-page-empty">
        <Icon name="file-text" size={24} />
        <p>{t('该条目没有 PDF 文件', 'This item has no PDF file')}</p>
      </div>
    )
  }

  return (
    <div className={`app-pdf-workspace ${compact ? 'compact' : ''} ${sideOpen ? 'side-open' : ''}`}>
      <div className="app-pdf-topbar">
        {!compact && (
          <button type="button" className="app-icon-button" title={t('返回条目', 'Back to item')} onClick={onBack}>
            <Icon name="arrow-left" size={13} />
          </button>
        )}
        {compact && (
          <button type="button" className="app-icon-button" title={t('返回条目', 'Back to item')} onClick={onBack}>
            <Icon name="arrow-left" size={13} />
          </button>
        )}
        {!compact && (
          <div className="app-pdf-title">
            <strong>{item.title}</strong>
            <span>{pdfFile.name} · {totalPages} pages</span>
          </div>
        )}
        <div className="app-pdf-spacer" />
        {!compact && (
          <div className="app-segmented small">
            <button type="button" className={mode === 'single' ? 'active' : ''} onClick={() => setMode('single')}>{t('单页', 'Single')}</button>
            <button type="button" className={mode === 'scroll' ? 'active' : ''} onClick={() => setMode('scroll')}>{t('滚动', 'Scroll')}</button>
          </div>
        )}
        {mode === 'single' && (
          <div className="app-pdf-pager">
            <button type="button" className="app-icon-button" disabled={page <= 0} onClick={() => setPage((value) => Math.max(0, value - 1))}>
              <Icon name="chevron-left" size={11} />
            </button>
            <span>{page + 1} / {pageCount}</span>
            <button type="button" className="app-icon-button" disabled={page >= pageCount - 1} onClick={() => setPage((value) => Math.min(pageCount - 1, value + 1))}>
              <Icon name="chevron-right" size={11} />
            </button>
          </div>
        )}
        <div className="app-pdf-zoom">
          <button type="button" onClick={() => setZoom((value) => Math.max(0.5, Math.round((value - 0.1) * 10) / 10))}>−</button>
          <span>{Math.round(zoom * 100)}%</span>
          <button type="button" onClick={() => setZoom((value) => Math.min(4, Math.round((value + 0.1) * 10) / 10))}>+</button>
          <button type="button" title={t('重置缩放', 'Reset zoom')} onClick={() => setZoom(compact ? 1.1 : 1.4)}>
            <Icon name="refresh" size={10} />
          </button>
        </div>
        {!compact && (
          <button type="button" className="app-small-button" title={t('左侧 PDF、右侧 Markdown 并排阅读', 'Read the PDF and Markdown side by side')} onClick={onOpenReading}>
            <Icon name="columns" size={10} />
            {t('阅读模式', 'Reading mode')}
          </button>
        )}
        <button type="button" className="app-icon-button" title={t('在系统应用中打开', 'Open in system viewer')} onClick={() => setNotice(t('演示：已交给系统 PDF 阅读器', 'Demo: opened in the system PDF viewer'))}>
          <Icon name="external-link" size={11} />
        </button>
      </div>

      <div className="app-pdf-toolbar">
        {TOOLS.map((entry) => (
          <button
            type="button"
            key={entry.id}
            className={`app-pdf-tool ${tool === entry.id ? 'active' : ''}`}
            title={t(entry.titleZh, entry.titleEn)}
            onClick={() => {
              setTool(entry.id)
              setSelection(null)
            }}
          >
            {entry.label}
          </button>
        ))}
        <i className="app-toolbar-divider" />
        <div className="app-pdf-colors">
          {COLORS.map((value) => (
            <button
              type="button"
              key={value}
              className={`app-pdf-color ${color === value ? 'active' : ''}`}
              style={{ background: value }}
              title={value}
              onClick={() => setColor(value)}
            />
          ))}
        </div>
        <button
          type="button"
          className="app-pdf-width"
          title={t('线宽', 'Line width')}
          onClick={() => setWidth((value) => (value === 1 ? 2 : value === 2 ? 3 : 1))}
        >
          {t('线宽', 'Width')} · {width === 1 ? t('细', 'Thin') : width === 2 ? t('中', 'Medium') : t('粗', 'Thick')}
        </button>
        <div className="app-pdf-spacer" />
        <span className="app-pdf-text-chip"><Icon name="file-text" size={9} />{t('文本层', 'Text layer')}</span>
        <button
          type="button"
          className={`app-pdf-annotation-toggle ${sideOpen ? 'active' : ''}`}
          onClick={() => setSideOpen((value) => !value)}
        >
          {t('注释', 'Notes')} {annotations.length}
        </button>
        <button type="button" className="app-pdf-ocr" onClick={() => setNotice(t('OCR 文本层仅桌面版 Windows 可用', 'OCR text layer is only available on desktop Windows'))}>
          OCR
        </button>
      </div>

      <div className="app-pdf-body">
        <div className="app-pdf-pages">
          {mode === 'scroll' ? (
            Array.from({ length: pageCount }, (_, index) => (
              <PdfPage
                key={index}
                index={index}
                item={item}
                zoom={zoom}
                annotations={annotations.filter((annotation) => annotation.page === index)}
                tool={tool}
                onSelect={(data) => {
                  setPage(index)
                  handleSelection(data)
                }}
                onNote={(point) => {
                  setPage(index)
                  addNoteAt(point)
                }}
                onAnnotation={(annotation) => setAnnotationPopup(annotation)}
                onDelete={deleteAnnotation}
              />
            ))
          ) : (
            <PdfPage
              index={page}
              item={item}
              zoom={zoom}
              annotations={pageAnnotations}
              tool={tool}
              onSelect={handleSelection}
              onNote={addNoteAt}
              onAnnotation={(annotation) => setAnnotationPopup(annotation)}
              onDelete={deleteAnnotation}
            />
          )}
          {pageCount < totalPages && mode === 'single' && page === pageCount - 1 && (
            <div className="app-pdf-preview-note">
              {t(`演示只包含前 ${pageCount} 页预览，桌面版可浏览完整 ${totalPages} 页 PDF。`, `The demo ships the first ${pageCount} preview pages; the desktop app reads all ${totalPages} pages.`)}
            </div>
          )}
        </div>

        {sideOpen && (
          <aside className="app-annotation-sidebar">
            <div className="app-annotation-head">
              <span>{t('注释', 'Notes')} {annotations.length}</span>
              <button type="button" className="app-icon-button" onClick={() => setSideOpen(false)}>
                <Icon name="x" size={10} />
              </button>
            </div>
            <div className="app-annotation-filter">
              <button type="button" className={!filterColor ? 'active' : ''} onClick={() => setFilterColor('')}>{t('全部', 'All')}</button>
              {COLORS.map((value) => (
                <button
                  type="button"
                  key={value}
                  className={filterColor === value ? 'active' : ''}
                  style={{ background: value }}
                  onClick={() => setFilterColor(filterColor === value ? '' : value)}
                />
              ))}
            </div>
            <div className="app-annotation-list">
              {visibleAnnotations.length === 0 ? (
                <div className="app-annotation-empty">{t('暂无注释', 'No annotations yet')}</div>
              ) : (
                visibleAnnotations.map((annotation) => (
                  <button
                    type="button"
                    key={annotation.id}
                    className="app-annotation-card"
                    onClick={() => {
                      setPage(annotation.page)
                      setAnnotationPopup(annotation)
                    }}
                  >
                    <span className="app-annotation-glyph" style={{ color: annotation.color }}>
                      {annotation.kind === 'highlight' ? '▮' : annotation.kind === 'note' ? '✎' : annotation.kind === 'wavy' ? '≈' : 'U'}
                    </span>
                    <span className="app-annotation-meta">{t('第', 'Page')} {annotation.page + 1} {t('页', '')}</span>
                    <span className="app-annotation-text">{annotation.comment || annotation.text || t('空便签', 'Empty note')}</span>
                    <span className="app-annotation-remove" onClick={(event) => { event.stopPropagation(); deleteAnnotation(annotation.id) }}>
                      <Icon name="trash" size={9} />
                    </span>
                  </button>
                ))
              )}
            </div>
          </aside>
        )}
      </div>

      {selection && (
        <SelectionPopup
          selection={selection}
          color={color}
          tool={tool}
          onColor={setColor}
          onTool={(value) => {
            setTool(value)
            addAnnotation({ kind: value, rects: selection.rects, text: selection.text })
          }}
          onCopy={() => copyText(selection.text)}
          onTranslate={translateSelection}
          onCite={insertCitation}
          onAsk={() => askAI(selection.text)}
          onClose={() => setSelection(null)}
        />
      )}

      {annotationPopup && (
        <AnnotationPopup
          annotation={annotationPopup}
          onClose={() => setAnnotationPopup(null)}
          onChange={(patch) => updateAnnotation(annotationPopup.id, patch)}
          onDelete={() => deleteAnnotation(annotationPopup.id)}
          onCopy={() => copyText(annotationPopup.text || annotationPopup.comment || '')}
        />
      )}

      {translatePopup && (
        <TranslatePopup
          popup={translatePopup}
          onClose={() => setTranslatePopup(null)}
          onRetry={() => {
            const text = translatePopup.text
            const service = state.translations.selection.service
            const ready = service === 'google' || (service === 'agent' && Boolean(state.translations.selection.model))
            if (!ready) {
              setTranslatePopup((current) => current ? { ...current, status: 'blocked' } : current)
              return
            }
            setTranslatePopup({ ...translatePopup, status: 'loading', result: '' })
            setTimeout(() => setTranslatePopup((current) => current ? { ...current, status: 'done', result: demoTranslate(text, state.language) } : current), 600)
          }}
          onCopy={() => copyText(translatePopup.result)}
        />
      )}

      {notice && <div className="app-pdf-notice">{notice}</div>}
    </div>
  )
}

function PdfPage({ index, item, zoom, annotations, tool, onSelect, onNote, onAnnotation, onDelete }) {
  const { t } = useDemo()
  const page = item.previewPages?.[index]
  const text = usePageText(page)
  const pageRef = useRef(null)
  if (!page) {
    return (
      <div className="app-pdf-missing">
        <Icon name="file-text" size={22} />
        <span>{t(`第 ${index + 1} 页不在在线演示预览中`, `Page ${index + 1} is not in the online preview`)}</span>
      </div>
    )
  }
  const dimensions = text || { width: 612, height: 792 }

  function mouseUp() {
    if (tool !== 'select') return
    const selection = window.getSelection()
    if (!selection || selection.isCollapsed || !pageRef.current) return
    const textValue = selection.toString().trim()
    if (!textValue) return
    const rect = pageRef.current.getBoundingClientRect()
    const rects = [...selection.getRangeAt(0).getClientRects()]
      .filter((entry) => entry.width > 1 && entry.height > 1)
      .map((entry) => ({
        x: Math.max(0, (entry.left - rect.left) / rect.width),
        y: Math.max(0, (entry.top - rect.top) / rect.height),
        w: Math.min(1, entry.width / rect.width),
        h: Math.min(1, entry.height / rect.height),
      }))
    if (!rects.length) return
    const first = selection.getRangeAt(0).getClientRects()[0]
    const win = pageRef.current.closest('.app-window')
    const winRect = win ? win.getBoundingClientRect() : { left: 0, top: 0, width: 1400 }
    const ratio = winRect.width / 1400 || 1
    onSelect({
      text: textValue,
      rects,
      page: index,
      x: Math.max(10, (rects[0].x + rects[0].w) * rect.width),
      y: Math.max(10, rects[0].y * rect.height),
      viewportX: Math.min(950, Math.max(12, (first.left - winRect.left) / ratio - 190)),
      viewportY: Math.min(
        (winRect.height || 789) / ratio - 250,
        Math.max(58, (first.top - winRect.top) / ratio - 14),
      ),
    })
  }

  return (
    <div
      className={`app-pdf-page-wrap ${tool === 'note' ? 'note-tool' : ''}`}
      style={{ width: `${480 * zoom}px` }}
    >
      <div
        className="app-pdf-page"
        ref={pageRef}
        style={{ aspectRatio: `${dimensions.width} / ${dimensions.height}` }}
        onMouseUp={mouseUp}
        onClick={(event) => {
          if (tool !== 'note') return
          const rect = pageRef.current.getBoundingClientRect()
          onNote({
            x: (event.clientX - rect.left) / rect.width,
            y: (event.clientY - rect.top) / rect.height,
          })
        }}
      >
        <img src={page.image} alt={`Page ${index + 1}`} draggable={false} />
        {text && (
          <div className="app-pdf-text-layer">
            {text.lines.map(([x, y, w, h, value], lineIndex) => {
              // Vertical page stamps and rotated margin text produce line boxes
              // much taller than wide; skip them so their oversized glyphs do
              // not cover the page or capture the selection.
              if (h > w * 3 && w < dimensions.width * 0.12) return null
              return (
                <span
                  key={lineIndex}
                  style={{
                    left: `${(x / dimensions.width) * 100}%`,
                    top: `${(y / dimensions.height) * 100}%`,
                    width: `${(w / dimensions.width) * 100}%`,
                    height: `${(h / dimensions.height) * 100}%`,
                    fontSize: `${(h / dimensions.height) * 100}cqw`,
                  }}
                >
                  {value}
                </span>
              )
            })}
          </div>
        )}
        {annotations.map((annotation) => (
          <AnnotationLayer
            key={annotation.id}
            annotation={annotation}
            tool={tool}
            onClick={() => {
              if (tool === 'eraser') onDelete(annotation.id)
              else onAnnotation(annotation)
            }}
          />
        ))}
      </div>
      <span className="app-pdf-page-number">{index + 1}</span>
    </div>
  )
}

function AnnotationLayer({ annotation, tool, onClick }) {
  return (
    <>
      {annotation.rects.map((rect, index) => (
        <span
          key={index}
          className={`app-pdf-annotation ${annotation.kind}`}
          style={{
            left: `${rect.x * 100}%`,
            top: `${rect.y * 100}%`,
            width: `${rect.w * 100}%`,
            height: `${rect.h * 100}%`,
            background: annotation.kind === 'highlight' ? `${annotation.color}66` : 'transparent',
            borderBottomColor: annotation.kind === 'highlight' ? undefined : annotation.color,
            borderBottomWidth: annotation.kind === 'highlight' ? undefined : `${annotation.width}px`,
            borderBottomStyle: annotation.kind === 'wavy' ? 'dashed' : annotation.kind === 'underline' ? 'solid' : undefined,
          }}
          onClick={(event) => {
            event.stopPropagation()
            onClick()
          }}
          title={annotation.text || annotation.comment}
        >
          {annotation.kind === 'note' && <Icon name="file-text" size={10} style={{ color: annotation.color }} />}
        </span>
      ))}
    </>
  )
}

function SelectionPopup({ selection, color, onColor, onTool, onCopy, onTranslate, onCite, onAsk, onClose }) {
  const { t } = useDemo()
  return (
    <div className="app-pdf-popup selection" style={{ left: selection.viewportX ?? 120, top: selection.viewportY ?? 120 }}>
      <div className="app-pdf-popup-head">
        <span>{t('已选中', 'Selection')} · {selection.text.replace(/\s+/g, ' ').length} {t('字', 'chars')}</span>
        <button type="button" onClick={onClose}><Icon name="x" size={9} /></button>
      </div>
      <div className="app-pdf-popup-colors">
        {COLORS.map((value) => (
          <button type="button" key={value} className={color === value ? 'active' : ''} style={{ background: value }} onClick={() => onColor(value)} />
        ))}
      </div>
      <div className="app-pdf-popup-row">
        <button type="button" onClick={() => onTool('highlight')}><b>▮</b> {t('高亮', 'Highlight')}</button>
        <button type="button" onClick={() => onTool('underline')}><b>U</b> {t('下划线', 'Underline')}</button>
        <button type="button" onClick={() => onTool('wavy')}><b>≈</b> {t('波浪线', 'Wavy')}</button>
        <button type="button" onClick={onTranslate}><b>译</b> {t('翻译', 'Translate')}</button>
        <button type="button" onClick={onCite}><b>❝</b> {t('引用', 'Cite')}</button>
        <button type="button" onClick={onAsk}><b>✦</b> {t('问问 AI', 'Ask AI')}</button>
        <button type="button" onClick={onCopy}><Icon name="copy" size={9} /> {t('复制', 'Copy')}</button>
      </div>
      <p className="app-pdf-popup-quote">{selection.text.slice(0, 180)}</p>
    </div>
  )
}

function AnnotationPopup({ annotation, onClose, onChange, onDelete, onCopy }) {
  const { t } = useDemo()
  return (
    <div className="app-pdf-popup annotation">
      <div className="app-pdf-popup-head">
        <span className="app-annotation-glyph" style={{ color: annotation.color }}>
          {annotation.kind === 'highlight' ? '▮' : annotation.kind === 'note' ? '✎' : 'U'}
        </span>
        <span>{t('高亮', 'Highlight')} · {t('第', 'Page')} {annotation.page + 1} {t('页', '')}</span>
        <button type="button" onClick={onClose}><Icon name="x" size={9} /></button>
      </div>
      <div className="app-pdf-popup-colors">
        {COLORS.map((value) => (
          <button type="button" key={value} className={annotation.color === value ? 'active' : ''} style={{ background: value }} onClick={() => onChange({ color: value })} />
        ))}
      </div>
      <div className="app-pdf-popup-row">
        {['highlight', 'underline', 'wavy', 'note'].map((kind) => (
          <button type="button" key={kind} className={annotation.kind === kind ? 'active' : ''} onClick={() => onChange({ kind })}>
            {kind === 'highlight' ? '▮' : kind === 'underline' ? 'U' : kind === 'wavy' ? '≈' : '✎'}
          </button>
        ))}
      </div>
      {annotation.text ? <p className="app-pdf-popup-quote">{annotation.text.slice(0, 240)}</p> : null}
      <label className="app-pdf-comment">
        {annotation.kind === 'note' ? t('便签内容', 'Note') : t('备注', 'Comment')}
        <textarea value={annotation.comment} rows={3} onChange={(event) => onChange({ comment: event.target.value })} />
      </label>
      <div className="app-pdf-popup-footer">
        <button type="button" onClick={onCopy}><Icon name="copy" size={9} /> {t('复制文字', 'Copy text')}</button>
        <div className="app-detail-spacer" />
        <button type="button" className="danger" onClick={onDelete}><Icon name="trash" size={9} /> {t('删除', 'Delete')}</button>
      </div>
    </div>
  )
}

function TranslatePopup({ popup, onClose, onRetry, onCopy }) {
  const { state, dispatch, t } = useDemo()
  return (
    <div className="app-pdf-popup translate">
      <div className="app-pdf-popup-head">
        <span>{t('划词翻译', 'Selection translation')}</span>
        <span className="app-engine-chip">{popup.engine}</span>
        <button type="button" onClick={onClose}><Icon name="x" size={9} /></button>
      </div>
      <div className="app-translate-popup-source">{popup.text.slice(0, 260)}</div>
      <div className={`app-translate-popup-result ${popup.status}`}>
        {popup.status === 'loading' ? (
          <span><i className="app-spinner" /> {t('正在翻译…', 'Translating…')}</span>
        ) : (
          popup.result
        )}
      </div>
      <div className="app-pdf-popup-footer">
        <span className="app-target-label">{t('目标语言', 'Target')} · {state.translations.selection.target}</span>
        <button type="button" onClick={() => dispatch({ type: 'OPEN_PAGE', kind: 'translate' })}>{t('打开翻译设置', 'Open settings')}</button>
        <div className="app-detail-spacer" />
        <button type="button" onClick={onRetry}><Icon name="refresh" size={9} /> {t('重试', 'Retry')}</button>
        <button type="button" onClick={onCopy}><Icon name="copy" size={9} /> {t('复制', 'Copy')}</button>
      </div>
    </div>
  )
}
