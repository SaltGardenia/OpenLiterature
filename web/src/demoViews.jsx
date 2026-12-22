import { useMemo, useState } from 'react'
import iconPng from '../../assets/branding/icon-256.png'
import AppIcon from './demoIcons'

const TYPE_COLORS = {
  journalArticle: '#2f6fdd',
  conferencePaper: '#7c4dbb',
  book: '#a85c1f',
  bookSection: '#a85c1f',
  thesis: '#35894a',
  report: '#9a7417',
  preprint: '#1f7f8c',
  webpage: '#c44545',
  blogPost: '#c44545',
  note: '#6e6e78',
}

const TAG_PALETTE = [
  '#2f6fdd',
  '#35894a',
  '#a85c1f',
  '#7c4dbb',
  '#1f7f8c',
  '#c44545',
  '#9a7417',
  '#b0518a',
  '#4c7a34',
  '#3b6e9e',
  '#8a5a2b',
  '#6a5acd',
  '#2f8f6f',
  '#ad4f4f',
  '#7f7f2f',
  '#8e5b9e',
]

const AUTHOR_PREVIEW = 6

const HOME_ACTIONS = [
  {
    id: 'library',
    icon: 'library',
    title: '打开全部文献',
    detail: '浏览与筛选书库',
  },
  {
    id: 'new-item',
    icon: 'plus',
    title: '新建文献',
    detail: '创建独立条目文件夹',
  },
  {
    id: 'new-folder',
    icon: 'folder-plus',
    title: '新建文件夹',
    detail: '在当前目录下创建',
  },
  {
    id: 'new-file',
    icon: 'file-plus',
    title: '新建文件',
    detail: '在当前目录下创建',
  },
  {
    id: 'open-folder',
    icon: 'folder-open',
    title: '打开数据文件夹',
    detail: '在文件资源管理器中查看',
  },
]

const COLUMNS = [
  { key: 'title', label: '标题', width: 292 },
  { key: 'type', label: '类型', width: 80 },
  { key: 'year', label: '年份', width: 50 },
  { key: 'source', label: '来源', width: 140 },
  { key: 'tags', label: '标签', width: 140 },
]

export function typeColor(type) {
  return TYPE_COLORS[type] || '#9b9ba5'
}

export function buildTagColors(items) {
  const names = [...new Set(items.flatMap((item) => item.tags))].sort()
  return new Map(names.map((name, index) => [name, TAG_PALETTE[index % TAG_PALETTE.length]]))
}

function creatorName(creator) {
  return [creator.first, creator.last].filter(Boolean).join(' ')
}

function creatorLine(item) {
  const names = item.creators.slice(0, AUTHOR_PREVIEW).map(creatorName).join(', ')
  return item.creatorCount > AUTHOR_PREVIEW
    ? `${names} 等 ${item.creatorCount} 位作者`
    : item.creators.map(creatorName).join(', ')
}

function formatCount(value) {
  return new Intl.NumberFormat('en-US').format(value)
}

function shortDate(value) {
  return value ? String(value).slice(0, 16) : ''
}

export function Sidebar({ items, selectedId, onOpenItem, onToast }) {
  return (
    <aside className="app-sidebar">
      <div className="app-side-header">
        <span className="app-section-label">文献库</span>
        <div className="app-side-actions">
          <button type="button" className="app-icon-button" title="新建文献" onClick={() => onToast('演示：新建文献')}>
            <AppIcon name="plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title="新建文件夹" onClick={() => onToast('演示：新建文件夹')}>
            <AppIcon name="folder-plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title="新建文件" onClick={() => onToast('演示：新建文件')}>
            <AppIcon name="file-plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title="刷新书库" onClick={() => onToast('演示：书库已刷新')}>
            <AppIcon name="refresh" size={12} />
          </button>
        </div>
      </div>

      <div className="app-side-tree">
        {items.map((item) => (
          <button
            type="button"
            key={item.key}
            className={`app-side-row ${selectedId === item.id ? 'active' : ''}`}
            title={item.title}
            onClick={() => onOpenItem(item)}
          >
            <AppIcon name="file-text" size={12} />
            <span>{item.title}</span>
          </button>
        ))}
      </div>

      <button type="button" className="app-quick-add" onClick={() => onToast('演示：拖入 PDF 即可导入')}>
        <span className="app-quick-icon">
          <AppIcon name="download" size={15} />
        </span>
        <span className="app-quick-text">
          <strong>快速添加 PDF</strong>
          <em>点击选择，或把 PDF 拖到这里</em>
        </span>
        <AppIcon name="plus" size={12} />
      </button>
    </aside>
  )
}

export function Home({ items, stats, libraryPath, onOpenLibrary, onOpenItem, onToast }) {
  function handleAction(action) {
    if (action.id === 'library') {
      onOpenLibrary()
      return
    }
    onToast(`演示：${action.title}`)
  }

  return (
    <div className="app-home">
      <div className="app-home-card">
        <div className="app-home-head">
          <img src={iconPng} alt="" width="52" height="52" />
          <div>
            <h2>OpenLiterature</h2>
            <p>本地优先的文献工作区</p>
          </div>
        </div>

        <div className="app-home-stats">
          <div>
            <b>{formatCount(stats.items)}</b>
            <span>文献</span>
          </div>
          <div>
            <b>{formatCount(stats.tags)}</b>
            <span>标签</span>
          </div>
          <div>
            <b>{formatCount(stats.pdfs)}</b>
            <span>含 PDF</span>
          </div>
        </div>

        <p className="app-home-path">{libraryPath}</p>

        <div className="app-home-actions">
          {HOME_ACTIONS.map((action) => (
            <button
              type="button"
              className="app-home-action"
              key={action.id}
              onClick={() => handleAction(action)}
            >
              <span className="app-home-action-icon">
                <AppIcon name={action.icon} size={14} />
              </span>
              <span>
                <strong>{action.title}</strong>
                <em>{action.detail}</em>
              </span>
            </button>
          ))}
        </div>

        <div className="app-home-recent">
          <p className="app-section-label">最近条目</p>
          {items.slice(0, 6).map((item) => (
            <button
              type="button"
              className="app-home-recent-row"
              key={item.key}
              onClick={() => onOpenItem(item)}
            >
              <AppIcon name="file-text" size={12} />
              <span>{item.title}</span>
              <em>{item.year}</em>
            </button>
          ))}
        </div>
      </div>
    </div>
  )
}

export function Overview({
  items,
  total,
  selectedId,
  query,
  tagFilter,
  onOpenItem,
  onClearQuery,
  onClearTag,
  sort,
  onSort,
  onToast,
}) {
  const [visible, setVisible] = useState(COLUMNS.map((column) => column.key))
  const [columnsOpen, setColumnsOpen] = useState(false)
  const columns = COLUMNS.filter((column) => visible.includes(column.key))
  const grid = useMemo(
    () => ({
      gridTemplateColumns: columns.map((column) => `${column.width}px`).join(' '),
      width: `${columns.reduce((sum, column) => sum + column.width, 0)}px`,
    }),
    [columns],
  )

  const sortLabel = sort === 'added' ? '添加时间' : sort === 'year' ? '年份' : '标题'

  return (
    <div className="app-library">
      <div className="app-library-head">
        <AppIcon name="search" size={12} className="app-accent-icon" />
        <span className="app-library-title">总览</span>
        <span className="app-count-mono">
          {formatCount(items.length)} SHOWN · {formatCount(total)} TOTAL
        </span>
        {query && (
          <button type="button" className="app-query-chip" onClick={onClearQuery}>
            "{query}"
            <AppIcon name="x" size={8} />
          </button>
        )}
        {tagFilter && (
          <button type="button" className="app-query-chip" onClick={onClearTag}>
            {tagFilter}
            <AppIcon name="x" size={8} />
          </button>
        )}
        <div className="app-library-spacer" />
        <div className="app-columns-wrap">
          <button
            type="button"
            className="app-plain-button"
            onClick={() => setColumnsOpen((value) => !value)}
          >
            <AppIcon name="columns" size={11} />
            列
          </button>
          {columnsOpen && (
            <div className="app-columns-menu">
              {COLUMNS.map((column) => (
                <label key={column.key}>
                  <input
                    type="checkbox"
                    checked={visible.includes(column.key)}
                    onChange={() => {
                      setVisible((current) =>
                        current.includes(column.key)
                          ? current.filter((key) => key !== column.key)
                          : [...current, column.key],
                      )
                    }}
                  />
                  {column.label}
                </label>
              ))}
            </div>
          )}
        </div>
        <button type="button" className="app-plain-button" onClick={onSort}>
          <AppIcon name={sort === 'added' ? 'arrow-down' : 'arrow-up'} size={11} />
          排序 · {sortLabel}
        </button>
      </div>

      <div className="app-table-scroll">
        <div className="app-table" style={grid}>
          <div className="app-table-head" style={grid}>
            {columns.map((column) => (
              <span key={column.key} className="app-table-head-cell">
                {column.label}
                {column.key === 'tags' && <AppIcon name="chevron-down" size={10} />}
              </span>
            ))}
          </div>

          {items.length === 0 ? (
            <div className="app-library-empty">
              <AppIcon name="search" size={26} />
              <p>{tagFilter && !query ? '没有符合标签筛选的文献' : '没有匹配的文献'}</p>
              <span>
                {tagFilter && !query
                  ? '减少选中的标签，或清除标签筛选。'
                  : '试试更短的关键词、标签或作者名。'}
              </span>
              <button
                type="button"
                className="app-small-button"
                onClick={tagFilter && !query ? onClearTag : onClearQuery}
              >
                {tagFilter && !query ? '清除标签筛选' : '清除搜索'}
              </button>
            </div>
          ) : (
            items.map((item) => (
              <div
                key={item.key}
                className={`app-table-row ${selectedId === item.id ? 'active' : ''}`}
                style={grid}
                role="button"
                tabIndex={0}
                onClick={() => onOpenItem(item)}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' || event.key === ' ') {
                    event.preventDefault()
                    onOpenItem(item)
                  }
                }}
              >
                {visible.includes('title') && (
                  <span className="app-title-cell">
                    <i style={{ background: typeColor(item.type) }} />
                    <span>{item.title}</span>
                    {item.files.includes('paper.pdf') && <AppIcon name="paperclip" size={11} />}
                  </span>
                )}
                {visible.includes('type') && (
                  <span className="app-table-cell app-type-cell">
                    <AppIcon name="file-text" size={11} />
                    {item.typeLabel}
                  </span>
                )}
                {visible.includes('year') && (
                  <span className="app-table-cell app-mono-cell">{item.year || '—'}</span>
                )}
                {visible.includes('source') && (
                  <span className="app-table-cell">{item.publication || '—'}</span>
                )}
                {visible.includes('tags') && (
                  <span className="app-table-cell">{item.tags.join(', ')}</span>
                )}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  )
}

export function Detail({ item, tagColors, onTag, onAgent, onToast }) {
  const [authorsExpanded, setAuthorsExpanded] = useState(false)
  const authors = authorsExpanded
    ? item.creators.map(creatorName).join(', ')
    : creatorLine(item)
  const metadata = [
    ['类型', item.typeLabel],
    ['日期', item.date || '—'],
    ['卷', item.volume || '—'],
    ['期', '—'],
    ['页码', item.pages || '—'],
    ['来源', item.publication || '—'],
    ['出版社', item.publisher || '—'],
    ['语言', '—'],
    ['DOI', item.doi || '—'],
    ['Paper URL', item.paperUrl || item.url || '—'],
    ['Code URL', item.codeUrl || '—'],
    ['Project URL', item.projectUrl || '—'],
    ['标签', item.tags.join(', ') || '—'],
    ['ISSN', '—'],
    ['ISBN', '—'],
    ['文献标识', item.key],
    ['文件夹', `~/Documents/OpenLiterature/items/${item.key}`],
    ['添加时间', shortDate(item.added) || '—'],
    ['修改时间', shortDate(item.modified) || '—'],
  ]

  return (
    <div className="app-detail">
      <div className="app-detail-inner">
        <div className="app-detail-top">
          <i className="app-type-dot" style={{ background: typeColor(item.type) }} />
          <span className="app-detail-type">{item.typeLabel}</span>
          <span className="app-detail-year">{item.year}</span>
          <div className="app-detail-spacer" />
          <div className="app-detail-actions">
            {item.paperUrl && (
              <button type="button" className="app-action-chip" onClick={() => onToast('演示：打开 Paper')}>
                Paper
              </button>
            )}
            {item.codeUrl && (
              <button type="button" className="app-action-chip" onClick={() => onToast('演示：打开 Code')}>
                Code
              </button>
            )}
            {item.projectUrl && (
              <button type="button" className="app-action-chip" onClick={() => onToast('演示：打开 Project')}>
                Project
              </button>
            )}
            <button type="button" className="app-action-chip selected" onClick={() => onToast('演示：打开笔记')}>
              <AppIcon name="file-text" size={12} />
              笔记
            </button>
            <button type="button" className="app-action-chip" onClick={() => onToast('演示：打开文件夹')}>
              <AppIcon name="folder-open" size={12} />
              文件夹
            </button>
            <button type="button" className="app-icon-button" title="复制引用" onClick={() => onToast('演示：已复制引用')}>
              <AppIcon name="copy" size={13} />
            </button>
          </div>
        </div>

        <div className="app-detail-title">
          <h2>{item.title}</h2>
          <button type="button" className="app-edit-button" title="编辑标题" onClick={() => onToast('演示：编辑标题')}>
            <AppIcon name="pencil" size={12} />
          </button>
        </div>

        <div className="app-detail-authors-row">
          <p>{authors}</p>
          <button type="button" className="app-edit-button" title="编辑作者" onClick={() => onToast('演示：编辑作者')}>
            <AppIcon name="pencil" size={11} />
          </button>
        </div>

        {item.creatorCount > AUTHOR_PREVIEW && (
          <button
            type="button"
            className="app-expand-authors"
            onClick={() => setAuthorsExpanded((value) => !value)}
          >
            <AppIcon name={authorsExpanded ? 'chevron-down' : 'chevron-right'} size={9} />
            {authorsExpanded ? '收起作者列表' : `展开全部 ${item.creatorCount} 位作者`}
          </button>
        )}

        <div className="app-detail-venue-row">
          <p>
            {item.publication || '添加来源'} · {item.year}
          </p>
          <button type="button" className="app-edit-button" title="编辑来源" onClick={() => onToast('演示：编辑来源')}>
            <AppIcon name="pencil" size={11} />
          </button>
        </div>

        <div className="app-detail-tags">
          {item.tags.map((tag) => {
            const color = tagColors.get(tag) || TAG_PALETTE[0]
            return (
              <button
                type="button"
                className="app-tag"
                key={tag}
                style={{
                  color,
                  background: `${color}18`,
                  borderColor: `${color}55`,
                }}
                onClick={() => onTag(tag)}
              >
                {tag}
              </button>
            )
          })}
        </div>

        <hr className="app-divider" />

        <div className="app-files-head">
          <span className="app-section-label">文件夹内容</span>
          <span className="app-count-mono">{item.files.length}</span>
          <span className="app-detail-spacer" />
          <button type="button" className="app-small-button" onClick={() => onToast('演示：新建 Markdown')}>
            <AppIcon name="file-plus" size={11} />
            新建 Markdown
          </button>
          <button type="button" className="app-text-button" onClick={() => onToast('演示：在资源管理器中打开')}>
            在资源管理器中打开
          </button>
        </div>

        <div className="app-files">
          {item.files.map((file) => {
            const pdf = file.endsWith('.pdf')
            return (
              <button
                type="button"
                className="app-file-row"
                key={file}
                onClick={() => onToast(`演示：打开 ${file}`)}
              >
                <AppIcon name="file-text" size={13} className={pdf ? 'app-red-icon' : 'app-accent-icon'} />
                <span>{file}</span>
                <em>{pdf ? 'PDF' : 'MARKDOWN'}</em>
                <AppIcon name="trash" size={11} />
              </button>
            )
          })}
        </div>

        <hr className="app-divider" />

        <div className="app-section-row">
          <span className="app-section-label">摘要</span>
          <button type="button" className="app-edit-button" title="编辑摘要" onClick={() => onToast('演示：编辑摘要')}>
            <AppIcon name="pencil" size={11} />
          </button>
        </div>
        <p className="app-abstract" onClick={() => onToast('演示：编辑摘要')}>
          {item.abstract || '暂无摘要，点击添加。'}
        </p>

        <hr className="app-divider" />

        <div className="app-files-head">
          <span className="app-section-label">元数据</span>
          <span className="app-detail-spacer" />
          <button
            type="button"
            className="app-small-button"
            onClick={() => {
              onToast('演示：正在抓取元数据')
              onAgent('补齐当前论文的元数据与链接')
            }}
          >
            <AppIcon name="download" size={11} />
            抓取元数据
          </button>
        </div>

        <div className="app-metadata">
          {metadata.map(([label, value]) => {
            const empty = !value || value === '—'
            return (
              <button
                type="button"
                className="app-meta-row"
                key={label}
                onClick={() => onToast(`演示：编辑「${label}」`)}
              >
                <span className="app-meta-label">{label}</span>
                <span className={`app-meta-value ${empty ? 'empty' : ''}`}>{value}</span>
                <AppIcon name="pencil" size={9} />
              </button>
            )
          })}
        </div>
      </div>
    </div>
  )
}
