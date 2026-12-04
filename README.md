# LitHub 文献总库

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/rust-1.80%2B-orange)
![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey)

**一个项目 = 一个文件夹 = 一个 SQLite 库。**

把「检索 → 去重 → 筛选 → 下载 → 解析 → 打标 / 抽取」这条文献流水线的产物，收进一个可查询、可复现的本地库：谁下的、从哪来、缺什么、每篇为什么被纳入，都留在库里，而不是散落在 Excel、文件名和聊天记录里。

CLI、HTTP 管理页、MCP 三种入口共用同一份实现：人可以直接看，agent 可以直接读写。

## 30 秒上手

```powershell
git clone https://github.com/LeLiu-GeoAI/lithub.git
cd lithub
cargo build --release

# 建库 + 起管理页
.\target\release\lithub.exe --data-dir D:\LitHub new-project --name "我的文献库"
.\target\release\lithub.exe --data-dir D:\LitHub serve --port 8765
# 浏览器打开 http://127.0.0.1:8765/
```

没有 Node、没有 Docker、没有外部数据库——一个 6MB 的 exe，加一个文件夹。

## 它解决什么

| 问题 | 没有它的时候 | LitHub 的做法 |
| --- | --- | --- |
| 这批文献怎么来的 | 检索式记在便签里，命中数隔周就对不上 | `search_runs` 记库 / 检索式 / 日期 / 命中 / 取回，PRISMA 漏斗可从库里复现 |
| 还缺哪些 PDF | `ls` 比对、Excel 打勾 | `overview` 直接给缺口，`--missing pdf` 列出待办 |
| 同一篇文献多种标注 | 一个标签栏装不下，重跑互相覆盖 | 标注按 `kind` 分目的并存（`tag.relevance`、`screen.status`、`extract.dataset`），互不踩踏 |
| 子库是什么 | 靠项目名猜 | 每个标签带 `note`，项目 README 自动渲染 |
| agent 读写 | 没有 API，只能直接改数据库 | CLI / HTTP / MCP 三条路，都受同一份约束 |

### 和 Zotero、和「一个文件夹 + Excel」

| | Zotero | 文件夹 + Excel | LitHub |
| --- | --- | --- | --- |
| 条目管理、引用 | 强 | 无 | 够用（元数据 + DOI/arXiv） |
| 检索过程留痕 | 弱 | 手工 | 一等记录 `search_runs` |
| 缺口视图 | 靠插件 | 手工比对 | 内置 `overview` / `--missing` |
| 多目的标注 | 标签只有一层 | 多列容易互相覆盖 | `annotations` 按 kind 并存，可注册 schema 校验 |
| agent 直接读写 | 无 | 无 | CLI / HTTP / MCP |
| 数据归属 | 库 + 附件目录 | 文件 | 每个项目一个 `project.db`，复制文件夹即备份 |

Zotero 更适合「读文献、写引用」；LitHub 更适合「批量处理文献、把过程留成可审计的数据」。两者不冲突——文献的最终归宿仍然可以是 Zotero。

**它不是**：文献阅读器、PDF 标注工具、下载器、解析器、模型推理框架。这些各用各的工具，LitHub 只负责把结果收好。

## 设计取舍

| 决定 | 原因 |
| --- | --- |
| 一个项目 = 一个文件夹 = 一个 `project.db` | 项目间零共享，跨项目不会出现"归类歧义"；复制文件夹就是备份 |
| 只存产物与元数据，不做调度 | 下载、解析、模型推理各有各的工具链，中枢硬编码流程只会变僵 |
| 类别是平铺标签（多对多，无层级） | 一篇文献同时属于"急性效应"和"多污染物交互"是常态，树状分类必然打架 |
| 标注按 `kind` 分目的，互不覆盖 | `tag.relevance`、`screen.status`、`extract.dataset` 各写各的，重跑不互相踩 |
| 说明由数据生成，不是手写文档 | `README.md` 由 `description` + 标签 `note` + 实时统计渲染，永远和库内一致 |
| 检索过程是一等记录 | `search_runs` 记库/检索式/日期/命中/取回，PRISMA 漏斗能从库里复现 |

## 数据目录

数据目录优先级：`--data-dir` > 环境变量 `LITHUB_DATA_DIR` > `%LOCALAPPDATA%\LitHub`。不同数据目录 = 完全不同的库。

```
<data-dir>/
  projects/<project_id>/
    project.db            本项目独享数据库
    README.md             由项目数据生成的说明（只读，勿手改）
    papers/<paper_id>/
      source.pdf
      content.md          MinerU / 其他解析器产出的 Markdown
      images/*.jpg
  _trash/                 删除的项目先移到这里
```

## 数据模型

每个 `project.db` 七张表，全部随项目走：

| 表 | 装什么 |
| --- | --- |
| `project` | 项目名、`description`（总库说明） |
| `papers` | 元数据（DOI/arXiv/标题/年份/作者/摘要/期刊/`source`/`source_meta_json`）+ `pdf_path` / `md_path` / 归档标记 |
| `categories` | 标签（子库）：`name` + `note`（这个子库装什么、边界在哪） |
| `paper_categories` | 论文 × 标签，多对多 |
| `annotations` | 论文 × 标注目的（`kind`）= 一行；`values_json` + `model`，同 kind 重写即覆盖 |
| `schemas` | 每种 `kind` 的字段约定（可选），注册后写入按最新版校验，不合规返回 `422 SCHEMA_MISMATCH` |
| `search_runs` | 检索留痕：`name` / `database` / `query` / `executed_at` / `hits` / `retrieved` / `note` |

约束：PDF ≥1000 字节且以 `%PDF-` 开头；Markdown 必须 UTF-8；图片 jpg/jpeg/png/webp/gif/bmp ≤20MB；单次 HTTP 请求体上限 128MB。

## 三种入口

同一份 `Hub` 实现，CLI / HTTP / MCP 只是三张皮。

### CLI

| 命令 | 作用 |
| --- | --- |
| `serve --port 8765` | HTTP 服务 + 管理页 |
| `mcp` | MCP stdio 服务 |
| `projects` | 列出全部项目 |
| `new-project --name --description` | 新建项目 |
| `update-project --project [--name] [--description]` | 改项目名 / 改总库说明（可只给一个） |
| `overview --project` | 概览与缺口统计 |
| `papers --project [--q --category --missing --has --annotation --missing-annotation --uncategorized --partial --venue --year-from --year-to --order --limit --offset]` | 文献列表 |
| `paper --project <id> [--markdown]` | 单篇详情 |
| `import --project --file [--source --category --overwrite]` | 导入检索结果（JSON 数组或 `{items:[...]}`） |
| `attach --project <id> --kind pdf\|markdown\|image\|<kind> --file` | 写回产物与标注 |
| `schema --project --file` | 注册标注字段约定 |
| `annotations --project` | 项目里出现过的标注目的与篇数 |
| `tags --project` | 标签（子库）列表：篇数与说明 |
| `new-tag --project --name [--note]` | 新建标签 |
| `update-tag --project --tag [--name] [--note]` | 改标签名 / 改子库说明（`--tag` 可写 ID 或名字） |
| `tag-papers --project --tag --papers id1,id2 [--mode add\|remove\|set]` | 给文献打 / 去标签 |
| `delete-tag --project --tag` | 删标签：只删标签与关联，文献本身不动 |
| `doctor --project [--fix]` | 一致性体检：库里的路径与磁盘对不上时列出来，`--fix` 顺手改库 |
| `guide --project` | 打印项目说明（按当前数据重新渲染） |
| `search-runs --project` / `add-search-run --project --name --database --query --executed-at --hits --retrieved --note` | 检索记录 |
| `update-search-run --project --run [--name --database --query --executed-at --hits --retrieved --note]` | 改一条检索记录（`--run` 可写 ID 或名称），只给要改的字段；HTTP `PATCH` 传 `null` 表示清空该项 |

### HTTP

前缀 `/api/v1/projects/{pid}`，常用端点：

```
GET    /overview
GET    /papers?missing=pdf&has=markdown&has_annotation=tag.relevance
               &category_id=<ID 或标签名>&year_from=2020&limit=50&offset=0
GET    /papers/{id}?max_chars=0
GET    /papers/{id}/file?kind=pdf|markdown
GET    /papers/{id}/path?kind=pdf|markdown      本地绝对路径
GET    /papers/{id}/images[/{name}]
PUT    /papers/{id}/pdf|markdown|images/{name}  原始字节
PUT    /papers/{id}/annotations/{kind}          {"values":{...},"model":"..."}
POST   /import                                  {"source":"...","items":[...]}
GET    /annotations ；GET/POST /categories ；PATCH /categories/{cid}
POST   /papers/assign                           {"paper_ids": [], "category_ids": [ID 或名字], "mode": "add|remove|set"}
GET/POST /search-runs ；PATCH /search-runs/{rid}（只给要改的字段）；DELETE /search-runs/{rid}
GET/POST /schemas
PATCH  /projects/{pid}                          {"name": "...", "description": "..."}  两者可只给一个
PATCH  /categories/{cid}                        {"name": "...", "note": "..."}         两者可只给一个
GET    /doctor                                  一致性体检（只读）
POST   /doctor                                  {"fix": true} 按 papers/<id>/ 下的实际文件改库
GET    /guide                                   项目说明（实时渲染）
```

另有 `GET /api/v1/health`、`GET /api/v1/projects`、`DELETE /api/v1/projects/{pid}`（连同文件夹移入 `_trash/`）。

### MCP

```json
{
  "mcpServers": {
    "lithub": {
      "command": "<repo>/target/release/lithub.exe",
      "args": ["--data-dir", "<data-dir>", "mcp"]
    }
  }
}
```

23 个工具：`hub_projects`、`hub_create_project`、`hub_update_project`、`hub_overview`、`hub_guide`、`hub_doctor`、`hub_find_papers`、`hub_paper`、`hub_read_markdown`、`hub_file_path`、`hub_images`、`hub_import`、`hub_write_annotation`、`hub_attach`、`hub_attach_image`、`hub_annotations`、`hub_search_runs`、`hub_add_search_run`、`hub_update_search_run`、`hub_tags`、`hub_create_tag`、`hub_update_tag`、`hub_assign_tags`。

## 项目说明是数据，不是文档

`README.md` 由 `src/guide.rs` 渲染，模板在 `web/project-guide.md`，输入是：

- `project.description` —— 总库说明（研究问题 / 检索过程 / 筛选口径 / 子库含义 / 已知缺口）；
- 每个 `categories.note` —— 这个子库装什么、对应哪条检索集、用途、不装什么；
- 实时统计 —— 总数、有 PDF、已解析、缺口、归档、标签数；
- `papers.source` 分布、`annotations` 分布、`search_runs` 检索表。

触发重建的时机：项目创建/改名、标签增删改、导入文献、分配标签；`GET /guide` 每次都按当前数据重渲染。文件仍设为只读，**改说明请改 `description` / `note`，不要手改 README**（下次渲染会被覆盖）。

## 库和磁盘对不上时

老项目常见两种烂账：路径记的是迁移前的 `D:\old\...`，文件其实好端端躺在 `papers/<id>/`；或者文件在、库里没记（手工拷贝、解析中断）。这类问题最坑的地方是：按记录判断「有没有 PDF」会误报，而文件本身是好的。

`doctor` 只做一件事——把「记录」和「磁盘」对齐：

| 判定 | 含义 | `--fix` 会做什么 |
| --- | --- | --- |
| `stale_path` | 记录的文件不存在，但 `papers/<id>/` 下有 | 把记录改成实际路径 |
| `unrecorded_file` | 文件在，库里没记 | 补上记录 |
| `missing_file` | 记录有、文件确实没了 | 只报告，不删记录 |
| `orphan_dir` | 目录在，库里没有这篇文献 | 只报告，不删文件 |
| `path_separators` | 文件能找到，但路径混用 `/` 和 `\` | 改写成同一个原生路径 |

```
lithub doctor --project prj_xxx          # 只报告；有问题时退出码 2
lithub doctor --project prj_xxx --fix    # 按 papers/<id>/ 下的实际文件改库
```

HTTP 用 `GET /doctor` / `POST /doctor {"fix":true}`，管理页侧栏有「一致性体检」，MCP 是 `hub_doctor`。它永远不动文件内容，只改数据库里的路径记录。

## 检索到的文献 ≠ 最终纳入的文献

系统评价最容易糊掉的一处。建议落成四层，而不是只存一个"文献库"：

| 层 | 存什么 | 在 LitHub 里怎么表达 |
| --- | --- | --- |
| 1. 检索记录 | 一次检索：库、检索式、日期、命中、取回 | `search_runs` |
| 2. 候选池 | 去重后的全部命中（可只存元数据） | `papers`，`source = "search: PubMed s03 / 2026-11-28"` |
| 3. 筛选决定 | 每篇纳入/排除及原因、阶段 | 标注 `screen.status` / `screen.reason` / `screen.stage` |
| 4. 纳入子库 | 最终纳入并按用途分组 | `categories`，只给 `included` 打标签 |

原则：候选池与纳入集不相加（漏斗上下层）；子库只装纳入文献；只存纳入集时，漏斗数字必须写进 `description` 或 `search_runs.note`，否则 PRISMA 无法从库内复现；同一个数字只在一个地方定义。

### 管理页里的检索记录面板

侧栏「检索记录」是 `search_runs` 的可编辑视图：新增一条、原地改命中数/日期、补上后来才找到的检索式、删掉记错的一行。长检索式默认折叠成一行，点开看原文。清空某个输入框表示**把该字段清成空**（不是「不改」），数字填错也能抹掉；保存后 `README.md` 的「检索记录」与「检索式」两节立刻重算。直接访问 `http://127.0.0.1:8765/#runs` 可打开这个面板。

命令行与 HTTP 的语义一致：只给要改的字段；HTTP `PATCH` 里显式传 `null` 即清空。

## Agent Skill

`skills/lithub/SKILL.md` 是给 agent 用的技能说明，覆盖：先写说明再入库、标签 `note` 模板、检索 vs 纳入四层、推荐工作流、说明质量检查清单、反模式、CLI/HTTP 速查。**这是 skill 的唯一真源。**

安装到 WorkBuddy / Trae 的技能目录：

```powershell
.\scripts\install-skill.ps1 -Target "$env:USERPROFILE\.skills-manager\skills\lithub"
```

脚本做三件事：`cargo build --release` → 复制 `lithub.exe` 到 `<target>\bin\` → 复制 `SKILL.md` 到 `<target>\`。

## 仓库结构

```
lithub/
  src/
    api.rs        axum 路由与 handler
    cli.rs        clap 命令
    db.rs         建表与连接（每项目一个库）
    guide.rs      项目说明渲染
    mcp.rs        MCP stdio 服务与 23 个工具
    model.rs      请求/响应结构
    service.rs    全部业务逻辑（Hub）
  web/
    index.html    管理页（单文件，无构建）
    project-guide.md  说明模板
  skills/lithub/SKILL.md   agent 技能
  scripts/install-skill.ps1   构建 + 分发到技能目录
  scripts/smoke.py            CLI / HTTP / MCP 冒烟测试（临时库，不碰真实数据）
```

## 构建

需要 Rust 1.80+（edition 2021，axum 0.8）。`rusqlite` 开了 `bundled`，不需要系统装 SQLite。

改完代码跑一遍冒烟测试：它在临时目录里建库，跑完就丢，不碰真实数据。

```bash
cargo build --release
python scripts/smoke.py     # 66 项断言，覆盖 CLI / HTTP / MCP 三条入口
```

```powershell
cargo build --release   # 产物：target\release\lithub.exe
```

目前没有单元测试，验证路径是 `new-project` → `import` → `attach` → `GET /guide` 走一遍，再加 `cargo clippy`。

## 已知限制

- 只提供 Windows x64 构建；其他平台自行 `cargo build --release`（Linux / macOS 应可直接编译）。
- 没有内置全文检索：`--q` 是标题/摘要的 `LIKE` 匹配，向量检索与 PDF 全文搜索留给下游。
- 没有多人协作机制：同一数据库多进程写靠 SQLite 的 WAL + `busy_timeout` 排队。管理页没有鉴权，只应绑在 `127.0.0.1`。
- 迁移过的老库可能残留指向旧路径的 `pdf_path` / `md_path`：先跑一次 `doctor --fix` 把记录对齐，别按字符串判断文件是否存在。

## 许可

[MIT](LICENSE) © 2026 Le Liu。

欢迎 issue 和 PR。提功能前建议先开 issue 说清使用场景——这个库的设计原则是「少做决定、多留证据」，加功能时也在守这条线。

## 变更

- **0.2.3** —— 管理页新增**检索记录面板**（侧栏「检索记录」，`#runs` 深链）：表格里新增、原地编辑、删除 `search_runs`，长检索式折叠显示；`PATCH /search-runs/{rid}` 现在能把单个字段**清空**（body 里给 `null`），填错的命中数/日期不必删了重记；`scripts/smoke.py` 补 7 项 HTTP 断言（共 73 项）。
- **0.2.2** —— 说明里补上**检索式原文**（`search_runs.query` 现在以代码块渲染，表格放不下的长式也有地方落）；新增 `update-search-run` / `PATCH /search-runs/{rid}` / `hub_update_search_run`（改命中数、补检索式不必删了重加，顺序不会乱）；`papers` 的 `--category` 与 `?category_id=` 现在都接受标签名（写错返回 400 并列出可用标签，不再静默返回空列表）；新增 `delete-tag`；`scripts/smoke.py` 覆盖 CLI / HTTP / MCP 三条入口 66 项断言。
- **0.2.1** —— 修正 `doctor` 计数口径（修复模式下的 `fixed` 与 `issue_count` 现在一致，孤儿目录不再重复计数）；`--data-dir` 的分隔符统一为原生形式，`doctor` 新增 `path_separators` 判定，用于清理历史上混写 `/` 与 `\` 的路径。
- **0.2.0** —— 一致性体检 `doctor`（CLI / HTTP / MCP / 管理页）；说明自动刷新：`attach`、写标注、改单篇后按数据重渲染 README（2 秒节流，命令退出前补齐）；`update-project` / `update-tag` 与 partial PATCH（可只改名字或只改说明）；CLI 补齐标签管理与列表筛选（`tags`、`new-tag`、`update-tag`、`tag-papers`、`--offset`、`--annotation` 等）；`pdf_path` 空串与 `NULL` 的判定统一。
- **0.1.0** —— 首版：项目隔离、CLI / HTTP / MCP 三入口、说明由数据生成、检索记录 `search_runs`。
