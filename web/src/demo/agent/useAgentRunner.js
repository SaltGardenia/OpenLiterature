import { useRef } from 'react'
import { uid } from '../data'
import { useDemo } from '../state'
import { buildAgentPlan } from './engine'

export function useAgentRunner() {
  const { state, dispatch, t, itemMap } = useDemo()
  const timers = useRef([])
  const assistantRef = useRef(null)
  const stoppedRef = useRef(false)

  function clearAgentTimers() {
    for (const timer of timers.current) clearTimeout(timer)
    timers.current = []
  }

  function later(callback, delay) {
    const timer = setTimeout(callback, delay)
    timers.current.push(timer)
    return timer
  }

  function finishPlan(plan, assistantId) {
    if (stoppedRef.current) return
    dispatch({
      type: 'AGENT_UPDATE',
      id: assistantId,
      patch: {
        text: plan.final,
        pending: false,
        automationId: plan.automation?.id || null,
      },
    })
    for (const action of plan.actions) {
      if (action.type === 'ADD_AUTOMATION') {
        dispatch({ type: 'ADD_AUTOMATION', automation: action.automation })
      } else if (action.type === 'APPEND_NOTE') {
        const item = itemMap.get(action.key)
        if (item) {
          const suffix = action.text
          const marker = '\n---\n'
          const note = item.note.includes(marker)
            ? item.note.replace(marker, `${suffix}${marker}`)
            : `${item.note}${suffix}`
          dispatch({ type: 'UPDATE_NOTE', key: action.key, note })
        }
      } else if (action.type === 'OPEN_PAGE') {
        dispatch({ type: 'OPEN_PAGE', kind: action.kind })
      }
    }
    dispatch({ type: 'AGENT_FINISH' })
    dispatch({ type: 'AGENT_SET', patch: { step: plan.steps.length, status: 'done' } })
    assistantRef.current = null
  }

  function send(override) {
    if (state.agent.running) return
    const prompt = String(override ?? state.agent.input).trim()
    if (!prompt) return
    clearAgentTimers()
    stoppedRef.current = false
    const plan = buildAgentPlan(prompt, state, t, state.language === 'en')
    const assistantId = uid('agent')
    assistantRef.current = assistantId
    dispatch({ type: 'AGENT_ADD', message: { role: 'user', text: prompt } })
    dispatch({
      type: 'AGENT_ADD',
      message: {
        id: assistantId,
        role: 'assistant',
        text: '',
        thinking: '',
        tools: [],
        pending: true,
        automationId: null,
      },
    })
    dispatch({ type: 'AGENT_SET', patch: { input: '', autoTitle: plan.conversationTitle || prompt.slice(0, 42) } })
    dispatch({ type: 'AGENT_START' })

    let index = 0
    const runStep = () => {
      if (stoppedRef.current) return
      if (index >= plan.steps.length) {
        later(() => finishPlan(plan, assistantId), 520)
        return
      }
      const step = plan.steps[index++]
      dispatch({ type: 'AGENT_SET', patch: { step: index, status: 'thinking' } })
      if (step.kind === 'thinking') {
        dispatch({
          type: 'AGENT_UPDATE',
          id: assistantId,
          patch: (message) => ({
            thinking: `${message.thinking || ''}${message.thinking ? '\n' : ''}${step.text}`,
          }),
        })
        later(runStep, 620)
        return
      }
      const tool = { ...step, pending: true, result: step.result, duration: step.duration }
      dispatch({
        type: 'AGENT_UPDATE',
        id: assistantId,
        patch: (message) => ({ tools: [...(message.tools || []), tool] }),
      })
      dispatch({ type: 'AGENT_SET', patch: { status: 'tool' } })
      later(() => {
        if (stoppedRef.current) return
        dispatch({
          type: 'AGENT_UPDATE',
          id: assistantId,
          patch: (message) => ({
            tools: message.tools.map((entry) => (entry === tool ? { ...entry, pending: false } : entry)),
          }),
        })
        later(runStep, 280)
      }, 620)
    }
    later(runStep, 360)
  }

  function stop() {
    if (!state.agent.running) return
    stoppedRef.current = true
    clearAgentTimers()
    if (assistantRef.current) {
      dispatch({
        type: 'AGENT_UPDATE',
        id: assistantRef.current,
        patch: (message) => ({
          text: t('已停止本轮任务。', 'This turn was stopped.'),
          pending: false,
          tools: (message.tools || []).map((tool) => (tool.pending ? { ...tool, pending: false, stopped: true } : tool)),
        }),
      })
    }
    dispatch({ type: 'AGENT_FINISH' })
    assistantRef.current = null
  }

  return { send, stop }
}
