import { useEffect, useMemo, useState } from 'react'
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
  padding: '13px 15px',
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

const DEFAULT_CONTEXT_LIMIT = 131072

function contextKey(providerId, modelId) {
  return `${providerId}:${modelId}`
}

function formatTokens(value) {
  const tokens = Number(value)
  if (!Number.isFinite(tokens) || tokens <= 0) return '—'
  if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(tokens % 1_000_000 === 0 ? 0 : 1)}M`
  if (tokens >= 1000) return `${Math.round(tokens / 1000)}K`
  return String(tokens)
}

function formatTokenCount(value) {
  return new Intl.NumberFormat('en-US').format(Number(value) || 0)
}

function Field({ label, hint, children }) {
  return (
    <div className="app-field" style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
      <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13, fontWeight: 500 }}>{label}</span>
      {children}
      {hint ? <span style={{ ...HINT, fontSize: 11.1 }}>{hint}</span> : null}
    </div>
  )
}

function KeyStatus({ saved }) {
  const { t } = useDemo()
  return (
    <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4, color: saved ? 'var(--green, #35894a)' : 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>
      <i style={{ width: 6, height: 6, borderRadius: 999, background: saved ? 'var(--green, #35894a)' : 'var(--faint, #9b9ba5)' }} />
      {saved ? t('已保存', 'Saved') : t('未保存', 'Not saved')}
    </span>
  )
}

function ProviderForm({ editing, provider, onCancel, onSave }) {
  const { t } = useDemo()
  const [name, setName] = useState(provider?.name || '')
  const [baseUrl, setBaseUrl] = useState(provider?.baseUrl || '')
  const [models, setModels] = useState((provider?.models || []).join(', '))
  const [apiKey, setApiKey] = useState('')
  const [error, setError] = useState('')

  function submit() {
    const trimmedName = name.trim()
    const trimmedUrl = baseUrl.trim()
    const parsedModels = [
      ...new Set(
        models
          .split(/[,，\s]+/)
          .map((entry) => entry.trim())
          .filter(Boolean),
      ),
    ]
    if (!trimmedName) {
      setError(t('请填写供应商名称', 'Enter a provider name'))
      return
    }
    if (!/^https?:\/\//i.test(trimmedUrl)) {
      setError(t('Base URL 需要以 http:// 或 https:// 开头', 'Base URL must start with http:// or https://'))
      return
    }
    onSave({ name: trimmedName, baseUrl: trimmedUrl, models: parsedModels, apiKey: apiKey.trim() })
  }

  return (
    <div className="app-provider-form" style={{ ...CARD, borderColor: 'var(--accent, #2f6fdd)' }}>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 2, marginBottom: 11 }}>
        <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15.6 }}>
          {editing ? t('编辑供应商', 'Edit provider') : t('添加供应商', 'Add provider')}
        </strong>
        <span style={HINT}>
          {editing
            ? t('修改接口地址、密钥状态或模型列表。', 'Change the endpoint, key status or model list.')
            : t('填写 OpenAI 兼容接口地址与密钥，再添加至少一个模型。', 'Enter an OpenAI-compatible endpoint and key, then add at least one model.')}
        </span>
      </div>
      <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 10 }}>
        <Field label={t('名称', 'Name')}>
          <input className="app-field-input" style={INPUT} value={name} onChange={(event) => setName(event.target.value)} placeholder="DeepSeek" />
        </Field>
        <Field label="Base URL">
          <input
            className="app-field-input"
            style={{ ...INPUT, ...MONO, fontSize: 13 }}
            value={baseUrl}
            onChange={(event) => setBaseUrl(event.target.value)}
            placeholder="https://api.deepseek.com/v1"
          />
        </Field>
      </div>
      <div style={{ height: 10 }} />
      <Field
        label="API Key"
        hint={editing ? t('留空不会改动现有密钥；密钥只保存在本机。', 'Leave blank to keep the current key; keys stay on this machine.') : t('本地服务可留空；密钥只保存在本机，不会写入书库。', 'Optional for local servers. The key stays on this machine.')}
      >
        <input
          className="app-field-input"
          type="password"
          autoComplete="new-password"
          style={INPUT}
          value={apiKey}
          onChange={(event) => setApiKey(event.target.value)}
          placeholder={provider?.apiKeySaved ? t('已保存（不显示原值）', 'Saved (hidden)') : 'sk-…'}
        />
      </Field>
      <div style={{ height: 10 }} />
      <Field label={t('模型（逗号分隔，可选）', 'Models (comma separated, optional)')}>
        <input
          className="app-field-input"
          style={{ ...INPUT, ...MONO, fontSize: 13 }}
          value={models}
          onChange={(event) => setModels(event.target.value)}
          placeholder="deepseek-chat, deepseek-reasoner"
        />
      </Field>
      {error && (
        <div
          style={{
            marginTop: 9,
            padding: '6px 8px',
            border: '1px solid var(--red, #c44545)',
            borderRadius: 5,
            color: 'var(--red, #c44545)',
            fontSize: 12.4,
          }}
        >
          {error}
        </div>
      )}
      <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 11 }}>
        <span style={{ ...HINT, flex: 1 }}>{t('保存后可在供应商卡片中切换模型。', 'After saving, switch models from the provider card.')}</span>
        <button type="button" className="app-btn" onClick={onCancel}>
          {t('取消', 'Cancel')}
        </button>
        <button type="button" className="app-btn primary" onClick={submit}>
          <Icon name="save" size={11} />
          {t('保存供应商', 'Save provider')}
        </button>
      </div>
    </div>
  )
}

function ProviderCard({ provider, expanded, onToggle, onEdit, onDelete }) {
  const { state, dispatch, t } = useDemo()
  const activeProvider = state.activeProvider === provider.id
  const activeModel = state.activeModel
  const [confirm, setConfirm] = useState(false)
  const [newModel, setNewModel] = useState('')

  function setModel(modelId) {
    dispatch({ type: 'SET_MODEL', providerId: provider.id, modelId })
  }

  function setLimit(modelId, value) {
    dispatch({ type: 'SET_CONTEXT_LIMIT', key: contextKey(provider.id, modelId), value })
  }

  function addModel(event) {
    event.stopPropagation()
    const value = newModel.trim()
    if (!value) return
    if (provider.models.includes(value)) {
      dispatch({ type: 'NOTICE', text: t('该模型已存在', 'This model already exists'), kind: 'warning' })
      return
    }
    const models = [...provider.models, value]
    dispatch({ type: 'UPDATE_PROVIDER', id: provider.id, patch: { models } })
    setNewModel('')
    dispatch({ type: 'NOTICE', text: t(`已添加模型 ${value}`, `Model ${value} added`), kind: 'success' })
  }

  return (
    <div
      className={`app-card app-provider-card ${activeProvider ? 'active' : ''}`}
      style={{
        ...CARD,
        padding: '14px 16px',
        borderColor: activeProvider ? 'var(--accent, #2f6fdd)' : 'var(--border, #d9d9e0)',
        background: activeProvider ? 'var(--panel, #fbfbfc)' : 'var(--panel, #fbfbfc)',
      }}
    >
      <div style={{ display: 'flex', alignItems: 'flex-start', gap: 10 }}>
        <span
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            width: 30,
            height: 30,
            flex: '0 0 auto',
            borderRadius: 7,
            background: activeProvider ? 'var(--accent-soft, #e7effc)' : 'var(--panel-alt, #f0f0f3)',
            color: activeProvider ? 'var(--accent, #2f6fdd)' : 'var(--muted, #6e6e78)',
          }}
        >
          <Icon name="sparkles" size={14} />
        </span>
        <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 4 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' }}>
            <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15.6 }}>{provider.name}</strong>
            {activeProvider && <span className="app-pill active" style={{ height: 20, fontSize: 11.1 }}>{t('使用中', 'ACTIVE')}</span>}
            <span className="app-count-mono">{provider.models.length} {t('个模型', 'models')}</span>
            <KeyStatus saved={provider.apiKeySaved} />
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
            <Icon name="network" size={10} />
            <span style={{ ...MONO, overflow: 'hidden', color: 'var(--faint, #9b9ba5)', fontSize: 11.1, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              {provider.baseUrl}
            </span>
          </div>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 4, flex: '0 0 auto' }}>
          <button type="button" className="app-btn" style={{ height: 26, padding: '0 9px', fontSize: 13 }} onClick={onEdit}>
            {t('编辑', 'Edit')}
          </button>
          <button
            type="button"
            className="app-btn danger"
            style={{ height: 26, padding: '0 8px', fontSize: 13 }}
            onClick={() => setConfirm(true)}
          >
            {t('删除', 'Delete')}
          </button>
          <button
            type="button"
            className="app-icon-button"
            aria-label={expanded ? t('收起模型', 'Collapse models') : t('展开模型', 'Expand models')}
            onClick={onToggle}
          >
            <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={11} />
          </button>
        </div>
      </div>

      {confirm && (
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 8,
            marginTop: 10,
            padding: '8px 10px',
            border: '1px solid var(--red, #c44545)',
            borderRadius: 6,
            background: 'var(--panel-alt, #f0f0f3)',
          }}
        >
          <Icon name="info" size={12} />
          <span style={{ flex: 1, color: 'var(--red, #c44545)', fontSize: 13 }}>
            {t(`删除「${provider.name}」及其模型配置？`, `Delete “${provider.name}” and its model config?`)}
          </span>
          <button type="button" className="app-btn" style={{ height: 25, fontSize: 13 }} onClick={() => setConfirm(false)}>
            {t('取消', 'Cancel')}
          </button>
          <button
            type="button"
            className="app-btn danger"
            style={{ height: 25, fontSize: 13 }}
            onClick={() => {
              setConfirm(false)
              onDelete()
            }}
          >
            {t('确认删除', 'Delete')}
          </button>
        </div>
      )}

      {expanded && (
        <div style={{ marginTop: 11, borderTop: '1px solid var(--border-soft, #e9e9ef)', paddingTop: 4 }}>
          {provider.models.length === 0 ? (
            <div style={{ padding: '10px 0', color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>
              {t('未配置模型。', 'No models configured.')}
            </div>
          ) : (
            provider.models.map((model) => {
              const selected = activeProvider && activeModel === model
              const key = contextKey(provider.id, model)
              const limit = state.contextLimits[key]
              return (
                <div
                  key={model}
                  className="app-model-row"
                  onClick={() => setModel(model)}
                  style={{
                    display: 'grid',
                    gridTemplateColumns: '20px minmax(0, 1fr) 118px 64px',
                    alignItems: 'center',
                    gap: 8,
                    minHeight: 34,
                    padding: '4px 6px',
                    borderTop: '1px solid var(--border-soft, #e9e9ef)',
                    borderRadius: 5,
                    background: selected ? 'var(--accent-soft, #e7effc)' : 'transparent',
                    cursor: 'pointer',
                  }}
                >
                  <input
                    type="radio"
                    name="app-active-model"
                    checked={selected}
                    onChange={() => setModel(model)}
                    onClick={(event) => event.stopPropagation()}
                    style={{ accentColor: 'var(--accent, #2f6fdd)', margin: 0 }}
                    aria-label={t(`使用 ${model}`, `Use ${model}`)}
                  />
                  <span style={{ ...MONO, display: 'flex', alignItems: 'center', gap: 6, minWidth: 0, color: selected ? 'var(--accent, #2f6fdd)' : 'var(--text, #33333a)', fontSize: 13 }}>
                    <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{model}</span>
                    {selected && <span className="app-pill active" style={{ height: 18, padding: '0 6px', fontSize: 10.4 }}>{t('当前', 'ON')}</span>}
                  </span>
                  <label
                    className="app-model-limit"
                    onClick={(event) => event.stopPropagation()}
                    style={{ display: 'flex', alignItems: 'center', gap: 5, color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}
                  >
                    <span>{t('上下文', 'Context')}</span>
                    <input
                      type="number"
                      min="1000"
                      step="1000"
                      value={limit ?? DEFAULT_CONTEXT_LIMIT}
                      onChange={(event) => {
                        const raw = event.target.value
                        const parsed = Number(raw)
                        setLimit(model, raw === '' || !Number.isFinite(parsed) ? '' : parsed)
                      }}
                      onBlur={() => {
                        if (limit === '' || !Number(limit)) setLimit(model, DEFAULT_CONTEXT_LIMIT)
                      }}
                      style={{
                        ...MONO,
                        width: 78,
                        height: 23,
                        padding: '0 5px',
                        border: '1px solid var(--border, #d9d9e0)',
                        borderRadius: 4,
                        background: 'var(--bg, #f5f5f8)',
                        color: 'var(--text, #33333a)',
                        fontSize: 11.7,
                        textAlign: 'right',
                      }}
                    />
                  </label>
                  <span style={{ ...MONO, color: 'var(--muted, #6e6e78)', fontSize: 11.1, textAlign: 'right' }}>
                    {formatTokens(limit ?? DEFAULT_CONTEXT_LIMIT)} tokens
                  </span>
                </div>
              )
            })
          )}
          <div style={{ display: 'flex', alignItems: 'center', gap: 5, marginTop: 7 }}>
            <input
              className="app-field-input"
              style={{ ...INPUT, height: 26, ...MONO, fontSize: 12.4 }}
              value={newModel}
              placeholder={t('添加模型名称，回车保存', 'Add a model name, press Enter')}
              onChange={(event) => setNewModel(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') addModel(event)
              }}
              onClick={(event) => event.stopPropagation()}
            />
            <button type="button" className="app-btn" style={{ height: 26, fontSize: 13 }} onClick={addModel}>
              <Icon name="plus" size={10} />
              {t('添加模型', 'Add model')}
            </button>
          </div>
        </div>
      )}
    </div>
  )
}

export default function ModelsPage() {
  const { state, dispatch, t } = useDemo()
  const [expanded, setExpanded] = useState(() => new Set(state.providers.map((provider) => provider.id)))
  const [editingId, setEditingId] = useState(null)
  const [adding, setAdding] = useState(false)

  useEffect(() => {
    setExpanded((current) => {
      const next = new Set(current)
      for (const provider of state.providers) {
        if (!current.has(provider.id) && provider.id === state.activeProvider) next.add(provider.id)
      }
      return next
    })
  }, [state.providers, state.activeProvider])

  const activeProvider = state.providers.find((provider) => provider.id === state.activeProvider)
  const activeLimit = activeProvider
    ? state.contextLimits[contextKey(activeProvider.id, state.activeModel)] ?? DEFAULT_CONTEXT_LIMIT
    : DEFAULT_CONTEXT_LIMIT

  const totalModels = useMemo(
    () => state.providers.reduce((sum, provider) => sum + provider.models.length, 0),
    [state.providers],
  )

  function toggle(id) {
    setExpanded((current) => {
      const next = new Set(current)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  function deleteProvider(provider) {
    dispatch({ type: 'DELETE_PROVIDER', id: provider.id })
    dispatch({ type: 'NOTICE', text: t(`已删除供应商「${provider.name}」`, `Provider “${provider.name}” deleted`), kind: 'success' })
    if (editingId === provider.id) setEditingId(null)
  }

  function saveEdit(provider, values) {
    const previousActive = state.activeProvider === provider.id ? state.activeModel : null
    const patch = {
      name: values.name,
      baseUrl: values.baseUrl,
      models: values.models,
      apiKeySaved: values.apiKey ? true : provider.apiKeySaved,
    }
    dispatch({ type: 'UPDATE_PROVIDER', id: provider.id, patch })
    setEditingId(null)
    if (previousActive && !values.models.includes(previousActive)) {
      dispatch({ type: 'SET_MODEL', providerId: provider.id, modelId: values.models[0] || '' })
    }
    dispatch({ type: 'NOTICE', text: t(`已更新供应商「${values.name}」`, `Provider “${values.name}” updated`), kind: 'success' })
  }

  function createProvider(values) {
    const provider = {
      id: uid('provider'),
      name: values.name,
      models: values.models,
      enabled: true,
      baseUrl: values.baseUrl,
      apiKeySaved: true,
    }
    dispatch({ type: 'ADD_PROVIDER', provider })
    setExpanded((current) => new Set([...current, provider.id]))
    setAdding(false)
    dispatch({ type: 'NOTICE', text: t(`已添加供应商「${values.name}」`, `Provider “${values.name}” added`), kind: 'success' })
  }

  return (
    <div className="app-page app-models-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div className="app-page-head" style={{ display: 'flex', alignItems: 'flex-end', gap: 16, padding: '18px 22px 12px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4, minWidth: 300 }}>
          <span className="app-eyebrow" style={{ ...SECTION_LABEL, color: 'var(--accent, #2f6fdd)' }}>
            AGENT PROVIDERS
          </span>
          <h1 className="app-page-title" style={{ margin: 0, color: 'var(--text-strong, #141418)', fontSize: 24, lineHeight: 1.2, fontWeight: 600 }}>
            {t('模型', 'Models')}
          </h1>
          <p className="app-page-sub" style={{ margin: 0, maxWidth: 620, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 }}>
            {t(
              '配置右侧栏 Agent 使用的供应商与模型；API Key 只保存在本机。',
              'Providers and models for the sidebar agent. API keys stay on this machine.',
            )}
          </p>
        </div>
        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8 }}>
          <span className="app-pill">
            <Icon name="sparkles" size={10} />
            {state.providers.length} {t('个供应商', 'providers')}
          </span>
          <span className="app-pill">
            <Icon name="network" size={10} />
            {totalModels} {t('个模型', 'models')}
          </span>
        </div>
      </div>

      <div className="app-models-scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 22px 30px' }}>
        <div
          className="app-active-model-card"
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 10,
            padding: '10px 13px',
            marginBottom: 12,
            border: '1px solid var(--accent, #2f6fdd)',
            borderRadius: 9,
            background: 'var(--accent-soft, #e7effc)',
          }}
        >
          <Icon name="sparkles" size={14} />
          <span style={{ color: 'var(--muted, #6e6e78)', fontSize: 13 }}>{t('当前激活模型', 'Active model')}</span>
          {activeProvider && state.activeModel ? (
            <>
              <strong style={{ color: 'var(--text-strong, #141418)', fontSize: 15 }}>{activeProvider.name}</strong>
              <span style={{ ...MONO, color: 'var(--accent, #2f6fdd)', fontSize: 13.7 }}>{state.activeModel}</span>
              <span style={{ flex: 1 }} />
              <span className="app-pill" style={{ height: 22, background: 'var(--panel, #fbfbfc)' }}>
                {formatTokenCount(activeLimit)} tokens
              </span>
            </>
          ) : (
            <span style={{ color: 'var(--faint, #9b9ba5)', fontSize: 13 }}>{t('尚未选择模型', 'No model selected')}</span>
          )}
        </div>

        <div className="app-card app-models-intro" style={{ ...CARD, display: 'flex', gap: 9, marginBottom: 12 }}>
          <Icon name="info" size={13} />
          <p style={{ ...HINT, color: 'var(--muted, #6e6e78)' }}>
            {t(
              '使用 OpenAI 兼容接口。密钥只保存在本机应用配置目录；添加供应商后，可在卡片中选择当前模型并单独设置上下文窗口。',
              'OpenAI-compatible endpoints. Keys stay in the local app config directory. After adding a provider, choose the active model and set each context window from its card.',
            )}
          </p>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 8 }}>
          <span style={SECTION_LABEL}>{t('供应商', 'PROVIDERS')}</span>
          <span className="app-count-mono">{state.providers.length}</span>
          <span style={{ flex: 1 }} />
          <span style={{ ...HINT, fontSize: 11.1 }}>{t('点击模型行可切换', 'Click a model row to switch')}</span>
        </div>

        <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
          {state.providers.map((provider) => {
            if (editingId === provider.id) {
              return (
                <ProviderForm
                  key={provider.id}
                  editing
                  provider={provider}
                  onCancel={() => setEditingId(null)}
                  onSave={(values) => saveEdit(provider, values)}
                />
              )
            }
            return (
              <ProviderCard
                key={provider.id}
                provider={provider}
                expanded={expanded.has(provider.id)}
                onToggle={() => toggle(provider.id)}
                onEdit={() => {
                  setAdding(false)
                  setEditingId(provider.id)
                }}
                onDelete={() => deleteProvider(provider)}
              />
            )
          })}

          {state.providers.length === 0 && (
            <div className="app-page-empty" style={{ minHeight: 140, border: '1px dashed var(--border, #d9d9e0)', borderRadius: 9 }}>
              <Icon name="sparkles" size={24} />
              <p style={{ margin: 0 }}>{t('还没有供应商', 'No providers yet')}</p>
              <span style={{ fontSize: 13 }}>{t('添加一个 OpenAI 兼容接口开始使用。', 'Add an OpenAI-compatible endpoint to get started.')}</span>
            </div>
          )}

          {adding ? (
            <ProviderForm onCancel={() => setAdding(false)} onSave={createProvider} />
          ) : (
            <button
              type="button"
              className="app-add-provider"
              onClick={() => {
                setEditingId(null)
                setAdding(true)
              }}
              style={{
                width: '100%',
                height: 40,
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 7,
                border: '1px dashed var(--border, #d9d9e0)',
                borderRadius: 9,
                background: 'transparent',
                color: 'var(--muted, #6e6e78)',
                fontSize: 13.7,
                fontWeight: 600,
                cursor: 'pointer',
              }}
            >
              <Icon name="plus" size={12} />
              {t('添加供应商', 'Add provider')}
            </button>
          )}
        </div>

        <div style={{ marginTop: 16, display: 'flex', flexDirection: 'column', gap: 4 }}>
          <span style={SECTION_LABEL}>{t('上下文管理', 'CONTEXT MANAGEMENT')}</span>
          <p style={HINT}>
            {t(
              '接近上下文窗口上限时，较早的消息与工具结果会自动压缩，保留任务目标、关键条目 ID、最近对话和压缩摘要。各模型的窗口可在上方单独设置。',
              'As the context window fills, older messages and tool results are compacted automatically, keeping goals, key item IDs, recent turns and a summary. Set each model’s window above.',
            )}
          </p>
        </div>
      </div>
    </div>
  )
}
