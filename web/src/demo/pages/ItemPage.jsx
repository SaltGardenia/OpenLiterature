import { useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import {
  citationText,
  creatorLine,
  creatorName,
  formatBytes,
  formatCount,
  shortDate,
  statusMeta,
  typeColor,
} from '../data'
import { useDemo } from '../state'

function emitAgent(prompt) {
  window.dispatchEvent(new CustomEvent('openliterature-demo-agent', { detail: prompt }))
}

export default function ItemPage({ tab }) {
  const { state, dispatch, itemMap, t, tagColors } = useDemo()
  const item = itemMap.get(tab?.key)
  const [edit, setEdit] = useState(null)
  const [authorsOpen, setAuthorsOpen] = useState(false)
  const [tagInput, setTagInput] = useState('')
  const [tagEditing, setTagEditing] = useState(false)
  const [translationOpen, setTranslationOpen] = useState(false)
  const itemTags = item?.tags || []
  const [editingTag, setEditingTag] = useState(null)
  const pdf = item?.files.find((file) => file.kind === 'pdf')

  const metadata = useMemo(() => {
    if (!item) return []
    return [
      ['类型', t(item.typeLabel, item.type === 'preprint' ? 'Preprint' : item.typeLabel), 'type'],
      ['日期', item.date || '—', 'date'],
      ['卷', item.volume || '—', 'volume'],
      ['期', item.issue || '—', 'issue'],
      ['页码', item.pages || '—', 'pages'],
      ['来源', item.publication || '—', 'publication'],
      ['出版社', item.publisher || '—', 'publisher'],
      ['语言', '—', 'language'],
      ['DOI', item.doi || '—', 'doi'],
      ['Paper URL', item.paperUrl || item.url || '—', 'paperUrl'],
      ['Code URL', item.codeUrl || '—', 'codeUrl'],
      ['Project URL', item.projectUrl || '—', 'projectUrl'],
      ['ISSN', '—', 'issn'],
      ['ISBN', '—', 'isbn'],
      ['文献标识', item.key, 'key'],
      ['文件夹', `~/Documents/OpenLiteratureTest/items/${item.key}`, 'folder'],
      ['添加时间', shortDate(item.added) || '—', 'added'],
      ['修改时间', shortDate(item.modified) || '—', 'modified'],
    ]
  }, [item, t])

  if (!item) {
    return (
      <div className="app-page-empty">
        <Icon name="book-open" size={26} />
        <p>{t('该条目已不存在', 'This item no longer exists')}</p>
      </div>
    )
  }

  function save(field, value) {
    if (field === 'title') {
      if (value.trim()) dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { title: value.trim(), modified: new Date().toISOString().slice(0, 19).replace('T', ' ') } })
    } else if (field === 'type') {
      const aliases = {
        '预印本': 'preprint',
        '期刊论文': 'journalArticle',
        '会议论文': 'conferencePaper',
        '图书': 'book',
        '图书章节': 'bookSection',
        '学位论文': 'thesis',
        '报告': 'report',
        '网页': 'webpage',
        '博客文章': 'blogPost',
        '笔记': 'note',
        '数据集': 'dataset',
        '软件': 'software',
        Preprint: 'preprint',
        'Journal article': 'journalArticle',
        'Conference paper': 'conferencePaper',
        Book: 'book',
        'Book section': 'bookSection',
        Thesis: 'thesis',
        Report: 'report',
        Webpage: 'webpage',
        'Blog post': 'blogPost',
        Note: 'note',
        Dataset: 'dataset',
        Software: 'software',
      }
      const label = value.trim()
      dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { type: aliases[label] || item.type, typeLabel: label || item.typeLabel } })
    } else if (field === 'authors') {
      const creators = value
        .split(/[,;，\n]+/)
        .map((name) => name.trim())
        .filter(Boolean)
        .map((name) => {
          const parts = name.split(/\s+/)
          return { first: parts.slice(0, -1).join(' '), last: parts.slice(-1)[0] || '' }
        })
      dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { creators, creatorCount: creators.length } })
    } else {
      dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { [field]: value } })
    }
    setEdit(null)
  }

  function copyCitation() {
    const text = citationText(item)
    navigator.clipboard?.writeText(text).catch(() => {})
    dispatch({ type: 'NOTICE', text: t('引用已复制到剪贴板', 'Citation copied to clipboard'), kind: 'success' })
  }

  function addTag() {
    const values = tagInput
      .split(/[,，\s]+/)
      .map((value) => value.trim())
      .filter(Boolean)
    const next = [...new Set([...itemTags, ...values])]
    dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { tags: next } })
    setTagInput('')
    setTagEditing(false)
  }

  function deleteFile(file) {
    dispatch({
      type: 'SET_CONFIRM_DELETE',
      value: { type: 'file', name: file.name, kind: file.kind, path: `items/${item.key}/${file.name}`, itemKey: item.key, size: file.size || 0 },
    })
  }

  const authors = authorsOpen
    ? item.creators.map(creatorName).join(', ')
    : creatorLine(item, state.language, 6)
  const status = statusMeta(item.status)

  return (
    <div className="app-detail-scroll">
      <div className="app-detail-inner">
        <div className="app-detail-top">
          <i className="app-type-dot" style={{ background: typeColor(item.type) }} />
          <span className="app-detail-type">{t(item.typeLabel, item.type === 'preprint' ? 'Preprint' : item.typeLabel)}</span>
          <span className="app-detail-year">{item.year}</span>
          <span className="app-status-chip" style={{ color: status.color, borderColor: `${status.color}55`, background: `${status.color}14` }}>
            {t(status.zh, status.en)}
          </span>
          <div className="app-detail-spacer" />
          <div className="app-detail-actions">
            {item.paperUrl && (
              <a className="app-action-chip paper" href={item.paperUrl} target="_blank" rel="noreferrer">
                <Icon name="book-open" size={12} />
                Paper
              </a>
            )}
            {item.codeUrl && (
              <a className="app-action-chip code" href={item.codeUrl} target="_blank" rel="noreferrer">
                <Icon name="code" size={12} />
                Code
              </a>
            )}
            {item.projectUrl && (
              <a className="app-action-chip project" href={item.projectUrl} target="_blank" rel="noreferrer">
                <Icon name="globe" size={12} />
                Project
              </a>
            )}
            <button type="button" className="app-action-chip notes" onClick={() => dispatch({ type: 'OPEN_NOTE', key: item.key })}>
              <Icon name="file-text" size={12} />
              {t('笔记', 'Notes')}
            </button>
            <button type="button" className="app-action-chip folder" onClick={() => dispatch({ type: 'NOTICE', text: t('演示：已在文件管理器中打开条目文件夹', 'Demo: opened the item folder in the file manager'), kind: 'info' })}>
              <Icon name="folder-open" size={12} />
              {t('文件夹', 'Folder')}
            </button>
            <button type="button" className="app-action-chip citation" onClick={copyCitation}>
              <Icon name="copy" size={12} />
              {t('复制引用', 'Copy citation')}
            </button>
            {pdf && (
              <button type="button" className="app-action-chip reading" onClick={() => dispatch({ type: 'OPEN_READING', key: item.key })}>
                <Icon name="columns" size={12} />
                {t('阅读模式', 'Reading')}
              </button>
            )}
          </div>
        </div>

        <div className="app-detail-title">
          <h2>{item.title}</h2>
          <button type="button" className="app-edit-button" title={t('编辑标题', 'Edit title')} onClick={() => setEdit('title')}>
            <Icon name="pencil" size={12} />
          </button>
          {edit === 'title' && <InlineEditor value={item.title} onCommit={(value) => save('title', value)} onCancel={() => setEdit(null)} multiline />}
        </div>

        {authorsOpen && (
          <button type="button" className="app-expand-authors collapse" onClick={() => setAuthorsOpen(false)}>
            <Icon name="chevron-down" size={9} />
            {t('收起作者列表', 'Collapse authors')}
          </button>
        )}

        <div className="app-detail-authors-row">
          <p>{authors}</p>
          <button type="button" className="app-edit-button" title={t('编辑作者', 'Edit authors')} onClick={() => setEdit('authors')}>
            <Icon name="pencil" size={11} />
          </button>
          {edit === 'authors' && (
            <InlineEditor
              value={item.creators.map(creatorName).join('\n')}
              onCommit={(value) => save('authors', value)}
              onCancel={() => setEdit(null)}
              multiline
              hint={t('每行一位作者 · 失焦或 Ctrl+Enter 保存 · Esc 取消', 'One author per line · blur or Ctrl+Enter to save · Esc to cancel')}
            />
          )}
        </div>

        {!authorsOpen && item.creatorCount > 6 && (
          <button type="button" className="app-expand-authors" onClick={() => setAuthorsOpen(true)}>
            <Icon name="chevron-right" size={9} />
            {t(`展开全部 ${item.creatorCount} 位作者`, `Show all ${item.creatorCount} authors`)}
          </button>
        )}

        <div className="app-detail-venue-row">
          <p>{item.publication || t('添加来源', 'Add source')} · {item.year || '—'}</p>
          <button type="button" className="app-edit-button" title={t('编辑来源', 'Edit source')} onClick={() => setEdit('publication')}>
            <Icon name="pencil" size={11} />
          </button>
          {edit === 'publication' && (
            <InlineEditor value={item.publication} onCommit={(value) => save('publication', value)} onCancel={() => setEdit(null)} />
          )}
        </div>

        <div className="app-detail-tags">
          {itemTags.map((tag) => {
            const color = tagColors.get(tag) || '#2f6fdd'
            return (
              <span key={tag} className="app-tag-edit-wrap">
                <button
                  type="button"
                  className="app-tag"
                  style={{ color, background: `${color}18`, borderColor: `${color}55` }}
                  onClick={() => {
                    dispatch({ type: 'SET_TAG_FILTER', value: tag })
                    dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
                  }}
                  onDoubleClick={() => setEditingTag(tag)}
                >
                  {tag}
                </button>
                <button
                  type="button"
                  className="app-tag-remove"
                  title={t('移除标签', 'Remove tag')}
                  onClick={() => dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { tags: itemTags.filter((entry) => entry !== tag) } })}
                >
                  ×
                </button>
                {editingTag === tag && (
                  <InlineEditor
                    value={tag}
                    onCommit={(value) => {
                      if (value.trim()) {
                        dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { tags: itemTags.map((entry) => (entry === tag ? value.trim() : entry)) } })
                      }
                      setEditingTag(null)
                    }}
                    onCancel={() => setEditingTag(null)}
                  />
                )}
              </span>
            )
          })}
          {tagEditing ? (
            <span className="app-tag-input-wrap">
              <input
                autoFocus
                value={tagInput}
                placeholder={t('标签，逗号分隔', 'Tags, comma separated')}
                onChange={(event) => setTagInput(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') addTag()
                  if (event.key === 'Escape') setTagEditing(false)
                }}
                onBlur={() => {
                  if (tagInput.trim()) addTag()
                  else setTagEditing(false)
                }}
              />
            </span>
          ) : (
            <button type="button" className="app-tag-add" onClick={() => setTagEditing(true)}>
              <Icon name="plus" size={9} />
              {t('标签', 'Tag')}
            </button>
          )}
        </div>

        <hr className="app-divider" />

        <div className="app-files-head">
          <span className="app-section-label">{t('文件夹内容', 'FOLDER CONTENTS')}</span>
          <span className="app-count-mono">{item.files.length}</span>
          <span className="app-detail-spacer" />
          {pdf && (
            <div className="app-translate-wrap">
              <button type="button" className="app-small-button" onClick={() => setTranslationOpen((value) => !value)}>
                <Icon name="globe" size={11} />
                {t('获取翻译', 'Get translation')}
                <Icon name="chevron-down" size={9} />
              </button>
              {translationOpen && (
                <div className="app-translate-menu">
                  <button
                    type="button"
                    onClick={() => {
                      setTranslationOpen(false)
                      dispatch({ type: 'OPEN_PAGE', kind: 'fullTranslate' })
                      dispatch({ type: 'NOTICE', text: t('已打开有鸭译，可在全篇翻译页开始任务', 'YouyaTranslate opened; start the job on the translation page'), kind: 'info' })
                    }}
                  >
                    <Icon name="book-open" size={12} />
                    <span>
                      <b>{t('有鸭译', 'YouyaTranslate')}</b>
                      <small>{t('保留原文版式 · 生成双语与纯译 PDF', 'Keep layout · bilingual and translated PDFs')}</small>
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTranslationOpen(false)
                      dispatch({ type: 'NOTICE', text: t('pdftranslator：本月额度已用完（每月免费 30 页）', 'pdftranslator: monthly quota used up (30 free pages)'), kind: 'warning' })
                    }}
                  >
                    <Icon name="globe" size={12} />
                    <span>
                      <b>{t('pdftranslator（每月免费 30 页）', 'pdftranslator (30 free pages / month)')}</b>
                      <small>{t('云端免费翻译 · 英文版与中英对照版', 'Free cloud translation · English and bilingual PDFs')}</small>
                    </span>
                  </button>
                </div>
              )}
            </div>
          )}
          <button
            type="button"
            className="app-small-button"
            onClick={() => {
              const name = `未命名 ${item.files.filter((file) => file.kind === 'markdown').length + 1}.md`
              dispatch({ type: 'TOGGLE_ITEM_FILE', key: item.key, file: name })
              dispatch({ type: 'NOTICE', text: t('已新建 Markdown 文件', 'Markdown file created'), kind: 'success' })
            }}
          >
            <Icon name="file-plus" size={11} />
            {t('新建 Markdown', 'New Markdown')}
          </button>
          <button type="button" className="app-text-button" onClick={() => dispatch({ type: 'NOTICE', text: t('演示：已在资源管理器中打开', 'Demo: opened in file manager'), kind: 'info' })}>
            {t('在资源管理器中打开', 'Open in file manager')}
          </button>
        </div>

        <div className="app-files">
          {item.files.length === 0 ? (
            <div className="app-files-empty">{t('这个文件夹还是空的。可以把 PDF 或其他文件拖进该目录。', 'This folder is empty. Drop a PDF or other file here.')}</div>
          ) : (
            item.files.map((file) => {
              const kind = file.kind === 'pdf' ? 'PDF' : file.kind === 'image' ? 'IMAGE' : 'MARKDOWN'
              return (
                <div
                  key={file.name}
                  className="app-file-row"
                  role="button"
                  tabIndex={0}
                  onClick={() => {
                    if (file.kind === 'pdf') dispatch({ type: 'OPEN_PDF', key: item.key })
                    else if (file.kind === 'image') dispatch({ type: 'OPEN_IMAGE', key: item.key, file: file.name })
                    else dispatch({ type: 'OPEN_NOTE', key: item.key, file: file.name })
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      if (file.kind === 'pdf') dispatch({ type: 'OPEN_PDF', key: item.key })
                      else if (file.kind === 'image') dispatch({ type: 'OPEN_IMAGE', key: item.key, file: file.name })
                      else dispatch({ type: 'OPEN_NOTE', key: item.key, file: file.name })
                    }
                  }}
                >
                  <Icon name="file-text" size={13} className={file.kind === 'pdf' ? 'app-red-icon' : 'app-accent-icon'} />
                  <span>{file.name}</span>
                  <em>{kind}</em>
                  <small>{file.size ? formatBytes(file.size) : ''}</small>
                  <button
                    type="button"
                    className="app-icon-button file-delete"
                    title={t('移入回收站', 'Move to Trash')}
                    onClick={(event) => {
                      event.stopPropagation()
                      deleteFile(file)
                    }}
                  >
                    <Icon name="trash" size={11} />
                  </button>
                </div>
              )
            })
          )}
        </div>

        <hr className="app-divider" />

        <div className="app-section-row">
          <span className="app-section-label">{t('摘要', 'ABSTRACT')}</span>
          <button type="button" className="app-edit-button" title={t('编辑摘要', 'Edit abstract')} onClick={() => setEdit('abstract')}>
            <Icon name="pencil" size={11} />
          </button>
        </div>
        {edit === 'abstract' ? (
          <InlineEditor value={item.abstract} multiline onCommit={(value) => save('abstract', value)} onCancel={() => setEdit(null)} />
        ) : (
          <p className="app-abstract" onClick={() => setEdit('abstract')}>
            {item.abstract || t('暂无摘要，点击添加。', 'No abstract yet. Click to add one.')}
          </p>
        )}

        <hr className="app-divider" />

        <div className="app-files-head">
          <span className="app-section-label">{t('元数据', 'METADATA')}</span>
          <span className="app-detail-spacer" />
          <button
            type="button"
            className="app-small-button"
            onClick={() => {
              dispatch({ type: 'SET_AGENT_OPEN', value: true })
              emitAgent(t('补齐当前论文的元数据与链接', 'Fill in the current paper’s metadata and links'))
              dispatch({ type: 'NOTICE', text: t('已交给 Agent', 'Sent to the Agent'), kind: 'info' })
            }}
          >
            <Icon name="download" size={11} />
            {t('抓取元数据', 'Fetch metadata')}
          </button>
        </div>

        <div className="app-metadata">
          {metadata.map(([label, value, key]) => {
            const empty = !value || value === '—'
            return (
              <div className="app-meta-row" key={label} onDoubleClick={() => setEdit(`meta:${key}`)}>
                <span className="app-meta-label">{label}</span>
                <span className={`app-meta-value ${empty ? 'empty' : ''}`}>{value}</span>
                {!['key', 'folder', 'added', 'modified'].includes(key) && (
                  <button type="button" className="app-icon-button" onClick={() => setEdit(`meta:${key}`)}>
                    <Icon name="pencil" size={9} />
                  </button>
                )}
                {edit === `meta:${key}` && (
                  <InlineEditor
                    value={value === '—' ? '' : value}
                    multiline={key === 'paperUrl' || key === 'codeUrl' || key === 'projectUrl'}
                    onCommit={(next) => save(key, next === '' ? '' : next)}
                    onCancel={() => setEdit(null)}
                  />
                )}
              </div>
            )
          })}
        </div>
      </div>
    </div>
  )
}

function InlineEditor({ value, onCommit, onCancel, multiline = false, hint }) {
  const { t } = useDemo()
  const [draft, setDraft] = useState(value || '')
  const cancelled = useRef(false)
  const commit = () => {
    if (cancelled.current) return
    onCommit(draft)
  }
  const cancel = () => {
    cancelled.current = true
    onCancel()
  }
  return (
    <div className={`app-inline-editor ${multiline ? 'multiline' : ''}`} onClick={(event) => event.stopPropagation()}>
      {multiline ? (
        <textarea
          autoFocus
          rows={4}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) commit()
            if (event.key === 'Escape') cancel()
          }}
          onBlur={commit}
        />
      ) : (
        <input
          autoFocus
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter') commit()
            if (event.key === 'Escape') cancel()
          }}
          onBlur={commit}
        />
      )}
      <span className="app-inline-hint">
        {hint || (multiline ? t('Ctrl+Enter 保存 · Esc 取消', 'Ctrl+Enter save · Esc cancel') : t('Enter 保存 · Esc 取消', 'Enter save · Esc cancel'))}
      </span>
    </div>
  )
}
