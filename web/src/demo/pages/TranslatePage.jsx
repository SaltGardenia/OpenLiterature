import { useEffect, useRef } from 'react'
import Icon from '../Icon'
import { demoTranslate } from '../agent/engine'
import { formatStamp, uid } from '../data'
import { useDemo } from '../state'

const TARGETS = [
  { code: 'zh-CN', zh: '简体中文', en: 'Simplified Chinese' },
  { code: 'zh-TW', zh: '繁体中文', en: 'Traditional Chinese' },
  { code: 'en', zh: '英语', en: 'English' },
  { code: 'ja', zh: '日语', en: 'Japanese' },
  { code: 'ko', zh: '韩语', en: 'Korean' },
  { code: 'de', zh: '德语', en: 'German' },
  { code: 'fr', zh: '法语', en: 'French' },
  { code: 'es', zh: '西班牙语', en: 'Spanish' },
  { code: 'ru', zh: '俄语', en: 'Russian' },
]

const SAMPLE_TEXT =
  'The dominant sequence transduction models are based on complex recurrent or convolutional neural networks in an encoder-decoder configuration.'

const SAMPLE_LABEL = 'ABSTRACT · p.1'

const C = {
  page: {
    display: 'flex',
    flexDirection: 'column',
    height: '100%',
    minHeight: 0,
    background: 'var(--bg, #f5f5f8)',
  },
  head: {
    display: 'flex',
    alignItems: 'flex-end',
    gap: 20,
    padding: '18px 22px 12px',
    flexWrap: 'wrap',
    flex: 'none',
  },
  headMain: { display: 'flex', flexDirection: 'column', gap: 4, minWidth: 340, maxWidth: 760 },
  eyebrow: {
    margin: 0,
    color: 'var(--accent, #2f6fdd)',
    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
    fontSize: 11.1,
    letterSpacing: '0.09em',
    textTransform: 'uppercase',
  },
  title: {
    margin: 0,
    color: 'var(--text-strong, #141418)',
    fontSize: 26,
    lineHeight: 1.2,
    fontWeight: 600,
  },
  sub: { margin: 0, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 },
  actions: { marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' },
  grid: {
    flex: 1,
    minHeight: 0,
    overflowY: 'auto',
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1.05fr) minmax(0, 0.95fr)',
    gap: 16,
    alignItems: 'start',
    padding: '0 22px 28px',
  },
  stack: { display: 'flex', flexDirection: 'column', gap: 14, minWidth: 0 },
  card: {
    display: 'flex',
    flexDirection: 'column',
    gap: 12,
    minWidth: 0,
    padding: '14px 16px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 10,
    background: 'var(--panel, #fbfbfc)',
  },
  cardHead: { display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: 12 },
  cardTitle: { margin: 0, color: 'var(--text-strong, #141418)', fontSize: 13, fontWeight: 600 },
  cardSub: { margin: '4px 0 0', color: 'var(--muted, #6e6e78)', fontSize: 12.4, lineHeight: 1.55 },
  note: {
    display: 'flex',
    alignItems: 'flex-start',
    gap: 7,
    margin: 0,
    padding: '9px 10px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--accent-soft, #e7effc)',
    color: 'var(--text, #33333a)',
    fontSize: 12.4,
    lineHeight: 1.5,
  },
  choiceList: { display: 'flex', flexDirection: 'column', gap: 8 },
  choice: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    width: '100%',
    padding: '10px 11px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 8,
    background: 'var(--elevated, #ffffff)',
    color: 'var(--text, #33333a)',
    textAlign: 'left',
  },
  choiceActive: {
    borderColor: 'var(--accent, #2f6fdd)',
    background: 'var(--accent-soft, #e7effc)',
  },
  choiceIcon: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    flex: 'none',
    width: 27,
    height: 27,
    borderRadius: 7,
    background: 'var(--panel-alt, #f0f0f3)',
    color: 'var(--accent, #2f6fdd)',
  },
  choiceCopy: { display: 'flex', flexDirection: 'column', gap: 2, flex: 1, minWidth: 0 },
  choiceTitle: { color: 'var(--text-strong, #141418)', fontSize: 14.3, fontWeight: 600 },
  small: { color: 'var(--muted, #6e6e78)', fontSize: 11.7, lineHeight: 1.5 },
  hint: { color: 'var(--muted, #6e6e78)', fontSize: 11.7, lineHeight: 1.5 },
  hintWarn: { color: 'var(--yellow, #9a7417)', fontSize: 11.7, lineHeight: 1.5 },
  field: { display: 'flex', flexDirection: 'column', gap: 5, color: 'var(--text, #33333a)', fontSize: 13 },
  fieldLabel: { color: 'var(--text-strong, #141418)', fontSize: 13, fontWeight: 500 },
  input: {
    width: '100%',
    minHeight: 30,
    padding: '7px 9px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 6,
    background: 'var(--elevated, #ffffff)',
    color: 'var(--text, #33333a)',
    fontSize: 13.7,
    lineHeight: 1.55,
    resize: 'vertical',
  },
  chipGrid: { display: 'flex', flexWrap: 'wrap', gap: 6 },
  provider: {
    display: 'flex',
    flexDirection: 'column',
    gap: 6,
    padding: '8px 9px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--panel-alt, #f0f0f3)',
  },
  providerHead: { display: 'flex', alignItems: 'center', gap: 7, minWidth: 0 },
  providerUrl: {
    overflow: 'hidden',
    color: 'var(--faint, #9b9ba5)',
    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
    fontSize: 10.4,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  modelRow: { display: 'flex', alignItems: 'center', gap: 5, flexWrap: 'wrap' },
  choiceExpand: {
    display: 'flex',
    flexDirection: 'column',
    gap: 8,
    marginLeft: 37,
    paddingLeft: 10,
    borderLeft: '2px solid var(--accent-soft, #e7effc)',
  },
  switchList: { display: 'flex', flexDirection: 'column', gap: 10 },
  switchField: { display: 'flex', alignItems: 'center', gap: 12 },
  switchCopy: { display: 'flex', flexDirection: 'column', gap: 1, flex: 1, minWidth: 0 },
  switchCopyTitle: { color: 'var(--text-strong, #141418)', fontSize: 13.7, fontWeight: 500 },
  previewPage: {
    display: 'flex',
    flexDirection: 'column',
    gap: 10,
    minHeight: 220,
    padding: '18px 18px 20px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 8,
    background: 'var(--elevated, #ffffff)',
  },
  previewLabel: {
    color: 'var(--faint, #9b9ba5)',
    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
    fontSize: 10.4,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  previewSource: { margin: 0, color: 'var(--text, #33333a)', fontSize: 14.3, lineHeight: 1.85 },
  mark: { padding: '1px 0', borderRadius: 2, background: 'rgba(255, 212, 0, 0.42)', color: 'inherit' },
  bubble: {
    display: 'flex',
    flexDirection: 'column',
    gap: 6,
    marginTop: 2,
    padding: '10px 11px',
    border: '1px solid var(--accent-soft, #dbe8fb)',
    borderRadius: 8,
    background: 'var(--panel-alt, #f0f0f3)',
    boxShadow: 'var(--shadow-sm, 0 1px 3px rgba(20,20,24,0.07))',
  },
  bubbleHead: {
    display: 'flex',
    alignItems: 'center',
    gap: 5,
    color: 'var(--accent, #2f6fdd)',
    fontSize: 11.1,
    fontWeight: 600,
  },
  previewOriginal: {
    margin: 0,
    color: 'var(--faint, #9b9ba5)',
    fontSize: 11.1,
    lineHeight: 1.55,
    textDecoration: 'line-through',
    textDecorationColor: 'var(--border, #d9d9e0)',
  },
  previewTranslation: { margin: 0, color: 'var(--text-strong, #141418)', fontSize: 13.7, lineHeight: 1.65 },
  testActions: { display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' },
  result: {
    display: 'flex',
    flexDirection: 'column',
    gap: 7,
    padding: '10px 11px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--panel-alt, #f0f0f3)',
  },
  resultHead: { display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap', color: 'var(--muted, #6e6e78)', fontSize: 11.1 },
  sourceText: { margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 11.7, lineHeight: 1.5 },
  translation: { margin: 0, color: 'var(--text-strong, #141418)', fontSize: 14.3, lineHeight: 1.6 },
  placeholder: {
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 6,
    minHeight: 76,
    padding: '14px 12px',
    border: '1px dashed var(--border, #d9d9e0)',
    borderRadius: 7,
    color: 'var(--faint, #9b9ba5)',
    textAlign: 'center',
  },
  historyList: { display: 'flex', flexDirection: 'column', gap: 8, maxHeight: 330, overflowY: 'auto' },
  historyRow: {
    display: 'flex',
    flexDirection: 'column',
    gap: 5,
    padding: '9px 10px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--panel-alt, #f0f0f3)',
  },
  historyHead: {
    display: 'flex',
    alignItems: 'center',
    gap: 6,
    minWidth: 0,
    color: 'var(--muted, #6e6e78)',
    fontFamily: 'inherit',
    fontSize: 11.1,
    letterSpacing: 0,
    textTransform: 'none',
  },
  historySource: { margin: 0, color: 'var(--faint, #9b9ba5)', fontSize: 11.7, lineHeight: 1.45 },
  historyResult: { margin: 0, color: 'var(--text, #33333a)', fontSize: 13, lineHeight: 1.55 },
  empty: {
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 6,
    padding: '22px 12px',
    color: 'var(--faint, #9b9ba5)',
    textAlign: 'center',
  },
}

function patchSelection(dispatch, patch) {
  dispatch({ type: 'SET_TRANSLATION', scope: 'selection', mode: 'selection', patch })
}

function targetLabel(code, t) {
  const target = TARGETS.find((entry) => entry.code === code) || TARGETS[0]
  return t(target.zh, target.en)
}

function engineLabel(selection, providers, t) {
  if (selection.service === 'google') return t('Google 翻译', 'Google Translate')
  if (selection.service === 'agent') {
    const provider = providers.find((entry) => entry.id === selection.model?.providerId)
    if (provider && selection.model?.modelId) return `${provider.name} · ${selection.model.modelId}`
    return t('Agent 模型', 'Agent model')
  }
  return t('未选择', 'Not selected')
}

function Card({ children }) {
  return (
    <section className="app-card" style={C.card}>
      {children}
    </section>
  )
}

function CardHead({ title, sub, right }) {
  return (
    <div className="app-card-head" style={C.cardHead}>
      <div style={{ minWidth: 0 }}>
        <h2 className="app-card-title" style={C.cardTitle}>{title}</h2>
        {sub && <p className="app-card-sub" style={C.cardSub}>{sub}</p>}
      </div>
      {right}
    </div>
  )
}

function Switch({ checked, onToggle, label, hint }) {
  return (
    <label className="app-switch-field" style={C.switchField}>
      <span className="app-switch-copy" style={C.switchCopy}>
        <b style={C.switchCopyTitle}>{label}</b>
        {hint && <small style={C.small}>{hint}</small>}
      </span>
      <input
        type="checkbox"
        className="app-switch"
        checked={checked}
        aria-label={label}
        onChange={() => onToggle()}
      />
    </label>
  )
}

export default function TranslatePage() {
  const { state, dispatch, t } = useDemo()
  const selection = state.translations.selection
  const providers = state.providers.filter((provider) => provider.enabled)
  const history = selection.history || []
  const historyRef = useRef(history)
  const runToken = useRef(0)
  historyRef.current = history

  useEffect(() => {
    if (selection.status === 'running') {
      patchSelection(dispatch, { status: 'idle' })
    }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  const agentProvider = providers.find((provider) => provider.id === selection.model?.providerId)
  const agentReady = Boolean(agentProvider && selection.model?.modelId)
  const serviceReady = selection.service === 'google' || (selection.service === 'agent' && agentReady)
  const inputReady = Boolean(selection.testInput.trim())
  const running = selection.status === 'running'
  const canTest = serviceReady && inputReady && !running
  const blockedHint =
    selection.service === 'none'
      ? t('请先选择翻译服务', 'Select a translation service first')
      : selection.service === 'agent' && !agentReady
        ? t('请先选择具体的 Agent 模型', 'Pick a specific Agent model first')
        : !inputReady
          ? t('请先输入要测试的文字', 'Enter some text to test first')
          : t('测试只使用演示译文，不会发起真实外部请求', 'The test uses demo output and makes no real request')

  function clearRunResult() {
    runToken.current += 1
  }

  function chooseService(service) {
    clearRunResult()
    if (service === 'agent') {
      const model = selection.model?.modelId
        ? selection.model
        : { providerId: state.activeProvider, modelId: state.activeModel }
      patchSelection(dispatch, { service: 'agent', model, status: 'idle', result: null })
      return
    }
    patchSelection(dispatch, { service, model: null, status: 'idle', result: null })
  }

  function chooseModel(providerId, modelId) {
    clearRunResult()
    patchSelection(dispatch, {
      service: 'agent',
      model: { providerId, modelId },
      status: 'idle',
      result: null,
    })
  }

  function runTest() {
    if (!canTest) return
    const text = selection.testInput.trim()
    const snapshot = {
      service: selection.service,
      target: selection.target,
      engine: engineLabel(selection, providers, t),
    }
    const token = ++runToken.current
    patchSelection(dispatch, { status: 'running' })
    setTimeout(() => {
      if (runToken.current !== token) return
      const result = demoTranslate(text, snapshot.target === 'en' ? 'en' : 'zh')
      const entry = {
        id: uid('translate'),
        text,
        result,
        target: snapshot.target,
        service: snapshot.service,
        engine: snapshot.engine,
        createdAt: Date.now(),
      }
      patchSelection(dispatch, {
        status: 'done',
        result: entry,
        history: [entry, ...historyRef.current],
      })
    }, 600)
  }

  function copyResult(text) {
    if (!text) return
    navigator.clipboard?.writeText(text).catch(() => {})
    dispatch({ type: 'NOTICE', text: t('译文已复制到剪贴板', 'Translation copied to clipboard'), kind: 'success' })
  }

  const selectedEngine = engineLabel(selection, providers, t)
  const selectedTarget = targetLabel(selection.target, t)
  const sampleTargetLabel = selection.target === 'zh-CN' ? selectedTarget : t('演示样张', 'Demo sample')
  const statusColor = selection.service === 'none' ? '#9a7417' : '#2f6fdd'
  const sampleTranslation = demoTranslate(SAMPLE_TEXT)

  return (
    <div className="app-page app-translate-page" style={C.page}>
      <header className="app-page-head" style={C.head}>
        <div className="app-page-head-main" style={C.headMain}>
          <p className="app-eyebrow" style={C.eyebrow}>PDF TRANSLATE</p>
          <h1 className="app-page-title" style={C.title}>{t('划词翻译', 'Selection translation')}</h1>
          <p className="app-page-sub" style={C.sub}>
            {t(
              '在 PDF 中选中文字后翻译，不自动调用任何服务。',
              'Translate selected PDF text. No service is called automatically.',
            )}
          </p>
        </div>
        <div className="app-page-actions" style={C.actions}>
          <span
            className="app-pill"
            style={{ color: statusColor, borderColor: `${statusColor}55`, background: `${statusColor}14` }}
          >
            <Icon name="globe" size={9} />
            {selectedEngine}
          </span>
          <span className="app-pill">{selectedTarget}</span>
        </div>
      </header>

      <div className="app-translate-grid" style={C.grid}>
        <div className="app-stack" style={C.stack}>
          <Card>
            <CardHead
              title={t('翻译服务', 'Translation service')}
              sub={t(
                '默认不选择服务；只有你明确点选后，选区翻译才会生效。',
                'No service is selected by default. Selection translation works only after you pick one.',
              )}
            />

            <p className="app-note" style={C.note}>
              <Icon name="info" size={11} />
              <span>
                {t(
                  '演示环境不发起真实外部请求；选择 Agent 后使用当前模型配置。',
                  'This demo makes no real external requests. Choosing Agent uses the current model configuration.',
                )}
              </span>
            </p>

            <div className="app-choice-list" style={C.choiceList}>
              <button
                type="button"
                className={`app-choice ${selection.service === 'none' ? 'active' : ''}`}
                aria-pressed={selection.service === 'none'}
                style={{ ...C.choice, ...(selection.service === 'none' ? C.choiceActive : {}) }}
                onClick={() => chooseService('none')}
              >
                <span className="app-choice-icon" style={C.choiceIcon}>
                  <Icon name="info" size={12} />
                </span>
                <span className="app-choice-copy" style={C.choiceCopy}>
                  <b style={C.choiceTitle}>{t('不选择', 'No service')}</b>
                  <small style={C.small}>{t('保持关闭，选中文字时不会发起请求', 'Stay off; selecting text sends nothing')}</small>
                </span>
                {selection.service === 'none' && <Icon name="check" size={11} />}
              </button>

              <button
                type="button"
                className={`app-choice ${selection.service === 'agent' ? 'active' : ''}`}
                aria-pressed={selection.service === 'agent'}
                style={{ ...C.choice, ...(selection.service === 'agent' ? C.choiceActive : {}) }}
                onClick={() => chooseService('agent')}
              >
                <span className="app-choice-icon" style={C.choiceIcon}>
                  <Icon name="sparkles" size={12} />
                </span>
                <span className="app-choice-copy" style={C.choiceCopy}>
                  <b style={C.choiceTitle}>{t('Agent 模型', 'Agent model')}</b>
                  <small style={C.small}>
                    {t(
                      '使用内置 Agent 的供应商与模型，默认取当前模型配置',
                      'Uses an Agent provider and model; defaults to the current model',
                    )}
                  </small>
                </span>
                {selection.service === 'agent' && <Icon name="check" size={11} />}
              </button>

              {selection.service === 'agent' && (
                <div className="app-choice-expand" style={C.choiceExpand}>
                  {providers.length === 0 ? (
                    <p className="app-hint warning" style={C.hintWarn}>
                      {t(
                        '还没有可用的 Agent 模型。先在 Agent → 模型 中添加供应商和模型。',
                        'No Agent models are available. Add a provider and model under Agent → Models.',
                      )}
                    </p>
                  ) : (
                    providers.map((provider) => (
                      <div className="app-provider" key={provider.id} style={C.provider}>
                        <div className="app-provider-head" style={C.providerHead}>
                          <b style={{ color: 'var(--text-strong, #141418)', fontSize: 13 }}>{provider.name}</b>
                          <span style={C.providerUrl}>{provider.baseUrl}</span>
                          {provider.id === state.activeProvider && (
                            <em className="app-pill small" style={{ height: 20, fontSize: 11.1 }}>
                              {t('当前供应商', 'Current')}
                            </em>
                          )}
                        </div>
                        <div className="app-model-pills" style={C.modelRow}>
                          {provider.models.map((modelId) => {
                            const active =
                              selection.model?.providerId === provider.id && selection.model?.modelId === modelId
                            return (
                              <button
                                type="button"
                                key={modelId}
                                className={`app-pill app-model-pill ${active ? 'active' : ''}`}
                                aria-pressed={active}
                                style={{
                                  height: 25,
                                  fontSize: 11.7,
                                  ...(active ? { color: 'var(--accent, #2f6fdd)', background: 'var(--accent-soft, #e7effc)' } : {}),
                                }}
                                onClick={() => chooseModel(provider.id, modelId)}
                              >
                                {active && <Icon name="check" size={9} />}
                                {modelId}
                                {provider.id === state.activeProvider && modelId === state.activeModel && (
                                  <small style={{ color: 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>
                                    {t('当前', 'current')}
                                  </small>
                                )}
                              </button>
                            )
                          })}
                        </div>
                      </div>
                    ))
                  )}
                </div>
              )}

              <button
                type="button"
                className={`app-choice ${selection.service === 'google' ? 'active' : ''}`}
                aria-pressed={selection.service === 'google'}
                style={{ ...C.choice, ...(selection.service === 'google' ? C.choiceActive : {}) }}
                onClick={() => chooseService('google')}
              >
                <span className="app-choice-icon" style={C.choiceIcon}>
                  <Icon name="globe" size={12} />
                </span>
                <span className="app-choice-copy" style={C.choiceCopy}>
                  <b style={C.choiceTitle}>{t('Google 翻译', 'Google Translate')}</b>
                  <small style={C.small}>
                    {t(
                      '免费接口，不读取 Agent 的 API 配置；演示中仅展示模拟结果',
                      'Free endpoint; does not read Agent API settings. The demo shows simulated output only',
                    )}
                  </small>
                </span>
                {selection.service === 'google' && <Icon name="check" size={11} />}
              </button>
            </div>
          </Card>

          <Card>
            <CardHead
              title={t('目标语言', 'Target language')}
              sub={t('源语言自动检测，目标语言随设置保存。', 'The source is detected automatically; the target is saved with these settings.')}
            />
            <div className="app-chip-grid" style={C.chipGrid}>
              {TARGETS.map((target) => {
                const active = selection.target === target.code
                return (
                  <button
                    type="button"
                    key={target.code}
                    className={`app-pill app-lang-pill ${active ? 'active' : ''}`}
                    aria-pressed={active}
                    style={{ height: 28, fontSize: 12.4 }}
                    onClick={() => {
                      clearRunResult()
                      patchSelection(dispatch, { target: target.code, status: 'idle', result: null })
                    }}
                  >
                    {t(target.zh, target.en)}
                    <small style={{ color: active ? 'inherit' : 'var(--faint, #9b9ba5)', fontSize: 9.8 }}>{target.code}</small>
                  </button>
                )
              })}
            </div>
          </Card>

          <Card>
            <CardHead
              title={t('阅读器行为', 'Reader behaviour')}
              sub={t(
                '自动翻译默认关闭；只有点击「翻译」或主动开启后才会发起请求。',
                'Automatic translation is off by default; requests run only after you click Translate or enable it here.',
              )}
            />

            <div className="app-switch-list" style={C.switchList}>
              <Switch
                checked={selection.autoTranslate}
                onToggle={() => patchSelection(dispatch, { autoTranslate: !selection.autoTranslate })}
                label={t('自动翻译', 'Translate automatically')}
                hint={t('选中文字后直接显示译文', 'Translate as soon as text is selected')}
              />
              <Switch
                checked={selection.showOriginal}
                onToggle={() => patchSelection(dispatch, { showOriginal: !selection.showOriginal })}
                label={t('显示原文', 'Show source text')}
                hint={t('在译文上方保留选中的原文', 'Keep the selected source above the translation')}
              />
            </div>

            <label className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('自定义提示词', 'Custom prompt')}</span>
              <textarea
                rows={3}
                style={C.input}
                value={selection.prompt}
                placeholder={t(
                  '可选：补充翻译要求，留空使用内置学术提示词',
                  'Optional extra instruction; leave empty for the built-in academic prompt',
                )}
                onChange={(event) => patchSelection(dispatch, { prompt: event.target.value })}
              />
              <small style={C.small}>
                {t(
                  '仅 Agent 模型使用；译文会保留公式、引用标记与专有名词。',
                  'Applies to Agent models only. Formulas, citation markers and proper nouns are preserved.',
                )}
              </small>
            </label>
          </Card>
        </div>

        <div className="app-stack" style={C.stack}>
          <Card>
            <CardHead
              title={t('效果预览', 'Preview')}
              sub={t(
                '选中句子的示意效果，不是真实 PDF；演示样张固定返回简体中文。',
                'An illustration of a selection, not a real PDF; the demo sample always returns Simplified Chinese.',
              )}
              right={<span className="app-pill">{selectedTarget}</span>}
            />
            <div className="app-preview-page" style={C.previewPage}>
              <span className="app-preview-label" style={C.previewLabel}>{SAMPLE_LABEL}</span>
              <p className="app-preview-source" style={C.previewSource}>
                <mark style={C.mark}>{SAMPLE_TEXT}</mark>
              </p>
              <div className="app-preview-bubble" style={C.bubble}>
                <div className="app-preview-bubble-head" style={C.bubbleHead}>
                  <Icon name="globe" size={9} />
                  <span>{selectedEngine}</span>
                  <em style={{ marginLeft: 'auto', fontStyle: 'normal', color: 'var(--muted, #6e6e78)' }}>
                    {sampleTargetLabel}
                  </em>
                </div>
                {selection.showOriginal && <p className="app-preview-original" style={C.previewOriginal}>{SAMPLE_TEXT}</p>}
                <p className="app-preview-translation" style={C.previewTranslation}>{sampleTranslation}</p>
              </div>
            </div>
          </Card>

          <Card>
            <CardHead
              title={t('测试翻译', 'Test translation')}
              sub={t(
                '确认所选服务与目标语言；演示不会发起真实请求，结果会追加到测试记录。',
                'Check the selected service and target. The demo makes no real request; results are appended to the test history.',
              )}
            />

            <label className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('输入文本', 'Input text')}</span>
              <textarea
                rows={3}
                style={C.input}
                value={selection.testInput}
                placeholder={t(
                  '输入一句英文或中文，测试当前翻译服务…',
                  'Type a sentence to test the selected service…',
                )}
                onChange={(event) => patchSelection(dispatch, { testInput: event.target.value })}
              />
            </label>

            <div className="app-test-actions" style={C.testActions}>
              <button type="button" className="app-btn primary" disabled={!canTest} onClick={runTest}>
                <Icon name="globe" size={10} />
                {running ? t('正在翻译…', 'Translating…') : t('测试翻译', 'Test translation')}
              </button>
              <button
                type="button"
                className="app-btn ghost"
                onClick={() => patchSelection(dispatch, { testInput: '' })}
                disabled={!selection.testInput}
              >
                {t('清空', 'Clear')}
              </button>
              <span className={`app-hint ${!canTest ? 'warning' : ''}`} style={!canTest ? C.hintWarn : C.hint}>
                {blockedHint}
              </span>
            </div>

            {selection.status === 'running' && (
              <div className="app-test-result loading" style={{ ...C.result, flexDirection: 'row', alignItems: 'center' }}>
                <i className="app-spinner" />
                <span style={C.small}>{t('正在使用演示译文…', 'Preparing demo output…')}</span>
              </div>
            )}

            {selection.status === 'done' && selection.result && (
              <div className="app-test-result" style={C.result}>
                <div className="app-test-result-head" style={C.resultHead}>
                  <Icon name="check" size={10} />
                  <b style={{ color: 'var(--text-strong, #141418)' }}>{selection.result.engine}</b>
                  <span>{targetLabel(selection.result.target, t)}</span>
                  <em style={{ marginLeft: 'auto', fontStyle: 'normal' }}>{formatStamp(selection.result.createdAt)}</em>
                  <button
                    type="button"
                    className="app-icon-button"
                    title={t('复制译文', 'Copy translation')}
                    onClick={() => copyResult(selection.result.result)}
                  >
                    <Icon name="copy" size={10} />
                  </button>
                </div>
                <p className="app-test-source" style={C.sourceText}>{selection.result.text}</p>
                <p className="app-test-translation" style={C.translation}>{selection.result.result}</p>
              </div>
            )}

            {selection.status !== 'running' && selection.status !== 'done' && (
              <div className="app-test-placeholder" style={C.placeholder}>
                <Icon name="sparkles" size={16} />
                <p style={{ margin: 0 }}>{t('测试结果会显示在这里。', 'The test result appears here.')}</p>
              </div>
            )}
          </Card>

          <Card>
            <CardHead
              title={t('测试记录', 'Test history')}
              sub={t(`本次会话保存 ${history.length} 条记录。`, `${history.length} records kept for this session.`)}
              right={
                history.length > 0 ? (
                  <button
                    type="button"
                    className="app-btn ghost"
                    onClick={() => patchSelection(dispatch, { history: [] })}
                  >
                    {t('清空记录', 'Clear history')}
                  </button>
                ) : null
              }
            />

            {history.length === 0 ? (
              <div className="app-empty compact" style={C.empty}>
                <Icon name="clock" size={18} />
                <p style={{ margin: 0 }}>{t('还没有测试记录', 'No test records yet')}</p>
                <small style={C.small}>{t('选择服务并测试后，结果会追加到这里。', 'Pick a service and run a test to append results here.')}</small>
              </div>
            ) : (
              <div className="app-history-list" style={C.historyList}>
                {history.map((entry) => (
                  <article className="app-history-row" key={entry.id} style={C.historyRow}>
                    <div className="app-history-head" style={C.historyHead}>
                      <span className="app-pill small" style={{ height: 21, fontSize: 11.1 }}>{targetLabel(entry.target, t)}</span>
                      <b style={{ color: 'var(--text-strong, #141418)', fontSize: 12.4 }}>{entry.engine}</b>
                      <em style={{ marginLeft: 'auto', fontStyle: 'normal' }}>{formatStamp(entry.createdAt)}</em>
                      <button
                        type="button"
                        className="app-icon-button"
                        title={t('再次测试这段文字', 'Test this text again')}
                        onClick={() =>
                          patchSelection(dispatch, { testInput: entry.text, status: 'idle', result: null })
                        }
                      >
                        <Icon name="refresh" size={10} />
                      </button>
                      <button
                        type="button"
                        className="app-icon-button"
                        title={t('复制译文', 'Copy translation')}
                        onClick={() => copyResult(entry.result)}
                      >
                        <Icon name="copy" size={10} />
                      </button>
                    </div>
                    <p className="app-history-source" style={C.historySource}>{entry.text}</p>
                    <p className="app-history-result" style={C.historyResult}>{entry.result}</p>
                  </article>
                ))}
              </div>
            )}
          </Card>
        </div>
      </div>
    </div>
  )
}
