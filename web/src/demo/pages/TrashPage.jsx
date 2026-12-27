import { useState } from 'react'
import Icon from '../Icon'
import { formatBytes, formatStamp, relativeTime } from '../data'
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

const CARD = {
  border: '1px solid var(--border, #d9d9e0)',
  borderRadius: 10,
  background: 'var(--panel, #fbfbfc)',
  padding: '12px 14px',
}

const HINT = {
  margin: 0,
  color: 'var(--faint, #9b9ba5)',
  fontSize: 12.4,
  lineHeight: 1.6,
}

const DAY = 86_400_000

function typeMeta(type, t) {
  if (type === 'item') return { icon: 'book-open', color: 'var(--accent, #2f6fdd)', label: t('条目', 'Entry') }
  if (type === 'folder') return { icon: 'folder', color: 'var(--orange, #a85c1f)', label: t('文件夹', 'Folder') }
  return { icon: 'file-text', color: 'var(--muted, #6e6e78)', label: t('文件', 'File') }
}

function remaining(entry) {
  const left = Number(entry.expiresAt || 0) - Date.now()
  const days = Math.max(0, Math.ceil(left / DAY))
  return {
    left,
    days,
    label: left <= 0 ? '即将永久删除' : `${days} 天后自动删除`,
    ratio: Math.max(0, Math.min(1, left / (Number(entry.expiresAt) - Number(entry.deletedAt) || 7 * DAY))),
    urgent: left <= DAY,
  }
}

export default function TrashPage() {
  const { state, dispatch, t } = useDemo()
  const [confirmId, setConfirmId] = useState(null)
  const [confirmEmpty, setConfirmEmpty] = useState(false)
  const entries = state.trash
  const countLabel = entries.length
    ? `${entries.length} ${t('项', entries.length === 1 ? 'ITEM' : 'ITEMS')}`
    : t('空', 'EMPTY')

  return (
    <div className="app-page app-trash-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div className="app-page-head" style={{ display: 'flex', alignItems: 'flex-end', gap: 16, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            RECOVERY
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 24, lineHeight: 1.2, fontWeight: 600 }}>
            {t('回收站', 'Trash')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 660, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '删除的条目、文件夹和文件会在这里保留 7 天，到期后自动永久删除。',
              'Deleted entries, folders and files stay here for 7 days, then are permanently deleted.',
            )}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8 }}>
          <span className="app-pill" style={{ color: entries.length ? 'var(--orange, #a85c1f)' : 'var(--faint, #9b9ba5)' }}>
            <Icon name="trash" size={10} />
            {countLabel}
          </span>
          {entries.length > 0 && !confirmEmpty && (
            <button type="button" className="app-btn" onClick={() => setConfirmEmpty(true)}>
              <Icon name="trash" size={11} />
              {t('清空回收站', 'Empty Trash')}
            </button>
          )}
          {confirmEmpty && (
            <>
              <span style={{ color: 'var(--red, #c44545)', fontSize: 12.4 }}>{t('确定清空？', 'Clear all?')}</span>
              <button type="button" className="app-btn" style={{ height: 27, fontSize: 13 }} onClick={() => setConfirmEmpty(false)}>
                {t('取消', 'Cancel')}
              </button>
              <button
                type="button"
                className="app-btn danger"
                style={{ height: 27, fontSize: 13 }}
                onClick={() => {
                  dispatch({ type: 'EMPTY_TRASH' })
                  setConfirmEmpty(false)
                }}
              >
                <Icon name="trash" size={10} />
                {t('全部删除', 'Delete all')}
              </button>
            </>
          )}
        </div>
      </div>

      <div className="app-trash-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 30px' }}>
        <div
          className="app-trash-note"
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 8,
            padding: '8px 11px',
            marginBottom: 12,
            border: '1px solid var(--border, #d9d9e0)',
            borderRadius: 7,
            background: 'var(--panel-alt, #f0f0f3)',
          }}
        >
          <Icon name="info" size={12} />
          <span style={{ ...HINT, color: 'var(--muted, #6e6e78)' }}>
            {t(
              '.trash 保留 7 天自动永久删除；恢复会把条目、文件夹或文件放回原始位置。',
              'Items in .trash are kept for 7 days and then permanently deleted. Restoring puts them back at their original path.',
            )}
          </span>
        </div>

        {entries.length === 0 ? (
          <div className="app-page-empty" style={{ minHeight: 360, ...CARD, borderStyle: 'dashed' }}>
            <Icon name="trash" size={42} />
            <p style={{ margin: 0, fontSize: 14, fontWeight: 600, color: 'var(--text-strong, #141418)' }}>
              {t('回收站是空的', 'Trash is empty')}
            </p>
            <span style={{ fontSize: 13 }}>
              {t('删除条目、文件夹或文件后，可以在这里恢复。', 'Deleted entries, folders or files can be restored here.')}
            </span>
          </div>
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            {entries.map((entry) => {
              const meta = typeMeta(entry.type, t)
              const rem = remaining(entry)
              const confirming = confirmId === entry.id
              return (
                <article
                  key={entry.id}
                  className="app-card app-trash-row"
                  style={{
                    ...CARD,
                    display: 'flex',
                    alignItems: 'center',
                    gap: 12,
                    padding: '12px 14px',
                  }}
                >
                  <span
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                      width: 34,
                      height: 34,
                      flex: '0 0 auto',
                      borderRadius: 7,
                      background: 'var(--panel-alt, #f0f0f3)',
                      color: meta.color,
                    }}
                  >
                    <Icon name={meta.icon} size={16} />
                  </span>

                  <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 3 }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 7, minWidth: 0 }}>
                      <strong
                        style={{
                          minWidth: 0,
                          overflow: 'hidden',
                          color: 'var(--text-strong, #141418)',
                          fontSize: 15,
                          textOverflow: 'ellipsis',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        {entry.name}
                      </strong>
                      <span className="app-pill" style={{ height: 19, padding: '0 6px', color: meta.color, fontSize: 10.4 }}>
                        {meta.label}
                      </span>
                    </div>
                    <span style={{ ...MONO, overflow: 'hidden', color: 'var(--faint, #9b9ba5)', fontSize: 11.1, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                      {entry.path || '—'}
                    </span>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap', color: 'var(--muted, #6e6e78)', fontSize: 11.1 }}>
                      <span style={MONO}>{formatBytes(entry.size || 0)}</span>
                      <span>·</span>
                      <span>{relativeTime(formatStamp(entry.deletedAt), state.language)}</span>
                      <span>·</span>
                      <span style={{ color: rem.urgent ? 'var(--red, #c44545)' : 'var(--muted, #6e6e78)' }}>{t(rem.label, rem.label.replace('天后自动删除', ' d left').replace('即将永久删除', 'Deleting soon'))}</span>
                    </div>
                    <div style={{ width: 170, maxWidth: '100%', height: 3, marginTop: 2, borderRadius: 999, background: 'var(--panel-alt, #f0f0f3)', overflow: 'hidden' }}>
                      <div
                        style={{
                          width: `${Math.max(2, Math.round(rem.ratio * 100))}%`,
                          height: '100%',
                          background: rem.urgent ? 'var(--red, #c44545)' : 'var(--accent, #2f6fdd)',
                          opacity: 0.7,
                        }}
                      />
                    </div>
                  </div>

                  <div style={{ display: 'flex', alignItems: 'center', gap: 5, flex: '0 0 auto' }}>
                    {confirming ? (
                      <>
                        <span style={{ color: 'var(--red, #c44545)', fontSize: 11.7 }}>{t('永久删除？', 'Delete forever?')}</span>
                        <button type="button" className="app-btn" style={{ height: 26, fontSize: 12.4 }} onClick={() => setConfirmId(null)}>
                          {t('取消', 'Cancel')}
                        </button>
                        <button
                          type="button"
                          className="app-btn danger"
                          style={{ height: 26, fontSize: 12.4 }}
                          onClick={() => {
                            dispatch({ type: 'DELETE_TRASH', id: entry.id })
                            setConfirmId(null)
                          }}
                        >
                          <Icon name="trash" size={10} />
                          {t('永久删除', 'Delete forever')}
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          type="button"
                          className="app-btn"
                          style={{ height: 27, fontSize: 13 }}
                          onClick={() => dispatch({ type: 'RESTORE_TRASH', id: entry.id })}
                        >
                          <Icon name="arrow-up" size={10} />
                          {t('恢复', 'Restore')}
                        </button>
                        <button
                          type="button"
                          className="app-btn danger"
                          style={{ height: 27, fontSize: 13 }}
                          onClick={() => setConfirmId(entry.id)}
                        >
                          <Icon name="trash" size={10} />
                          {t('永久删除', 'Delete')}
                        </button>
                      </>
                    )}
                  </div>
                </article>
              )
            })}
          </div>
        )}
      </div>
    </div>
  )
}
