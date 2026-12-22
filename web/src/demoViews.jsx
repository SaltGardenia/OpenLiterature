import { useState } from 'react'
import DemoIcon from './demoIcons'
import { collections, papers } from './demoData'

export function Sidebar({ collection, onCollection, onOpenPaper, selectedPaper, showToast }) {
  return (
    <aside className="demo-sidebar">
      <div className="demo-side-head">
        <span>文库</span>
        <div className="demo-side-actions">
          <button type="button" className="demo-icon-button" title="新建文件夹" onClick={() => showToast('演示：新建文件夹')}>
            <DemoIcon name="plus" size={12} />
          </button>
          <button type="button" className="demo-icon-button" title="打开文件夹" onClick={() => showToast('演示：打开本地文件夹')}>
            <DemoIcon name="folder" size={12} />
          </button>
          <button type="button" className="demo-icon-button" title="刷新书库" onClick={() => showToast('演示：书库已刷新')}>
            <DemoIcon name="refresh" size={12} />
          </button>
        </div>
      </div>

      <div className="demo-tree">
        <button
          type="button"
          className={`demo-tree-item ${collection === 'all' ? 'active' : ''}`}
          onClick={() => onCollection('all')}
        >
          <DemoIcon name="chevron" size={10} />
          <span>OpenLiterature</span>
        </button>
        <div className="demo-tree-sub">
          <span>items</span>
          <span>{papers.length}</span>
        </div>
      </div>

      <p className="demo-side-label">收藏集</p>
      <div className="demo-collections">
        {collections.map((item) => {
          const count = papers.filter(item.match).length
          return (
            <button
              type="button"
              key={item.id}
              className={`demo-collection ${collection === item.id ? 'active' : ''}`}
              onClick={() => onCollection(item.id)}
            >
              <span>{item.label}</span>
              <span>{count}</span>
            </button>
          )
        })}
      </div>

      <p className="demo-side-label">最近文献</p>
      <div className="demo-side-list">
        {papers.map((paper) => (
          <button
            type="button"
            key={paper.id}
            className={`demo-side-paper ${selectedPaper?.id === paper.id ? 'active' : ''}`}
            onClick={() => onOpenPaper(paper)}
            title={paper.title}
          >
            {paper.title}
          </button>
        ))}
      </div>

      <button type="button" className="demo-quick-add" onClick={() => showToast('演示：拖入 PDF 即可导入')}>
        <DemoIcon name="download" size={14} />
        <span>
          <strong>快速添加 PDF</strong>
          <em>点击选择，或把 PDF 拖到这里</em>
        </span>
      </button>
    </aside>
  )
}

export function Overview({ items, total, selectedPaper, onOpenPaper, onClear, collectionLabel, query, showToast }) {
  return (
    <div className="demo-overview">
      <div className="demo-page-head">
        <span className="demo-page-title">总览</span>
        <span className="demo-count">
          {items.length} SHOWN · {total} TOTAL
        </span>
        <div className="demo-table-tools">
          <button type="button" className="demo-plain-button" onClick={() => showToast('演示：列设置')}>
            列
          </button>
          <button type="button" className="demo-plain-button" onClick={() => showToast('演示：按添加时间排序')}>
            排序 · 添加时间
          </button>
        </div>
      </div>

      <div className="demo-table">
        <div className="demo-table-head">
          <span>标题</span>
          <span className="demo-col-type">类型</span>
          <span className="demo-col-year">年份</span>
          <span className="demo-col-source">来源</span>
          <span className="demo-col-publisher">出版社</span>
          <span className="demo-col-tags">标签</span>
        </div>

        {items.length === 0 ? (
          <div className="demo-empty">
            <p>没有匹配「{query || collectionLabel}」的文献。</p>
            <button type="button" className="demo-secondary-button" onClick={onClear}>
              清除筛选
            </button>
          </div>
        ) : (
          items.map((paper) => (
            <button
              type="button"
              key={paper.id}
              className={`demo-table-row ${selectedPaper?.id === paper.id ? 'active' : ''}`}
              onClick={() => onOpenPaper(paper)}
            >
              <span className="demo-title-cell">
                <DemoIcon name="doc" size={11} />
                <span>{paper.title}</span>
              </span>
              <span className="demo-type demo-col-type">
                <DemoIcon name="external" size={9} />
                {paper.type}
              </span>
              <span className="demo-col-year">{paper.year}</span>
              <span className="demo-col-source demo-muted">{paper.source}</span>
              <span className="demo-col-publisher demo-muted">{paper.publisher}</span>
              <span className="demo-tags demo-col-tags">
                {paper.tags.map((tag) => (
                  <em className="demo-tag" key={tag}>
                    {tag}
                  </em>
                ))}
              </span>
            </button>
          ))
        )}
      </div>
    </div>
  )
}

export function Detail({ paper, onAgent, showToast }) {
  const [authorsExpanded, setAuthorsExpanded] = useState(false)

  if (!paper) {
    return null
  }

  const authors = authorsExpanded && paper.fullAuthors ? paper.fullAuthors : paper.authors
  const metadata = [
    ['类型', paper.type],
    ['日期', paper.date || '—'],
    ['卷', '—'],
    ['期', '—'],
    ['页码', '—'],
    ['来源', paper.source],
    ['出版社', paper.publisher],
    ['语言', '—'],
    ['DOI', paper.doi || '—'],
  ]

  return (
    <div className="demo-detail">
      <div className="demo-detail-meta">
        <span className="demo-detail-year">
          <i aria-hidden="true" />
          {paper.type} · {paper.year}
        </span>
        <div className="demo-detail-actions">
          {['Paper', 'Code', 'Project', '笔记', '文件夹'].map((action) => (
            <button
              type="button"
              key={action}
              className="demo-chip-button"
              onClick={() => showToast(`演示：打开 ${action}`)}
            >
              {action}
            </button>
          ))}
        </div>
      </div>

      <h3>
        {paper.title}
        <button
          type="button"
          className="demo-inline-icon"
          title="编辑标题"
          onClick={() => showToast('演示：编辑标题')}
        >
          <DemoIcon name="pencil" size={12} />
        </button>
      </h3>

      <p className="demo-authors">{authors}</p>
      {paper.fullAuthors && (
        <button type="button" className="demo-link-button" onClick={() => setAuthorsExpanded((value) => !value)}>
          {authorsExpanded ? '收起作者列表' : `展开全部 ${paper.authorCount || 12} 位作者`}
        </button>
      )}

      <p className="demo-detail-venue">
        {paper.venue} · {paper.year}
      </p>

      <div className="demo-detail-tags">
        {paper.tags.map((tag) => (
          <em className="demo-tag" key={tag}>
            {tag}
          </em>
        ))}
      </div>

      <p className="demo-section-label">文件夹内容 · 2</p>
      <div className="demo-files">
        {[
          ['notes.md', 'MARKDOWN'],
          ['paper.pdf', 'PDF'],
        ].map(([file, type]) => (
          <button
            type="button"
            key={file}
            className="demo-file"
            onClick={() => showToast(`演示：打开 ${file}`)}
          >
            <DemoIcon name="doc" size={13} />
            <span>{file}</span>
            <span className="demo-file-type">{type}</span>
          </button>
        ))}
      </div>

      <div className="demo-section-row">
        <p className="demo-section-label">摘要</p>
        <button
          type="button"
          className="demo-chip-button"
          onClick={() => {
            showToast('演示：正在抓取元数据')
            onAgent('补齐当前论文的元数据与链接')
          }}
        >
          <DemoIcon name="download" size={11} />
          抓取元数据
        </button>
      </div>
      <p className="demo-abstract">{paper.abstract}</p>

      <p className="demo-section-label">元数据</p>
      <dl className="demo-metadata">
        {metadata.map(([key, value]) => (
          <div className="demo-metadata-row" key={key}>
            <dt>{key}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </div>
  )
}
