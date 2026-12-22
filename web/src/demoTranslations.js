export const TAG_EN = {
  基础架构: 'Architecture',
  多模态: 'Multimodal',
  对齐: 'Alignment',
  推理: 'Reasoning',
  智能体: 'Agents',
  检索增强: 'RAG',
  生成模型: 'Generation',
  缩放定律: 'Scaling Laws',
  预训练: 'Pretraining',
  高效微调: 'Fine-Tuning',
  高效推理: 'Inference',
}

export const TYPE_EN = {
  期刊论文: 'Journal',
  会议论文: 'Conference',
  预印本: 'Preprint',
}

const PROMPTS_EN = {
  '01 精读一篇论文': {
    title: '01 Read a paper closely',
    text: 'Read the currently open paper. Follow the structure in templates/模板.md to organize its background and motivation, related work, core method, conclusions, novelty, limitations, and future work, then write the result to this paper’s notes.md. Keep it information-dense and include concrete numbers for key results.',
  },
  '02 补齐元数据与链接': {
    title: '02 Fill in metadata and links',
    text: 'Check the current paper for a missing DOI, publication year, conference, or journal, and add its Paper, Code, and Project links. Only enter verifiable official URLs; leave fields you cannot confirm blank instead of making them up.',
  },
  '03 梳理相关工作': {
    title: '03 Map related work',
    text: 'Find the 5 most relevant papers in the library, explain how their methods build on or differ from the current paper, and add them with [[note title]] wikilinks to the Related Work section of the current note.',
  },
  '04 生成组会提纲': {
    title: '04 Draft a group-meeting outline',
    text: 'Create a 10-minute group-meeting outline for the current paper: motivation, problem definition, method framework, key experiments, conclusions and limitations, and implications for our research. Keep each section to three points or fewer.',
  },
  '05 提取复现清单': {
    title: '05 Extract a reproduction checklist',
    text: 'Extract everything needed to reproduce the experiments: datasets, baseline models, evaluation metrics, training setup, key hyperparameters, and compute requirements. Turn it into an actionable reproduction checklist.',
  },
  '06 审稿人视角挑问题': {
    title: '06 Challenge the paper as a reviewer',
    text: 'Act as a strict reviewer. List five key issues with the paper’s assumptions, experimental design, baseline fairness, and generalization of conclusions, and give actionable suggestions for improvement.',
  },
}

const TEMPLATES_EN = {
  '实验复现模板.md': 'Experiment Reproduction Template.md',
  '模板.md': 'Template.md',
  '组会汇报模板.md': 'Group Meeting Template.md',
  '论文评审模板.md': 'Paper Review Template.md',
}

export const SUGGESTIONS_EN = [
  'Find 30 classic LLM papers and fill in their metadata',
  'Summarize the current paper and write a note',
  'Check the library for missing DOIs and years',
]

export const AGENT_PROMPTS_EN = [
  'Find 30 classic papers in the LLM field (sorted by citation count) in the library folder I specify, import them, and fill in the title, authors, year, venue, DOI, and abstract. Tag them all with LLM and classics. Report progress after each batch and verify the total count at the end.',
  'Read the currently open paper and write a summary note (one-sentence conclusion, research question, method, key results, limitations, and related work). Append it to notes.md and fill in any missing metadata.',
  'Check the library for items missing a DOI, year, or authors. Verify each one with a web search first, then fill it in. Do not invent information; list anything you cannot confirm for me to decide.',
]

export const METADATA_LABELS_EN = {
  类型: 'Type',
  日期: 'Date',
  卷: 'Volume',
  期: 'Issue',
  页码: 'Pages',
  来源: 'Source',
  出版社: 'Publisher',
  语言: 'Language',
  标签: 'Tags',
  文献标识: 'Citation Key',
  文件夹: 'Folder',
  添加时间: 'Added',
  修改时间: 'Modified',
}

export function localizeTag(tag, lang) {
  return lang === 'en' ? TAG_EN[tag] || tag : tag
}

export function localizeType(label, lang) {
  return lang === 'en' ? TYPE_EN[label] || label : label
}

export function localizePrompt(prompt, lang) {
  if (lang !== 'en') return prompt
  return PROMPTS_EN[prompt.title] || prompt
}

export function localizeTemplate(template, lang) {
  if (lang !== 'en') return template
  return { ...template, name: TEMPLATES_EN[template.name] || template.name }
}

export function localizeAgentSuggestion(title, prompt, index, lang) {
  if (lang !== 'en') return { title, prompt: prompt || title }
  return {
    title: SUGGESTIONS_EN[index] || title,
    prompt: AGENT_PROMPTS_EN[index] || prompt || title,
  }
}
