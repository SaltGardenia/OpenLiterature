import { useMemo, useState } from 'react'
import Icon from '../Icon'
import { nowStamp } from '../data'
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
  padding: '14px 16px',
}

const INPUT = {
  width: '100%',
  height: 30,
  padding: '0 9px',
  border: '1px solid var(--border, #d9d9e0)',
  borderRadius: 6,
  background: 'var(--bg, #f5f5f8)',
  color: 'var(--text, #33333a)',
  fontSize: 14.3,
  outline: 'none',
}

const HINT = {
  margin: 0,
  color: 'var(--faint, #9b9ba5)',
  fontSize: 12.4,
  lineHeight: 1.6,
}

function normalizePath(path) {
  return String(path || '').replace(/\/+$/, '')
}

function skillSource(skill, t) {
  return `---
name: ${skill.name}
description: ${skill.description}
---

# ${skill.name}

## ${t('何时使用', 'When to use')}
- ${t('当用户要求精读、总结、对比论文，或需要把结论写回笔记时。', 'When the user asks to read, summarize or compare papers, or write results back to notes.')}
- ${t('当任务需要一组稳定的步骤，而不是一次性的自由对话时。', 'When a task benefits from a stable workflow instead of a one-off chat.')}

## ${t('工作流', 'Workflow')}
1. ${t('读取当前条目的 notes.md、paper.pdf 与元数据。', 'Read the current item’s notes.md, paper.pdf and metadata.')}
2. ${t('按默认模板提取研究背景、相关工作、核心方法、实验与结论。', 'Extract background, related work, method, experiments and conclusions using the default template.')}
3. ${t('把结构化结果写回 notes.md，关键结果保留具体数字。', 'Write the structured result back to notes.md, keeping concrete numbers.')}
4. ${t('用 [[双链]] 关联相关文献，并给出可继续追问的问题。', 'Link related papers with [[wikilinks]] and list follow-up questions.')}

## ${t('边界', 'Boundaries')}
- ${t('只读取书库内的文件；不修改原始 PDF。', 'Read files inside the library only; never modify the original PDF.')}
- ${t('无法核实的链接与 DOI 留空，不编造。', 'Leave unverified links and DOIs empty; never invent them.')}

## ${t('说明', 'Notes')}
${t('技能按需加载：只有当前任务匹配 description 时，Agent 才会读取这个 SKILL.md。', 'Skills load on demand: the agent reads this SKILL.md only when the task matches the description.')}
`
}

export default function SkillsPage() {
  const { state, dispatch, t, addTimer } = useDemo()
  const [pathInput, setPathInput] = useState('')
  const [expanded, setExpanded] = useState(() => new Set(state.skills[0] ? [state.skills[0].name] : []))
  const [scanning, setScanning] = useState(false)
  const [scannedAt, setScannedAt] = useState('')
  const [scanCount, setScanCount] = useState(state.skills.length)

  const pathRows = useMemo(
    () =>
      state.skillsPaths.map((path) => {
        const base = normalizePath(path)
        const count = state.skills.filter((skill) => normalizePath(skill.path).startsWith(base)).length
        return { path, count }
      }),
    [state.skills, state.skillsPaths],
  )

  function addPath() {
    const path = pathInput.trim()
    if (!path) return
    if (state.skillsPaths.includes(path)) {
      dispatch({ type: 'NOTICE', text: t('该路径已存在', 'This path already exists'), kind: 'warning' })
      return
    }
    dispatch({ type: 'ADD_SKILL_PATH', path, skills: state.skills })
    setPathInput('')
    dispatch({ type: 'NOTICE', text: t(`已添加技能路径：${path}`, `Skill path added: ${path}`), kind: 'success' })
  }

  function scan() {
    if (scanning) return
    setScanning(true)
    addTimer(() => {
      setScanning(false)
      setScanCount(state.skills.length)
      setScannedAt(nowStamp())
      dispatch({ type: 'NOTICE', text: t(`发现 ${state.skills.length} 个技能`, `Found ${state.skills.length} skills`), kind: 'success' })
    }, 900)
  }

  function toggle(name) {
    setExpanded((current) => {
      const next = new Set(current)
      if (next.has(name)) next.delete(name)
      else next.add(name)
      return next
    })
  }

  return (
    <div className="app-page app-skills-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div className="app-page-head" style={{ display: 'flex', alignItems: 'flex-end', gap: 16, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            AGENT SKILLS
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 24, lineHeight: 1.2, fontWeight: 600 }}>
            {t('技能', 'Skills')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 640, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '从本机文件夹或 Markdown 文件导入 SKILL.md，Agent 会在对话中自动发现这些技能。',
              'Import SKILL.md files from local folders or Markdown files. The agent discovers them automatically.',
            )}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8 }}>
          <span className="app-pill">
            <Icon name="book-open" size={10} />
            {scanCount} {t('个技能', 'skills')}
          </span>
          <button type="button" className="app-btn" onClick={scan} disabled={scanning}>
            {scanning ? <span className="app-spinner" /> : <Icon name="refresh" size={11} />}
            {scanning ? t('扫描中…', 'Scanning…') : t('重新扫描', 'Rescan')}
          </button>
        </div>
      </div>

      <div className="app-skills-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 30px' }}>
        <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1fr) 270px', gap: 14, alignItems: 'start' }}>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12, minWidth: 0 }}>
            <div className="app-card app-skill-paths" style={CARD}>
              <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 8 }}>
                <span style={SECTION_LABEL}>{t('导入路径', 'IMPORT PATHS')}</span>
                <span className="app-count-mono">{state.skillsPaths.length}</span>
                <span style={{ flex: 1 }} />
                <span style={{ ...HINT, fontSize: 11.1 }}>{t('可以是文件夹或 SKILL.md', 'A folder or a SKILL.md file')}</span>
              </div>

              <div style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                {pathRows.map((row) => (
                  <div
                    key={row.path}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: 8,
                      minHeight: 38,
                      padding: '5px 8px',
                      border: '1px solid var(--border, #d9d9e0)',
                      borderRadius: 7,
                      background: 'var(--panel-alt, #f0f0f3)',
                    }}
                  >
                    <Icon name="folder" size={12} />
                    <span style={{ flex: 1, minWidth: 0 }}>
                      <span style={{ ...MONO, display: 'block', overflow: 'hidden', color: 'var(--text, #33333a)', fontSize: 12.4, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                        {row.path}
                      </span>
                      <span style={{ color: row.count ? 'var(--green, #35894a)' : 'var(--yellow, #9a7417)', fontSize: 11.1 }}>
                        {row.count ? t(`${row.count} 个技能`, `${row.count} skills`) : t('未识别到技能', 'No skills found')}
                      </span>
                    </span>
                    <button
                      type="button"
                      className="app-icon-button"
                      title={t('移除路径', 'Remove path')}
                      onClick={() => {
                        dispatch({ type: 'REMOVE_SKILL_PATH', path: row.path })
                        dispatch({ type: 'NOTICE', text: t('已移除技能路径', 'Skill path removed'), kind: 'success' })
                      }}
                    >
                      <Icon name="x" size={9} />
                    </button>
                  </div>
                ))}
                {state.skillsPaths.length === 0 && (
                  <div style={{ padding: '8px 2px', color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>
                    {t('尚未添加额外路径；书库自带的 skills 目录仍然可用。', 'No extra paths yet; the library’s built-in skills folder is still scanned.')}
                  </div>
                )}
              </div>

              <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 9 }}>
                <input
                  className="app-field-input"
                  style={{ ...INPUT, ...MONO, flex: 1, fontSize: 12.4 }}
                  value={pathInput}
                  placeholder={t('~/Documents/…/skills 或 …/SKILL.md', '~/Documents/…/skills or …/SKILL.md')}
                  onChange={(event) => setPathInput(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') addPath()
                  }}
                />
                <button type="button" className="app-btn primary" onClick={addPath}>
                  <Icon name="plus" size={11} />
                  {t('添加', 'Add')}
                </button>
              </div>
              <p style={{ ...HINT, fontSize: 11.1, marginTop: 7 }}>
                {t(
                  '也支持仓库内的 .agents/skills、.claude/skills 等嵌套目录。',
                  'Nested layouts such as .agents/skills and .claude/skills are also supported.',
                )}
              </p>
            </div>

            <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
              <span style={SECTION_LABEL}>{t('已发现技能', 'DISCOVERED SKILLS')}</span>
              <span className="app-count-mono">{state.skills.length}</span>
              <span style={{ flex: 1 }} />
              {scannedAt && (
                <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>
                  {t('最近扫描', 'Last scan')} {scannedAt}
                </span>
              )}
            </div>

            {state.skills.length === 0 ? (
              <div className="app-page-empty" style={{ minHeight: 180, border: '1px dashed var(--border, #d9d9e0)', borderRadius: 9 }}>
                <Icon name="book-open" size={26} />
                <p style={{ margin: 0 }}>{t('还没有发现技能', 'No skills discovered yet')}</p>
                <span style={{ fontSize: 13 }}>{t('每个技能需要一个带 name 和 description 的 SKILL.md。', 'Each skill needs a SKILL.md with a name and description.')}</span>
              </div>
            ) : (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
                {state.skills.map((skill) => {
                  const open = expanded.has(skill.name)
                  return (
                    <article
                      key={skill.name}
                      className="app-card app-skill-card"
                      style={{ ...CARD, padding: 0, overflow: 'hidden' }}
                    >
                      <div style={{ display: 'flex', alignItems: 'flex-start', gap: 9, padding: '12px 14px' }}>
                        <span
                          style={{
                            display: 'flex',
                            alignItems: 'center',
                            justifyContent: 'center',
                            width: 28,
                            height: 28,
                            flex: '0 0 auto',
                            borderRadius: 6,
                            background: 'var(--accent-soft, #e7effc)',
                            color: 'var(--accent, #2f6fdd)',
                          }}
                        >
                          <Icon name="book-open" size={13} />
                        </span>
                        <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 3 }}>
                          <div style={{ display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' }}>
                            <strong style={{ ...MONO, color: 'var(--text-strong, #141418)', fontSize: 15 }}>{skill.name}</strong>
                            <span className="app-pill" style={{ height: 20, fontSize: 11.1 }}>SKILL.md</span>
                          </div>
                          <p style={{ margin: 0, color: 'var(--muted, #6e6e78)', fontSize: 13, lineHeight: 1.55 }}>{skill.description}</p>
                          <span style={{ ...MONO, overflow: 'hidden', color: 'var(--faint, #9b9ba5)', fontSize: 11.1, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                            {skill.path}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="app-btn ghost"
                          style={{ height: 25, padding: '0 8px', fontSize: 12.4 }}
                          onClick={() => toggle(skill.name)}
                        >
                          {open ? t('收起', 'Hide') : t('查看 SKILL.md', 'View SKILL.md')}
                          <Icon name={open ? 'chevron-down' : 'chevron-right'} size={9} />
                        </button>
                      </div>
                      {open && (
                        <pre
                          className="app-skill-source"
                          style={{
                            ...MONO,
                            margin: 0,
                            padding: '11px 14px',
                            borderTop: '1px solid var(--border-soft, #e9e9ef)',
                            background: 'var(--bg, #f5f5f8)',
                            color: 'var(--text, #33333a)',
                            fontSize: 11.7,
                            lineHeight: 1.65,
                            whiteSpace: 'pre-wrap',
                            overflowX: 'auto',
                          }}
                        >
                          {skillSource(skill, t)}
                        </pre>
                      )}
                    </article>
                  )
                })}
              </div>
            )}
          </div>

          <aside style={{ display: 'flex', flexDirection: 'column', gap: 10, minWidth: 0 }}>
            <div className="app-card app-skill-explainer" style={CARD}>
              <div style={{ display: 'flex', alignItems: 'center', gap: 7, marginBottom: 8 }}>
                <Icon name="sparkles" size={13} />
                <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15 }}>
                  {t('技能是 Agent 的可复用工作流', 'Skills are reusable agent workflows')}
                </strong>
              </div>
              <p style={{ ...HINT, color: 'var(--muted, #6e6e78)', marginBottom: 9 }}>
                {t(
                  '技能用 Markdown 描述一组稳定的步骤。Agent 只在任务匹配时读取对应的 SKILL.md，避免把全部指令塞进上下文。',
                  'A skill describes a stable set of steps in Markdown. The agent reads a SKILL.md only when the task matches, so instructions do not flood the context.',
                )}
              </p>
              <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                {[
                  [t('按需加载', 'Load on demand'), t('只有匹配任务时才读取技能内容。', 'Contents are read only when the task matches.')],
                  [t('可组合', 'Composable'), t('技能可以调用模板、MCP 工具与笔记文件。', 'Skills can use templates, MCP tools and note files.')],
                  [t('可版本化', 'Versionable'), t('SKILL.md 放在书库或 Git 仓库里，随书库同步。', 'SKILL.md lives in the library or a Git repo and syncs with it.')],
                ].map(([title, detail]) => (
                  <div key={title} style={{ display: 'flex', gap: 7 }}>
                    <Icon name="check" size={10} />
                    <span style={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
                      <strong style={{ color: 'var(--text, #33333a)', fontSize: 12.4 }}>{title}</strong>
                      <span style={{ color: 'var(--faint, #9b9ba5)', fontSize: 11.1, lineHeight: 1.5 }}>{detail}</span>
                    </span>
                  </div>
                ))}
              </div>
            </div>

            <div className="app-card" style={{ ...CARD, background: 'var(--panel-alt, #f0f0f3)' }}>
              <div style={{ ...SECTION_LABEL, marginBottom: 7 }}>{t('扫描范围', 'SCAN SCOPE')}</div>
              <div style={{ display: 'flex', alignItems: 'baseline', gap: 7, marginBottom: 3 }}>
                <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 18 }}>{state.skills.length}</strong>
                <span style={{ color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>{t('个技能', 'skills')}</span>
              </div>
              <p style={{ ...HINT, fontSize: 11.1 }}>
                {t(
                  '内置的 <书库>/skills 与 config/skills 始终可用；添加的路径会追加扫描。',
                  'The built-in <library>/skills and config/skills folders are always scanned; added paths are appended.',
                )}
              </p>
            </div>
          </aside>
        </div>
      </div>
    </div>
  )
}
