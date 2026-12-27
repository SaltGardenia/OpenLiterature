import { useMemo, useState } from 'react'
import Icon from '../Icon'
import { STATUS_ORDER, computeStats, formatCount, notePlainText, statusMeta, typeColor } from '../data'
import { useDemo } from '../state'

const CARD = {
  minWidth: 0,
  padding: '14px 16px',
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

const CARD_TITLE = {
  margin: 0,
  color: 'var(--text, #3a3a41)',
  fontSize: 15.6,
  fontWeight: 600,
}

const MONO = {
  fontFamily: 'var(--mono, ui-monospace, monospace)',
}

const SCOPES = [
  { id: 'all', zh: '全部', en: 'All' },
  { id: 'year', zh: '近一年', en: 'Last year' },
  { id: 'read', zh: '仅已读', en: 'Read only' },
  { id: 'important', zh: '仅重点', en: 'Key only' },
]

function percent(part, total) {
  if (!total) return 0
  return Math.round((part / total) * 100)
}

function truncate(text, limit) {
  if (!text) return ''
  return text.length > limit ? `${text.slice(0, limit - 1)}…` : text
}

function initials(name) {
  const parts = String(name || '').trim().split(/\s+/).filter(Boolean)
  if (!parts.length) return '?'
  return (parts[0][0] + (parts.length > 1 ? parts[parts.length - 1][0] : '')).toUpperCase()
}

function ChartTitle({ children, badge, hint }) {
  return (
    <div style={{ display: 'flex', alignItems: 'baseline', gap: 8, marginBottom: 12 }}>
      <span style={{ ...CARD_TITLE, fontSize: 16.3 }}>{children}</span>
      {badge !== undefined && badge !== null && (
        <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>{badge}</span>
      )}
      {hint && (
        <span style={{ marginLeft: 'auto', color: 'var(--muted, #6e6e78)', fontSize: 11.7 }}>{hint}</span>
      )}
    </div>
  )
}

export default function StatsPage() {
  const { state, dispatch, stats, tagColors, t } = useDemo()
  const [scope, setScope] = useState('all')

  const latestAdded = useMemo(
    () =>
      state.items.reduce((latest, item) => {
        const stamp = new Date(String(item.added || item.year || '').replace(' ', 'T')).getTime()
        return Number.isFinite(stamp) ? Math.max(latest, stamp) : latest
      }, 0),
    [state.items],
  )

  const yearCutoff = latestAdded - 365 * 86_400_000

  const scopedItems = useMemo(() => {
    if (scope === 'year') {
      return state.items.filter((item) => {
        const stamp = new Date(String(item.added || item.year || '').replace(' ', 'T')).getTime()
        return Number.isFinite(stamp) && stamp >= yearCutoff
      })
    }
    if (scope === 'read') return state.items.filter((item) => item.status === 'read')
    if (scope === 'important') return state.items.filter((item) => item.status === 'important')
    return state.items
  }, [scope, state.items, yearCutoff])

  const view = useMemo(
    () => (scope === 'all' ? stats : computeStats(scopedItems)),
    [scope, stats, scopedItems],
  )

  const kpis = [
    {
      id: 'total',
      label: t('文献总数', 'Papers'),
      value: formatCount(view.total),
      sub: t(`${formatCount(view.tags)} 个标签 · ${formatCount(view.authors)} 位作者`, `${formatCount(view.tags)} tags · ${formatCount(view.authors)} authors`),
      icon: 'library',
      tint: 'var(--accent, #2f6fdd)',
    },
    {
      id: 'pdf',
      label: t('含 PDF', 'With PDF'),
      value: formatCount(view.withPdf),
      sub: `${percent(view.withPdf, view.total)}% ${t('覆盖', 'coverage')}`,
      icon: 'paperclip',
      tint: 'var(--accent, #2f6fdd)',
    },
    {
      id: 'notes',
      label: t('有笔记', 'With notes'),
      value: formatCount(view.withNotes),
      sub: `${percent(view.withNotes, view.total)}% ${t('覆盖', 'coverage')}`,
      icon: 'file-text',
      tint: 'var(--accent, #2f6fdd)',
    },
    {
      id: 'links',
      label: t('双向链接', 'Backlinks'),
      value: formatCount(view.links),
      sub: t(`${formatCount(view.linked)} 篇有连接`, `${formatCount(view.linked)} linked papers`),
      icon: 'network',
      tint: 'var(--accent, #2f6fdd)',
    },
    {
      id: 'chars',
      label: t('笔记字数', 'Note characters'),
      value: formatCount(view.noteChars),
      sub: t(
        `平均 ${formatCount(Math.round(view.noteChars / Math.max(1, view.withNotes)))} 字 / 篇`,
        `${formatCount(Math.round(view.noteChars / Math.max(1, view.withNotes)))} chars / paper`,
      ),
      icon: 'sparkles',
      tint: 'var(--accent, #2f6fdd)',
    },
  ]

  const coverage = [
    { id: 'pdf', label: t('PDF 附件', 'PDF attachment'), value: view.withPdf, opacity: 1 },
    { id: 'abstract', label: t('摘要', 'Abstract'), value: view.withAbstract, opacity: 0.88 },
    { id: 'doi', label: 'DOI', value: view.withDoi, opacity: 0.76 },
    { id: 'authors', label: t('作者', 'Authors'), value: view.withAuthors, opacity: 0.64 },
    { id: 'notes', label: t('笔记', 'Notes'), value: view.withNotes, opacity: 0.52 },
  ]

  const statusRows = STATUS_ORDER.map((key) => {
    const meta = statusMeta(key)
    return {
      key,
      label: t(meta.zh, meta.en),
      color: meta.color,
      count: view.status[key] || 0,
      share: percent(view.status[key] || 0, view.total),
    }
  })

  const yearChart = useMemo(() => {
    const rows = view.buckets || []
    const W = 720
    const H = 196
    const PL = 34
    const PR = 12
    const PT = 18
    const PB = 30
    const innerW = W - PL - PR
    const innerH = H - PT - PB
    const maxCount = Math.max(1, ...rows.map((row) => row.count))
    const maxCum = Math.max(1, ...rows.map((row) => row.cumulative || 0))
    const step = innerW / Math.max(1, rows.length)
    const barWidth = Math.min(34, step * 0.5)
    const bars = rows.map((row, index) => {
      const x = PL + step * index + step / 2
      const h = (row.count / maxCount) * innerH
      return {
        ...row,
        x,
        barX: x - barWidth / 2,
        barY: PT + innerH - h,
        h,
        lineY: PT + innerH - ((row.cumulative || 0) / maxCum) * innerH,
      }
    })
    return {
      W,
      H,
      PL,
      PR,
      PT,
      PB,
      innerW,
      innerH,
      bars,
      barWidth,
      maxCount,
      line: bars.map((bar) => `${bar.x},${bar.lineY}`).join(' '),
    }
  }, [view])

  const tagRows = useMemo(
    () =>
      [...view.tagMap.entries()]
        .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
        .slice(0, 8)
        .map(([tag, count]) => ({ tag, count, color: tagColors.get(tag) || '#2f6fdd' })),
    [view, tagColors],
  )

  const authorRows = useMemo(
    () =>
      [...view.authorMap.entries()]
        .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
        .slice(0, 8)
        .map(([name, count]) => ({ name, count })),
    [view],
  )

  const heatmap = useMemo(() => {
    const rows = [...view.tagMap.entries()]
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
      .slice(0, 8)
    const years = (view.years || []).map((entry) => entry.year)
    const counts = rows.map(([tag]) => {
      const row = view.matrix.get(tag)
      return years.map((year) => (row ? row.get(String(year)) ?? row.get(year) ?? 0 : 0))
    })
    const max = Math.max(1, ...counts.flat())
    const labelW = 96
    const cellW = 34
    const headerH = 22
    const rowH = 24
    const W = labelW + years.length * cellW + 8
    const H = headerH + rows.length * rowH + 4
    return { rows, years, counts, max, labelW, cellW, headerH, rowH, W, H }
  }, [view])

  const scatter = useMemo(() => {
    const points = scopedItems.map((item) => {
      const chars = notePlainText(item.note).length
      return {
        item,
        chars,
        links: item.links.length,
        color: statusMeta(item.status).color,
      }
    })
    const W = 620
    const H = 232
    const PL = 44
    const PR = 12
    const PT = 14
    const PB = 34
    const xMax = Math.max(500, Math.ceil(Math.max(0, ...points.map((point) => point.chars)) / 500) * 500)
    const yMax = Math.max(2, Math.max(0, ...points.map((point) => point.links)) + 1)
    const xScale = (value) => PL + (value / xMax) * (W - PL - PR)
    const yScale = (value) => PT + (1 - value / yMax) * (H - PT - PB)
    return {
      W,
      H,
      PL,
      PR,
      PT,
      PB,
      xMax,
      yMax,
      points: points.map((point) => ({
        ...point,
        cx: xScale(point.chars),
        cy: yScale(point.links),
      })),
      xScale,
      yScale,
    }
  }, [scopedItems])

  const invested = useMemo(
    () =>
      scopedItems
        .map((item) => {
          const chars = notePlainText(item.note).length
          const links = item.links.length
          const pdf = item.files.some((file) => file.kind === 'pdf')
          const score = Math.round(chars / 90 + links * 4 + (pdf ? 3 : 0))
          return { item, chars, links, pdf, score }
        })
        .sort((a, b) => b.score - a.score || b.chars - a.chars || a.item.key.localeCompare(b.item.key))
        .slice(0, 8),
    [scopedItems],
  )

  const maxInvested = Math.max(1, ...invested.map((row) => row.score))

  function openTag(tag) {
    dispatch({ type: 'SET_STATUS_FILTER', value: 'all' })
    dispatch({ type: 'SET_QUERY', value: '' })
    dispatch({ type: 'SET_TAG_FILTER', value: tag })
    dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
  }

  function openStatus(status) {
    dispatch({ type: 'SET_TAG_FILTER', value: '' })
    dispatch({ type: 'SET_QUERY', value: '' })
    dispatch({ type: 'SET_STATUS_FILTER', value: status })
    dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
  }

  function openAuthor(name) {
    dispatch({ type: 'SET_TAG_FILTER', value: '' })
    dispatch({ type: 'SET_STATUS_FILTER', value: 'all' })
    dispatch({ type: 'SET_QUERY', value: name })
    dispatch({ type: 'OPEN_PAGE', kind: 'overview' })
  }

  function openItem(key) {
    dispatch({ type: 'OPEN_ITEM', key })
  }

  const ringLength = 2 * Math.PI * 25

  return (
    <div
      className="app-page app-stats-page"
      style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f7f7f9)' }}
    >
      <div
        className="app-page-head"
        style={{ alignItems: 'flex-end', gap: 20, padding: '18px 22px 12px', flexWrap: 'wrap' }}
      >
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            LIBRARY INTELLIGENCE
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text, #3a3a41)', fontSize: 26, lineHeight: 1.2, fontWeight: 600 }}>
            {t('文献库统计', 'Library analytics')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 680, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '从资产覆盖、阅读状态、年度产出、主题结构到笔记深度与双链关系，快速判断本地书库的研究密度与缺口。',
              'Asset coverage, reading state, yearly output, topic structure, note depth and backlinks — a compact health check for the local library.',
            )}
          </p>
          <div style={{ ...MONO, display: 'flex', flexWrap: 'wrap', gap: 12, color: 'var(--faint, #9b9ba5)', fontSize: 11.1, marginTop: 2 }}>
            <span>{formatCount(view.total)} {t('篇文献', 'papers')}</span>
            <span>{formatCount(view.links)} {t('条双链', 'links')}</span>
            <span>{formatCount(view.noteChars)} {t('字笔记', 'note chars')}</span>
            <span>{t('数据集', 'Dataset')} · OpenLiteratureTest</span>
          </div>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 14 }}>
          <svg width="64" height="64" viewBox="0 0 64 64" role="img" aria-label={t('资料完整度评分', 'Library completeness score')}>
            <title>{t(`资料完整度 ${view.score} / 100`, `Library score ${view.score} / 100`)}</title>
            <circle cx="32" cy="32" r="25" fill="none" stroke="var(--border, #dcdce2)" strokeWidth="5" />
            <circle
              cx="32"
              cy="32"
              r="25"
              fill="none"
              stroke="var(--accent, #2f6fdd)"
              strokeWidth="5"
              strokeLinecap="round"
              strokeDasharray={`${(view.score / 100) * ringLength} ${ringLength}`}
              transform="rotate(-90 32 32)"
            />
            <text x="32" y="35" textAnchor="middle" fill="var(--text, #3a3a41)" fontSize="13" fontWeight="600">
              {view.score}
            </text>
          </svg>
          <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'flex-end', gap: 3 }}>
            <span style={{ ...SECTION_LABEL }}>{t('资料完整度', 'LIBRARY SCORE')}</span>
            <span style={{ color: 'var(--text, #3a3a41)', fontSize: 16.3, fontWeight: 600 }}>
              {t('评分', 'Score')} {view.score} / 100
            </span>
            <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 12.4 }}>
              · {formatCount(view.total)} {t('篇样本', 'papers sampled')}
            </span>
          </div>
        </div>
      </div>

      <div className="app-stats-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 28px' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap', marginBottom: 14 }}>
          <span style={{ ...SECTION_LABEL, marginRight: 2 }}>{t('范围', 'SCOPE')}</span>
          {SCOPES.map((entry) => {
            const count =
              entry.id === 'all'
                ? state.items.length
                : entry.id === 'year'
                  ? state.items.filter((item) => {
                      const stamp = new Date(String(item.added || item.year || '').replace(' ', 'T')).getTime()
                      return Number.isFinite(stamp) && stamp >= yearCutoff
                    }).length
                  : state.items.filter((item) => item.status === entry.id).length
            const active = scope === entry.id
            return (
              <button
                key={entry.id}
                type="button"
                className={`app-pill ${active ? 'active' : ''}`}
                title={entry.id === 'year' ? t('以库内最新入库日期为基准的最近 12 个月', 'Last 12 months relative to the newest library entry') : undefined}
                onClick={() => setScope(entry.id)}
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: 6,
                  height: 26,
                  padding: '0 10px',
                  borderRadius: 999,
                  border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #dcdce2)'}`,
                  background: active ? 'var(--accent, #2f6fdd)' : 'var(--panel, #ffffff)',
                  color: active ? 'var(--bg, #f7f7f9)' : 'var(--muted, #6e6e78)',
                  fontSize: 12.4,
                  cursor: 'pointer',
                }}
              >
                {t(entry.zh, entry.en)}
                <span style={{ ...MONO, fontSize: 10.4, opacity: 0.7 }}>{count}</span>
              </button>
            )
          })}
          <span style={{ marginLeft: 'auto', ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
            {t('按当前范围实时重算', 'Recomputed for this scope')}
          </span>
        </div>

        <div
          className="app-stat-grid"
          style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(128px, 1fr))', gap: 10, marginBottom: 12 }}
        >
          {kpis.map((kpi) => (
            <div key={kpi.id} className="app-card app-stat-card" style={{ ...CARD, display: 'flex', flexDirection: 'column', gap: 7, position: 'relative', overflow: 'hidden' }}>
              <span style={{ position: 'absolute', inset: '0 auto 0 0', width: 3, background: kpi.tint, opacity: 0.85 }} />
              <div style={{ display: 'flex', alignItems: 'center', gap: 6, color: 'var(--faint, #9b9ba5)' }}>
                <Icon name={kpi.icon} size={11} className="app-accent-icon" />
                <span style={{ ...SECTION_LABEL }}>{kpi.label}</span>
              </div>
              <div style={{ display: 'flex', alignItems: 'baseline', gap: 4 }}>
                <strong style={{ color: 'var(--text, #3a3a41)', fontSize: 25, lineHeight: 1.05, fontWeight: 600, letterSpacing: '-0.02em' }}>
                  {kpi.value}
                </strong>
              </div>
              <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 11.7, lineHeight: 1.4 }}>{kpi.sub}</span>
            </div>
          ))}
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(320px, 1fr))', gap: 12, marginBottom: 12 }}>
          <section className="app-card" style={CARD}>
            <ChartTitle badge={`${percent(view.coverage.pdf + view.coverage.notes + view.coverage.abstract + view.coverage.doi + view.coverage.tags + view.coverage.authors + view.coverage.links, view.total * 7)}%`} hint={t('资产与元数据覆盖', 'Assets & metadata')}>
              {t('覆盖度', 'Coverage')}
            </ChartTitle>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
              {coverage.map((row) => {
                const value = percent(row.value, view.total)
                return (
                  <div key={row.id} style={{ display: 'grid', gridTemplateColumns: '86px minmax(0, 1fr) 44px', alignItems: 'center', gap: 8 }}>
                    <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 12.4 }}>{row.label}</span>
                    <span style={{ height: 6, borderRadius: 999, background: 'var(--bg, #f7f7f9)', overflow: 'hidden' }}>
                      <span style={{ display: 'block', width: `${value}%`, height: '100%', borderRadius: 999, background: 'var(--accent, #2f6fdd)', opacity: row.opacity }} />
                    </span>
                    <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 11.1, textAlign: 'right' }}>
                      {formatCount(row.value)} · {value}%
                    </span>
                  </div>
                )
              })}
            </div>
          </section>

          <section className="app-card" style={CARD}>
            <ChartTitle badge={formatCount(view.total)} hint={t('点击状态筛选总览', 'Click a state to filter')}>
              {t('阅读状态', 'Reading state')}
            </ChartTitle>
            <div style={{ display: 'flex', height: 12, borderRadius: 999, overflow: 'hidden', background: 'var(--bg, #f7f7f9)', marginBottom: 12 }}>
              {statusRows.map((row) =>
                row.count ? (
                  <span
                    key={row.key}
                    title={`${row.label} · ${formatCount(row.count)}`}
                    style={{ width: `${(row.count / Math.max(1, view.total)) * 100}%`, height: '100%', background: row.color }}
                  />
                ) : null,
              )}
            </div>
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: '3px 10px' }}>
              {statusRows.map((row) => (
                <button
                  key={row.key}
                  type="button"
                  onClick={() => openStatus(row.key)}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 6,
                    padding: '4px 5px',
                    border: 0,
                    borderRadius: 4,
                    background: 'transparent',
                    color: 'var(--text, #3a3a41)',
                    fontSize: 12.4,
                    textAlign: 'left',
                    cursor: 'pointer',
                  }}
                >
                  <i style={{ width: 7, height: 7, borderRadius: 999, background: row.color, flex: '0 0 auto' }} />
                  <span style={{ flex: 1 }}>{row.label}</span>
                  <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{row.count}</span>
                  <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 10.4, width: 30, textAlign: 'right' }}>{row.share}%</span>
                </button>
              ))}
            </div>
          </section>
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1.6fr) minmax(240px, 1fr)', gap: 12, marginBottom: 12 }}>
          <section className="app-card" style={CARD}>
            <ChartTitle badge={t('按发表年份', 'By publication year')} hint={`${yearChart.bars.length} ${t('个区间', 'buckets')}`}>
              {t('年度产出与累计增长', 'Publication timeline')}
            </ChartTitle>
            <svg
              viewBox={`0 0 ${yearChart.W} ${yearChart.H}`}
              style={{ display: 'block', width: '100%', height: 196 }}
              role="img"
              aria-label={t('年度产出柱状图与累计折线', 'Yearly output bars and cumulative line')}
            >
              <title>{t('年度文献产出与累计增长', 'Yearly output and cumulative growth')}</title>
              {[0, 0.25, 0.5, 0.75, 1].map((ratio) => {
                const y = yearChart.PT + yearChart.innerH * ratio
                return (
                  <g key={ratio}>
                    <line
                      x1={yearChart.PL}
                      x2={yearChart.W - yearChart.PR}
                      y1={y}
                      y2={y}
                      stroke="var(--border, #dcdce2)"
                      strokeWidth="0.6"
                      strokeDasharray={ratio === 1 ? '0' : '2 4'}
                    />
                    <text
                      x={yearChart.PL - 6}
                      y={y + 2.5}
                      textAnchor="end"
                      fill="var(--faint, #9b9ba5)"
                      fontSize="7"
                      fontFamily="var(--mono, monospace)"
                    >
                      {Math.round(yearChart.maxCount * (1 - ratio))}
                    </text>
                  </g>
                )
              })}
              {yearChart.bars.map((bar) => (
                <g key={`bar-${bar.year}`}>
                  <rect
                    x={bar.barX}
                    y={bar.barY}
                    width={yearChart.barWidth}
                    height={Math.max(1, bar.h)}
                    rx="2"
                    fill="var(--accent, #2f6fdd)"
                    fillOpacity="0.8"
                  >
                    <title>{`${bar.year}: ${bar.count} ${t('篇', 'papers')}`}</title>
                  </rect>
                  <text
                    x={bar.x}
                    y={bar.barY - 4}
                    textAnchor="middle"
                    fill="var(--muted, #6e6e78)"
                    fontSize="7.5"
                    fontFamily="var(--mono, monospace)"
                  >
                    {bar.count}
                  </text>
                  <text
                    x={bar.x}
                    y={yearChart.H - 10}
                    textAnchor="middle"
                    fill="var(--faint, #9b9ba5)"
                    fontSize="7"
                    fontFamily="var(--mono, monospace)"
                  >
                    {bar.year}
                  </text>
                </g>
              ))}
              <polyline
                points={yearChart.line}
                fill="none"
                stroke="var(--muted, #6e6e78)"
                strokeWidth="1.2"
                strokeDasharray="4 3"
                strokeLinejoin="round"
              />
              {yearChart.bars.map((bar) => (
                <circle key={`dot-${bar.year}`} cx={bar.x} cy={bar.lineY} r="2" fill="var(--panel, #ffffff)" stroke="var(--muted, #6e6e78)" strokeWidth="1">
                  <title>{`${t('累计', 'Cumulative')} ${bar.cumulative}`}</title>
                </circle>
              ))}
            </svg>
            <div style={{ display: 'flex', alignItems: 'center', gap: 14, marginTop: 6, color: 'var(--faint, #9b9ba5)', fontSize: 10.4, ...MONO }}>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                <i style={{ width: 8, height: 8, borderRadius: 2, background: 'var(--accent, #2f6fdd)', display: 'inline-block' }} />
                {t('当年新增', 'Added that year')}
              </span>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                <i style={{ width: 12, height: 0, borderTop: '1.2px dashed var(--muted, #6e6e78)', display: 'inline-block' }} />
                {t('累计文献', 'Cumulative')}
              </span>
            </div>
          </section>

          <section className="app-card" style={CARD}>
            <ChartTitle badge={`${formatCount(view.tags)}`} hint={t('点击标签筛选', 'Click to filter')}>
              {t('主题标签分布', 'Topic tags')}
            </ChartTitle>
            {tagRows.length === 0 ? (
              <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>{t('还没有标签。', 'No tags yet.')}</p>
            ) : (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                {tagRows.map((row) => (
                  <button
                    key={row.tag}
                    type="button"
                    onClick={() => openTag(row.tag)}
                    title={`${row.tag} · ${row.count}`}
                    style={{
                      display: 'grid',
                      gridTemplateColumns: 'minmax(0, 1fr) 34px',
                      alignItems: 'center',
                      gap: 8,
                      padding: '5px 6px',
                      border: 0,
                      borderRadius: 5,
                      background: 'transparent',
                      cursor: 'pointer',
                      textAlign: 'left',
                    }}
                  >
                    <span style={{ position: 'relative', display: 'flex', alignItems: 'center', gap: 7, minWidth: 0 }}>
                      <span style={{ position: 'absolute', left: 0, top: 0, bottom: 0, width: `${(row.count / Math.max(1, tagRows[0].count)) * 100}%`, background: `${row.color}14`, borderRadius: 4 }} />
                      <i style={{ width: 7, height: 7, borderRadius: 2, background: row.color, position: 'relative', flex: '0 0 auto' }} />
                      <span style={{ position: 'relative', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', color: 'var(--text, #3a3a41)', fontSize: 13 }}>
                        {row.tag}
                      </span>
                    </span>
                    <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.1, textAlign: 'right' }}>{row.count}</span>
                  </button>
                ))}
              </div>
            )}
          </section>
        </div>

        <section className="app-card" style={{ ...CARD, marginBottom: 12 }}>
          <ChartTitle badge={`${heatmap.rows.length} × ${heatmap.years.length}`} hint={t('主题随时间的活跃度', 'Topic activity over time')}>
            {t('标签 × 年份矩阵', 'Tag by year matrix')}
          </ChartTitle>
          {heatmap.rows.length === 0 || heatmap.years.length === 0 ? (
            <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>{t('暂无足够数据绘制矩阵。', 'Not enough data for the matrix.')}</p>
          ) : (
            <>
              <div style={{ overflowX: 'auto' }}>
                <svg
                  viewBox={`0 0 ${heatmap.W} ${heatmap.H}`}
                  style={{ display: 'block', width: '100%', minWidth: Math.min(680, heatmap.W), height: 'auto' }}
                  role="img"
                  aria-label={t('标签与年份热力图', 'Tag by year heatmap')}
                >
                  <title>{t('标签 × 年份热力矩阵', 'Tag by year heatmap')}</title>
                  {heatmap.years.map((year, column) => (
                    <text
                      key={year}
                      x={heatmap.labelW + column * heatmap.cellW + heatmap.cellW / 2}
                      y={14}
                      textAnchor="middle"
                      fill="var(--faint, #9b9ba5)"
                      fontSize="7"
                      fontFamily="var(--mono, monospace)"
                    >
                      {year}
                    </text>
                  ))}
                  {heatmap.rows.map((entry, rowIndex) => {
                    const [tag] = entry
                    const y = heatmap.headerH + rowIndex * heatmap.rowH
                    return (
                      <g key={tag}>
                        <title>{tag}</title>
                        <text
                          x={heatmap.labelW - 8}
                          y={y + 15}
                          textAnchor="end"
                          fill="var(--text, #3a3a41)"
                          fontSize="8.5"
                          fontFamily="var(--mono, monospace)"
                        >
                          {truncate(tag, 14)}
                        </text>
                        {heatmap.years.map((year, column) => {
                          const count = heatmap.counts[rowIndex][column]
                          const ratio = count / heatmap.max
                          return (
                            <rect
                              key={`${tag}-${year}`}
                              x={heatmap.labelW + column * heatmap.cellW + 2}
                              y={y + 2}
                              width={heatmap.cellW - 4}
                              height={heatmap.rowH - 5}
                              rx="2"
                              fill={count ? 'var(--accent, #2f6fdd)' : 'var(--bg, #f7f7f9)'}
                              fillOpacity={count ? 0.14 + ratio * 0.82 : 1}
                              stroke="var(--panel, #ffffff)"
                              strokeWidth="1"
                            >
                              <title>{`${tag} · ${year}: ${count} ${t('篇', 'papers')}`}</title>
                            </rect>
                          )
                        })}
                      </g>
                    )
                  })}
                </svg>
              </div>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', gap: 5, marginTop: 6, color: 'var(--faint, #9b9ba5)', fontSize: 9.8, ...MONO }}>
                <span>{t('低', 'LOW')}</span>
                {[0.14, 0.32, 0.5, 0.68, 0.86].map((opacity) => (
                  <i key={opacity} style={{ width: 12, height: 8, borderRadius: 2, background: 'var(--accent, #2f6fdd)', opacity }} />
                ))}
                <span>{t('高', 'HIGH')}</span>
              </div>
            </>
          )}
        </section>

        <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1.45fr) minmax(260px, 1fr)', gap: 12, marginBottom: 12 }}>
          <section className="app-card" style={CARD}>
            <ChartTitle badge={formatCount(scopedItems.length)} hint={t('点击圆点打开条目', 'Click a dot to open')}>
              {t('笔记深度 × 双链连接', 'Note depth × connections')}
            </ChartTitle>
            {scatter.points.length === 0 ? (
              <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>{t('当前范围没有条目。', 'No papers in this scope.')}</p>
            ) : (
              <svg
                viewBox={`0 0 ${scatter.W} ${scatter.H}`}
                style={{ display: 'block', width: '100%', height: 232 }}
                role="img"
                aria-label={t('笔记字数与双链数量散点图', 'Note length versus links scatter plot')}
              >
                <title>{t('笔记深度与双链连接散点图', 'Note depth vs backlinks scatter plot')}</title>
                {[0, 0.5, 1].map((ratio) => {
                  const y = scatter.PT + (scatter.H - scatter.PT - scatter.PB) * ratio
                  return (
                    <g key={`h-${ratio}`}>
                      <line
                        x1={scatter.PL}
                        x2={scatter.W - scatter.PR}
                        y1={y}
                        y2={y}
                        stroke="var(--border, #dcdce2)"
                        strokeWidth="0.6"
                        strokeDasharray="2 4"
                      />
                      <text
                        x={scatter.PL - 7}
                        y={y + 2.5}
                        textAnchor="end"
                        fill="var(--faint, #9b9ba5)"
                        fontSize="7"
                        fontFamily="var(--mono, monospace)"
                      >
                        {Math.round(scatter.yMax * (1 - ratio))}
                      </text>
                    </g>
                  )
                })}
                {[0, 0.5, 1].map((ratio) => {
                  const x = scatter.PL + (scatter.W - scatter.PL - scatter.PR) * ratio
                  return (
                    <line
                      key={`v-${ratio}`}
                      x1={x}
                      x2={x}
                      y1={scatter.PT}
                      y2={scatter.H - scatter.PB}
                      stroke="var(--border, #dcdce2)"
                      strokeWidth="0.6"
                      strokeDasharray="2 4"
                    />
                  )
                })}
                {scatter.points.map((point) => (
                  <g
                    key={point.item.key}
                    role="button"
                    tabIndex={0}
                    style={{ cursor: 'pointer' }}
                    onClick={() => openItem(point.item.key)}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter' || event.key === ' ') {
                        event.preventDefault()
                        openItem(point.item.key)
                      }
                    }}
                  >
                    <circle
                      cx={point.cx}
                      cy={point.cy}
                      r="5.5"
                      fill={point.color}
                      fillOpacity="0.82"
                      stroke="var(--panel, #ffffff)"
                      strokeWidth="1.2"
                    >
                      <title>{`${point.item.title} · ${formatCount(point.chars)} ${t('字', 'chars')} · ${point.links} ${t('条双链', 'links')}`}</title>
                    </circle>
                  </g>
                ))}
                <text
                  x={scatter.PL + (scatter.W - scatter.PL - scatter.PR) / 2}
                  y={scatter.H - 8}
                  textAnchor="middle"
                  fill="var(--faint, #9b9ba5)"
                  fontSize="7.5"
                  fontFamily="var(--mono, monospace)"
                >
                  {t('笔记字数 →', 'NOTE CHARS →')}
                </text>
                <text
                  x={10}
                  y={scatter.PT + (scatter.H - scatter.PT - scatter.PB) / 2}
                  textAnchor="middle"
                  fill="var(--faint, #9b9ba5)"
                  fontSize="7.5"
                  fontFamily="var(--mono, monospace)"
                  transform={`rotate(-90 10 ${scatter.PT + (scatter.H - scatter.PT - scatter.PB) / 2})`}
                >
                  {t('↑ 双链数', '↑ LINKS')}
                </text>
                <text x={scatter.PL} y={scatter.H - 20} fill="var(--faint, #9b9ba5)" fontSize="7" fontFamily="var(--mono, monospace)">
                  0
                </text>
                <text x={scatter.PL + (scatter.W - scatter.PL - scatter.PR) / 2} y={scatter.H - 20} textAnchor="middle" fill="var(--faint, #9b9ba5)" fontSize="7" fontFamily="var(--mono, monospace)">
                  {formatCount(scatter.xMax / 2)}
                </text>
                <text x={scatter.W - scatter.PR} y={scatter.H - 20} textAnchor="end" fill="var(--faint, #9b9ba5)" fontSize="7" fontFamily="var(--mono, monospace)">
                  {formatCount(scatter.xMax)}
                </text>
              </svg>
            )}
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 10, marginTop: 4 }}>
              {STATUS_ORDER.map((key) => {
                const meta = statusMeta(key)
                const count = scopedItems.filter((item) => item.status === key).length
                return (
                  <span key={key} style={{ display: 'inline-flex', alignItems: 'center', gap: 4, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                    <i style={{ width: 6, height: 6, borderRadius: 999, background: meta.color, opacity: count ? 1 : 0.25 }} />
                    {t(meta.zh, meta.en)} {count}
                  </span>
                )
              })}
            </div>
          </section>

          <section className="app-card" style={CARD}>
            <ChartTitle badge={`${formatCount(view.authors)}`} hint={t('点击作者搜索', 'Click to search')}>
              {t('高频作者', 'Frequent authors')}
            </ChartTitle>
            {authorRows.length === 0 ? (
              <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>{t('还没有作者信息。', 'No author data yet.')}</p>
            ) : (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                {authorRows.map((row) => (
                  <button
                    key={row.name}
                    type="button"
                    onClick={() => openAuthor(row.name)}
                    title={`${row.name} · ${row.count}`}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: 8,
                      padding: '5px 4px',
                      border: 0,
                      borderRadius: 5,
                      background: 'transparent',
                      cursor: 'pointer',
                      textAlign: 'left',
                    }}
                  >
                    <span
                      style={{
                        ...MONO,
                        display: 'inline-flex',
                        alignItems: 'center',
                        justifyContent: 'center',
                        width: 20,
                        height: 20,
                        borderRadius: 999,
                        background: 'var(--bg, #f7f7f9)',
                        border: '1px solid var(--border, #dcdce2)',
                        color: 'var(--muted, #6e6e78)',
                        fontSize: 9.1,
                        flex: '0 0 auto',
                      }}
                    >
                      {initials(row.name)}
                    </span>
                    <span style={{ flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', color: 'var(--text, #3a3a41)', fontSize: 12.4 }}>
                      {row.name}
                    </span>
                    <span style={{ width: 54, height: 4, borderRadius: 999, background: 'var(--bg, #f7f7f9)', overflow: 'hidden', flex: '0 0 auto' }}>
                      <span style={{ display: 'block', width: `${(row.count / Math.max(1, authorRows[0].count)) * 100}%`, height: '100%', background: 'var(--accent, #2f6fdd)', opacity: 0.62 }} />
                    </span>
                    <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 10.4, width: 22, textAlign: 'right' }}>{row.count}</span>
                  </button>
                ))}
              </div>
            )}
          </section>
        </div>

        <section className="app-card" style={CARD}>
          <ChartTitle badge="TOP 8" hint={t('笔记字数 + 双链数 + 资产完整度', 'Note chars + links + assets')}>
            {t('高投入文献', 'Most-invested papers')}
          </ChartTitle>
          {invested.length === 0 ? (
            <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>{t('当前范围没有条目。', 'No papers in this scope.')}</p>
          ) : (
            <div>
              <div
                style={{
                  ...MONO,
                  display: 'grid',
                  gridTemplateColumns: '24px minmax(0, 1fr) 54px 72px 52px 96px',
                  gap: 8,
                  padding: '4px 6px',
                  color: 'var(--faint, #9b9ba5)',
                  fontSize: 9.8,
                  borderBottom: '1px solid var(--border, #dcdce2)',
                }}
              >
                <span>#</span>
                <span>{t('文献 / 年份', 'PAPER / YEAR')}</span>
                <span style={{ textAlign: 'right' }}>{t('笔记', 'NOTES')}</span>
                <span style={{ textAlign: 'right' }}>{t('双链', 'LINKS')}</span>
                <span style={{ textAlign: 'right' }}>{t('投入', 'SCORE')}</span>
                <span>{t('相对强度', 'RELATIVE')}</span>
              </div>
              {invested.map((row, index) => {
                const meta = statusMeta(row.item.status)
                return (
                  <button
                    key={row.item.key}
                    type="button"
                    onClick={() => openItem(row.item.key)}
                    title={row.item.title}
                    style={{
                      display: 'grid',
                      gridTemplateColumns: '24px minmax(0, 1fr) 54px 72px 52px 96px',
                      alignItems: 'center',
                      gap: 8,
                      width: '100%',
                      padding: '7px 6px',
                      border: 0,
                      borderBottom: '1px solid var(--border, #dcdce2)',
                      background: 'transparent',
                      color: 'var(--text, #3a3a41)',
                      textAlign: 'left',
                      cursor: 'pointer',
                    }}
                  >
                    <span style={{ ...MONO, color: index === 0 ? 'var(--accent, #2f6fdd)' : 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>
                      {String(index + 1).padStart(2, '0')}
                    </span>
                    <span style={{ display: 'flex', alignItems: 'center', gap: 7, minWidth: 0 }}>
                      <i style={{ width: 6, height: 6, borderRadius: 999, background: meta.color, flex: '0 0 auto' }} />
                      <i style={{ width: 4, height: 13, borderRadius: 1, background: typeColor(row.item.type), flex: '0 0 auto' }} />
                      <span style={{ minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontSize: 13 }}>
                        {row.item.title}
                      </span>
                      <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 10.4, flex: '0 0 auto' }}>{row.item.year}</span>
                    </span>
                    <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.1, textAlign: 'right' }}>{formatCount(row.chars)}</span>
                    <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.1, textAlign: 'right' }}>{row.links}</span>
                    <span style={{ ...MONO, color: 'var(--text, #3a3a41)', fontSize: 11.1, textAlign: 'right' }}>{row.score}</span>
                    <span style={{ height: 5, borderRadius: 999, background: 'var(--bg, #f7f7f9)', overflow: 'hidden' }}>
                      <span style={{ display: 'block', width: `${(row.score / maxInvested) * 100}%`, height: '100%', background: 'var(--accent, #2f6fdd)', opacity: 0.72 }} />
                    </span>
                  </button>
                )
              })}
            </div>
          )}
        </section>
      </div>
    </div>
  )
}
