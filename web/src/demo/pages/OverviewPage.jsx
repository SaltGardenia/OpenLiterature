import { useMemo, useState } from 'react'
import Icon from '../Icon'
import { STATUS, STATUS_ORDER, creatorLine, formatCount, statusMeta, typeColor } from '../data'
import { useDemo } from '../state'

const COLUMNS = [
  { key: 'title', zh: '标题', en: 'Title', width: 270 },
  { key: 'status', zh: '状态', en: 'Status', width: 76 },
  { key: 'type', zh: '类型', en: 'Type', width: 78 },
  { key: 'year', zh: '年份', en: 'Year', width: 54 },
  { key: 'authors', zh: '作者', en: 'Authors', width: 170 },
  { key: 'source', zh: '来源', en: 'Source', width: 120 },
  { key: 'tags', zh: '标签', en: 'Tags', width: 170 },
  { key: 'added', zh: '添加时间', en: 'Added', width: 96 },
]

export default function OverviewPage() {
  const { state, dispatch, tagColors, t } = useDemo()
  const [columnsOpen, setColumnsOpen] = useState(false)
  const columns = COLUMNS.filter((column) => state.columns.includes(column.key))
  const grid = useMemo(
    () => ({
      gridTemplateColumns: columns.map((column) => `${column.width}px`).join(' '),
      width: `${columns.reduce((sum, column) => sum + column.width, 0)}px`,
    }),
    [columns],
  )

  const visible = useMemo(() => {
    const needle = state.query.trim().toLowerCase()
    let list = [...state.items]
    if (state.tagFilter) list = list.filter((item) => item.tags.includes(state.tagFilter))
    if (state.statusFilter !== 'all') list = list.filter((item) => item.status === state.statusFilter)
    if (needle) {
      list = list.filter((item) =>
        [
          item.title,
          item.key,
          item.year,
          item.publication,
          item.publisher,
          ...item.tags,
          ...item.creators.map((creator) => `${creator.first} ${creator.last}`),
        ]
          .join(' ')
          .toLowerCase()
          .includes(needle),
      )
    }
    if (state.sort === 'year') list.sort((a, b) => String(b.year).localeCompare(String(a.year)))
    else if (state.sort === 'title') list.sort((a, b) => a.title.localeCompare(b.title))
    else list.sort((a, b) => String(b.added).localeCompare(String(a.added)))
    return list
  }, [state.items, state.query, state.sort, state.tagFilter, state.statusFilter])

  const statusLabel =
    state.statusFilter === 'all' ? '' : t(STATUS[state.statusFilter].zh, STATUS[state.statusFilter].en)
  const sortLabel =
    state.sort === 'added' ? t('添加时间', 'Added') : state.sort === 'year' ? t('年份', 'Year') : t('标题', 'Title')

  return (
    <div className="app-library">
      <div className="app-library-head">
        <Icon name="search" size={12} className="app-accent-icon" />
        <span className="app-library-title">{t('总览', 'Overview')}</span>
        <span className="app-count-mono">
          {formatCount(visible.length)} SHOWN · {formatCount(state.items.length)} TOTAL
        </span>
        {state.query.trim() && (
          <button type="button" className="app-query-chip" onClick={() => dispatch({ type: 'SET_QUERY', value: '' })}>
            “{state.query.trim()}”
            <Icon name="x" size={8} />
          </button>
        )}
        {state.tagFilter && (
          <button type="button" className="app-query-chip" onClick={() => dispatch({ type: 'SET_TAG_FILTER', value: '' })}>
            <Icon name="tag" size={8} />
            {state.tagFilter}
            <Icon name="x" size={8} />
          </button>
        )}
        {statusLabel && (
          <button type="button" className="app-query-chip" onClick={() => dispatch({ type: 'SET_STATUS_FILTER', value: 'all' })}>
            {statusLabel}
            <Icon name="x" size={8} />
          </button>
        )}
        <div className="app-library-spacer" />
        <div className="app-columns-wrap">
          <button type="button" className="app-plain-button" onClick={() => setColumnsOpen((value) => !value)}>
            <Icon name="columns" size={11} />
            {t('列', 'Columns')}
          </button>
          {columnsOpen && (
            <div className="app-columns-menu">
              {COLUMNS.map((column) => (
                <label key={column.key}>
                  <input
                    type="checkbox"
                    checked={state.columns.includes(column.key)}
                    onChange={() => {
                      const next = state.columns.includes(column.key)
                        ? state.columns.filter((key) => key !== column.key)
                        : [...state.columns, column.key]
                      dispatch({ type: 'SET_COLUMNS', value: next })
                    }}
                  />
                  {t(column.zh, column.en)}
                </label>
              ))}
            </div>
          )}
        </div>
        <button
          type="button"
          className="app-plain-button"
          onClick={() =>
            dispatch({
              type: 'SET_SORT',
              value: state.sort === 'added' ? 'year' : state.sort === 'year' ? 'title' : 'added',
            })
          }
        >
          <Icon name={state.sort === 'added' ? 'arrow-down' : 'arrow-up'} size={11} />
          {t('排序', 'Sort')} · {sortLabel}
        </button>
      </div>

      <div className="app-table-scroll">
        <div className="app-table" style={grid}>
          <div className="app-table-head" style={grid}>
            {columns.map((column) => (
              <span key={column.key} className="app-table-head-cell">
                {t(column.zh, column.en)}
                {column.key === 'tags' && <Icon name="chevron-down" size={10} />}
              </span>
            ))}
          </div>

          {visible.length === 0 ? (
            <div className="app-library-empty">
              <Icon name="search" size={26} />
              <p>{t('没有匹配的文献', 'No matching items')}</p>
              <span>{t('试试更短的关键词、标签或作者名。', 'Try a shorter keyword, tag, or author name.')}</span>
              <button
                type="button"
                className="app-small-button"
                onClick={() => {
                  dispatch({ type: 'SET_QUERY', value: '' })
                  dispatch({ type: 'SET_TAG_FILTER', value: '' })
                  dispatch({ type: 'SET_STATUS_FILTER', value: 'all' })
                }}
              >
                {t('清除筛选', 'Clear filters')}
              </button>
            </div>
          ) : (
            visible.map((item) => {
              const meta = statusMeta(item.status)
              return (
                <div
                  key={item.key}
                  className={`app-table-row ${state.selectedId === item.key ? 'active' : ''}`}
                  style={grid}
                  role="button"
                  tabIndex={0}
                  onClick={() => dispatch({ type: 'OPEN_ITEM', key: item.key })}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter' || event.key === ' ') {
                      event.preventDefault()
                      dispatch({ type: 'OPEN_ITEM', key: item.key })
                    }
                  }}
                >
                  {state.columns.includes('title') && (
                    <span className="app-title-cell">
                      <i style={{ background: typeColor(item.type) }} />
                      <span>{item.title}</span>
                      {item.files.some((file) => file.kind === 'pdf') && <Icon name="paperclip" size={11} />}
                    </span>
                  )}
                  {state.columns.includes('status') && (
                    <span className="app-table-cell">
                      <button
                        type="button"
                        className="app-status-chip"
                        style={{ color: meta.color, borderColor: `${meta.color}55`, background: `${meta.color}14` }}
                        onClick={(event) => {
                          event.stopPropagation()
                          dispatch({
                            type: 'SET_STATUS_FILTER',
                            value: state.statusFilter === item.status ? 'all' : item.status,
                          })
                        }}
                      >
                        {t(meta.zh, meta.en)}
                      </button>
                    </span>
                  )}
                  {state.columns.includes('type') && (
                    <span className="app-table-cell app-type-cell">
                      <Icon name="file-text" size={11} />
                      {t(item.typeLabel, item.type === 'preprint' ? 'Preprint' : item.typeLabel)}
                    </span>
                  )}
                  {state.columns.includes('year') && (
                    <span className="app-table-cell app-mono-cell">{item.year || '—'}</span>
                  )}
                  {state.columns.includes('authors') && (
                    <span className="app-table-cell app-table-truncate">{creatorLine(item, state.language, 3)}</span>
                  )}
                  {state.columns.includes('source') && (
                    <span className="app-table-cell app-table-truncate">{item.publication || '—'}</span>
                  )}
                  {state.columns.includes('tags') && (
                    <span className="app-table-cell app-tag-cell">
                      {item.tags.map((tag) => {
                        const color = tagColors.get(tag) || '#2f6fdd'
                        return (
                          <button
                            type="button"
                            key={tag}
                            className="app-tag small"
                            style={{ color, background: `${color}14`, borderColor: `${color}44` }}
                            onClick={(event) => {
                              event.stopPropagation()
                              dispatch({ type: 'SET_TAG_FILTER', value: tag })
                            }}
                          >
                            {tag}
                          </button>
                        )
                      })}
                    </span>
                  )}
                  {state.columns.includes('added') && (
                    <span className="app-table-cell app-mono-cell app-table-truncate">{String(item.added).slice(0, 10)}</span>
                  )}
                </div>
              )
            })
          )}
        </div>
      </div>
    </div>
  )
}
