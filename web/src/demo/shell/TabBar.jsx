import { useMemo, useState } from 'react'
import Icon from '../Icon'
import { PAGE_META, WEB_SITES } from '../menu'
import { useDemo } from '../state'

function titleFor(tab, item, t) {
  if (!tab) return ''
  if (tab.kind === 'item') return item?.title || t('条目', 'Item')
  if (tab.kind === 'note') {
    if (tab.file && tab.file !== 'notes.md') return tab.file
    return `${t('笔记', 'Notes')} · ${item?.title || ''}`
  }
  if (tab.kind === 'pdf') return item?.files.find((file) => file.kind === 'pdf')?.name || 'paper.pdf'
  if (tab.kind === 'reading') return `${t('阅读模式', 'Reading mode')} · ${item?.title || ''}`
  if (tab.kind === 'template') return tab.name || t('模板', 'Template')
  if (tab.kind === 'image') return tab.file || t('图片', 'Image')
  if (tab.kind === 'web') return WEB_SITES[tab.site]?.title || 'Web'
  return t(PAGE_META[tab.kind]?.zh || tab.kind, PAGE_META[tab.kind]?.en || tab.kind)
}

export default function TabBar({ scale = 1 }) {
  const { state, dispatch, itemMap, t } = useDemo()
  const [menu, setMenu] = useState(null)
  const activeTab = state.tabs.find((tab) => tab.id === state.activeId)
  const reading = activeTab?.kind === 'reading'
  const tabs = state.tabs

  const rows = useMemo(
    () =>
      tabs.map((tab) => {
        const item = tab.key ? itemMap.get(tab.key) : null
        return { tab, title: titleFor(tab, item, t), icon: PAGE_META[tab.kind]?.icon || 'file-text' }
      }),
    [tabs, itemMap, t],
  )

  function openContext(event, tab) {
    event.preventDefault()
    const rect = event.currentTarget.closest('.app-tabbar')?.getBoundingClientRect()
    setMenu({
      id: tab.id,
      kind: tab.kind,
      x: (event.clientX - (rect?.left || 0)) / scale,
      y: (event.clientY - (rect?.top || 0)) / scale,
    })
  }

  return (
    <div className="app-tabbar">
      {!state.sidebarOpen && !reading && (
        <button type="button" className="app-edge-expand left" title={t('展开左侧边栏', 'Show left sidebar')} onClick={() => dispatch({ type: 'SET_SIDEBAR', value: true })}>
          <Icon name="chevron-right" size={10} />
        </button>
      )}
      <div className="app-tabs">
        {rows.map(({ tab, title, icon }) => (
          <div
            key={tab.id}
            className={`app-tab ${tab.id === state.activeId ? 'active' : ''}`}
            role="button"
            tabIndex={0}
            title={title}
            onClick={() => dispatch({ type: 'ACTIVATE_TAB', id: tab.id })}
            onAuxClick={(event) => {
              if (event.button === 1 && tab.kind !== 'start') dispatch({ type: 'CLOSE_TAB', id: tab.id })
            }}
            onContextMenu={(event) => openContext(event, tab)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault()
                dispatch({ type: 'ACTIVATE_TAB', id: tab.id })
              }
            }}
          >
            <Icon name={icon} size={10} />
            <span>{title}</span>
            {tab.kind !== 'start' && (
              <button
                type="button"
                className="app-tab-close"
                aria-label={t('关闭标签页', 'Close tab')}
                onClick={(event) => {
                  event.stopPropagation()
                  dispatch({ type: 'CLOSE_TAB', id: tab.id })
                }}
              >
                <Icon name="x" size={9} />
              </button>
            )}
          </div>
        ))}
      </div>
      {!state.agentOpen && !reading && (
        <button type="button" className="app-edge-expand right" title={t('展开右侧边栏', 'Show right sidebar')} onClick={() => dispatch({ type: 'SET_AGENT_OPEN', value: true })}>
          <Icon name="chevron-left" size={10} />
        </button>
      )}

      {menu && (
        <>
          <div className="app-tab-menu-backdrop" onClick={() => setMenu(null)} />
          <div className="app-tab-menu" style={{ left: menu.x, top: menu.y }}>
            {menu.kind !== 'start' && (
              <>
                <button type="button" onClick={() => { dispatch({ type: 'CLOSE_TAB', id: menu.id }); setMenu(null) }}>
                  {t('关闭标签页', 'Close tab')}
                </button>
                <button type="button" onClick={() => { dispatch({ type: 'CLOSE_OTHER_TABS', id: menu.id }); setMenu(null) }}>
                  {t('关闭其他标签页', 'Close other tabs')}
                </button>
              </>
            )}
            <button type="button" onClick={() => { dispatch({ type: 'OPEN_PAGE', kind: 'home' }); setMenu(null) }}>
              {t('打开主页', 'Open home')}
            </button>
          </div>
        </>
      )}
    </div>
  )
}
