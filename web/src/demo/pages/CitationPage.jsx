import { useMemo, useState } from 'react'
import Icon from '../Icon'
import { creatorLine, formatCount, statusMeta } from '../data'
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

const W = 860
const H = 520
const LIMIT = 200

const ROLE_META = {
  seed: { zh: '种子', en: 'Seed', color: '#2f6fdd', glyph: '●' },
  ref: { zh: '参考文献', en: 'Reference', color: '#1f7f8c', glyph: '▲' },
  citing: { zh: '施引文献', en: 'Citing', color: '#a85c1f', glyph: '▼' },
  both: { zh: '双向', en: 'Both', color: '#7c4dbb', glyph: '◆' },
}

const TOPIC_LABELS = {
  nlp: 'NLP',
  vision: 'Vision',
  ml: 'ML',
  rl: 'RL',
  generative: 'Generative',
  retrieval: 'Retrieval',
}

const TAG_TOPICS = {
  'cs.CL': ['nlp'],
  'cs.CV': ['vision'],
  'cs.LG': ['ml'],
  'cs.AI': ['ml', 'nlp'],
  'stat.ML': ['ml'],
  'cs.NE': ['ml'],
  'cs.IR': ['retrieval'],
}

const EXTERNAL_PAPERS = [
  {
    id: 'ext-imagenet',
    title: 'ImageNet Classification with Deep Convolutional Neural Networks',
    authors: 'Alex Krizhevsky, Ilya Sutskever, Geoffrey E. Hinton',
    year: 2012,
    venue: 'NeurIPS',
    citations: 128000,
    topics: ['vision', 'ml'],
  },
  {
    id: 'ext-deep-learning',
    title: 'Deep Learning',
    authors: 'Yann LeCun, Yoshua Bengio, Geoffrey Hinton',
    year: 2015,
    venue: 'Nature',
    citations: 96000,
    topics: ['ml', 'vision', 'nlp'],
  },
  {
    id: 'ext-lstm',
    title: 'Long Short-Term Memory',
    authors: 'Sepp Hochreiter, Jürgen Schmidhuber',
    year: 1997,
    venue: 'Neural Computation',
    citations: 68000,
    topics: ['ml', 'nlp'],
  },
  {
    id: 'ext-seq2seq',
    title: 'Sequence to Sequence Learning with Neural Networks',
    authors: 'Ilya Sutskever, Oriol Vinyals, Quoc V. Le',
    year: 2014,
    venue: 'NeurIPS',
    citations: 32000,
    topics: ['nlp', 'ml'],
  },
  {
    id: 'ext-bahdanau',
    title: 'Neural Machine Translation by Jointly Learning to Align and Translate',
    authors: 'Dzmitry Bahdanau, Kyunghyun Cho, Yoshua Bengio',
    year: 2014,
    venue: 'ICLR',
    citations: 38000,
    topics: ['nlp'],
  },
  {
    id: 'ext-word2vec',
    title: 'Distributed Representations of Words and Phrases and their Compositionality',
    authors: 'Tomas Mikolov, Ilya Sutskever, Kai Chen, Greg Corrado, Jeffrey Dean',
    year: 2013,
    venue: 'NeurIPS',
    citations: 43000,
    topics: ['nlp'],
  },
  {
    id: 'ext-dropout',
    title: 'Dropout: A Simple Way to Prevent Neural Networks from Overfitting',
    authors: 'Nitish Srivastava, Geoffrey Hinton, Alex Krizhevsky, Ilya Sutskever, Ruslan Salakhutdinov',
    year: 2014,
    venue: 'JMLR',
    citations: 49000,
    topics: ['ml', 'vision'],
  },
  {
    id: 'ext-layernorm',
    title: 'Layer Normalization',
    authors: 'Jimmy Lei Ba, Jamie Ryan Kiros, Geoffrey E. Hinton',
    year: 2016,
    venue: 'arXiv',
    citations: 16000,
    topics: ['ml', 'nlp'],
  },
  {
    id: 'ext-double-dqn',
    title: 'Deep Reinforcement Learning with Double Q-learning',
    authors: 'Hado van Hasselt, Arthur Guez, David Silver',
    year: 2015,
    venue: 'AAAI',
    citations: 13000,
    topics: ['rl'],
  },
  {
    id: 'ext-dqn',
    title: 'Human-level control through deep reinforcement learning',
    authors: 'Volodymyr Mnih, Koray Kavukcuoglu, David Silver et al.',
    year: 2015,
    venue: 'Nature',
    citations: 52000,
    topics: ['rl', 'ml'],
  },
  {
    id: 'ext-vae',
    title: 'Auto-Encoding Variational Bayes',
    authors: 'Diederik P. Kingma, Max Welling',
    year: 2013,
    venue: 'ICLR',
    citations: 34000,
    topics: ['generative', 'ml'],
  },
  {
    id: 'ext-stylegan',
    title: 'A Style-Based Generator Architecture for Generative Adversarial Networks',
    authors: 'Tero Karras, Samuli Laine, Timo Aila',
    year: 2018,
    venue: 'CVPR',
    citations: 18000,
    topics: ['generative', 'vision'],
  },
  {
    id: 'ext-coco',
    title: 'Microsoft COCO: Common Objects in Context',
    authors: 'Tsung-Yi Lin, Michael Maire, Serge Belongie et al.',
    year: 2014,
    venue: 'ECCV',
    citations: 31000,
    topics: ['vision', 'ml'],
  },
  {
    id: 'ext-pile',
    title: 'The Pile: An 800GB Dataset of Diverse Text for Language Modeling',
    authors: 'Leo Gao, Stella Biderman, Sid Black et al.',
    year: 2020,
    venue: 'arXiv',
    citations: 5600,
    topics: ['nlp'],
  },
  {
    id: 'ext-chinchilla',
    title: 'Training Compute-Optimal Large Language Models',
    authors: 'Jordan Hoffmann, Sebastian Borgeaud, Arthur Mensch et al.',
    year: 2022,
    venue: 'NeurIPS',
    citations: 8400,
    topics: ['nlp', 'ml'],
  },
  {
    id: 'ext-gpt2',
    title: 'Language Models are Unsupervised Multitask Learners',
    authors: 'Alec Radford, Jeffrey Wu, Rewon Child et al.',
    year: 2019,
    venue: 'OpenAI Technical Report',
    citations: 17000,
    topics: ['nlp'],
  },
  {
    id: 'ext-moe',
    title: 'Outrageously Large Neural Networks: The Sparsely-Gated Mixture-of-Experts Layer',
    authors: 'Noam Shazeer, Azalia Mirhoseini, Krzysztof Maziarz et al.',
    year: 2017,
    venue: 'ICLR',
    citations: 6900,
    topics: ['nlp', 'ml'],
  },
  {
    id: 'ext-glove',
    title: 'GloVe: Global Vectors for Word Representation',
    authors: 'Jeffrey Pennington, Richard Socher, Christopher D. Manning',
    year: 2014,
    venue: 'EMNLP',
    citations: 36000,
    topics: ['nlp'],
  },
  {
    id: 'ext-show-attend-tell',
    title: 'Show, Attend and Tell: Neural Image Caption Generation with Visual Attention',
    authors: 'Kelvin Xu, Jimmy Lei Ba, Ryan Kiros et al.',
    year: 2015,
    venue: 'ICML',
    citations: 14000,
    topics: ['vision', 'nlp'],
  },
  {
    id: 'ext-highway',
    title: 'Highway Networks',
    authors: 'Rupesh Kumar Srivastava, Klaus Greff, Jürgen Schmidhuber',
    year: 2015,
    venue: 'arXiv',
    citations: 4200,
    topics: ['ml'],
  },
]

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

function topicsOf(tags = []) {
  const topics = new Set()
  for (const tag of tags) {
    for (const topic of TAG_TOPICS[tag] || []) topics.add(topic)
  }
  if (!topics.size) topics.add('ml')
  return topics
}

function overlap(left, right) {
  let count = 0
  for (const value of left) if (right.has(value)) count += 1
  return count
}

function libraryCitations(item) {
  const base = 90 + (hashString(item.key) % 5200)
  const age = Math.max(0, 2024 - (Number(item.year) || 2015))
  return base + age * 55 + (item.links?.length || 0) * 40
}

function parseHex(hex) {
  const value = hex.replace('#', '')
  return [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ]
}

function mixHex(from, to, ratio) {
  const a = parseHex(from)
  const b = parseHex(to)
  const t = clamp(ratio, 0, 1)
  const channel = (index) => Math.round(a[index] + (b[index] - a[index]) * t)
  return `rgb(${channel(0)}, ${channel(1)}, ${channel(2)})`
}

function linkResolver(items) {
  const byKey = new Map(items.map((item) => [item.key, item]))
  const byLowerKey = new Map(items.map((item) => [item.key.toLowerCase(), item.key]))
  const byTitle = new Map(items.map((item) => [item.title.toLowerCase(), item.key]))
  return function resolve(value) {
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
}

function pickExternalForSeed(seed, limit) {
  if (!limit) return { refs: [], cites: [] }
  const seedTopics = topicsOf(seed.tags)
  const seedYear = Number(seed.year) || 0
  const scored = EXTERNAL_PAPERS.map((paper) => {
    const shared = overlap(seedTopics, new Set(paper.topics))
    const diff = paper.year - seedYear
    return {
      paper,
      diff,
      score: shared * 100 - Math.abs(diff) * 1.5 + Math.log10(1 + paper.citations),
    }
  }).sort((a, b) => b.score - a.score || b.paper.citations - a.paper.citations)

  const quota = Math.ceil(limit / 2)
  const refs = scored.filter((entry) => entry.diff <= 0).slice(0, quota).map((entry) => entry.paper)
  const used = new Set(refs.map((paper) => paper.id))
  const cites = scored
    .filter((entry) => entry.diff > 0 && !used.has(entry.paper.id))
    .slice(0, limit - refs.length)
    .map((entry) => entry.paper)

  if (refs.length + cites.length < limit) {
    const picked = new Set([...refs, ...cites].map((paper) => paper.id))
    for (const entry of scored) {
      if (refs.length + cites.length >= limit) break
      if (picked.has(entry.paper.id)) continue
      if (entry.diff <= 0) refs.push(entry.paper)
      else cites.push(entry.paper)
    }
  }
  return { refs, cites }
}

function buildCitationSnapshot({ items, seedKey, scope, externalLimit }) {
  const resolve = linkResolver(items)
  const byKey = new Map(items.map((item) => [item.key, item]))
  const nodes = new Map()
  const edges = new Map()
  const limit = clamp(Number(externalLimit) || 0, 0, EXTERNAL_PAPERS.length)

  function addEdge(source, target, kind = 'library') {
    if (!source || !target || source === target) return
    const id = `${source}->${target}`
    if (!edges.has(id)) edges.set(id, { id, source, target, kind })
  }

  function addLibraryNode(item, role, isSeed) {
    nodes.set(item.key, {
      id: item.key,
      libraryKey: item.key,
      title: item.title,
      authors: creatorLine(item, 'en', 3),
      year: Number(item.year) || null,
      venue: item.publication || item.publisher || '',
      citations: libraryCitations(item),
      external: false,
      status: item.status,
      tags: item.tags || [],
      topics: [],
      abstract: item.abstract || '',
      url: item.paperUrl || item.url || '',
      role,
      isSeed,
    })
  }

  function addExternalNode(paper, role) {
    nodes.set(paper.id, {
      id: paper.id,
      libraryKey: null,
      title: paper.title,
      authors: paper.authors,
      year: paper.year,
      venue: paper.venue,
      citations: paper.citations,
      external: true,
      status: null,
      tags: [],
      topics: paper.topics,
      abstract: '',
      url: '',
      role,
      isSeed: false,
    })
  }

  if (scope === 'all') {
    for (const item of items) addLibraryNode(item, 'seed', true)
    for (const item of items) {
      for (const link of item.links || []) {
        const target = resolve(link)
        if (target && byKey.has(target)) addEdge(item.key, target, 'library')
      }
    }

    const chosen = [...EXTERNAL_PAPERS]
      .sort((a, b) => b.citations - a.citations || a.title.localeCompare(b.title))
      .slice(0, limit)

    for (const paper of chosen) {
      const paperTopics = new Set(paper.topics)
      const ranked = items
        .map((item) => ({
          item,
          shared: overlap(paperTopics, topicsOf(item.tags)),
          distance: Math.abs((Number(item.year) || 0) - paper.year),
        }))
        .sort((a, b) => b.shared - a.shared || a.distance - b.distance || a.item.key.localeCompare(b.item.key))
      const matched = ranked.filter((entry) => entry.shared > 0).slice(0, 2)
      const targets = matched.length ? matched : ranked.slice(0, 1)
      let isRef = false
      let isCiting = false
      for (const entry of targets) {
        const itemYear = Number(entry.item.year) || 0
        if (itemYear > paper.year) {
          addEdge(entry.item.key, paper.id, 'external')
          isRef = true
        } else if (itemYear < paper.year) {
          addEdge(paper.id, entry.item.key, 'external')
          isCiting = true
        } else {
          addEdge(entry.item.key, paper.id, 'external')
          isRef = true
        }
      }
      addExternalNode(paper, isRef && isCiting ? 'both' : isRef ? 'ref' : isCiting ? 'citing' : 'ref')
    }
  } else {
    const seed = byKey.get(seedKey) || items[0]
    if (!seed) {
      return { nodes: [], edges: [], seedKey: null, scope, unresolved: 0 }
    }
    const refs = new Set()
    const cites = new Set()

    for (const link of seed.links || []) {
      const target = resolve(link)
      if (target && target !== seed.key) refs.add(target)
    }
    for (const backlink of seed.backlinks || []) {
      const source = resolve(backlink)
      if (source && source !== seed.key) cites.add(source)
    }
    for (const item of items) {
      if (item.key === seed.key) continue
      for (const link of item.links || []) {
        if (resolve(link) === seed.key) cites.add(item.key)
      }
    }
    refs.delete(seed.key)
    cites.delete(seed.key)

    const seedTopics = topicsOf(seed.tags)
    const seedYear = Number(seed.year) || 0
    const candidates = items
      .filter((item) => item.key !== seed.key && !refs.has(item.key) && !cites.has(item.key))
      .map((item) => ({
        item,
        shared: overlap(seedTopics, topicsOf(item.tags)),
        diff: (Number(item.year) || 0) - seedYear,
      }))

    const older = candidates
      .filter((entry) => entry.diff <= 0)
      .sort((a, b) => b.shared - a.shared || Math.abs(a.diff) - Math.abs(b.diff) || a.item.key.localeCompare(b.item.key))
    for (const entry of older) {
      if (refs.size >= 5) break
      if (!cites.has(entry.item.key)) refs.add(entry.item.key)
    }
    const newer = candidates
      .filter((entry) => entry.diff >= 0)
      .sort((a, b) => b.shared - a.shared || Math.abs(a.diff) - Math.abs(b.diff) || a.item.key.localeCompare(b.item.key))
    for (const entry of newer) {
      if (cites.size >= 4) break
      if (!refs.has(entry.item.key)) cites.add(entry.item.key)
    }

    addLibraryNode(seed, 'seed', true)
    for (const key of new Set([...refs, ...cites])) {
      const item = byKey.get(key)
      if (!item) continue
      const role = refs.has(key) && cites.has(key) ? 'both' : refs.has(key) ? 'ref' : 'citing'
      addLibraryNode(item, role, false)
    }
    for (const key of refs) addEdge(seed.key, key, 'library')
    for (const key of cites) addEdge(key, seed.key, 'library')

    const external = pickExternalForSeed(seed, limit)
    for (const paper of external.refs) {
      addExternalNode(paper, 'ref')
      addEdge(seed.key, paper.id, 'external')
    }
    for (const paper of external.cites) {
      addExternalNode(paper, 'citing')
      addEdge(paper.id, seed.key, 'external')
    }
  }

  const allNodes = [...nodes.values()]
  return {
    nodes: allNodes,
    edges: [...edges.values()],
    seedKey: scope === 'current' ? allNodes.find((node) => node.isSeed)?.id || null : null,
    scope,
    unresolved: 0,
  }
}

function computePositions(nodes, layoutKind) {
  const groups = new Map()
  for (const node of nodes) {
    const year = node.year || 0
    if (!groups.has(year)) groups.set(year, [])
    groups.get(year).push(node)
  }
  const years = [...groups.keys()].sort((a, b) => a - b)
  const padT = 30
  const padB = 46
  const padL = 58
  const padR = 26
  const innerW = W - padL - padR
  const innerH = H - padT - padB
  const positions = new Map()
  const vertical = layoutKind !== 'horizontal'

  years.forEach((year, yearIndex) => {
    const group = groups.get(year)
    const ratio = years.length > 1 ? yearIndex / (years.length - 1) : 0.5
    group.forEach((node, index) => {
      const spread = (index + 1) / (group.length + 1)
      const noise = ((hashString(node.id) % 200) - 100) / 100
      const jitter = noise * (group.length > 1 ? 9 : 30)
      if (vertical) {
        positions.set(node.id, {
          x: padL + spread * innerW + jitter,
          y: H - padB - ratio * innerH,
        })
      } else {
        positions.set(node.id, {
          x: padL + ratio * innerW,
          y: padT + spread * innerH + jitter,
        })
      }
    })
  })

  return { positions, years, padT, padB, padL, padR, innerW, innerH, vertical }
}

function downloadFile(filename, text) {
  const blob = new Blob([text], { type: 'application/json;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = filename
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
  setTimeout(() => URL.revokeObjectURL(url), 1200)
}

export default function CitationPage() {
  const { state, dispatch, itemMap, addTimer, t } = useDemo()
  const [hoverId, setHoverId] = useState(null)
  const citation = state.citation

  const seedKey = useMemo(() => {
    if (state.selectedId && itemMap.has(state.selectedId)) return state.selectedId
    if (citation.seed && itemMap.has(citation.seed)) return citation.seed
    return state.items[0]?.key || null
  }, [citation.seed, state.selectedId, state.items, itemMap])

  const seedItem = seedKey ? itemMap.get(seedKey) : null
  const graph = useMemo(
    () => buildCitationSnapshot({ items: state.items, seedKey, scope: citation.scope, externalLimit: citation.external }),
    [state.items, seedKey, citation.scope, citation.external],
  )

  const visibleGraph = useMemo(() => {
    if (!citation.onlyLibrary) return graph
    const nodes = graph.nodes.filter((node) => !node.external)
    const allowed = new Set(nodes.map((node) => node.id))
    return {
      ...graph,
      nodes,
      edges: graph.edges.filter((edge) => allowed.has(edge.source) && allowed.has(edge.target)),
    }
  }, [graph, citation.onlyLibrary])

  const nodeMap = useMemo(() => new Map(graph.nodes.map((node) => [node.id, node])), [graph])
  const selectedNode =
    (citation.selectedId ? nodeMap.get(citation.selectedId) : null) ||
    (seedKey ? nodeMap.get(seedKey) : null) ||
    graph.nodes[0] ||
    null

  const refTotal = graph.nodes.filter((node) => node.role === 'ref' || node.role === 'both').length
  const citeTotal = graph.nodes.filter((node) => node.role === 'citing' || node.role === 'both').length

  const layout = useMemo(
    () => computePositions(visibleGraph.nodes, citation.layout),
    [visibleGraph.nodes, citation.layout],
  )

  const visibleNodeMap = useMemo(
    () => new Map(visibleGraph.nodes.map((node) => [node.id, node])),
    [visibleGraph.nodes],
  )

  const years = layout.years
  const minYear = years.length ? Math.min(...years.filter(Boolean)) : 2012
  const maxYear = years.length ? Math.max(...years.filter(Boolean)) : 2023
  const maxCitations = Math.max(1, ...visibleGraph.nodes.map((node) => node.citations))

  const yearColor = (year) => {
    const span = Math.max(1, maxYear - minYear)
    return mixHex('#c3d2ea', '#2f6fdd', ((Number(year) || minYear) - minYear) / span)
  }
  const citationColor = (value) => {
    const ratio = Math.log10(1 + Math.max(0, value)) / Math.log10(1 + maxCitations)
    return mixHex('#d9ccb6', '#a85c1f', ratio)
  }

  const labelIds = useMemo(() => {
    const ids = new Set()
    if (graph.scope === 'current') {
      for (const node of graph.nodes) if (node.isSeed) ids.add(node.id)
    } else {
      ;[...graph.nodes]
        .filter((node) => node.isSeed)
        .sort((a, b) => b.citations - a.citations)
        .slice(0, 8)
        .forEach((node) => ids.add(node.id))
    }
    if (selectedNode) ids.add(selectedNode.id)
    if (hoverId) ids.add(hoverId)
    return ids
  }, [graph, selectedNode, hoverId])

  const tabs = [
    { id: 'seeds', label: t('种子', 'Seeds'), rows: graph.nodes.filter((node) => node.isSeed) },
    {
      id: 'refs',
      label: t('参考文献', 'References'),
      rows: graph.nodes.filter((node) => node.role === 'ref' || node.role === 'both'),
    },
    {
      id: 'citing',
      label: t('施引文献', 'Citing'),
      rows: graph.nodes.filter((node) => node.role === 'citing' || node.role === 'both'),
    },
  ]

  const activeTab = tabs.find((tab) => tab.id === citation.tab) || tabs[1]
  const needle = citation.search.trim().toLowerCase()
  const filteredRows = activeTab.rows
    .filter((node) => !citation.onlyLibrary || !node.external)
    .filter((node) => {
      if (!needle) return true
      return [node.title, node.authors, node.year, node.venue, node.id]
        .join(' ')
        .toLowerCase()
        .includes(needle)
    })
    .sort((a, b) => (b.year || 0) - (a.year || 0) || a.title.localeCompare(b.title))
  const visibleRows = filteredRows.slice(0, LIMIT)

  const hoverNode = hoverId ? nodeMap.get(hoverId) : null

  function setScope(scope) {
    dispatch({
      type: 'SET_CITATION',
      patch: {
        scope,
        synced: false,
        syncing: false,
        progress: 0,
        message: '',
        selectedId: scope === 'current' ? seedKey : null,
        tab: 'refs',
      },
    })
  }

  function startSync() {
    if (citation.syncing) return
    dispatch({
      type: 'SET_CITATION',
      patch: {
        syncing: true,
        synced: false,
        progress: 8,
        message: t('正在连接 OpenAlex…', 'Connecting to OpenAlex…'),
      },
    })
    addTimer(() => {
      dispatch({
        type: 'SET_CITATION',
        patch: {
          progress: 36,
          message: t('正在匹配种子文献与库内记录…', 'Matching seed records with the library…'),
        },
      })
    }, 260)
    addTimer(() => {
      dispatch({
        type: 'SET_CITATION',
        patch: {
          progress: 72,
          message: t('正在获取参考文献与施引文献…', 'Loading references and citing works…'),
        },
      })
    }, 760)
    addTimer(() => {
      dispatch({
        type: 'SET_CITATION',
        patch: {
          syncing: false,
          synced: true,
          progress: 100,
          message: t(
            `已获取 ${refTotal} 篇参考文献 / ${citeTotal} 篇施引文献`,
            `Loaded ${refTotal} references / ${citeTotal} citing works`,
          ),
        },
      })
    }, 1500)
  }

  function exportJson() {
    const payload = {
      generator: 'OpenLiterature demo',
      source: t('内置 OpenAlex 快照（演示数据，非实时查询）', 'Built-in OpenAlex snapshot (demo data, not a live query)'),
      exportedAt: new Date().toISOString(),
      scope: citation.scope,
      seed: seedKey,
      nodes: graph.nodes,
      edges: graph.edges,
    }
    downloadFile(`citation-network-${citation.scope}-${seedKey?.slice(0, 24) || 'library'}.json`, JSON.stringify(payload, null, 2))
    dispatch({ type: 'NOTICE', text: t('引用网络 JSON 已导出', 'Citation network JSON exported'), kind: 'success' })
  }

  function setAsSeed(node) {
    if (!node?.libraryKey) return
    dispatch({
      type: 'SET_CITATION',
      patch: {
        seed: node.libraryKey,
        selectedId: node.libraryKey,
        scope: 'current',
        tab: 'refs',
        synced: false,
        progress: 0,
        message: '',
      },
    })
    dispatch({ type: 'SELECT_ITEM', key: node.libraryKey })
  }

  function selectNode(node) {
    dispatch({ type: 'SET_CITATION', patch: { selectedId: node.id } })
  }

  const badge = citation.syncing
    ? { label: t('同步中', 'Syncing'), color: '#9a7417' }
    : citation.synced
      ? { label: t('已同步', 'Synced'), color: '#35894a' }
      : { label: t('未同步', 'Not synced'), color: '#9b9ba5' }

  const role = selectedNode ? ROLE_META[selectedNode.role] || ROLE_META.ref : null
  const status = selectedNode && !selectedNode.external ? statusMeta(selectedNode.status) : null
  const canSeed = Boolean(selectedNode?.libraryKey) && (citation.scope !== 'current' || selectedNode.id !== seedKey)

  return (
    <div
      className="app-page app-citation-page"
      style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f7f7f9)' }}
    >
      <div className="app-page-head" style={{ alignItems: 'flex-end', gap: 18, padding: '18px 22px 10px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            LOCAL CITATION NETWORK
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text, #3a3a41)', fontSize: 26, lineHeight: 1.2, fontWeight: 600 }}>
            {t('引用关系图', 'Citation graph')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 720, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '以种子文献为起点，向前追溯参考文献、向后追踪施引文献，并按年份排布引用网络。',
              'Start from seed papers, walk references backwards and citing works forwards, then lay the network out by year.',
            )}
          </p>
        </div>

        <div style={{ marginLeft: 'auto', display: 'flex', flexDirection: 'column', alignItems: 'flex-end', gap: 6 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap', justifyContent: 'flex-end' }}>
            <span
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: 5,
                height: 24,
                padding: '0 9px',
                borderRadius: 999,
                border: `1px solid ${badge.color}55`,
                background: `${badge.color}14`,
                color: badge.color,
                fontSize: 11.7,
                fontWeight: 600,
              }}
            >
              <i style={{ width: 5, height: 5, borderRadius: 999, background: badge.color }} />
              {badge.label}
            </span>
            <button
              type="button"
              disabled={citation.syncing}
              onClick={startSync}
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
                cursor: citation.syncing ? 'progress' : 'pointer',
                opacity: citation.syncing ? 0.8 : 1,
              }}
            >
              <Icon name={citation.syncing ? 'refresh' : 'globe'} size={10} />
              {citation.syncing
                ? t('同步中…', 'Syncing…')
                : citation.synced
                  ? t('重新同步', 'Resync')
                  : t('同步 OpenAlex', 'Sync OpenAlex')}
            </button>
            <button
              type="button"
              onClick={exportJson}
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
                cursor: 'pointer',
              }}
            >
              <Icon name="download" size={10} />
              {t('导出 JSON', 'Export JSON')}
            </button>
          </div>
          <div style={{ minHeight: 14, color: citation.message ? 'var(--text, #3a3a41)' : 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>
            {citation.message || t('尚未建立 OpenAlex 连接。', 'No OpenAlex connection yet.')}
          </div>
          <div style={{ width: 320, height: 3, borderRadius: 999, background: 'var(--border, #dcdce2)', overflow: 'hidden' }}>
            <span
              style={{
                display: 'block',
                width: `${citation.progress}%`,
                height: '100%',
                background: citation.synced ? 'var(--green, #35894a)' : 'var(--accent, #2f6fdd)',
                transition: 'width 0.25s ease',
              }}
            />
          </div>
        </div>
      </div>

      <div
        style={{
          margin: '0 22px 8px',
          display: 'flex',
          alignItems: 'center',
          gap: 7,
          padding: '5px 9px',
          border: '1px dashed var(--border, #dcdce2)',
          borderRadius: 6,
          background: 'var(--panel, #ffffff)',
          color: 'var(--muted, #6e6e78)',
          fontSize: 11.1,
        }}
      >
        <Icon name="database" size={10} />
        <span>
          {t(
            '演示使用内置 OpenAlex 快照，非实时查询；外部节点只用于补全引用脉络，不提供 DOI 链接。',
            'The demo uses a built-in OpenAlex snapshot, not a live query. External nodes only complete the lineage and carry no DOI links.',
          )}
        </span>
      </div>

      <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '0 22px 10px', flexWrap: 'wrap' }}>
        <span style={{ ...SECTION_LABEL, marginRight: 2 }}>{t('种子', 'SEED')}</span>
        {[
          { id: 'current', label: t('当前条目', 'Current paper'), count: seedItem ? 1 : 0 },
          { id: 'all', label: t('全部文献', 'Whole library'), count: state.items.length },
        ].map((entry) => {
          const active = citation.scope === entry.id
          return (
            <button
              key={entry.id}
              type="button"
              onClick={() => setScope(entry.id)}
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: 6,
                height: 25,
                padding: '0 9px',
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
        <span style={{ maxWidth: 300, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', color: 'var(--muted, #6e6e78)', fontSize: 11.7 }}>
          {citation.scope === 'all'
            ? t(`全部 ${state.items.length} 篇库内文献作为种子`, `All ${state.items.length} library papers as seeds`)
            : seedItem?.title || t('未选择条目', 'No paper selected')}
        </span>

        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 2, padding: 2, borderRadius: 5, border: '1px solid var(--border, #dcdce2)', background: 'var(--panel, #ffffff)' }}>
            {[
              { id: 'vertical', label: t('纵向', 'Vertical'), icon: 'arrow-down' },
              { id: 'horizontal', label: t('横向', 'Horizontal'), icon: 'arrow-right' },
            ].map((entry) => {
              const active = citation.layout === entry.id
              return (
                <button
                  key={entry.id}
                  type="button"
                  onClick={() => dispatch({ type: 'SET_CITATION', patch: { layout: entry.id } })}
                  style={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 4,
                    height: 20,
                    padding: '0 6px',
                    border: 0,
                    borderRadius: 3,
                    background: active ? 'var(--accent, #2f6fdd)' : 'transparent',
                    color: active ? 'var(--bg, #f7f7f9)' : 'var(--muted, #6e6e78)',
                    fontSize: 11.1,
                    cursor: 'pointer',
                  }}
                >
                  <Icon name={entry.icon} size={9} />
                  {entry.label}
                </button>
              )
            })}
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: 2, padding: 2, borderRadius: 5, border: '1px solid var(--border, #dcdce2)', background: 'var(--panel, #ffffff)' }}>
            {[
              { id: 'year', label: t('年份', 'Year') },
              { id: 'citations', label: t('引用量', 'Citations') },
            ].map((entry) => {
              const active = citation.colorBy === entry.id
              return (
                <button
                  key={entry.id}
                  type="button"
                  onClick={() => dispatch({ type: 'SET_CITATION', patch: { colorBy: entry.id } })}
                  style={{
                    height: 20,
                    padding: '0 6px',
                    border: 0,
                    borderRadius: 3,
                    background: active ? 'var(--accent, #2f6fdd)' : 'transparent',
                    color: active ? 'var(--bg, #f7f7f9)' : 'var(--muted, #6e6e78)',
                    fontSize: 11.1,
                    cursor: 'pointer',
                  }}
                >
                  {entry.label}
                </button>
              )
            })}
          </div>

          <label style={{ display: 'flex', alignItems: 'center', gap: 5, color: 'var(--muted, #6e6e78)', fontSize: 11.1 }}>
            <span>{t('外部', 'External')}</span>
            <input
              type="range"
              min={0}
              max={EXTERNAL_PAPERS.length}
              step={1}
              value={citation.external}
              onChange={(event) => dispatch({ type: 'SET_CITATION', patch: { external: Number(event.target.value) } })}
              style={{ width: 74, accentColor: 'var(--accent, #2f6fdd)', height: 14, margin: 0 }}
            />
            <span style={{ ...MONO, width: 16, textAlign: 'right' }}>{citation.external}</span>
          </label>
        </div>
      </div>

      <div style={{ flex: 1, minHeight: 0, display: 'flex', gap: 12, padding: '0 22px 20px' }}>
        <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 12 }}>
          <section className="app-card app-citation-canvas" style={{ ...CARD, flex: 1, minHeight: 250, position: 'relative', overflow: 'hidden' }}>
            <div style={{ position: 'absolute', top: 10, left: 12, zIndex: 2, display: 'flex', alignItems: 'center', gap: 7 }}>
              <span style={{ color: 'var(--text, #3a3a41)', fontSize: 13.7, fontWeight: 600 }}>{t('引用网络', 'Citation network')}</span>
              <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                {formatCount(visibleGraph.nodes.length)} {t('节点', 'NODES')} · {formatCount(visibleGraph.edges.length)} {t('边', 'EDGES')}
              </span>
            </div>

            {visibleGraph.nodes.length === 0 ? (
              <div style={{ height: '100%', display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 6, color: 'var(--faint, #9b9ba5)' }}>
                <Icon name="network" size={24} />
                <span style={{ fontSize: 13 }}>{t('没有可绘制的引用节点。', 'No citation nodes to draw.')}</span>
              </div>
            ) : (
              <svg
                viewBox={`0 0 ${W} ${H}`}
                preserveAspectRatio="xMidYMid meet"
                style={{ display: 'block', width: '100%', height: '100%' }}
                role="img"
                aria-label={t('按年份排布的引用网络', 'Citation network laid out by year')}
              >
                <title>{t('按年份排布的引用网络', 'Citation network laid out by year')}</title>
                <defs>
                  <marker id="app-citation-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
                    <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--faint, #9b9ba5)" />
                  </marker>
                </defs>

                {layout.years.map((year) => {
                  if (!year) return null
                  if (layout.vertical) {
                    const y = H - layout.padB - (layout.years.length > 1 ? layout.years.indexOf(year) / (layout.years.length - 1) : 0.5) * layout.innerH
                    return (
                      <g key={`year-${year}`}>
                        <line x1={layout.padL} x2={W - layout.padR} y1={y} y2={y} stroke="var(--border, #dcdce2)" strokeWidth="0.6" strokeDasharray="2 5" />
                        <text x={layout.padL - 10} y={y + 2.5} textAnchor="end" fill="var(--faint, #9b9ba5)" fontSize="7" fontFamily="var(--mono, monospace)">
                          {year}
                        </text>
                      </g>
                    )
                  }
                  const x = layout.padL + (layout.years.length > 1 ? layout.years.indexOf(year) / (layout.years.length - 1) : 0.5) * layout.innerW
                  return (
                    <g key={`year-${year}`}>
                      <line x1={x} x2={x} y1={layout.padT} y2={H - layout.padB} stroke="var(--border, #dcdce2)" strokeWidth="0.6" strokeDasharray="2 5" />
                      <text x={x} y={H - 20} textAnchor="middle" fill="var(--faint, #9b9ba5)" fontSize="7" fontFamily="var(--mono, monospace)">
                        {year}
                      </text>
                    </g>
                  )
                })}

                <text x={12} y={16} fill="var(--faint, #9b9ba5)" fontSize="7" fontFamily="var(--mono, monospace)">
                  {layout.vertical ? t('较新 ↑ / 较早 ↓', 'NEWER ↑ / OLDER ↓') : t('较早 ← 年份 → 较新', 'OLDER ← YEAR → NEWER')}
                </text>

                {visibleGraph.edges.map((edge) => {
                  const source = visibleNodeMap.get(edge.source)
                  const target = visibleNodeMap.get(edge.target)
                  const from = layout.positions.get(edge.source)
                  const to = layout.positions.get(edge.target)
                  if (!source || !target || !from || !to) return null
                  const dx = to.x - from.x
                  const dy = to.y - from.y
                  const length = Math.max(0.001, Math.sqrt(dx * dx + dy * dy))
                  const sourceRadius = (source.isSeed ? 9 : 5) + 2
                  const targetRadius = (target.isSeed ? 9 : 5) + 5
                  const active = selectedNode && (selectedNode.id === edge.source || selectedNode.id === edge.target)
                  return (
                    <line
                      key={edge.id}
                      x1={from.x + (dx / length) * sourceRadius}
                      y1={from.y + (dy / length) * sourceRadius}
                      x2={to.x - (dx / length) * targetRadius}
                      y2={to.y - (dy / length) * targetRadius}
                      stroke={active ? 'var(--accent, #2f6fdd)' : 'var(--faint, #9b9ba5)'}
                      strokeOpacity={active ? 0.66 : 0.34}
                      strokeWidth={active ? 1.5 : 0.9}
                      strokeDasharray={edge.kind === 'external' ? '3 3' : undefined}
                      markerEnd="url(#app-citation-arrow)"
                    />
                  )
                })}

                {visibleGraph.nodes.map((node) => {
                  const point = layout.positions.get(node.id)
                  if (!point) return null
                  const fill = citation.colorBy === 'year' ? yearColor(node.year) : citationColor(node.citations)
                  const radius = (node.isSeed ? (graph.scope === 'current' ? 9 : 6) : 4.4) + Math.min(4, Math.log10(1 + node.citations) * 0.55)
                  const selected = selectedNode?.id === node.id
                  const hovered = hoverId === node.id
                  const showLabel = labelIds.has(node.id)
                  const shapeProps = {
                    fill,
                    fillOpacity: node.external ? 0.72 : 0.92,
                    stroke: selected ? 'var(--text, #3a3a41)' : 'var(--panel, #ffffff)',
                    strokeWidth: selected ? 2.2 : 1.2,
                    strokeDasharray: node.external ? '3 2' : undefined,
                  }
                  return (
                    <g
                      key={node.id}
                      transform={`translate(${point.x} ${point.y})`}
                      style={{ cursor: 'pointer' }}
                      onMouseEnter={() => setHoverId(node.id)}
                      onMouseLeave={() => setHoverId((current) => (current === node.id ? null : current))}
                      onClick={() => selectNode(node)}
                      onDoubleClick={() => {
                        if (node.libraryKey) dispatch({ type: 'OPEN_ITEM', key: node.libraryKey })
                      }}
                    >
                      <title>{`${node.title} · ${node.year || 'n.d.'} · ${formatCount(node.citations)} ${t('次被引', 'citations')}`}</title>
                      {(node.isSeed || selected) && (
                        <circle r={radius + 6} fill="var(--accent, #2f6fdd)" fillOpacity={selected ? 0.16 : 0.1} />
                      )}
                      {node.role === 'seed' ? (
                        <circle r={radius} {...shapeProps} />
                      ) : node.role === 'ref' ? (
                        <polygon points={`0,${-radius * 1.2} ${radius},${radius * 0.8} ${-radius},${radius * 0.8}`} {...shapeProps} />
                      ) : node.role === 'citing' ? (
                        <polygon points={`0,${radius * 1.2} ${radius},${-radius * 0.8} ${-radius},${-radius * 0.8}`} {...shapeProps} />
                      ) : (
                        <polygon points={`0,${-radius * 1.2} ${radius * 1.1},0 0,${radius * 1.2} ${-radius * 1.1},0`} {...shapeProps} />
                      )}
                      {showLabel && (
                        <text
                          y={radius + 10}
                          textAnchor="middle"
                          fill="var(--text, #3a3a41)"
                          fontSize={node.isSeed ? 8 : 7.3}
                          fontWeight={node.isSeed ? 600 : 400}
                          fontFamily="var(--mono, monospace)"
                        >
                          {truncate(node.title, node.isSeed ? 30 : 22)}
                        </text>
                      )}
                      {hovered && (
                        <text y={radius + (showLabel ? 20 : 11)} textAnchor="middle" fill="var(--faint, #9b9ba5)" fontSize="6.5" fontFamily="var(--mono, monospace)">
                          {node.year || 'n.d.'} · {formatCount(node.citations)}
                        </text>
                      )}
                    </g>
                  )
                })}
              </svg>
            )}

            <div style={{ position: 'absolute', left: 12, bottom: 10, right: 12, display: 'flex', alignItems: 'center', flexWrap: 'wrap', gap: 10 }}>
              {Object.entries(ROLE_META).map(([id, meta]) => (
                <span key={id} style={{ display: 'inline-flex', alignItems: 'center', gap: 4, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                  <span style={{ color: meta.color, fontSize: 11.7 }}>{meta.glyph}</span>
                  {t(meta.zh, meta.en)}
                </span>
              ))}
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4, color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                <i style={{ width: 10, height: 6, border: '1px dashed var(--faint, #9b9ba5)', display: 'inline-block' }} />
                {t('外部', 'External')}
              </span>
              <span style={{ marginLeft: 'auto', display: 'inline-flex', alignItems: 'center', gap: 5, color: 'var(--faint, #9b9ba5)', fontSize: 9.8, ...MONO }}>
                {citation.colorBy === 'year' ? t('年份 早→晚', 'YEAR OLD→NEW') : t('引用量 少→多', 'CITATIONS LOW→HIGH')}
                <i
                  style={{
                    width: 54,
                    height: 5,
                    borderRadius: 999,
                    background:
                      citation.colorBy === 'year'
                        ? 'linear-gradient(90deg, #c3d2ea, #2f6fdd)'
                        : 'linear-gradient(90deg, #d9ccb6, #a85c1f)',
                    display: 'inline-block',
                  }}
                />
              </span>
            </div>

            {hoverNode && (
              <div
                style={{
                  position: 'absolute',
                  left: 12,
                  top: 34,
                  maxWidth: 330,
                  padding: '8px 10px',
                  border: '1px solid var(--border, #dcdce2)',
                  borderRadius: 7,
                  background: 'var(--panel, #ffffff)',
                  boxShadow: '0 8px 20px rgba(20, 20, 24, 0.12)',
                  pointerEvents: 'none',
                  zIndex: 2,
                }}
              >
                <div style={{ color: 'var(--text, #3a3a41)', fontSize: 13, fontWeight: 600, lineHeight: 1.4 }}>{hoverNode.title}</div>
                <div style={{ color: 'var(--muted, #6e6e78)', fontSize: 10.4, marginTop: 2 }}>{hoverNode.authors}</div>
                <div style={{ ...MONO, display: 'flex', gap: 8, marginTop: 4, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                  <span>{hoverNode.year || 'n.d.'}</span>
                  <span>{formatCount(hoverNode.citations)} {t('次被引', 'citations')}</span>
                  <span style={{ color: ROLE_META[hoverNode.role]?.color }}>{t(ROLE_META[hoverNode.role]?.zh || '参考文献', ROLE_META[hoverNode.role]?.en || 'Reference')}</span>
                  <span>{hoverNode.external ? t('外部', 'External') : t('库内', 'Library')}</span>
                </div>
              </div>
            )}
          </section>

          <section className="app-card app-citation-table" style={{ ...CARD, height: 230, flex: '0 0 230px', display: 'flex', flexDirection: 'column', overflow: 'hidden' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 3, padding: '7px 10px 0', borderBottom: '1px solid var(--border, #dcdce2)', flexWrap: 'wrap' }}>
              {tabs.map((tab) => {
                const active = activeTab.id === tab.id
                return (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => dispatch({ type: 'SET_CITATION', patch: { tab: tab.id } })}
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 5,
                      height: 27,
                      padding: '0 8px',
                      border: 0,
                      borderBottom: `2px solid ${active ? 'var(--accent, #2f6fdd)' : 'transparent'}`,
                      background: 'transparent',
                      color: active ? 'var(--text, #3a3a41)' : 'var(--muted, #6e6e78)',
                      fontSize: 12.4,
                      fontWeight: active ? 600 : 400,
                      cursor: 'pointer',
                    }}
                  >
                    {tab.label}
                    <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>{tab.rows.length}</span>
                  </button>
                )
              })}
              <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 7, paddingBottom: 4 }}>
                <label style={{ display: 'flex', alignItems: 'center', gap: 4, height: 23, padding: '0 7px', border: '1px solid var(--border, #dcdce2)', borderRadius: 4, background: 'var(--bg, #f7f7f9)' }}>
                  <Icon name="search" size={9} />
                  <input
                    value={citation.search}
                    placeholder={t('筛选标题、作者、年份…', 'Filter title, author, year…')}
                    onChange={(event) => dispatch({ type: 'SET_CITATION', patch: { search: event.target.value } })}
                    style={{ width: 150, border: 0, outline: 0, background: 'transparent', color: 'var(--text, #3a3a41)', fontSize: 11.1 }}
                  />
                </label>
                <button
                  type="button"
                  onClick={() => dispatch({ type: 'SET_CITATION', patch: { onlyLibrary: !citation.onlyLibrary } })}
                  style={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 4,
                    height: 23,
                    padding: '0 7px',
                    borderRadius: 4,
                    border: `1px solid ${citation.onlyLibrary ? 'var(--accent, #2f6fdd)' : 'var(--border, #dcdce2)'}`,
                    background: citation.onlyLibrary ? 'var(--accent, #2f6fdd)' : 'var(--panel, #ffffff)',
                    color: citation.onlyLibrary ? 'var(--bg, #f7f7f9)' : 'var(--muted, #6e6e78)',
                    fontSize: 11.1,
                    cursor: 'pointer',
                  }}
                >
                  <Icon name="library" size={9} />
                  {t('仅书库', 'Library only')}
                </button>
              </div>
            </div>

            <div style={{ flex: 1, minHeight: 0, overflowY: 'auto' }}>
              <div
                style={{
                  ...MONO,
                  display: 'grid',
                  gridTemplateColumns: 'minmax(0, 1fr) 44px 72px 58px 56px',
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
                <span>{t('论文 / 作者', 'PAPER / AUTHORS')}</span>
                <span>{t('年份', 'YEAR')}</span>
                <span>{t('角色', 'ROLE')}</span>
                <span style={{ textAlign: 'right' }}>{t('被引', 'CITED')}</span>
                <span style={{ textAlign: 'right' }}>{t('来源', 'SOURCE')}</span>
              </div>

              {visibleRows.length === 0 ? (
                <div style={{ padding: '18px 12px', color: 'var(--faint, #9b9ba5)', fontSize: 12.4 }}>
                  {t('没有匹配的文献。试试清空搜索或关闭「仅书库」。', 'No matching papers. Clear the search or turn off “Library only”.')}
                </div>
              ) : (
                visibleRows.map((node) => {
                  const meta = ROLE_META[node.role] || ROLE_META.ref
                  const active = selectedNode?.id === node.id
                  return (
                    <button
                      key={node.id}
                      type="button"
                      onClick={() => selectNode(node)}
                      onDoubleClick={() => {
                        if (node.libraryKey) dispatch({ type: 'OPEN_ITEM', key: node.libraryKey })
                      }}
                      style={{
                        display: 'grid',
                        gridTemplateColumns: 'minmax(0, 1fr) 44px 72px 58px 56px',
                        alignItems: 'center',
                        gap: 8,
                        width: '100%',
                        padding: '5px 10px',
                        border: 0,
                        borderBottom: '1px solid var(--border, #dcdce2)',
                        background: active ? 'var(--bg, #f7f7f9)' : 'transparent',
                        color: 'var(--text, #3a3a41)',
                        textAlign: 'left',
                        cursor: 'pointer',
                      }}
                    >
                      <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                        <span style={{ display: 'flex', alignItems: 'center', gap: 5, minWidth: 0 }}>
                          <span style={{ color: meta.color, fontSize: 9.8, flex: '0 0 auto' }}>{meta.glyph}</span>
                          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontSize: 12.4 }}>{node.title}</span>
                          {node.external && (
                            <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 8.5, border: '1px dashed var(--border, #dcdce2)', borderRadius: 3, padding: '0 3px', flex: '0 0 auto' }}>
                              EXT
                            </span>
                          )}
                        </span>
                        <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>
                          {node.authors || t('未知作者', 'Unknown authors')}
                          {node.venue ? ` · ${node.venue}` : ''}
                        </span>
                      </span>
                      <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.1 }}>{node.year || '—'}</span>
                      <span style={{ color: meta.color, fontSize: 10.4 }}>{t(meta.zh, meta.en)}</span>
                      <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 10.4, textAlign: 'right' }}>{formatCount(node.citations)}</span>
                      <span style={{ ...MONO, color: node.external ? 'var(--faint, #9b9ba5)' : 'var(--green, #35894a)', fontSize: 9.8, textAlign: 'right' }}>
                        {node.external ? t('外部', 'EXT') : t('库内', 'LIB')}
                      </span>
                    </button>
                  )
                })
              )}
            </div>

            <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '4px 10px', borderTop: '1px solid var(--border, #dcdce2)', color: 'var(--faint, #9b9ba5)', fontSize: 9.8, ...MONO }}>
              <span>
                {t(`显示 ${visibleRows.length} / ${filteredRows.length} 条`, `${visibleRows.length} / ${filteredRows.length} rows`)}
              </span>
              <span>·</span>
              <span>{t(`最多渲染 ${LIMIT} 行`, `Render limit ${LIMIT} rows`)}</span>
              {filteredRows.length > LIMIT && (
                <span style={{ color: 'var(--yellow, #9a7417)' }}>{t(`仅显示前 ${LIMIT} 条`, `Showing the first ${LIMIT}`)}</span>
              )}
              <span style={{ marginLeft: 'auto' }}>{t('双击行可在库内打开', 'Double-click to open library items')}</span>
            </div>
          </section>
        </div>

        <aside
          className="app-card app-citation-detail"
          style={{ ...CARD, width: 440, flex: '0 0 440px', minHeight: 0, overflowY: 'auto', padding: 14 }}
        >
          <div style={{ display: 'flex', alignItems: 'baseline', gap: 7, marginBottom: 10 }}>
            <span style={{ color: 'var(--text, #3a3a41)', fontSize: 15.6, fontWeight: 600 }}>{t('文献详情', 'Paper details')}</span>
            <span style={{ ...MONO, marginLeft: 'auto', color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
              {t('点击网络或列表中的节点', 'SELECT A NODE')}
            </span>
          </div>

          {!selectedNode ? (
            <div style={{ padding: '24px 12px', textAlign: 'center', color: 'var(--faint, #9b9ba5)' }}>
              <Icon name="book-open" size={22} />
              <p style={{ margin: '8px 0 0', fontSize: 12.4 }}>{t('点击网络中的节点或下方表格行', 'Select a node or table row')}</p>
            </div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 5 }}>
                <span
                  style={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 4,
                    height: 20,
                    padding: '0 7px',
                    borderRadius: 999,
                    border: `1px solid ${role.color}55`,
                    background: `${role.color}14`,
                    color: role.color,
                    fontSize: 10.4,
                    fontWeight: 600,
                  }}
                >
                  {role.glyph} {t(role.zh, role.en)}
                </span>
                <span
                  style={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 4,
                    height: 20,
                    padding: '0 7px',
                    borderRadius: 999,
                    border: '1px solid var(--border, #dcdce2)',
                    background: 'var(--bg, #f7f7f9)',
                    color: selectedNode.external ? 'var(--faint, #9b9ba5)' : 'var(--green, #35894a)',
                    fontSize: 10.4,
                  }}
                >
                  {selectedNode.external ? t('外部快照', 'External snapshot') : t('库内', 'Library')}
                </span>
                {status && (
                  <span
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 4,
                      height: 20,
                      padding: '0 7px',
                      borderRadius: 999,
                      border: `1px solid ${status.color}55`,
                      background: `${status.color}14`,
                      color: status.color,
                      fontSize: 10.4,
                    }}
                  >
                    {t(status.zh, status.en)}
                  </span>
                )}
              </div>

              <h2 style={{ margin: 0, color: 'var(--text, #3a3a41)', fontSize: 15, lineHeight: 1.4, fontWeight: 600 }}>
                {selectedNode.title}
              </h2>
              <p style={{ margin: 0, color: 'var(--muted, #6e6e78)', fontSize: 12.4, lineHeight: 1.5 }}>
                {selectedNode.authors || t('未知作者', 'Unknown authors')}
              </p>

              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 6 }}>
                {[
                  [t('年份', 'YEAR'), selectedNode.year || '—'],
                  [t('被引', 'CITED BY'), formatCount(selectedNode.citations)],
                  [t('来源', 'VENUE'), selectedNode.venue || '—'],
                  [t('角色', 'ROLE'), t(role.zh, role.en)],
                ].map(([label, value]) => (
                  <div key={label} style={{ padding: '6px 8px', borderRadius: 6, background: 'var(--bg, #f7f7f9)' }}>
                    <div style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.1 }}>{label}</div>
                    <div style={{ color: 'var(--text, #3a3a41)', fontSize: 12.4, marginTop: 2, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{value}</div>
                  </div>
                ))}
              </div>

              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4 }}>
                {(selectedNode.external ? selectedNode.topics : selectedNode.tags).map((tag) => (
                  <span
                    key={tag}
                    style={{
                      padding: '2px 6px',
                      borderRadius: 999,
                      border: '1px solid var(--border, #dcdce2)',
                      color: 'var(--muted, #6e6e78)',
                      fontSize: 10.4,
                      fontFamily: 'var(--mono, monospace)',
                    }}
                  >
                    {selectedNode.external ? TOPIC_LABELS[tag] || tag : tag}
                  </span>
                ))}
              </div>

              {selectedNode.abstract ? (
                <div>
                  <div style={{ ...SECTION_LABEL, marginBottom: 5 }}>{t('摘要', 'ABSTRACT')}</div>
                  <p
                    style={{
                      margin: 0,
                      color: 'var(--muted, #6e6e78)',
                      fontSize: 11.7,
                      lineHeight: 1.6,
                      display: '-webkit-box',
                      WebkitLineClamp: 6,
                      WebkitBoxOrient: 'vertical',
                      overflow: 'hidden',
                    }}
                  >
                    {selectedNode.abstract}
                  </p>
                </div>
              ) : (
                <div
                  style={{
                    padding: '8px 9px',
                    border: '1px dashed var(--border, #dcdce2)',
                    borderRadius: 6,
                    color: 'var(--faint, #9b9ba5)',
                    fontSize: 11.1,
                    lineHeight: 1.55,
                  }}
                >
                  {t(
                    '外部快照条目只提供标题、作者、年份与被引数，用于演示引用网络，不含 DOI 链接。',
                    'External snapshot entries only carry title, authors, year and citation count. They contain no DOI links.',
                  )}
                </div>
              )}

              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6, marginTop: 2 }}>
                {selectedNode.libraryKey && (
                  <button
                    type="button"
                    onClick={() => dispatch({ type: 'OPEN_ITEM', key: selectedNode.libraryKey })}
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
                      fontSize: 11.7,
                      cursor: 'pointer',
                    }}
                  >
                    <Icon name="book-open" size={10} />
                    {t('打开条目', 'Open item')}
                  </button>
                )}
                {canSeed && (
                  <button
                    type="button"
                    onClick={() => setAsSeed(selectedNode)}
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 5,
                      height: 26,
                      padding: '0 9px',
                      borderRadius: 5,
                      border: '1px solid var(--accent, #2f6fdd)',
                      background: 'var(--accent, #2f6fdd)',
                      color: 'var(--bg, #f7f7f9)',
                      fontSize: 11.7,
                      cursor: 'pointer',
                    }}
                  >
                    <Icon name="network" size={10} />
                    {t('设为种子', 'Use as seed')}
                  </button>
                )}
                {!canSeed && selectedNode.libraryKey && citation.scope === 'current' && (
                  <span
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 4,
                      height: 26,
                      padding: '0 9px',
                      borderRadius: 5,
                      border: '1px solid var(--border, #dcdce2)',
                      color: 'var(--faint, #9b9ba5)',
                      fontSize: 11.7,
                    }}
                  >
                    <Icon name="check" size={9} />
                    {t('当前种子', 'Current seed')}
                  </span>
                )}
                {selectedNode.url && (
                  <a
                    href={selectedNode.url}
                    target="_blank"
                    rel="noreferrer"
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 5,
                      height: 26,
                      padding: '0 9px',
                      borderRadius: 5,
                      border: '1px solid var(--border, #dcdce2)',
                      background: 'var(--panel, #ffffff)',
                      color: 'var(--muted, #6e6e78)',
                      fontSize: 11.7,
                      textDecoration: 'none',
                    }}
                  >
                    <Icon name="external-link" size={10} />
                    {t('打开原链接', 'Open link')}
                  </a>
                )}
              </div>

              <div style={{ marginTop: 2, paddingTop: 8, borderTop: '1px solid var(--border, #dcdce2)', color: 'var(--faint, #9b9ba5)', fontSize: 9.8, ...MONO }}>
                {t('数据源', 'SOURCE')} · {selectedNode.external ? t('OpenAlex 快照（演示）', 'OpenAlex snapshot (demo)') : 'OpenLiteratureTest'} · {selectedNode.id}
              </div>
            </div>
          )}
        </aside>
      </div>
    </div>
  )
}
