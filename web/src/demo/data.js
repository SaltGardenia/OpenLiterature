import raw from './data/library.json'

export const library = raw
export const libraryPath = raw.libraryPath
export const templates = raw.templates
export const providers = raw.providers
export const activeProvider = raw.activeProvider
export const activeModel = raw.activeModel

export const STATUS = {
  to_read: { zh: '待读', en: 'To read', color: '#9a7417' },
  reading: { zh: '在读', en: 'Reading', color: '#2f6fdd' },
  read: { zh: '已读', en: 'Read', color: '#35894a' },
  important: { zh: '重点', en: 'Key', color: '#c44545' },
  archived: { zh: '归档', en: 'Archived', color: '#7c4dbb' },
  unmarked: { zh: '未标记', en: 'Unmarked', color: '#9b9ba5' },
}

export const STATUS_ORDER = ['to_read', 'reading', 'read', 'important', 'archived', 'unmarked']

export const TYPE_COLORS = {
  journalArticle: '#2f6fdd',
  conferencePaper: '#7c4dbb',
  book: '#a85c1f',
  bookSection: '#a85c1f',
  thesis: '#35894a',
  report: '#9a7417',
  preprint: '#1f7f8c',
  webpage: '#c44545',
  blogPost: '#c44545',
  note: '#6e6e78',
  dataset: '#1f7f8c',
  software: '#2f6fdd',
}

export const TAG_PALETTE = [
  '#2f6fdd',
  '#35894a',
  '#a85c1f',
  '#7c4dbb',
  '#1f7f8c',
  '#c44545',
  '#9a7417',
  '#b0518a',
  '#4c7a34',
  '#3b6e9e',
  '#8a5a2b',
  '#6a5acd',
  '#2f8f6f',
  '#ad4f4f',
  '#7f7f2f',
  '#8e5b9e',
]

export function creatorName(creator) {
  return [creator.first, creator.last].filter(Boolean).join(' ')
}

export function creatorLine(item, lang, limit = 6) {
  if (!item.creators.length) return lang === 'en' ? 'No authors' : '暂无作者'
  const names = item.creators.slice(0, limit).map(creatorName).join(', ')
  if (item.creatorCount <= limit) return item.creators.map(creatorName).join(', ')
  return lang === 'en'
    ? `${names} et al. (${item.creatorCount} authors)`
    : `${names} 等 ${item.creatorCount} 位作者`
}

export function typeColor(type) {
  return TYPE_COLORS[type] || '#9b9ba5'
}

export function statusMeta(status) {
  return STATUS[status] || STATUS.unmarked
}

export function buildTagColors(items) {
  const names = [...new Set(items.flatMap((item) => item.tags))].sort()
  return new Map(names.map((name, index) => [name, TAG_PALETTE[index % TAG_PALETTE.length]]))
}

export function tagCounts(items) {
  const counts = new Map()
  for (const item of items) {
    for (const tag of item.tags) counts.set(tag, (counts.get(tag) || 0) + 1)
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
}

export function formatCount(value) {
  return new Intl.NumberFormat('en-US').format(value)
}

export function formatBytes(bytes) {
  if (bytes >= 1_048_576) return `${(bytes / 1_048_576).toFixed(1)} MB`
  if (bytes >= 1_024) return `${Math.round(bytes / 1_024)} KB`
  return `${bytes} B`
}

export function shortDate(value) {
  return value ? String(value).slice(0, 16) : ''
}

export function relativeTime(value, lang = 'zh') {
  if (!value) return ''
  const then = new Date(value.replace(' ', 'T')).getTime()
  const seconds = Math.max(0, Math.floor((Date.now() - then) / 1000))
  if (seconds < 60) return lang === 'en' ? 'just now' : '刚刚'
  if (seconds < 3600) {
    const n = Math.floor(seconds / 60)
    return lang === 'en' ? `${n} min ago` : `${n} 分钟前`
  }
  if (seconds < 86400) {
    const n = Math.floor(seconds / 3600)
    return lang === 'en' ? `${n} h ago` : `${n} 小时前`
  }
  const n = Math.floor(seconds / 86400)
  return lang === 'en' ? `${n} d ago` : `${n} 天前`
}

export function itemByKey(items, key) {
  return items.find((item) => item.key === key)
}

export function noteOutline(note) {
  return note
    .split('\n')
    .map((line) => {
      const match = line.match(/^(#{1,4})\s+(.*)$/)
      return match ? { level: match[1].length, text: match[2].trim() } : null
    })
    .filter(Boolean)
}

export function notePlainText(note) {
  return note
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/!\[[^\]]*\]\([^)]*\)/g, ' ')
    .replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g, '$2 $1')
    .replace(/\[[^\]]*\]\([^)]*\)/g, ' ')
    .replace(/[#>*_`~\-]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
}

export function citationText(item) {
  const authors = item.creators.slice(0, 3).map(creatorName).join(', ')
  const suffix = item.creatorCount > 3 ? (item.creatorCount > 6 ? ' et al.' : ' 等') : ''
  const year = item.year || 'n.d.'
  const venue = item.publication || item.publisher || ''
  const volume = item.volume ? `, ${item.volume}` : ''
  const issue = item.issue ? `(${item.issue})` : ''
  const pages = item.pages ? `, ${item.pages}` : ''
  const doi = item.doi ? ` DOI: ${item.doi}` : ''
  return `${authors}${suffix} (${year}). ${item.title}. ${venue}${volume}${issue}${pages}.${doi}`.replace(/\s+/g, ' ').trim()
}

export function computeStats(items) {
  const tags = new Set()
  const authors = new Set()
  let withPdf = 0
  let withNotes = 0
  let withAbstract = 0
  let withDoi = 0
  let withAuthors = 0
  let linked = 0
  let links = 0
  let noteChars = 0
  const status = Object.fromEntries(STATUS_ORDER.map((key) => [key, 0]))
  const years = new Map()
  const tagMap = new Map()
  const authorMap = new Map()
  const matrix = new Map()

  for (const item of items) {
    for (const tag of item.tags) {
      tags.add(tag)
      tagMap.set(tag, (tagMap.get(tag) || 0) + 1)
      if (item.year) {
        let row = matrix.get(tag)
        if (!row) matrix.set(tag, (row = new Map()))
        row.set(item.year, (row.get(item.year) || 0) + 1)
      }
    }
    if (item.creatorCount) {
      withAuthors += 1
      for (const creator of item.creators) {
        const name = creatorName(creator)
        if (!name) continue
        authors.add(name)
        authorMap.set(name, (authorMap.get(name) || 0) + 1)
      }
    }
    if (item.files.some((file) => file.kind === 'pdf')) withPdf += 1
    if (item.note.trim()) withNotes += 1
    if (item.abstract.trim()) withAbstract += 1
    if (item.doi.trim()) withDoi += 1
    if (item.links.length) linked += 1
    links += item.links.length
    noteChars += notePlainText(item.note).length
    status[item.status] = (status[item.status] || 0) + 1
    if (item.year) {
      const year = Number(item.year)
      const entry = years.get(year) || { year, count: 0 }
      entry.count += 1
      years.set(year, entry)
    }
  }

  const yearList = [...years.values()].sort((a, b) => a.year - b.year)
  let running = 0
  for (const entry of yearList) {
    running += entry.count
    entry.cumulative = running
  }
  const yearValues = yearList.map((entry) => entry.year)
  let buckets = yearList
  if (yearValues.length && yearValues[yearValues.length - 1] - yearValues[0] > 18) {
    const start = yearValues[0]
    const end = yearValues[yearValues.length - 1]
    const size = 5
    const bucketMap = new Map()
    for (const entry of yearList) {
      const startYear = start + Math.floor((entry.year - start) / size) * size
      const bucket = bucketMap.get(startYear) || {
        year: `${startYear}–${Math.min(startYear + size - 1, end)}`,
        count: 0,
        cumulative: 0,
      }
      bucket.count += entry.count
      bucket.cumulative = entry.cumulative
      bucketMap.set(startYear, bucket)
    }
    buckets = [...bucketMap.entries()].sort((a, b) => a[0] - b[0]).map(([, value]) => value)
  }

  const total = items.length || 1
  const coverage = {
    pdf: withPdf,
    notes: withNotes,
    abstract: withAbstract,
    doi: withDoi,
    tags: items.filter((item) => item.tags.length).length,
    authors: withAuthors,
    links: linked,
  }
  const scoreParts = [
    withPdf / total,
    withNotes / total,
    withAbstract / total,
    withDoi / total,
    coverage.tags / total,
    withAuthors / total,
    linked / total,
  ]
  const score = Math.round((scoreParts.reduce((a, b) => a + b, 0) / scoreParts.length) * 100)

  return {
    total: items.length,
    tags: tags.size,
    authors: authors.size,
    withPdf,
    withNotes,
    withAbstract,
    withDoi,
    withAuthors,
    linked,
    links,
    noteChars,
    status,
    years: yearList,
    buckets,
    tagMap,
    authorMap,
    matrix,
    coverage,
    score,
  }
}

export function makeCitationKey(item, formula = 'auth.lower + shorttitle(3, 3) + year') {
  const first = item.creators[0]
  const auth = (first?.last || first?.first || 'anon').split(/\s+/).pop().toLowerCase()
  const titleWords = item.title
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, ' ')
    .split(/\s+/)
    .filter(Boolean)
  const short = titleWords.slice(0, 3).join('')
  const year = item.year || 'nd'
  if (formula.includes('authEtAl')) {
    const names = item.creators.slice(0, 3).map((creator) => (creator.last || creator.first || 'anon').toLowerCase())
    return `${names.join('')}${year}`
  }
  if (formula.startsWith('auth.lower + year')) return `${auth}${year}`
  if (formula.includes("auth + '_' + year")) return `${auth}_${year}`
  return `${auth}${short}${year}`
}

export function bibtexEntry(item, options = {}, key = '') {
  const typeMap = {
    preprint: 'misc',
    journalArticle: 'article',
    conferencePaper: 'inproceedings',
    book: 'book',
    bookSection: 'incollection',
    thesis: 'phdthesis',
    report: 'techreport',
  }
  const type = typeMap[item.type] || 'misc'
  const fields = []
  const push = (name, value) => {
    if (value === undefined || value === null || value === '') return
    let text = String(value)
    if (options.escape !== false) {
      text = text.replace(/([&%$#_{}])/g, '\\$1').replace(/~/g, '\\textasciitilde{}')
    }
    fields.push(`  ${name} = {${text}}`)
  }
  const authors = item.creators
    .map((creator) => [creator.last, creator.first].filter(Boolean).join(', '))
    .filter(Boolean)
    .join(' and ')
  push('title', item.title)
  push('author', authors)
  push('year', item.year)
  push('date', options.biblatex ? item.date : '')
  push('journal', type === 'article' ? item.publication : '')
  push('booktitle', type === 'inproceedings' || type === 'incollection' ? item.publication : '')
  push('publisher', item.publisher)
  push('volume', item.volume)
  push('number', item.issue)
  push('pages', item.pages)
  push('doi', item.doi)
  push('url', item.url)
  push('eprint', item.type === 'preprint' ? item.key.split('-').slice(-1)[0] : '')
  push('archivePrefix', item.type === 'preprint' ? 'arXiv' : '')
  if (options.abstract) push('abstract', item.abstract)
  if (options.keywords) push('keywords', item.tags.join(', '))
  if (options.notes) push('note', notePlainText(item.note).slice(0, 500))
  if (options.file) push('file', item.files.find((file) => file.kind === 'pdf')?.name || '')
  const outputKey = options.lowercase === false ? key : key.toLowerCase()
  return `@${type}{${outputKey},\n${fields.join(',\n')}\n}`
}

export function humanSchedule(rule) {
  if (!rule) return '自定义'
  const time = `${String(rule.hour ?? 9).padStart(2, '0')}:${String(rule.minute ?? 0).padStart(2, '0')}`
  const n = rule.interval || 1
  if (rule.unit === 'minute') return `每 ${n} 分钟`
  if (rule.unit === 'hourly') return n === 1 ? `每小时 ${time}` : `每 ${n} 小时 ${time}`
  if (rule.unit === 'daily') return n === 1 ? `每天 ${time}` : `每 ${n} 天 ${time}`
  if (rule.unit === 'weekly') {
    const names = ['一', '二', '三', '四', '五', '六', '日']
    const days = (rule.weekdays || [1]).map((day) => names[(day + 6) % 7]).join('、')
    return `每${n === 1 ? '' : ` ${n} `}周 ${days} ${time}`
  }
  if (rule.unit === 'monthly') {
    const days = (rule.month_days || [1]).join(', ')
    return `每 ${n} 个月 ${days} 日 ${time}`
  }
  if (rule.unit === 'yearly') {
    const month = rule.months?.[0] || 1
    const day = rule.month_days?.[0] || 1
    return `每 ${n} 年 ${month} 月 ${day} 日 ${time}`
  }
  return '自定义'
}

export function nowStamp() {
  const date = new Date()
  const pad = (value) => String(value).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

export function addMinutes(minutes, from = Date.now()) {
  return from + minutes * 60_000
}

export function formatStamp(timestamp) {
  if (!timestamp) return '—'
  const date = new Date(timestamp)
  const pad = (value) => String(value).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

export function uid(prefix = 'id') {
  return `${prefix}-${Math.random().toString(16).slice(2, 10)}`
}
