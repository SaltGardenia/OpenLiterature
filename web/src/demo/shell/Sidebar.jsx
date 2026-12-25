import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { uid } from '../data'
import { useDemo } from '../state'

export default function Sidebar({ scale = 1 }) {
  const { state, dispatch, t, libraryPath } = useDemo()
  const [expanded, setExpanded] = useState(new Set())
  const [creating, setCreating] = useState(null)
  const [draft, setDraft] = useState('')
  const [menu, setMenu] = useState(null)
  const sidebarRef = useRef(null)
  const sorted = useMemo(
    () => [...state.items].sort((a, b) => a.title.localeCompare(b.title)),
    [state.items],
  )

  useEffect(() => {
    function newItem() {
      setCreating('item')
      setDraft('')
    }
    function newFolder() {
      setCreating('folder')
      setDraft('')
    }
    window.addEventListener('openliterature-demo-new-item', newItem)
    window.addEventListener('openliterature-demo-new-folder', newFolder)
    return () => {
      window.removeEventListener('openliterature-demo-new-item', newItem)
      window.removeEventListener('openliterature-demo-new-folder', newFolder)
    }
  }, [])

  function toggleExpanded(key) {
    setExpanded((current) => {
      const next = new Set(current)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      return next
    })
  }

  function activeFor(key) {
    const tab = state.tabs.find((entry) => entry.id === state.activeId)
    return tab?.key === key
  }

  function startCreate(kind) {
    setCreating(kind)
    setDraft('')
  }

  function commitCreate() {
    const title = draft.trim()
    if (!title) {
      setCreating(null)
      return
    }
    if (creating === 'folder') {
      dispatch({ type: 'NOTICE', text: t(`已创建文件夹「${title}」`, `Folder “${title}” created`), kind: 'success' })
      setCreating(null)
      return
    }
    const key = `new-${uid('item')}`
    const defaultTemplate = state.templates.find(
      (template) => template.name === state.defaultTemplate && !template.deleted,
    )
    const fallbackNote = `# ${title}\n\n## 摘要\n\n- \n\n## 研究问题\n\n- \n\n## 方法\n\n- \n\n## 关键结论\n\n- \n\n## 我的思考\n\n- \n\n---\n\n#论文 #待读\n`
    const note = defaultTemplate?.content || fallbackNote
    const item = {
      key,
      id: Math.max(0, ...state.items.map((entry) => entry.id)) + 1,
      title,
      type: 'preprint',
      typeLabel: '预印本',
      date: '',
      year: '',
      publication: '',
      publisher: '',
      volume: '',
      issue: '',
      pages: '',
      doi: '',
      url: '',
      paperUrl: '',
      codeUrl: '',
      projectUrl: '',
      abstract: '',
      tags: [],
      creators: [],
      creatorCount: 0,
      status: 'unmarked',
      added: new Date().toISOString().slice(0, 19).replace('T', ' '),
      modified: new Date().toISOString().slice(0, 19).replace('T', ' '),
      note,
      noteSize: note.length,
      links: [],
      backlinks: [],
      files: [{ name: 'notes.md', kind: 'markdown', size: 0, preview: '' }],
      pageCount: 0,
      demoPages: 0,
      previewPages: [],
      annotations: [],
    }
    dispatch({ type: 'ADD_ITEM', item })
    dispatch({ type: 'OPEN_ITEM', key })
    setCreating(null)
    dispatch({ type: 'NOTICE', text: t(`已创建条目「${title}」`, `Item “${title}” created`), kind: 'success' })
  }

  function openContext(event, item) {
    event.preventDefault()
    event.stopPropagation()
    const rect = sidebarRef.current?.getBoundingClientRect()
    const win = sidebarRef.current?.closest('.app-window')?.getBoundingClientRect()
    const maxY = win && rect ? (win.bottom - rect.top) / scale - 92 : Number.POSITIVE_INFINITY
    setMenu({
      key: item.key,
      x: (event.clientX - (rect?.left || 0)) / scale,
      y: Math.max(4, Math.min((event.clientY - (rect?.top || 0)) / scale, maxY)),
    })
  }

  function fileIcon(file) {
    if (file.kind === 'pdf') return 'file-text'
    if (file.kind === 'image') return 'file'
    return 'file-text'
  }

  return (
    <aside className="app-sidebar" ref={sidebarRef}>
      <div className="app-side-header">
        <div className="app-side-heading">
          <button
            type="button"
            className="app-icon-button"
            title={t('折叠左侧边栏', 'Collapse left sidebar')}
            onClick={() => dispatch({ type: 'SET_SIDEBAR', value: false })}
          >
            <Icon name="chevron-left" size={11} />
          </button>
          <span className="app-section-label">{t('本地文献库', 'LOCAL LIBRARY')}</span>
        </div>
        <div className="app-side-actions">
          <button type="button" className="app-icon-button" title={t('新建条目', 'New item')} onClick={() => startCreate('item')}>
            <Icon name="plus" size={12} />
          </button>
          <button type="button" className="app-icon-button" title={t('新建文件夹', 'New folder')} onClick={() => startCreate('folder')}>
            <Icon name="folder-plus" size={12} />
          </button>
          <button
            type="button"
            className="app-icon-button"
            title={t('同步书库', 'Sync library')}
            onClick={() => {
              dispatch({ type: 'OPEN_PAGE', kind: 'settings' })
              dispatch({ type: 'SET_SETTINGS_SECTION', section: 'sync' })
            }}
          >
            <Icon name="refresh" size={12} />
          </button>
        </div>
      </div>

      <div className="app-side-path" title={libraryPath}>
        <Icon name="library" size={10} />
        <span>{libraryPath}</span>
      </div>

      <div className="app-side-tree">
        {creating && (
          <div className="app-side-create">
            <Icon name={creating === 'folder' ? 'folder' : 'plus'} size={11} />
            <input
              autoFocus
              value={draft}
              placeholder={creating === 'folder' ? t('文件夹名称', 'Folder name') : t('条目名称', 'Item title')}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') commitCreate()
                if (event.key === 'Escape') setCreating(null)
              }}
              onBlur={commitCreate}
            />
          </div>
        )}
        {sorted.map((item) => {
          const isOpen = expanded.has(item.key)
          const hasChildren = item.files.length > 0
          return (
            <div key={item.key} className="app-side-item">
              <div
                className={`app-side-row ${activeFor(item.key) ? 'active' : ''}`}
                role="button"
                tabIndex={0}
                title={item.title}
                onClick={() => dispatch({ type: 'OPEN_ITEM', key: item.key })}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' || event.key === ' ') {
                    event.preventDefault()
                    dispatch({ type: 'OPEN_ITEM', key: item.key })
                  }
                }}
                onContextMenu={(event) => openContext(event, item)}
              >
                <button
                  type="button"
                  className={`app-tree-chevron ${hasChildren ? '' : 'empty'}`}
                  onClick={(event) => {
                    event.stopPropagation()
                    if (hasChildren) toggleExpanded(item.key)
                  }}
                  tabIndex={-1}
                >
                  <Icon name={isOpen ? 'chevron-down' : 'chevron-right'} size={9} />
                </button>
                <Icon name="book-open" size={12} />
                <span>{item.title}</span>
                {item.status === 'important' && <i className="app-side-dot red" />}
                {item.status === 'reading' && <i className="app-side-dot accent" />}
              </div>
              {isOpen && hasChildren && (
                <div className="app-side-children">
                  {item.files.map((file) => (
                    <button
                      type="button"
                      key={file.name}
                      className="app-side-child"
                      onClick={() => {
                        if (file.kind === 'pdf') dispatch({ type: 'OPEN_PDF', key: item.key })
                        else if (file.kind === 'image') dispatch({ type: 'OPEN_IMAGE', key: item.key, file: file.name })
                        else dispatch({ type: 'OPEN_NOTE', key: item.key, file: file.name })
                      }}
                    >
                      <Icon name={fileIcon(file)} size={10} />
                      <span>{file.name}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          )
        })}
      </div>

      <div className="app-side-footer">
        <button
          type="button"
          className={`app-trash-button ${state.tabs.find((tab) => tab.id === state.activeId)?.kind === 'trash' ? 'active' : ''}`}
          onClick={() => dispatch({ type: 'OPEN_PAGE', kind: 'trash' })}
          title={t('回收站 · 删除内容保留 7 天', 'Trash · deleted content is kept for 7 days')}
        >
          <Icon name="trash" size={13} />
          <span>{t('回收站', 'Trash')}</span>
          {state.trash.length > 0 && <em>{state.trash.length}</em>}
        </button>
      </div>

      {menu && (
        <>
          <div className="app-side-menu-backdrop" onClick={() => setMenu(null)} />
          <div className="app-side-menu" style={{ left: menu.x, top: menu.y }}>
            <button
              type="button"
              onClick={() => {
                dispatch({ type: 'OPEN_ITEM', key: menu.key })
                setMenu(null)
              }}
            >
              <Icon name="book-open" size={11} />
              {t('打开条目', 'Open item')}
            </button>
            <button
              type="button"
              onClick={() => {
                dispatch({ type: 'OPEN_NOTE', key: menu.key })
                setMenu(null)
              }}
            >
              <Icon name="file-text" size={11} />
              {t('打开笔记', 'Open notes')}
            </button>
            <button
              type="button"
              onClick={() => {
                const item = state.items.find((entry) => entry.key === menu.key)
                dispatch({
                  type: 'SET_CONFIRM_DELETE',
                  value: {
                    type: 'item',
                    name: item?.title || '',
                    path: `items/${menu.key}`,
                    item,
                    itemKey: menu.key,
                  },
                })
                setMenu(null)
              }}
              className="danger"
            >
              <Icon name="trash" size={11} />
              {t('移入回收站', 'Move to Trash')}
            </button>
          </div>
        </>
      )}
    </aside>
  )
}
