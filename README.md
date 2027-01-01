<p align="center">
  <img src="img/readme-cover-zh.png" alt="OpenLiterature：文献管理，交给一句话。" width="100%">
</p>

<p align="center">
  <a href="https://github.com/SaltGardenia/OpenLiterature/releases/latest"><img src="img/badge-windows.svg" height="28" alt="Download for Windows"></a>
  <a href="https://github.com/SaltGardenia/OpenLiterature/releases/latest"><img src="img/badge-macos.svg" height="28" alt="Download for macOS"></a>
  <a href="https://github.com/SaltGardenia/OpenLiterature/releases/latest"><img src="img/badge-linux.svg" height="28" alt="Download for Linux"></a>
</p>

<p align="center">
  <a href="README.en.md"><img src="img/badge-english.svg" height="28" alt="Language: English"></a>
  <a href="https://saltgardenia.github.io/OpenLiterature/"><img src="img/badge-demo-zh.svg" height="28" alt="在线演示"></a>
</p>

#### 这是一个现代极简文献管理器，深度融合Agent能力，高效管理文献，支持配置skill & MCP。
#### 这是一个开箱即用的科研 all in one 工作台，无需折腾插件。
#### 这是一个基于Rust和GPUI开发的应用程序，高性能、低占用。
#### 这是一个维护者全天在线，快速响应需求的项目，欢迎进群交流。

#### 项目详情见[在线演示](https://saltgardenia.github.io/OpenLiterature/)。

### 功能

| 能力 | 说明 |
| --- | --- |
| 文献库总览 | 标题、作者、类型、年份、标签同屏可见；左栏管着本地文献库、收藏、集合与回收站，批量编辑与拖拽归类都在原地完成；表格 / 论文两种视图，支持导入 PDF、BibTeX 与整个文件夹 |
| 条目页 | 元数据、附件、摘要与笔记并列；Paper / Code / Project 直达原文、代码与项目主页，Markdown 笔记、PDF 与配图统一收在条目文件夹里；元数据可一键抓取，引用可一键复制 |
| 双链关系图 | 节点是文献，连线来自笔记里的双向链接；节点大小对应连接数，颜色标出阅读状态，点一下即可回到原文 |
| 引用关系图 | 以种子文献为起点，从 OpenAlex 同步参考文献与施引文献并按年份排布；被引次数、来源与摘要就地展开，整张网络可以导出 JSON |
| 文献库统计 | 资产覆盖、元数据完整度、阅读状态、年份与主题标签实时算出，缺 DOI、缺摘要的条目会被直接点出来 |
| 主页 | 书库概况、打开的标签页、全部视图、在线文献库、工具与设置排在同一屏，最近条目列在下面 |
| Agent 对话 | 文献库与 Agent 并排；检索、下载、导入、补元数据、写笔记，每一步的工具调用与结果都可见，跑完的成果直接落进书库 |
| 提示词卡片 | 精读、补元数据、梳理相关工作、组会提纲、复现清单、审稿人视角，内置卡片开箱可用，也能按自己的规则新增与改写 |
| 自动化任务 | 一句话描述任务与节奏，Agent 按小时、天、周或自定义时间触发，可无限重复或指定结束日期，每次运行都留下记录 |
| 在线文献库 | arXiv、Google Scholar、Hugging Face、Papers with Code、Scopus、Papers.cool |
| BibTeX 与引用格式 | 导出 BibTeX，复制格式化后的引用 |
| Markdown 笔记模板 | 内置默认模板，也可自建模板 |
| 书签与内置浏览器 | 用内置浏览器浏览网页，书签集中管理 |
| LaTeX 与多格式查看 | LaTeX 论文工作区、Office 与图片查看 |
| 全文翻译 | 椰子翻译、鸭译，整篇 PDF 直接翻 |
| 模型、技能与 MCP | 自行接入模型，配置 skill 与 MCP 工具 |
| 回收站、标签、快捷键 | 误删可还原，标签分组，命令面板一键跳转 |

### 致谢

感谢以下的优秀开源项目，在我们的开发过程中参考了功能、UI等优秀的设计，一些优秀的插件我们进行了原生的全量接入，再次感谢你们的开源精神❤️

| 项目                                                                          | 详情               |
| --------------------------------------------------------------------------- | ---------------- |
| [zotero](https://github.com/zotero/zotero)                                  | 条目管理             |
| [obsidian-releases](https://github.com/obsidianmd/obsidian-releases)        | Markdown渲染，双链关系图 |
| [deepseek-harness](https://github.com/deepseek-ai/deepseek-harness)         | Agent 架构         |
| [zcode](https://github.com/zai-org/ZCode)                                   | UI设计             |
| [zed](https://github.com/zed-industries/zed)                                | UI设计             |
| [zotero-cocotranslate](https://github.com/iftechio/zotero-cocotranslate)    | 全文翻译（椰子翻译）       |
| [zotero-cita](https://github.com/zotero-cita/zotero-cita)                   | 引用关系图            |
| [zotero-better-bibtex](https://github.com/retorquere/zotero-better-bibtex)  | BibTeX 导出        |
| [zotero-youyayi](https://github.com/Agoniedi/zotero-youyayi)                | 全文翻译（鸭译）         |
| [zotero-pdf-translate](https://github.com/windingwind/zotero-pdf-translate) | 划词翻译             |

### Star 趋势

<p align="center">
  <a href="https://star-history.com/#saltgardenia/openliterature&Date">
    <img src="https://api.star-history.com/svg?repos=saltgardenia/openliterature&type=Date" alt="OpenLiterature Star 趋势" width="100%">
  </a>
</p>
