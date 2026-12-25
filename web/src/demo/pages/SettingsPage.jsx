import { useEffect, useMemo, useState } from 'react'
import Icon from '../Icon'
import { nowStamp } from '../data'
import { SETTINGS_SECTIONS, SHORTCUT_ACTIONS } from '../menu'
import { useDemo } from '../state'

const MONO = {
  fontFamily: '"Lilex", ui-monospace, monospace',
}

const SECTION_LABEL = {
  color: 'var(--faint, #9b9ba5)',
  fontFamily: '"Lilex", ui-monospace, monospace',
  fontSize: 9,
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
  fontSize: 11,
  outline: 'none',
}

const HINT = {
  margin: 0,
  color: 'var(--faint, #9b9ba5)',
  fontSize: 9.5,
  lineHeight: 1.6,
}

const VERSION = (import.meta.env && (import.meta.env.VITE_APP_VERSION || import.meta.env.VITE_VERSION)) || '0.6.0'
const UPDATE_TARGET = '0.18.1'

function isMac() {
  return typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform)
}

function normalizeKey(event) {
  const key = event.key
  if (key === ' ') return 'Space'
  if (key === 'Escape') return 'Esc'
  if (key.length === 1) return key.toUpperCase()
  return key
}

function SectionHead({ eyebrow, title, sub }) {
  return (
    <div className="app-settings-section-head" style={{ display: 'flex', flexDirection: 'column', gap: 4, marginBottom: 14 }}>
      <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
        {eyebrow}
      </span>
      <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 20, lineHeight: 1.25, fontWeight: 600 }}>
        {title}
      </h1>
      <p className="app-page-sub" style={{ margin: 0, color: 'var(--muted, #6e6e78)', fontSize: 10.5, lineHeight: 1.6 }}>
        {sub}
      </p>
    </div>
  )
}

function Field({ label, hint, children, style }) {
  return (
    <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5, ...style }}>
      <span className="app-field-label" style={{ color: 'var(--muted, #6e6e78)', fontSize: 10, fontWeight: 500 }}>
        {label}
      </span>
      {children}
      {hint ? <span style={{ ...HINT, fontSize: 8.5 }}>{hint}</span> : null}
    </div>
  )
}

function SecretField({ secretKey, label, placeholder, saved, draft, onDraft, onSave }) {
  const { t } = useDemo()
  return (
    <Field label={label}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
        <input
          className="app-field-input"
          type="password"
          autoComplete="new-password"
          placeholder={saved ? t('已保存（不显示原值）', 'Saved (hidden)') : placeholder}
          value={draft}
          onChange={(event) => onDraft(event.target.value)}
          style={{ ...INPUT, flex: 1 }}
        />
        <span className={`app-pill ${saved ? 'active' : ''}`} style={{ height: 24, color: saved ? 'var(--green, #35894a)' : 'var(--faint, #9b9ba5)' }}>
          <i style={{ width: 6, height: 6, borderRadius: 999, background: saved ? 'var(--green, #35894a)' : 'var(--faint, #9b9ba5)' }} />
          {saved ? t('已保存', 'Saved') : t('未保存', 'Not saved')}
        </span>
        <button
          type="button"
          className="app-btn"
          style={{ height: 26, fontSize: 10, flex: '0 0 auto' }}
          onClick={onSave}
          disabled={!String(draft || '').trim()}
        >
          {t('保存', 'Save')}
        </button>
      </div>
      <span style={{ ...HINT, fontSize: 8.5 }}>
        {t('只保存在本机应用配置目录，不写入书库或远程地址。', 'Stored only in the local app config directory, never in the library or remote URL.')}
      </span>
    </Field>
  )
}

function Switch({ on, onClick, label }) {
  return (
    <button
      type="button"
      className={`app-switch ${on ? 'on' : ''}`}
      aria-pressed={on}
      aria-label={label}
      onClick={onClick}
      style={{
        position: 'relative',
        width: 34,
        height: 19,
        flex: '0 0 auto',
        padding: 0,
        borderRadius: 999,
        border: 0,
        background: on ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)',
        cursor: 'pointer',
        transition: 'background .14s ease',
      }}
    >
      <span
        style={{
          position: 'absolute',
          top: 3,
          left: on ? 18 : 3,
          width: 13,
          height: 13,
          borderRadius: 999,
          background: '#fff',
          transition: 'left .14s ease',
          boxShadow: '0 1px 2px rgba(0,0,0,.2)',
        }}
      />
    </button>
  )
}

function ToggleRow({ title, detail, on, onToggle }) {
  return (
    <div className="app-switch-row" style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 18, padding: '9px 0' }}>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 3, minWidth: 0 }}>
        <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 11 }}>{title}</strong>
        <span style={HINT}>{detail}</span>
      </div>
      <Switch on={on} onClick={onToggle} label={title} />
    </div>
  )
}

function OptionCard({ icon, title, detail, active, onClick }) {
  return (
    <button
      type="button"
      className={`app-option-card ${active ? 'active' : ''}`}
      onClick={onClick}
      style={{
        display: 'flex',
        alignItems: 'flex-start',
        gap: 9,
        flex: 1,
        minWidth: 0,
        padding: '12px 12px',
        textAlign: 'left',
        border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)'}`,
        borderRadius: 8,
        background: active ? 'var(--accent-soft, #e7effc)' : 'var(--panel-alt, #f0f0f3)',
        cursor: 'pointer',
      }}
    >
      <Icon name={icon} size={15} />
      <span style={{ display: 'flex', flexDirection: 'column', gap: 2, minWidth: 0 }}>
        <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 11.5 }}>{title}</strong>
        <em style={{ color: 'var(--muted, #6e6e78)', fontSize: 9.5, fontStyle: 'normal', lineHeight: 1.5 }}>{detail}</em>
      </span>
      <span style={{ marginLeft: 'auto' }}>{active ? <Icon name="check" size={12} /> : null}</span>
    </button>
  )
}

function GeneralSection() {
  const { state, dispatch, t } = useDemo()
  const settings = state.settings
  const patch = (value) => dispatch({ type: 'SET_SETTINGS', patch: value })
  const chinese = state.language === 'zh'

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="GENERAL"
        title={t('通用', 'General')}
        sub={t('界面语言、字体方案与阅读排版。', 'Interface language, font scheme and reading typography.')}
      />

      <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('界面语言', 'LANGUAGE')}</div>
          <div style={{ display: 'flex', gap: 8 }}>
            <OptionCard
              icon="book-open"
              title="中文"
              detail={t('中文界面与提示', 'Chinese interface and messages')}
              active={chinese}
              onClick={() => dispatch({ type: 'SET_LANGUAGE', value: 'zh' })}
            />
            <OptionCard
              icon="book-open"
              title="English"
              detail={t('英文界面与提示', 'English interface and messages')}
              active={!chinese}
              onClick={() => dispatch({ type: 'SET_LANGUAGE', value: 'en' })}
            />
          </div>
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('主题', 'THEME')}</div>
          <div style={{ display: 'flex', gap: 8 }}>
            <OptionCard
              icon="sun"
              title={t('浅色', 'Light')}
              detail={t('明亮、低对比度的编辑界面', 'Bright, low-contrast workspace')}
              active={state.theme === 'light'}
              onClick={() => dispatch({ type: 'SET_THEME', value: 'light' })}
            />
            <OptionCard
              icon="moon"
              title={t('深色', 'Dark')}
              detail={t('适合长时间阅读的深色界面', 'Dark surface for long reading sessions')}
              active={state.theme === 'dark'}
              onClick={() => dispatch({ type: 'SET_THEME', value: 'dark' })}
            />
            <OptionCard
              icon="settings"
              title={t('跟随系统', 'System')}
              detail={t('随操作系统外观自动切换', 'Follow the operating system appearance')}
              active={state.theme === 'system'}
              onClick={() => dispatch({ type: 'SET_THEME', value: 'system' })}
            />
          </div>
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 10 }}>{t('阅读排版', 'READING TYPOGRAPHY')}</div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
            <Field label={t('字体', 'Font family')} hint={t('字体未安装时会自动回退到系统中文字体。', 'Missing fonts fall back to a system CJK face.')}>
              <input
                className="app-field-input"
                style={{ ...INPUT, fontFamily: `"${settings.font || 'IBM Plex Sans'}", "Microsoft YaHei UI", sans-serif` }}
                value={settings.font || ''}
                placeholder="IBM Plex Sans"
                onChange={(event) => patch({ font: event.target.value })}
              />
            </Field>
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 12 }}>
              <Field label={t('字号（px）', 'Font size (px)')}>
                <input
                  className="app-field-input"
                  type="number"
                  min="11"
                  max="26"
                  step="1"
                  style={INPUT}
                  value={settings.fontSize ?? 15}
                  onChange={(event) => {
                    const raw = event.target.value
                    const next = Number(raw)
                    patch({ fontSize: raw === '' || !Number.isFinite(next) ? '' : next })
                  }}
                  onBlur={() => {
                    const next = Number(settings.fontSize)
                    patch({ fontSize: Number.isFinite(next) && next > 0 ? Math.min(26, Math.max(11, next)) : 15 })
                  }}
                />
              </Field>
              <Field label={t('行高', 'Line height')}>
                <input
                  className="app-field-input"
                  type="number"
                  min="1.2"
                  max="2.4"
                  step="0.05"
                  style={INPUT}
                  value={settings.lineHeight ?? 1.7}
                  onChange={(event) => {
                    const raw = event.target.value
                    const next = Number(raw)
                    patch({ lineHeight: raw === '' || !Number.isFinite(next) ? '' : next })
                  }}
                  onBlur={() => {
                    const next = Number(settings.lineHeight)
                    patch({ lineHeight: Number.isFinite(next) && next > 0 ? Math.min(2.4, Math.max(1.2, next)) : 1.7 })
                  }}
                />
              </Field>
            </div>
          </div>
        </div>

        <p style={HINT}>
          {t(
            '字体、字号与行距会应用到笔记、模板和 Agent 阅读区；修改会立即生效并保存在本机。',
            'Font, size and line height apply to notes, templates and the agent reading area. Changes apply immediately and stay on this machine.',
          )}
        </p>
      </div>
    </div>
  )
}

function ShortcutsSection() {
  const { state, dispatch, t, addTimer } = useDemo()
  const shortcuts = state.settings.shortcuts || {}
  const [recording, setRecording] = useState(null)
  const [hint, setHint] = useState('')
  const customCount = Object.keys(shortcuts).length

  useEffect(() => {
    if (!recording) return undefined

    function onKey(event) {
      event.preventDefault()
      event.stopPropagation()
      if (event.key === 'Escape') {
        setRecording(null)
        setHint('')
        return
      }
      if (['Control', 'Shift', 'Alt', 'Meta'].includes(event.key)) return

      const parts = []
      if (event.metaKey || event.ctrlKey) parts.push(isMac() ? 'Cmd' : 'Ctrl')
      if (event.altKey) parts.push('Alt')
      if (event.shiftKey) parts.push('Shift')
      if (!parts.length) {
        setHint(t('请包含 Ctrl/⌘ 或 Alt 修饰键', 'Include Ctrl/⌘ or Alt in the combination'))
        return
      }
      parts.push(normalizeKey(event))
      const combo = parts.join(' ')
      dispatch({ type: 'SET_SETTINGS', patch: { shortcuts: { ...shortcuts, [recording.id]: combo } } })
      setRecording(null)
      setHint('')
      addTimer(() => {
        dispatch({ type: 'NOTICE', text: t(`快捷键已更新：${combo}`, `Shortcut updated: ${combo}`), kind: 'success' })
      }, 0)
    }

    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [recording, shortcuts, dispatch, t, addTimer])

  function reset(id) {
    const next = { ...shortcuts }
    delete next[id]
    dispatch({ type: 'SET_SETTINGS', patch: { shortcuts: next } })
  }

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="SHORTCUTS"
        title={t('快捷键', 'Shortcuts')}
        sub={t('这些快捷键在整个工作区生效。', 'These shortcuts work across the workspace.')}
      />

      <div className="app-card" style={CARD}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 4 }}>
          <span style={SECTION_LABEL}>{t('全局快捷键', 'GLOBAL SHORTCUTS')}</span>
          <span className="app-pill" style={{ height: 20 }}>{customCount}</span>
          <span style={{ flex: 1 }} />
          {customCount > 0 && (
            <button
              type="button"
              className="app-btn ghost"
              style={{ height: 24, fontSize: 10 }}
              onClick={() => dispatch({ type: 'SET_SETTINGS', patch: { shortcuts: {} } })}
            >
              {t('全部恢复默认', 'Reset all')}
            </button>
          )}
        </div>

        <div style={{ display: 'flex', flexDirection: 'column' }}>
          {SHORTCUT_ACTIONS.map((action, index) => {
            const custom = shortcuts[action.id]
            return (
              <div
                key={action.id}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                  padding: '7px 0',
                  borderTop: index === 0 ? '0' : '1px solid var(--border-soft, #e9e9ef)',
                }}
              >
                <span style={{ flex: 1, minWidth: 0, color: 'var(--text, #33333a)', fontSize: 10.5 }}>
                  {t(action.zh, action.en)}
                </span>
                {custom && <span className="app-pill active" style={{ height: 20, fontSize: 8.5 }}>{t('自定义', 'CUSTOM')}</span>}
                <kbd
                  style={{
                    ...MONO,
                    minWidth: 84,
                    padding: '3px 7px',
                    border: '1px solid var(--border, #d9d9e0)',
                    borderRadius: 5,
                    background: 'var(--bg, #f5f5f8)',
                    color: custom ? 'var(--accent, #2f6fdd)' : 'var(--text, #33333a)',
                    fontSize: 9.5,
                    textAlign: 'center',
                  }}
                >
                  {custom || action.keys}
                </kbd>
                <button
                  type="button"
                  className="app-btn"
                  style={{ height: 24, padding: '0 9px', fontSize: 10 }}
                  onClick={() => {
                    setHint('')
                    setRecording(action)
                  }}
                >
                  {t('录制', 'Record')}
                </button>
                {custom && (
                  <button
                    type="button"
                    className="app-btn ghost"
                    style={{ height: 24, padding: '0 7px', fontSize: 10, color: 'var(--red, #c44545)' }}
                    onClick={() => reset(action.id)}
                  >
                    {t('恢复', 'Reset')}
                  </button>
                )}
              </div>
            )
          })}
        </div>

        <p style={{ ...HINT, marginTop: 8 }}>
          {t(
            '点击“录制”后按下新的组合键，Esc 取消。自定义结果保存在本机配置中。',
            'Click Record, then press a new combination. Esc cancels. Overrides stay in the local config.',
          )}
        </p>
      </div>

      {recording && (
        <div className="app-modal-backdrop" onClick={() => setRecording(null)}>
          <div className="app-modal" onClick={(event) => event.stopPropagation()}>
            <div className="app-modal-head" style={{ color: 'var(--accent, #2f6fdd)' }}>
              <Icon name="command" size={13} />
              {t('录制快捷键', 'Record shortcut')}
            </div>
            <p style={{ margin: '10px 0 0', color: 'var(--text, #33333a)', fontSize: 11 }}>
              {t('正在为「', 'Recording for “')}
              <strong>{t(recording.zh, recording.en)}</strong>
              {t('」录制新的组合键。', '”. Press a new combination.')}
            </p>
            <div
              style={{
                ...MONO,
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                height: 52,
                marginTop: 12,
                borderRadius: 7,
                border: '1px dashed var(--accent, #2f6fdd)',
                background: 'var(--accent-soft, #e7effc)',
                color: 'var(--accent, #2f6fdd)',
                fontSize: 12,
              }}
            >
              {hint || t('请按下组合键…', 'Press the combination…')}
            </div>
            <p style={{ ...HINT, marginTop: 8 }}>{t('Esc 取消录制。', 'Press Esc to cancel.')}</p>
            <div className="app-modal-actions">
              <button type="button" className="app-btn" onClick={() => setRecording(null)}>
                {t('取消', 'Cancel')}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}

function AppearanceSection() {
  const { state, dispatch, t } = useDemo()
  const settings = state.settings
  const fontFamily = `"${settings.font || 'IBM Plex Sans'}", "Microsoft YaHei UI", "Noto Sans CJK SC", sans-serif`
  const fontSize = settings.fontSize || 15
  const lineHeight = settings.lineHeight || 1.7

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="APPEARANCE"
        title={t('外观', 'Appearance')}
        sub={t('选择适合阅读与写作的界面明暗，并实时调整阅读排版。', 'Pick the interface tone for reading and writing, and tune the reading typography live.')}
      />

      <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('主题', 'THEME')}</div>
          <div style={{ display: 'flex', gap: 8 }}>
            {[
              { id: 'light', icon: 'sun', zh: '浅色', en: 'Light', zhDetail: '明亮、低对比度的编辑界面', enDetail: 'Bright, low-contrast workspace', bg: '#fbfbfc', fg: '#141418' },
              { id: 'dark', icon: 'moon', zh: '深色', en: 'Dark', zhDetail: '适合长时间阅读的深色界面', enDetail: 'Dark surface for long reading sessions', bg: '#1d1d22', fg: '#f4f4f7' },
              { id: 'system', icon: 'settings', zh: '跟随系统', en: 'System', zhDetail: '随操作系统外观自动切换', enDetail: 'Follow the operating system', bg: 'linear-gradient(135deg,#fbfbfc 50%,#1d1d22 50%)', fg: '#6e6e78' },
            ].map((theme) => {
              const active = state.theme === theme.id
              return (
                <button
                  key={theme.id}
                  type="button"
                  className={`app-theme-card ${active ? 'active' : ''}`}
                  onClick={() => dispatch({ type: 'SET_THEME', value: theme.id })}
                  style={{
                    flex: 1,
                    minWidth: 0,
                    padding: 10,
                    border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)'}`,
                    borderRadius: 8,
                    background: active ? 'var(--accent-soft, #e7effc)' : 'var(--panel-alt, #f0f0f3)',
                    textAlign: 'left',
                    cursor: 'pointer',
                  }}
                >
                  <span
                    style={{
                      display: 'block',
                      height: 54,
                      marginBottom: 8,
                      borderRadius: 6,
                      border: '1px solid var(--border, #d9d9e0)',
                      background: theme.bg,
                      position: 'relative',
                      overflow: 'hidden',
                    }}
                  >
                    <i style={{ position: 'absolute', left: 8, top: 10, width: 34, height: 4, borderRadius: 2, background: theme.fg, opacity: 0.7 }} />
                    <i style={{ position: 'absolute', left: 8, top: 20, width: 56, height: 3, borderRadius: 2, background: theme.fg, opacity: 0.28 }} />
                    <i style={{ position: 'absolute', left: 8, top: 28, width: 46, height: 3, borderRadius: 2, background: theme.fg, opacity: 0.28 }} />
                  </span>
                  <span style={{ display: 'flex', alignItems: 'center', gap: 5, color: 'var(--text-strong, #141418)', fontSize: 11, fontWeight: 600 }}>
                    <Icon name={theme.icon} size={11} />
                    {t(theme.zh, theme.en)}
                    {active && <Icon name="check" size={10} />}
                  </span>
                  <em style={{ display: 'block', marginTop: 2, color: 'var(--muted, #6e6e78)', fontSize: 8.5, fontStyle: 'normal' }}>
                    {t(theme.zhDetail, theme.enDetail)}
                  </em>
                </button>
              )
            })}
          </div>
        </div>

        <div className="app-card app-reading-preview" style={CARD}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 10 }}>
            <span style={SECTION_LABEL}>{t('阅读排版预览', 'READING PREVIEW')}</span>
            <span style={{ flex: 1 }} />
            <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 8.5 }}>
              {fontSize}px · {lineHeight}
            </span>
          </div>
          <div style={{ fontFamily, fontSize, lineHeight, color: 'var(--text, #33333a)' }}>
            <h3 style={{ margin: '0 0 8px', fontSize: '1.12em', lineHeight: 1.35, color: 'var(--text-strong, #141418)' }}>
              {t('核心方法', 'Core method')}
            </h3>
            <p style={{ margin: '0 0 8px' }}>
              {t(
                '好的排版让长文阅读更安静。模型在 ',
                'Good typography keeps long reading calm. The model ',
              )}
              <strong>{t('预训练', 'pre-trains')}</strong>
              {t(' 阶段学习通用表示，再通过少量示例完成新任务；', ' on a broad corpus, then adapts to new tasks from a few examples; ')}
              <code style={{ ...MONO, padding: '1px 4px', borderRadius: 3, background: 'var(--panel-alt, #f0f0f3)', fontSize: '0.86em' }}>notes.md</code>
              {t(' 中的结构保持不变。', ' keeps the same structure.')}
            </p>
            <blockquote
              style={{
                margin: '0 0 8px',
                padding: '4px 0 4px 10px',
                borderLeft: '3px solid var(--accent, #2f6fdd)',
                color: 'var(--muted, #6e6e78)',
                fontSize: '0.94em',
              }}
            >
              {t('缩放模型规模会持续改善少样本性能，但并非所有任务都同等受益。', 'Scaling improves few-shot performance, but not equally on every task.')}
            </blockquote>
            <ul style={{ margin: 0, paddingLeft: '1.2em' }}>
              <li>{t('关键结果保留具体数字', 'Keep concrete numbers in key results')}</li>
              <li>{t('局限性与未来工作分开记录', 'Track limitations and future work separately')}</li>
            </ul>
          </div>
        </div>

        <p style={HINT}>
          {t(
            '主题会立即应用到书库、笔记、PDF 与右侧 Agent。字号与行高只影响阅读区域。',
            'The theme applies immediately to the library, notes, PDFs and the agent sidebar. Size and line height affect reading surfaces only.',
          )}
        </p>
      </div>
    </div>
  )
}

function LibrarySection() {
  const { state, dispatch, t, addTimer, libraryPath } = useDemo()
  const settings = state.settings
  const [rebuild, setRebuild] = useState({ running: false, progress: 0 })
  const templates = state.templates.filter((template) => !template.deleted)

  function rebuildIndex() {
    if (rebuild.running) return
    let progress = 0
    setRebuild({ running: true, progress: 0 })
    const tick = () => {
      progress = Math.min(100, progress + 6 + Math.random() * 11)
      const done = progress >= 100
      setRebuild({ running: !done, progress: Math.round(progress) })
      if (done) {
        dispatch({
          type: 'NOTICE',
          text: t(`索引已重建：${state.items.length} 篇文献`, `Index rebuilt: ${state.items.length} items`),
          kind: 'success',
        })
      } else {
        addTimer(tick, 130)
      }
    }
    addTimer(tick, 130)
  }

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="LIBRARY"
        title={t('书库', 'Library')}
        sub={t('选择书库根目录；每篇文献保存在独立文件夹中。', 'Choose the library root; each paper lives in its own folder.')}
      />

      <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('书库文件夹', 'LIBRARY FOLDER')}</div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Icon name="folder-open" size={14} />
            <input
              className="app-field-input"
              readOnly
              value={settings.libraryPath || libraryPath}
              style={{ ...INPUT, ...MONO, fontSize: 10, color: 'var(--muted, #6e6e78)' }}
            />
            <button
              type="button"
              className="app-btn"
              style={{ flex: '0 0 auto' }}
              onClick={() =>
                dispatch({
                  type: 'NOTICE',
                  text: t('演示：已在文件管理器中打开书库文件夹', 'Demo: opened the library folder in the file manager'),
                  kind: 'info',
                })
              }
            >
              <Icon name="folder" size={11} />
              {t('打开文件夹', 'Open folder')}
            </button>
          </div>
          <p style={{ ...HINT, marginTop: 7 }}>
            {t(
              '演示环境固定使用测试书库；切换目录后会在新文件夹中创建或载入书库，当前标签页会关闭。',
              'The demo uses a fixed test library. Switching creates or opens a library there and closes open tabs.',
            )}
          </p>
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 3, flex: 1 }}>
              <span style={{ ...SECTION_LABEL }}>{t('索引', 'INDEX')}</span>
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 11 }}>
                {t('重建书库索引', 'Rebuild library index')}
              </strong>
              <span style={HINT}>
                {t('重新扫描条目文件夹、PDF、笔记与附件，不会修改任何内容。', 'Rescans item folders, PDFs, notes and attachments without modifying them.')}
              </span>
            </div>
            <button type="button" className="app-btn" onClick={rebuildIndex} disabled={rebuild.running}>
              {rebuild.running ? <span className="app-spinner" /> : <Icon name="refresh" size={11} />}
              {rebuild.running ? t('重建中…', 'Rebuilding…') : t('重建索引', 'Rebuild')}
            </button>
          </div>
          {rebuild.running && (
            <div style={{ marginTop: 10 }}>
              <div style={{ height: 5, borderRadius: 999, background: 'var(--panel-alt, #f0f0f3)', overflow: 'hidden' }}>
                <div style={{ width: `${rebuild.progress}%`, height: '100%', background: 'var(--accent, #2f6fdd)', transition: 'width .12s linear' }} />
              </div>
              <span style={{ ...MONO, display: 'block', marginTop: 4, color: 'var(--faint, #9b9ba5)', fontSize: 8.5, textAlign: 'right' }}>
                {rebuild.progress}%
              </span>
            </div>
          )}
        </div>

        <div className="app-card" style={CARD}>
          <Field
            label={t('默认模板', 'Default template')}
            hint={t(
              '新建条目会把模板原文复制为 notes.md，只复制结构不填内容。',
              'New entries copy the template into notes.md verbatim: structure only, no content.',
            )}
          >
            <select
              className="app-field-input"
              style={INPUT}
              value={state.defaultTemplate || ''}
              onChange={(event) => dispatch({ type: 'SET_DEFAULT_TEMPLATE', name: event.target.value })}
            >
              <option value="">{t('不自动套用模板', 'No default template')}</option>
              {templates.map((template) => (
                <option key={template.name} value={template.name}>
                  {template.name}
                </option>
              ))}
            </select>
          </Field>
          <p style={{ ...HINT, marginTop: 8 }}>
            {t('模板保存在 ', 'Templates live in ')}
            <span style={MONO}>{state.settings.libraryPath || libraryPath}/templates</span>
            {t('，可在“模板”页新建与编辑。', '. Create and edit them on the Templates page.')}
          </p>
        </div>

        <div className="app-card" style={{ ...CARD, background: 'var(--panel-alt, #f0f0f3)' }}>
          <div style={{ display: 'flex', gap: 9 }}>
            <Icon name="folder" size={14} />
            <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 10.5 }}>
                {t('每篇文献一个文件夹', 'One folder per paper')}
              </strong>
              <code style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 9, lineHeight: 1.7 }}>
                items/&lt;key&gt;/paper.pdf · notes.md · images/ · metadata.json
              </code>
            </div>
          </div>
        </div>
      </div>
    </div>
  )
}

function SyncSection() {
  const { state, dispatch, t, addTimer } = useDemo()
  const settings = state.settings
  const channel = settings.syncChannel || 'git'
  const secrets = settings.secretsSaved || { git: false, webdav: false, s3: false }
  const [drafts, setDrafts] = useState({ git: '', webdav: '', s3: '' })
  const [test, setTest] = useState({
    git: { state: 'idle', message: '' },
    webdav: { state: 'idle', message: '' },
    s3: { state: 'idle', message: '' },
  })
  const [syncing, setSyncing] = useState(false)
  const [result, setResult] = useState('')
  const [lastSuccess, setLastSuccess] = useState('')

  const patch = (value) => dispatch({ type: 'SET_SETTINGS', patch: value })

  const channels = [
    { id: 'git', label: 'Git', detail: t('GitHub 仓库', 'GitHub repository'), icon: 'network' },
    { id: 'webdav', label: 'WebDAV', detail: t('坚果云、Nextcloud', 'Nextcloud, Nutstore'), icon: 'globe' },
    { id: 's3', label: 'S3', detail: t('R2、MinIO、AWS', 'R2, MinIO, AWS'), icon: 'database' },
  ]

  const autoKey = channel === 'git' ? 'syncAuto' : channel === 'webdav' ? 'webdavAuto' : 's3Auto'
  const autoOn = Boolean(settings[autoKey])

  function markSecret(key, label) {
    if (!drafts[key].trim()) return
    patch({ secretsSaved: { ...secrets, [key]: true } })
    setDrafts((current) => ({ ...current, [key]: '' }))
    dispatch({ type: 'NOTICE', text: t(`${label}已保存到本机配置`, `${label} saved to the local config`), kind: 'success' })
  }

  function testConnection() {
    setTest((current) => ({ ...current, [channel]: { state: 'testing', message: '' } }))
    addTimer(() => {
      const ready =
        channel === 'git'
          ? Boolean(settings.syncRepository)
          : channel === 'webdav'
            ? Boolean(settings.webdavUrl)
            : Boolean(settings.s3Endpoint && settings.s3Bucket)
      setTest((current) => ({
        ...current,
        [channel]: ready
          ? { state: 'ok', message: t('连接成功，凭据可读取（演示）', 'Connected; credentials readable (demo)') }
          : { state: 'fail', message: t('连接失败：请先填写必填字段', 'Connection failed: fill in the required fields') },
      }))
    }, 850)
  }

  function syncNow() {
    if (syncing) return
    setSyncing(true)
    setResult('')
    patch({ syncStatus: 'running', syncError: '' })
    addTimer(() => {
      const message =
        channel === 'git'
          ? t('Git 工作树已推送', 'Git working tree pushed')
          : channel === 'webdav'
            ? t('WebDAV 远端目录已更新', 'WebDAV collection updated')
            : t('S3 对象已同步', 'S3 objects synced')
      setSyncing(false)
      setResult(message)
      setLastSuccess(nowStamp())
      patch({ syncStatus: 'success', syncError: '' })
      dispatch({ type: 'NOTICE', text: message, kind: 'success' })
    }, 1100)
  }

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="SYNC"
        title={t('同步', 'Sync')}
        sub={t(
          '用 Git 仓库、WebDAV 目录或 S3 兼容对象存储在多台设备之间同步整个书库。',
          'Sync the whole library across devices with a Git repository, a WebDAV collection, or S3-compatible object storage.',
        )}
      />

      <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div className="app-card" style={CARD}>
          <div style={{ display: 'flex', gap: 8, marginBottom: 12 }}>
            {channels.map((entry) => {
              const active = channel === entry.id
              return (
                <button
                  key={entry.id}
                  type="button"
                  className={`app-channel-card ${active ? 'active' : ''}`}
                  onClick={() => patch({ syncChannel: entry.id })}
                  style={{
                    flex: 1,
                    minWidth: 0,
                    display: 'flex',
                    flexDirection: 'column',
                    alignItems: 'flex-start',
                    gap: 3,
                    padding: '10px 11px',
                    border: `1px solid ${active ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)'}`,
                    borderRadius: 8,
                    background: active ? 'var(--accent-soft, #e7effc)' : 'var(--panel-alt, #f0f0f3)',
                    textAlign: 'left',
                    cursor: 'pointer',
                  }}
                >
                  <span style={{ display: 'flex', alignItems: 'center', gap: 6, color: 'var(--text-strong, #141418)', fontSize: 11.5, fontWeight: 600 }}>
                    <Icon name={entry.icon} size={12} />
                    {entry.label}
                    {active && <Icon name="check" size={10} />}
                  </span>
                  <em style={{ color: 'var(--muted, #6e6e78)', fontSize: 8.5, fontStyle: 'normal' }}>{entry.detail}</em>
                </button>
              )
            })}
          </div>

          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>
            {channel === 'git' ? t('GITHUB 仓库', 'GITHUB REPOSITORY') : channel === 'webdav' ? t('WEBDAV 目录', 'WEBDAV COLLECTION') : t('S3 兼容存储', 'S3-COMPATIBLE STORAGE')}
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 11 }}>
            {channel === 'git' && (
              <>
                <Field
                  label={t('仓库 URL', 'Repository URL')}
                  hint={t('使用 HTTPS 链接，例如 https://github.com/user/library.git。', 'Use an HTTPS URL such as https://github.com/user/library.git.')}
                >
                  <input
                    className="app-field-input"
                    style={INPUT}
                    value={settings.syncRepository || ''}
                    placeholder="https://github.com/user/library.git"
                    onChange={(event) => patch({ syncRepository: event.target.value })}
                  />
                </Field>
                <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 10 }}>
                  <Field label={t('分支', 'Branch')}>
                    <input
                      className="app-field-input"
                      style={{ ...INPUT, ...MONO }}
                      value={settings.syncBranch ?? 'main'}
                      placeholder="main"
                      onChange={(event) => patch({ syncBranch: event.target.value })}
                    />
                  </Field>
                  <Field label={t('同步间隔', 'Interval')}>
                    <div style={{ display: 'flex', gap: 5 }}>
                      {[5, 15, 30, 60].map((minutes) => {
                        const active = Number(settings.syncInterval) === minutes
                        return (
                          <button
                            key={minutes}
                            type="button"
                            className={`app-pill ${active ? 'active' : ''}`}
                            style={{ height: 28, flex: 1, justifyContent: 'center', padding: 0 }}
                            onClick={() => patch({ syncInterval: minutes })}
                          >
                            {minutes === 60 ? t('1 小时', '1 hour') : `${minutes} ${t('分钟', 'min')}`}
                          </button>
                        )
                      })}
                    </div>
                  </Field>
                </div>
                <SecretField
                  secretKey="git"
                  label={t('访问令牌', 'Access token')}
                  placeholder="ghp_…"
                  saved={secrets.git}
                  draft={drafts.git}
                  onDraft={(value) => setDrafts((current) => ({ ...current, git: value }))}
                  onSave={() => markSecret('git', t('访问令牌', 'Access token'))}
                />
              </>
            )}

            {channel === 'webdav' && (
              <>
                <Field
                  label={t('服务器 URL', 'Server URL')}
                  hint={t(
                    '必须填写已经创建好的目录；请使用支持 ETag 与条件写入的标准 WebDAV 服务。',
                    'Enter an existing collection; use a standard WebDAV service that supports ETag and conditional writes.',
                  )}
                >
                  <input
                    className="app-field-input"
                    style={INPUT}
                    value={settings.webdavUrl || ''}
                    placeholder="https://dav.example.com/library/"
                    onChange={(event) => patch({ webdavUrl: event.target.value })}
                  />
                </Field>
                <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 10 }}>
                  <Field label={t('用户名', 'Username')}>
                    <input
                      className="app-field-input"
                      style={INPUT}
                      value={settings.webdavUser || ''}
                      onChange={(event) => patch({ webdavUser: event.target.value })}
                    />
                  </Field>
                  <Field label={t('远端目录', 'Remote directory')}>
                    <input
                      className="app-field-input"
                      style={{ ...INPUT, ...MONO }}
                      value={settings.webdavDir || ''}
                      placeholder="/OpenLiterature"
                      onChange={(event) => patch({ webdavDir: event.target.value })}
                    />
                  </Field>
                </div>
                <SecretField
                  secretKey="webdav"
                  label={t('密码或应用密码', 'Password or app password')}
                  placeholder={t('输入后保存', 'Enter and save')}
                  saved={secrets.webdav}
                  draft={drafts.webdav}
                  onDraft={(value) => setDrafts((current) => ({ ...current, webdav: value }))}
                  onSave={() => markSecret('webdav', t('密码', 'Password'))}
                />
              </>
            )}

            {channel === 's3' && (
              <>
                <Field label="Endpoint">
                  <input
                    className="app-field-input"
                    style={INPUT}
                    value={settings.s3Endpoint || ''}
                    placeholder="https://s3.us-east-1.amazonaws.com"
                    onChange={(event) => patch({ s3Endpoint: event.target.value })}
                  />
                </Field>
                <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 10 }}>
                  <Field label="Bucket">
                    <input
                      className="app-field-input"
                      style={{ ...INPUT, ...MONO }}
                      value={settings.s3Bucket || ''}
                      placeholder="openliterature"
                      onChange={(event) => patch({ s3Bucket: event.target.value })}
                    />
                  </Field>
                  <Field label="Region">
                    <input
                      className="app-field-input"
                      style={INPUT}
                      value={settings.s3Region || 'us-east-1'}
                      onChange={(event) => patch({ s3Region: event.target.value })}
                    />
                  </Field>
                </div>
                <Field label="Access Key ID">
                  <input
                    className="app-field-input"
                    style={INPUT}
                    value={settings.s3AccessKey || ''}
                    placeholder="AKIA…"
                    onChange={(event) => patch({ s3AccessKey: event.target.value })}
                  />
                </Field>
                <SecretField
                  secretKey="s3"
                  label="Secret Access Key"
                  placeholder={t('输入后保存', 'Enter and save')}
                  saved={secrets.s3}
                  draft={drafts.s3}
                  onDraft={(value) => setDrafts((current) => ({ ...current, s3: value }))}
                  onSave={() => markSecret('s3', 'Secret Access Key')}
                />
                <Field label={t('路径前缀（可选）', 'Prefix (optional)')}>
                  <input
                    className="app-field-input"
                    style={{ ...INPUT, ...MONO }}
                    value={settings.s3Prefix || ''}
                    placeholder="libraries/research"
                    onChange={(event) => patch({ s3Prefix: event.target.value })}
                  />
                </Field>
              </>
            )}

            <hr style={{ width: '100%', height: 1, border: 0, margin: '2px 0', background: 'var(--border-soft, #e9e9ef)' }} />

            <ToggleRow
              title={t('自动同步', 'Automatic sync')}
              detail={t('启动时和间隔到期后，自动上传本地修改并拉取远端更新。', 'On launch and when the interval elapses, upload local changes and pull remote updates.')}
              on={autoOn}
              onToggle={() => patch({ [autoKey]: !autoOn })}
            />

            <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
              <button type="button" className="app-btn" onClick={testConnection} disabled={test[channel].state === 'testing'}>
                {test[channel].state === 'testing' ? <span className="app-spinner" /> : <Icon name="network" size={11} />}
                {test[channel].state === 'testing' ? t('测试中…', 'Testing…') : t('测试连接', 'Test connection')}
              </button>
              <button type="button" className="app-btn primary" onClick={syncNow} disabled={syncing}>
                {syncing ? <span className="app-spinner" /> : <Icon name="refresh" size={11} />}
                {syncing ? t('正在同步…', 'Syncing…') : t('立即同步', 'Sync now')}
              </button>
              {test[channel].state === 'ok' && (
                <span className="app-pill" style={{ color: 'var(--green, #35894a)' }}>
                  <Icon name="check" size={10} />
                  {test[channel].message}
                </span>
              )}
              {test[channel].state === 'fail' && (
                <span className="app-pill" style={{ color: 'var(--red, #c44545)' }}>
                  <Icon name="info" size={10} />
                  {test[channel].message}
                </span>
              )}
            </div>

            {(syncing || result) && (
              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                  padding: '8px 10px',
                  border: `1px solid ${result ? 'var(--border, #d9d9e0)' : 'var(--accent, #2f6fdd)'}`,
                  borderRadius: 6,
                  background: 'var(--bg, #f5f5f8)',
                }}
              >
                {syncing ? <span className="app-spinner" /> : <Icon name="check" size={12} />}
                <span style={{ color: 'var(--text, #33333a)', fontSize: 10 }}>
                  {syncing ? t('正在同步书库…', 'Syncing the library…') : result}
                </span>
                {!syncing && lastSuccess && (
                  <span style={{ ...MONO, marginLeft: 'auto', color: 'var(--faint, #9b9ba5)', fontSize: 8.5 }}>{lastSuccess}</span>
                )}
              </div>
            )}
          </div>
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ display: 'flex', gap: 9 }}>
            <Icon name="info" size={13} />
            <div style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 10.5 }}>
                {t('同步不包括凭据', 'Credentials never sync')}
              </strong>
              <p style={HINT}>
                {t(
                  'token、密码与 Secret 只保存在本机应用配置目录，不会写进书库，也不会随 Git 推送或对象存储上传。',
                  'Tokens, passwords and secrets stay in the local app config directory. They are never written to the library or uploaded.',
                )}
              </p>
            </div>
          </div>
        </div>

        <p style={HINT}>
          {t(
            '同步以整个书库文件夹为单位；同一文件在两端都被修改时会停止同步并提示冲突，不会静默覆盖。',
            'Sync covers the whole library folder. If the same file changed on both sides, sync stops and reports the conflict instead of overwriting silently.',
          )}
        </p>
      </div>
    </div>
  )
}

function NetworkSection() {
  const { state, dispatch, t } = useDemo()
  const settings = state.settings
  const [draft, setDraft] = useState(settings.proxy || '')
  const saved = settings.proxySaved || ''
  const dirty = draft !== saved
  const patch = (value) => dispatch({ type: 'SET_SETTINGS', patch: value })

  function save() {
    patch({ proxy: draft, proxySaved: draft, proxyEnabled: Boolean(draft.trim()) || settings.proxyEnabled })
    dispatch({
      type: 'NOTICE',
      text: draft.trim()
        ? t('代理已保存到本机 network.json', 'Proxy saved to the local network.json')
        : t('代理已清空，所有请求将直连', 'Proxy cleared; all requests go direct'),
      kind: 'success',
    })
  }

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="NETWORK"
        title={t('网络', 'Network')}
        sub={t(
          '为网页、导入和更新配置代理，并决定 Agent 请求是否跟随。',
          'Configure a proxy for pages, imports and updates, and choose whether Agent requests follow it.',
        )}
      />

      <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('代理服务器', 'PROXY SERVER')}</div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Icon name="globe" size={13} />
            <input
              className="app-field-input"
              style={{ ...INPUT, flex: 1 }}
              value={draft}
              placeholder="http://127.0.0.1:7897"
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') save()
              }}
            />
            <button type="button" className="app-btn primary" onClick={save}>
              {t('保存', 'Save')}
            </button>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginTop: 8 }}>
            <span style={HINT}>
              {t('支持 http:// 与 socks5:// 地址，例如 http://127.0.0.1:7897。', 'Supports http:// and socks5:// addresses, for example http://127.0.0.1:7897.')}
            </span>
            <span style={{ flex: 1 }} />
            <span
              className={`app-pill ${dirty ? '' : saved ? 'active' : ''}`}
              style={{ height: 21, fontSize: 8.5 }}
            >
              {dirty ? t('有未保存的修改', 'Unsaved changes') : saved ? t('已保存', 'Saved') : t('未设置', 'Not set')}
            </span>
          </div>
        </div>

        <div className="app-card" style={CARD}>
          <ToggleRow
            title={t('使用代理', 'Use proxy')}
            detail={t('代理总开关；关闭后下方所有请求都恢复直连。', 'Master switch; turning it off makes every request go direct.')}
            on={Boolean(settings.proxyEnabled)}
            onToggle={() => patch({ proxyEnabled: !settings.proxyEnabled })}
          />
          <hr style={{ width: '100%', height: 1, border: 0, background: 'var(--border-soft, #e9e9ef)' }} />
          <div style={{ ...SECTION_LABEL, margin: '9px 0 2px' }}>{t('请求分流', 'TRAFFIC ROUTING')}</div>
          <ToggleRow
            title={t('浏览器页面与下载', 'Pages and downloads')}
            detail={t('内嵌网页、网页导入、PDF 下载、GitHub 同步与 PDF 翻译。默认开启。', 'Embedded pages, web imports, PDF downloads, GitHub sync and PDF translation. On by default.')}
            on={settings.proxyPages !== false}
            onToggle={() => patch({ proxyPages: settings.proxyPages === false })}
          />
          <ToggleRow
            title={t('Agent 请求', 'Agent requests')}
            detail={t('模型 API、MCP 与 Agent 工具的网络请求。默认关闭。', 'Model API, MCP and Agent tool requests. Off by default.')}
            on={Boolean(settings.proxyAgent)}
            onToggle={() => patch({ proxyAgent: !settings.proxyAgent })}
          />
          <ToggleRow
            title={t('软件更新', 'Software updates')}
            detail={t('检查新版本与下载安装包。默认开启。', 'Release checks and installer downloads. On by default.')}
            on={settings.proxyUpdates !== false}
            onToggle={() => patch({ proxyUpdates: settings.proxyUpdates === false })}
          />
        </div>

        <div
          className="app-card"
          style={{ ...CARD, display: 'flex', gap: 9, background: 'var(--panel-alt, #f0f0f3)' }}
        >
          <Icon name="info" size={13} />
          <p style={{ ...HINT, color: 'var(--muted, #6e6e78)' }}>
            {t(
              '代理保存在本机 network.json，不写入书库，也不会随同步上传。修改后对新打开的网页生效。',
              'The proxy lives in the local network.json. It is never written to the library or synced. Changes apply to newly opened pages.',
            )}
          </p>
        </div>
      </div>
    </div>
  )
}

function AboutSection() {
  const { state, dispatch, t, addTimer } = useDemo()
  const [update, setUpdate] = useState({ phase: 'idle', progress: 0 })

  function check() {
    if (update.phase === 'checking' || update.phase === 'downloading') return
    setUpdate({ phase: 'checking', progress: 0 })
    addTimer(() => setUpdate({ phase: 'available', progress: 0 }), 850)
  }

  function download() {
    setUpdate({ phase: 'downloading', progress: 0 })
    let progress = 0
    const tick = () => {
      progress = Math.min(100, progress + 11 + Math.random() * 10)
      const done = progress >= 100
      setUpdate({ phase: done ? 'latest' : 'downloading', progress: Math.round(progress) })
      if (done) {
        dispatch({ type: 'NOTICE', text: t('更新已下载（演示），重启后生效', 'Update downloaded (demo); restart to apply'), kind: 'success' })
      } else {
        addTimer(tick, 200)
      }
    }
    addTimer(tick, 200)
  }

  return (
    <div className="app-settings-section">
      <SectionHead
        eyebrow="ABOUT"
        title={t('关于', 'About')}
        sub={t('本机文献库与写作工作区。', 'A local-first library and writing workspace.')}
      />

      <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div className="app-card" style={CARD}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <span
              style={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                width: 42,
                height: 42,
                borderRadius: 10,
                background: 'var(--accent, #2f6fdd)',
                color: '#fff',
              }}
            >
              <Icon name="library" size={20} />
            </span>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 14 }}>OpenLiterature</strong>
              <span style={{ ...MONO, color: 'var(--faint, #9b9ba5)', fontSize: 9.5 }}>v{VERSION}</span>
            </div>
            <span style={{ flex: 1 }} />
            <a className="app-btn ghost" href="https://github.com/SaltGardenia/OpenLiterature" target="_blank" rel="noreferrer">
              <Icon name="external-link" size={11} />
              GitHub
            </a>
          </div>
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 9 }}>{t('软件更新', 'SOFTWARE UPDATES')}</div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 3, flex: 1 }}>
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 11 }}>
                {update.phase === 'idle' && t('检查新版本', 'Check for updates')}
                {update.phase === 'checking' && t('正在检查…', 'Checking…')}
                {update.phase === 'available' && t(`发现新版本 v${UPDATE_TARGET}`, `Version v${UPDATE_TARGET} available`)}
                {update.phase === 'downloading' && t('正在下载更新…', 'Downloading update…')}
                {update.phase === 'latest' && t('已是最新版本', 'You are up to date')}
              </strong>
              <span style={HINT}>
                {update.phase === 'available'
                  ? t('更新会在后台下载，安装前会先保存笔记。', 'Downloads in the background and saves your notes before installing.')
                  : t('演示环境不会发起真实网络请求。', 'The demo does not make real network requests.')}
              </span>
            </div>
            {update.phase === 'idle' && (
              <button type="button" className="app-btn primary" onClick={check}>
                <Icon name="refresh" size={11} />
                {t('检查更新', 'Check for updates')}
              </button>
            )}
            {update.phase === 'checking' && (
              <button type="button" className="app-btn" disabled>
                <span className="app-spinner" />
                {t('检查中…', 'Checking…')}
              </button>
            )}
            {update.phase === 'available' && (
              <button type="button" className="app-btn primary" onClick={download}>
                <Icon name="download" size={11} />
                {t('下载更新', 'Download update')}
              </button>
            )}
            {update.phase === 'downloading' && (
              <button type="button" className="app-btn" disabled>
                <span className="app-spinner" />
                {update.progress}%
              </button>
            )}
            {update.phase === 'latest' && (
              <button type="button" className="app-btn" onClick={check}>
                <Icon name="check" size={11} />
                {t('已是最新', 'Up to date')}
              </button>
            )}
          </div>
          {update.phase === 'downloading' && (
            <div style={{ height: 5, borderRadius: 999, marginTop: 10, background: 'var(--panel-alt, #f0f0f3)', overflow: 'hidden' }}>
              <div style={{ width: `${update.progress}%`, height: '100%', background: 'var(--accent, #2f6fdd)', transition: 'width .18s linear' }} />
            </div>
          )}
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 8 }}>{t('本地数据', 'LOCAL DATA')}</div>
          <p style={{ ...HINT, fontSize: 10 }}>
            {t('当前书库：', 'Current library: ')}
            <span style={MONO}>{state.settings.libraryPath || '~/Documents/OpenLiteratureTest'}</span>
          </p>
          <p style={{ ...HINT, fontSize: 10, marginTop: 4 }}>
            {t(
              '所有文献、笔记与 PDF 都保存在本机；设置与模型供应商配置保存在应用配置目录。',
              'Papers, notes and PDFs stay on this machine; settings and model providers live in the app config directory.',
            )}
          </p>
        </div>

        <div className="app-card" style={CARD}>
          <div style={{ ...SECTION_LABEL, marginBottom: 8 }}>{t('许可证', 'LICENSE')}</div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <span className="app-pill active">Apache-2.0</span>
            <p style={{ ...HINT, fontSize: 10 }}>
              {t('源代码以 Apache-2.0 许可证发布；第三方依赖保留各自许可证。', 'Source code is released under Apache-2.0; third-party dependencies keep their own licenses.')}
            </p>
          </div>
        </div>

        <div className="app-card" style={{ ...CARD, display: 'flex', flexDirection: 'column', gap: 4 }}>
          <div style={{ ...SECTION_LABEL, marginBottom: 4 }}>{t('提示', 'TIPS')}</div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <kbd style={{ ...MONO, minWidth: 60, padding: '3px 7px', border: '1px solid var(--border, #d9d9e0)', borderRadius: 4, background: 'var(--bg, #f5f5f8)', fontSize: 9, textAlign: 'center' }}>Ctrl+,</kbd>
            <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 10 }}>{t('打开设置', 'Open settings')}</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <kbd style={{ ...MONO, minWidth: 60, padding: '3px 7px', border: '1px solid var(--border, #d9d9e0)', borderRadius: 4, background: 'var(--bg, #f5f5f8)', fontSize: 9, textAlign: 'center' }}>Esc</kbd>
            <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 10 }}>{t('返回上一页', 'Go back')}</span>
          </div>
        </div>
      </div>
    </div>
  )
}

export default function SettingsPage({ section: initialSection }) {
  const { state, dispatch, t } = useDemo()
  const section = initialSection || state.settings.section || 'general'

  const content = useMemo(() => {
    switch (section) {
      case 'shortcuts':
        return <ShortcutsSection />
      case 'appearance':
        return <AppearanceSection />
      case 'library':
        return <LibrarySection />
      case 'sync':
        return <SyncSection />
      case 'network':
        return <NetworkSection />
      case 'about':
        return <AboutSection />
      case 'general':
      default:
        return <GeneralSection />
    }
  }, [section])

  return (
    <div
      className="app-page app-settings-page"
      style={{ position: 'relative', display: 'flex', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}
    >
      <nav
        className="app-settings-nav"
        aria-label={t('设置分节', 'Settings sections')}
        style={{
          width: 184,
          flex: '0 0 auto',
          display: 'flex',
          flexDirection: 'column',
          gap: 2,
          padding: '18px 10px',
          borderRight: '1px solid var(--border, #d9d9e0)',
          background: 'var(--panel, #fbfbfc)',
          overflowY: 'auto',
        }}
      >
        <div style={{ ...SECTION_LABEL, padding: '0 8px 8px' }}>{t('设置', 'SETTINGS')}</div>
        {SETTINGS_SECTIONS.map((entry) => {
          const active = section === entry.id
          return (
            <button
              key={entry.id}
              type="button"
              className={`app-settings-nav-item ${active ? 'active' : ''}`}
              aria-current={active ? 'page' : undefined}
              onClick={() => dispatch({ type: 'SET_SETTINGS_SECTION', section: entry.id })}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 8,
                width: '100%',
                height: 30,
                padding: '0 9px',
                borderRadius: 6,
                border: 0,
                background: active ? 'var(--selection, #dbe8fb)' : 'transparent',
                color: active ? 'var(--accent, #2f6fdd)' : 'var(--muted, #6e6e78)',
                fontSize: 11,
                textAlign: 'left',
                cursor: 'pointer',
              }}
            >
              <Icon name={entry.icon} size={12} />
              <span style={{ flex: 1 }}>{t(entry.zh, entry.en)}</span>
              {active && <Icon name="chevron-right" size={9} />}
            </button>
          )
        })}
        <span style={{ flex: 1 }} />
        <span style={{ ...MONO, padding: '8px', color: 'var(--faint, #9b9ba5)', fontSize: 8.5 }}>v{VERSION}</span>
      </nav>

      <div className="app-settings-content" style={{ flex: 1, minWidth: 0, overflowY: 'auto' }}>
        <div style={{ width: '100%', maxWidth: 780, padding: '24px 28px 40px' }}>{content}</div>
      </div>
    </div>
  )
}
