import { useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { uid } from '../data'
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

function clock() {
  return new Date().toTimeString().slice(0, 8)
}

function statusFor(server, t) {
  if (server.disabled) return { label: t('已停用', 'Disabled'), color: 'var(--faint, #9b9ba5)', dot: 'var(--faint, #9b9ba5)' }
  if (server.error) return { label: t('错误', 'Error'), color: 'var(--red, #c44545)', dot: 'var(--red, #c44545)' }
  if (server.running) return { label: t('运行中', 'Running'), color: 'var(--green, #35894a)', dot: 'var(--green, #35894a)' }
  return { label: t('未连接', 'Not connected'), color: 'var(--yellow, #9a7417)', dot: 'var(--yellow, #9a7417)' }
}

function serverLog(server, t) {
  const lines = [
    `[${clock()}] ${t('启动 server', 'starting server')}: ${server.name}`,
    `[${clock()}] transport: ${/^https?:/i.test(server.target) ? 'streamable HTTP' : 'stdio'}`,
    `[${clock()}] target: ${server.target}`,
  ]
  if (server.error) {
    lines.push(`[${clock()}] ERROR ${server.error}`)
    lines.push(`[${clock()}] ${t('连接已关闭；修正配置后点击重启。', 'connection closed; fix the config and restart.')}`)
  } else if (server.running) {
    lines.push(`[${clock()}] ${t('握手完成，已注册', 'handshake complete, registered')} ${server.tools.length} ${t('个工具', 'tools')}`)
    lines.push(`[${clock()}] tools: ${server.tools.join(', ') || '—'}`)
    lines.push(`[${clock()}] server ready`)
  } else {
    lines.push(`[${clock()}] ${t('server 未运行。', 'server is not running.')}`)
  }
  return lines.join('\n')
}

export default function McpPage() {
  const { state, dispatch, t, addTimer } = useDemo()
  const [pathInput, setPathInput] = useState('')
  const [adding, setAdding] = useState(false)
  const [logs, setLogs] = useState(() => new Set())
  const [busy, setBusy] = useState(new Set())
  const [reloading, setReloading] = useState(false)
  const [nameInput, setNameInput] = useState('')
  const [targetInput, setTargetInput] = useState('')
  const [formError, setFormError] = useState('')
  const serversRef = useRef(state.mcpServers)
  serversRef.current = state.mcpServers

  const runningCount = state.mcpServers.filter((server) => server.running && !server.disabled).length
  const errorCount = state.mcpServers.filter((server) => server.error && !server.disabled).length
  const pathRows = useMemo(
    () =>
      state.mcpPaths.map((path) => {
        const base = normalizePath(path)
        const count = state.mcpServers.filter((server) => normalizePath(server.path) === base).length
        return { path, count }
      }),
    [state.mcpPaths, state.mcpServers],
  )

  function patchServers(servers) {
    dispatch({ type: 'SET_MCP', servers })
  }

  function addPath() {
    const path = pathInput.trim()
    if (!path) return
    if (state.mcpPaths.includes(path)) {
      dispatch({ type: 'NOTICE', text: t('该路径已存在', 'This path already exists'), kind: 'warning' })
      return
    }
    dispatch({ type: 'ADD_MCP_PATH', path, servers: state.mcpServers })
    setPathInput('')
    dispatch({ type: 'NOTICE', text: t(`已添加 MCP 配置路径：${path}`, `MCP config path added: ${path}`), kind: 'success' })
  }

  function reload() {
    if (reloading) return
    setReloading(true)
    addTimer(() => {
      setReloading(false)
      dispatch({
        type: 'NOTICE',
        text: t(`已重新加载 ${state.mcpServers.length} 个 MCP server`, `Reloaded ${state.mcpServers.length} MCP servers`),
        kind: 'success',
      })
    }, 750)
  }

  function toggleServer(server) {
    const disabling = !server.disabled
    const next = state.mcpServers.map((entry) =>
      entry.id === server.id
        ? {
            ...entry,
            disabled: disabling,
            running: disabling ? false : entry.running,
            error: disabling ? '' : entry.error,
          }
        : entry,
    )
    patchServers(next)
    if (!disabling) {
      setBusy((current) => new Set([...current, server.id]))
      addTimer(() => {
        const current = serversRef.current.find((entry) => entry.id === server.id)
        if (current && !current.disabled) {
          patchServers(
            serversRef.current.map((entry) =>
              entry.id === server.id ? { ...entry, running: !entry.error, disabled: false } : entry,
            ),
          )
        }
        setBusy((current) => {
          const copy = new Set(current)
          copy.delete(server.id)
          return copy
        })
      }, 800)
    }
    dispatch({
      type: 'NOTICE',
      text: disabling
        ? t(`已停用 ${server.name}`, `${server.name} disabled`)
        : t(`正在启动 ${server.name}…`, `Starting ${server.name}…`),
      kind: disabling ? 'info' : 'success',
    })
  }

  function restart(server) {
    if (busy.has(server.id)) return
    setBusy((current) => new Set([...current, server.id]))
    patchServers(
      state.mcpServers.map((entry) =>
        entry.id === server.id ? { ...entry, disabled: false, running: false, error: '' } : entry,
      ),
    )
    addTimer(() => {
      patchServers(
        serversRef.current.map((entry) =>
          entry.id === server.id ? { ...entry, disabled: false, running: true, error: '' } : entry,
        ),
      )
      setBusy((current) => {
        const copy = new Set(current)
        copy.delete(server.id)
        return copy
      })
      dispatch({ type: 'NOTICE', text: t(`已重启 ${server.name}`, `${server.name} restarted`), kind: 'success' })
    }, 900)
  }

  function addServer() {
    const name = nameInput.trim()
    const target = targetInput.trim()
    if (!name) {
      setFormError(t('请填写服务器名称', 'Enter a server name'))
      return
    }
    if (!target) {
      setFormError(t('请填写启动命令或 URL', 'Enter a command or URL'))
      return
    }
    const server = {
      id: uid('mcp'),
      name,
      target,
      running: false,
      disabled: false,
      tools: [],
      error: '',
      path: state.mcpPaths[0] || '~/Documents/OpenLiteratureTest/mcp.json',
    }
    patchServers([...state.mcpServers, server])
    setAdding(false)
    setNameInput('')
    setTargetInput('')
    setFormError('')
    dispatch({
      type: 'NOTICE',
      text: t(`已保存到 mcp.json（演示）：${name}`, `Saved to mcp.json (demo): ${name}`),
      kind: 'success',
    })
  }

  function toggleLog(id) {
    setLogs((current) => {
      const next = new Set(current)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  return (
    <div className="app-page app-mcp-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div className="app-page-head" style={{ display: 'flex', alignItems: 'flex-end', gap: 16, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 320 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            MODEL CONTEXT PROTOCOL
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 24, lineHeight: 1.2, fontWeight: 600 }}>
            {t('MCP', 'MCP')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 680, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '导入 Claude Desktop、VS Code 或通用的 MCP JSON 配置。支持本地 stdio 与远程 streamable HTTP。',
              'Import Claude Desktop, VS Code or generic MCP JSON configs. Supports local stdio and remote streamable HTTP.',
            )}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 7 }}>
          <span className="app-pill" style={{ color: 'var(--green, #35894a)' }}>
            <i style={{ width: 6, height: 6, borderRadius: 999, background: 'var(--green, #35894a)' }} />
            {runningCount} {t('运行中', 'running')}
          </span>
          {errorCount > 0 && (
            <span className="app-pill" style={{ color: 'var(--red, #c44545)' }}>
              <i style={{ width: 6, height: 6, borderRadius: 999, background: 'var(--red, #c44545)' }} />
              {errorCount} {t('错误', 'error')}
            </span>
          )}
          <button type="button" className="app-btn" onClick={reload} disabled={reloading}>
            {reloading ? <span className="app-spinner" /> : <Icon name="refresh" size={11} />}
            {reloading ? t('重新加载中…', 'Reloading…') : t('重新加载', 'Reload')}
          </button>
          <button type="button" className="app-btn primary" onClick={() => setAdding((value) => !value)}>
            <Icon name="plus" size={11} />
            {t('添加服务器', 'Add server')}
          </button>
        </div>
      </div>

      <div className="app-mcp-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 30px' }}>
        <div className="app-card app-mcp-intro" style={{ ...CARD, display: 'flex', gap: 9, marginBottom: 12 }}>
          <Icon name="info" size={13} />
          <p style={{ ...HINT, color: 'var(--muted, #6e6e78)' }}>
            {t(
              '支持 Claude Desktop 的 mcpServers、VS Code 的 servers，以及通用的 name→command 映射。保存后会立即启动本地 stdio server，并连接带 url 的 streamable HTTP server。旧版 SSE transport 暂不支持。',
              'Supports Claude Desktop’s mcpServers, VS Code’s servers and plain name→command maps. Local stdio servers start after saving, and URL-based streamable HTTP servers connect. Legacy SSE transport is not supported.',
            )}
          </p>
        </div>

        <div className="app-card app-mcp-paths" style={{ ...CARD, marginBottom: 14 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 8 }}>
            <span style={SECTION_LABEL}>{t('配置路径', 'CONFIG PATHS')}</span>
            <span className="app-count-mono">{state.mcpPaths.length}</span>
            <span style={{ flex: 1 }} />
            <span style={{ ...HINT, fontSize: 11.1 }}>{t('mcp.json / .mcp.json / claude_desktop_config.json', 'mcp.json / .mcp.json / claude_desktop_config.json')}</span>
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
                <Icon name="file-text" size={12} />
                <span style={{ flex: 1, minWidth: 0 }}>
                  <span style={{ ...MONO, display: 'block', overflow: 'hidden', color: 'var(--text, #33333a)', fontSize: 12.4, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                    {row.path}
                  </span>
                  <span style={{ color: row.count ? 'var(--green, #35894a)' : 'var(--yellow, #9a7417)', fontSize: 11.1 }}>
                    {row.count ? t(`${row.count} 个 server`, `${row.count} servers`) : t('未识别到 server', 'No servers found')}
                  </span>
                </span>
                <button
                  type="button"
                  className="app-icon-button"
                  title={t('移除路径', 'Remove path')}
                  onClick={() => {
                    dispatch({ type: 'REMOVE_MCP_PATH', path: row.path })
                    dispatch({ type: 'NOTICE', text: t('已移除 MCP 配置路径', 'MCP config path removed'), kind: 'success' })
                  }}
                >
                  <Icon name="x" size={9} />
                </button>
              </div>
            ))}
            {state.mcpPaths.length === 0 && (
              <div style={{ padding: '6px 2px', color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>
                {t('尚未添加 MCP 配置路径。', 'No MCP config paths yet.')}
              </div>
            )}
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 9 }}>
            <input
              className="app-field-input"
              style={{ ...INPUT, ...MONO, flex: 1, fontSize: 12.4 }}
              value={pathInput}
              placeholder={t('~/Documents/…/mcp.json 或包含配置的文件夹', '~/Documents/…/mcp.json or a folder containing configs')}
              onChange={(event) => setPathInput(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') addPath()
              }}
            />
            <button type="button" className="app-btn primary" onClick={addPath}>
              <Icon name="plus" size={11} />
              {t('添加路径', 'Add path')}
            </button>
          </div>
        </div>

        {adding && (
          <div className="app-card app-mcp-form" style={{ ...CARD, borderColor: 'var(--accent, #2f6fdd)', marginBottom: 14 }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 7, marginBottom: 9 }}>
              <Icon name="network" size={13} />
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15 }}>{t('添加 MCP 服务器', 'Add MCP server')}</strong>
              <span style={{ flex: 1 }} />
              <button type="button" className="app-icon-button" onClick={() => setAdding(false)}>
                <Icon name="x" size={10} />
              </button>
            </div>
            <div style={{ display: 'grid', gridTemplateColumns: '180px minmax(0, 1fr)', gap: 10 }}>
              <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('名称', 'Name')}</span>
                <input className="app-field-input" style={INPUT} value={nameInput} placeholder="filesystem" onChange={(event) => setNameInput(event.target.value)} />
              </div>
              <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('命令或 URL', 'Command or URL')}</span>
                <input
                  className="app-field-input"
                  style={{ ...INPUT, ...MONO, fontSize: 12.4 }}
                  value={targetInput}
                  placeholder="npx -y @modelcontextprotocol/server-filesystem ~/Documents"
                  onChange={(event) => setTargetInput(event.target.value)}
                />
              </div>
            </div>
            {formError && <div style={{ marginTop: 8, color: 'var(--red, #c44545)', fontSize: 12.4 }}>{formError}</div>}
            <div style={{ display: 'flex', alignItems: 'center', gap: 7, marginTop: 9 }}>
              <span style={{ ...HINT, flex: 1 }}>
                {t(
                  '保存后会写入 mcp.json（演示），并出现在下方服务器列表。',
                  'Saving writes to mcp.json (demo) and adds the server to the list below.',
                )}
              </span>
              <button type="button" className="app-btn" onClick={() => setAdding(false)}>
                {t('取消', 'Cancel')}
              </button>
              <button type="button" className="app-btn primary" onClick={addServer}>
                <Icon name="save" size={11} />
                {t('保存服务器', 'Save server')}
              </button>
            </div>
          </div>
        )}

        <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 8 }}>
          <span style={SECTION_LABEL}>{t('已识别 MCP Servers', 'DISCOVERED MCP SERVERS')}</span>
          <span className="app-count-mono">{state.mcpServers.length}</span>
          <span style={{ flex: 1 }} />
          <span style={{ ...HINT, fontSize: 11.1 }}>{t('启用后会连接并注册工具', 'Enabled servers connect and register tools')}</span>
        </div>

        {state.mcpServers.length === 0 ? (
          <div className="app-page-empty" style={{ minHeight: 180, border: '1px dashed var(--border, #d9d9e0)', borderRadius: 9 }}>
            <Icon name="network" size={26} />
            <p style={{ margin: 0 }}>{t('还没有 MCP server', 'No MCP servers yet')}</p>
            <span style={{ fontSize: 13 }}>{t('添加配置路径后会自动解析并启动。', 'Add a config path and servers are parsed and started automatically.')}</span>
          </div>
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
            {state.mcpServers.map((server) => {
              const status = statusFor(server, t)
              const isBusy = busy.has(server.id)
              const logOpen = logs.has(server.id)
              return (
                <article
                  key={server.id}
                  className={`app-card app-mcp-server ${server.running ? 'running' : ''}`}
                  style={{
                    ...CARD,
                    padding: 0,
                    overflow: 'hidden',
                    borderColor: server.running && !server.disabled ? 'color-mix(in srgb, var(--accent, #2f6fdd) 45%, var(--border, #d9d9e0))' : 'var(--border, #d9d9e0)',
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'flex-start', gap: 10, padding: '12px 14px' }}>
                    <span
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'center',
                        width: 30,
                        height: 30,
                        flex: '0 0 auto',
                        borderRadius: 7,
                        background: 'var(--panel-alt, #f0f0f3)',
                        color: status.color,
                      }}
                    >
                      <Icon name="network" size={14} />
                    </span>
                    <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 3 }}>
                      <div style={{ display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' }}>
                        <span style={{ width: 7, height: 7, borderRadius: 999, background: status.dot, flex: '0 0 auto' }} />
                        <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15 }}>{server.name}</strong>
                        <span className="app-pill" style={{ height: 20, fontSize: 11.1, color: status.color }}>{status.label}</span>
                        <span className="app-count-mono">{server.tools.length} {t('个工具', 'tools')}</span>
                      </div>
                      <span style={{ ...MONO, overflow: 'hidden', color: 'var(--faint, #9b9ba5)', fontSize: 11.1, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                        {server.target}
                      </span>
                      {server.error && (
                        <span
                          style={{
                            marginTop: 2,
                            padding: '4px 6px',
                            borderRadius: 4,
                            border: '1px solid color-mix(in srgb, var(--red, #c44545) 35%, transparent)',
                            background: 'color-mix(in srgb, var(--red, #c44545) 8%, transparent)',
                            color: 'var(--red, #c44545)',
                            fontSize: 11.1,
                            lineHeight: 1.5,
                          }}
                        >
                          {server.error}
                        </span>
                      )}
                      {server.tools.length > 0 && (
                        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4, marginTop: 3 }}>
                          {server.tools.map((tool) => (
                            <span
                              key={tool}
                              className="app-pill"
                              style={{ ...MONO, height: 19, padding: '0 6px', color: 'var(--muted, #6e6e78)', fontSize: 10.4 }}
                            >
                              {tool}
                            </span>
                          ))}
                        </div>
                      )}
                    </div>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 5, flex: '0 0 auto' }}>
                      <button
                        type="button"
                        className={`app-switch ${server.disabled ? '' : 'on'}`}
                        aria-label={server.disabled ? t('启用服务器', 'Enable server') : t('停用服务器', 'Disable server')}
                        aria-pressed={!server.disabled}
                        onClick={() => toggleServer(server)}
                        style={{
                          position: 'relative',
                          width: 34,
                          height: 19,
                          padding: 0,
                          border: 0,
                          borderRadius: 999,
                          background: server.disabled ? 'var(--border, #d9d9e0)' : 'var(--accent, #2f6fdd)',
                          cursor: 'pointer',
                        }}
                      >
                        <span
                          style={{
                            position: 'absolute',
                            top: 3,
                            left: server.disabled ? 3 : 18,
                            width: 13,
                            height: 13,
                            borderRadius: 999,
                            background: '#fff',
                            transition: 'left .14s ease',
                          }}
                        />
                      </button>
                      <button
                        type="button"
                        className="app-btn"
                        style={{ height: 25, padding: '0 8px', fontSize: 12.4 }}
                        onClick={() => restart(server)}
                        disabled={isBusy}
                      >
                        {isBusy ? <span className="app-spinner" /> : <Icon name="refresh" size={10} />}
                        {t('重启', 'Restart')}
                      </button>
                      <button type="button" className="app-btn" style={{ height: 25, padding: '0 8px', fontSize: 12.4 }} onClick={() => toggleLog(server.id)}>
                        <Icon name={logOpen ? 'chevron-down' : 'file-text'} size={10} />
                        {t('查看日志', 'Logs')}
                      </button>
                    </div>
                  </div>
                  {logOpen && (
                    <pre
                      style={{
                        ...MONO,
                        margin: 0,
                        padding: '10px 14px',
                        borderTop: '1px solid var(--border-soft, #e9e9ef)',
                        background: 'var(--bg, #f5f5f8)',
                        color: server.error ? 'var(--red, #c44545)' : 'var(--muted, #6e6e78)',
                        fontSize: 11.1,
                        lineHeight: 1.7,
                        whiteSpace: 'pre-wrap',
                      }}
                    >
                      {serverLog(server, t)}
                    </pre>
                  )}
                </article>
              )
            })}
          </div>
        )}

        <div className="app-card" style={{ ...CARD, marginTop: 14, display: 'flex', gap: 9, background: 'var(--panel-alt, #f0f0f3)' }}>
          <Icon name="info" size={13} />
          <p style={{ ...HINT, color: 'var(--muted, #6e6e78)' }}>
            {t(
              'MCP server 由 Agent 按需调用；停用后不再向模型暴露工具。配置中的密钥请使用环境变量，不要直接写进 mcp.json。',
              'MCP servers are called by the agent on demand. Disabled servers expose no tools. Keep secrets in environment variables instead of mcp.json.',
            )}
          </p>
        </div>
      </div>
    </div>
  )
}
