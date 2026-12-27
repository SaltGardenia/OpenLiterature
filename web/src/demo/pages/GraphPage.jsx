import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { STATUS_ORDER, creatorLine, formatCount, statusMeta } from '../data'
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

const SVG_W = 1000
const SVG_H = 700
const DEFAULT_GRAPH = {
  arrows: false,
  textOpacity: 1,
  nodeScale: 1,
  linkWidth: 1,
  center: 0.52,
  repel: 10,
  attract: 1,
  distance: 250,
}

function clamp(value, min, max) {
  return Math.min(max, Math.max(min, value))
}

function hashString(value) {
  let hash = 2166136261
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index)
    hash = Math.imul(hash, 16777619)
  }
  return hash >>> 0
}

function truncate(text, limit) {
  if (!text) return ''
  return text.length > limit ? `${text.slice(0, limit - 1)}…` : text
}

function pairId(a, b) {
  return a < b ? `${a}|${b}` : `${b}|${a}`
}

function buildGraph(items) {
  const byKey = new Map(items.map((item) => [item.key, item]))
  const byLowerKey = new Map(items.map((item) => [item.key.toLowerCase(), item.key]))
  const byTitle = new Map(items.map((item) => [item.title.toLowerCase(), item.key]))
  const edges = new Map()
  const directed = new Map()
  let unresolved = 0

  function resolve(value) {
    if (!value) return null
    if (typeof value === 'object') {
      if (value.key && byKey.has(value.key)) return value.key
      if (value.key && byLowerKey.has(String(value.key).toLowerCase())) return byLowerKey.get(String(value.key).toLowerCase())
      if (value.title && byTitle.has(String(value.title).toLowerCase())) return byTitle.get(String(value.title).toLowerCase())
      if (value.label && byTitle.has(String(value.label).toLowerCase())) return byTitle.get(String(value.label).toLowerCase())
      return null
    }
    const text = String(value)
    if (byKey.has(text)) return text
    const lower = text.toLowerCase()
    if (byLowerKey.has(lower)) return byLowerKey.get(lower)
    if (byTitle.has(lower)) return byTitle.get(lower)
    return null
  }

  function addEdge(source, target) {
    if (!source || !target || source === target) return
    if (!byKey.has(source) || !byKey.has(target)) {
      unresolved += 1
      return
    }
    const directedId = `${source}->${target}`
    if (!directed.has(directedId)) directed.set(directedId, { id: directedId, source, target })
    const id = pairId(source, target)
    if (!edges.has(id)) edges.set(id, { id, source, target })
  }

  for (const item of items) {
    for (const link of item.links || []) {
      const target = resolve(link)
      if (target) addEdge(item.key, target)
      else unresolved += 1
    }
    for (const backlink of item.backlinks || []) {
      const source = resolve(backlink)
      if (source) addEdge(source, item.key)
      else unresolved += 1
    }
  }

  return {
    nodes: items.map((item) => ({
      key: item.key,
      title: item.title,
      year: item.year,
      status: item.status,
      tags: item.tags,
      creators: item.creators,
      creatorCount: item.creatorCount,
    })),
    edges: [...edges.values()],
    directed: [...directed.values()],
    unresolved,
  }
}

function layoutGraph(nodes, edges, forces) {
  const count = nodes.length
  if (!count) return nodes

  const goldenAngle = 2.3999631
  const positions = nodes.map((node, index) => {
    const noise = hashString(node.key) / 4294967295
    const angle = index * goldenAngle + noise * 0.8
    const radius = count <= 10 ? 0.18 : 0.06 + 0.32 * Math.sqrt((index + 0.5) / count)
    return [0.5 + radius * Math.cos(angle), 0.5 + radius * Math.sin(angle)]
  })

  const indexOf = new Map(nodes.map((node, index) => [node.key, index]))
  const pairs = edges
    .map((edge) => [indexOf.get(edge.source), indexOf.get(edge.target)])
    .filter(([a, b]) => Number.isInteger(a) && Number.isInteger(b) && a !== b)

  const ideal = (0.55 / Math.sqrt(Math.max(1, count))) * Math.min(2, Math.max(0.25, forces.distance / 250))
  const repel = Math.max(0, forces.repel) * 0.00022
  const attract = Math.max(0, forces.attract) * 0.0042
  const center = Math.max(0, forces.center) * 0.01346

  for (let step = 0; step < 300; step += 1) {
    const displacement = nodes.map(() => [0, 0])

    for (let i = 0; i < count; i += 1) {
      for (let j = i + 1; j < count; j += 1) {
        const dx = positions[i][0] - positions[j][0]
        const dy = positions[i][1] - positions[j][1]
        const distance = Math.max(0.001, Math.sqrt(dx * dx + dy * dy))
        const force = ((ideal * ideal) / distance) * repel
        const ux = dx / distance
        const uy = dy / distance
        displacement[i][0] += ux * force
        displacement[i][1] += uy * force
        displacement[j][0] -= ux * force
        displacement[j][1] -= uy * force
      }
    }

    for (const [a, b] of pairs) {
      const dx = positions[a][0] - positions[b][0]
      const dy = positions[a][1] - positions[b][1]
      const distance = Math.max(0.001, Math.sqrt(dx * dx + dy * dy))
      const force = ((distance * distance) / ideal) * attract
      const ux = dx / distance
      const uy = dy / distance
      displacement[a][0] -= ux * force
      displacement[a][1] -= uy * force
      displacement[b][0] += ux * force
      displacement[b][1] += uy * force
    }

    for (let i = 0; i < count; i += 1) {
      displacement[i][0] += (0.5 - positions[i][0]) * center
      displacement[i][1] += (0.5 - positions[i][1]) * center
      positions[i][0] = clamp(positions[i][0] + displacement[i][0], 0.07, 0.93)
      positions[i][1] = clamp(positions[i][1] + displacement[i][1], 0.08, 0.92)
    }
  }

  return nodes.map((node, index) => ({
    ...node,
    x: positions[index][0],
    y: positions[index][1],
  }))
}

function Toggle({ checked, onChange, label }) {
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
      <span style={{ flex: 1, color: 'var(--text, #3a3a41)', fontSize: 12.4 }}>{label}</span>
      <button
        type="button"
        className={`app-graph-toggle ${checked ? 'on' : ''}`}
        aria-pressed={checked}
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
    </div>
  )
}

function Slider({ label, value, display, min, max, step, onChange }) {
  return (
    <label style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
      <span style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
        <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 11.7 }}>{label}</span>
        <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{display}</span>
      </span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={label}
        onChange={(event) => onChange(Number(event.target.value))}
        style={{ width: '100%', accentColor: 'var(--accent, #2f6fdd)', height: 14, margin: 0 }}
      />
    </label>
  )
}

export default function GraphPage() {
  const { state, dispatch, t } = useDemo()
  const [filterMode, setFilterMode] = useState('all')
  const [hoverId, setHoverId] = useState(null)
  const [zoom, setZoom] = useState(1)
  const [pan, setPan] = useState({ x: 0, y: 0 })
  const [dragging, setDragging] = useState(false)
  const svgRef = useRef(null)
  const dragRef = useRef(null)
  const zoomRef = useRef(1)
  const panRef = useRef({ x: 0, y: 0 })

  zoomRef.current = zoom
  panRef.current = pan

  const fullGraph = useMemo(() => buildGraph(state.items), [state.items])

  const shouldUseTag = filterMode === 'tag' && Boolean(state.tagFilter)
  const activeNodes = useMemo(() => {
    if (filterMode === 'important') return fullGraph.nodes.filter((node) => node.status === 'important')
    if (shouldUseTag) return fullGraph.nodes.filter((node) => node.tags.includes(state.tagFilter))
    return fullGraph.nodes
  }, [fullGraph, filterMode, shouldUseTag, state.tagFilter])

  const activeGraph = useMemo(() => {
    const allowed = new Set(activeNodes.map((node) => node.key))
    const edges = fullGraph.edges.filter((edge) => allowed.has(edge.source) && allowed.has(edge.target))
    const degree = new Map()
    for (const edge of edges) {
      degree.set(edge.source, (degree.get(edge.source) || 0) + 1)
      degree.set(edge.target, (degree.get(edge.target) || 0) + 1)
    }
    const nodes = activeNodes
      .map((node) => ({ ...node, degree: degree.get(node.key) || 0 }))
      .sort((a, b) => a.key.localeCompare(b.key))
    const directedEdges = fullGraph.directed.filter((edge) => allowed.has(edge.source) && allowed.has(edge.target))
    return { nodes, edges, directedEdges }
  }, [activeNodes, fullGraph])

  const layout = useMemo(
    () => layoutGraph(activeGraph.nodes, activeGraph.edges, state.graph),
    [activeGraph, state.graph.center, state.graph.repel, state.graph.attract, state.graph.distance],
  )

  const layoutMap = useMemo(() => new Map(layout.map((node) => [node.key, node])), [layout])
  const hoverNode = hoverId ? layoutMap.get(hoverId) : null
  const focusNode = layoutMap.get(state.selectedId) || layout[0] || null
  const centers = useMemo(
    () => [...layout].sort((a, b) => b.degree - a.degree || a.title.localeCompare(b.title)).slice(0, 8),
    [layout],
  )

  const focusConnections = useMemo(() => {
    if (!focusNode) return []
    return activeGraph.edges
      .filter((edge) => edge.source === focusNode.key || edge.target === focusNode.key)
      .map((edge) => {
        const outgoing = edge.source === focusNode.key
        const other = layoutMap.get(outgoing ? edge.target : edge.source)
        return other ? { node: other, outgoing } : null
      })
      .filter(Boolean)
      .sort((a, b) => b.node.degree - a.node.degree || a.node.title.localeCompare(b.node.title))
  }, [activeGraph, focusNode, layoutMap])

  function zoomBy(delta) {
    const current = zoomRef.current
    const next = clamp(Math.round((current + delta) * 100) / 100, 0.4, 2.6)
    if (next === current) return
    const ratio = next / current
    const origin = panRef.current
    setZoom(next)
    setPan({
      x: SVG_W / 2 - (SVG_W / 2 - origin.x) * ratio,
      y: SVG_H / 2 - (SVG_H / 2 - origin.y) * ratio,
    })
  }

  useEffect(() => {
    const element = svgRef.current
    if (!element) return undefined
    function handleWheel(event) {
      event.preventDefault()
      zoomBy(event.deltaY > 0 ? -0.08 : 0.08)
    }
    element.addEventListener('wheel', handleWheel, { passive: false })
    return () => element.removeEventListener('wheel', handleWheel)
  }, [])

  function resetView() {
    setZoom(1)
    setPan({ x: 0, y: 0 })
  }

  function startPan(event) {
    if (event.button !== 0) return
    if (event.target.closest && event.target.closest('[data-graph-node]')) return
    event.currentTarget.setPointerCapture?.(event.pointerId)
    dragRef.current = { clientX: event.clientX, clientY: event.clientY, panX: pan.x, panY: pan.y }
    setDragging(true)
  }

  function movePan(event) {
    if (!dragRef.current) return
    const rect = svgRef.current?.getBoundingClientRect()
    if (!rect) return
    const scale = SVG_W / rect.width / zoomRef.current
    setPan({
      x: dragRef.current.panX + (event.clientX - dragRef.current.clientX) * scale,
      y: dragRef.current.panY + (event.clientY - dragRef.current.clientY) * scale,
    })
  }

  function endPan(event) {
    if (!dragRef.current) return
    dragRef.current = null
    setDragging(false)
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId)
    }
  }

  const selectedId = state.selectedId
  const arrowId = 'app-graph-arrowhead'
  const radiusOf = (node) => clamp((5 + Math.sqrt(node.degree) * 3) * state.graph.nodeScale, 3.5, 26)

  return (
    <div
      className="app-page app-graph-page"
      style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f7f7f9)' }}
    >
      <div className="app-page-head" style={{ alignItems: 'flex-end', gap: 18, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            KNOWLEDGE GRAPH
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text, #3a3a41)', fontSize: 26, lineHeight: 1.2, fontWeight: 600 }}>
            {t('双链关系图', 'Backlink graph')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 700, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '节点是文献，连线来自笔记与元数据中的双向链接。节点大小按连接数，颜色按阅读状态；点击节点打开条目。',
              'Nodes are papers, edges come from wikilinks and metadata. Size follows degree, colour follows reading state; click a node to open it.',
            )}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', flexDirection: 'column', alignItems: 'flex-end', gap: 8 }}>
          <div style={{ ...MONO, display: 'flex', alignItems: 'center', gap: 10, color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>
            <span>{formatCount(layout.length)} {t('个节点', 'NODES')}</span>
            <span>·</span>
            <span>{formatCount(activeGraph.edges.length)} {t('组双链', 'PAIRS')}</span>
            <span>·</span>
            <span>{formatCount(activeGraph.directedEdges.length)} {t('个链接方向', 'DIRECTED')}</span>
            <span>·</span>
            <span>{formatCount(fullGraph.unresolved)} {t('个未解析', 'UNRESOLVED')}</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap', justifyContent: 'flex-end' }}>
            {[
              {
                id: 'all',
                label: t('全部', 'All'),
                count: fullGraph.nodes.length,
              },
              {
                id: 'tag',
                label: state.tagFilter ? `#${state.tagFilter}` : t('当前标签', 'Current tag'),
                count: shouldUseTag
                  ? activeNodes.length
                  : state.tagFilter
                    ? fullGraph.nodes.filter((node) => node.tags.includes(state.tagFilter)).length
                    : fullGraph.nodes.length,
              },
              {
                id: 'important',
                label: t('仅重点', 'Key only'),
                count: fullGraph.nodes.filter((node) => node.status === 'important').length,
              },
            ].map((entry) => {
              const active = filterMode === entry.id
              return (
                <button
                  key={entry.id}
                  type="button"
                  className={`app-pill ${active ? 'active' : ''}`}
                  title={entry.id === 'tag' && !state.tagFilter ? t('尚未设置标签筛选，当前展示全部节点', 'No tag filter set; showing all nodes') : undefined}
                  onClick={() => setFilterMode(entry.id)}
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
                  {entry.label}
                  <span style={{ ...MONO, fontSize: 10.4, opacity: 0.72 }}>{entry.count}</span>
                </button>
              )
            })}
          </div>
        </div>
      </div>

      <div style={{ flex: 1, minHeight: 0, display: 'flex', gap: 12, padding: '0 22px 20px' }}>
        <aside style={{ width: 284, flex: '0 0 284px', display: 'flex', flexDirection: 'column', gap: 10, minHeight: 0, overflowY: 'auto', paddingRight: 2 }}>
          <section className="app-card" style={{ ...CARD, padding: 12 }}>
            <div style={{ display: 'flex', alignItems: 'baseline', gap: 7, marginBottom: 8 }}>
              <span style={{ ...SECTION_LABEL }}>{t('中心节点', 'CENTERS')}</span>
              <span style={{ ...MONO, marginLeft: 'auto', color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                {t('按连接数', 'BY DEGREE')}
              </span>
            </div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
              {centers.map((node, index) => {
                const meta = statusMeta(node.status)
                return (
                  <button
                    key={node.key}
                    type="button"
                    title={node.title}
                    onClick={() => dispatch({ type: 'OPEN_ITEM', key: node.key })}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: 7,
                      padding: '5px 4px',
                      border: 0,
                      borderRadius: 4,
                      background: node.key === selectedId ? 'var(--bg, #f7f7f9)' : 'transparent',
                      color: 'var(--text, #3a3a41)',
                      textAlign: 'left',
                      cursor: 'pointer',
                    }}
                  >
                    <span style={{ ...MONO, width: 16, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                      {String(index + 1).padStart(2, '0')}
                    </span>
                    <i style={{ width: 7, height: 7, borderRadius: 999, background: meta.color, flex: '0 0 auto' }} />
                    <span style={{ flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontSize: 12.4 }}>
                      {node.title}
                    </span>
                    <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 10.4, flex: '0 0 auto' }}>{node.degree}</span>
                  </button>
                )
              })}
              {centers.length === 0 && (
                <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 12.4 }}>{t('当前筛选没有节点。', 'No nodes in this filter.')}</p>
              )}
            </div>
          </section>

          <section className="app-card" style={{ ...CARD, padding: 12, flex: '1 1 auto', minHeight: 0, display: 'flex', flexDirection: 'column' }}>
            <div style={{ display: 'flex', alignItems: 'baseline', gap: 7, marginBottom: 8 }}>
              <span style={{ ...SECTION_LABEL }}>{t('连接明细', 'CONNECTIONS')}</span>
              <span style={{ ...MONO, marginLeft: 'auto', color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                {focusConnections.length}
              </span>
            </div>
            {focusNode ? (
              <>
                <div style={{ padding: '7px 8px', borderRadius: 6, background: 'var(--bg, #f7f7f9)', marginBottom: 8 }}>
                  <div style={{ color: 'var(--text, #3a3a41)', fontSize: 13.7, fontWeight: 600, lineHeight: 1.45 }}>
                    {focusNode.title}
                  </div>
                  <div style={{ ...MONO, display: 'flex', flexWrap: 'wrap', gap: 6, marginTop: 4, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                    <span>{focusNode.year || '—'}</span>
                    <span>·</span>
                    <span>{focusNode.degree} {t('条连接', 'links')}</span>
                    <span>·</span>
                    <span style={{ color: statusMeta(focusNode.status).color }}>{t(statusMeta(focusNode.status).zh, statusMeta(focusNode.status).en)}</span>
                  </div>
                </div>
                <div style={{ display: 'flex', flexDirection: 'column', gap: 2, overflowY: 'auto', minHeight: 0 }}>
                  {focusConnections.map((entry) => (
                    <button
                      key={`${entry.node.key}-${entry.outgoing ? 'out' : 'in'}`}
                      type="button"
                      title={entry.node.title}
                      onClick={() => dispatch({ type: 'OPEN_ITEM', key: entry.node.key })}
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        gap: 6,
                        padding: '4px 3px',
                        border: 0,
                        borderRadius: 4,
                        background: 'transparent',
                        color: 'var(--text, #3a3a41)',
                        textAlign: 'left',
                        cursor: 'pointer',
                      }}
                    >
                      <span style={{ ...MONO, width: 12, color: entry.outgoing ? 'var(--accent, #2f6fdd)' : 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                        {entry.outgoing ? '→' : '←'}
                      </span>
                      <i style={{ width: 5, height: 5, borderRadius: 999, background: statusMeta(entry.node.status).color, flex: '0 0 auto' }} />
                      <span style={{ flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontSize: 11.7 }}>
                        {entry.node.title}
                      </span>
                      <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>{entry.node.degree}</span>
                    </button>
                  ))}
                  {focusConnections.length === 0 && (
                    <p style={{ margin: '4px 2px 0', color: 'var(--faint, #9b9ba5)', fontSize: 11.7 }}>
                      {t('该节点在当前范围内没有连接。', 'This node has no connections in the current scope.')}
                    </p>
                  )}
                </div>
              </>
            ) : (
              <p style={{ margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 12.4 }}>
                {t('点击图谱中的节点查看连接。', 'Select a node in the graph to inspect its links.')}
              </p>
            )}
          </section>
        </aside>

        <section
          className="app-card app-graph-canvas"
          style={{
            ...CARD,
            position: 'relative',
            flex: 1,
            minWidth: 0,
            minHeight: 360,
            overflow: 'hidden',
            background: 'var(--panel, #ffffff)',
          }}
        >
          <svg
            ref={svgRef}
            viewBox={`0 0 ${SVG_W} ${SVG_H}`}
            preserveAspectRatio="xMidYMid meet"
            style={{
              display: 'block',
              width: '100%',
              height: '100%',
              cursor: dragging ? 'grabbing' : 'grab',
              touchAction: 'none',
              userSelect: 'none',
            }}
            role="img"
            aria-label={t('文献双链关系网络图', 'Backlink network of the library')}
            onPointerDown={startPan}
            onPointerMove={movePan}
            onPointerUp={endPan}
            onPointerCancel={endPan}
          >
            <title>{t('文献双链关系网络图', 'Backlink network of the library')}</title>
            <defs>
              <pattern id="app-graph-dot-grid" width="26" height="26" patternUnits="userSpaceOnUse">
                <circle cx="1.4" cy="1.4" r="1.1" fill="var(--border, #dcdce2)" />
              </pattern>
              <marker id={arrowId} viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto-start-reverse">
                <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--faint, #9b9ba5)" />
              </marker>
            </defs>
            <rect width={SVG_W} height={SVG_H} fill="url(#app-graph-dot-grid)" opacity="0.45" />
            <g transform={`translate(${pan.x} ${pan.y}) scale(${zoom})`}>
              {activeGraph.edges.map((edge) => {
                const source = layoutMap.get(edge.source)
                const target = layoutMap.get(edge.target)
                if (!source || !target) return null
                const x1 = source.x * SVG_W
                const y1 = source.y * SVG_H
                const x2 = target.x * SVG_W
                const y2 = target.y * SVG_H
                const dx = x2 - x1
                const dy = y2 - y1
                const length = Math.max(0.001, Math.sqrt(dx * dx + dy * dy))
                const sourceRadius = radiusOf(source) + 2
                const targetRadius = radiusOf(target) + 5
                const active = selectedId === source.key || selectedId === target.key
                return (
                  <line
                    key={edge.id}
                    x1={x1 + (dx / length) * sourceRadius}
                    y1={y1 + (dy / length) * sourceRadius}
                    x2={x2 - (dx / length) * targetRadius}
                    y2={y2 - (dy / length) * targetRadius}
                    stroke={active ? 'var(--accent, #2f6fdd)' : 'var(--faint, #9b9ba5)'}
                    strokeOpacity={active ? 0.62 : 0.3}
                    strokeWidth={state.graph.linkWidth * (active ? 1.6 : 0.9)}
                    markerEnd={state.graph.arrows ? `url(#${arrowId})` : undefined}
                  />
                )
              })}
              {layout.map((node) => {
                const meta = statusMeta(node.status)
                const radius = radiusOf(node)
                const selected = node.key === selectedId
                const hovered = node.key === hoverId
                const showLabel = node.degree >= 4 || selected || hovered || layout.length <= 12
                return (
                  <g
                    key={node.key}
                    data-graph-node="true"
                    transform={`translate(${node.x * SVG_W} ${node.y * SVG_H})`}
                    style={{ cursor: 'pointer' }}
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => {
                      event.stopPropagation()
                      dispatch({ type: 'OPEN_ITEM', key: node.key })
                    }}
                    onMouseEnter={() => setHoverId(node.key)}
                    onMouseLeave={() => setHoverId((current) => (current === node.key ? null : current))}
                  >
                    <title>{`${node.title} · ${node.degree} ${t('条连接', 'links')}`}</title>
                    {(selected || hovered) && (
                      <circle r={radius + 7} fill="var(--accent, #2f6fdd)" fillOpacity="0.12" />
                    )}
                    <circle
                      r={radius}
                      fill={meta.color}
                      fillOpacity={node.status === 'unmarked' ? 0.55 : 0.92}
                      stroke={selected ? 'var(--accent, #2f6fdd)' : 'var(--panel, #ffffff)'}
                      strokeWidth={selected ? 2.2 : 1.4}
                    />
                    {node.status === 'important' && (
                      <circle r={Math.max(1.4, radius * 0.28)} fill="var(--panel, #ffffff)" fillOpacity="0.85" />
                    )}
                    <text
                      y={radius + 11}
                      textAnchor="middle"
                      fill="var(--text, #3a3a41)"
                      fontSize={selected ? 9 : 8}
                      fontFamily="var(--mono, monospace)"
                      opacity={showLabel ? state.graph.textOpacity : 0}
                      style={{ pointerEvents: 'none' }}
                    >
                      {truncate(node.title, selected ? 34 : 22)}
                    </text>
                  </g>
                )
              })}
            </g>
          </svg>

          <div style={{ position: 'absolute', top: 10, right: 10, display: 'flex', alignItems: 'center', gap: 3, zIndex: 2 }}>
            <button
              type="button"
              title={t('缩小', 'Zoom out')}
              onClick={() => zoomBy(-0.2)}
              style={{ width: 26, height: 24, border: '1px solid var(--border, #dcdce2)', borderRadius: 4, background: 'var(--panel, #ffffff)', color: 'var(--text, #3a3a41)', fontSize: 13, cursor: 'pointer' }}
            >
              −
            </button>
            <span style={{ ...MONO, minWidth: 38, textAlign: 'center', color: 'var(--muted, #6e6e78)', fontSize: 11.1 }}>
              {Math.round(zoom * 100)}%
            </span>
            <button
              type="button"
              title={t('放大', 'Zoom in')}
              onClick={() => zoomBy(0.2)}
              style={{ width: 26, height: 24, border: '1px solid var(--border, #dcdce2)', borderRadius: 4, background: 'var(--panel, #ffffff)', color: 'var(--text, #3a3a41)', fontSize: 13, cursor: 'pointer' }}
            >
              +
            </button>
            <button
              type="button"
              title={t('重置视图', 'Reset view')}
              onClick={resetView}
              style={{ width: 26, height: 24, border: '1px solid var(--border, #dcdce2)', borderRadius: 4, background: 'var(--panel, #ffffff)', color: 'var(--muted, #6e6e78)', cursor: 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center' }}
            >
              <Icon name="refresh" size={10} />
            </button>
            <button
              type="button"
              title={t('外观与力度', 'Appearance and forces')}
              aria-expanded={state.graph.settingsOpen}
              onClick={() => dispatch({ type: 'SET_GRAPH', patch: { settingsOpen: !state.graph.settingsOpen } })}
              style={{
                width: 26,
                height: 24,
                border: `1px solid ${state.graph.settingsOpen ? 'var(--accent, #2f6fdd)' : 'var(--border, #dcdce2)'}`,
                borderRadius: 4,
                background: state.graph.settingsOpen ? 'var(--accent, #2f6fdd)' : 'var(--panel, #ffffff)',
                color: state.graph.settingsOpen ? 'var(--bg, #f7f7f9)' : 'var(--muted, #6e6e78)',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
              }}
            >
              <Icon name="settings" size={11} />
            </button>
          </div>

          {state.graph.settingsOpen && (
            <div
              className="app-graph-settings"
              style={{
                position: 'absolute',
                top: 42,
                right: 10,
                bottom: 'auto',
                zIndex: 3,
                width: 272,
                maxHeight: 'calc(100% - 54px)',
                overflowY: 'auto',
                padding: 12,
                border: '1px solid var(--border, #dcdce2)',
                borderRadius: 8,
                background: 'var(--panel, #ffffff)',
                boxShadow: '0 14px 34px rgba(20, 20, 24, 0.16)',
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 10 }}>
                <span style={{ ...SECTION_LABEL }}>{t('外观', 'APPEARANCE')}</span>
                <button
                  type="button"
                  title={t('关闭', 'Close')}
                  onClick={() => dispatch({ type: 'SET_GRAPH', patch: { settingsOpen: false } })}
                  style={{ marginLeft: 'auto', width: 20, height: 20, border: 0, background: 'transparent', color: 'var(--faint, #9b9ba5)', cursor: 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center' }}
                >
                  <Icon name="x" size={9} />
                </button>
              </div>

              <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                <Toggle
                  checked={state.graph.arrows}
                  label={t('箭头', 'Arrows')}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { arrows: value } })}
                />
                <Slider
                  label={t('文本透明度', 'Text opacity')}
                  value={state.graph.textOpacity}
                  display={state.graph.textOpacity.toFixed(2)}
                  min={0}
                  max={1}
                  step={0.05}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { textOpacity: value } })}
                />
                <Slider
                  label={t('节点大小', 'Node size')}
                  value={state.graph.nodeScale}
                  display={`${state.graph.nodeScale.toFixed(2)}x`}
                  min={0.5}
                  max={2.5}
                  step={0.1}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { nodeScale: value } })}
                />
                <Slider
                  label={t('连线粗细', 'Link width')}
                  value={state.graph.linkWidth}
                  display={`${state.graph.linkWidth.toFixed(2)}x`}
                  min={0.5}
                  max={4}
                  step={0.1}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { linkWidth: value } })}
                />
              </div>

              <hr style={{ margin: '12px 0 10px', border: 0, borderTop: '1px solid var(--border, #dcdce2)' }} />
              <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('力度', 'FORCES')}</div>
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                <Slider
                  label={t('图谱向心力', 'Center force')}
                  value={state.graph.center}
                  display={state.graph.center.toFixed(2)}
                  min={0}
                  max={1}
                  step={0.01}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { center: value } })}
                />
                <Slider
                  label={t('节点间排斥力', 'Repel force')}
                  value={state.graph.repel}
                  display={state.graph.repel.toFixed(1)}
                  min={1}
                  max={30}
                  step={0.5}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { repel: value } })}
                />
                <Slider
                  label={t('相连节点吸引力', 'Link force')}
                  value={state.graph.attract}
                  display={state.graph.attract.toFixed(2)}
                  min={0}
                  max={3}
                  step={0.05}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { attract: value } })}
                />
                <Slider
                  label={t('连线长度', 'Link distance')}
                  value={state.graph.distance}
                  display={String(state.graph.distance)}
                  min={60}
                  max={480}
                  step={10}
                  onChange={(value) => dispatch({ type: 'SET_GRAPH', patch: { distance: value } })}
                />
              </div>

              <button
                type="button"
                onClick={() => dispatch({ type: 'SET_GRAPH', patch: { ...DEFAULT_GRAPH, settingsOpen: true } })}
                style={{
                  width: '100%',
                  height: 26,
                  marginTop: 12,
                  border: '1px solid var(--border, #dcdce2)',
                  borderRadius: 5,
                  background: 'var(--bg, #f7f7f9)',
                  color: 'var(--muted, #6e6e78)',
                  fontSize: 11.7,
                  cursor: 'pointer',
                }}
              >
                {t('恢复默认力度与外观', 'Reset appearance and forces')}
              </button>
            </div>
          )}

          <div style={{ position: 'absolute', left: 12, bottom: 10, display: 'flex', flexWrap: 'wrap', gap: 9, pointerEvents: 'none' }}>
            {STATUS_ORDER.map((key) => {
              const meta = statusMeta(key)
              const count = layout.filter((node) => node.status === key).length
              if (!count) return null
              return (
                <span key={key} style={{ display: 'inline-flex', alignItems: 'center', gap: 4, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                  <i style={{ width: 6, height: 6, borderRadius: 999, background: meta.color }} />
                  {t(meta.zh, meta.en)} {count}
                </span>
              )
            })}
          </div>

          <span style={{ ...MONO, position: 'absolute', right: 12, bottom: 10, color: 'var(--faint, #9b9ba5)', fontSize: 9.8, pointerEvents: 'none' }}>
            {t('滚轮缩放 · 拖动空白平移 · 点击节点打开', 'Wheel to zoom · drag to pan · click to open')}
          </span>

          {hoverNode && (
            <div
              style={{
                position: 'absolute',
                left: 12,
                top: 12,
                maxWidth: 320,
                padding: '8px 10px',
                border: '1px solid var(--border, #dcdce2)',
                borderRadius: 7,
                background: 'var(--panel, #ffffff)',
                boxShadow: '0 8px 20px rgba(20, 20, 24, 0.12)',
                pointerEvents: 'none',
                zIndex: 2,
              }}
            >
              <div style={{ color: 'var(--text, #3a3a41)', fontSize: 13, fontWeight: 600, lineHeight: 1.4 }}>
                {hoverNode.title}
              </div>
              <div style={{ color: 'var(--muted, #6e6e78)', fontSize: 11.1, marginTop: 2 }}>
                {creatorLine({ creators: hoverNode.creators, creatorCount: hoverNode.creatorCount }, state.language, 3)}
              </div>
              <div style={{ ...MONO, display: 'flex', gap: 8, marginTop: 4, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                <span>{hoverNode.year || '—'}</span>
                <span>{hoverNode.degree} {t('条连接', 'links')}</span>
                <span style={{ color: statusMeta(hoverNode.status).color }}>{t(statusMeta(hoverNode.status).zh, statusMeta(hoverNode.status).en)}</span>
              </div>
            </div>
          )}
        </section>
      </div>
    </div>
  )
}
