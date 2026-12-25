export const PAGE_META = {
  home: { zh: '主页', en: 'Home', icon: 'library' },
  start: { zh: '开始', en: 'Start', icon: 'book-open' },
  overview: { zh: '总览', en: 'Overview', icon: 'table' },
  graph: { zh: '双链关系图', en: 'Backlink graph', icon: 'network' },
  stats: { zh: '文献库统计视图', en: 'Library statistics', icon: 'columns' },
  citation: { zh: '引用关系图', en: 'Citation graph', icon: 'network' },
  bib: { zh: '导出 BibTeX', en: 'Export BibTeX', icon: 'download' },
  translate: { zh: '划词翻译', en: 'Selection translation', icon: 'globe' },
  fullTranslate: { zh: '全篇翻译', en: 'Whole-document translation', icon: 'book-open' },
  automations: { zh: '自动化任务', en: 'Scheduled automations', icon: 'clock' },
  templates: { zh: '模板', en: 'Templates', icon: 'file-text' },
  prompts: { zh: '提示词', en: 'Prompts', icon: 'sparkles' },
  models: { zh: '模型', en: 'Models', icon: 'sparkles' },
  skills: { zh: '技能', en: 'Skills', icon: 'book-open' },
  mcp: { zh: 'MCP', en: 'MCP', icon: 'network' },
  settings: { zh: '设置', en: 'Settings', icon: 'settings' },
  trash: { zh: '回收站', en: 'Trash', icon: 'trash' },
  item: { zh: '条目', en: 'Item', icon: 'book-open' },
  note: { zh: '笔记', en: 'Notes', icon: 'file-text' },
  pdf: { zh: 'PDF', en: 'PDF', icon: 'file-text' },
  reading: { zh: '阅读模式', en: 'Reading mode', icon: 'columns' },
  template: { zh: '模板', en: 'Template', icon: 'file-text' },
  image: { zh: '图片', en: 'Image', icon: 'file' },
  web: { zh: '网页', en: 'Web page', icon: 'globe' },
}

export const TOP_MENUS = [
  {
    id: 'view',
    zh: '视图',
    en: 'View',
    actions: [
      { kind: 'stats', zh: '文献库统计视图', en: 'Library statistics' },
      { kind: 'graph', zh: '双链关系图', en: 'Backlink graph' },
      { kind: 'citation', zh: '引用关系图', en: 'Citation graph' },
    ],
  },
  {
    id: 'tools',
    zh: '工具',
    en: 'Tools',
    actions: [
      { kind: 'templates', zh: '模板', en: 'Templates' },
      { kind: 'web:ccfddl', zh: 'CCFDDL', en: 'CCFDDL' },
      { kind: 'bib', zh: '导出 BibTeX', en: 'Export BibTeX' },
      { kind: 'translate', zh: '划词翻译', en: 'Selection translation' },
      { kind: 'fullTranslate', zh: '全篇翻译', en: 'Whole-document translation' },
    ],
  },
  {
    id: 'agent',
    zh: 'Agent',
    en: 'Agent',
    actions: [
      { kind: 'automations', zh: '自动化任务', en: 'Scheduled automations' },
      { kind: 'prompts', zh: '提示词', en: 'Prompts' },
      { kind: 'skills', zh: '技能', en: 'Skills' },
      { kind: 'mcp', zh: 'MCP', en: 'MCP' },
      { kind: 'models', zh: '模型', en: 'Models' },
    ],
  },
  {
    id: 'online',
    zh: '在线文献库',
    en: 'Online libraries',
    actions: [
      { kind: 'web:coolpaper', zh: 'CoolPaper', en: 'CoolPaper' },
      { kind: 'web:huggingface', zh: 'Hugging Face daily papers', en: 'Hugging Face daily papers' },
      { kind: 'web:paperswithcode', zh: 'paper with code', en: 'paper with code' },
    ],
  },
]

export const WEB_SITES = {
  ccfddl: {
    title: 'ccfddl',
    display: 'CCFDDL',
    icon: 'globe',
    url: 'https://ccfddl.com/',
    color: '#2f6fdd',
  },
  coolpaper: {
    title: 'coolpaper',
    display: 'CoolPaper',
    icon: 'newspaper',
    url: 'https://papers.cool/',
    color: '#35894a',
  },
  huggingface: {
    title: 'Hugging Face daily papers',
    display: 'Hugging Face',
    icon: 'smile',
    url: 'https://huggingface.co/papers',
    color: '#c44545',
  },
  paperswithcode: {
    title: 'paper with code',
    display: 'paper with code',
    icon: 'code',
    url: 'https://paperswithcode.com/',
    color: '#7c4dbb',
  },
}

export const SETTINGS_SECTIONS = [
  { id: 'general', zh: '通用', en: 'General', icon: 'settings' },
  { id: 'shortcuts', zh: '快捷键', en: 'Shortcuts', icon: 'command' },
  { id: 'appearance', zh: '外观', en: 'Appearance', icon: 'sun' },
  { id: 'library', zh: '书库', en: 'Library', icon: 'library' },
  { id: 'sync', zh: '同步', en: 'Sync', icon: 'refresh' },
  { id: 'network', zh: '网络', en: 'Network', icon: 'globe' },
  { id: 'about', zh: '关于', en: 'About', icon: 'info' },
]

export const SHORTCUT_ACTIONS = [
  { id: 'focus-search', zh: '聚焦搜索', en: 'Focus search', keys: 'Ctrl F' },
  { id: 'quick-open', zh: '快速打开文献', en: 'Quick open', keys: 'Ctrl P' },
  { id: 'command-palette', zh: '命令面板', en: 'Command palette', keys: 'Ctrl Shift P' },
  { id: 'toggle-sidebar', zh: '显示/隐藏侧边栏', en: 'Toggle sidebar', keys: 'Ctrl B' },
  { id: 'toggle-details', zh: '显示/隐藏 Agent 侧栏', en: 'Toggle Agent sidebar', keys: 'Ctrl Alt B' },
  { id: 'close-tab', zh: '关闭当前标签', en: 'Close tab', keys: 'Ctrl W' },
  { id: 'new-tab', zh: '新建标签页', en: 'Home tab', keys: 'Ctrl T' },
  { id: 'copy-citation', zh: '复制引用', en: 'Copy citation', keys: 'Ctrl Shift C' },
  { id: 'toggle-theme', zh: '切换主题', en: 'Toggle theme', keys: 'Ctrl Shift T' },
  { id: 'toggle-language', zh: '切换语言', en: 'Toggle language', keys: 'Ctrl Shift L' },
  { id: 'open-settings', zh: '打开设置', en: 'Open settings', keys: 'Ctrl ,' },
]
