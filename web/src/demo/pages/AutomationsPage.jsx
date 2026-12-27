import { useEffect, useMemo, useRef, useState } from 'react'
import Icon from '../Icon'
import { formatStamp, humanSchedule, uid } from '../data'
import { useDemo } from '../state'

const FILTERS = [
  { id: 'all', zh: '全部', en: 'All' },
  { id: 'running', zh: '运行中', en: 'In progress' },
  { id: 'paused', zh: '已暂停', en: 'Paused' },
  { id: 'completed', zh: '已完成', en: 'Completed' },
]

const FREQUENCIES = [
  { id: 'minute', zh: '每分钟', en: 'Every minute' },
  { id: 'hourly', zh: '每小时', en: 'Hourly' },
  { id: 'daily', zh: '每天', en: 'Daily' },
  { id: 'weekly', zh: '每周', en: 'Weekly' },
  { id: 'custom', zh: '自定义间隔', en: 'Custom interval' },
]

const WEEKDAYS = [
  { id: 1, zh: '一', en: 'Mon' },
  { id: 2, zh: '二', en: 'Tue' },
  { id: 3, zh: '三', en: 'Wed' },
  { id: 4, zh: '四', en: 'Thu' },
  { id: 5, zh: '五', en: 'Fri' },
  { id: 6, zh: '六', en: 'Sat' },
  { id: 7, zh: '日', en: 'Sun' },
]

const PERMISSIONS = [
  {
    id: 'read',
    zh: '只读',
    en: 'Read only',
    hintZh: '只读取书库与文件，不写入任何内容',
    hintEn: 'Read the library and files without writing anything',
  },
  {
    id: 'workspace',
    zh: '工作区',
    en: 'Workspace',
    hintZh: '可在工作区内创建、修改笔记与文件',
    hintEn: 'Create and edit notes and files inside the workspace',
  },
  {
    id: 'full',
    zh: '完全',
    en: 'Full access',
    hintZh: '可执行命令、访问网络与工作区外的路径',
    hintEn: 'Run commands and reach the network or paths outside the workspace',
  },
]

const RUN_STEPS = [
  { zh: '读取任务提示词', en: 'Reading the task prompt' },
  { zh: 'Agent 正在调用工具', en: 'Agent is calling tools' },
  { zh: '整理并写入结果', en: 'Writing results' },
]

const WEEKDAY_EN = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun']

function pad(value) {
  return String(value).padStart(2, '0')
}

function scheduleText(rule, language) {
  if (!rule) return language === 'en' ? 'Custom' : '自定义'
  if (language !== 'en') return humanSchedule(rule)
  const time = `${pad(rule.hour ?? 9)}:${pad(rule.minute ?? 0)}`
  const n = rule.interval || 1
  if (rule.unit === 'minute') return n === 1 ? 'Every minute' : `Every ${n} minutes`
  if (rule.unit === 'hourly') return n === 1 ? `Every hour at ${time}` : `Every ${n} hours at ${time}`
  if (rule.unit === 'daily') return n === 1 ? `Every day at ${time}` : `Every ${n} days at ${time}`
  if (rule.unit === 'weekly') {
    const days = (rule.weekdays?.length ? rule.weekdays : [1])
      .map((day) => WEEKDAY_EN[(day + 6) % 7])
      .join(', ')
    return n === 1 ? `Every week on ${days} at ${time}` : `Every ${n} weeks on ${days} at ${time}`
  }
  if (rule.unit === 'monthly') {
    const days = (rule.month_days || [1]).join(', ')
    return n === 1 ? `Monthly on day ${days} at ${time}` : `Every ${n} months on day ${days} at ${time}`
  }
  return 'Custom'
}

function nextRunFor(rule, from = Date.now()) {
  if (!rule) return null
  const n = Math.max(1, rule.interval || 1)
  if (rule.unit === 'minute') return from + n * 60_000
  if (rule.unit === 'hourly') return from + n * 3_600_000
  const hour = rule.hour ?? 9
  const minute = rule.minute ?? 0
  if (rule.unit === 'daily') {
    const date = new Date(from)
    date.setHours(hour, minute, 0, 0)
    if (date.getTime() <= from) date.setDate(date.getDate() + n)
    return date.getTime()
  }
  if (rule.unit === 'weekly') {
    const days = rule.weekdays?.length ? rule.weekdays : [1]
    for (let offset = 0; offset < 15; offset += 1) {
      const date = new Date(from)
      date.setDate(date.getDate() + offset)
      date.setHours(hour, minute, 0, 0)
      const weekday = date.getDay() || 7
      if (days.includes(weekday) && date.getTime() > from) return date.getTime()
    }
    return null
  }
  return from + 24 * 3_600_000
}

function statusMeta(automation, language) {
  if (automation.running) {
    return { label: language === 'en' ? 'Running' : '运行中', color: '#2f6fdd' }
  }
  if (automation.lifecycleStatus === 'failed') {
    return { label: language === 'en' ? 'Failed' : '失败', color: '#c44545' }
  }
  if (automation.lifecycleStatus === 'completed') {
    return { label: language === 'en' ? 'Completed' : '已完成', color: '#6e6e78' }
  }
  if (!automation.enabled || automation.lifecycleStatus === 'paused') {
    return { label: language === 'en' ? 'Paused' : '已暂停', color: '#9a7417' }
  }
  return { label: language === 'en' ? 'Active' : '已启用', color: '#35894a' }
}

function outcomeMeta(run, language) {
  if (run.outcome === 'succeeded') {
    return { label: language === 'en' ? 'Succeeded' : '成功', color: '#35894a' }
  }
  if (run.outcome === 'failed') {
    return { label: language === 'en' ? 'Failed' : '失败', color: '#c44545' }
  }
  if (run.outcome === 'stopped') {
    return { label: language === 'en' ? 'Stopped' : '已停止', color: '#9a7417' }
  }
  if (run.outcome === 'running') {
    return { label: language === 'en' ? 'Running' : '运行中', color: '#2f6fdd' }
  }
  if (run.dispatchStatus === 'skipped' || run.outcome === 'skipped') {
    return { label: language === 'en' ? 'Skipped' : '已跳过', color: '#9a7417' }
  }
  return { label: language === 'en' ? 'Dispatched' : '已派发', color: '#2f6fdd' }
}

function localDateInput(timestamp) {
  if (!timestamp) return ''
  const date = new Date(timestamp)
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

function matchesFilter(automation, filter) {
  if (filter === 'all') return true
  if (filter === 'running') return automation.running || (automation.enabled && automation.lifecycleStatus === 'active')
  if (filter === 'paused') {
    return automation.lifecycleStatus === 'paused' || (!automation.enabled && automation.lifecycleStatus !== 'completed')
  }
  if (filter === 'completed') return automation.lifecycleStatus === 'completed'
  return true
}

function frequencyFromRule(rule) {
  if (!rule) return 'daily'
  if (rule.unit === 'minute') return (rule.interval || 1) === 1 ? 'minute' : 'custom'
  if (rule.unit === 'hourly') return 'hourly'
  if (rule.unit === 'daily') return 'daily'
  if (rule.unit === 'weekly') return 'weekly'
  return 'custom'
}

function buildSchedule(draft, t) {
  const frequency = draft.frequency
  const interval = Math.max(1, Math.min(999, Number.parseInt(draft.interval, 10) || 1))
  const [hourValue, minuteValue] = String(draft.time || '09:00').split(':')
  const hour = Number.parseInt(hourValue, 10)
  const minute = Number.parseInt(minuteValue, 10)
  const needsTime = frequency === 'daily' || frequency === 'weekly'
  if (needsTime && (!Number.isInteger(hour) || !Number.isInteger(minute) || hour < 0 || hour > 23 || minute < 0 || minute > 59)) {
    return { error: t('时间格式应为 HH:MM', 'Time must use HH:MM') }
  }
  const anchorAt = Date.now()
  if (frequency === 'minute') {
    return {
      scheduleRule: { unit: 'minute', interval: 1, hour: 9, minute: 0, anchor_at: anchorAt },
      cronExpr: '* * * * *',
    }
  }
  if (frequency === 'custom') {
    return {
      scheduleRule: { unit: 'minute', interval, hour: 9, minute: 0, anchor_at: anchorAt },
      cronExpr: `*/${Math.min(59, interval)} * * * *`,
    }
  }
  if (frequency === 'hourly') {
    return {
      scheduleRule: { unit: 'hourly', interval, hour: 9, minute: 0, anchor_at: anchorAt },
      cronExpr: interval === 1 ? '0 * * * *' : `0 */${Math.min(23, interval)} * * *`,
    }
  }
  if (frequency === 'daily') {
    return {
      scheduleRule: { unit: 'daily', interval, hour, minute, anchor_at: anchorAt },
      cronExpr: interval === 1 ? `${minute} ${hour} * * *` : `${minute} ${hour} */${interval} * *`,
    }
  }
  if (frequency === 'weekly') {
    const weekdays = [...(draft.weekdays || [])].sort((a, b) => a - b)
    if (weekdays.length === 0) {
      return { error: t('请至少选择一个星期', 'Pick at least one weekday') }
    }
    return {
      scheduleRule: { unit: 'weekly', interval, hour, minute, weekdays, anchor_at: anchorAt },
      cronExpr: `${minute} ${hour} * * ${weekdays.join(',')}`,
    }
  }
  return { error: t('无法识别这个频率', 'Unsupported frequency') }
}

function Choice({ active, onClick, disabled = false, children }) {
  return (
    <button
      type="button"
      className={`app-pill app-choice-pill ${active ? 'active' : ''}`}
      aria-pressed={active}
      disabled={disabled}
      onClick={onClick}
    >
      {active && <Icon name="check" size={9} />}
      {children}
    </button>
  )
}

export default function AutomationsPage() {
  const { state, dispatch, t } = useDemo()
  const language = state.language
  const [filter, setFilter] = useState('all')
  const [view, setView] = useState('tasks')
  const [pendingDelete, setPendingDelete] = useState(null)
  const [editorOpen, setEditorOpen] = useState(false)
  const [editingId, setEditingId] = useState(null)
  const [draft, setDraft] = useState(null)
  const [formError, setFormError] = useState('')
  const [steps, setSteps] = useState({})
  const automationsRef = useRef(state.automations)
  const runLockRef = useRef(false)
  automationsRef.current = state.automations

  const providers = state.providers.filter((provider) => provider.enabled)
  const runningCount = state.automations.filter((automation) => automation.running).length
  const agentBusy = runningCount > 0
  const counts = useMemo(
    () => ({
      all: state.automations.length,
      running: state.automations.filter((automation) => matchesFilter(automation, 'running')).length,
      paused: state.automations.filter((automation) => matchesFilter(automation, 'paused')).length,
      completed: state.automations.filter((automation) => matchesFilter(automation, 'completed')).length,
    }),
    [state.automations],
  )
  const visible = useMemo(
    () => state.automations.filter((automation) => matchesFilter(automation, filter)),
    [state.automations, filter],
  )
  const history = useMemo(() => {
    const rows = []
    for (const automation of state.automations) {
      for (const run of automation.runs || []) {
        rows.push({ automation, run })
      }
    }
    rows.sort(
      (left, right) =>
        (Number(right.run.createdAt || right.run.scheduledAt) || 0) -
        (Number(left.run.createdAt || left.run.scheduledAt) || 0),
    )
    return rows
  }, [state.automations])

  const runningKey = state.automations
    .filter((automation) => automation.running)
    .map((automation) => automation.id)
    .sort()
    .join('|')

  useEffect(() => {
    if (!runningKey) {
      setSteps({})
      return undefined
    }
    const ids = runningKey.split('|')
    const timer = setInterval(() => {
      setSteps((current) => {
        const next = {}
        for (const id of ids) next[id] = ((current[id] || 0) + 1) % RUN_STEPS.length
        return next
      })
    }, 750)
    return () => clearInterval(timer)
  }, [runningKey])

  useEffect(() => {
    if (!editorOpen) return undefined
    function onKeyDown(event) {
      if (event.key === 'Escape') closeEditor()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [editorOpen]) // eslint-disable-line react-hooks/exhaustive-deps

  function defaultModel() {
    const provider =
      providers.find((entry) => entry.id === state.activeProvider) || providers[0] || null
    if (!provider) return { providerId: '', modelId: '' }
    return {
      providerId: provider.id,
      modelId: provider.models.includes(state.activeModel) ? state.activeModel : provider.models[0] || '',
    }
  }

  function blankDraft() {
    const model = defaultModel()
    return {
      title: '',
      prompt: '',
      frequency: 'daily',
      interval: '1',
      time: '09:00',
      weekdays: [1],
      maxRuns: '',
      endDate: '',
      providerId: model.providerId,
      modelId: model.modelId,
      permission: 'workspace',
    }
  }

  function draftFrom(automation) {
    const rule = automation.scheduleRule || {}
    const fallback = defaultModel()
    const selectedProvider = providers.find((entry) => entry.id === automation.modelSelection?.providerId)
    return {
      title: automation.title || '',
      prompt: automation.prompt || '',
      frequency: frequencyFromRule(rule),
      interval: String(rule.interval || 1),
      time: `${pad(rule.hour ?? 9)}:${pad(rule.minute ?? 0)}`,
      weekdays: rule.weekdays?.length ? [...rule.weekdays] : [1],
      maxRuns: automation.maxRuns ? String(automation.maxRuns) : '',
      endDate: localDateInput(automation.endAt),
      providerId: selectedProvider ? selectedProvider.id : fallback.providerId,
      modelId: selectedProvider
        ? selectedProvider.models.includes(automation.modelSelection?.modelId)
          ? automation.modelSelection.modelId
          : selectedProvider.models[0] || ''
        : fallback.modelId,
      permission: automation.mode || 'workspace',
    }
  }

  function openCreate() {
    setPendingDelete(null)
    setEditingId(null)
    setDraft(blankDraft())
    setFormError('')
    setEditorOpen(true)
  }

  function openEdit(automation) {
    setPendingDelete(null)
    setEditingId(automation.id)
    setDraft(draftFrom(automation))
    setFormError('')
    setEditorOpen(true)
  }

  function closeEditor() {
    setEditorOpen(false)
    setEditingId(null)
    setDraft(null)
    setFormError('')
  }

  function updateDraft(key, value) {
    setFormError('')
    setDraft((current) => (current ? { ...current, [key]: value } : current))
  }

  function toggleWeekday(day) {
    setDraft((current) => {
      if (!current) return current
      const has = current.weekdays.includes(day)
      if (has && current.weekdays.length === 1) return current
      const weekdays = has ? current.weekdays.filter((entry) => entry !== day) : [...current.weekdays, day]
      return { ...current, weekdays: weekdays.sort((a, b) => a - b) }
    })
  }

  function saveEditor() {
    if (!draft) return
    const title = draft.title.trim()
    const prompt = draft.prompt.trim()
    if (!title || !prompt) {
      setFormError(t('请填写标题和提示词', 'Enter a title and prompt'))
      return
    }
    const schedule = buildSchedule(draft, t)
    if (schedule.error) {
      setFormError(schedule.error)
      return
    }
    const provider = providers.find((entry) => entry.id === draft.providerId)
    if (!provider || !provider.models.includes(draft.modelId)) {
      setFormError(t('请选择一个可用的模型', 'Pick an available model'))
      return
    }
    const maxRuns = draft.maxRuns.trim() ? Math.max(1, Number.parseInt(draft.maxRuns, 10) || 1) : null
    let endAt = null
    if (draft.endDate) {
      endAt = new Date(`${draft.endDate}T23:59:00`).getTime()
      if (!Number.isFinite(endAt) || endAt <= Date.now()) {
        setFormError(t('结束日期需要晚于当前时间', 'The end date must be in the future'))
        return
      }
    }
    const modelSelection = { providerId: draft.providerId, modelId: draft.modelId }
    const patch = {
      title,
      prompt,
      cronExpr: schedule.cronExpr,
      scheduleRule: schedule.scheduleRule,
      recurring: !maxRuns,
      maxRuns,
      endAt,
      modelSelection,
      mode: draft.permission,
      nextRunAt: nextRunFor(schedule.scheduleRule),
    }
    if (editingId) {
      const existing = state.automations.find((automation) => automation.id === editingId)
      dispatch({
        type: 'UPDATE_AUTOMATION',
        id: editingId,
        patch: {
          ...patch,
          nextRunAt: existing?.lifecycleStatus === 'completed' ? null : patch.nextRunAt,
        },
      })
      dispatch({ type: 'NOTICE', text: t('定时任务已更新', 'Automation updated'), kind: 'success' })
    } else {
      dispatch({
        type: 'ADD_AUTOMATION',
        automation: {
          id: uid('automation'),
          ...patch,
          enabled: true,
          lifecycleStatus: 'active',
          lastRunAt: null,
          runCount: 0,
          scheduledRunCount: 0,
          targetConversationId: null,
          running: false,
          createdAt: Date.now(),
          dispatchAttempts: 0,
          runs: [],
        },
      })
      dispatch({ type: 'NOTICE', text: t('定时任务已创建', 'Automation created'), kind: 'success' })
      setFilter('all')
      setView('tasks')
    }
    closeEditor()
  }

  function runNow(automation) {
    if (runLockRef.current || automation.running || automationsRef.current.some((entry) => entry.running)) return
    runLockRef.current = true
    dispatch({ type: 'START_AUTOMATION_RUN', id: automation.id, trigger: 'manual' })
    dispatch({ type: 'NOTICE', text: t(`已派发「${automation.title}」`, `Dispatched “${automation.title}”`), kind: 'info' })
    setTimeout(() => {
      runLockRef.current = false
      const latest = automationsRef.current.find((entry) => entry.id === automation.id)
      if (!latest) return
      const runId = latest.runs?.[0]?.id
      dispatch({ type: 'FINISH_AUTOMATION_RUN', id: automation.id, runId, outcome: 'succeeded' })
      dispatch({
        type: 'NOTICE',
        text: t(`任务「${latest.title}」执行完成`, `Automation “${latest.title}” finished`),
        kind: 'success',
      })
    }, 2500)
  }

  function toggleAutomation(automation) {
    dispatch({ type: 'TOGGLE_AUTOMATION', id: automation.id })
    dispatch({
      type: 'NOTICE',
      text: automation.enabled
        ? t(`已暂停「${automation.title}」`, `Paused “${automation.title}”`)
        : t(`已恢复「${automation.title}」`, `Resumed “${automation.title}”`),
      kind: 'info',
    })
  }

  function confirmDelete(automation) {
    dispatch({ type: 'DELETE_AUTOMATION', id: automation.id })
    dispatch({ type: 'NOTICE', text: t('定时任务已删除', 'Automation deleted'), kind: 'success' })
    setPendingDelete(null)
  }

  function modelLabel(automation) {
    const provider = state.providers.find((entry) => entry.id === automation.modelSelection?.providerId)
    if (!provider) return t('未选择模型', 'No model')
    return automation.modelSelection?.modelId
      ? `${provider.name} · ${automation.modelSelection.modelId}`
      : provider.name
  }

  function permissionLabel(automation) {
    const permission = PERMISSIONS.find((entry) => entry.id === automation.mode) || PERMISSIONS[1]
    return t(permission.zh, permission.en)
  }

  function runStep(automation) {
    const index = steps[automation.id] || 0
    const step = RUN_STEPS[index % RUN_STEPS.length]
    return { text: t(step.zh, step.en), index: (index % RUN_STEPS.length) + 1 }
  }

  const schedulePreview = draft ? buildSchedule(draft, t) : null
  const saveDisabled = !draft || !draft.title.trim() || !draft.prompt.trim()
  const intervalUnitLabel = !draft
    ? ''
    : draft.frequency === 'hourly'
      ? t('小时', 'hours')
      : draft.frequency === 'daily'
        ? t('天', 'days')
        : draft.frequency === 'weekly'
          ? t('周', 'weeks')
          : t('分钟', 'minutes')

  return (
    <div className="app-page app-automations-page">
      <header className="app-page-head">
        <div className="app-page-head-main">
          <p className="app-eyebrow">AUTOMATIONS</p>
          <h1 className="app-page-title">{t('自动化任务', 'Scheduled automations')}</h1>
          <p className="app-page-sub">
            {t(
              '按本地时区执行持久化任务；任务由内置 Agent 串行执行，与应用同源。应用打开时运行，错过窗口不会补跑。',
              'Persistent tasks run in your local timezone. Tasks are executed serially by the built-in Agent from the same app while it is open; missed windows are skipped.',
            )}
          </p>
        </div>
        <div className="app-page-actions">
          <span className="app-pill">
            <Icon name="clock" size={9} />
            {t(
              `当前 ${state.automations.length} 个任务 · ${runningCount} 个运行中`,
              `${state.automations.length} tasks · ${runningCount} running`,
            )}
          </span>
          <button type="button" className="app-btn primary" onClick={openCreate}>
            <Icon name="plus" size={10} />
            {t('新建任务', 'New task')}
          </button>
        </div>
      </header>

      <div className="app-page-toolbar">
        <div className="app-segmented" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={view === 'tasks'}
            className={view === 'tasks' ? 'active' : ''}
            onClick={() => {
              setView('tasks')
              setPendingDelete(null)
            }}
          >
            {t('任务', 'Tasks')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={view === 'history'}
            className={view === 'history' ? 'active' : ''}
            onClick={() => {
              setView('history')
              setPendingDelete(null)
            }}
          >
            {t('运行历史', 'Run history')}
            <span>{history.length}</span>
          </button>
        </div>
        <div className="app-page-spacer" />
        {view === 'tasks' && (
          <div className="app-segmented small">
            {FILTERS.map((entry) => (
              <button
                type="button"
                key={entry.id}
                className={filter === entry.id ? 'active' : ''}
                onClick={() => {
                  setFilter(entry.id)
                  setPendingDelete(null)
                }}
              >
                {t(entry.zh, entry.en)}
                <span>{counts[entry.id]}</span>
              </button>
            ))}
          </div>
        )}
      </div>

      {view === 'tasks' ? (
        <div className="app-automation-list" style={{ padding: '0 22px 28px' }}>
          {visible.length === 0 ? (
            <section className="app-card app-empty">
              <Icon name="clock" size={26} />
              <p>{state.automations.length === 0 ? t('还没有定时任务', 'No scheduled tasks yet') : t('当前筛选下没有任务', 'No tasks match this filter')}</p>
              <small>
                {state.automations.length === 0
                  ? t('点击「新建任务」，或在对话中让 Agent 创建。', 'Create one here or ask the Agent in chat.')
                  : t('切换筛选条件查看其他任务。', 'Switch the filter to see other tasks.')}
              </small>
              {state.automations.length === 0 && (
                <button type="button" className="app-btn primary" onClick={openCreate}>
                  <Icon name="plus" size={10} />
                  {t('新建任务', 'New task')}
                </button>
              )}
            </section>
          ) : (
            visible.map((automation) => {
              const status = statusMeta(automation, language)
              const canToggle = automation.lifecycleStatus !== 'completed'
              const step = runStep(automation)
              return (
                <section
                  className={`app-card app-automation-card ${automation.running ? 'running' : ''}`}
                  key={automation.id}
                  style={{ flexDirection: 'column', gap: 8 }}
                >
                  <div className="app-card-head" style={{ alignItems: 'flex-start' }}>
                    <div className="app-automation-title" style={{ display: 'flex', alignItems: 'flex-start', gap: 8, minWidth: 0 }}>
                      <span className="app-status-dot" style={{ background: status.color, marginTop: 5 }} />
                      <div style={{ minWidth: 0 }}>
                        <h2 className="app-card-title" style={{ margin: 0 }}>{automation.title}</h2>
                        <div className="app-automation-badges" style={{ marginTop: 4 }}>
                          <span
                            className="app-pill small"
                            style={{
                              color: status.color,
                              borderColor: `${status.color}55`,
                              background: `${status.color}14`,
                            }}
                          >
                            {automation.running && <i className="app-spinner" />}
                            {status.label}
                          </span>
                          <span className="app-pill small">
                            <Icon name="refresh" size={8} />
                            {scheduleText(automation.scheduleRule, language)}
                          </span>
                          {automation.targetConversationId && (
                            <span className="app-pill small">{t('对话创建', 'From chat')}</span>
                          )}
                          {automation.maxRuns && (
                            <span className="app-pill small">
                              {t(`最多 ${automation.maxRuns} 次`, `Up to ${automation.maxRuns} runs`)}
                            </span>
                          )}
                        </div>
                      </div>
                    </div>
                    <div className="app-automation-actions" style={{ flexShrink: 0 }}>
                      <button
                        type="button"
                        className="app-btn ghost"
                        disabled={automation.running || agentBusy}
                        title={agentBusy && !automation.running ? t('Agent 正在执行其他任务', 'The Agent is running another task') : ''}
                        onClick={() => runNow(automation)}
                      >
                        <Icon name="arrow-right" size={9} />
                        {t('立即运行', 'Run now')}
                      </button>
                      {canToggle && (
                        <button type="button" className="app-btn ghost" onClick={() => toggleAutomation(automation)}>
                          {automation.enabled ? t('暂停', 'Pause') : t('恢复', 'Resume')}
                        </button>
                      )}
                      <button type="button" className="app-btn ghost" onClick={() => openEdit(automation)}>
                        <Icon name="pencil" size={9} />
                        {t('编辑', 'Edit')}
                      </button>
                      {pendingDelete === automation.id ? (
                        <>
                          <button type="button" className="app-btn danger" onClick={() => confirmDelete(automation)}>
                            {t('确认删除', 'Confirm delete')}
                          </button>
                          <button type="button" className="app-btn ghost" onClick={() => setPendingDelete(null)}>
                            {t('取消', 'Cancel')}
                          </button>
                        </>
                      ) : (
                        <button type="button" className="app-btn ghost" onClick={() => setPendingDelete(automation.id)}>
                          <Icon name="trash" size={9} />
                          {t('删除', 'Delete')}
                        </button>
                      )}
                    </div>
                  </div>

                  <p className="app-automation-prompt" style={{ margin: 0 }}>{automation.prompt}</p>

                  {automation.running && (
                    <div className="app-running-strip">
                      <i className="app-spinner" />
                      <span>{step.text}</span>
                      <em style={{ marginLeft: 'auto', fontStyle: 'normal' }}>
                        {t('步骤', 'Step')} {step.index}/{RUN_STEPS.length}
                      </em>
                    </div>
                  )}

                  <div
                    className="app-automation-meta"
                    style={{ marginTop: 2, paddingTop: 8, borderTop: '1px solid var(--border-soft, #e9e9ef)' }}
                  >
                    <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                      <small style={{ color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{t('下次运行', 'Next')}</small>
                      <b style={{ fontWeight: 500, color: 'var(--text, #33333a)' }}>{formatStamp(automation.nextRunAt)}</b>
                    </span>
                    <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                      <small style={{ color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{t('上次运行', 'Last')}</small>
                      <b style={{ fontWeight: 500, color: 'var(--text, #33333a)' }}>{formatStamp(automation.lastRunAt)}</b>
                    </span>
                    <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                      <small style={{ color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{t('运行次数', 'Runs')}</small>
                      <b style={{ fontWeight: 500, color: 'var(--text, #33333a)' }}>{automation.runCount}</b>
                    </span>
                    <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                      <small style={{ color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{t('模型', 'Model')}</small>
                      <b
                        style={{
                          overflow: 'hidden',
                          maxWidth: 200,
                          fontWeight: 500,
                          color: 'var(--text, #33333a)',
                          textOverflow: 'ellipsis',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        {modelLabel(automation)}
                      </b>
                    </span>
                    <span style={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
                      <small style={{ color: 'var(--faint, #9b9ba5)', fontSize: 10.4 }}>{t('权限', 'Permission')}</small>
                      <b style={{ fontWeight: 500, color: 'var(--text, #33333a)' }}>{permissionLabel(automation)}</b>
                    </span>
                  </div>
                </section>
              )
            })
          )}
        </div>
      ) : (
        <section className="app-card app-run-history" style={{ margin: '0 22px 28px' }}>
          <div className="app-card-head">
            <div>
              <h2 className="app-card-title">{t('运行历史', 'Run history')}</h2>
              <p className="app-card-sub">
                {t(
                  '所有任务的运行记录，按时间倒序排列。',
                  'Every run across all tasks, newest first.',
                )}
              </p>
            </div>
            <span className="app-pill">{history.length}</span>
          </div>

          {history.length === 0 ? (
            <div className="app-empty compact">
              <Icon name="clock" size={20} />
              <p>{t('还没有运行记录', 'No runs yet')}</p>
              <small>{t('点击「立即运行」或等待定时触发。', 'Press Run now or wait for the schedule.')}</small>
            </div>
          ) : (
            <div className="app-history-list">
              {history.map(({ automation, run }) => {
                const live = automation.running && automation.runs?.[0]?.id === run.id
                const outcome = live
                  ? { label: language === 'en' ? 'Running' : '运行中', color: '#2f6fdd' }
                  : outcomeMeta(run, language)
                return (
                  <article
                    className="app-history-row"
                    key={run.id}
                    style={{ display: 'flex', flexDirection: 'column', gap: 4, alignItems: 'stretch' }}
                  >
                    <div
                      className="app-history-head"
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        gap: 7,
                        flexWrap: 'wrap',
                        padding: 0,
                        borderBottom: 'none',
                        textTransform: 'none',
                        letterSpacing: 0,
                      }}
                    >
                      <span
                        className="app-pill small"
                        style={{
                          color: outcome.color,
                          borderColor: `${outcome.color}55`,
                          background: `${outcome.color}14`,
                        }}
                      >
                        {outcome.label}
                      </span>
                      <span className="app-pill small">
                        {run.trigger === 'manual' ? t('手动', 'Manual') : t('定时', 'Scheduled')}
                      </span>
                      <b style={{ color: 'var(--text-strong, #141418)', fontSize: 12.4 }}>{automation.title}</b>
                      <em style={{ marginLeft: 'auto', fontStyle: 'normal', color: 'var(--faint, #9b9ba5)' }}>
                        {formatStamp(run.createdAt || run.scheduledAt)}
                      </em>
                    </div>
                    {run.error && (
                      <p className="app-history-error" style={{ margin: 0 }}>{run.error}</p>
                    )}
                    <p className="app-history-meta" style={{ margin: 0, display: 'flex', gap: 10, flexWrap: 'wrap' }}>
                      <span>session {run.sessionId}</span>
                      <span>
                        {t('运行次数', 'Runs')} {automation.runCount}
                      </span>
                    </p>
                  </article>
                )
              })}
            </div>
          )}
        </section>
      )}

      {editorOpen && draft && (
        <div className="app-modal-backdrop" style={{ position: 'fixed' }} onClick={closeEditor}>
          <div
            className="app-modal app-automation-editor"
            role="dialog"
            aria-modal="true"
            aria-label={editingId ? t('编辑任务', 'Edit task') : t('新建任务', 'New task')}
            onClick={(event) => event.stopPropagation()}
          >
            <div className="app-modal-head">
              <Icon name="clock" size={14} />
              <strong>{editingId ? t('编辑任务', 'Edit task') : t('新建任务', 'New task')}</strong>
              <div className="app-page-spacer" />
              <button type="button" className="app-icon-button" title={t('关闭', 'Close')} onClick={closeEditor}>
                <Icon name="x" size={10} />
              </button>
            </div>

            <div className="app-form-body" style={{ gap: 10 }}>
              <label className="app-field">
                <span>{t('标题', 'Title')}</span>
                <input
                  autoFocus
                  value={draft.title}
                  placeholder={t('例如：每20分钟检查新论文', 'e.g. Check for new papers every 20 minutes')}
                  onChange={(event) => updateDraft('title', event.target.value)}
                />
              </label>

              <label className="app-field">
                <span>{t('提示词', 'Prompt')}</span>
                <textarea
                  rows={4}
                  value={draft.prompt}
                  placeholder={t(
                    '描述 Agent 每次运行时要完成的工作…',
                    'Describe what the Agent should do on each run…',
                  )}
                  onChange={(event) => updateDraft('prompt', event.target.value)}
                />
              </label>

              <div className="app-field">
                <span>{t('频率', 'Frequency')}</span>
                <div className="app-inline-choices">
                  {FREQUENCIES.map((entry) => (
                    <Choice
                      key={entry.id}
                      active={draft.frequency === entry.id}
                      onClick={() => updateDraft('frequency', entry.id)}
                    >
                      {t(entry.zh, entry.en)}
                    </Choice>
                  ))}
                </div>
              </div>

              <div className="app-form-row">
                <label className="app-field">
                  <span>
                    {t('间隔数字', 'Interval')}
                    <em style={{ marginLeft: 5, color: 'var(--faint, #9b9ba5)', fontStyle: 'normal' }}>
                      · {intervalUnitLabel}
                    </em>
                  </span>
                  <input
                    type="number"
                    min="1"
                    disabled={draft.frequency === 'minute'}
                    value={draft.frequency === 'minute' ? '1' : draft.interval}
                    onChange={(event) => updateDraft('interval', event.target.value)}
                  />
                </label>
                {(draft.frequency === 'daily' || draft.frequency === 'weekly') && (
                  <label className="app-field">
                    <span>{t('时间', 'Time')}</span>
                    <input
                      type="time"
                      value={draft.time}
                      onChange={(event) => updateDraft('time', event.target.value)}
                    />
                  </label>
                )}
              </div>

              {draft.frequency === 'weekly' && (
                <div className="app-field">
                  <span>{t('星期', 'Weekdays')}</span>
                  <div className="app-inline-choices">
                    {WEEKDAYS.map((day) => (
                      <Choice
                        key={day.id}
                        active={draft.weekdays.includes(day.id)}
                        onClick={() => toggleWeekday(day.id)}
                      >
                        {t(day.zh, day.en)}
                      </Choice>
                    ))}
                  </div>
                </div>
              )}

              <div className="app-form-row">
                <label className="app-field">
                  <span>{t('最大运行次数', 'Maximum runs')}</span>
                  <input
                    type="number"
                    min="1"
                    value={draft.maxRuns}
                    placeholder={t('留空表示不限', 'Leave empty for unlimited')}
                    onChange={(event) => updateDraft('maxRuns', event.target.value)}
                  />
                </label>
                <label className="app-field">
                  <span>{t('结束日期', 'End date')}</span>
                  <input
                    type="date"
                    value={draft.endDate}
                    onChange={(event) => updateDraft('endDate', event.target.value)}
                  />
                </label>
              </div>

              <label className="app-field">
                <span>{t('模型', 'Model')}</span>
                <select
                  value={`${draft.providerId}::${draft.modelId}`}
                  onChange={(event) => {
                    const value = event.target.value
                    const split = value.indexOf('::')
                    updateDraft('providerId', value.slice(0, split))
                    updateDraft('modelId', value.slice(split + 2))
                  }}
                >
                  {providers.length === 0 && <option value="::">{t('尚未配置模型', 'No models configured')}</option>}
                  {providers.map((provider) => (
                    <optgroup key={provider.id} label={provider.name}>
                      {provider.models.map((modelId) => (
                        <option key={`${provider.id}::${modelId}`} value={`${provider.id}::${modelId}`}>
                          {provider.name} · {modelId}
                        </option>
                      ))}
                    </optgroup>
                  ))}
                </select>
              </label>

              <div className="app-field">
                <span>{t('权限', 'Permission')}</span>
                <div className="app-permission-list">
                  {PERMISSIONS.map((entry) => {
                    const active = draft.permission === entry.id
                    return (
                      <button
                        type="button"
                        key={entry.id}
                        className={`app-choice app-permission ${active ? 'active' : ''}`}
                        aria-pressed={active}
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          gap: 8,
                          width: '100%',
                          padding: '7px 9px',
                          border: '1px solid var(--border, #d9d9e0)',
                          borderColor: active ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)',
                          borderRadius: 6,
                          background: active ? 'var(--accent-soft, #e7effc)' : 'var(--elevated, #ffffff)',
                          textAlign: 'left',
                        }}
                        onClick={() => updateDraft('permission', entry.id)}
                      >
                        <span className="app-choice-copy">
                          <b>{t(entry.zh, entry.en)}</b>
                          <small>{t(entry.hintZh, entry.hintEn)}</small>
                        </span>
                        {active && <Icon name="check" size={10} />}
                      </button>
                    )
                  })}
                </div>
              </div>

              <div
                className="app-schedule-summary"
                style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap', lineHeight: 1.6 }}
              >
                <span>{t('调度预览', 'Schedule preview')}</span>
                <b style={{ color: 'var(--text-strong, #141418)' }}>
                  {schedulePreview && !schedulePreview.error ? scheduleText(schedulePreview.scheduleRule, language) : '—'}
                </b>
                <code
                  style={{
                    display: 'inline-block',
                    margin: 0,
                    padding: '2px 6px',
                    borderRadius: 4,
                    background: 'var(--elevated, #ffffff)',
                    color: 'var(--faint, #9b9ba5)',
                    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
                    fontSize: 11.1,
                  }}
                >
                  {schedulePreview && !schedulePreview.error ? schedulePreview.cronExpr : '—'}
                </code>
                <span style={{ marginLeft: 'auto' }}>{t('下次运行', 'Next run')}</span>
                <b style={{ color: 'var(--text-strong, #141418)' }}>
                  {schedulePreview && !schedulePreview.error
                    ? formatStamp(nextRunFor(schedulePreview.scheduleRule))
                    : '—'}
                </b>
              </div>
            </div>

            <div className="app-modal-actions">
              <span
                className={`app-hint ${saveDisabled || formError ? 'warning' : ''}`}
                style={{ flex: 1, marginRight: 'auto', textAlign: 'left' }}
              >
                {formError || (saveDisabled ? t('标题与提示词均为必填', 'Title and prompt are required') : '')}
              </span>
              <button type="button" className="app-btn ghost" onClick={closeEditor}>
                {t('取消', 'Cancel')}
              </button>
              <button type="button" className="app-btn primary" disabled={saveDisabled} onClick={saveEditor}>
                {editingId ? t('保存修改', 'Save changes') : t('创建任务', 'Create task')}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
