import { Fragment } from 'react'

function inlineNodes(text, keyPrefix = 'i') {
  const nodes = []
  let cursor = 0
  let index = 0
  const pushText = (value) => {
    if (value) nodes.push(<Fragment key={`${keyPrefix}-t${index++}`}>{value}</Fragment>)
  }
  const pattern = /(\[\[[^\]]+\]\]|\[[^\]]+\]\([^)]+\)|\*\*[^*]+\*\*|\*[^*]+\*|`[^`]+`|==[^=]+==|(^|\s)#[\w\u4e00-\u9fff][\w\u4e00-\u9fff-]*)/g
  let match
  while ((match = pattern.exec(text))) {
    const token = match[0]
    const start = match.index
    pushText(text.slice(cursor, start))
    cursor = start + token.length
    const key = `${keyPrefix}-${index++}`
    if (token.startsWith('[[') && token.endsWith(']]')) {
      const body = token.slice(2, -2)
      const [path, label] = body.split('|')
      nodes.push(
        <span className="md-wikilink" data-wikilink={path} key={key}>
          {label || path.split('/').filter(Boolean).pop()}
        </span>,
      )
    } else if (token.startsWith('[') && token.includes('](')) {
      const close = token.indexOf('](')
      const label = token.slice(1, close)
      const href = token.slice(close + 2, -1)
      nodes.push(
        <a className="md-link" href={href} target="_blank" rel="noreferrer" key={key}>
          {label}
        </a>,
      )
    } else if (token.startsWith('**')) {
      nodes.push(<strong key={key}>{inlineNodes(token.slice(2, -2), key)}</strong>)
    } else if (token.startsWith('*')) {
      nodes.push(<em key={key}>{inlineNodes(token.slice(1, -1), key)}</em>)
    } else if (token.startsWith('`')) {
      nodes.push(<code key={key}>{token.slice(1, -1)}</code>)
    } else if (token.startsWith('==')) {
      nodes.push(<mark key={key}>{token.slice(2, -2)}</mark>)
    } else if (token.trimStart().startsWith('#')) {
      nodes.push(
        <span className="md-hashtag" key={key}>
          {token.trimStart()}
        </span>,
      )
    }
  }
  pushText(text.slice(cursor))
  return nodes
}

export function InlineMarkdown({ text }) {
  return <>{inlineNodes(text, 'inline')}</>
}

function isBlockStart(line) {
  return (
    /^(#{1,6})\s+/.test(line) ||
    /^```/.test(line) ||
    /^>\s?/.test(line) ||
    /^([-*]|\d+\.)\s+/.test(line) ||
    /^---+\s*$/.test(line) ||
    /^\|.*\|/.test(line)
  )
}

export function parseBlocks(markdown) {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n')
  const blocks = []
  let offset = 0
  let index = 0
  while (index < lines.length) {
    const line = lines[index]
    if (!line.trim()) {
      offset += line.length + 1
      index += 1
      continue
    }
    const start = offset
    let end = offset
    let raw = ''
    let type = 'paragraph'
    let level = 0
    let lang = ''
    let rows = []

    if (/^(#{1,6})\s+/.test(line)) {
      const match = line.match(/^(#{1,6})\s+(.*)$/)
      level = match[1].length
      type = 'heading'
      raw = line
      end = offset + line.length
      index += 1
    } else if (/^```/.test(line)) {
      type = 'code'
      lang = line.slice(3).trim()
      const collected = [line]
      let cursor = index + 1
      while (cursor < lines.length) {
        collected.push(lines[cursor])
        if (/^```/.test(lines[cursor])) {
          cursor += 1
          break
        }
        cursor += 1
      }
      raw = collected.join('\n')
      end = offset + raw.length
      index = cursor
    } else if (/^>\s?/.test(line)) {
      type = 'quote'
      const collected = []
      let cursor = index
      while (cursor < lines.length && /^>\s?/.test(lines[cursor])) {
        collected.push(lines[cursor])
        cursor += 1
      }
      raw = collected.join('\n')
      end = offset + raw.length
      index = cursor
    } else if (/^---+\s*$/.test(line)) {
      type = 'hr'
      raw = line
      end = offset + line.length
      index += 1
    } else if (/^([-*]|\d+\.)\s+/.test(line)) {
      type = 'list'
      const collected = []
      let cursor = index
      while (cursor < lines.length && (/^([-*]|\d+\.)\s+/.test(lines[cursor]) || /^\s{2,}\S/.test(lines[cursor]))) {
        collected.push(lines[cursor])
        cursor += 1
      }
      raw = collected.join('\n')
      end = offset + raw.length
      index = cursor
    } else if (/^\|.*\|/.test(line) && index + 1 < lines.length && /^\|[\s:|-]+\|/.test(lines[index + 1])) {
      type = 'table'
      const collected = []
      let cursor = index
      while (cursor < lines.length && /^\|.*\|/.test(lines[cursor])) {
        collected.push(lines[cursor])
        cursor += 1
      }
      raw = collected.join('\n')
      rows = collected.map((row) =>
        row
          .slice(1, -1)
          .split('|')
          .map((cell) => cell.trim()),
      )
      end = offset + raw.length
      index = cursor
    } else {
      const collected = []
      let cursor = index
      while (cursor < lines.length && lines[cursor].trim() && !isBlockStart(lines[cursor])) {
        collected.push(lines[cursor])
        cursor += 1
      }
      raw = collected.join('\n')
      end = offset + raw.length
      index = cursor
    }
    blocks.push({ id: `block-${blocks.length}`, type, level, lang, raw, start, end, text: raw, rows })
    offset = end
    // consume the newline between blocks so offsets stay exact
    if (index < lines.length) offset += 1
  }
  return blocks
}

function imageSource(item, src) {
  if (!item) return src
  if (/^https?:/i.test(src)) return src
  const file = item.files.find((entry) => entry.name === src || entry.name.endsWith(src.replace(/^\.?\//, '')))
  if (file?.preview) return file.preview
  if (src.includes('first-page')) return item.previewPages?.[0]?.image || ''
  return src
}

function quoteBody(raw) {
  return raw
    .split('\n')
    .map((line) => line.replace(/^>\s?/, ''))
    .join('\n')
}

export function MarkdownBlocks({ markdown, item, onWikiLink, className = '' }) {
  const blocks = parseBlocks(markdown)
  return (
    <div className={`md-body ${className}`}>
      {blocks.map((block) => (
        <MarkdownBlock key={block.id} block={block} item={item} onWikiLink={onWikiLink} />
      ))}
    </div>
  )
}

export function MarkdownBlock({ block, item, onWikiLink, active, onClick }) {
  const common = { onClick, className: `md-block ${active ? 'active' : ''}` }
  if (block.type === 'heading') {
    const Tag = `h${Math.min(6, block.level + 1)}`
    return (
      <Tag className={`md-heading md-h${block.level}`} onClick={onClick}>
        <InlineMarkdown text={block.raw.replace(/^#{1,6}\s+/, '')} />
      </Tag>
    )
  }
  if (block.type === 'hr') return <hr className="md-hr" />
  if (block.type === 'code') {
    const lines = block.raw.split('\n')
    const body = lines.slice(1, lines[lines.length - 1] === '```' ? -1 : undefined).join('\n')
    return (
      <pre className="md-code" {...common}>
        <code>{body}</code>
      </pre>
    )
  }
  if (block.type === 'quote') {
    const body = quoteBody(block.raw)
    const lines = body.split('\n')
    const callout = lines[0]?.match(/^\[!(\w+)\]\s*(.*)$/)
    if (callout) {
      return (
        <div className={`md-callout ${callout[1]}`} {...common}>
          {callout[2] ? <div className="md-callout-title">{callout[2]}</div> : null}
          {lines.slice(1).map((line, index) => (
            <div className="md-callout-line" key={index}>
              <InlineMarkdown text={line} />
            </div>
          ))}
        </div>
      )
    }
    return (
      <blockquote className="md-quote" {...common}>
        {lines.map((line, index) => (
          <p key={index}>
            <InlineMarkdown text={line} />
          </p>
        ))}
      </blockquote>
    )
  }
  if (block.type === 'list') {
    return (
      <div className="md-list" {...common}>
        {block.raw.split('\n').map((line, index) => {
          const check = line.match(/^\s*[-*]\s+\[( |x|X)\]\s+(.*)$/)
          if (check) {
            return (
              <div className="md-task" key={index}>
                <span className={`md-check ${check[1].toLowerCase() === 'x' ? 'done' : ''}`} />
                <span>
                  <InlineMarkdown text={check[2]} />
                </span>
              </div>
            )
          }
          const match = line.match(/^\s*(?:[-*]|\d+\.)\s+(.*)$/)
          return (
            <div className="md-list-line" key={index}>
              <span className="md-bullet">{/^\s*\d+\./.test(line) ? line.trim().split('.')[0] + '.' : '•'}</span>
              <span>
                <InlineMarkdown text={match ? match[1] : line} />
              </span>
            </div>
          )
        })}
      </div>
    )
  }
  if (block.type === 'table') {
    return (
      <table className="md-table" {...common}>
        <thead>
          <tr>
            {block.rows[0].map((cell, index) => (
              <th key={index}>{cell}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {block.rows.slice(2).map((row, rowIndex) => (
            <tr key={rowIndex}>
              {row.map((cell, cellIndex) => (
                <td key={cellIndex}>
                  <InlineMarkdown text={cell} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    )
  }
  const body = block.raw.trim()
  if (/^!\[[^\]]*\]\([^)]+\)$/.test(body)) {
    const match = body.match(/^!\[([^\]]*)\]\(([^)]+)\)$/)
    return (
      <figure className="md-figure" {...common}>
        <img src={imageSource(item, match[2])} alt={match[1]} loading="lazy" />
        {match[1] ? <figcaption>{match[1]}</figcaption> : null}
      </figure>
    )
  }
  const image = body.match(/^!\[([^\]]*)\]\(([^)]+)\)/)
  if (image) {
    return (
      <figure className="md-figure" {...common}>
        <img src={imageSource(item, image[2])} alt={image[1]} loading="lazy" />
      </figure>
    )
  }
  return (
    <p className="md-paragraph" {...common}>
      <InlineMarkdown text={block.raw} />
    </p>
  )
}

export function markdownPreview(markdown, limit = 220) {
  const plain = markdown
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/!\[[^\]]*\]\([^)]*\)/g, ' ')
    .replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g, '$2')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/[>*_`~]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
  return plain.length > limit ? `${plain.slice(0, limit)}…` : plain
}

export function replaceBlock(markdown, block, nextRaw) {
  return `${markdown.slice(0, block.start)}${nextRaw}${markdown.slice(block.end)}`
}
