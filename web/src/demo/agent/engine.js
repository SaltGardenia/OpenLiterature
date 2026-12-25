import { addMinutes, creatorLine, itemByKey, uid } from '../data'

const TRANSLATIONS = {
  'The dominant sequence transduction models are based on complex recurrent or convolutional neural networks in an encoder-decoder configuration.':
    '主流的序列转换模型基于编码器—解码器结构中的复杂循环或卷积神经网络。',
  'Transformers are slow and memory-hungry on long sequences, since the time and memory complexity of self-attention are quadratic in sequence length.':
    'Transformer 在长序列上速度慢且内存开销大，因为自注意力的时间与内存复杂度随序列长度呈二次增长。',
  'Foundation language models are becoming increasingly capable, yet their inference remains expensive.':
    '基础语言模型的能力不断增强，但推理成本依然高昂。',
}

const TITLE_TRANSLATIONS = {
  'Attention Is All You Need': '注意力就是你所需要的一切',
  'FlashAttention: Fast and Memory-Efficient Exact Attention with IO-Awareness': 'FlashAttention：具有 IO 感知的快速、省内存精确注意力',
  'Mamba: Linear-Time Sequence Modeling with Selective State Spaces': 'Mamba：使用选择性状态空间的线性时间序列建模',
  'Language Models are Few-Shot Learners': '语言模型是少样本学习者',
  'GPT-4 Technical Report': 'GPT-4 技术报告',
}

export function demoTranslate(text, lang = 'zh') {
  const normalized = text.replace(/\s+/g, ' ').trim()
  if (!normalized) return ''
  if (TITLE_TRANSLATIONS[normalized]) return TITLE_TRANSLATIONS[normalized]
  for (const [source, target] of Object.entries(TRANSLATIONS)) {
    if (normalized.includes(source.slice(0, Math.min(52, source.length)))) return target
  }
  if (lang === 'en') {
    return `Online demo translation preview: ${normalized}`
  }
  if (normalized.length <= 80 && /^[\x00-\x7F\s]+$/.test(normalized)) {
    return `演示译文：${normalized.replace(/\bthe\b/gi, '该').replace(/\bof\b/gi, '的').replace(/\band\b/gi, '与')}`
  }
  return `在线演示未连接真实翻译服务。桌面版会把这段文字发送到你选择的翻译引擎，并在这里返回简体中文译文。`
}

export function permissionLabel(permission, t) {
  if (permission === 'read') return t('只读', 'Read only')
  if (permission === 'full') return t('完全权限', 'Full access')
  return t('工作区内修改', 'Workspace write')
}

export function modelLabel(state) {
  const provider = state.providers.find((entry) => entry.id === state.agent.model.providerId)
  return `${provider?.name || 'marvis'} · ${state.agent.model.modelId || state.activeModel}`
}

export function contextLimit(state) {
  const key = `${state.agent.model.providerId}:${state.agent.model.modelId}`
  return state.contextLimits[key] || (state.agent.model.modelId?.includes('hy4') ? 128_000 : 500_000)
}

function activeItem(state) {
  const tab = state.tabs.find((entry) => entry.id === state.activeId)
  return (
    (tab?.key ? state.items.find((item) => item.key === tab.key) : null) ||
    state.items.find((item) => item.key === state.selectedId) ||
    state.items[0]
  )
}

function noteConclusion(item) {
  if (!item?.note) return ''
  const section = item.note.split(/##\s*关键结论/)[1]
  if (!section) return ''
  const line = section
    .split('\n')
    .map((entry) => entry.trim())
    .find((entry) => entry.startsWith('- ') && entry.replace(/^[-\s]+/, '').length > 6)
  return line ? line.replace(/^[-\s]+/, '').replace(/\*\*/g, '').slice(0, 260) : ''
}

function sentence(text, limit = 240) {
  const clean = text.replace(/\s+/g, ' ').trim()
  if (!clean) return ''
  const first = clean.split(/(?<=[.!?。！？])\s*/)[0]
  return first.length > limit ? `${first.slice(0, limit)}…` : first
}

function parseSchedule(prompt) {
  const lower = prompt.toLowerCase()
  const minuteMatch = lower.match(/(\d+)\s*(?:分钟|minutes?|mins?)/)
  const hourMatch = lower.match(/(\d+)\s*(?:小时|hours?|hrs?)/)
  const dayMatch = lower.match(/(\d+)\s*(?:天|days?)/)
  const timeMatch = prompt.match(/(\d{1,2})[:：点](\d{1,2})?/)
  const hour = timeMatch ? Number(timeMatch[1]) : 9
  const minute = timeMatch?.[2] ? Number(timeMatch[2]) : 0
  const weekly = prompt.match(/每周([一二三四五六日天])/)
  const weekdays = { 一: 1, 二: 2, 三: 3, 四: 4, 五: 5, 六: 6, 日: 7, 天: 7 }
  if (minuteMatch) {
    const interval = Math.max(1, Number(minuteMatch[1]))
    return {
      relative: /后|later|in\s+\d+/i.test(prompt) && interval <= 60,
      rule: { unit: 'minute', interval, hour, minute, anchor_at: Date.now() },
      cron: `*/${Math.min(59, interval)} * * * *`,
      text: `每 ${interval} 分钟`,
    }
  }
  if (hourMatch) {
    const interval = Math.max(1, Number(hourMatch[1]))
    return {
      relative: /后|later|in\s+\d+/i.test(prompt),
      rule: { unit: 'hourly', interval, hour, minute, anchor_at: Date.now() },
      cron: `${minute} * * * *`,
      text: interval === 1 ? `每小时 ${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}` : `每 ${interval} 小时`,
    }
  }
  if (dayMatch) {
    const interval = Math.max(1, Number(dayMatch[1]))
    return {
      relative: false,
      rule: { unit: 'daily', interval, hour, minute, anchor_at: Date.now() },
      cron: `${minute} ${hour} * * *`,
      text: interval === 1 ? `每天 ${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}` : `每 ${interval} 天`,
    }
  }
  if (weekly) {
    const day = weekdays[weekly[1]]
    return {
      relative: false,
      rule: { unit: 'weekly', interval: 1, hour, minute, weekdays: [day], anchor_at: Date.now() },
      cron: `${minute} ${hour} * * ${day}`,
      text: `每周${weekly[1]} ${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`,
    }
  }
  if (/每天|每日|daily|every day/i.test(prompt)) {
    return {
      relative: false,
      rule: { unit: 'daily', interval: 1, hour, minute, anchor_at: Date.now() },
      cron: `${minute} ${hour} * * *`,
      text: `每天 ${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`,
    }
  }
  return null
}

function automationTitle(prompt, isEn) {
  const quoted = prompt.match(/[「“"]([^」”"]+)[」”"]/)
  if (quoted) return quoted[1].trim()
  const remind = prompt.match(/(?:提醒我|提醒)([^，。,.!?！？\n]+)/)
  if (remind) return remind[1].trim().slice(0, 28)
  return isEn ? 'Scheduled task' : '定时任务'
}

export function buildAgentPlan(prompt, state, t, isEn) {
  const item = activeItem(state)
  const lower = prompt.toLowerCase()
  const plan = { steps: [], actions: [], final: '', automation: null, conversationTitle: null }

  if (/定时|提醒|每天|每周|每小时|每\s*\d+\s*分钟|schedule|cron|remind/i.test(prompt)) {
    const schedule = parseSchedule(prompt)
    if (schedule) {
      const title = automationTitle(prompt, isEn)
      const recurring = !schedule.relative
      const relativeMinutes = schedule.relative
        ? Number(prompt.match(/(\d+)\s*(?:分钟|minutes?)/i)?.[1] || 5)
        : null
      const automationId = uid('automation')
      const nextRunAt = schedule.relative ? addMinutes(relativeMinutes) : addMinutes(1)
      const automation = {
        id: automationId,
        title,
        prompt: prompt.replace(/^请?用?\s*CronCreate\s*创建(一个|个)?/, '').trim() || prompt,
        cronExpr: schedule.cron,
        scheduleRule: schedule.rule,
        recurring,
        maxRuns: null,
        endAt: null,
        enabled: true,
        lifecycleStatus: 'active',
        nextRunAt,
        lastRunAt: null,
        runCount: 0,
        scheduledRunCount: 0,
        modelSelection: { ...state.agent.model },
        mode: state.agent.permission,
        targetConversationId: state.agent.activeConversationId || uid('chat'),
        running: false,
        createdAt: Date.now(),
        dispatchAttempts: 0,
        runs: [],
      }
      plan.automation = automation
      plan.conversationTitle = title
      plan.actions.push({ type: 'ADD_AUTOMATION', automation })
      plan.steps.push(
        { kind: 'thinking', text: t('先确认当前时间与用户要求的调度语义，再调用 CronCreate 创建本地任务。', 'Resolve the relative schedule against the real clock, then create the local automation with CronCreate.') },
        {
          kind: 'tool',
          name: 'CronCreate',
          args: {
            title,
            cron: schedule.relative ? null : schedule.cron,
            ...(schedule.relative ? { delayMinutes: relativeMinutes } : {}),
            recurring,
            prompt: automation.prompt,
          },
          result: t(`已创建 ${automationId}`, `Created ${automationId}`),
          duration: '0.2s',
        },
      )
      plan.final = t(
        `已创建定时任务「${title}」，${schedule.relative ? `${relativeMinutes} 分钟后执行一次` : schedule.text}。你可以在 Agent → 自动化任务中查看、暂停或立即运行。`,
        `Created “${title}”. It will run ${schedule.relative ? `once in ${relativeMinutes} minutes` : schedule.text}. Open Agent → Scheduled automations to inspect, pause, or run it now.`,
      )
      return plan
    }
  }

  if (/总结|笔记|notes\.md|精读|summari[sz]e|write.*note|read the current/i.test(prompt)) {
    if (!item) {
      plan.final = t('请先打开一篇论文，再让我总结并写入笔记。', 'Open a paper first, then ask me to summarize it and write notes.')
      return plan
    }
    const summary = isEn ? sentence(item.abstract) : noteConclusion(item) || sentence(item.abstract)
    plan.steps.push(
      { kind: 'thinking', text: t('先读取当前条目、PDF 与 notes.md，再按模板结构整理。', 'Read the current item, its PDF and notes.md, then follow the note template.') },
      { kind: 'tool', name: 'read_paper', args: { item: item.key }, result: t(`读取 ${item.demoPages} 页预览`, `Read ${item.demoPages} preview pages`), duration: '0.8s' },
      { kind: 'tool', name: 'note_read', args: { item: item.key, file: 'notes.md' }, result: t(`${item.noteSize} 字符`, `${item.noteSize} chars`), duration: '0.1s' },
      { kind: 'tool', name: 'note_write', args: { item: item.key, file: 'notes.md', mode: 'append' }, result: 'notes.md', duration: '0.2s' },
    )
    plan.actions.push({
      type: 'APPEND_NOTE',
      key: item.key,
      text: t(
        `\n\n## Agent 速读\n\n- **一句话结论**：${summary || item.title}\n- **阅读建议**：先看方法图与主实验表，再回到「关联」小节核对与库内工作的差异。\n`,
        `\n\n## Agent quick read\n\n- **One-sentence takeaway**: ${summary || item.title}\n- **Reading tip**: inspect the method figure and main results table, then compare with the linked notes.\n`,
      ),
    })
    plan.final = t(
      `已读取《${item.title}》并写入 notes.md。\n\n**一句话结论**：${summary || '这篇论文的核心贡献已记录在笔记中。'}`,
      `Read “${item.title}” and appended a structured section to notes.md.\n\n**One-sentence takeaway**: ${summary || 'The core contribution is now recorded in the note.'}`,
    )
    return plan
  }

  if (/元数据|doi|年份|metadata|missing/i.test(prompt)) {
    const missingDoi = state.items.filter((entry) => !entry.doi).length
    const missingYear = state.items.filter((entry) => !entry.year).length
    plan.steps.push(
      { kind: 'thinking', text: t('扫描书库元数据，按缺失字段分组，再用工具核对能够确认的值。', 'Scan the library, group the missing fields, and verify only values that can be confirmed.') },
      { kind: 'tool', name: 'library_scan', args: { fields: ['doi', 'date'] }, result: t(`${state.items.length} 条记录`, `${state.items.length} records`), duration: '0.3s' },
      { kind: 'tool', name: 'metadata_check', args: { online: true }, result: t(`${missingDoi + missingYear} 个缺口`, `${missingDoi + missingYear} gaps`), duration: '1.1s' },
    )
    plan.final = t(
      `扫描完成：书库共 ${state.items.length} 条记录，其中 ${missingDoi} 条缺少 DOI、${missingYear} 条缺少年份。演示环境不会写入虚构元数据；在桌面版中我会逐条联网核对并只写入可验证的值。`,
      `Scan complete: ${state.items.length} records, ${missingDoi} missing a DOI and ${missingYear} missing a year. The demo never invents metadata; the desktop app verifies each value online and writes only confirmed fields.`,
    )
    return plan
  }

  if (/30 篇|经典|classic|search.*papers|找.*论文/i.test(prompt)) {
    plan.steps.push(
      { kind: 'thinking', text: t('先检索领域经典论文，再与现有书库比对，避免重复导入。', 'Search for classic papers and compare with the current library to avoid duplicates.') },
      { kind: 'tool', name: 'search_papers', args: { query: 'large language models classics', limit: 30 }, result: t('30 条候选', '30 candidates'), duration: '2.4s' },
      { kind: 'tool', name: 'library_list', args: {}, result: t(`${state.items.length} 条已有记录`, `${state.items.length} existing records`), duration: '0.2s' },
    )
    plan.final = t(
      `演示书库已经包含 ${state.items.length} 篇真实论文与结构化笔记，覆盖 Transformer、BERT、GPT、LLaMA、RAG、DPO、Mamba 等主线。这里不再重复导入；桌面版会分批检索、导入并补齐元数据，最后核对总数与重复项。`,
      `The demo library already contains ${state.items.length} real papers with structured notes across Transformer, BERT, GPT, LLaMA, RAG, DPO, Mamba and more. The desktop app would search, import in batches, enrich metadata, then verify counts and duplicates.`,
    )
    return plan
  }

  if (/翻译|translate/i.test(prompt)) {
    plan.steps.push(
      { kind: 'thinking', text: t('识别需要翻译的选区与目标语言，再调用当前启用的翻译服务。', 'Identify the selection and target language, then use the configured translation service.') },
      { kind: 'tool', name: 'translate_text', args: { target: 'zh-CN' }, result: t('演示译文', 'Demo translation'), duration: '0.5s' },
    )
    plan.final = t(
      '这是在线演示：划词翻译不会真正发送文本到外部服务。打开「工具 → 划词翻译」可以查看完整的服务选择、目标语言与测试区域；桌面版会把 PDF 选区发送到你选择的 Agent 模型或 Google 翻译。',
      'This is an online demo: selection translation does not send text to an external service. Open Tools → Selection translation to inspect service selection, target languages and a test area. The desktop app sends the PDF selection to your chosen Agent model or Google Translate.',
    )
    return plan
  }

  if (/引用|参考文献|citation/i.test(prompt)) {
    plan.steps.push(
      { kind: 'thinking', text: t('从当前条目出发，准备参考文献与施引文献的快照。', 'Start from the current item and prepare a snapshot of references and citing papers.') },
      { kind: 'tool', name: 'citation_graph', args: { seed: item?.key }, result: t('预置 OpenAlex 快照', 'Bundled OpenAlex snapshot'), duration: '0.9s' },
    )
    plan.actions.push({ type: 'OPEN_PAGE', kind: 'citation' })
    plan.final = t(
      '已打开引用关系图。在线演示使用预置的 OpenAlex 快照，桌面版会实时同步参考文献、施引文献，并支持导出 JSON。',
      'Opened the citation graph. The demo uses a bundled OpenAlex snapshot; the desktop app syncs live references and citing papers and can export JSON.',
    )
    return plan
  }

  if (item) {
    plan.steps.push(
      { kind: 'thinking', text: t('当前上下文里有一篇打开的论文，先读取标题、摘要与标签。', 'There is an open paper in context; read its title, abstract and tags first.') },
      { kind: 'tool', name: 'item_read', args: { item: item.key }, result: item.title, duration: '0.2s' },
    )
    plan.final = t(
      `我当前正在查看《${item.title}》（${item.year || '年份未知'}，${creatorLine(item, 'zh', 3)}）。你可以让我精读并写笔记、补齐元数据、梳理相关工作，或把当前条目加入引用关系图。`,
      `I can see “${item.title}” (${item.year || 'year unknown'}, ${creatorLine(item, 'en', 3)}). Ask me to read it closely, enrich metadata, map related work, or add it to the citation graph.`,
    )
    return plan
  }

  plan.final = t(
    '这是在线演示：Agent 的工具调用与结果均为模拟，不会修改你的本地书库。打开一篇论文后，可以让我总结、补元数据、创建定时任务或梳理相关工作。',
    'This is an online demo: tool calls and results are simulated and will not modify your local library. Open a paper and ask me to summarize it, enrich metadata, create a scheduled task, or map related work.',
  )
  return plan
}

export function makeAutomationFromPrompt(prompt, state, t, isEn) {
  const plan = buildAgentPlan(prompt, state, t, isEn)
  return plan.automation
}
