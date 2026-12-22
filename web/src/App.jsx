const REPO = 'https://github.com/SaltGardenia/OpenLiterature'
const RELEASES = `${REPO}/releases`
const LATEST = `${RELEASES}/latest`
const asset = (name) => `${LATEST}/download/${name}`

function Icon({ name, size = 18 }) {
  const common = {
    width: size,
    height: size,
    viewBox: '0 0 24 24',
    fill: 'none',
    stroke: 'currentColor',
    strokeWidth: 1.65,
    strokeLinecap: 'round',
    strokeLinejoin: 'round',
    'aria-hidden': true,
  }
  const icons = {
    github: (
      <svg {...common} strokeWidth={1.5}>
        <path d="M9 19c-4.5 1.4-4.5-2.2-6-2.7M15 21v-3.4c0-1 .1-1.4-.5-2 2.8-.3 5.5-1.4 5.5-6a4.7 4.7 0 0 0-1.3-3.3 4.3 4.3 0 0 0-.1-3.3s-1.1-.3-3.6 1.3a12.3 12.3 0 0 0-6 0C6.5 1.3 5.4 1.6 5.4 1.6a4.3 4.3 0 0 0-.1 3.3A4.7 4.7 0 0 0 4 8.2c0 4.6 2.7 5.7 5.5 6-.4.4-.6 1-.6 1.8V21" />
      </svg>
    ),
    arrow: (
      <svg {...common}>
        <path d="M5 12h14M13 6l6 6-6 6" />
      </svg>
    ),
    download: (
      <svg {...common}>
        <path d="M12 3v12M7 10l5 5 5-5M5 21h14" />
      </svg>
    ),
    book: (
      <svg {...common}>
        <path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H20v15H6.5A2.5 2.5 0 0 0 4 20.5v-15Z" />
        <path d="M4 20.5A2.5 2.5 0 0 1 6.5 18H20v3H6.5A2.5 2.5 0 0 1 4 20.5Z" />
      </svg>
    ),
    spark: (
      <svg {...common}>
        <path d="M12 3l1.4 4.1L17.5 8.5l-4.1 1.4L12 14l-1.4-4.1L6.5 8.5l4.1-1.4L12 3Z" />
        <path d="M18.5 14.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8.8-2.2Z" />
        <path d="M5.5 14l.6 1.6 1.6.6-1.6.6L5.5 19l-.6-1.6-1.6-.6 1.6-.6L5.5 14Z" />
      </svg>
    ),
    database: (
      <svg {...common}>
        <ellipse cx="12" cy="5" rx="7.5" ry="3" />
        <path d="M4.5 5v6c0 1.7 3.4 3 7.5 3s7.5-1.3 7.5-3V5" />
        <path d="M4.5 11v6c0 1.7 3.4 3 7.5 3s7.5-1.3 7.5-3v-6" />
      </svg>
    ),
    search: (
      <svg {...common}>
        <circle cx="10.5" cy="10.5" r="6.5" />
        <path d="M15.5 15.5L21 21" />
      </svg>
    ),
    pen: (
      <svg {...common}>
        <path d="M4 20l4.4-1 10.8-10.8a2.1 2.1 0 0 0 0-3l-.4-.4a2.1 2.1 0 0 0-3 0L5 15.6 4 20Z" />
        <path d="M14.5 6.5l3 3" />
      </svg>
    ),
    graph: (
      <svg {...common}>
        <circle cx="6" cy="6.5" r="2.2" />
        <circle cx="18" cy="8" r="2.2" />
        <circle cx="12" cy="18" r="2.2" />
        <path d="M8 7l7.8.8M7.3 8.4l3.6 7.6M16.7 9.8l-3.5 6.3" />
      </svg>
    ),
    check: (
      <svg {...common}>
        <path d="M4 12.5l5 5L20 6.5" />
      </svg>
    ),
    shield: (
      <svg {...common}>
        <path d="M12 3l7 3v5.5c0 4.4-2.9 7.8-7 9.5-4.1-1.7-7-5.1-7-9.5V6l7-3Z" />
        <path d="M9 12l2 2 4-4" />
      </svg>
    ),
    compass: (
      <svg {...common}>
        <circle cx="12" cy="12" r="8.5" />
        <path d="M15.5 8.5l-2 5-5 2 2-5 5-2Z" />
      </svg>
    ),
    windows: (
      <svg {...common} viewBox="0 0 24 24">
        <path d="M4 5.4l7-1v7.1H4V5.4Zm8-1.1l8-1.2v8.4h-8V4.3ZM4 12.5h7v7.1l-7-1v-6.1Zm8 0h8v8.4l-8-1.2v-7.2Z" fill="currentColor" stroke="none" />
      </svg>
    ),
    apple: (
      <svg {...common} viewBox="0 0 24 24">
        <path d="M16.2 12.6c0-2.4 2-3.6 2.1-3.7-1.1-1.6-2.9-1.8-3.5-1.9-1.5-.2-2.9.9-3.7.9-.8 0-1.9-.9-3.2-.9-1.6 0-3.1 1-4 2.4-1.7 3-.4 7.4 1.2 9.8.8 1.2 1.8 2.5 3.1 2.4 1.2-.1 1.7-.8 3.2-.8s1.9.8 3.2.8c1.3 0 2.2-1.2 3-2.4.9-1.4 1.3-2.7 1.3-2.8-.1 0-2.7-1-2.7-3.8Z" fill="currentColor" stroke="none" />
        <path d="M13.8 5.2c.7-.8 1.1-2 1-3.2-1 .1-2.2.7-2.9 1.5-.6.7-1.2 1.9-1 3 1.1.1 2.2-.5 2.9-1.3Z" fill="currentColor" stroke="none" />
      </svg>
    ),
    linux: (
      <svg {...common}>
        <rect x="3" y="4" width="18" height="16" rx="2.5" />
        <path d="M7 9l3 3-3 3M12.5 16h4.5" />
      </svg>
    ),
  }
  return icons[name] || null
}

const features = [
  {
    icon: 'database',
    tag: 'LOCAL FIRST',
    title: '书库在你自己的硬盘里',
    body: 'SQLite 索引 + 每篇论文一个独立文件夹。PDF、笔记、图片与元数据都留在本机，不依赖云端账户。',
    aside: ['items/grattafiori-2024...', 'paper.pdf  ·  notes.md', 'images/  ·  metadata.json'],
  },
  {
    icon: 'book',
    tag: 'READ & WRITE',
    title: '阅读和笔记不分屏',
    body: 'Markdown 与 PDF 各自成页，和总览、详情一起在标签栏里并排保存。关闭应用前的那张书桌，下次原样回来。',
    aside: ['Notes  /  PDF  /  Overview', 'wikilinks · backlinks · graph'],
  },
  {
    icon: 'graph',
    tag: 'KNOWLEDGE GRAPH',
    title: '让引用关系浮出水面',
    body: '从笔记里的 [[wikilink]] 生成交互式知识图谱，顺着概念、论文和作者在书库里穿行。',
    aside: ['Transformer → BERT', 'BERT → RoBERTa', 'DPO → RLHF'],
  },
  {
    icon: 'spark',
    tag: 'LIBRARY AGENT',
    title: '一个真正会整理书库的 agent',
    body: '检索 OpenAlex、导入 arXiv / DOI、下载 PDF、补齐元数据、读写笔记。每一次工具调用都在右侧栏里可见。',
    aside: ['search_papers · 30 results', 'library_import · 30 PDFs', 'note_write · ✓'],
  },
  {
    icon: 'compass',
    tag: 'CONTEXT AWARE',
    title: '按模型设置上下文窗口',
    body: '每个模型单独配置上下文长度，用量达到窗口的 90% 时自动压缩较早对话与工具结果，保留目标和最近上下文。',
    aside: ['deepseek · 128k', 'ctx 42.1k / 128k', 'auto-compact at 115.2k'],
  },
  {
    icon: 'shield',
    tag: 'BUILT TO LAST',
    title: 'Rust + GPUI，原生桌面体验',
    body: '没有 WebView，没有 Electron。Windows、macOS、Linux 各自构建安装包，Release 页面直接下载。',
    aside: ['Windows x64 · setup.exe', 'macOS arm64 / x64 · dmg', 'Linux x64 · deb'],
  },
]

const workflow = [
  {
    number: '01',
    title: '收集',
    body: '给出一个方向，agent 去 OpenAlex 检索、筛选并导入文献，顺手把 PDF 下载到本地。',
  },
  {
    number: '02',
    title: '整理',
    body: '补齐年份、作者、DOI、摘要和标签；用文件夹、总览列和知识图谱把书库变成可检索的结构。',
  },
  {
    number: '03',
    title: '写作',
    body: '在 Markdown 笔记里总结、比较、建立链接。需要时让 agent 读当前条目，继续写下一段。',
  },
]

const downloads = [
  {
    os: 'windows',
    icon: 'windows',
    name: 'Windows',
    requirement: 'Windows 10 / 11 · x64',
    file: 'OpenLiterature-windows-x64-setup.exe',
    label: '下载安装程序',
    meta: '.exe · 约 30 MB',
  },
  {
    os: 'macos',
    icon: 'apple',
    name: 'macOS',
    requirement: 'macOS 13+ · Apple Silicon / Intel',
    file: 'OpenLiterature-macos-arm64.dmg',
    label: 'Apple Silicon',
    meta: '.dmg · arm64',
    secondary: {
      file: 'OpenLiterature-macos-x64.dmg',
      label: 'Intel 版本',
      meta: '.dmg · x64',
    },
  },
  {
    os: 'linux',
    icon: 'linux',
    name: 'Linux',
    requirement: 'Ubuntu / Debian · x64',
    file: 'OpenLiterature-linux-x64.deb',
    label: '下载 .deb',
    meta: '.deb · x64',
  },
]

function App() {
  return (
    <div className="site">
      <div className="grain" aria-hidden="true" />
      <header className="nav shell">
        <a className="brand" href="#top" aria-label="OpenLiterature 首页">
          <span className="brand-mark">
            <span />
            <span />
          </span>
          <span className="brand-name">OpenLiterature</span>
        </a>
        <nav className="nav-links" aria-label="主导航">
          <a href="#features">功能</a>
          <a href="#workflow">工作流</a>
          <a href="#screens">界面</a>
          <a href="#download">下载</a>
        </nav>
        <a className="nav-github" href={REPO} target="_blank" rel="noreferrer">
          <Icon name="github" size={16} />
          <span>GitHub</span>
        </a>
      </header>

      <main id="top">
        <section className="hero shell">
          <div className="hero-copy">
            <p className="eyebrow">
              <span className="pulse" />
              LOCAL-FIRST · RUST + GPUI
            </p>
            <h1>
              把文献、笔记和
              <br />
              <span className="serif-accent">agent</span> 放进
              <br />
              同一张书桌。
            </h1>
            <p className="lede">
              OpenLiterature 是一个本地优先的文献工作区：检索、PDF、Markdown
              笔记、知识图谱和一个能动手整理书库的文献 agent，都在同一个原生桌面窗口里。
            </p>
            <div className="hero-actions">
              <a className="button primary" href="#download">
                <Icon name="download" size={17} />
                下载 OpenLiterature
              </a>
              <a className="button ghost" href={REPO} target="_blank" rel="noreferrer">
                <Icon name="github" size={16} />
                查看源码
              </a>
            </div>
            <div className="hero-notes">
              <span>
                <Icon name="check" size={13} /> 数据只在本机
              </span>
              <span>
                <Icon name="check" size={13} /> Windows · macOS · Linux
              </span>
              <span>
                <Icon name="check" size={13} /> Apache-2.0
              </span>
            </div>
          </div>

          <div className="hero-visual">
            <div className="orbit orbit-one" aria-hidden="true" />
            <div className="orbit orbit-two" aria-hidden="true" />
            <div className="window-frame">
              <div className="window-bar">
                <span className="window-dots">
                  <i />
                  <i />
                  <i />
                </span>
                <span className="window-title">OpenLiterature</span>
                <span className="window-meta">42 ITEMS · LOCAL</span>
              </div>
              <img src="./screenshots/library.webp" alt="OpenLiterature 总览界面" />
            </div>

            <div className="float-card agent-float">
              <div className="float-head">
                <span className="agent-spark">
                  <Icon name="spark" size={14} />
                </span>
                <strong>文献 Agent</strong>
                <span className="mono muted">marvis</span>
                <i className="live-dot" />
              </div>
              <p>已找到 30 篇 LLM 经典论文</p>
              <div className="tool-line">
                <span>search_papers</span>
                <em>30 results</em>
              </div>
              <div className="tool-line">
                <span>library_import</span>
                <em>30 PDFs</em>
              </div>
              <div className="tool-line done">
                <span>note_write</span>
                <em>已完成</em>
              </div>
            </div>

            <div className="float-card ctx-float">
              <div className="ctx-top">
                <span>CONTEXT</span>
                <em>42.1k / 128k</em>
              </div>
              <div className="ctx-bar">
                <span />
              </div>
              <small>接近窗口时自动压缩</small>
            </div>
          </div>
        </section>

        <section className="marquee" aria-label="技术栈">
          <div className="shell marquee-inner">
            <span>RUST</span>
            <i />
            <span>GPUI</span>
            <i />
            <span>SQLITE</span>
            <i />
            <span>OPENALEX</span>
            <i />
            <span>MARKDOWN</span>
            <i />
            <span>PDF</span>
            <i />
            <span>LOCAL-FIRST</span>
          </div>
        </section>

        <section className="section shell" id="features">
          <div className="section-head">
            <p className="eyebrow">01 / WHAT'S INSIDE</p>
            <h2>
              不是一个 PDF 阅读器，
              <br />
              是一整套<span className="serif-accent">文献工作台</span>。
            </h2>
            <p>
              从第一篇文章进入书库，到最后一篇笔记写完，所有东西都在同一个地方发生。
            </p>
          </div>

          <div className="feature-grid">
            {features.map((feature) => (
              <article className="feature-card" key={feature.title}>
                <div className="feature-top">
                  <span className="feature-icon">
                    <Icon name={feature.icon} size={18} />
                  </span>
                  <span className="feature-tag">{feature.tag}</span>
                </div>
                <h3>{feature.title}</h3>
                <p>{feature.body}</p>
                <div className="feature-aside">
                  {feature.aside.map((line) => (
                    <span key={line}>{line}</span>
                  ))}
                </div>
              </article>
            ))}
          </div>
        </section>

        <section className="section workflow" id="workflow">
          <div className="shell workflow-grid">
            <div className="workflow-copy">
              <p className="eyebrow">02 / THE LOOP</p>
              <h2>
                把“找文献”
                <br />
                变成一段<span className="serif-accent">可复用的流程</span>。
              </h2>
              <p className="section-lede">
                agent 的工具调用、上下文压缩和会话记录都摊开在右侧栏里。你能看到它查了什么、导入了什么、为什么停下来。
              </p>
              <div className="steps">
                {workflow.map((step) => (
                  <div className="step" key={step.number}>
                    <span className="step-number">{step.number}</span>
                    <div>
                      <h3>{step.title}</h3>
                      <p>{step.body}</p>
                    </div>
                  </div>
                ))}
              </div>
            </div>
            <div className="workflow-visual">
              <div className="window-frame small">
                <div className="window-bar">
                  <span className="window-dots">
                    <i />
                    <i />
                    <i />
                  </span>
                  <span className="window-title">文献 Agent</span>
                  <span className="window-meta">LIVE</span>
                </div>
                <img src="./screenshots/agent.webp" alt="OpenLiterature 文献 agent 工具调用与上下文压缩" />
              </div>
              <div className="quote-card">
                <span className="quote-mark">“</span>
                <p>
                  找 LLM 方向的 30 篇经典文章，补齐关键元数据，并给每篇写好 PDF。
                </p>
                <span className="quote-meta">一次真实任务 · 30 / 30 完成</span>
              </div>
            </div>
          </div>
        </section>

        <section className="section shell" id="screens">
          <div className="section-head compact">
            <p className="eyebrow">03 / THE DESK</p>
            <h2>你的书桌，长这样。</h2>
          </div>
          <div className="screen-grid">
            <figure className="screen large">
              <div className="window-frame flush">
                <img src="./screenshots/detail.webp" alt="论文详情页与作者列表" />
              </div>
              <figcaption>
                <span>论文详情</span>
                <em>作者、摘要、标签、附件与右侧 agent 同屏</em>
              </figcaption>
            </figure>
            <figure className="screen">
              <div className="window-frame flush">
                <img src="./screenshots/settings.webp" alt="OpenLiterature 设置页" />
              </div>
              <figcaption>
                <span>设置</span>
                <em>左侧分类，直接平铺；模型级上下文窗口</em>
              </figcaption>
            </figure>
            <figure className="screen">
              <div className="window-frame flush">
                <img src="./screenshots/library.webp" alt="OpenLiterature 书库总览" />
              </div>
              <figcaption>
                <span>总览</span>
                <em>多标签收缩、可编辑列与标签筛选</em>
              </figcaption>
            </figure>
          </div>
        </section>

        <section className="section download-section" id="download">
          <div className="shell">
            <div className="download-head">
              <div>
                <p className="eyebrow">04 / GET THE APP</p>
                <h2>下载 OpenLiterature</h2>
              </div>
              <p>
                选择你的平台。发版时 GitHub Actions 会自动构建安装包并上传到 Releases；
                应用内可检查更新、后台下载并手动安装。
              </p>
            </div>

            <div className="download-grid">
              {downloads.map((item) => (
                <article className="download-card" key={item.os}>
                  <div className="download-os">
                    <span className="os-icon">
                      <Icon name={item.icon} size={20} />
                    </span>
                    <div>
                      <h3>{item.name}</h3>
                      <p>{item.requirement}</p>
                    </div>
                  </div>
                  <a className="button download-button" href={asset(item.file)}>
                    <Icon name="download" size={15} />
                    {item.label}
                  </a>
                  <span className="download-meta">{item.meta}</span>
                  {item.secondary && (
                    <a className="download-secondary" href={asset(item.secondary.file)}>
                      {item.secondary.label} · {item.secondary.meta}
                    </a>
                  )}
                </article>
              ))}
            </div>

            <div className="download-foot">
              <p>
                安装包暂未签名。macOS 首次打开如被拦截，请右键选择“打开”；Linux 使用
                <code>sudo dpkg -i</code> 安装。
              </p>
              <a href={RELEASES} target="_blank" rel="noreferrer">
                所有版本与 Release Notes <Icon name="arrow" size={13} />
              </a>
            </div>
          </div>
        </section>
      </main>

      <footer className="footer shell">
        <div className="footer-brand">
          <span className="brand-mark small">
            <span />
            <span />
          </span>
          <div>
            <strong>OpenLiterature</strong>
            <p>把文献工作流留在本机。</p>
          </div>
        </div>
        <div className="footer-links">
          <a href={REPO} target="_blank" rel="noreferrer">
            GitHub
          </a>
          <a href={`${REPO}/blob/main/LICENSE`} target="_blank" rel="noreferrer">
            Apache-2.0
          </a>
          <a href={RELEASES} target="_blank" rel="noreferrer">
            Releases
          </a>
        </div>
        <span className="footer-note">RUST + GPUI · REACT SHOWCASE</span>
      </footer>
    </div>
  )
}

export default App
