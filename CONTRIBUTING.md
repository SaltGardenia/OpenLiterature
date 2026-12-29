# 贡献指南

感谢你对 OpenLiterature 的关注。本文说明如何搭环境、跑测试、提交改动，以及我们如何发版。

项目基于 Rust + [GPUI](https://github.com/zed-industries/zed) 构建，桌面端支持 Windows / macOS / Linux，`web/` 是在线演示站。

## 交流

- QQ 交流群：1067469631
- Issue / PR 中英文均可；提 Bug 请附系统版本、OpenLiterature 版本（设置 → 关于）、复现步骤和日志

## 仓库结构

| 路径 | 内容 |
| --- | --- |
| `src/main.rs`、`src/app.rs` | 应用入口与主窗口、标签页路由 |
| `src/agent/` | Agent 面板、工具集、MCP、ACP 平台、自动化任务、权限 |
| `src/data/` | 书库数据库、条目模型、导入、BibTeX、引用、Zotero 迁移、回收站 |
| `src/sync/` | WebDAV / S3 内容寻址对象存储；Git 同步在 `src/sync.rs` |
| `src/ui/` | 各页面（总览、设置、阅读、关系图、浏览器、翻译等）与站点注入脚本 |
| `src/pdf*.rs` | PDF 阅读、划词翻译、全文翻译、OCR |
| `src/theme.rs`、`src/i18n.rs` | 主题与多语言 |
| `web/` | 在线演示（Vite） |
| `locales/` | 界面文案翻译文件 |
| `packaging/` | 三平台打包脚本 |
| `scripts/test.sh` | 本地测试套件（见下文） |

## 环境准备

通用要求：

- Rust stable（项目使用 edition 2024）
- Node.js 22+（仅 `web/` 演示站需要）

平台依赖：

- **macOS 13+**：CommandLineTools 或 Xcode。只有 CommandLineTools 时没有 `metal` 编译器，`scripts/test.sh` 会自动启用 `gpui_platform/runtime_shaders` 在运行期编译着色器；完整 Xcode 走默认构建。
- **Windows 10/11**：WebView2 Runtime（Win11 自带）；打包需要 [Inno Setup 6](https://jrsoftware.org/isinfo.php)。
- **Linux**：编译需要 `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-dev libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-render0-dev libxcb-randr0-dev libxcb-composite0-dev libxcb-xkb-dev libvulkan-dev libfontconfig1-dev libfreetype6-dev libegl1-mesa-dev libgl1-mesa-dev`。

## 本地运行

```bash
cargo run                  # 启动桌面端
npm install --prefix web   # 首次
npm run dev --prefix web   # 启动在线演示（http://127.0.0.1:5188）
```

应用的数据保存在用户选择的书库目录：`config/` 与 `items/` 同级，书库之外只保留一个轻量 locator。

## 测试标准

**GitHub Actions 不跑任何代码或功能测试。** 合并前请在本地全量跑通：

```bash
./scripts/test.sh
```

套件依次执行：

1. `cargo fmt --all -- --check`
2. `cargo clippy --locked --all-targets`（存量告警暂不阻断，但请不要新增）
3. `cargo test --locked`（全部单元测试）
4. `cargo build --release --locked`
5. Windows 目标检查：`cargo xwin check --locked --bin openliterature --target x86_64-pc-windows-msvc`
6. `web/` 构建：`npm ci --prefix web && npm run build --prefix web`

开发循环可用 `./scripts/test.sh --quick`（格式 + clippy + 单元测试）；没有装 Windows 交叉工具链时可 `--skip-windows`，纯文档/样式改动可 `--skip-web`，但合入前应跑一次全量。

Windows 交叉检查的准备（一次即可）：

```bash
rustup target add x86_64-pc-windows-msvc
cargo install --locked cargo-xwin
# llvm-rc / llvm-lib / lld-link，二选一：
conda create -y -n xwin -c conda-forge llvm-tools lld
brew install llvm
```

首次运行 `cargo xwin` 会自动下载 Windows SDK/CRT 并缓存。注意交叉检查只验证编译，链接、资源嵌入与安装包由发版流水线在真实 Windows 上验证。

## 提交规范

提交与 PR 标题都使用 [Conventional Commits](https://www.conventionalcommits.org/)：`type(scope): subject`，scope 可选（如 `ui`、`settings`、`pdf`、`agent`、`sync`、`web`、`i18n`）。

| 类型 | 用途 | 是否触发发版 |
| --- | --- | --- |
| `feat` | 新功能 | minor |
| `fix` | 修 Bug | patch |
| `perf` | 性能优化 | patch |
| `docs` | 文档 | 否 |
| `refactor` / `style` / `test` | 重构、格式、测试 | 否 |
| `build` / `ci` | 构建与 CI | 否 |
| `revert` | 回滚 | 否 |

以 `!` 结尾或带 `BREAKING CHANGE:` footer 的提交视为破坏性变更（major）。版本号由 release-please 根据提交自动计算，**不要手动修改 `version.txt` 或 `Cargo.toml` 的版本**。

## PR 流程

1. 从最新的 `origin/dev` 开分支，不要在 `dev` / `main` 上直接提交；
2. 本地跑通 `./scripts/test.sh`，在 PR 描述里写明测试结果；
3. PR 以 `dev` 为 base，标题符合上面的提交规范（CI 会校验标题并打标签）；
4. 发往 `dev` 的 PR 只使用 **squash merge**，合并后删除分支。

UI 相关改动建议附截图或录屏。涉及平台差异时，请在 PR 中说明验证过的平台。

## 代码约定

- 格式化交给 `cargo fmt`，不要手工对齐。
- 注释解释「为什么」，而不是复述代码在做什么。
- 平台差异用 `cfg` 隔离：macOS 内嵌网页走 WKWebView，Windows 走 WebView2，Linux 回退外部浏览器；改动不应改变 Windows 的既有行为。
- UI 文案走 `i18n`：`zh-CN` / `en` 内置，其余 8 种语言在 `locales/*.json`，缺失的键回退英文。新增文案请同时补上键。
- `gpui` / `gpui-component` 的版本固定在 `Cargo.toml`，升级需要在三个平台分别验证。

## 版本与发布（维护者）

- release-please 在 `dev` 上维护一个 draft 版本 PR，人工合并后产生 tag 与 **draft** Release；
- 四个平台（Windows 安装包、macOS arm64/x64 DMG、Linux deb/tar.gz）构建并上传资产、生成 `SHA256SUMS` 后，`publish-release` 才把 draft 转正；
- `promote` 会自动把 `dev` 用 merge commit 合入 `main`（不能 squash/rebase）；
- 发布流程的细节都在 `.github/workflows/` 的注释里。

## 安全

不要把任何密钥写进代码、提交、Issue 或截图：模型 API Key、GitHub token、WebDAV 密码、S3 Secret Access Key、翻译服务令牌在运行时只保存在本机的 `agent_secrets.json`。

## 许可

项目以 Apache-2.0 许可发布，提交即表示你同意以相同许可贡献你的改动。
