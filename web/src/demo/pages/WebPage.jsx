import { useEffect, useMemo, useState } from 'react'
import Icon from '../Icon'
import { WEB_SITES } from '../menu'
import { formatCount, nowStamp } from '../data'
import { useDemo } from '../state'

const MONO = {
  fontFamily: '"Lilex", ui-monospace, monospace',
}

const HINT = {
  margin: 0,
  color: 'var(--faint, #9b9ba5)',
  fontSize: 12.4,
  lineHeight: 1.6,
}

const DAY = 86_400_000

function makePaper(entry) {
  const arxiv = entry.arxiv || ''
  return {
    year: '2026',
    date: '2026-12-25',
    venue: 'arXiv',
    authors: [],
    tags: [],
    votes: 0,
    comments: 0,
    stars: 0,
    code: '',
    ...entry,
    url: arxiv ? `https://arxiv.org/abs/${arxiv}` : entry.url || '',
    paperUrl: arxiv ? `https://arxiv.org/pdf/${arxiv}` : entry.paperUrl || '',
  }
}

const COOL_PAPERS = [
  makePaper({
    id: 'cp-1',
    title: 'Adaptive Retrieval Routing for Long-Context Language Models',
    authors: ['Wei Zhang', 'Maya Patel', 'Jonas Klein', 'Lina Chen'],
    arxiv: '2512.21017',
    tags: ['cs.CL', 'RAG', '长上下文'],
    votes: 428,
    comments: 31,
    code: 'https://github.com/example/adaptive-retrieval-routing',
    summaryZh: '把检索决策交给一个轻量路由器：模型在生成每个段落前判断是否需要外部证据，只在不确定时触发检索，从而在长上下文任务上减少 38% 的 token 消耗。',
    summaryEn: 'A lightweight router decides whether each paragraph needs external evidence, cutting token use by 38% on long-context tasks while matching full retrieval.',
    abstract:
      'Retrieval-augmented generation usually retrieves a fixed number of passages for every query. We introduce a learned routing policy that predicts evidence need at generation time, allowing the model to skip retrieval for parametric knowledge and invoke it only for uncertain spans.',
  }),
  makePaper({
    id: 'cp-2',
    title: 'Diffusion Policy Distillation for Real-Time Robot Control',
    authors: ['Hiro Tanaka', 'Elena Rossi', 'Sam Okafor'],
    arxiv: '2512.20884',
    tags: ['cs.RO', '扩散策略'],
    votes: 356,
    comments: 22,
    summaryZh: '将多步扩散策略蒸馏为单步学生策略，在保持操作成功率的同时把控制频率从 12 Hz 提升到 60 Hz，可直接部署在消费级机械臂上。',
    summaryEn: 'Distils a multi-step diffusion policy into a one-step student, raising control frequency from 12 Hz to 60 Hz with comparable manipulation success.',
    abstract:
      'Diffusion policies produce smooth trajectories but are too slow for high-frequency control. We distill a frozen teacher into a single-step generator with trajectory-level consistency losses and demonstrate real-time manipulation on a low-cost arm.',
  }),
  makePaper({
    id: 'cp-3',
    title: 'Sparse Attention Kernels on Consumer GPUs',
    authors: ['Ana Silva', 'Kevin Zhou', 'Ravi Menon'],
    arxiv: '2512.20551',
    tags: ['cs.LG', '系统', '注意力'],
    votes: 299,
    comments: 18,
    code: 'https://github.com/example/sparse-attn-kernels',
    summaryZh: '针对消费级 GPU 的稀疏注意力内核，在 8K 上下文下比 FlashAttention 快 1.7 倍，并给出不同稀疏模式下的显存占用曲线。',
    summaryEn: 'Sparse attention kernels for consumer GPUs run 1.7× faster than FlashAttention at 8K context, with memory curves across sparsity patterns.',
    abstract:
      'We present block-sparse attention kernels tuned for consumer GPUs, with dynamic load balancing and a memory planner that keeps peak usage within 8 GB for 8K-token sequences.',
  }),
  makePaper({
    id: 'cp-4',
    title: 'Uncertainty-Aware Benchmarks for Scientific Agents',
    authors: ['Priya Nair', 'Tom Becker', 'Yuki Sato'],
    arxiv: '2512.20233',
    tags: ['cs.AI', '评测', 'Agent'],
    votes: 241,
    comments: 27,
    summaryZh: '指出现有科学 Agent 基准忽略了不确定性，提出带置信区间的评测协议，并发现多个模型在低置信样本上表现出过度自信。',
    summaryEn: 'Existing scientific agent benchmarks ignore uncertainty. A new protocol with confidence intervals shows several models are overconfident on low-confidence samples.',
    abstract:
      'We audit six scientific agent benchmarks and find that none reports uncertainty. We propose calibration-aware metrics and re-evaluate eight agents, revealing systematic overconfidence on ambiguous protocols.',
  }),
  makePaper({
    id: 'cp-5',
    title: 'Efficient Multimodal Pretraining with Frozen Vision Towers',
    authors: ['Daniel Kim', 'Sofia Ivanova', 'Lucas Meyer'],
    arxiv: '2512.19902',
    tags: ['cs.CV', '多模态'],
    votes: 210,
    comments: 15,
    code: 'https://github.com/example/frozen-vision-towers',
    summaryZh: '冻结视觉塔、只训练适配器，在 12 个多模态基准上达到全量微调 97% 的性能，训练成本降低 4.6 倍。',
    summaryEn: 'Freezing vision towers and training adapters reaches 97% of full fine-tuning on 12 multimodal benchmarks at 4.6× lower training cost.',
    abstract:
      'We study frozen vision encoders for multimodal pretraining and show that a small set of cross-modal adapters recovers most of the gap to full fine-tuning while reducing compute.',
  }),
  makePaper({
    id: 'cp-6',
    title: 'A Reproducible Pipeline for Paper-to-Code',
    authors: ['Marta Nowak', 'Chen Li'],
    arxiv: '2512.19544',
    tags: ['cs.SE', '可复现性'],
    votes: 168,
    comments: 11,
    summaryZh: '把论文中的方法描述、超参数与实验设置自动整理成可执行仓库，并在 24 篇论文上验证了复现步骤的完整性。',
    summaryEn: 'Turns method descriptions, hyperparameters and experiment settings into an executable repository, validated on 24 papers.',
    abstract:
      'Reproducing papers is bottlenecked by scattered implementation details. We present a pipeline that extracts structure from papers, generates a runnable scaffold, and checks it against reported results.',
  }),
]

const HF_PAPERS = [
  makePaper({
    id: 'hf-1',
    title: 'OpenThoughts-3: Data Recipes for Reasoning Models',
    authors: ['Rina Gupta', 'Alex Fournier', 'Minseo Park', 'Jonas Klein'],
    arxiv: '2512.22001',
    tags: ['cs.CL', '推理', '数据'],
    votes: 612,
    comments: 46,
    code: 'https://github.com/example/openthoughts-3',
    summaryZh: '系统比较 14 种推理数据配方，发现“难度分层 + 可验证答案”组合在数学与代码任务上最稳定，并公开了 120 万条训练样本。',
    summaryEn: 'A controlled study of 14 reasoning-data recipes finds difficulty stratification plus verifiable answers most stable on math and code, releasing 1.2M samples.',
    abstract:
      'We present OpenThoughts-3, a reproducible study of reasoning data curation. Across 14 recipes and three model scales, difficulty-stratified verifiable data gives the most stable gains.',
  }),
  makePaper({
    id: 'hf-2',
    title: 'VideoWeaver: Temporally Consistent World Models',
    authors: ['Nora Fischer', 'Kenji Mori', 'Ibrahim Saleh'],
    arxiv: '2512.21940',
    tags: ['cs.CV', '视频生成'],
    votes: 488,
    comments: 38,
    summaryZh: '通过跨帧记忆槽维持长视频的物体一致性，在 30 秒生成任务上将身份漂移降低 42%。',
    summaryEn: 'Cross-frame memory slots keep objects consistent in long videos, reducing identity drift by 42% on 30-second generations.',
    abstract:
      'Video world models drift over long horizons. VideoWeaver introduces persistent memory slots that are read and written across frames, improving temporal consistency without extra supervision.',
  }),
  makePaper({
    id: 'hf-3',
    title: 'TinyMoE: Sparse Experts at the Edge',
    authors: ['Grace Liu', 'Omar Haddad', 'Petra Novak'],
    arxiv: '2512.21833',
    tags: ['cs.LG', '高效推理'],
    votes: 431,
    comments: 29,
    code: 'https://github.com/example/tinymoe',
    summaryZh: '面向边缘设备的稀疏专家模型，在 2 GB 内存内运行 8 个专家，端侧吞吐比稠密基线高 2.3 倍。',
    summaryEn: 'A sparse-expert model for edge devices runs eight experts within 2 GB of memory and delivers 2.3× the throughput of a dense baseline.',
    abstract:
      'We design a sparse mixture-of-experts architecture for memory-constrained devices, with expert paging and a routing cache that keeps latency predictable.',
  }),
  makePaper({
    id: 'hf-4',
    title: 'The Cost of Alignment: Measuring Preference Drift',
    authors: ['Elias Berg', 'Hana Kim', 'Ruth Adeyemi'],
    arxiv: '2512.21702',
    tags: ['cs.CL', '对齐', '评测'],
    votes: 377,
    comments: 33,
    summaryZh: '追踪对齐训练后的偏好漂移，发现模型在事实性问题上的稳定性下降，而在主观偏好上更一致；提出漂移感知的评测集。',
    summaryEn: 'Tracks preference drift after alignment: factual stability drops while subjective preferences become more consistent. Introduces a drift-aware evaluation suite.',
    abstract:
      'Alignment changes more than refusal behaviour. We measure preference drift across 18 axes and find systematic trade-offs between helpfulness, factuality and stylistic consistency.',
  }),
  makePaper({
    id: 'hf-5',
    title: 'GenomeBench: Evaluating Models on Wet-Lab Protocols',
    authors: ['Clara Mendes', 'Arjun Rao'],
    arxiv: '2512.21588',
    tags: ['q-bio.QM', '科学 Agent'],
    votes: 268,
    comments: 17,
    summaryZh: '用真实湿实验协议评测模型的可执行性，发现多数模型能写出看似合理的步骤，却遗漏关键安全条件。',
    summaryEn: 'Evaluates models on real wet-lab protocols and finds most produce plausible steps while omitting critical safety conditions.',
    abstract:
      'We introduce GenomeBench, a benchmark of 240 wet-lab protocols with executable checkpoints. Current models solve fewer than half of the safety-critical steps.',
  }),
  makePaper({
    id: 'hf-6',
    title: 'Agentic Table Understanding with Cell-Level Grounding',
    authors: ['Sara Ahmed', 'Lukas Weber', 'Yuna Cho'],
    arxiv: '2512.21411',
    tags: ['cs.CL', '表格理解'],
    votes: 193,
    comments: 12,
    summaryZh: '让 Agent 在表格中定位到单元格级证据再回答，复杂表格问答准确率提升 11.4%，并减少引用错误。',
    summaryEn: 'Grounding answers in cell-level evidence improves complex table QA by 11.4 points and reduces citation errors.',
    abstract:
      'Table question answering often fails on multi-hop cells. We train an agent to select cells, verify arithmetic and cite coordinates before producing an answer.',
  }),
]

const PWC_PAPERS = [
  makePaper({
    id: 'pwc-1',
    title: 'SAM 3: Segment Anything with Concepts',
    authors: ['Yuchen Li', 'Marta Nowak', 'Devon Price'],
    arxiv: '2512.23014',
    tags: ['cs.CV', '图像分割'],
    task: '图像分割',
    stars: 1203,
    code: 'https://github.com/example/sam-3',
    summaryZh: '在 SAM 2 基础上加入概念提示，支持用自然语言描述分割目标；在 9 个分割基准上取得新高，并提供轻量版。',
    summaryEn: 'Adds concept prompts to SAM 2, supporting natural-language segmentation targets with state-of-the-art results on nine benchmarks.',
    abstract:
      'SAM 3 extends promptable segmentation with concept-level prompts. A concept encoder aligns text and mask queries, enabling open-vocabulary segmentation with a single model.',
  }),
  makePaper({
    id: 'pwc-2',
    title: 'Whisper-XL: Robust Multilingual Speech Recognition',
    authors: ['Anika Sharma', 'Paul Girard'],
    arxiv: '2512.22877',
    tags: ['cs.CL', 'cs.SD', '语音识别'],
    task: '语音识别',
    stars: 988,
    code: 'https://github.com/example/whisper-xl',
    summaryZh: '扩大弱监督语料并引入语言自适应解码，在 42 种语言上平均词错率降低 14%，低资源语言提升更明显。',
    summaryEn: 'Scaling weak supervision with language-adaptive decoding cuts average WER by 14% across 42 languages, with larger gains in low-resource settings.',
    abstract:
      'Whisper-XL scales multilingual weak supervision and adds language-adaptive decoding. We report consistent WER reductions across 42 languages and a new low-resource split.',
  }),
  makePaper({
    id: 'pwc-3',
    title: 'DocLayoutFormer: Unified Document Parsing',
    authors: ['Lena Hoffmann', 'Wei Sun', 'Tariq Aziz'],
    arxiv: '2512.22610',
    tags: ['cs.CV', '文档理解'],
    task: '文档理解',
    stars: 744,
    code: 'https://github.com/example/doclayoutformer',
    summaryZh: '统一版面分析与表格识别，在期刊、发票与扫描书三种文档上达到 92.6% 的结构还原率。',
    summaryEn: 'Unifies layout analysis and table recognition, reaching 92.6% structure recovery on journals, invoices and scanned books.',
    abstract:
      'We present a unified transformer for document parsing that shares layout and content representations, simplifying pipelines for heterogeneous documents.',
  }),
  makePaper({
    id: 'pwc-4',
    title: 'Reinforcement Learning from Execution Feedback',
    authors: ['Noah Williams', 'Jiayi Wang'],
    arxiv: '2512.22428',
    tags: ['cs.SE', '代码生成', 'RL'],
    task: '代码生成',
    stars: 652,
    code: 'https://github.com/example/rl-exec-feedback',
    summaryZh: '用真实执行结果作为奖励训练代码模型，在修复类任务上 pass@1 提升 9.8%，并分析奖励噪声的影响。',
    summaryEn: 'Trains code models with real execution feedback, improving pass@1 by 9.8 points on repair tasks and analysing reward noise.',
    abstract:
      'Execution feedback is a strong but noisy reward. We study variance reduction and curriculum scheduling for reinforcement learning of code repair.',
  }),
  makePaper({
    id: 'pwc-5',
    title: 'LongBench-Pro: Long-Context Evaluation Suite',
    authors: ['Iris Chen', 'Miguel Santos', 'Hanna Lee'],
    arxiv: '2512.22290',
    tags: ['cs.CL', '长文本'],
    task: '长文本',
    stars: 511,
    summaryZh: '覆盖 18 个长上下文任务与 6 种长度区间，发现模型在 64K 之后性能下降主要来自检索而非推理。',
    summaryEn: 'Across 18 long-context tasks, performance drops beyond 64K mostly come from retrieval rather than reasoning.',
    abstract:
      'LongBench-Pro evaluates long-context models on 18 tasks across six length buckets. Error analysis attributes most degradation beyond 64K tokens to retrieval failures.',
  }),
  makePaper({
    id: 'pwc-6',
    title: 'ProteinFold-Diffusion: Structure Prediction with Diffusion Priors',
    authors: ['Julia Novak', 'Rahul Verma'],
    arxiv: '2512.22133',
    tags: ['q-bio.BM', '蛋白质'],
    task: '蛋白质',
    stars: 438,
    code: 'https://github.com/example/proteinfold-diffusion',
    summaryZh: '把扩散先验引入蛋白质结构预测，在低同源数据上比基线提升 6.2% 的 TM-score。',
    summaryEn: 'Diffusion priors improve protein structure prediction, raising TM-score by 6.2% on low-homology targets.',
    abstract:
      'We combine diffusion priors with structure prediction and show gains on low-homology proteins, where sequence-only models struggle.',
  }),
]

const CCF_PAPERS = [HF_PAPERS[0], HF_PAPERS[1], COOL_PAPERS[2]]

const CCF_CONFERENCES = [
  { id: 'aaai27', name: 'AAAI 2027', full: 'AAAI Conference on Artificial Intelligence', area: '人工智能', rank: 'CCF-A', deadline: '2027-08-14', notify: '2027-11-10', place: 'Singapore' },
  { id: 'cvpr27', name: 'CVPR 2027', full: 'Conference on Computer Vision and Pattern Recognition', area: '人工智能', rank: 'CCF-A', deadline: '2027-03-06', notify: '2027-05-20', place: 'Honolulu' },
  { id: 'icml27', name: 'ICML 2027', full: 'International Conference on Machine Learning', area: '人工智能', rank: 'CCF-A', deadline: '2027-01-28', notify: '2027-05-04', place: 'Vienna' },
  { id: 'acl27', name: 'ACL 2027', full: 'Annual Meeting of the Association for Computational Linguistics', area: '人工智能', rank: 'CCF-A', deadline: '2027-02-12', notify: '2027-05-18', place: 'Toronto' },
  { id: 'kdd27', name: 'KDD 2027', full: 'ACM SIGKDD Conference on Knowledge Discovery and Data Mining', area: '数据库', rank: 'CCF-A', deadline: '2027-02-08', notify: '2027-05-15', place: 'Sydney' },
  { id: 'sigmod27', name: 'SIGMOD 2027', full: 'ACM SIGMOD International Conference on Management of Data', area: '数据库', rank: 'CCF-A', deadline: '2027-01-15', notify: '2027-03-20', place: 'Chicago' },
  { id: 'osdi27', name: 'OSDI 2027', full: 'USENIX Symposium on Operating Systems Design and Implementation', area: '系统', rank: 'CCF-A', deadline: '2027-04-22', notify: '2027-07-10', place: 'Boston' },
  { id: 'icse27', name: 'ICSE 2027', full: 'International Conference on Software Engineering', area: '软件工程', rank: 'CCF-A', deadline: '2027-03-13', notify: '2027-06-01', place: 'Dublin' },
  { id: 'ijcai27', name: 'IJCAI 2027', full: 'International Joint Conference on Artificial Intelligence', area: '人工智能', rank: 'CCF-A', deadline: '2027-02-19', notify: '2027-05-06', place: 'Melbourne' },
]

const CCF_AREAS = ['全部', '人工智能', '数据库', '系统', '软件工程']

const SITE_STYLE = {
  ccfddl: {
    accent: '#2f6fdd',
    dark: '#173a6b',
    soft: '#eaf1fd',
    bg: '#f3f6fc',
    ink: '#17243a',
    muted: '#63708a',
  },
  coolpaper: {
    accent: '#1f7a4d',
    dark: '#0f3d2a',
    soft: '#e9f5ee',
    bg: '#f6f9f4',
    ink: '#18251e',
    muted: '#5f7067',
  },
  huggingface: {
    accent: '#c98a00',
    dark: '#1f1f23',
    soft: '#fff4cf',
    bg: '#fffdf5',
    ink: '#1f1f23',
    muted: '#777064',
  },
  paperswithcode: {
    accent: '#5b3df5',
    dark: '#17151f',
    soft: '#efedff',
    bg: '#f8f7ff',
    ink: '#201c30',
    muted: '#6c6780',
  },
}

function siteStyle(site) {
  return SITE_STYLE[site] || SITE_STYLE.paperswithcode
}

function daysUntil(date) {
  const then = new Date(`${date}T23:59:59`).getTime()
  if (!Number.isFinite(then)) return 0
  return Math.max(0, Math.ceil((then - Date.now()) / DAY))
}

function monthDay(date) {
  const [, month, day] = String(date).split('-')
  return `${Number(month)} 月 ${Number(day)} 日`
}

function authorsLine(paper, lang = 'zh', limit = 4) {
  if (!paper.authors.length) return ''
  const shown = paper.authors.slice(0, limit).join(', ')
  if (paper.authors.length <= limit) return shown
  return lang === 'en' ? `${shown} et al. (${paper.authors.length} authors)` : `${shown} 等 ${paper.authors.length} 位作者`
}

function toLibraryItem(paper, state) {
  const creators = paper.authors.map((name) => {
    const parts = String(name).trim().split(/\s+/)
    const last = parts.length > 1 ? parts.pop() : parts[0] || ''
    return { first: parts.join(' '), last }
  })
  const base = paper.title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 72) || 'paper'
  let key = `${base}-${paper.year || 'nd'}`
  let suffix = 2
  while (state.items.some((item) => item.key === key)) {
    key = `${base}-${paper.year || 'nd'}-${suffix}`
    suffix += 1
  }
  const note = `# ${paper.title}\n\n## 摘要\n\n${paper.abstract}\n\n## 研究背景与动机\n\n- \n\n## 核心方法\n\n- \n\n## 关键结论\n\n- \n\n## 我的思考\n\n- \n\n---\n\n#网页导入 #${(paper.tags && paper.tags[0]) || '论文'}\n`
  return {
    key,
    id: Math.max(0, ...state.items.map((item) => Number(item.id) || 0)) + 1,
    title: paper.title,
    type: 'preprint',
    typeLabel: '预印本',
    date: paper.date,
    year: paper.year,
    publication: paper.venue,
    publisher: paper.venue,
    volume: '',
    issue: '',
    pages: '',
    previewPages: [],
    doi: '',
    url: paper.url,
    paperUrl: paper.paperUrl,
    codeUrl: paper.code || '',
    projectUrl: '',
    abstract: paper.abstract,
    tags: [...paper.tags],
    creators,
    creatorCount: creators.length,
    status: 'to_read',
    added: nowStamp(),
    modified: nowStamp(),
    note,
    noteSize: note.length,
    links: [],
    backlinks: [],
    files: [{ name: 'notes.md', kind: 'markdown', size: 0, preview: '' }],
    pageCount: 0,
    demoPages: 0,
    annotations: [],
  }
}

function ImportButton({ paper }) {
  const { state, dispatch, t } = useDemo()
  const imported = state.items.some((item) => item.title === paper.title)
  return (
    <button
      type="button"
      className="app-import-button"
      disabled={imported}
      title={imported ? t('已在书库中', 'Already in the library') : t('导入到 OpenLiterature', 'Import into OpenLiterature')}
      onClick={(event) => {
        event.stopPropagation()
        if (imported) return
        dispatch({ type: 'ADD_ITEM', item: toLibraryItem(paper, state) })
        dispatch({ type: 'NOTICE', text: t(`已导入《${paper.title}》`, `Imported “${paper.title}”`), kind: 'success' })
      }}
      style={{
        ...MONO,
        flex: '0 0 auto',
        padding: '4px 7px',
        border: `1px solid ${imported ? 'rgba(0,0,0,.12)' : 'currentColor'}`,
        borderRadius: 4,
        background: imported ? 'rgba(0,0,0,.04)' : 'transparent',
        color: imported ? '#8a8a94' : 'inherit',
        fontSize: 11.7,
        lineHeight: 1.2,
        cursor: imported ? 'default' : 'pointer',
        whiteSpace: 'nowrap',
      }}
    >
      {imported ? t('[已导入]', '[Imported]') : t('[导入OpenLiterature]', '[Import to OpenLiterature]')}
    </button>
  )
}

function SiteHeader({ site, t }) {
  const style = siteStyle(site)
  if (site === 'ccfddl') {
    return (
      <div style={{ background: style.dark, color: '#fff' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 18, maxWidth: 1040, margin: '0 auto', padding: '12px 22px' }}>
          <strong style={{ fontSize: 17, letterSpacing: '-0.02em' }}>CCFDDL</strong>
          <span style={{ width: 1, height: 16, background: 'rgba(255,255,255,.3)' }} />
          {[t('会议截止日期', 'Deadlines'), t('期刊', 'Journals'), t('关于', 'About')].map((label, index) => (
            <span key={label} style={{ color: index === 0 ? '#fff' : 'rgba(255,255,255,.62)', fontSize: 13.7 }}>
              {label}
            </span>
          ))}
          <span style={{ flex: 1 }} />
          <span style={{ ...MONO, color: 'rgba(255,255,255,.6)', fontSize: 11.7 }}>2027</span>
        </div>
      </div>
    )
  }
  if (site === 'coolpaper') {
    return (
      <div style={{ borderBottom: '1px solid #e2ebe4', background: '#fff' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 16, maxWidth: 1040, margin: '0 auto', padding: '12px 22px' }}>
          <strong style={{ color: style.dark, fontSize: 17, letterSpacing: '-0.02em' }}>CoolPaper</strong>
          <span style={{ ...MONO, color: style.accent, fontSize: 11.1, border: `1px solid ${style.accent}44`, borderRadius: 3, padding: '2px 4px' }}>
            DAILY
          </span>
          <span style={{ flex: 1 }} />
          {[t('论文', 'Papers'), t('每日', 'Daily'), t('收藏', 'Saved')].map((label, index) => (
            <span key={label} style={{ color: index === 0 ? style.accent : style.muted, fontSize: 13.7 }}>{label}</span>
          ))}
          <span style={{ width: 160, height: 24, border: '1px solid #dbe4dc', borderRadius: 4, color: '#9aa9a0', fontSize: 11.7, display: 'flex', alignItems: 'center', padding: '0 7px' }}>
            {t('搜索论文…', 'Search papers…')}
          </span>
        </div>
      </div>
    )
  }
  if (site === 'huggingface') {
    return (
      <div style={{ borderBottom: '1px solid #ece5d4', background: '#fffdf5' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 12, maxWidth: 1040, margin: '0 auto', padding: '12px 22px' }}>
          <span style={{ width: 26, height: 26, borderRadius: 7, background: '#ffd21e', color: '#1f1f23', display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 13, fontWeight: 700 }}>
            HF
          </span>
          <strong style={{ color: style.dark, fontSize: 16 }}>Hugging Face</strong>
          <span style={{ color: style.muted, fontSize: 13.7 }}>{t('每日论文', 'Daily Papers')}</span>
          <span style={{ flex: 1 }} />
          {['Models', 'Datasets', 'Spaces', 'Papers'].map((label) => (
            <span key={label} style={{ color: label === 'Papers' ? style.dark : style.muted, fontSize: 13 }}>{label}</span>
          ))}
        </div>
      </div>
    )
  }
  return (
    <div style={{ background: style.dark, color: '#fff' }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 16, maxWidth: 1040, margin: '0 auto', padding: '12px 22px' }}>
        <strong style={{ fontSize: 16, letterSpacing: '-0.02em' }}>{WEB_SITES[site]?.display || 'Papers with Code'}</strong>
        <span style={{ width: 1, height: 15, background: 'rgba(255,255,255,.25)' }} />
        {[t('论文', 'Papers'), t('代码', 'Code'), t('排行榜', 'Leaderboards'), t('数据集', 'Datasets')].map((label, index) => (
          <span key={label} style={{ color: index === 0 ? '#fff' : 'rgba(255,255,255,.6)', fontSize: 13 }}>{label}</span>
        ))}
        <span style={{ flex: 1 }} />
        <span style={{ color: 'rgba(255,255,255,.55)', fontSize: 11.7 }}>{t('演示快照', 'Demo snapshot')}</span>
      </div>
    </div>
  )
}

function PaperRow({ paper, site, onOpen }) {
  const { state, t } = useDemo()
  const style = siteStyle(site)
  const summary = t(paper.summaryZh, paper.summaryEn)
  return (
    <article
      className="web-paper-card"
      style={{
        display: 'flex',
        gap: 12,
        padding: '12px 14px',
        border: '1px solid rgba(0,0,0,.08)',
        borderRadius: 7,
        background: '#fff',
      }}
    >
      <div style={{ flex: 1, minWidth: 0 }}>
        <div style={{ display: 'flex', alignItems: 'flex-start', gap: 8 }}>
          <button
            type="button"
            onClick={() => onOpen(paper)}
            style={{
              flex: 1,
              minWidth: 0,
              padding: 0,
              border: 0,
              background: 'transparent',
              color: style.ink,
              fontSize: 16.3,
              fontWeight: 600,
              lineHeight: 1.4,
              textAlign: 'left',
              cursor: 'pointer',
            }}
          >
            {paper.title}
          </button>
          <ImportButton paper={paper} />
        </div>
        <div style={{ marginTop: 3, color: style.muted, fontSize: 11.7 }}>
          {authorsLine(paper, state.language)}
          <span style={{ margin: '0 5px' }}>·</span>
          {paper.date}
          <span style={{ margin: '0 5px' }}>·</span>
          <span style={{ ...MONO, color: style.accent }}>{paper.arxiv ? `arXiv:${paper.arxiv}` : paper.venue}</span>
        </div>
        <p style={{ margin: '6px 0 0', color: style.ink, fontSize: 13, lineHeight: 1.65 }}>{summary}</p>
        <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 7, flexWrap: 'wrap' }}>
          {paper.tags.map((tag) => (
            <span key={tag} style={{ ...MONO, padding: '2px 5px', borderRadius: 3, border: `1px solid ${style.accent}33`, background: style.soft, color: style.accent, fontSize: 10.4 }}>
              {tag}
            </span>
          ))}
          {paper.task && (
            <span style={{ padding: '2px 6px', borderRadius: 999, background: style.soft, color: style.accent, fontSize: 10.4 }}>
              {paper.task}
            </span>
          )}
          <span style={{ flex: 1 }} />
          {paper.code && (
            <span style={{ ...MONO, color: style.muted, fontSize: 10.4 }}>
              code · {state.language === 'zh' ? '已开源' : 'available'}
            </span>
          )}
          {paper.votes > 0 && (
            <span style={{ ...MONO, display: 'flex', alignItems: 'center', gap: 3, color: style.muted, fontSize: 10.4 }}>
              <Icon name="arrow-up" size={9} />
              {formatCount(paper.votes)}
            </span>
          )}
          {paper.comments > 0 && (
            <span style={{ ...MONO, color: style.muted, fontSize: 10.4 }}>{formatCount(paper.comments)} {t('评论', 'comments')}</span>
          )}
          {paper.stars > 0 && (
            <span style={{ ...MONO, color: style.muted, fontSize: 10.4 }}>★ {formatCount(paper.stars)}</span>
          )}
        </div>
      </div>
    </article>
  )
}

function SiteList({ site, filter, setFilter, onOpen }) {
  const { t, state } = useDemo()
  const style = siteStyle(site)
  const chinese = state.language === 'zh'
  const filters = useMemo(() => {
    if (site === 'ccfddl') return CCF_AREAS
    if (site === 'coolpaper') return ['全部', 'LLM', '视觉', '机器人', '系统']
    if (site === 'huggingface') return ['今日', '本周', '全部']
    return ['全部', '图像分割', '语音识别', '文档理解', '代码生成', '长文本', '蛋白质']
  }, [site])
  const active = filter || 'all'

  if (site === 'ccfddl') {
    const conferences = CCF_CONFERENCES.filter((entry) => active === '全部' || entry.area === active)
    return (
      <div style={{ maxWidth: 1040, margin: '0 auto', padding: '18px 22px 30px' }}>
        <div style={{ display: 'flex', alignItems: 'flex-end', gap: 12, marginBottom: 12 }}>
          <div>
            <h2 style={{ margin: 0, color: style.ink, fontSize: 22, letterSpacing: '-0.02em' }}>{chinese ? '计算机学术会议截止日期' : 'Computer science conference deadlines'}</h2>
            <p style={{ margin: '4px 0 0', color: style.muted, fontSize: 13 }}>
              {chinese ? 'CCF 推荐会议 · 2027 投稿季 · 数据为演示快照' : 'CCF recommended venues · 2027 season · demo snapshot'}
            </p>
          </div>
          <span style={{ flex: 1 }} />
          <span style={{ ...MONO, color: style.muted, fontSize: 11.7 }}>{conferences.length} {chinese ? '个会议' : 'venues'}</span>
        </div>
        <div style={{ display: 'flex', gap: 6, marginBottom: 10, flexWrap: 'wrap' }}>
          {CCF_AREAS.map((area) => {
            const selected = active === area
            return (
              <button
                key={area}
                type="button"
                onClick={() => setFilter(area)}
                style={{
                  padding: '4px 9px',
                  borderRadius: 999,
                  border: `1px solid ${selected ? style.accent : '#d8e0ec'}`,
                  background: selected ? style.accent : '#fff',
                  color: selected ? '#fff' : style.muted,
                  fontSize: 12.4,
                  cursor: 'pointer',
                }}
              >
                {area}
              </button>
            )
          })}
        </div>
        <div style={{ border: '1px solid #dce4f0', borderRadius: 7, overflow: 'hidden', background: '#fff' }}>
          <div style={{ display: 'grid', gridTemplateColumns: '40px 1.2fr 1.5fr 76px 92px 82px 54px', gap: 8, padding: '8px 12px', background: '#eaf0f9', color: style.muted, fontSize: 11.1 }}>
            <span>{chinese ? '等级' : 'RANK'}</span>
            <span>{chinese ? '会议' : 'VENUE'}</span>
            <span>{chinese ? '全称' : 'FULL NAME'}</span>
            <span>{chinese ? '领域' : 'AREA'}</span>
            <span>{chinese ? '投稿截止' : 'DEADLINE'}</span>
            <span>{chinese ? '通知' : 'NOTIFICATION'}</span>
            <span style={{ textAlign: 'right' }}>{chinese ? '剩余' : 'LEFT'}</span>
          </div>
          {conferences.map((entry) => {
            const days = daysUntil(entry.deadline)
            return (
              <div
                key={entry.id}
                style={{
                  display: 'grid',
                  gridTemplateColumns: '40px 1.2fr 1.5fr 76px 92px 82px 54px',
                  gap: 8,
                  alignItems: 'center',
                  padding: '9px 12px',
                  borderTop: '1px solid #edf1f7',
                  fontSize: 12.4,
                  color: style.ink,
                }}
              >
                <span style={{ ...MONO, color: entry.rank === 'CCF-A' ? style.accent : style.muted, fontSize: 11.1 }}>{entry.rank}</span>
                <strong style={{ fontSize: 13.7 }}>{entry.name}</strong>
                <span style={{ overflow: 'hidden', color: style.muted, fontSize: 11.1, textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{entry.full}</span>
                <span style={{ color: style.muted, fontSize: 11.1 }}>{entry.area}</span>
                <span style={{ ...MONO, fontSize: 11.1 }}>{monthDay(entry.deadline)}</span>
                <span style={{ ...MONO, color: style.muted, fontSize: 11.1 }}>{monthDay(entry.notify)}</span>
                <span style={{ ...MONO, color: days < 30 ? '#c44545' : style.accent, fontSize: 11.1, textAlign: 'right' }}>{days} {chinese ? '天' : 'd'}</span>
              </div>
            )
          })}
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8, margin: '18px 0 8px' }}>
          <span style={{ ...MONO, color: style.muted, fontSize: 11.1, letterSpacing: '0.08em' }}>{chinese ? '相关论文' : 'RELATED PAPERS'}</span>
          <span style={{ flex: 1 }} />
          <span style={{ color: style.muted, fontSize: 11.1 }}>{chinese ? '演示数据，不请求 ccfddl.com' : 'Demo data, no request to ccfddl.com'}</span>
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 7 }}>
          {CCF_PAPERS.map((paper) => <PaperRow key={paper.id} paper={paper} site={site} onOpen={onOpen} />)}
        </div>
      </div>
    )
  }

  if (site === 'coolpaper') {
    const papers = COOL_PAPERS.filter((paper) => {
      if (active === '全部') return true
      if (active === 'LLM') return paper.tags.some((tag) => /CL|LLM|RAG/i.test(tag)) || paper.title.toLowerCase().includes('language')
      if (active === '视觉') return paper.tags.some((tag) => /CV/i.test(tag))
      if (active === '机器人') return paper.tags.some((tag) => /RO/i.test(tag))
      if (active === '系统') return paper.tags.some((tag) => /LG|系统|SE/i.test(tag))
      return true
    })
    return (
      <div style={{ maxWidth: 1040, margin: '0 auto', padding: '18px 22px 30px' }}>
        <div style={{ display: 'flex', alignItems: 'flex-end', gap: 12 }}>
          <div>
            <h2 style={{ margin: 0, color: style.ink, fontSize: 21 }}>{chinese ? '每日论文推荐' : 'Daily paper picks'}</h2>
            <p style={{ margin: '3px 0 0', color: style.muted, fontSize: 12.4 }}>
              {chinese ? '按热度与新鲜度排序 · 2026 年 12 月 25 日' : 'Ranked by momentum and freshness · Dec 25, 2026'}
            </p>
          </div>
          <span style={{ flex: 1 }} />
          <span style={{ ...MONO, color: style.muted, fontSize: 11.1 }}>{papers.length} {chinese ? '篇' : 'papers'}</span>
        </div>
        <div style={{ display: 'flex', gap: 6, margin: '10px 0' }}>
          {filters.map((entry) => {
            const selected = active === entry
            return (
              <button
                key={entry}
                type="button"
                onClick={() => setFilter(entry)}
                style={{
                  padding: '4px 9px',
                  borderRadius: 999,
                  border: `1px solid ${selected ? style.accent : '#d9e6dc'}`,
                  background: selected ? style.accent : '#fff',
                  color: selected ? '#fff' : style.muted,
                  fontSize: 11.7,
                  cursor: 'pointer',
                }}
              >
                {entry}
              </button>
            )
          })}
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
          {papers.map((paper, index) => (
            <div key={paper.id} style={{ display: 'flex', gap: 10, alignItems: 'flex-start' }}>
              <span style={{ ...MONO, width: 26, paddingTop: 13, color: index < 3 ? style.accent : '#b3c2b8', fontSize: 14.3, textAlign: 'right' }}>
                {String(index + 1).padStart(2, '0')}
              </span>
              <div style={{ flex: 1, minWidth: 0 }}>
                <PaperRow paper={paper} site={site} onOpen={onOpen} />
              </div>
            </div>
          ))}
        </div>
      </div>
    )
  }

  if (site === 'huggingface') {
    const papers = active === '全部' ? HF_PAPERS : active === '今日' ? HF_PAPERS.slice(0, 4) : HF_PAPERS
    return (
      <div style={{ maxWidth: 1040, margin: '0 auto', padding: '18px 22px 30px' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <button type="button" style={{ border: '1px solid #e6dfcd', background: '#fff', borderRadius: 4, width: 24, height: 24, color: style.muted }}>
            <Icon name="chevron-left" size={10} />
          </button>
          <div>
            <h2 style={{ margin: 0, color: style.ink, fontSize: 20 }}>{chinese ? '每日论文' : 'Daily papers'}</h2>
            <p style={{ margin: '2px 0 0', color: style.muted, fontSize: 12.4 }}>2026-12-25 · {papers.length} {chinese ? '篇精选' : 'curated papers'}</p>
          </div>
          <button type="button" style={{ border: '1px solid #e6dfcd', background: '#fff', borderRadius: 4, width: 24, height: 24, color: style.muted }}>
            <Icon name="chevron-right" size={10} />
          </button>
          <span style={{ flex: 1 }} />
          <div className="app-segmented small">
            {filters.map((entry) => (
              <button key={entry} type="button" className={active === entry ? 'active' : ''} onClick={() => setFilter(entry)}>
                {entry}
              </button>
            ))}
          </div>
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 12 }}>
          {papers.map((paper) => (
            <div
              key={paper.id}
              style={{
                display: 'flex',
                gap: 12,
                padding: '11px 13px',
                border: '1px solid #ece5d4',
                borderRadius: 8,
                background: '#fff',
              }}
            >
              <div style={{ width: 44, flex: '0 0 auto', display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 2, border: '1px solid #ece5d4', borderRadius: 6, background: '#fffdf5', height: 46 }}>
                <Icon name="arrow-up" size={10} />
                <span style={{ ...MONO, color: style.ink, fontSize: 11.7 }}>{formatCount(paper.votes)}</span>
              </div>
              <div style={{ flex: 1, minWidth: 0 }}>
                <div style={{ display: 'flex', alignItems: 'flex-start', gap: 8 }}>
                  <button
                    type="button"
                    onClick={() => onOpen(paper)}
                    style={{ flex: 1, minWidth: 0, padding: 0, border: 0, background: 'transparent', color: style.ink, fontSize: 15.6, fontWeight: 600, lineHeight: 1.4, textAlign: 'left', cursor: 'pointer' }}
                  >
                    {paper.title}
                  </button>
                  <ImportButton paper={paper} />
                </div>
                <div style={{ marginTop: 3, color: style.muted, fontSize: 11.7 }}>
                  {authorsLine(paper, state.language)}
                  <span style={{ margin: '0 5px' }}>·</span>
                  <span style={{ ...MONO, color: style.accent }}>arXiv:{paper.arxiv}</span>
                </div>
                <p
                  style={{
                    margin: '6px 0 0',
                    color: style.ink,
                    fontSize: 12.7,
                    lineHeight: 1.6,
                    display: '-webkit-box',
                    WebkitLineClamp: 2,
                    WebkitBoxOrient: 'vertical',
                    overflow: 'hidden',
                  }}
                >
                  {t(paper.summaryZh, paper.summaryEn)}
                </p>
                <div style={{ display: 'flex', gap: 5, marginTop: 6, flexWrap: 'wrap' }}>
                  {paper.tags.map((tag) => (
                    <span key={tag} style={{ ...MONO, padding: '2px 5px', borderRadius: 3, background: style.soft, color: style.accent, fontSize: 9.8 }}>{tag}</span>
                  ))}
                  {paper.comments > 0 && <span style={{ ...MONO, color: style.muted, fontSize: 9.8, marginLeft: 'auto' }}>{paper.comments} {chinese ? '条评论' : 'comments'}</span>}
                </div>
              </div>
            </div>
          ))}
        </div>
      </div>
    )
  }

  const papers = PWC_PAPERS.filter((paper) => active === '全部' || paper.task === active)
  return (
    <div style={{ maxWidth: 1040, margin: '0 auto', padding: '18px 22px 30px' }}>
      <div style={{ display: 'flex', alignItems: 'flex-end', gap: 12 }}>
        <div>
          <h2 style={{ margin: 0, color: style.ink, fontSize: 21 }}>{chinese ? '论文、代码与排行榜' : 'Papers, code and leaderboards'}</h2>
          <p style={{ margin: '3px 0 0', color: style.muted, fontSize: 12.4 }}>{chinese ? '按任务浏览 · 2026 年 12 月' : 'Browse by task · December 2026'}</p>
        </div>
        <span style={{ flex: 1 }} />
        <span style={{ ...MONO, color: style.muted, fontSize: 11.1 }}>{papers.length} {chinese ? '篇' : 'papers'}</span>
      </div>
      <div style={{ display: 'flex', gap: 6, margin: '10px 0', flexWrap: 'wrap' }}>
        {filters.map((entry) => {
          const selected = active === entry
          return (
            <button
              key={entry}
              type="button"
              onClick={() => setFilter(entry)}
              style={{
                padding: '4px 9px',
                borderRadius: 999,
                border: `1px solid ${selected ? style.accent : '#e2dff5'}`,
                background: selected ? style.accent : '#fff',
                color: selected ? '#fff' : style.muted,
                fontSize: 11.7,
                cursor: 'pointer',
              }}
            >
              {entry}
            </button>
          )
        })}
      </div>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
        {papers.map((paper) => (
          <div key={paper.id} style={{ display: 'flex', gap: 10 }}>
            <div style={{ width: 56, flex: '0 0 auto', paddingTop: 12, textAlign: 'center' }}>
              <div style={{ ...MONO, color: style.ink, fontSize: 13 }}>★ {formatCount(paper.stars)}</div>
              <div style={{ color: style.muted, fontSize: 9.8 }}>{chinese ? 'stars' : 'stars'}</div>
            </div>
            <div style={{ flex: 1, minWidth: 0 }}>
              <PaperRow paper={paper} site={site} onOpen={onOpen} />
            </div>
          </div>
        ))}
      </div>
    </div>
  )
}

function PaperDetail({ paper, site, onBack }) {
  const { dispatch, t, state } = useDemo()
  const style = siteStyle(site)
  const chinese = state.language === 'zh'
  const externalNotice = () =>
    dispatch({
      type: 'NOTICE',
      text: t('演示：外部页面不会打开，导入后可在书库中查看', 'Demo: external pages stay closed; import the paper to open it from the library'),
      kind: 'info',
    })
  return (
    <div style={{ maxWidth: 900, margin: '0 auto', padding: '18px 22px 32px' }}>
      <button
        type="button"
        onClick={onBack}
        style={{ display: 'inline-flex', alignItems: 'center', gap: 5, border: 0, background: 'transparent', color: style.accent, fontSize: 12.4, cursor: 'pointer', padding: 0 }}
      >
        <Icon name="arrow-left" size={10} />
        {chinese ? '返回列表' : 'Back to list'}
      </button>
      <div style={{ marginTop: 12, padding: '18px 20px', background: '#fff', border: '1px solid rgba(0,0,0,.08)', borderRadius: 8 }}>
        <div style={{ display: 'flex', alignItems: 'flex-start', gap: 12 }}>
          <h2 style={{ flex: 1, minWidth: 0, margin: 0, color: style.ink, fontSize: 21, lineHeight: 1.35 }}>{paper.title}</h2>
          <ImportButton paper={paper} />
        </div>
        <div style={{ marginTop: 6, color: style.muted, fontSize: 13 }}>
          {paper.authors.join(', ')}
        </div>
        <div style={{ display: 'flex', gap: 6, marginTop: 9, flexWrap: 'wrap' }}>
          {paper.tags.map((tag) => (
            <span key={tag} style={{ ...MONO, padding: '2px 6px', borderRadius: 3, background: style.soft, color: style.accent, fontSize: 10.4 }}>{tag}</span>
          ))}
          {paper.task && <span className="app-pill" style={{ height: 20, fontSize: 10.4 }}>{paper.task}</span>}
          <span style={{ ...MONO, color: style.muted, fontSize: 10.4, marginLeft: 'auto' }}>{paper.date} · {paper.venue}</span>
        </div>

        <hr style={{ border: 0, height: 1, background: 'rgba(0,0,0,.08)', margin: '14px 0' }} />
        <div style={{ ...MONO, color: style.muted, fontSize: 10.4, letterSpacing: '0.08em', marginBottom: 5 }}>{chinese ? '摘要' : 'ABSTRACT'}</div>
        <p style={{ margin: 0, color: style.ink, fontSize: 13.7, lineHeight: 1.75 }}>{paper.abstract}</p>

        <div style={{ ...MONO, color: style.muted, fontSize: 10.4, letterSpacing: '0.08em', margin: '14px 0 5px' }}>{chinese ? '一句话总结' : 'TL;DR'}</div>
        <p style={{ margin: 0, color: style.ink, fontSize: 13.7, lineHeight: 1.7 }}>{t(paper.summaryZh, paper.summaryEn)}</p>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginTop: 16, flexWrap: 'wrap' }}>
          <button type="button" className="app-btn" onClick={externalNotice} style={{ height: 28, fontSize: 13 }} title={chinese ? '演示：不会打开外部页面' : 'Demo: external pages stay closed'}>
            <Icon name="external-link" size={10} />
            arXiv
          </button>
          {paper.code && (
            <button type="button" className="app-btn" onClick={externalNotice} style={{ height: 28, fontSize: 13 }}>
              <Icon name="code" size={10} />
              Code
            </button>
          )}
          <span style={{ ...MONO, color: style.muted, fontSize: 10.4 }}>{paper.arxiv ? `arXiv:${paper.arxiv}` : ''}</span>
          <span style={{ flex: 1 }} />
          <span style={{ color: style.muted, fontSize: 11.1 }}>{chinese ? '模拟页面，内容仅用于演示' : 'Simulated page, demo content only'}</span>
        </div>
      </div>
    </div>
  )
}

export default function WebPage({ tab }) {
  const { dispatch, t, addTimer } = useDemo()
  const site = tab?.site && WEB_SITES[tab.site] ? tab.site : 'coolpaper'
  const web = WEB_SITES[site]
  const baseUrl = web?.url || 'https://example.com/'
  const [history, setHistory] = useState([{ type: 'list' }])
  const [index, setIndex] = useState(0)
  const [url, setUrl] = useState(baseUrl)
  const [address, setAddress] = useState(baseUrl)
  const [loading, setLoading] = useState(false)
  const [filter, setFilter] = useState('全部')
  const [starred, setStarred] = useState(false)

  useEffect(() => {
    setHistory([{ type: 'list' }])
    setIndex(0)
    setUrl(baseUrl)
    setAddress(baseUrl)
    setFilter('全部')
    setLoading(false)
  }, [site, baseUrl])

  const view = history[index] || { type: 'list' }

  function flash(delay = 420) {
    setLoading(true)
    addTimer(() => setLoading(false), delay)
  }

  function urlFor(entry) {
    if (entry.type === 'paper') return `${baseUrl}papers/${entry.paper.arxiv || entry.paper.id}`
    return baseUrl
  }

  function pushPaper(paper) {
    const next = [...history.slice(0, index + 1), { type: 'paper', paper }]
    setHistory(next)
    setIndex(next.length - 1)
    const nextUrl = urlFor({ type: 'paper', paper })
    setUrl(nextUrl)
    setAddress(nextUrl)
    flash(260)
  }

  function jump(nextIndex) {
    if (nextIndex < 0 || nextIndex >= history.length) return
    setIndex(nextIndex)
    const nextUrl = urlFor(history[nextIndex])
    setUrl(nextUrl)
    setAddress(nextUrl)
    flash(260)
  }

  function refresh() {
    flash(520)
  }

  function submitAddress(event) {
    event.preventDefault()
    const value = address.trim() || baseUrl
    setAddress(value)
    setUrl(value)
    flash(420)
    dispatch({
      type: 'NOTICE',
      text: t('演示：地址栏只更新本地模拟页面，不会请求外网', 'Demo: the address bar updates the local mock page only; no external request is made'),
      kind: 'info',
    })
  }

  const backDisabled = index <= 0
  const forwardDisabled = index >= history.length - 1

  return (
    <div className="app-page app-web-page" style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' }}>
      <div
        className="app-library-head app-web-toolbar"
        style={{ display: 'flex', alignItems: 'center', gap: 4, height: 35, padding: '0 8px', borderBottom: '1px solid var(--border, #d9d9e0)', background: 'var(--panel, #fbfbfc)', flex: '0 0 auto' }}
      >
        <button
          type="button"
          className="app-icon-button"
          aria-label={t('后退', 'Back')}
          title={t('后退', 'Back')}
          disabled={backDisabled}
          onClick={() => jump(index - 1)}
          style={{ opacity: backDisabled ? 0.35 : 1 }}
        >
          <Icon name="arrow-left" size={13} />
        </button>
        <button
          type="button"
          className="app-icon-button"
          aria-label={t('前进', 'Forward')}
          title={t('前进', 'Forward')}
          disabled={forwardDisabled}
          onClick={() => jump(index + 1)}
          style={{ opacity: forwardDisabled ? 0.35 : 1 }}
        >
          <Icon name="arrow-right" size={13} />
        </button>
        <button type="button" className="app-icon-button" aria-label={t('刷新', 'Refresh')} title={t('刷新', 'Refresh')} onClick={refresh}>
          <Icon name="refresh" size={13} />
        </button>
        <form
          onSubmit={submitAddress}
          style={{
            flex: 1,
            minWidth: 0,
            display: 'flex',
            alignItems: 'center',
            gap: 6,
            height: 26,
            marginLeft: 4,
            padding: '0 8px',
            border: '1px solid var(--border, #d9d9e0)',
            borderRadius: 5,
            background: 'var(--bg, #f5f5f8)',
          }}
        >
          <Icon name="globe" size={11} />
          <input
            className="app-field-input"
            value={address}
            onChange={(event) => setAddress(event.target.value)}
            aria-label={t('地址栏', 'Address bar')}
            spellCheck={false}
            style={{
              flex: 1,
              minWidth: 0,
              height: 24,
              padding: 0,
              border: 0,
              background: 'transparent',
              color: 'var(--text, #33333a)',
              fontFamily: '"Lilex", ui-monospace, monospace',
              fontSize: 12.4,
              outline: 'none',
            }}
          />
        </form>
        <button
          type="button"
          className="app-icon-button"
          aria-label={t('添加书签', 'Add bookmark')}
          title={t('添加书签', 'Add bookmark')}
          onClick={() => {
            setStarred((value) => !value)
            dispatch({
              type: 'NOTICE',
              text: starred ? t('已取消书签', 'Bookmark removed') : t('已添加书签', 'Bookmark added'),
              kind: 'success',
            })
          }}
          style={{ color: starred ? 'var(--accent)' : 'var(--muted)' }}
        >
          <Icon name={starred ? 'star-filled' : 'star'} size={13} />
        </button>
        <button
          type="button"
          className="app-icon-button"
          aria-label={t('在系统浏览器中打开', 'Open in system browser')}
          title={t('在系统浏览器中打开', 'Open in system browser')}
          onClick={() => dispatch({ type: 'NOTICE', text: t('演示：不会打开外部浏览器', 'Demo: external browser is not opened'), kind: 'info' })}
        >
          <Icon name="external-link" size={13} />
        </button>
      </div>

      <div
        className="app-web-viewport"
        style={{
          flex: 1,
          minHeight: 0,
          overflowY: 'auto',
          background: siteStyle(site).bg,
          opacity: loading ? 0.55 : 1,
          transition: 'opacity .14s ease',
        }}
      >
        <SiteHeader site={site} t={t} />
        {view.type === 'paper' ? (
          <PaperDetail paper={view.paper} site={site} onBack={() => jump(index - 1)} />
        ) : (
          <SiteList site={site} filter={filter} setFilter={setFilter} onOpen={pushPaper} />
        )}
        <div style={{ padding: '0 22px 16px', textAlign: 'center', color: siteStyle(site).muted, fontSize: 11.1 }}>
          {t('这是 OpenLiterature 的本地模拟页面，不加载真实站点。', 'This is a local OpenLiterature mock page; the real site is not loaded.')}
          <span style={{ margin: '0 6px' }}>·</span>
          {web?.url}
        </div>
      </div>
    </div>
  )
}
