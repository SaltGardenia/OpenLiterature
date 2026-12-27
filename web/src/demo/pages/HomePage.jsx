import { useState } from 'react'
import iconPng from '../../../../assets/branding/icon-256.png'
import Icon from '../Icon'
import { formatCount } from '../data'
import { useDemo } from '../state'

const MONO = {
  fontFamily: '"Lilex", ui-monospace, monospace',
}

const SECTION_LABEL = {
  color: 'var(--faint, #9b9ba5)',
  fontFamily: '"Lilex", ui-monospace, monospace',
  fontSize: 11.7,
  letterSpacing: '0.09em',
  textTransform: 'uppercase',
}

const HINT = {
  margin: 0,
  color: 'var(--faint, #9b9ba5)',
  fontSize: 12.4,
  lineHeight: 1.6,
}

function openNewItem(dispatch) {
  dispatch({ type: 'SET_SIDEBAR', value: true })
  setTimeout(() => window.dispatchEvent(new CustomEvent('openliterature-demo-new-item')), 60)
}

function openNewFolder(dispatch) {
  dispatch({ type: 'SET_SIDEBAR', value: true })
  setTimeout(() => window.dispatchEvent(new CustomEvent('openliterature-demo-new-folder')), 60)
}

export default function HomePage() {
  const { state, dispatch, stats, t } = useDemo()

  const actions = [
    {
      id: 'all',
      icon: 'library',
      title: t('打开全部文献', 'Open all items'),
      detail: t('浏览与筛选书库', 'Browse and filter the library'),
      onClick: () => dispatch({ type: 'OPEN_PAGE', kind: 'overview' }),
    },
    {
      id: 'new-item',
      icon: 'plus',
      title: t('新建条目', 'New entry'),
      detail: t('创建独立条目文件夹', 'Create an item folder'),
      onClick: () => {
        openNewItem(dispatch)
        dispatch({ type: 'NOTICE', text: t('在左侧边栏输入条目名称', 'Type the item title in the sidebar'), kind: 'info' })
      },
    },
    {
      id: 'new-folder',
      icon: 'folder-plus',
      title: t('新建文件夹', 'New folder'),
      detail: t('在当前目录下创建', 'Create in the selected folder'),
      onClick: () => {
        openNewFolder(dispatch)
        dispatch({ type: 'NOTICE', text: t('在左侧边栏输入文件夹名称', 'Type the folder name in the sidebar'), kind: 'info' })
      },
    },
    {
      id: 'data-folder',
      icon: 'folder-open',
      title: t('打开数据文件夹', 'Open data folder'),
      detail: t('在文件管理器中查看', 'Show in the file manager'),
      onClick: () =>
        dispatch({ type: 'NOTICE', text: t('演示：已在文件管理器中打开数据文件夹', 'Demo: opened the data folder in the file manager'), kind: 'info' }),
    },
  ]

  return (
    <div
      className="app-page app-home-page"
      style={{ height: '100%', minHeight: 0, overflowY: 'auto', padding: '54px 24px' }}
    >
      <div
        className="app-card app-home-card"
        style={{
          display: 'flex',
          flexDirection: 'column',
          gap: 16,
          width: '100%',
          maxWidth: 720,
          margin: '0 auto',
          border: 0,
          background: 'transparent',
        }}
      >
        <div className="app-home-head" style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
          <img src={iconPng} alt="" width="52" height="52" style={{ width: 52, height: 52, borderRadius: 12 }} />
          <div>
            <h2 style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 26.4, fontWeight: 600, lineHeight: 1.2 }}>
              OpenLiterature
            </h2>
            <p style={{ ...MONO, margin: '2px 0 0', color: 'var(--muted, #6e6e78)', fontSize: 13.7 }}>
              {t('本地优先的文献工作区', 'A local-first literature workspace')}
            </p>
          </div>
        </div>

        <div className="app-home-stats" style={{ display: 'flex', alignItems: 'baseline', gap: 18 }}>
          {[
            [stats.total, t('文献', 'ITEMS')],
            [stats.tags, t('标签', 'TAGS')],
            [stats.withPdf, t('含 PDF', 'PDFS')],
          ].map(([value, label]) => (
            <div key={label} style={{ display: 'flex', alignItems: 'baseline', gap: 7 }}>
              <b style={{ color: 'var(--text-strong, #141418)', fontSize: 24, fontWeight: 600 }}>{formatCount(value)}</b>
              <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>{label}</span>
            </div>
          ))}
        </div>

        <p style={{ ...MONO, margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 12.4 }}>{state.settings.libraryPath}</p>

        <div className="app-home-actions" style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
          {actions.map((action) => (
            <button
              key={action.id}
              type="button"
              className="app-home-action"
              onClick={action.onClick}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 8,
                width: 214,
                height: 58,
                padding: '0 12px',
                border: '1px solid var(--border, #d9d9e0)',
                borderRadius: 7,
                background: 'var(--panel, #fbfbfc)',
                textAlign: 'left',
                cursor: 'pointer',
              }}
            >
              <span
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  width: 28,
                  height: 28,
                  flex: '0 0 auto',
                  borderRadius: 6,
                  background: 'var(--panel-alt, #f0f0f3)',
                  color: 'var(--accent, #2f6fdd)',
                }}
              >
                <Icon name={action.icon} size={14} />
              </span>
              <span style={{ display: 'flex', flexDirection: 'column', gap: 2, minWidth: 0 }}>
                <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15, fontWeight: 600 }}>{action.title}</strong>
                <em style={{ color: 'var(--muted, #6e6e78)', fontSize: 12.4, fontStyle: 'normal' }}>{action.detail}</em>
              </span>
            </button>
          ))}
        </div>

        {state.items.length > 0 && (
          <div className="app-home-recent" style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
            <span style={{ ...SECTION_LABEL, marginBottom: 2 }}>{t('最近条目', 'RECENT ITEMS')}</span>
            {state.items.slice(0, 6).map((item) => (
              <button
                key={item.key}
                type="button"
                className="app-home-recent-row"
                onClick={() => dispatch({ type: 'OPEN_ITEM', key: item.key })}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                  height: 30,
                  padding: '0 8px',
                  border: 0,
                  borderRadius: 4,
                  background: 'transparent',
                  textAlign: 'left',
                  cursor: 'pointer',
                }}
              >
                <Icon name="file-text" size={12} />
                <span
                  style={{
                    flex: 1,
                    minWidth: 0,
                    overflow: 'hidden',
                    color: 'var(--text, #33333a)',
                    fontSize: 14.3,
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                  }}
                >
                  {item.title}
                </span>
                <em style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 11.1, fontStyle: 'normal' }}>{item.year || '—'}</em>
              </button>
            ))}
          </div>
        )}

        <p style={{ ...HINT, marginTop: 2 }}>
          {t(
            '所有文献、笔记与 PDF 都保存在本机；主页只显示最近打开的条目。',
            'Papers, notes and PDFs stay on this machine; the home page lists recent items.',
          )}
        </p>
      </div>
    </div>
  )
}

export function StartPage() {
  const { dispatch, t, libraryPath } = useDemo()
  const [path, setPath] = useState(libraryPath || '~/Documents/OpenLiteratureTest')
  const [error, setError] = useState('')

  function browse() {
    setPath(libraryPath || '~/Documents/OpenLiteratureTest')
    setError('')
    dispatch({ type: 'NOTICE', text: t('演示：已选择测试书库路径', 'Demo: selected the test library path'), kind: 'info' })
  }

  function confirm() {
    const value = path.trim()
    if (!value) {
      setError(t('请输入书库路径', 'Enter a library path'))
      return
    }
    if (!/^(~?\/|[A-Za-z]:[\\/])/.test(value)) {
      setError(t('请输入绝对路径，例如 ~/Documents/OpenLiterature', 'Enter an absolute path such as ~/Documents/OpenLiterature'))
      return
    }
    dispatch({ type: 'CLOSE_TAB', id: 'tab-start' })
    dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
    dispatch({ type: 'NOTICE', text: t(`已载入书库：${value}`, `Library loaded: ${value}`), kind: 'success' })
  }

  return (
    <div
      className="app-page app-start-page"
      style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', height: '100%', minHeight: 0, overflowY: 'auto', padding: '40px 24px' }}
    >
      <div
        className="app-card app-start-card"
        style={{
          width: '100%',
          maxWidth: 760,
          display: 'flex',
          flexDirection: 'column',
          gap: 16,
          padding: '24px 26px',
          border: '1px solid var(--border, #d9d9e0)',
          borderRadius: 12,
          background: 'var(--panel, #fbfbfc)',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
          <span
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              width: 40,
              height: 40,
              flex: '0 0 auto',
              borderRadius: 10,
              background: 'var(--accent, #2f6fdd)',
              color: '#fff',
            }}
          >
            <Icon name="book-open" size={22} />
          </span>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
              GETTING STARTED
            </span>
            <h1 style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 20, fontWeight: 600 }}>{t('开始', 'Start')}</h1>
            <p style={{ margin: 0, color: 'var(--muted, #6e6e78)', fontSize: 14.3 }}>
              {t('先选择书库的存储路径，确认后即可开始使用。', 'Choose where your library lives, then confirm to start.')}
            </p>
          </div>
        </div>

        <p style={{ margin: 0, color: 'var(--text, #33333a)', fontSize: 13.7, lineHeight: 1.7 }}>
          {t(
            '每篇文献对应一个独立文件夹，包含论文 PDF、Obsidian 风格的 notes.md 和 images/ 附件目录。书库数据库与全部资料都在你选择的路径下。',
            'Each paper gets its own folder with the PDF, an Obsidian-friendly notes.md and an images/ attachment directory. The index and all files stay under the path you choose.',
          )}
        </p>

        <div style={{ display: 'flex', alignItems: 'center', gap: 7 }}>
          <div style={{ flex: 1, display: 'flex', alignItems: 'center', gap: 7, height: 36, padding: '0 10px', border: `1px solid ${error ? 'var(--red, #c44545)' : 'var(--border, #d9d9e0)'}`, borderRadius: 6, background: 'var(--bg, #f5f5f8)' }}>
            <Icon name="folder" size={13} />
            <input
              className="app-field-input"
              value={path}
              onChange={(event) => {
                setPath(event.target.value)
                setError('')
              }}
              onKeyDown={(event) => {
                if (event.key === 'Enter') confirm()
              }}
              style={{ flex: 1, minWidth: 0, height: 30, padding: 0, border: 0, background: 'transparent', color: 'var(--text, #33333a)', fontFamily: '"Lilex", ui-monospace, monospace', fontSize: 13.7, outline: 'none' }}
              aria-label={t('书库路径', 'Library path')}
            />
          </div>
          <button type="button" className="app-btn" style={{ height: 36 }} onClick={browse}>
            <Icon name="folder-open" size={13} />
            {t('浏览…', 'Browse…')}
          </button>
        </div>

        {error && (
          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 7,
              padding: '7px 9px',
              border: '1px solid var(--red, #c44545)',
              borderRadius: 6,
              background: 'color-mix(in srgb, var(--red, #c44545) 7%, transparent)',
              color: 'var(--red, #c44545)',
              fontSize: 13,
            }}
          >
            <Icon name="info" size={12} />
            {error}
          </div>
        )}

        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <button type="button" className="app-btn primary" style={{ height: 36, padding: '0 18px' }} onClick={confirm}>
            <Icon name="check" size={12} />
            {t('使用这个文件夹', 'Use this folder')}
          </button>
          <span style={{ ...HINT, fontSize: 11.1 }}>
            {t('输入相对路径可查看错误提示；确认后会关闭开始页。', 'Relative paths show an error; confirming closes the start page.')}
          </span>
        </div>

        <div style={{ borderTop: '1px solid var(--border-soft, #e9e9ef)', paddingTop: 10 }}>
          <span style={{ ...SECTION_LABEL, display: 'block', marginBottom: 4 }}>{t('文件夹结构', 'FOLDER LAYOUT')}</span>
          <code style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.7, lineHeight: 1.8 }}>
            library.json · items/&lt;key&gt;/paper.pdf · notes.md · images/ · templates/ · prompts/
          </code>
        </div>

        <p style={{ ...HINT, margin: 0 }}>
          {t(
            '开始页只在首次启动时出现；书库路径之后可以在设置 → 书库中查看。',
            'The start page only appears on first launch; the library path is visible later in Settings → Library.',
          )}
        </p>
      </div>
    </div>
  )
}
