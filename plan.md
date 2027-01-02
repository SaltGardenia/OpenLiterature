# OpenLiterature UI / 交互审计报告与修复计划

> 本文档是一次针对桌面端外观与交互的完整审计结果，作为后续开发的依据。
> 每一项都给出「现象 → 根因 → 修复方案 → 验收标准」，可以直接拆成 issue / PR。

---

## 0. 审计元信息

| 项 | 值 |
| --- | --- |
| 审计基线 | 远程 `origin/dev` @ `b5f7e75`（`chore(dev): release 0.13.0`） |
| 审计分支 | `audit/ui-interaction-review`（从 `origin/dev` 新建，未提交、未推送） |
| 构建 | `cargo build --bin openliterature`（debug，0 error，告警均为 dead_code / unused） |
| 运行方式 | 独立测试书库 `Documents/ol-ui-audit`（`library.sqlite` + 不含 PDF 的条目目录），避免动到真实书库 |
| 验证手段 | ① 逐文件静态审查；② 实机驱动真实窗口（截图 + 像素级测量 + 键盘/鼠标注入）；③ gpui 0.3.0 源码核对语义 |
| 已实机复现 | 标记 **【复现】**；仅代码推导，标记 **【静态】** |

**像素级测量很重要**：目测坐标误差可达 90px，本次审计中一度误判「点『视图』弹出 Agent 菜单」，实测标签 `视图` 在 x=531、`Agent` 在 x=622，是点击点落在 `Agent` 上，**顶栏菜单映射是正确的**。本文档中所有涉及坐标的结论都经过像素测量复核。

---

## 0.5 修复状态

第一轮修复已合入 `dev`，覆盖全部 P0、全部 P1 与绝大部分 P2：

| 编号 | 状态 | 说明 |
| --- | --- | --- |
| BUG-01 | 已修 | 删除确认框改用根 action（`Dismiss` / `OpenSelected`），并移除无效的 `capture_key_down`；Overleaf 提示框同样处理 |
| BUG-02 | 已修 | 命令面板结果列表虚拟滚动 + 定高 + `scroll_to_item` 跟随选中项 |
| BUG-03 | 已修 | `close_palette` 交还焦点给根视图，不再调用 `focus_search` |
| BUG-04 | 已修 | 新增 `Layer` 注册表（`open_layers` / `close_layer`），`dismiss`、`has_modal_overlay`、`close_menus` 全部由它派生 |
| BUG-05 | 已修 | 翻译菜单进注册表，Esc 可关 |
| BUG-06 | 已修 | 总览行右键菜单（打开/Markdown/全文翻译/复制引用/资源管理器/回收站）；单击只选中，双击或 Enter 打开 |
| BUG-07 | 已修 | 标签密度改由「每个标签可用宽度」决定，有空间时保证最小标题宽 |
| BUG-08 | 已修 | 「+」统一走 `open_home_tab`，不再产生重复主页标签 |
| BUG-09 | 已修 | 补 `assets/icons/minus.svg`；`build.rs` 扫描所有 `ui::icon("…")` 字面量，缺资源或未挂载直接编译失败 |
| BUG-10 | 已修 | `overview_columns` 按断点隐藏低优先级列（<360 只留标题，<620 加年份，<780 加作者…），标题列独占窄面板 |
| BUG-11 | 已修 | `Command.shortcut` 改为 `CommandShortcut`，可重映射的动作从实时绑定取组合键 |
| BUG-12 | 已修 | 搜索结果计数改为「N 条结果」 |
| BUG-13 | 已修 | 命令面板去掉每行重复的 ⌘ 图标 |
| BUG-14 | 已修 | 论文空状态改用 `folder-open` |
| BUG-15 | 已修 | 表头最后一列不再画右边框 |
| BUG-16 | 已修 | 表体加 `pb(Scrollbar::width())`，横向滚动条不再压住末行 |
| BUG-17 | 已修 | 列宽热区 6px → 10px |
| BUG-18 | 已修 | 输入框补 `ctrl/alt + ←/→`、`ctrl/alt + backspace/delete`、`shift+home/end`、按词选择 |
| BUG-19 | 已修 | `select_relative` / `select_item` 只滚动当前标签的列表 |
| BUG-20 | 已修 | 每个书库一把命名互斥 + 「已在运行」提示，命令行模式不受影响 |
| BUG-21 | 暂缓 | 测量收敛（`Measured<T>`）改动面大、收益不确定，留待结构重构时一起做 |
| BUG-22 | 暂缓 | 拖拽取消兜底需要 macOS 真机验证 |
| BUG-23..25 | 暂缓 | 无障碍 role、图标运行时回退、菜单键盘导航 |
| DES-01..07 | 暂缓 | 结构性改造，建议单独排期（先拆 `overlays` 与 `pages/library`） |

**遗留**：BUG-07 的「标签条横向滚动」未做——滚动会影响接缝动画的坐标基准，风险高于收益，当前方案已在窄面板下优先隐藏关闭按钮并保住标题最小宽度。若后续仍嫌拥挤，再引入带自动显露的滚动条。

---

## 1. 结论摘要

整体质量高于同类早期应用：外壳卡片化布局、标签页接缝动画、分屏、拖拽排序、主题与 i18n（`tr!` 覆盖率很高，`.child("中文")` 硬编码 0 处）都做得比较完整，`TextInput` 正确实现了 `EntityInputHandler`（IME 组合输入可用）。

真正需要优先处理的是**弹层体系的健壮性**和**长列表 / 窄容器的适配**：

1. **弹层状态没有统一收敛**（直接导致 3 个 P0/P1）：8 个互相独立的 `Option`/`bool` 字段，靠约 40 处手写赋值维持互斥；「关闭顺序」「是否遮挡原生 webview」「层级顺序」三张清单分散在 3 个函数里且**内容不一致**。
2. **依赖未聚焦子树的 `capture_key_down`**：删除确认框的 Esc / Enter **完全无效**（已实机验证），属于可用性阻断。
3. **长列表容器缺滚动**：命令面板条目超过约 9 条时被硬裁剪且不可达，底部快捷键提示直接消失（已实机验证）。
4. **窄容器不自适应**：标签栏在窄面板下标题被压成 0（只剩图标和 ×）；总览表格在分屏下无法自适应，只能横向滚动。
5. **关闭面板的副作用**：`close_palette()` 调用 `focus_search()`，导致任何一次「关闭命令面板」都会把搜索下拉框顶出来（已实机验证，可与其它弹层同时显示）。

---

## 2. 缺陷清单

### P0 — 阻断级

---

#### BUG-01 删除确认框键盘完全失效 【复现】

**现象**
右键文件树 → 移入回收站，弹出确认框。按 `Esc` 无反应，按 `Enter` 无反应，只能鼠标点「取消」或点遮罩关闭。

**复现步骤**
1. 侧栏右键任一文件夹 → `移入回收站`
2. 按 `Esc` → 对话框仍在（截图复核，两次按键均无变化）
3. 按 `Enter` → 对话框仍在

**根因**
`render_delete_confirm`（`src/app.rs:23727`）把键盘处理挂在对话框外层 div 上：

```rust
// src/app.rs:23754
.capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| { /* enter / escape */ }))
```

但 gpui 的按键分发路径是「根 → 当前聚焦元素」，`capture_key_down` 只有在**该子树位于焦点路径上**时才会触发。而 `request_delete()`（`src/app.rs:9826`）只设置 `self.pending_delete = Some(..)`，**没有把焦点移进对话框**，焦点仍停在根 `focus_handle` 上，于是这条 capture 监听器永远不在分发路径里。

同时根级 `escape` 绑定会派发 `Dismiss` action → `dismiss()`（`src/app.rs:11367`）的分支表里**没有 `pending_delete`**，于是 Esc 落空。

**修复方案（首选：把模态键位放进 action 路径）**

1. `dismiss()` 增加分支（放在 `overleaf_alert` 之前，破坏性操作优先）：

```rust
if self.pending_delete.is_some() {
    self.cancel_delete(cx);
    return;
}
```

2. 新增 `KeyBinding::new("enter", ConfirmDelete, Some("OpenLiterature"))`，在 `confirm_delete_action` 里仅当 `pending_delete.is_some()` 时执行并返回，其它情况透传（避免抢占 `OpenSelected`）。
   *更稳的做法*：给模态层一个独立 key context（`"Modal"`）并在聚焦时压栈，见 BUG-04 的统一方案。

3. **移除**所有「对话框外层挂 `capture_key_down` 但没有聚焦子元素」的写法。

**备选（成本最低）**：`request_delete` 时 `window.focus(&self.modal_focus, cx)`，让 capture 路径生效。缺点是每个无输入框的模态都要多加一个 `FocusHandle`，且焦点回到原位的逻辑要另写。

**验收**
- 打开删除框 → `Esc` 关闭且不删除
- 打开删除框 → `Enter` 执行删除
- 打开删除框 → 点遮罩关闭
- 用键盘全程完成「右键（Shift+F10）→ 删除 → Enter」，中途不碰鼠标

**同类风险点（需一并核查修复）**

- `render_overleaf_alert`（`src/app.rs:16625`，capture 挂在 `:16800`）：纯提示框，**没有输入控件**，`overleaf_alert = Some(..)` 也是异步路径直接赋值、不移动焦点 —— **同一 bug，Esc / Enter 同样失效**。
- `render_overleaf_overlay`（`:16582`）：内部有输入框，通常因为焦点恰好在子树里而"碰巧能用"，但仍依赖偶然性，建议一并改成显式模态。
- `render_paper_inline_row`（`:14934`）：内联编辑器，有聚焦输入框，属于正常用法。

判断规则：**弹层里没有可聚焦控件时，`capture_key_down` 一定失效**；有输入框时才生效。这正是「删除框死键、新建条目框正常」的原因。

---

#### BUG-02 命令面板条目超出高度后被裁剪且无法滚动 【复现】

**现象**
`Ctrl+Shift+P` 打开命令面板（共 14 条命令）：列表在 y≈513 处被「打开笔记」半行截断，面板在此结束；**底部的「↑↓ 导航 / ↵ 选择 / 命令面板」整条提示栏完全消失**。用 `↑/↓` 可以把选中项移出可视区，但看不见也点不到，剩余命令（保存笔记 / 设置 / 退出）不可达。
对照：`Ctrl+P`（快速打开）结果 9 条时面板高度够用，底部提示栏正常显示 —— 同一组件，条目多时退化。

**根因**
`render_palette`（`src/app.rs:27179`）：

```rust
.max_h(px(430.))      // :27189
.overflow_hidden()    // 面板整体裁切
.child(header /*44*/)
.child(results)       // :27217  —— 普通 div，无 flex_1 / min_h(0) / overflow_scroll
.child(footer /*28*/) // 被挤出面板
```

14 条 × 38px = 532px，加 44 + 28 = 604 > 430，`results` 既不收缩也不滚动，于是「裁掉尾部 + 顶掉 footer」。

**修复方案**

```rust
let mut results = div()
    .id("palette-results")
    .flex_1()          // 吃掉剩余高度
    .min_h(px(0.))     // 允许收缩（flex 子项默认 min-height:auto）
    .overflow_scroll() // 滚动条
    .flex()
    .flex_col()
    .py(px(4.));
```

并给滚动容器挂 `track_scroll`（可复用 `overview_list_scrolls` 的做法），键盘移动选中项时 `scroll_to_item(index, ScrollStrategy::Nearest)` —— 参考 `select_relative`（`src/app.rs:7511`）已有的写法。

同时 `QuickOpen` 模式共用同一容器，问题一并解决。

**验收**
- 14 条命令时 footer 可见，可滚动到最后一条
- 连续按 20 次 `↓`，选中项始终在可视区内
- 把窗口高度压到 500px，面板不超过窗口且能滚动

---

#### BUG-03 关闭命令面板会强行顶开搜索下拉框 【复现】

**现象**
`Ctrl+Shift+P` → 按 `Esc` 关闭面板，搜索下拉框立刻出现在右上角并保持打开。再按 `Ctrl+P` 打开快速打开，此时**两个浮层同时显示**（左侧快速打开面板 + 右上搜索下拉，截图已固定）。选中任意命令执行后同样会触发。

**根因**
`close_palette`（`src/app.rs:10996`）把焦点还给搜索框，而 `focus_search`（`:7539`）的实现是 `open_search_menu`：

```rust
fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.palette = None;
    self.focus_search(window, cx);   // ← 副作用：打开搜索下拉
    cx.notify();
}
```

`focus_search` 语义被复用成「打开搜索 UI + 聚焦」，两件事耦合在一起。

**修复方案**

拆开两件事：

```rust
fn focus_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let handle = self.search_input.read(cx).focus_handle(cx);
    window.focus(&handle, cx);
}
fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {  // 保留：Ctrl+F / 点搜索框
    self.rebuild_search_index();
    self.search_menu_open = true;
    /* ... */
}
```

`close_palette` 改为把焦点还给**根焦点**（`window.focus(&self.focus_handle, cx)`），或者返回打开面板前的活跃 tab 焦点。`close_tab` / `close_tabs_after` 里同样的 `focus(..search_input..)`（`:5602`、`:5659`、`:6113` 等）也建议统一走 `focus_search_input`（不弹下拉）。

**验收**
- `Esc` 关闭命令面板后，界面上不应出现任何新浮层
- `Esc` 关闭快速打开后，不出现搜索下拉框
- `Ctrl+F` 仍然直接展开搜索下拉并聚焦
- 关掉所有标签后焦点回到根，不弹搜索下拉

---

### P1 — 严重交互缺陷

---

#### BUG-04 弹层互斥靠手写赋值，已存在漏关 【静态】

**现象**
- 打开顶栏「视图」菜单后，点总览表头的「标签」列，`tag_menu` 会打开，**顶栏菜单不关** → 两个下拉同时存在。
- 「获取全文翻译」下拉（`get_translation_menu`）**不被任何人关闭**：顶栏菜单打开时不关它（`open_top_menu_at` 的清理列表里没有它），`dismiss()`（Esc）里也没有它，`has_modal_overlay()` 里同样没有它（在原生 webview 页面上会被 webview 遮住）。

**根因（结构性）**
同一份「有哪几个弹层」的知识被复制到 4 个地方，各自维护、各自漂移：

| 位置 | 作用 | 内容差异 |
| --- | --- | --- |
| `Render`（`src/app.rs:12100-12190`） | 绘制顺序 = 层级 | 18 个 if 分支 |
| `dismiss()`（`:11367`） | Esc 关闭顺序 | **缺** `get_translation_menu`、`pending_delete`、`metadata_fetch`、`bookmark_popup` |
| `has_modal_overlay()`（`:17594`） | 是否遮挡原生 webview | **缺** `get_translation_menu`、`paper_menu` |
| `open_*_at` 等打开处（如 `:11666`、`:19315`） | 互斥关闭 | 每处手写 2~5 行，约 40 处 |

漏一处就是一个 bug，且新加弹层极易漏。

**修复方案（推荐：单一 `Overlay` 状态机）**

```rust
enum Overlay {
    TopMenu { menu: TopMenu, anchor: Pixels },
    TabMenu { position: Point<Pixels>, tab_id: u64 },
    TagMenu(Point<Pixels>),
    ColumnsMenu(Point<Pixels>),
    TreeMenu(TreeMenu),
    PaperMenu(PaperMenu),
    GetTranslation { position: Point<Pixels>, item_id: i64 },
    BookmarkPopup(BookmarkPopup),
    SearchMenu,
    Palette(Palette),
    NewItem,
    Import,
    FsDialog(FsDialog),
    MetadataFetch(MetadataFetch),
    DeleteConfirm(PendingDelete),
    OverleafDialog(OverleafDialog),
    OverleafAlert(OverleafAlert),
    ShortcutRecorder(/* .. */),
}

struct Overlays { stack: Vec<Overlay> }   // 或者只保留最上面一层：Option<Overlay>
```

配套 4 个方法，把 4 张清单收敛成 1 处定义：

```rust
impl Overlay {
    fn captures_webview(&self) -> bool;   // 替换 has_modal_overlay
    fn closes_on_escape(&self) -> bool;   // 替换 dismiss 的分支表
    fn is_modal(&self) -> bool;           // 是否需要遮罩 / 焦点陷阱
}
fn open_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
    self.close_siblings_of(&overlay);     // 由类型自然决定谁和谁互斥
    self.overlay = Some(overlay);
    cx.notify();
}
```

`Render` 里用一次 `match self.overlay` 渲染，天然保证层级唯一。

**渐进式落地（不改渲染也能先止血）**
在现有结构上抽一个 `fn close_menu_overlays(&mut self)`（清空所有下拉类弹层），所有打开处先调它再设置自己；`dismiss` / `has_modal_overlay` 改成调用同一份枚举列表生成，避免再漏。

**验收**
- 任意两个下拉不可能同时可见（逐个组合手测一遍）
- 在浏览器 / 在线文献库等 webview 页面上打开任意下拉，内容不被原生子窗口盖住
- 新增一个弹层只需改 1 处枚举 + 1 处渲染分支

---

#### BUG-05 「获取全文翻译」下拉无法用 Esc 关闭 【静态】

**根因**：`render_get_translation_menu`（`src/app.rs:13450`）只挂了 `on_mouse_down_out`（`:13481`），`dismiss()` 未覆盖该字段。

**修复**：随 BUG-04 一起解决（进 `Overlay` 后 Esc 统一处理）。若单独修，在 `dismiss()` 的 `paper_menu` 分支附近加：

```rust
if self.get_translation_menu.is_some() {
    self.get_translation_menu = None;
    cx.notify();
    return;
}
```

**验收**：Esc 能关掉它；点击条目后自动关闭（已有）且焦点回到原按钮。

---

#### BUG-06 总览表格行没有右键菜单；单击行即开新标签 【复现】

**现象**
1. 侧栏文件树右键有完整菜单（打开/新建条目/新建文件夹/重命名/移入回收站/在资源管理器中显示），**总览表格的行右键完全没反应**。
2. 左键单击行 = `select_item` + `open_item_tab`，每点一行就多一个标签页。浏览一列条目会产生一堆标签，且**工作区立刻离开总览**，无法「按列表浏览」。

**根因**
`render_list`（`src/app.rs:21376`）的行只有 `.on_click`（`:21405`），没有 `.on_aux_click`；而 `open_item_tab`（`:3629`）在无同条目标签时新建标签。

**修复方案**

1. **右键菜单**（与树一致）：行上加

```rust
.on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
    this.select_item(item_id, window, cx);
    this.open_row_menu(menu_anchor, item_id, cx);   // 复用 TreeAction 的语义集合
}))
```

菜单项建议：`打开 / 在侧栏中显示 / 复制引用 / 复制 DOI / 获取全文翻译 / 在资源管理器中显示 / 移入回收站`。数据层只需要 `item_id`，可以直接复用 `run_tree_action` 已有的分支。

2. **单击语义改为「选中」，双击/Enter 才打开**（对齐 Zotero / Finder / Explorer 的通用心智）：

```rust
.on_click(.. this.select_item(item_id, ..))              // 单击只选中
.on_double_click(.. this.open_item_tab(item_id, cx))     // 双击打开
```

`Enter`（`OpenSelected`）已绑定到 `open_selected`，行为自然一致。

**注意**：如果团队更希望保留「单击即打开」，那至少要给 `open_item_tab` 加**标签复用策略**（同一时刻只保留一个「当前阅览」标签，或在总览页右侧内嵌详情面板），否则标签爆炸不可接受。二者必须选一个，现在的状态是两头不靠。

**验收**
- 行右键出现菜单，与树右键视觉/交互一致
- 单击只改变选中，不产生新标签
- 双击 / Enter 打开条目页
- Shift / Ctrl 多选行为不变

---

#### BUG-07 窄面板 + 多标签时标题被压成 0 【复现】

**现象**
在 250px 宽的左分屏里开 7 个标签：每个标签只剩「图标 + ×」，**标题完全消失**，用户无法分辨标签内容。

**根因**
`render_pane_tab_bar`（`src/app.rs:18487`）：

```rust
.flex_1()
.min_w(px(0.))       // :18579 允许压到 0
.max_w(px(220.))     // :18580
...
let dense = tabs.len() > 7;   // :18561 —— 用「标签数量」判断拥挤
```

判断拥挤用的是**数量阈值**，而真正的约束是**每个标签的可用宽度**。7 个标签在某些宽度下已经挤爆，但 `dense` 仍为 false，于是每个标签都保留 `×`，标题被挤没。

**修复方案**

按可用宽度决定密度（与 Chrome/Zed 一致）：

```rust
// 在 strip 的 on_children_prepainted 里已有测量，顺带把可用宽度存进 state
let per_tab = (strip_width - 新建按钮宽) / tabs.len().max(1) as f32;
let compact = per_tab < 88.0;          // 标题 < 约 6 字就进紧凑模式
```

紧凑模式下：
- 隐藏非活跃标签的 `×`（现在的 `dense` 逻辑）
- 给标题 `min_w(px(24.))`，并用 `truncate` 而非压缩到 0
- 标签 `flex_shrink_0` + 整条 `overflow_scroll()`（横向滚动条或滚轮滚动），保证永远能看清

**验收**
- 250px 面板 + 10 个标签：每个标签至少显示图标 + 若干字，可横向滚动
- 宽面板 + 3 个标签：行为与现在一致
- 活跃标签的关闭按钮始终可见

---

#### BUG-08 「+ 新建标签」与顶栏 Logo 行为不一致 【静态】

**根因**
顶栏 Logo 走 `open_home_tab`（`src/app.rs:3677`，**有去重**：已存在 Home 就激活）；标签栏 `+` 直接 push（`src/app.rs:18800`），**不去重**，可以产生多个 `PageKind::Home` 标签。

**修复**
`+` 改为调用 `open_home_tab(cx)`（或打开一个「新标签选择页」：总览 / Agent / 浏览器 / 书签，与主页上的卡片一致）。从产品角度，后者更好——`+` 的语义应该是「新标签」，而不是又一个主页。

**验收**：连点 `+` 5 次，不产生重复的同一页面标签。

---

#### BUG-09 论文工作区「缩小」按钮图标缺失，按钮不可见 【静态】

**根因**
`src/ui/paper_workspace.rs:3632` 使用 `ui::icon("minus", 10., ..)`，但 `assets/icons/` 下**没有 `minus.svg`**（只有 `plus.svg`）。`ui::icon`（`src/ui/widgets.rs:36`）用 `svg().path("icons/{name}.svg")`，找不到资源时静默渲染空白。

于是 PDF 参考区的「放大 +」有图标、「缩小 −」是一个**看不见的空按钮**。

**修复**
1. 补 `assets/icons/minus.svg`（1 条水平线，与 `plus.svg` 同风格）。
2. 加防呆：在 `ui::icon` 旁提供一个 `debug_assert!` 版校验，或在构建期（`build.rs`）扫描源码里所有 `icon("...")` 字面量并与 `assets/icons/*.svg` 求差集，缺一个就编译失败。**这是根治**——本次审计靠一次性脚本才发现的。

**验收**：PDF 参考区缩放按钮可见；`cargo build` 在缺图标时失败并给出图标名。

---

#### BUG-10 窄分屏下总览表格不自适应 【复现】

**现象**
分屏后左面板宽度 < 600px 时：表头只露出「标题/作者/类型」和被切一半的「标签」，`列` 按钮和「排序 · 添加时间」被推出视口；行内文字全部变成省略号。表的自适应只做「撑满宽屏」，不做「窄屏收缩」。

**根因**
`overview_columns`（`src/app.rs:27539`）只有拉伸分支：

```rust
if available > natural + 0.5 { /* 按比例放大 */ }
// 没有 available < natural 的分支
```

`effective_column_width`（`:27562`）只设了最小宽度下限，没有上限/隐藏策略。

**修复方案（推荐：断点隐藏低优先级列 + 标题列可伸缩）**

```rust
fn overview_columns(columns: &[ColumnState], available: f32) -> Vec<ColumnState> {
    // 1) 按优先级与断点决定可见列
    //    < 760px: 只留 标题 + 年份（+ 标签 if > 900）
    //    < 560px: 只留 标题
    // 2) 标题列 flex 吃掉剩余宽度（min 160），其余列用 effective_column_width
    // 3) 只有在 available > natural 时才按现有逻辑等比拉伸
}
```

列的优先级建议由 `CORE_COLUMNS` 增加一个 `priority: u8` 字段声明，而不是在渲染处写 if。

**验收**
- 400px 面板：只显示标题列，文字可读，没有半截表头
- 900px：标题 + 作者 + 年份
- 1400px 以上：与现在一致
- `列` 按钮始终可见（它是恢复列的入口，不能跟着滚出视口——建议把工具条挪到不滚动的一层）

---

#### BUG-11 命令面板的快捷键标注是硬编码，用户改键后不同步 【静态】

**根因**
`COMMANDS`（`src/app.rs:2459` 起）每条自带 `shortcut: "Ctrl R"` 之类的静态字符串；而快捷键实际由 `ShortcutAction` + `apply_shortcut_bindings`（`:1447`）动态绑定，标签由 `shortcut_label`（`:12199`）生成。两套来源，用户改键后面板仍显示旧值。

**修复**
`Command` 增加 `shortcut_action: Option<ShortcutAction>` 字段，渲染时用 `self.shortcut_label(action, os)`；没有对应 `ShortcutAction` 的命令（如「打开书库文件夹」）留空。

顺带：`CommandAction::ToggleDetails` 现在的文案是「显示或隐藏 Agent 侧边栏」，但对应的是 `toggle_agent_tab`——文案与行为已一致，仅需确认中文名不要再写成「详情面板」（`toggle_details` 是遗留命名，建议重命名为 `ToggleAgentPanel`）。

**验收**：在设置里把「命令面板」改成 `Ctrl+Alt+K`，重新打开面板显示新组合键。

---

### P2 — 一致性与打磨

#### BUG-12 搜索下拉最后一行被裁成半行、计数贴边无单位 【复现】
面板 `max_h(430)`（`src/app.rs:22951`），行高固定导致最后一行被滚动区切成半行，观感像「渲染坏了」。头部右侧只显示 `80`，没有「条」或单位，还紧贴边框。
**修复**：滚动区上下加 `py(px(4.))`，行高与容器高度取整（`h = floor(可用高度 / row_h) * row_h`）；计数改为 `80 条结果` / `80 RESULTS`，右侧留 `pr(px(12.))`。

#### BUG-13 命令面板每行都重复同一个 ⌘ 图标 【复现】
`src/app.rs:27260` 每行 `.child(ui::icon("command", 13., ..))`，14 行一模一样的图标，无信息量、占宽度。
**修复**：删掉行内图标；若要保留视觉节奏，改为按命令分组（视图/编辑/Agent/设置）显示分组标题。

#### BUG-14 论文库空状态用 `code` 图标 【复现】
`render_papers_empty_state`（`src/app.rs:14653`）用 `ui::icon("code", ..)`，语义应为「空文件夹/空文档」。建议 `folder-open` 或新增 `empty.svg`。

#### BUG-15 总览表头最后一列仍画右边框 【静态】
`render_table_header`（`src/app.rs:19296`）对每个 `cell` 无条件 `.border_r_1()`，最后一列会在表格右端多一条竖线。改为 `if !last { border_r_1() }`。

#### BUG-16 横向滚动条压住最后一行 【复现】
横向滚动条是 `.absolute().bottom_0()`（`src/app.rs:19259` 附近）覆盖在列表之上，`ScrollbarMode::Always`，列表没有底部留白，最后一行会被压住。
**修复**：列表容器加 `pb(px(Scrollbar::width()))`，或把横向滚动条放进 flex 流（`flex_shrink_0`）而不是 absolute。

#### BUG-17 列宽拖拽热区只有 6px，边界像素点不动 【复现】
`src/app.rs:19332` 的热区 `w(px(6.))`；实机中点在 `x=525`（列边界那一像素）时拖拽无反应，退到 `x=521` 才生效。
**修复**：热区扩到 9~10px 并允许与相邻列重叠（`absolute` + `left(-5px)`），或把 cursor 区域改为 `w(px(8.)).left(-px(1.))`。

#### BUG-18 TextInput 缺常用编辑键 【静态】
`src/ui/text_input.rs:39-57` 只绑了 `backspace/delete/left/right/shift-left/shift-right/ctrl/cmd-a,c,v,x/home/end`。缺：
- `ctrl-backspace` / `ctrl-delete`（按词删除）
- `ctrl-left` / `ctrl-right`（按词移动）
- `shift-home` / `shift-end`
- `ctrl-z` / `ctrl-shift-z`（撤销/重做，目前整个输入框没有 undo 栈）

对一个以「标题、作者、DOI、路径」为主的文献工具，按词编辑是高频操作。建议补前 6 个（成本低）；撤销栈可以后续做（需要 `Vec<(String, Range<usize>)>` 快照）。

#### BUG-19 选择变化会滚动所有面板的列表 【静态】
`select_relative`（`src/app.rs:7511`）与 `select_item`（`:7525`）对 `self.overview_list_scrolls.values()` 全量 `scroll_to_item`。多面板/多总览标签时会把不相干的面板一起滚走。
**修复**：只对**当前活跃面板的活跃总览标签**操作：`self.active_tab` → `overview_list_scrolls.get(&id)`。

#### BUG-20 没有单实例保护 【静态 + 观察】
审计期间发现同一个 exe 可同时运行两个进程（本次是两个不同书库）。代码里没有任何互斥/单实例检测——同一书库被两个进程同时打开时，`library.sqlite` 与条目目录没有锁保护，存在数据损坏风险。
**修复**：`CreateMutexW("Global\\OpenLiterature-<hash(library_root)>")`（这段代码已有 windows 依赖），抢占失败则把已有窗口提到前台并退出；或者退一步，在 SQLite 连接上开 `PRAGMA locking_mode` 并保证写操作短事务。

#### BUG-21 渲染期间改状态并 self-notify（测量-重绘循环） 【静态】
三处「先测再画」：顶栏菜单宽度（`src/app.rs:12320`）、总览表格宽度（`:19060`）、标签接缝（`:18700`）。都在 `on_children_prepainted` 或 `render` 里写状态后 `cx.notify()`，等于强制多画一帧。虽有 0.5px / 0.05px 的 epsilon 兜底，但任何亚像素抖动都会变成持续重绘（CPU 常驻）。
**修复**：抽一个 `Measured<T>` 帮助类型，统一做「量化 + 阈值 + 只在跨越阈值时 notify」，例如把宽度按 0.5px 量化后再比较。

#### BUG-22 拖拽在手势过程中被意外取消 【静态】
`work_mouse_move`（`src/app.rs:18851`）开头：

```rust
if event.pressed_button != Some(MouseButton::Left) {
    self.split_drag.take(); self.tab_drag.take();   // 直接放弃拖拽
}
```

注释说明这是为了 macOS 三指拖拽收不到 mouse-up 的兜底，但副作用是：只要有一帧 `pressed_button` 为 `None`（部分平台/注入式输入会这样），拖拽就被打断且不会生效。建议改成「离开窗口时」或「lose_focus 时」清理，或者对 `None` 加一个宽限期（例如距上次按下 > 2 帧才放弃）。

---

### P3 — 打磨

- **BUG-23 无障碍缺失**：实机 AX 树只有 7 个元素（整个应用对屏幕阅读器/UI 自动化不可见）。gpui 0.3 已提供 `ElementRole` / `accessibility` 支持，建议至少给顶栏按钮、标签、表格行、对话框按钮补 role + label。这同时是**未来做 UI 回归自动化测试的前提**。
- **BUG-24 图标名来自用户配置且无回退**：`online_sources` 的 `source.icon` 直接进 `ui::icon`，用户写错名字就是空白；建议校验 + 回退到 `globe`。
- **BUG-25 顶栏菜单无键盘可达**：菜单只能鼠标点，没有 `Alt`/`F10` 激活、没有方向键在菜单项间移动、菜单项没有字母加速键。建议给 `TopMenu` 加 `on_key_down` 导航。

---

## 3. 设计不合理之处（结构性）

### DES-01 一个 29000 行的 view 文件
`src/app.rs` 29164 行，`OpenLiterature` 单结构体 200+ 字段，`render_*` 方法 70+ 个。所有页面、弹层、菜单、业务动作都挤在一个 impl 里，直接后果就是本次审计里的多处「清单漂移」（BUG-04/05、BUG-12/16 都是同一份知识复制多份后走样）。

**建议拆分（按依赖顺序，可增量）**

```
src/app.rs                  // run() / StartupOptions / 根 view 组装（目标 <3000 行）
src/shell/top_bar.rs        // 顶栏 + 菜单
src/shell/tab_bar.rs        // 标签栏 + 拖拽
src/shell/sidebar.rs        // 文件树 + 论文树
src/shell/palette.rs        // 命令面板 / 快速打开
src/shell/search.rs         // 顶栏搜索 + 下拉
src/shell/overlays.rs       // Overlay 状态机 + 通用 modal 容器
src/pages/library.rs        // 总览表格
src/pages/item.rs           // 条目页
```

### DES-02 每标签状态用 `HashMap<tab_id, _>` 旁挂
`overview_list_scrolls` / `overview_table_scrolls` / `overview_table_widths` / `item_detail_scrolls` / `browser_titles` 都是按 tab id 旁挂的 HashMap，`close_tab_inner`（`:5665`）需要逐个手工 `remove`——**漏一个就是内存泄漏 + 状态错配**。
建议把「每标签状态」塞进 `Tab` 结构体本身（`scroll: UniformListScrollHandle` 等），标签消失状态自然消失，`close_tab_inner` 里那 3 行 `remove` 也可以删掉。

### DES-03 三个入口的「打开」语义不一致
- 文件树单击条目 → 开条目页（`open_item_tab`，有去重）
- 总览行单击 → 开条目页（有去重，但每点一行就是一个标签）
- 搜索下拉 `Enter` → 开条目页（`quick_open`）
- 首页卡片点击 → 开对应页

建议统一成一份「导航意图」表：`NavIntent { Focus, OpenHere, OpenInBackground, OpenInNewPane }`，所有入口都调 `navigate(intent, target)`，把 modifier 键（Ctrl/Shift/Cmd+Click）的语义也统一（Ctrl+Click = 后台新标签、Shift+Click = 新面板）。

### DES-04 顶栏搜索与总览过滤是两套状态
`refilter`（`src/app.rs:7459`）里明确写着「The titlebar search is global and no longer filters the overview」。但从界面看，搜索框就在总览工具条旁边、形状像一个过滤器；关闭下拉后**输入的文字仍然留在框里**，而列表并未被过滤——用户会误以为「搜了但没效果」。

**建议（三选一，别再维持现状）**
1. 搜索框移出总览工具条，放到右侧成独立区域（如现在的搜索胶囊样式），并在框内加 `全局` 前缀标签；
2. 关闭下拉时清空搜索框（最简单的止血）；
3. 让搜索同时驱动总览过滤（回到旧行为，但要处理好「过滤后选中项消失」）。

### DES-05 魔法数字散落
举例：`label_width = sidebar_width - 57. - depth*16.`（`:17483`）、`reserve_right = 224. + 140.`（`:12379`）、`dense = tabs.len() > 7`（`:18561`）、`distance < span * 0.28`（`:18844`）、`0.12..0.88` 分屏夹取。这些是「布局契约」，应集中到 `theme.rs` 里的常量并加注释说明推导。

### DES-06 破坏性操作的一致性
「删除」有确认框 + 回收站；「重命名」「移动（拖拽）」没有确认也没有 undo。移动是把文件搬走，误拖一次整篇论文就换位置了。
**建议**：拖拽移动后给一条可撤销 toast（「已移动到 X · 撤销」），或者干脆按 Zotero 习惯禁止跨条目拖文件。

### DES-07 命令面板没覆盖常用动作
主题切换（`Ctrl+Shift+T`）、语言切换（`Ctrl+Shift+L`）、收藏、导入 Overleaf、同步等都没有进 `COMMANDS`。命令面板应是「所有动作的入口」，否则用户不知道有哪些能力。

---

## 4. 修复路线图

按「先止血、再收敛、后拆分」推进，每个里程碑可独立验收、独立发布。

### M1 · 止血（1 个 PR，约 1~2 天）
目标：消除阻断级问题，不动结构。

| 项 | 内容 |
| --- | --- |
| BUG-01 | 删除框 Esc/Enter（`dismiss` + `ConfirmDelete` action） |
| BUG-02 | 命令面板 `results` 加 `flex_1 + min_h(0) + overflow_scroll + track_scroll` |
| BUG-03 | `close_palette` 不再调用 `focus_search`，拆出 `focus_search_input` |
| BUG-09 | 补 `minus.svg` + `build.rs` 图标名校验 |
| BUG-05 | `dismiss` 补 `get_translation_menu` 分支 |

验收：本文档 BUG-01/02/03/05/09 的验收条目全绿。

### M2 · 弹层收敛（1~2 个 PR，约 3 天）
目标：把「谁能开、谁能关、谁遮谁」收敛到一处。

1. 引入 `Overlay` 枚举 + `open_overlay` / `close_overlay` / `overlay_kind()`。
2. 把 `Render` 的 18 个 `if` 改成一次 `match`。
3. `dismiss`、`has_modal_overlay` 改为基于枚举实现（删掉两张手写清单）。
4. 抽 `modal_shell(panel, on_esc, on_enter)` 帮助函数，所有模态统一走它，杜绝「capture_key_down 挂在不聚焦的子树上」。
5. 清空 40 处手写互斥赋值。

验收：BUG-04 的验收条目全绿；新增弹层只需要改 2 个地方。

### M3 · 交互与布局（2 个 PR，约 4 天）
| 项 | 内容 |
| --- | --- |
| BUG-06 | 总览行右键菜单 + 单击选中/双击打开 |
| BUG-07 | 标签栏按可用宽度决定密度 + 最小标题宽 + 横向滚动 |
| BUG-08 | `+` 复用 `open_home_tab` 或改为新标签选择页 |
| BUG-10 | `overview_columns` 断点隐藏 + 标题列伸缩；工具条不随内容滚动 |
| BUG-17 | 列宽热区加宽到 9px |
| BUG-12/13/14/15/16 | 打磨项批量修 |
| BUG-19 | 滚动句柄按活跃标签定向 |
| BUG-11 | 命令面板快捷键动态化 |

验收：在 1440 / 1100 / 800 / 500px 四种宽度下逐页走查通过。

### M4 · 结构与可持续（持续）
1. 按 DES-01 拆文件（先拆 `overlays` 与 `pages/library`，收益最大、风险最小）。
2. 按 DES-02 把每标签状态搬进 `Tab`。
3. BUG-18 输入框键位补齐（可提前到 M3）。
4. BUG-20 单实例锁；BUG-21 测量收敛；BUG-22 拖拽兜底。
5. BUG-23 无障碍 role/label（同时打开 UI 自动化测试的口子）。

---

## 5. 回归清单（发版前手测）

**外壳**
- [ ] 顶栏 7 个菜单逐个点开：内容与标签一一对应，Esc / 点空白 / 再点标签都能关
- [ ] 顶栏 Logo → 主页；连点 5 次不产生重复标签
- [ ] 搜索胶囊：Ctrl+F 展开、输入即搜、↑↓ 选择、Enter 打开、Esc 关闭
- [ ] 窗口最大化/还原/最小化/关闭；标题栏拖拽区不与按钮冲突

**标签与分屏**
- [ ] 拖拽标签到边缘分屏（上下左右），拖回合并
- [ ] 分屏边界拖拽 12%~88% 夹取正常
- [ ] 窄面板 + 多标签：标题可读，可横向滚动
- [ ] 中键关闭、右键菜单、Shift+关闭右侧
- [ ] 关闭全部标签后焦点回到根，不弹搜索下拉

**文件树 / 总览**
- [ ] 树节点单击展开/收起、Shift/Ctrl 多选、拖拽移动、右键菜单全项
- [ ] 总览四档宽度：列自适应正确，`列` 按钮始终可见
- [ ] 列宽拖拽：能抓住、能持久化、重启后保持
- [ ] 行：单击选中、双击打开、右键菜单、标签列点筛选
- [ ] 横向滚动条不遮挡最后一行

**弹层**
- [ ] 任意两个下拉不会同时出现（穷举组合）
- [ ] 删除框：Esc 取消 / Enter 确认 / 点遮罩取消
- [ ] 新建条目、导入、文件对话框：Esc 取消、Enter 确认、输入框聚焦
- [ ] 在浏览器 / 在线文献库（原生 webview）页面上打开任意下拉不被遮挡

**数据安全**
- [ ] 同一书库启动第二个实例被拦截（或明确提示）
- [ ] 删除 → 回收站 → 恢复 → 内容完整
- [ ] 拖拽移动文件后，条目仍能打开

---

## 6. 附录：本次审计的可复用工具

- 像素测量：`Documents/ol-ui-audit/scan.py`（按行/列扫描文字与容器边界，用于把「目测坐标」变成「实测坐标」）
- 图标名一致性检查（建议直接进 `build.rs`）：

```bash
comm -23 \
  <(grep -rhoE '(ui::)?icon\("[a-z0-9-]+"' src/ | sed -E 's/.*icon\("//; s/"$//' | sort -u) \
  <(find assets/icons -name '*.svg' | sed 's#.*/##; s/\.svg//' | sort -u)
```

- 截图比对（验证遮罩/透明层是否真的生效）：

```python
from PIL import Image
a = Image.open("before.png").convert("RGB"); b = Image.open("after.png").convert("RGB")
print(a.getpixel((700,700)), b.getpixel((700,700)))   # 例：(248,248,250) → (150,150,150) 说明遮罩有效
```

- 启动隔离书库（不动真实数据）：

```bash
openliterature.exe --library C:\Users\icepa\Documents\ol-ui-audit
```
