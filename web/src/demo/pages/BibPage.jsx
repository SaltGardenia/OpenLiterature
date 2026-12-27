import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { bibtexEntry, creatorLine, formatCount, makeCitationKey, typeColor } from '../data'
import { useDemo } from '../state'

const CARD = {
  minWidth: 0,
  border: '1px solid var(--border, #dcdce2)',
  borderRadius: 10,
  background: 'var(--panel, #ffffff)',
}

const SECTION_LABEL = {
  color: 'var(--faint, #9b9ba5)',
  fontFamily: 'var(--mono, ui-monospace, monospace)',
  fontSize: 11.1,
  letterSpacing: '0.08em',
  textTransform: 'uppercase',
}

const MONO = {
  fontFamily: 'var(--mono, ui-monospace, monospace)',
}

const PRESETS = [
  {
    formula: 'auth.lower + shorttitle(3, 3) + year',
    label: 'auth.lower + shorttitle(3, 3) + year',
  },
  {
    formula: 'auth.lower + year',
    label: 'auth.lower + year',
  },
  {
    formula: 'shorttitle.lower + year',
    label: 'shorttitle.lower + year',
  },
]

const TYPE_EN = {
  journalArticle: 'Journal article',
  conferencePaper: 'Conference paper',
  book: 'Book',
  bookSection: 'Book section',
  thesis: 'Thesis',
  report: 'Report',
  preprint: 'Preprint',
  webpage: 'Web page',
  blogPost: 'Blog post',
  note: 'Note',
  dataset: 'Dataset',
  software: 'Software',
}

function sanitizeKey(value) {
  return String(value || '')
    .trim()
    .replace(/\s+/g, '-')
    .replace(/[{},%#"~\\]/g, '')
}

function buildKey(item, formula) {
  const source = String(formula || '').trim()
  if (source.startsWith('shorttitle')) {
    const words = item.title
      .toLowerCase()
      .replace(/[^a-z0-9\s]/g, ' ')
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 3)
      .join('')
    return `${words || 'untitled'}${item.year || 'nd'}`
  }
  return makeCitationKey(item, source || undefined)
}

function downloadText(filename, text) {
  const blob = new Blob([text], { type: 'text/x-bibtex;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = filename
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
  setTimeout(() => URL.revokeObjectURL(url), 1200)
}

function Switch({ checked, onChange, label }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      style={{
        position: 'relative',
        width: 30,
        height: 16,
        padding: 0,
        border: '1px solid var(--border, #dcdce2)',
        borderRadius: 999,
        background: checked ? 'var(--accent, #2f6fdd)' : 'var(--bg, #f7f7f9)',
        cursor: 'pointer',
        flex: '0 0 auto',
      }}
    >
      <span
        style={{
          position: 'absolute',
          top: 2,
          left: checked ? 16 : 2,
          width: 10,
          height: 10,
          borderRadius: 999,
          background: checked ? 'var(--bg, #f7f7f9)' : 'var(--faint, #9b9ba5)',
          transition: 'left 0.14s ease',
        }}
      />
    </button>
  )
}

function KeyInput({ value, onCommit }) {
  const [draft, setDraft] = useState(value)
  const cancelRef = useRef(false)
  return (
    <input
      value={draft}
      spellCheck={false}
      aria-label="citation key"
      onFocus={(event) => event.target.select()}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => {
        if (cancelRef.current) {
          cancelRef.current = false
          setDraft(value)
          return
        }
        if (draft.trim() && sanitizeKey(draft) !== value) onCommit(draft)
        else setDraft(value)
      }}
      onKeyDown={(event) => {
        if (event.key === 'Enter') {
          event.preventDefault()
          event.currentTarget.blur()
        }
        if (event.key === 'Escape') {
          event.preventDefault()
          cancelRef.current = true
          setDraft(value)
          event.currentTarget.blur()
        }
      }}
      style={{
        width: '100%',
        height: 22,
        padding: '0 6px',
        border: '1px solid var(--border, #dcdce2)',
        borderRadius: 4,
        background: 'var(--bg, #f7f7f9)',
        color: 'var(--text, #3a3a41)',
        fontFamily: 'var(--mono, monospace)',
        fontSize: 11.1,
        outline: 'none',
      }}
    />
  )
}

export default function BibPage() {
  const { state, dispatch, itemMap, libraryPath, t } = useDemo()
  const bib = state.bib

  const scopedItems = useMemo(() => {
    if (bib.scope === 'selected') {
      const item = itemMap.get(state.selectedId)
      return item ? [item] : []
    }
    if (bib.scope === 'filter') {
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
      return list
    }
    return state.items
  }, [bib.scope, state.items, state.query, state.tagFilter, state.statusFilter, state.selectedId, itemMap])

  const keyFor = (item) => {
    const pinned = (item.citationKey || '').trim()
    return pinned || bib.keys[item.key] || buildKey(item, bib.formula)
  }

  const filteredItems = useMemo(() => {
    const needle = bib.search.trim().toLowerCase()
    if (!needle) return scopedItems
    return scopedItems.filter((item) =>
      [item.title, item.year, item.publication, ...item.tags, ...item.creators.map((creator) => `${creator.first} ${creator.last}`), keyFor(item)]
        .join(' ')
        .toLowerCase()
        .includes(needle),
    )
  }, [scopedItems, bib.search, bib.keys, bib.formula])

  const entries = useMemo(
    () =>
      filteredItems.map((item) => ({
        item,
        key: keyFor(item),
        exportKey: bib.lowercase ? keyFor(item).toLowerCase() : keyFor(item),
      })),
    [filteredItems, bib.keys, bib.formula, bib.lowercase],
  )

  useEffect(() => {
    if (!bib.autoUpdate) return
    const keys = { ...bib.keys }
    let changed = false
    for (const item of state.items) {
      if ((item.citationKey || '').trim()) continue
      const generated = buildKey(item, bib.formula)
      if (keys[item.key] !== generated) {
        keys[item.key] = generated
        changed = true
      }
    }
    if (changed) dispatch({ type: 'SET_BIB', patch: { keys } })
  }, [state.items, bib.autoUpdate, bib.formula])

  const duplicateKeys = useMemo(() => {
    const counts = new Map()
    for (const entry of entries) counts.set(entry.exportKey, (counts.get(entry.exportKey) || 0) + 1)
    return new Set([...counts.entries()].filter(([, count]) => count > 1).map(([key]) => key))
  }, [entries])

  const pinnedCount = entries.filter((entry) => (entry.item.citationKey || '').trim()).length

  const options = {
    biblatex: bib.biblatex,
    lowercase: bib.lowercase,
    escape: bib.escape,
    abstract: bib.abstract,
    notes: bib.notes,
    file: bib.file,
    keywords: bib.keywords,
  }

  const code = useMemo(
    () => entries.map((entry) => bibtexEntry(entry.item, options, entry.key)).join('\n\n'),
    [entries, bib.biblatex, bib.lowercase, bib.escape, bib.abstract, bib.notes, bib.file, bib.keywords],
  )

  const scopeCounts = {
    all: state.items.length,
    filter: (() => {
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
      return list.length
    })(),
    selected: state.selectedId && itemMap.has(state.selectedId) ? 1 : 0,
  }

  function changeFormula(next) {
    const keys = { ...bib.keys }
    for (const item of state.items) {
      if (!(item.citationKey || '').trim()) keys[item.key] = buildKey(item, next)
    }
    dispatch({ type: 'SET_BIB', patch: { formula: next, keys } })
  }

  function commitKey(item, raw) {
    const clean = sanitizeKey(raw)
    const key = clean || buildKey(item, bib.formula)
    dispatch({ type: 'SET_BIB', patch: { keys: { ...bib.keys, [item.key]: key } } })
    dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { citationKey: key } })
    dispatch({ type: 'NOTICE', text: t(`已固定引用键 ${key}`, `Citation key pinned as ${key}`), kind: 'success' })
  }

  function resetKey(item) {
    const key = buildKey(item, bib.formula)
    dispatch({ type: 'UPDATE_ITEM', key: item.key, patch: { citationKey: '' } })
    dispatch({ type: 'SET_BIB', patch: { keys: { ...bib.keys, [item.key]: key } } })
    dispatch({ type: 'NOTICE', text: t('已恢复自动引用键', 'Citation key regenerated'), kind: 'info' })
  }

  function copyAll() {
    navigator.clipboard?.writeText(code).catch(() => {})
    dispatch({ type: 'NOTICE', text: t('BibTeX 已复制到剪贴板', 'BibTeX copied to clipboard'), kind: 'success' })
  }

  function download() {
    const raw = (bib.filename || 'library.bib').trim() || 'library.bib'
    const filename = raw.replace(/[\\/:*?"<>|]/g, '_').endsWith('.bib') ? raw.replace(/[\\/:*?"<>|]/g, '_') : `${raw.replace(/[\\/:*?"<>|]/g, '_')}.bib`
    downloadText(filename, code)
    dispatch({ type: 'NOTICE', text: t(`已下载 ${filename}`, `Downloaded ${filename}`), kind: 'success' })
  }

  function toggleOption(key, value) {
    dispatch({ type: 'SET_BIB', patch: { [key]: value } })
  }

  function toggleAuto(value) {
    dispatch({ type: 'SET_BIB', patch: { autoUpdate: value } })
    dispatch({
      type: 'NOTICE',
      text: value
        ? t('已开启自动更新：书库变化时重写 .bib', 'Auto-update on: rewrite the .bib when the library changes')
        : t('已关闭自动更新', 'Auto-update off'),
      kind: value ? 'success' : 'info',
    })
  }

  const target = `${libraryPath}/exports/${(bib.filename || 'library.bib').trim() || 'library.bib'}`
  const sizeLabel = `${(code.length / 1024).toFixed(1)} KB`
  const fileName = (bib.filename || 'library.bib').trim() || 'library.bib'
  const filterLabel =
    state.tagFilter || (state.statusFilter !== 'all' ? state.statusFilter : state.query.trim() ? `“${state.query.trim()}”` : t('当前视图', 'Current view'))

  return (
    <div
      className="app-page app-bib-page"
      style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, overflow: 'hidden', background: 'var(--bg, #f7f7f9)' }}
    >
      <div className="app-page-head" style={{ alignItems: 'flex-end', gap: 18, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            BETTER BIBTEX
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text, #3a3a41)', fontSize: 26, lineHeight: 1.2, fontWeight: 600 }}>
            {t('导出 BibTeX', 'Export BibTeX')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 700, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '按公式生成引用键、固定个别条目，并实时预览与书库同步的 .bib 文件。',
              'Generate citation keys from a formula, pin individual entries, and preview the .bib file live.',
            )}
          </p>
        </div>

        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap', justifyContent: 'flex-end' }}>
          <span style={{ ...MONO, display: 'inline-flex', alignItems: 'center', gap: 6, height: 25, padding: '0 9px', borderRadius: 999, border: '1px solid var(--border, #dcdce2)', background: 'var(--panel, #ffffff)', color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
            {formatCount(entries.length)} {t('条', 'entries')}
            <span>·</span>
            {t('固定', 'pinned')} {formatCount(pinnedCount)}
            <span>·</span>
            {bib.autoUpdate ? t('自动', 'auto') : t('手动', 'manual')}
          </span>
          <button
            type="button"
            onClick={copyAll}
            disabled={!code}
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: 5,
              height: 26,
              padding: '0 9px',
              borderRadius: 5,
              border: '1px solid var(--border, #dcdce2)',
              background: 'var(--panel, #ffffff)',
              color: 'var(--text, #3a3a41)',
              fontSize: 12.4,
              cursor: code ? 'pointer' : 'default',
              opacity: code ? 1 : 0.5,
            }}
          >
            <Icon name="copy" size={10} />
            {t('复制全部', 'Copy all')}
          </button>
          <button
            type="button"
            onClick={download}
            disabled={!code}
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: 5,
              height: 26,
              padding: '0 10px',
              borderRadius: 5,
              border: '1px solid var(--accent, #2f6fdd)',
              background: 'var(--accent, #2f6fdd)',
              color: 'var(--bg, #f7f7f9)',
              fontSize: 12.4,
              cursor: code ? 'pointer' : 'default',
              opacity: code ? 1 : 0.5,
            }}
          >
            <Icon name="download" size={10} />
            {t('下载 .bib', 'Download .bib')}
          </button>
        </div>
      </div>

      <div style={{ flex: 1, minHeight: 0, display: 'flex', gap: 14, padding: '0 22px 20px' }}>
        <aside
          className="app-card app-bib-config"
          style={{ ...CARD, width: 320, flex: '0 0 320px', minHeight: 0, overflowY: 'auto', padding: 14 }}
        >
          <div style={{ display: 'flex', alignItems: 'baseline', gap: 7, marginBottom: 10 }}>
            <span style={{ color: 'var(--text, #3a3a41)', fontSize: 15.6, fontWeight: 600 }}>{t('导出设置', 'Export settings')}</span>
            <span style={{ ...MONO, marginLeft: 'auto', color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
              {bib.scope === 'filter' ? filterLabel : bib.scope === 'selected' ? state.selectedId?.slice(0, 18) || '—' : t('全库', 'Library')}
            </span>
          </div>

          <div style={{ ...SECTION_LABEL, marginBottom: 6 }}>{t('范围', 'SCOPE')}</div>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 5, marginBottom: 12 }}>
            {[
              { id: 'all', label: t('全部', 'All') },
              { id: 'filter', label: t('当前筛选', 'Current filter') },
              { id: 'selected', label: t('选中', 'Selected') },
            ].map((entry) => {
              const active = bib.scope === entry.id
              return (
                <button
                  key={entry.id}
                  type="button"
                  onClick={() => dispatch({ type: 'SET_BIB', patch: { scope: entry.id } })}
                  style={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 5,
                    height: 24,
                    padding: '0 8px',
                    borderRadius: 999,
                    border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #dcdce2)'}`,
                    background: active ? 'var(--accent, #2f6fdd)' : 'var(--panel, #ffffff)',
                    color: active ? 'var(--bg, #f7f7f9)' : 'var(--muted, #6e6e78)',
                    fontSize: 11.7,
                    cursor: 'pointer',
                  }}
                >
                  {entry.label}
                  <span style={{ ...MONO, fontSize: 9.8, opacity: 0.72 }}>{scopeCounts[entry.id]}</span>
                </button>
              )
            })}
          </div>

          <div style={{ ...SECTION_LABEL, marginBottom: 6 }}>{t('引用键公式', 'KEY FORMULA')}</div>
          <input
            value={bib.formula}
            spellCheck={false}
            onChange={(event) => changeFormula(event.target.value)}
            placeholder="auth.lower + shorttitle(3, 3) + year"
            style={{
              width: '100%',
              height: 27,
              padding: '0 8px',
              border: '1px solid var(--border, #dcdce2)',
              borderRadius: 5,
              background: 'var(--bg, #f7f7f9)',
              color: 'var(--text, #3a3a41)',
              fontFamily: 'var(--mono, monospace)',
              fontSize: 11.7,
              outline: 'none',
              boxSizing: 'border-box',
            }}
          />
          <div style={{ display: 'flex', flexDirection: 'column', gap: 4, marginTop: 7 }}>
            {PRESETS.map((preset) => {
              const active = bib.formula.trim() === preset.formula
              return (
                <button
                  key={preset.formula}
                  type="button"
                  onClick={() => changeFormula(preset.formula)}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 6,
                    minHeight: 23,
                    padding: '3px 7px',
                    borderRadius: 4,
                    border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #dcdce2)'}`,
                    background: active ? 'var(--bg, #f7f7f9)' : 'var(--panel, #ffffff)',
                    color: active ? 'var(--accent, #2f6fdd)' : 'var(--muted, #6e6e78)',
                    fontFamily: 'var(--mono, monospace)',
                    fontSize: 9.8,
                    textAlign: 'left',
                    cursor: 'pointer',
                  }}
                >
                  <i style={{ width: 4, height: 4, borderRadius: 999, background: active ? 'var(--accent, #2f6fdd)' : 'var(--faint, #9b9ba5)', flex: '0 0 auto' }} />
                  {preset.label}
                </button>
              )
            })}
          </div>
          <p style={{ margin: '7px 0 12px', color: 'var(--faint, #9b9ba5)', fontSize: 10.4, lineHeight: 1.5 }}>
            {t('修改公式只影响自动生成的键；已固定的键保持不变。', 'Changing the formula only regenerates automatic keys; pinned keys stay fixed.')}
          </p>

          <div style={{ ...SECTION_LABEL, marginBottom: 6 }}>{t('选项', 'OPTIONS')}</div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 3, marginBottom: 12 }}>
            {[
              ['biblatex', t('BibLaTeX', 'BibLaTeX')],
              ['lowercase', t('小写引用键', 'Lowercase keys')],
              ['escape', t('LaTeX 转义', 'Escape LaTeX')],
              ['abstract', t('包含摘要', 'Include abstract')],
              ['notes', t('包含笔记', 'Include notes')],
              ['file', t('附件路径', 'File paths')],
              ['keywords', t('关键词', 'Keywords')],
            ].map(([key, label]) => (
              <div key={key} style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '3px 2px' }}>
                <span style={{ flex: 1, color: 'var(--text, #3a3a41)', fontSize: 12.4 }}>{label}</span>
                <Switch checked={Boolean(bib[key])} label={label} onChange={(value) => toggleOption(key, value)} />
              </div>
            ))}
          </div>

          <div style={{ ...SECTION_LABEL, marginBottom: 6 }}>{t('文件', 'FILE')}</div>
          <input
            value={bib.filename}
            spellCheck={false}
            onChange={(event) => dispatch({ type: 'SET_BIB', patch: { filename: event.target.value } })}
            placeholder="library.bib"
            style={{
              width: '100%',
              height: 27,
              padding: '0 8px',
              border: '1px solid var(--border, #dcdce2)',
              borderRadius: 5,
              background: 'var(--bg, #f7f7f9)',
              color: 'var(--text, #3a3a41)',
              fontFamily: 'var(--mono, monospace)',
              fontSize: 11.7,
              outline: 'none',
              boxSizing: 'border-box',
            }}
          />

          <div style={{ display: 'flex', alignItems: 'center', gap: 8, margin: '12px 0 5px' }}>
            <div style={{ flex: 1 }}>
              <div style={{ color: 'var(--text, #3a3a41)', fontSize: 12.4 }}>{t('随书库自动更新', 'Keep updated')}</div>
              <div style={{ color: 'var(--faint, #9b9ba5)', fontSize: 9.8, marginTop: 1 }}>
                {bib.autoUpdate ? t('状态变化时重写导出文件', 'Rewrite the file when the library changes') : t('默认关闭，按需手动导出', 'Off by default; export on demand')}
              </div>
            </div>
            <Switch checked={bib.autoUpdate} label={t('随书库自动更新', 'Keep updated')} onChange={toggleAuto} />
          </div>

          <div style={{ marginTop: 10, padding: '8px 9px', borderRadius: 6, background: 'var(--bg, #f7f7f9)', color: 'var(--faint, #9b9ba5)', fontSize: 10.1, lineHeight: 1.6, wordBreak: 'break-all' }}>
            <div style={{ ...SECTION_LABEL, marginBottom: 3 }}>{t('导出目标', 'TARGET')}</div>
            {target}
            <div style={{ marginTop: 4 }}>
              {t(
                '桌面端写入书库 exports/ 目录；演示环境通过浏览器下载。',
                'The desktop app writes into the library exports/ folder; the demo downloads through the browser.',
              )}
            </div>
          </div>
        </aside>

        <div style={{ flex: 1, minWidth: 0, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 12 }}>
          <section className="app-card app-bib-table-card" style={{ ...CARD, flex: 1, minHeight: 220, display: 'flex', flexDirection: 'column', overflow: 'hidden' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '8px 10px', borderBottom: '1px solid var(--border, #dcdce2)', flexWrap: 'wrap' }}>
              <span style={{ color: 'var(--text, #3a3a41)', fontSize: 13.7, fontWeight: 600 }}>{t('条目与引用键', 'Entries and citation keys')}</span>
              <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                {t('点击键可直接编辑', 'Click a key to edit')}
              </span>
              {duplicateKeys.size > 0 && (
                <span style={{ color: 'var(--yellow, #9a7417)', fontSize: 10.4 }}>
                  {t(`${duplicateKeys.size} 个重复键`, `${duplicateKeys.size} duplicate keys`)}
                </span>
              )}
              <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 6 }}>
                <label style={{ display: 'flex', alignItems: 'center', gap: 4, height: 23, padding: '0 7px', border: '1px solid var(--border, #dcdce2)', borderRadius: 4, background: 'var(--bg, #f7f7f9)' }}>
                  <Icon name="search" size={9} />
                  <input
                    value={bib.search}
                    placeholder={t('筛选标题、作者、引用键…', 'Filter title, author, key…')}
                    onChange={(event) => dispatch({ type: 'SET_BIB', patch: { search: event.target.value } })}
                    style={{ width: 160, border: 0, outline: 0, background: 'transparent', color: 'var(--text, #3a3a41)', fontSize: 11.1 }}
                  />
                </label>
                <button
                  type="button"
                  onClick={() => dispatch({ type: 'SET_BIB', patch: { search: '' } })}
                  disabled={!bib.search}
                  title={t('清空搜索', 'Clear search')}
                  style={{ width: 23, height: 23, border: '1px solid var(--border, #dcdce2)', borderRadius: 4, background: 'var(--panel, #ffffff)', color: 'var(--faint, #9b9ba5)', cursor: bib.search ? 'pointer' : 'default', display: 'flex', alignItems: 'center', justifyContent: 'center' }}
                >
                  <Icon name="x" size={8} />
                </button>
              </div>
            </div>

            <div style={{ flex: 1, minHeight: 0, overflow: 'auto' }}>
              <div style={{ minWidth: 620 }}>
                <div
                  style={{
                    ...MONO,
                    display: 'grid',
                    gridTemplateColumns: 'minmax(0, 1fr) 190px 46px 100px 54px',
                    gap: 8,
                    position: 'sticky',
                    top: 0,
                    zIndex: 1,
                    padding: '5px 10px',
                    borderBottom: '1px solid var(--border, #dcdce2)',
                    background: 'var(--panel, #ffffff)',
                    color: 'var(--faint, #9b9ba5)',
                    fontSize: 9.8,
                  }}
                >
                  <span>{t('标题 / 作者', 'TITLE / AUTHORS')}</span>
                  <span>{t('引用键', 'CITATION KEY')}</span>
                  <span>{t('年份', 'YEAR')}</span>
                  <span>{t('类型', 'TYPE')}</span>
                  <span style={{ textAlign: 'right' }}>{t('状态', 'STATE')}</span>
                </div>

                {entries.length === 0 ? (
                  <div style={{ padding: '20px 12px', color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>
                    {t('当前范围没有可导出的条目。', 'No entries in the current scope.')}
                  </div>
                ) : (
                  entries.map(({ item, exportKey }) => {
                    const pinned = Boolean((item.citationKey || '').trim())
                    const duplicate = duplicateKeys.has(exportKey)
                    return (
                      <div
                        key={item.key}
                        style={{
                          display: 'grid',
                          gridTemplateColumns: 'minmax(0, 1fr) 190px 46px 100px 54px',
                          alignItems: 'center',
                          gap: 8,
                          padding: '5px 10px',
                          borderBottom: '1px solid var(--border, #dcdce2)',
                        }}
                      >
                        <span style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
                          <i style={{ width: 4, height: 18, borderRadius: 1, background: typeColor(item.type), flex: '0 0 auto' }} />
                          <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                            <span title={item.title} style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', color: 'var(--text, #3a3a41)', fontSize: 12.4 }}>
                              {item.title}
                            </span>
                            <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                              {creatorLine(item, state.language, 3)}
                            </span>
                          </span>
                        </span>
                        <KeyInput key={`${item.key}:${keyFor(item)}`} value={keyFor(item)} onCommit={(value) => commitKey(item, value)} />
                        <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.1 }}>{item.year || '—'}</span>
                        <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 11.1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {t(item.typeLabel, TYPE_EN[item.type] || item.type)}
                        </span>
                        <span style={{ textAlign: 'right' }}>
                          <button
                            type="button"
                            title={pinned ? t('点击恢复自动公式', 'Click to regenerate automatically') : duplicate ? t('引用键重复', 'Duplicate key') : t('自动生成', 'Generated automatically')}
                            onClick={() => {
                              if (pinned) resetKey(item)
                            }}
                            style={{
                              display: 'inline-flex',
                              alignItems: 'center',
                              gap: 3,
                              height: 18,
                              padding: '0 5px',
                              border: `1px solid ${duplicate ? '#c4454555' : pinned ? 'var(--accent, #2f6fdd)55' : 'var(--border, #dcdce2)'}`,
                              borderRadius: 999,
                              background: duplicate ? '#c4454514' : pinned ? 'var(--bg, #f7f7f9)' : 'transparent',
                              color: duplicate ? 'var(--red, #c44545)' : pinned ? 'var(--accent, #2f6fdd)' : 'var(--faint, #9b9ba5)',
                              fontFamily: 'var(--mono, monospace)',
                              fontSize: 8.8,
                              cursor: pinned ? 'pointer' : 'default',
                            }}
                          >
                            {duplicate ? t('重复', 'DUP') : pinned ? t('固定', 'PIN') : t('自动', 'AUTO')}
                          </button>
                        </span>
                      </div>
                    )
                  })
                )}
              </div>
            </div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '4px 10px', borderTop: '1px solid var(--border, #dcdce2)', color: 'var(--faint, #9b9ba5)', fontSize: 9.8, ...MONO }}>
              <span>{t(`显示 ${entries.length} 条`, `${entries.length} entries`)}</span>
              <span>·</span>
              <span>{t(`固定 ${pinnedCount} 条`, `${pinnedCount} pinned`)}</span>
              <span style={{ marginLeft: 'auto' }}>
                {bib.lowercase ? t('导出时引用键统一小写', 'Keys are lowercased on export') : t('保留引用键大小写', 'Key casing is preserved')}
              </span>
            </div>
          </section>

          <section className="app-card app-bib-source" style={{ ...CARD, height: 236, flex: '0 0 236px', display: 'flex', flexDirection: 'column', overflow: 'hidden' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '8px 10px', borderBottom: '1px solid var(--border, #dcdce2)' }}>
              <span style={{ color: 'var(--text, #3a3a41)', fontSize: 13.7, fontWeight: 600 }}>{t('BibTeX 预览', 'BibTeX preview')}</span>
              <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                {entries.length} {t('条', 'entries')} · {sizeLabel}
              </span>
              <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 6 }}>
                <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>{fileName}</span>
                <button
                  type="button"
                  onClick={copyAll}
                  disabled={!code}
                  style={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 4,
                    height: 22,
                    padding: '0 7px',
                    border: '1px solid var(--border, #dcdce2)',
                    borderRadius: 4,
                    background: 'var(--panel, #ffffff)',
                    color: 'var(--text, #3a3a41)',
                    fontSize: 11.1,
                    cursor: code ? 'pointer' : 'default',
                    opacity: code ? 1 : 0.5,
                  }}
                >
                  <Icon name="copy" size={9} />
                  {t('复制', 'Copy')}
                </button>
              </div>
            </div>

            <pre
              style={{
                flex: 1,
                minHeight: 0,
                margin: 0,
                padding: '9px 12px',
                overflow: 'auto',
                background: 'var(--bg, #f7f7f9)',
                color: 'var(--text, #3a3a41)',
                fontFamily: 'var(--mono, monospace)',
                fontSize: 11.1,
                lineHeight: 1.55,
                whiteSpace: 'pre',
              }}
            >
              {code || t('暂无可预览的内容。', 'Nothing to preview.')}
            </pre>

            <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '5px 10px', borderTop: '1px solid var(--border, #dcdce2)', color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
              <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                {t('写入', 'Write to')} {target}
              </span>
              <span style={{ marginLeft: 'auto', display: 'inline-flex', alignItems: 'center', gap: 4, flex: '0 0 auto' }}>
                <Icon name="folder" size={8} />
                {t('演示环境通过浏览器下载', 'Demo downloads via browser')}
              </span>
            </div>
          </section>
        </div>
      </div>
    </div>
  )
}
