import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { TOP_MENUS } from '../menu'
import { notePlainText, tagCounts } from '../data'
import { useDemo } from '../state'

export default function TopBar({ onNotice }) {
  const { state, dispatch, t } = useDemo()
  const [menu, setMenu] = useState(null)
  const [anchor, setAnchor] = useState(0)
  const barRef = useRef(null)
  const searchRef = useRef(null)

  const tags = useMemo(() => tagCounts(state.items).slice(0, 18), [state.items])
  const query = state.query.trim()
  const results = useMemo(() => {
    if (!query) return null
    const needle = query.toLowerCase()
    const items = []
    const pdfs = []
    const notes = []
    const snippets = []
    for (const item of state.items) {
      const base = [item.title, item.key, item.year, item.publication, ...item.tags, ...item.creators.map((creator) => `${creator.first} ${creator.last}`)]
        .join(' ')
        .toLowerCase()
      if (base.includes(needle)) items.push(item)
      const pdf = item.files.find((file) => file.kind === 'pdf')
      if (pdf && pdf.name.toLowerCase().includes(needle)) pdfs.push({ item, file: pdf })
      if (item.note && 'notes.md'.includes(needle)) notes.push(item)
      const plain = notePlainText(item.note)
      const index = plain.toLowerCase().indexOf(needle)
      if (index >= 0) {
        snippets.push({
          item,
          text: `${index > 36 ? '…' : ''}${plain.slice(Math.max(0, index - 36), index + needle.length + 72)}…`,
        })
      }
    }
    return { items: items.slice(0, 6), pdfs: pdfs.slice(0, 4), notes: notes.slice(0, 4), snippets: snippets.slice(0, 5) }
  }, [query, state.items])

  useEffect(() => {
    function onKey(event) {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'f') {
        event.preventDefault()
        searchRef.current?.focus()
        dispatch({ type: 'SET_SEARCH_OPEN', value: true })
      }
      if (event.key === 'Escape') {
        setMenu(null)
        dispatch({ type: 'SET_SEARCH_OPEN', value: false })
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [dispatch])

  useEffect(() => {
    if (!menu) return
    function close(event) {
      if (!event.target.closest('.app-menubar')) setMenu(null)
    }
    window.addEventListener('mousedown', close)
    return () => window.removeEventListener('mousedown', close)
  }, [menu])

  function toggleMenu(event, menuDef) {
    event.stopPropagation()
    if (menu?.id === menuDef.id) {
      setMenu(null)
      return
    }
    const bar = barRef.current?.getBoundingClientRect()
    const rect = event.currentTarget.getBoundingClientRect()
    setAnchor(Math.max(4, rect.left - (bar?.left || 0)))
    setMenu(menuDef)
  }

  function runAction(action) {
    setMenu(null)
    const kind = action.kind
    if (kind === 'divider') return
    if (kind.startsWith('web:')) {
      dispatch({ type: 'OPEN_WEB', site: kind.slice(4) })
    } else if (kind === 'browser') {
      dispatch({ type: 'OPEN_WEB', site: 'coolpaper' })
    } else if (kind === 'openFile') {
      onNotice(t('演示：请直接在左侧书库中打开文件', 'Demo: open files directly from the library sidebar'))
    } else if (kind === 'onlineSources') {
      onNotice(t('演示：在线文献库编辑页未包含', 'Demo: the online library editor is not included'))
    } else if (kind === 'bookmarkImport') {
      onNotice(t('演示：浏览器书签已导入', 'Demo: browser bookmarks imported'))
    } else if (kind === 'bookmarkEdit') {
      onNotice(t('演示：书签管理器未包含', 'Demo: the bookmark manager is not included'))
    } else {
      dispatch({ type: 'OPEN_PAGE', kind })
    }
  }

  function openResult(kind, item) {
    dispatch({ type: 'SET_SEARCH_OPEN', value: false })
    dispatch({ type: 'SET_QUERY', value: '' })
    if (kind === 'item') dispatch({ type: 'OPEN_ITEM', key: item.key })
    if (kind === 'pdf') dispatch({ type: 'OPEN_PDF', key: item.key })
    if (kind === 'note') dispatch({ type: 'OPEN_NOTE', key: item.key })
  }

  const activeKind = state.tabs.find((tab) => tab.id === state.activeId)?.kind
  const resultCount =
    (results?.items.length || 0) +
    (results?.pdfs.length || 0) +
    (results?.notes.length || 0) +
    (results?.snippets.length || 0)

  return (
    <header className="app-topbar" ref={barRef}>
      <div className="app-traffic">
        <button type="button" className="app-traffic-dot close" title={t('关闭窗口', 'Close window')} onClick={() => onNotice(t('演示：窗口保持打开', 'Demo: the window stays open'))} />
        <button type="button" className="app-traffic-dot min" title={t('最小化', 'Minimize')} onClick={() => onNotice(t('演示：窗口保持打开', 'Demo: the window stays open'))} />
        <button type="button" className="app-traffic-dot max" title={t('最大化', 'Maximize')} onClick={() => onNotice(t('演示：窗口保持打开', 'Demo: the window stays open'))} />
      </div>

      <nav className="app-menubar" aria-label={t('主菜单', 'Main menu')}>
        <button
          type="button"
          className={`app-menubar-button ${activeKind === 'overview' && !menu ? 'active' : ''}`}
          onClick={() => {
            setMenu(null)
            dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
          }}
        >
          {t('总览', 'Overview')}
        </button>
        {TOP_MENUS.map((definition) => (
          <button
            key={definition.id}
            type="button"
            className={`app-menubar-button ${menu?.id === definition.id ? 'active' : ''}`}
            onClick={(event) => toggleMenu(event, definition)}
          >
            {t(definition.zh, definition.en)}
          </button>
        ))}
      </nav>

      <div className="app-drag-spacer" />

      <div className="app-search-wrap">
        <label className="app-search">
          <Icon name="search" size={13} />
          <input
            ref={searchRef}
            value={state.query}
            placeholder={t('搜索条目、PDF、笔记…', 'Search entries, PDFs, notes…')}
            aria-label={t('搜索条目、PDF、笔记', 'Search entries, PDFs, notes')}
            onFocus={() => dispatch({ type: 'SET_SEARCH_OPEN', value: true })}
            onChange={(event) => {
              dispatch({ type: 'SET_QUERY', value: event.target.value, open: true })
              if (event.target.value.trim() && !state.tabs.some((tab) => tab.kind === 'overview')) {
                dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
              }
            }}
          />
          <kbd>{navigator.platform.includes('Mac') ? '⌘ F' : 'Ctrl F'}</kbd>
        </label>
        {state.searchOpen && (
          <>
            <div className="app-search-backdrop" onClick={() => dispatch({ type: 'SET_SEARCH_OPEN', value: false })} />
            <div className="app-global-search">
              <div className="app-search-head">
                <Icon name="search" size={12} className="app-accent-icon" />
                <span>{query ? t(`搜索“${query}”`, `Search “${query}”`) : t('全局搜索', 'Search')}</span>
                <em>{query ? resultCount : tags.length}</em>
                <button type="button" className="app-icon-button" onClick={() => dispatch({ type: 'SET_SEARCH_OPEN', value: false })}>
                  <Icon name="x" size={10} />
                </button>
              </div>
              {!query ? (
                <div className="app-search-body">
                  <div className="app-search-section-label">{t('按标签筛选', 'Filter by tag')}</div>
                  <div className="app-search-tags">
                    {tags.map(([tag, count]) => (
                      <button
                        type="button"
                        key={tag}
                        className={`app-search-tag ${state.tagFilter === tag ? 'active' : ''}`}
                        onClick={() => {
                          dispatch({ type: 'SET_TAG_FILTER', value: tag })
                          dispatch({ type: 'SET_QUERY', value: '' })
                          dispatch({ type: 'SET_SEARCH_OPEN', value: false })
                          dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
                        }}
                      >
                        <Icon name="tag" size={10} />
                        <span>{tag}</span>
                        <em>{count}</em>
                      </button>
                    ))}
                  </div>
                  <div className="app-search-section-label">{t('最近条目', 'Recent items')}</div>
                  {state.items.slice(0, 6).map((item) => (
                    <button type="button" key={item.key} className="app-search-result" onClick={() => openResult('item', item)}>
                      <Icon name="book-open" size={11} />
                      <span>{item.title}</span>
                      <em>{item.year}</em>
                    </button>
                  ))}
                </div>
              ) : resultCount === 0 ? (
                <div className="app-search-empty">
                  <Icon name="search" size={22} />
                  <p>{t('没有匹配的结果', 'No matching results')}</p>
                  <span>{t('试试更短的关键词、作者名或标签。', 'Try a shorter keyword, author, or tag.')}</span>
                </div>
              ) : (
                <div className="app-search-body">
                  {results.items.length > 0 && (
                    <SearchGroup label={t('条目', 'Items')} count={results.items.length}>
                      {results.items.map((item) => (
                        <button type="button" key={item.key} className="app-search-result" onClick={() => openResult('item', item)}>
                          <i className="app-result-dot" style={{ background: item.tags.length ? '#2f6fdd' : '#9b9ba5' }} />
                          <span>{item.title}</span>
                          <em>{item.year}</em>
                        </button>
                      ))}
                    </SearchGroup>
                  )}
                  {results.pdfs.length > 0 && (
                    <SearchGroup label={t('PDF 文件名', 'PDF files')} count={results.pdfs.length}>
                      {results.pdfs.map(({ item, file }) => (
                        <button type="button" key={item.key} className="app-search-result" onClick={() => openResult('pdf', item)}>
                          <Icon name="file-text" size={11} className="app-red-icon" />
                          <span>{file.name}</span>
                          <em>{item.title}</em>
                        </button>
                      ))}
                    </SearchGroup>
                  )}
                  {results.notes.length > 0 && (
                    <SearchGroup label={t('Markdown 笔记文件名', 'Markdown files')} count={results.notes.length}>
                      {results.notes.map((item) => (
                        <button type="button" key={item.key} className="app-search-result" onClick={() => openResult('note', item)}>
                          <Icon name="file-text" size={11} className="app-accent-icon" />
                          <span>notes.md</span>
                          <em>{item.title}</em>
                        </button>
                      ))}
                    </SearchGroup>
                  )}
                  {results.snippets.length > 0 && (
                    <SearchGroup label={t('笔记正文', 'Note contents')} count={results.snippets.length}>
                      {results.snippets.map(({ item, text }) => (
                        <button type="button" key={item.key} className="app-search-result snippet" onClick={() => openResult('note', item)}>
                          <Icon name="file-text" size={11} />
                          <span>
                            <b>{item.title}</b>
                            <small>{text}</small>
                          </span>
                        </button>
                      ))}
                    </SearchGroup>
                  )}
                </div>
              )}
            </div>
          </>
        )}
      </div>

      {menu && (
        <div
          className={`app-top-menu app-top-menu-${menu.id}`}
          style={{ left: anchor }}
          onMouseDown={(event) => event.stopPropagation()}
        >
          {menu.actions.map((action, index) =>
            action.divider ? (
              <div key={`divider-${index}`} className="app-top-menu-divider" />
            ) : (
              <button
                type="button"
                key={`${action.kind}-${index}`}
                className="app-top-menu-item"
                onClick={() => runAction(action)}
              >
                {action.icon && <Icon name={action.icon} size={11} />}
                <span>{t(action.zh, action.en)}</span>
              </button>
            ),
          )}
        </div>
      )}
    </header>
  )
}

function SearchGroup({ label, count, children }) {
  return (
    <div className="app-search-group">
      <div className="app-search-section-label">
        {label}
        <em>{count}</em>
      </div>
      {children}
    </div>
  )
}
