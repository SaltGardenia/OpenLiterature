import { createContext, useContext, useEffect, useMemo, useReducer, useRef } from 'react'
import {
  STATUS_ORDER,
  activeModel as libraryActiveModel,
  activeProvider as libraryActiveProvider,
  addMinutes,
  buildTagColors,
  computeStats,
  formatStamp,
  library,
  libraryPath,
  makeCitationKey,
  nowStamp,
  tagCounts,
  uid,
} from './data'
import { translateDemo } from './locale-catalog'

const AppContext = createContext(null)

const PROMPTS = [
  {
    id: 'prompt-1',
    title: '01 精读一篇论文',
    text: '读取当前打开的论文，按 templates/模板.md 的结构整理研究背景与动机、相关工作、核心方法、结论、创新点、局限性与未来工作，并写入这篇论文的 notes.md。内容要信息密度高，关键结果保留具体数字。',
  },
  {
    id: 'prompt-2',
    title: '02 补齐元数据与链接',
    text: '检查当前论文缺失的 DOI、发表年份、会议或期刊，并补齐 Paper、Code、Project 链接。只填写可以核实的官方链接，无法确认的字段留空，不要编造。',
  },
  {
    id: 'prompt-3',
    title: '03 梳理相关工作',
    text: '从书库中找出与当前论文最相关的 5 篇文献，说明它们与当前论文的继承或差异关系，并把它们以 [[笔记标题]] 的形式补充到当前笔记的「关联」小节。',
  },
  {
    id: 'prompt-4',
    title: '04 生成组会提纲',
    text: '为当前论文生成一份 10 分钟组会汇报提纲：研究动机、问题定义、方法框架、关键实验、结论与局限，以及对我们的研究启发。每部分不超过三个要点。',
  },
  {
    id: 'prompt-5',
    title: '05 提取复现清单',
    text: '提取复现这篇论文实验所需的全部信息：数据集、基线模型、评价指标、训练设置、关键超参数与算力需求，整理成一份可执行的复现清单。',
  },
  {
    id: 'prompt-6',
    title: '06 审稿人视角挑问题',
    text: '以严格审稿人的视角，列出这篇论文在假设、实验设计、基线公平性和结论泛化性上的五个关键问题，并给出可操作的改进建议。',
  },
]

const DEMO_SKILLS = [
  {
    name: 'paper-reader',
    description: 'Read a paper with section-aware extraction and write structured notes.',
    path: '~/Documents/OpenLiteratureTest/skills/paper-reader/SKILL.md',
  },
  {
    name: 'citation-network',
    description: 'Trace references and citing papers, then summarize the research lineage.',
    path: '~/Documents/OpenLiteratureTest/skills/citation-network/SKILL.md',
  },
  {
    name: 'group-meeting',
    description: 'Build a concise group-meeting outline from a paper and its notes.',
    path: '~/Documents/OpenLiteratureTest/skills/group-meeting/SKILL.md',
  },
]

const DEMO_MCP = [
  {
    id: 'mcp-filesystem',
    name: 'filesystem',
    target: 'npx -y @modelcontextprotocol/server-filesystem ~/Documents/OpenLiteratureTest',
    running: true,
    disabled: false,
    tools: ['read_file', 'write_file', 'list_directory'],
    error: '',
    path: '~/Documents/OpenLiteratureTest/mcp.json',
  },
  {
    id: 'mcp-arxiv',
    name: 'arxiv-search',
    target: 'http://127.0.0.1:8765/mcp',
    running: false,
    disabled: false,
    tools: ['search_papers', 'paper_metadata'],
    error: '连接超时：演示环境未启动该 HTTP server',
    path: '~/Documents/OpenLiteratureTest/mcp.json',
  },
]

const initialTemplate = library.templates[0]

function initialAutomations() {
  const now = Date.now()
  return [
    {
      id: 'automation-demo-1',
      title: '每20分钟检查新论文',
      prompt: '检查 arXiv 上最新的大模型论文，有新论文时写一条笔记。',
      cronExpr: '*/20 * * * *',
      scheduleRule: { unit: 'minute', interval: 20, hour: 9, minute: 0, anchor_at: now - 3_600_000 },
      recurring: true,
      maxRuns: null,
      endAt: null,
      enabled: true,
      lifecycleStatus: 'active',
      nextRunAt: addMinutes(12, now),
      lastRunAt: addMinutes(-8, now),
      runCount: 4,
      scheduledRunCount: 4,
      modelSelection: { providerId: libraryActiveProvider, modelId: libraryActiveModel },
      mode: 'workspace',
      targetConversationId: null,
      running: false,
      createdAt: addMinutes(-240, now),
      dispatchAttempts: 0,
      runs: [
        {
          id: 'run-demo-1',
          trigger: 'schedule',
          scheduledAt: addMinutes(-8, now),
          dispatchStatus: 'dispatched',
          outcome: 'succeeded',
          error: null,
          sessionId: 'automation-7eb9ee42',
          createdAt: addMinutes(-8, now),
        },
        {
          id: 'run-demo-2',
          trigger: 'manual',
          scheduledAt: addMinutes(-30, now),
          dispatchStatus: 'dispatched',
          outcome: 'stopped',
          error: null,
          sessionId: 'automation-6d031df0',
          createdAt: addMinutes(-30, now),
        },
        {
          id: 'run-demo-3',
          trigger: 'schedule',
          scheduledAt: addMinutes(-48, now),
          dispatchStatus: 'dispatched',
          outcome: 'succeeded',
          error: null,
          sessionId: 'automation-13d0accf',
          createdAt: addMinutes(-48, now),
        },
      ],
    },
    {
      id: 'automation-demo-2',
      title: '5分钟后喝水提醒',
      prompt: '请在应用内提示用户「该喝水了，起来活动一下、补充水分」。只需给出这条简短提醒。',
      cronExpr: '58 9 25 12 *',
      scheduleRule: { unit: 'minute', interval: 5, hour: 9, minute: 58, anchor_at: now - 86_400_000 },
      recurring: false,
      maxRuns: null,
      endAt: null,
      enabled: false,
      lifecycleStatus: 'completed',
      nextRunAt: null,
      lastRunAt: addMinutes(-1440, now),
      runCount: 1,
      scheduledRunCount: 1,
      modelSelection: { providerId: libraryActiveProvider, modelId: libraryActiveModel },
      mode: 'workspace',
      targetConversationId: 'chat-automation-reminder',
      running: false,
      createdAt: addMinutes(-1440, now),
      dispatchAttempts: 0,
      runs: [
        {
          id: 'run-demo-4',
          trigger: 'schedule',
          scheduledAt: addMinutes(-1440, now),
          dispatchStatus: 'dispatched',
          outcome: 'succeeded',
          error: null,
          sessionId: 'automation-13d0accf',
          createdAt: addMinutes(-1440, now),
        },
      ],
    },
    {
      id: 'automation-demo-3',
      title: '每周五汇总本周新论文',
      prompt: '汇总本周新加入书库的论文，按主题分组，列出每篇的一句话结论与阅读建议。',
      cronExpr: '0 18 * * 5',
      scheduleRule: { unit: 'weekly', interval: 1, hour: 18, minute: 0, anchor_at: now - 6 * 86_400_000, weekdays: [5] },
      recurring: true,
      maxRuns: null,
      endAt: null,
      enabled: false,
      lifecycleStatus: 'paused',
      nextRunAt: addMinutes(3 * 1440, now),
      lastRunAt: addMinutes(-4 * 1440, now),
      runCount: 2,
      scheduledRunCount: 2,
      modelSelection: { providerId: libraryActiveProvider, modelId: libraryActiveModel },
      mode: 'workspace',
      targetConversationId: null,
      running: false,
      createdAt: addMinutes(-10 * 1440, now),
      dispatchAttempts: 0,
      runs: [
        {
          id: 'run-demo-5',
          trigger: 'schedule',
          scheduledAt: addMinutes(-4 * 1440, now),
          dispatchStatus: 'dispatched',
          outcome: 'succeeded',
          error: null,
          sessionId: 'automation-2f9a7bd1',
          createdAt: addMinutes(-4 * 1440, now),
        },
        {
          id: 'run-demo-6',
          trigger: 'schedule',
          scheduledAt: addMinutes(-11 * 1440, now),
          dispatchStatus: 'dispatched',
          outcome: 'failed',
          error: '模型供应商暂时不可用',
          sessionId: 'automation-4c7e8a12',
          createdAt: addMinutes(-11 * 1440, now),
        },
      ],
    },
  ]
}

function initialTrash() {
  const now = Date.now()
  return [
    {
      id: 'trash-demo-1',
      type: 'file',
      name: '旧版综述.md',
      path: 'items/dao-2022-flashattention.../旧版综述.md',
      itemKey: 'dao-2022-flashattention-fast-and-memory-efficient-exact-attentio',
      size: 8124,
      deletedAt: now - 2 * 86_400_000,
      expiresAt: now + 5 * 86_400_000,
    },
    {
      id: 'trash-demo-2',
      type: 'folder',
      name: '已淘汰的调研材料',
      path: 'items/已淘汰的调研材料',
      itemKey: null,
      size: 148_000,
      deletedAt: now - 6 * 86_400_000,
      expiresAt: now + 20 * 3_600_000,
    },
  ]
}

function initialState() {
  const items = library.items.map((item) => ({
    ...item,
    tags: [...item.tags],
    creators: [...item.creators],
    links: [...item.links],
    backlinks: [...item.backlinks],
    files: item.files.map((file) => ({ ...file })),
    annotations: [],
  }))
  const providers = library.providers.map((provider) => ({
    ...provider,
    models: [...provider.models],
    apiKeySaved: true,
  }))
  return {
    items,
    tabs: [{ id: 'tab-overview', kind: 'overview' }],
    activeId: 'tab-overview',
    selectedId: items[0]?.key || null,
    sidebarOpen: true,
    agentOpen: true,
    sidebarWidth: 248,
    agentWidth: 404,
    query: '',
    tagFilter: '',
    statusFilter: 'all',
    sort: 'added',
    columns: ['title', 'creators', 'itemType', 'year', 'tags'],
    searchOpen: false,
    commandOpen: false,
    quickOpenOpen: false,
    topMenu: null,
    language: 'zh',
    theme: 'light',
    notice: '',
    noticeKind: 'info',
    prompts: PROMPTS,
    templates: library.templates.map((template) => ({
      ...template,
      id: `template-${template.name}`,
      content: template.content,
    })),
    defaultTemplate: initialTemplate?.name || '',
    providers,
    activeProvider: libraryActiveProvider || providers[0]?.id,
    activeModel: libraryActiveModel || providers[0]?.models[0],
    contextLimits: {},
    skillsPaths: ['~/Documents/OpenLiteratureTest/skills'],
    skills: DEMO_SKILLS,
    mcpPaths: ['~/Documents/OpenLiteratureTest/mcp.json'],
    mcpServers: DEMO_MCP,
    settings: {
      section: 'general',
      font: library.ui?.font_family || 'IBM Plex Sans',
      fontSize: library.ui?.font_size || 15,
      lineHeight: library.ui?.line_height || 1.7,
      libraryPath,
      proxy: '',
      proxySaved: '',
      proxyEnabled: false,
      proxyPages: true,
      proxyAgent: false,
      proxyUpdates: true,
      syncChannel: 'git',
      syncRepository: library.sync?.repository || '',
      syncInterval: library.sync?.interval_minutes || 15,
      syncAuto: Boolean(library.sync?.enabled),
      syncStatus: '',
      syncError: '',
      secretsSaved: { git: false, webdav: false, s3: false },
      updateStatus: 'idle',
      shortcuts: {},
      notice: '',
      noticeKind: 'info',
    },
    translations: {
      selection: {
        service: 'none',
        target: 'zh-CN',
        autoTranslate: false,
        showOriginal: true,
        prompt: '',
        model: null,
        history: [],
        result: null,
        status: 'idle',
        testInput: '',
      },
      full: {
        service: 'none',
        target: 'zh-CN',
        layout: 'side',
        files: 'both',
        skipReferences: true,
        openWhenDone: false,
        prompt: '',
        glossary: '',
        model: null,
        status: 'idle',
        progress: 0,
        phase: '',
        result: null,
      },
    },
    automations: initialAutomations(),
    trash: initialTrash(),
    agent: {
      messages: [],
      conversations: [],
      activeConversationId: null,
      input: '',
      running: false,
      step: 0,
      status: 'idle',
      model: { providerId: libraryActiveProvider, modelId: libraryActiveModel },
      permission: 'workspace',
      historyOpen: false,
      references: [],
      contextTokens: 0,
      autoTitle: null,
    },
    graph: {
      settingsOpen: false,
      arrows: false,
      textOpacity: 1,
      nodeScale: 1,
      linkWidth: 1,
      center: 0.52,
      repel: 10,
      attract: 1,
      distance: 250,
    },
    citation: {
      synced: false,
      syncing: false,
      progress: 0,
      message: '',
      seed: null,
      scope: 'current',
      layout: 'vertical',
      colorBy: 'year',
      external: 12,
      selectedId: null,
      search: '',
      onlyLibrary: false,
      tab: 'refs',
    },
    bib: {
      formula: 'auth.lower + shorttitle(3, 3) + year',
      biblatex: false,
      lowercase: true,
      escape: true,
      abstract: false,
      notes: false,
      file: false,
      keywords: true,
      filename: 'library.bib',
      autoUpdate: false,
      scope: 'all',
      search: '',
      keys: Object.fromEntries(items.map((item) => [item.key, makeCitationKey(item)])),
    },
    ui: {
      noteMode: 'read',
      pdf: {},
      tmplEdit: {},
    },
    confirmDelete: null,
  }
}

function tabFor(kind, payload = {}) {
  if (kind === 'item') return { id: `tab-item-${payload.key}`, kind, key: payload.key }
  if (kind === 'note') return { id: `tab-note-${payload.key}-${payload.file || 'notes.md'}`, kind, key: payload.key, file: payload.file || 'notes.md', template: payload.template }
  if (kind === 'pdf') return { id: `tab-pdf-${payload.key}`, kind, key: payload.key }
  if (kind === 'reading') return { id: `tab-reading-${payload.key}`, kind, key: payload.key }
  if (kind === 'template') return { id: `tab-template-${payload.name}`, kind, name: payload.name }
  if (kind === 'image') return { id: `tab-image-${payload.key}-${payload.file}`, kind, key: payload.key, file: payload.file }
  if (kind === 'web') return { id: `tab-web-${payload.site}`, kind, site: payload.site }
  if (kind === 'start') return { id: 'tab-start', kind }
  return { id: `tab-${kind}`, kind }
}

function openTab(state, kind, payload = {}) {
  const tab = tabFor(kind, payload)
  const exists = state.tabs.find((entry) => entry.id === tab.id)
  if (exists) {
    return { ...state, activeId: exists.id, selectedId: payload.key || state.selectedId, topMenu: null }
  }
  return {
    ...state,
    tabs: [...state.tabs, tab],
    activeId: tab.id,
    selectedId: payload.key || state.selectedId,
    topMenu: null,
  }
}

function closeTab(state, id) {
  const index = state.tabs.findIndex((tab) => tab.id === id)
  const tabs = state.tabs.filter((tab) => tab.id !== id)
  let activeId = state.activeId
  if (state.activeId === id) {
    activeId = tabs[Math.max(0, Math.min(index - 1, tabs.length - 1))]?.id || null
  }
  return { ...state, tabs, activeId }
}

function updateItem(items, key, patch) {
  return items.map((item) => (item.key === key ? { ...item, ...patch } : item))
}

function touchItem(items, key) {
  return updateItem(items, key, { modified: nowStamp() })
}

function withNotice(state, notice, noticeKind = 'info') {
  return { ...state, notice, noticeKind }
}

function addAgentMessage(state, message) {
  return {
    ...state,
    agent: {
      ...state.agent,
      messages: [...state.agent.messages, { id: uid('msg'), createdAt: Date.now(), ...message }],
    },
  }
}

function updateAgentMessage(state, id, patch) {
  return {
    ...state,
    agent: {
      ...state.agent,
      messages: state.agent.messages.map((message) =>
        message.id === id
          ? { ...message, ...(typeof patch === 'function' ? patch(message) : patch) }
          : message,
      ),
    },
  }
}

function reducer(state, action) {
  switch (action.type) {
    case 'OPEN_PAGE':
      return openTab(state, action.kind, action.payload)
    case 'OPEN_ITEM':
      return openTab(state, 'item', { key: action.key })
    case 'OPEN_NOTE':
      return openTab(state, 'note', { key: action.key, file: action.file })
    case 'OPEN_PDF':
      return openTab(state, 'pdf', { key: action.key })
    case 'OPEN_READING':
      return openTab(state, 'reading', { key: action.key })
    case 'OPEN_TEMPLATE':
      return openTab(state, 'template', { name: action.name })
    case 'OPEN_IMAGE':
      return openTab(state, 'image', { key: action.key, file: action.file })
    case 'OPEN_WEB':
      return openTab(state, 'web', { site: action.site })
    case 'ACTIVATE_TAB': {
      const tab = state.tabs.find((entry) => entry.id === action.id)
      return {
        ...state,
        activeId: action.id,
        selectedId: tab?.key || state.selectedId,
        topMenu: null,
      }
    }
    case 'CLOSE_TAB':
      return closeTab(state, action.id)
    case 'CLOSE_OTHER_TABS':
      return {
        ...state,
        tabs: state.tabs.filter((tab) => tab.id === action.id || tab.kind === 'start'),
        activeId: action.id,
      }
    case 'SELECT_ITEM':
      return { ...state, selectedId: action.key }
    case 'SET_QUERY':
      return { ...state, query: action.value, searchOpen: action.open ?? state.searchOpen }
    case 'SET_TAG_FILTER':
      return { ...state, tagFilter: action.value }
    case 'SET_STATUS_FILTER':
      return { ...state, statusFilter: action.value }
    case 'SET_SORT':
      return { ...state, sort: action.value }
    case 'SET_COLUMNS':
      return { ...state, columns: action.value }
    case 'SET_SEARCH_OPEN':
      return { ...state, searchOpen: action.value }
    case 'SET_COMMAND_OPEN':
      return { ...state, commandOpen: action.value }
    case 'SET_QUICK_OPEN':
      return { ...state, quickOpenOpen: action.value }
    case 'SET_TOP_MENU':
      return { ...state, topMenu: action.value }
    case 'SET_SIDEBAR':
      return { ...state, sidebarOpen: action.value }
    case 'SET_AGENT_OPEN':
      return { ...state, agentOpen: action.value }
    case 'SET_SIDEBAR_WIDTH':
      return { ...state, sidebarWidth: action.value }
    case 'SET_AGENT_WIDTH':
      return { ...state, agentWidth: action.value }
    case 'SET_LANGUAGE':
      return { ...state, language: action.value }
    case 'SET_THEME':
      return { ...state, theme: action.value }
    case 'NOTICE':
      return withNotice(state, action.text, action.kind || 'info')
    case 'CLEAR_NOTICE':
      return { ...state, notice: '' }
    case 'UPDATE_NOTE': {
      const note = action.note
      return {
        ...state,
        items: state.items.map((item) =>
          item.key === action.key
            ? { ...item, note, noteSize: note.length, modified: nowStamp() }
            : item,
        ),
      }
    }
    case 'UPDATE_ITEM':
      return { ...state, items: updateItem(state.items, action.key, action.patch) }
    case 'ADD_ITEM':
      return { ...state, items: [...state.items, action.item] }
    case 'SET_CONFIRM_DELETE':
      return { ...state, confirmDelete: action.value }
    case 'SET_STATUS':
      return { ...state, items: updateItemsStatus(state.items, action.keys, action.value) }
    case 'ADD_TAG': {
      const items = state.items.map((item) =>
        action.keys.includes(item.key) && !item.tags.includes(action.tag)
          ? { ...item, tags: [...item.tags, action.tag], modified: nowStamp() }
          : item,
      )
      return { ...state, items }
    }
    case 'REMOVE_TAG': {
      const items = state.items.map((item) =>
        action.keys.includes(item.key)
          ? { ...item, tags: item.tags.filter((tag) => tag !== action.tag), modified: nowStamp() }
          : item,
      )
      return { ...state, items }
    }
    case 'TOGGLE_ITEM_FILE': {
      const items = state.items.map((item) => {
        if (item.key !== action.key) return item
        return {
          ...item,
          files: item.files.some((file) => file.name === action.file)
            ? item.files.filter((file) => file.name !== action.file)
            : [...item.files, { name: action.file, kind: 'markdown', size: 0, preview: '', content: '' }],
        }
      })
      return { ...state, items }
    }
    case 'SET_ANNOTATIONS': {
      const items = state.items.map((item) =>
        item.key === action.key ? { ...item, annotations: action.annotations } : item,
      )
      return { ...state, items }
    }
    case 'ADD_TRASH': {
      const entry = {
        id: uid('trash'),
        deletedAt: Date.now(),
        expiresAt: Date.now() + 7 * 86_400_000,
        ...action.entry,
      }
      let tabs = state.tabs
      let items = state.items
      if (entry.type === 'item' && entry.item) {
        items = state.items.filter((item) => item.key !== entry.item.key)
        tabs = state.tabs.filter((tab) => tab.key !== entry.item.key)
      }
      if (entry.type === 'file' && entry.itemKey) {
        items = state.items.map((item) =>
          item.key === entry.itemKey
            ? { ...item, files: item.files.filter((file) => file.name !== entry.name) }
            : item,
        )
        tabs = state.tabs.filter((tab) => !(tab.key === entry.itemKey && tab.file === entry.name))
      }
      const activeId = tabs.some((tab) => tab.id === state.activeId)
        ? state.activeId
        : tabs[tabs.length - 1]?.id || null
      return withNotice(
        { ...state, trash: [entry, ...state.trash], items, tabs, activeId },
        `已移入回收站「${entry.name}」`,
        'success',
      )
    }
    case 'RESTORE_TRASH': {
      const entry = state.trash.find((item) => item.id === action.id)
      if (!entry) return state
      let items = state.items
      if (entry.type === 'item' && entry.item) {
        items = [...state.items, entry.item]
      }
      if (entry.type === 'file' && entry.itemKey) {
        items = state.items.map((item) =>
          item.key === entry.itemKey
            ? { ...item, files: [...item.files, { name: entry.name, kind: entry.kind || 'markdown', size: entry.size, preview: entry.preview || '' }] }
            : item,
        )
      }
      return withNotice(
        { ...state, items, trash: state.trash.filter((item) => item.id !== action.id) },
        `已从回收站恢复「${entry.name}」`,
        'success',
      )
    }
    case 'DELETE_TRASH':
      return withNotice(
        { ...state, trash: state.trash.filter((item) => item.id !== action.id) },
        '已永久删除',
        'success',
      )
    case 'EMPTY_TRASH':
      return withNotice({ ...state, trash: [] }, `已永久删除回收站中的 ${state.trash.length} 项`, 'success')
    case 'ADD_PROMPT':
      return { ...state, prompts: [{ id: uid('prompt'), title: action.title, text: action.text }, ...state.prompts] }
    case 'UPDATE_PROMPT':
      return {
        ...state,
        prompts: state.prompts.map((prompt) => (prompt.id === action.id ? { ...prompt, ...action.patch } : prompt)),
      }
    case 'DELETE_PROMPT':
      return { ...state, prompts: state.prompts.filter((prompt) => prompt.id !== action.id) }
    case 'ADD_TEMPLATE': {
      const name = action.name
      const content = action.content || '### 论文题目\n\n### 研究背景与动机\n\n### 核心方法\n\n### 结论\n'
      return {
        ...state,
        templates: [
          ...state.templates,
          { id: `template-${name}`, name, path: `templates/${name}`, content, default: false },
        ],
      }
    }
    case 'UPDATE_TEMPLATE':
      return {
        ...state,
        templates: state.templates.map((template) =>
          template.name === action.name ? { ...template, ...action.patch } : template,
        ),
      }
    case 'RENAME_TEMPLATE': {
      const oldName = action.oldName
      return {
        ...state,
        templates: state.templates.map((template) =>
          template.name === oldName ? { ...template, name: action.name, path: `templates/${action.name}` } : template,
        ),
        defaultTemplate: state.defaultTemplate === oldName ? action.name : state.defaultTemplate,
      }
    }
    case 'SET_DEFAULT_TEMPLATE':
      return { ...state, defaultTemplate: action.name }
    case 'ADD_PROVIDER':
      return {
        ...state,
        providers: [...state.providers, action.provider],
        activeProvider: state.activeProvider || action.provider.id,
        activeModel: state.activeModel || action.provider.models[0],
      }
    case 'UPDATE_PROVIDER':
      return {
        ...state,
        providers: state.providers.map((provider) =>
          provider.id === action.id ? { ...provider, ...action.patch } : provider,
        ),
      }
    case 'DELETE_PROVIDER': {
      const providers = state.providers.filter((provider) => provider.id !== action.id)
      const fallbackProvider = providers[0]
      return {
        ...state,
        providers,
        activeProvider: state.activeProvider === action.id ? fallbackProvider?.id || '' : state.activeProvider,
        activeModel:
          state.activeProvider === action.id ? fallbackProvider?.models[0] || '' : state.activeModel,
      }
    }
    case 'SET_MODEL':
      return { ...state, activeProvider: action.providerId, activeModel: action.modelId }
    case 'SET_CONTEXT_LIMIT':
      return { ...state, contextLimits: { ...state.contextLimits, [action.key]: action.value } }
    case 'SET_SKILLS_PATHS':
      return { ...state, skillsPaths: action.paths }
    case 'ADD_SKILL_PATH':
      return {
        ...state,
        skillsPaths: state.skillsPaths.includes(action.path) ? state.skillsPaths : [...state.skillsPaths, action.path],
        skills: action.skills || state.skills,
      }
    case 'REMOVE_SKILL_PATH':
      return { ...state, skillsPaths: state.skillsPaths.filter((path) => path !== action.path) }
    case 'SET_MCP':
      return { ...state, mcpPaths: action.paths ?? state.mcpPaths, mcpServers: action.servers ?? state.mcpServers }
    case 'ADD_MCP_PATH':
      return {
        ...state,
        mcpPaths: state.mcpPaths.includes(action.path) ? state.mcpPaths : [...state.mcpPaths, action.path],
        mcpServers: action.servers,
      }
    case 'REMOVE_MCP_PATH':
      return {
        ...state,
        mcpPaths: state.mcpPaths.filter((path) => path !== action.path),
        mcpServers: state.mcpServers.filter((server) => server.path !== action.path),
      }
    case 'SET_SETTINGS':
      return { ...state, settings: { ...state.settings, ...action.patch } }
    case 'SET_SETTINGS_SECTION':
      return { ...state, settings: { ...state.settings, section: action.section } }
    case 'SET_TRANSLATION':
      return {
        ...state,
        translations: {
          ...state.translations,
          [action.mode]: { ...state.translations[action.mode], ...action.patch },
        },
      }
    case 'ADD_AUTOMATION':
      return { ...state, automations: [action.automation, ...state.automations] }
    case 'UPDATE_AUTOMATION':
      return {
        ...state,
        automations: state.automations.map((automation) =>
          automation.id === action.id ? { ...automation, ...action.patch } : automation,
        ),
      }
    case 'DELETE_AUTOMATION':
      return { ...state, automations: state.automations.filter((automation) => automation.id !== action.id) }
    case 'TOGGLE_AUTOMATION':
      return {
        ...state,
        automations: state.automations.map((automation) =>
          automation.id === action.id
            ? {
                ...automation,
                enabled: !automation.enabled,
                lifecycleStatus: !automation.enabled ? 'active' : 'paused',
              }
            : automation,
        ),
      }
    case 'START_AUTOMATION_RUN': {
      const automation = state.automations.find((entry) => entry.id === action.id)
      if (!automation) return state
      const run = {
        id: uid('run'),
        trigger: action.trigger || 'manual',
        scheduledAt: action.scheduledAt || Date.now(),
        dispatchStatus: 'dispatched',
        outcome: null,
        error: null,
        sessionId: `automation-${Math.random().toString(16).slice(2, 10)}`,
        createdAt: Date.now(),
      }
      return {
        ...state,
        automations: state.automations.map((entry) =>
          entry.id === action.id
            ? {
                ...entry,
                running: true,
                runCount: entry.runCount + (action.trigger === 'schedule' ? 1 : 1),
                lastRunAt: Date.now(),
                runs: [run, ...entry.runs],
              }
            : entry,
        ),
      }
    }
    case 'FINISH_AUTOMATION_RUN':
      return {
        ...state,
        automations: state.automations.map((automation) =>
          automation.id === action.id
            ? {
                ...automation,
                running: false,
                runs: automation.runs.map((run) =>
                  run.id === action.runId
                    ? { ...run, outcome: action.outcome, error: action.error || null }
                    : run,
                ),
              }
            : automation,
        ),
      }
    case 'SET_GRAPH':
      return { ...state, graph: { ...state.graph, ...action.patch } }
    case 'SET_CITATION':
      return { ...state, citation: { ...state.citation, ...action.patch } }
    case 'SET_BIB':
      return { ...state, bib: { ...state.bib, ...action.patch } }
    case 'SET_UI':
      return { ...state, ui: { ...state.ui, ...action.patch } }
    case 'AGENT_INPUT':
      return { ...state, agent: { ...state.agent, input: action.value } }
    case 'AGENT_ADD':
      return addAgentMessage(state, action.message)
    case 'AGENT_UPDATE':
      return updateAgentMessage(state, action.id, action.patch)
    case 'AGENT_SET':
      return { ...state, agent: { ...state.agent, ...action.patch } }
    case 'AGENT_START':
      return {
        ...state,
        agent: {
          ...state.agent,
          running: true,
          status: 'thinking',
          step: 0,
          error: null,
          activeConversationId: state.agent.activeConversationId || uid('chat'),
        },
      }
    case 'AGENT_FINISH':
      return {
        ...state,
        agent: {
          ...state.agent,
          running: false,
          status: 'done',
          input: '',
          conversations: state.agent.messages.length
            ? [
                {
                  id: state.agent.activeConversationId || uid('chat'),
                  title: state.agent.autoTitle || state.agent.messages[0]?.text?.slice(0, 40) || 'New conversation',
                  messages: state.agent.messages,
                  updatedAt: Date.now(),
                },
                ...state.agent.conversations.filter(
                  (conversation) => conversation.id !== state.agent.activeConversationId,
                ),
              ]
            : state.agent.conversations,
        },
      }
    case 'AGENT_NEW':
      return {
        ...state,
        agent: {
          ...state.agent,
          messages: [],
          input: '',
          activeConversationId: null,
          autoTitle: null,
          running: false,
          status: 'idle',
          permission: 'workspace',
          references: [],
        },
      }
    case 'AGENT_LOAD_CONVERSATION': {
      const conversation = state.agent.conversations.find((entry) => entry.id === action.id)
      if (!conversation) return state
      return {
        ...state,
        agent: {
          ...state.agent,
          messages: conversation.messages,
          activeConversationId: conversation.id,
          historyOpen: false,
          references: [],
        },
      }
    }
    case 'AGENT_PERMISSION':
      return { ...state, agent: { ...state.agent, permission: action.value } }
    case 'AGENT_MODEL':
      return { ...state, agent: { ...state.agent, model: action.value } }
    case 'AGENT_TOGGLE_HISTORY':
      return { ...state, agent: { ...state.agent, historyOpen: !state.agent.historyOpen } }
    case 'AGENT_SET_REFERENCES':
      return { ...state, agent: { ...state.agent, references: action.references } }
    default:
      return state
  }
}

function updateItemsStatus(items, keys, value) {
  return items.map((item) =>
    keys.includes(item.key) ? { ...item, status: value, modified: nowStamp() } : item,
  )
}

export function DemoProvider({ children }) {
  const [state, dispatch] = useReducer(reducer, undefined, initialState)
  const timers = useRef(new Set())
  const noticeTimer = useRef(null)

  useEffect(() => {
    if (!state.notice) return
    clearTimeout(noticeTimer.current)
    noticeTimer.current = setTimeout(() => dispatch({ type: 'CLEAR_NOTICE' }), 3600)
    return () => clearTimeout(noticeTimer.current)
  }, [state.notice])

  useEffect(
    () => () => {
      for (const timer of timers.current) clearTimeout(timer)
    },
    [],
  )

  const tagColors = useMemo(() => buildTagColors(state.items), [state.items])
  const stats = useMemo(() => computeStats(state.items), [state.items])
  const tags = useMemo(() => tagCounts(state.items), [state.items])
  const itemMap = useMemo(() => new Map(state.items.map((item) => [item.key, item])), [state.items])

  const value = useMemo(
    () => ({
      state,
      dispatch,
      itemMap,
      tagColors,
      stats,
      tags,
      libraryPath,
      t: (zh, en) => translateDemo(state.language, zh, en),
      status: (key) => STATUS_ORDER.includes(key),
      scheduleNow: () => nowStamp(),
      addTimer: (callback, delay) => {
        const timer = setTimeout(() => {
          timers.current.delete(timer)
          callback()
        }, delay)
        timers.current.add(timer)
        return timer
      },
      clearTimers: () => {
        for (const timer of timers.current) clearTimeout(timer)
        timers.current.clear()
      },
      formatStamp,
    }),
    [state, itemMap, tagColors, stats, tags],
  )

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>
}

export function useDemo() {
  return useContext(AppContext)
}

export { tabFor }
