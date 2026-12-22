import { useMemo, useState } from 'react'
import iconPng from '../../assets/branding/icon-256.png'
import AppIcon from './demoIcons'
import {
  METADATA_LABELS_EN,
  localizeTag,
  localizeType,
} from './demoTranslations'
import { useI18n } from './i18n.jsx'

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
    titleZh: '打开全部文献',
    titleEn: 'Open all literature',
    detailZh: '浏览与筛选书库',
    detailEn: 'Browse and filter the library',
  },
  {
    id: 'new-item',
    icon: 'plus',
    titleZh: '新建文献',
    titleEn: 'New item',
    detailZh: '创建独立条目文件夹',
    detailEn: 'Create a dedicated item folder',
  },
  {
    id: 'new-folder',
    icon: 'folder-plus',
    titleZh: '新建文件夹',
    titleEn: 'New folder',
    detailZh: '在当前目录下创建',
    detailEn: 'Create one in the current directory',
  },
  {
    id: 'new-file',
    icon: 'file-plus',
    titleZh: '新建文件',
    titleEn: 'New file',
    detailZh: '在当前目录下创建',
    detailEn: 'Create one in the current directory',
  },
  {
    id: 'open-folder',
    icon: 'folder-open',
    titleZh: '打开数据文件夹',
    titleEn: 'Open data folder',
    detailZh: '在文件资源管理器中查看',
    detailEn: 'Show in the file manager',
  },
]

const COLUMNS = [
  { key: 'title', labelZh: '标题', labelEn: 'Title', width: 292 },
  { key: 'type', labelZh: '类型', labelEn: 'Type', width: 80 },
  { key: 'year', labelZh: '年份', labelEn: 'Year', width: 50 },
  { key: 'source', labelZh: '来源', labelEn: 'Source', width: 140 },
  { key: 'tags', labelZh: '标签', labelEn: 'Tags', width: 140 },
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

function creatorLine(item, lang) {
  const names = item.creators.slice(0, AUTHOR_PREVIEW).map(creatorName).join(', ')
  if (item.creatorCount <= AUTHOR_PREVIEW) {
    return item.creators.map(creatorName).join(', ')
  }
  return lang === 'en'
    ? `${names} et al. (${item.creatorCount} authors)`
    : `${names} 等 ${item.creatorCount} 位作者`
}

function formatCount(value) {
  return new Intl.NumberFormat('en-US').format(value)
}

function shortDate(value) {
  return value ? String(value).slice(0, 16) : ''
}

export function Sidebar({ items, selectedId, onOpenItem, onToast }) {
  const { t } = useI18n()

  return (
    <aside className="app-sidebar">
      <div className="app-side-header">
        <span className="app-section-label">{t('文献库', 'Library')}</span>
        <div className="app-side-actions">
          <button type="button" className="app-icon-button" title={t('新建文献', 'New item')} onClick={() => onToast(t('演示：新建文献', 'Demo: new item'))}>
            <AppIcon name="plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title={t('新建文件夹', 'New folder')} onClick={() => onToast(t('演示：新建文件夹', 'Demo: new folder'))}>
            <AppIcon name="folder-plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title={t('新建文件', 'New file')} onClick={() => onToast(t('演示：新建文件', 'Demo: new file'))}>
            <AppIcon name="file-plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title={t('刷新书库', 'Refresh library')} onClick={() => onToast(t('演示：书库已刷新', 'Demo: library refreshed'))}>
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

      <button type="button" className="app-quick-add" onClick={() => onToast(t('演示：拖入 PDF 即可导入', 'Demo: drop a PDF to import'))}>
        <span className="app-quick-icon">
          <AppIcon name="download" size={15} />
        </span>
        <span className="app-quick-text">
          <strong>{t('快速添加 PDF', 'Quick add PDF')}</strong>
          <em>{t('点击选择，或把 PDF 拖到这里', 'Click or drop a PDF here')}</em>
        </span>
        <AppIcon name="plus" size={12} />
      </button>
    </aside>
  )
}

export function Home({ items, stats, libraryPath, onOpenLibrary, onOpenItem, onToast }) {
  const { t } = useI18n()

  function handleAction(action) {
    if (action.id === 'library') {
      onOpenLibrary()
      return
    }
    onToast(t(`演示：${action.titleZh}`, `Demo: ${action.titleEn}`))
  }

  return (
    <div className="app-home">
      <div className="app-home-card">
        <div className="app-home-head">
          <img src={iconPng} alt="" width="52" height="52" />
          <div>
            <h2>OpenLiterature</h2>
            <p>{t('本地优先的文献工作区', 'Local-first literature workspace')}</p>
          </div>
        </div>

        <div className="app-home-stats">
          <div>
            <b>{formatCount(stats.items)}</b>
            <span>{t('文献', 'Items')}</span>
          </div>
          <div>
            <b>{formatCount(stats.tags)}</b>
            <span>{t('标签', 'Tags')}</span>
          </div>
          <div>
            <b>{formatCount(stats.pdfs)}</b>
            <span>{t('含 PDF', 'With PDF')}</span>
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
                <strong>{t(action.titleZh, action.titleEn)}</strong>
                <em>{t(action.detailZh, action.detailEn)}</em>
              </span>
            </button>
          ))}
        </div>

        <div className="app-home-recent">
          <p className="app-section-label">{t('最近条目', 'Recent items')}</p>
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
  const { lang, t } = useI18n()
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

  const sortLabel =
    sort === 'added'
      ? t('添加时间', 'Added')
      : sort === 'year'
        ? t('年份', 'Year')
        : t('标题', 'Title')

  return (
    <div className="app-library">
      <div className="app-library-head">
        <AppIcon name="search" size={12} className="app-accent-icon" />
        <span className="app-library-title">{t('总览', 'Overview')}</span>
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
            {localizeTag(tagFilter, lang)}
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
            {t('列', 'Columns')}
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
                  {t(column.labelZh, column.labelEn)}
                </label>
              ))}
            </div>
          )}
        </div>
        <button type="button" className="app-plain-button" onClick={onSort}>
          <AppIcon name={sort === 'added' ? 'arrow-down' : 'arrow-up'} size={11} />
          {t('排序', 'Sort')} · {sortLabel}
        </button>
      </div>

      <div className="app-table-scroll">
        <div className="app-table" style={grid}>
          <div className="app-table-head" style={grid}>
            {columns.map((column) => (
              <span key={column.key} className="app-table-head-cell">
                {t(column.labelZh, column.labelEn)}
                {column.key === 'tags' && <AppIcon name="chevron-down" size={10} />}
              </span>
            ))}
          </div>

          {items.length === 0 ? (
            <div className="app-library-empty">
              <AppIcon name="search" size={26} />
              <p>
                {tagFilter && !query
                  ? t('没有符合标签筛选的文献', 'No items match this tag')
                  : t('没有匹配的文献', 'No matching items')}
              </p>
              <span>
                {tagFilter && !query
                  ? t('减少选中的标签，或清除标签筛选。', 'Remove a tag or clear the tag filter.')
                  : t('试试更短的关键词、标签或作者名。', 'Try a shorter keyword, tag, or author name.')}
              </span>
              <button
                type="button"
                className="app-small-button"
                onClick={tagFilter && !query ? onClearTag : onClearQuery}
              >
                {tagFilter && !query
                  ? t('清除标签筛选', 'Clear tag filter')
                  : t('清除搜索', 'Clear search')}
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
                    {localizeType(item.typeLabel, lang)}
                  </span>
                )}
                {visible.includes('year') && (
                  <span className="app-table-cell app-mono-cell">{item.year || '—'}</span>
                )}
                {visible.includes('source') && (
                  <span className="app-table-cell">{item.publication || '—'}</span>
                )}
                {visible.includes('tags') && (
                  <span className="app-table-cell">
                    {item.tags.map((tag) => localizeTag(tag, lang)).join(', ')}
                  </span>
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
  const { lang, t } = useI18n()
  const [authorsExpanded, setAuthorsExpanded] = useState(false)
  const authors = authorsExpanded
    ? item.creators.map(creatorName).join(', ')
    : creatorLine(item, lang)
  const metaLabel = (label) => t(label, METADATA_LABELS_EN[label] || label)
  const metadata = [
    [metaLabel('类型'), localizeType(item.typeLabel, lang)],
    [metaLabel('日期'), item.date || '—'],
    [metaLabel('卷'), item.volume || '—'],
    [metaLabel('期'), '—'],
    [metaLabel('页码'), item.pages || '—'],
    [metaLabel('来源'), item.publication || '—'],
    [metaLabel('出版社'), item.publisher || '—'],
    [metaLabel('语言'), '—'],
    ['DOI', item.doi || '—'],
    ['Paper URL', item.paperUrl || item.url || '—'],
    ['Code URL', item.codeUrl || '—'],
    ['Project URL', item.projectUrl || '—'],
    [metaLabel('标签'), item.tags.map((tag) => localizeTag(tag, lang)).join(', ') || '—'],
    ['ISSN', '—'],
    ['ISBN', '—'],
    [metaLabel('文献标识'), item.key],
    [metaLabel('文件夹'), `~/Documents/OpenLiterature/items/${item.key}`],
    [metaLabel('添加时间'), shortDate(item.added) || '—'],
    [metaLabel('修改时间'), shortDate(item.modified) || '—'],
  ]

  return (
    <div className="app-detail">
      <div className="app-detail-inner">
        <div className="app-detail-top">
          <i className="app-type-dot" style={{ background: typeColor(item.type) }} />
          <span className="app-detail-type">{localizeType(item.typeLabel, lang)}</span>
          <span className="app-detail-year">{item.year}</span>
          <div className="app-detail-spacer" />
          <div className="app-detail-actions">
            {item.paperUrl && (
              <button type="button" className="app-action-chip" onClick={() => onToast(t('演示：打开 Paper', 'Demo: open Paper'))}>
                Paper
              </button>
            )}
            {item.codeUrl && (
              <button type="button" className="app-action-chip" onClick={() => onToast(t('演示：打开 Code', 'Demo: open Code'))}>
                Code
              </button>
            )}
            {item.projectUrl && (
              <button type="button" className="app-action-chip" onClick={() => onToast(t('演示：打开 Project', 'Demo: open Project'))}>
                Project
              </button>
            )}
            <button type="button" className="app-action-chip selected" onClick={() => onToast(t('演示：打开笔记', 'Demo: open notes'))}>
              <AppIcon name="file-text" size={12} />
              {t('笔记', 'Notes')}
            </button>
            <button type="button" className="app-action-chip" onClick={() => onToast(t('演示：打开文件夹', 'Demo: open folder'))}>
              <AppIcon name="folder-open" size={12} />
              {t('文件夹', 'Folder')}
            </button>
            <button type="button" className="app-icon-button" title={t('复制引用', 'Copy citation')} onClick={() => onToast(t('演示：已复制引用', 'Demo: citation copied'))}>
              <AppIcon name="copy" size={13} />
            </button>
          </div>
        </div>

        <div className="app-detail-title">
          <h2>{item.title}</h2>
          <button type="button" className="app-edit-button" title={t('编辑标题', 'Edit title')} onClick={() => onToast(t('演示：编辑标题', 'Demo: edit title'))}>
            <AppIcon name="pencil" size={12} />
          </button>
        </div>

        <div className="app-detail-authors-row">
          <p>{authors}</p>
          <button type="button" className="app-edit-button" title={t('编辑作者', 'Edit authors')} onClick={() => onToast(t('演示：编辑作者', 'Demo: edit authors'))}>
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
            {authorsExpanded
              ? t('收起作者列表', 'Collapse authors')
              : t(`展开全部 ${item.creatorCount} 位作者`, `Show all ${item.creatorCount} authors`)}
          </button>
        )}

        <div className="app-detail-venue-row">
          <p>
            {item.publication || t('添加来源', 'Add source')} · {item.year}
          </p>
          <button type="button" className="app-edit-button" title={t('编辑来源', 'Edit source')} onClick={() => onToast(t('演示：编辑来源', 'Demo: edit source'))}>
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
                {localizeTag(tag, lang)}
              </button>
            )
          })}
        </div>

        <hr className="app-divider" />

        <div className="app-files-head">
          <span className="app-section-label">{t('文件夹内容', 'Folder contents')}</span>
          <span className="app-count-mono">{item.files.length}</span>
          <span className="app-detail-spacer" />
          <button type="button" className="app-small-button" onClick={() => onToast(t('演示：新建 Markdown', 'Demo: new Markdown'))}>
            <AppIcon name="file-plus" size={11} />
            {t('新建 Markdown', 'New Markdown')}
          </button>
          <button type="button" className="app-text-button" onClick={() => onToast(t('演示：在资源管理器中打开', 'Demo: open in file manager'))}>
            {t('在资源管理器中打开', 'Open in file manager')}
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
                onClick={() => onToast(t(`演示：打开 ${file}`, `Demo: open ${file}`))}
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
          <span className="app-section-label">{t('摘要', 'Abstract')}</span>
          <button type="button" className="app-edit-button" title={t('编辑摘要', 'Edit abstract')} onClick={() => onToast(t('演示：编辑摘要', 'Demo: edit abstract'))}>
            <AppIcon name="pencil" size={11} />
          </button>
        </div>
        <p className="app-abstract" onClick={() => onToast(t('演示：编辑摘要', 'Demo: edit abstract'))}>
          {item.abstract || t('暂无摘要，点击添加。', 'No abstract yet. Click to add one.')}
        </p>

        <hr className="app-divider" />

        <div className="app-files-head">
          <span className="app-section-label">{t('元数据', 'Metadata')}</span>
          <span className="app-detail-spacer" />
          <button
            type="button"
            className="app-small-button"
            onClick={() => {
              onToast(t('演示：正在抓取元数据', 'Demo: fetching metadata'))
              onAgent(t('补齐当前论文的元数据与链接', 'Fill in the current paper’s metadata and links'))
            }}
          >
            <AppIcon name="download" size={11} />
            {t('抓取元数据', 'Fetch metadata')}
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
                onClick={() => onToast(t(`演示：编辑「${label}」`, `Demo: edit ${label}`))}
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
