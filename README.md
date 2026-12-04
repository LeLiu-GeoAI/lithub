# LitHub 文献总库

> A local-first literature hub: one project = one folder = one SQLite database.

LitHub 是给「文献流水线」用的数据底座。检索、下载、解析、打标、数值抽取都由外部脚本或 agent 完成，成果统一写回这里。它只负责存取——不排队、不调度、不判断"齐套"，只回答三个问题：

1. **哪里有什么**：某个项目里有哪些文献、各自有没有 PDF / Markdown / 图片 / 标注；
2. **哪里缺什么**：缺 PDF、缺解析、缺某个标注目的的文献分别是哪些；
3. **这批文献是怎么来的**：做了哪些检索、命中多少、取回多少、每个子库装的是什么。

## 设计取舍

| 决定 | 原因 |
| --- | --- |
| 一个项目 = 一个文件夹 = 一个 `project.db` | 项目间零共享，跨项目不会出现"归类歧义"；复制文件夹就是备份 |
| 只存产物与元数据，不做调度 | 下载、解析、模型推理各有各的工具链，中枢硬编码流程只会变僵 |
| 类别是平铺标签（多对多，无层级） | 一篇文献同时属于"急性效应"和"多污染物交互"是常态，树状分类必然打架 |
| 标注按 `kind` 分目的，互不覆盖 | `tag.relevance`、`screen.status`、`extract.dataset` 各写各的，重跑不互相踩 |
| 说明由数据生成，不是手写文档 | `README.md` 由 `description` + 标签 `note` + 实时统计渲染，永远和库内一致 |
| 检索过程是一等记录 | `search_runs` 记库/检索式/日期/命中/取回，PRISMA 漏斗能从库里复现 |

## 快速开始

```powershell
# 构建（Windows x64；Rust 1.75+）
cargo build --release

# 新建项目（description 建议一次写全：研究问题 / 检索过程 / 筛选口径 / 子库 / 已知缺口）
.\target\release\lithub.exe --data-dir D:\LitHub new-project --name "城市-过敏 · 哮喘" --description "..."

# 起 HTTP 服务 + 管理页
.\target\release\lithub.exe --data-dir D:\LitHub serve --port 8765
# 浏览器打开 http://127.0.0.1:8765/

# 或者以 MCP（stdio）方式接入 agent
.\target\release\lithub.exe --data-dir D:\LitHub mcp
```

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
| `overview --project` | 概览与缺口统计 |
| `papers --project [--q --category --missing --has --limit]` | 文献列表 |
| `paper --project <id> [--markdown]` | 单篇详情 |
| `import --project --file [--source --category --overwrite]` | 导入检索结果（JSON 数组或 `{items:[...]}`） |
| `attach --project <id> --kind pdf\|markdown\|image\|<kind> --file` | 写回产物与标注 |
| `schema --project --file` | 注册标注字段约定 |
| `annotations --project` | 项目里出现过的标注目的与篇数 |
| `guide --project` | 打印项目说明（按当前数据重新渲染） |
| `search-runs --project` / `add-search-run --project --name --database --query --executed-at --hits --retrieved --note` | 检索记录 |

### HTTP

前缀 `/api/v1/projects/{pid}`，常用端点：

```
GET    /overview
GET    /papers?missing=pdf&has=markdown&has_annotation=tag.relevance
GET    /papers/{id}?max_chars=0
GET    /papers/{id}/file?kind=pdf|markdown
GET    /papers/{id}/path?kind=pdf|markdown      本地绝对路径
GET    /papers/{id}/images[/{name}]
PUT    /papers/{id}/pdf|markdown|images/{name}  原始字节
PUT    /papers/{id}/annotations/{kind}          {"values":{...},"model":"..."}
POST   /import                                  {"source":"...","items":[...]}
GET    /annotations ；GET/POST /categories ；PATCH /categories/{cid}
GET/POST /search-runs ；DELETE /search-runs/{rid}
GET/POST /schemas
PATCH  /projects/{pid}                          {"name":"...","description":"..."}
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

18 个工具：`hub_projects`、`hub_create_project`、`hub_overview`、`hub_find_papers`、`hub_paper`、`hub_read_markdown`、`hub_file_path`、`hub_images`、`hub_import`、`hub_write_annotation`、`hub_attach`、`hub_attach_image`、`hub_annotations`、`hub_search_runs`、`hub_add_search_run`、`hub_tags`、`hub_create_tag`、`hub_assign_tags`。

## 项目说明是数据，不是文档

`README.md` 由 `src/guide.rs` 渲染，模板在 `web/project-guide.md`，输入是：

- `project.description` —— 总库说明（研究问题 / 检索过程 / 筛选口径 / 子库含义 / 已知缺口）；
- 每个 `categories.note` —— 这个子库装什么、对应哪条检索集、用途、不装什么；
- 实时统计 —— 总数、有 PDF、已解析、缺口、归档、标签数；
- `papers.source` 分布、`annotations` 分布、`search_runs` 检索表。

触发重建的时机：项目创建/改名、标签增删改、导入文献、分配标签；`GET /guide` 每次都按当前数据重渲染。文件仍设为只读，**改说明请改 `description` / `note`，不要手改 README**（下次渲染会被覆盖）。

## 检索到的文献 ≠ 最终纳入的文献

系统评价最容易糊掉的一处。建议落成四层，而不是只存一个"文献库"：

| 层 | 存什么 | 在 LitHub 里怎么表达 |
| --- | --- | --- |
| 1. 检索记录 | 一次检索：库、检索式、日期、命中、取回 | `search_runs` |
| 2. 候选池 | 去重后的全部命中（可只存元数据） | `papers`，`source = "search: PubMed s03 / 2026-11-28"` |
| 3. 筛选决定 | 每篇纳入/排除及原因、阶段 | 标注 `screen.status` / `screen.reason` / `screen.stage` |
| 4. 纳入子库 | 最终纳入并按用途分组 | `categories`，只给 `included` 打标签 |

原则：候选池与纳入集不相加（漏斗上下层）；子库只装纳入文献；只存纳入集时，漏斗数字必须写进 `description` 或 `search_runs.note`，否则 PRISMA 无法从库内复现；同一个数字只在一个地方定义。

## Agent Skill

`skills/lithub/SKILL.md` 是给 agent 用的技能说明，覆盖：先写说明再入库、标签 `note` 模板、检索 vs 纳入四层、推荐工作流、说明质量检查清单、反模式、CLI/HTTP 速查。

安装到 WorkBuddy / Trae 的技能目录：

```powershell
# 构建并把二进制 + SKILL.md 一起装进技能目录
.\scripts\install-skill.ps1 -Target "$env:USERPROFILE\.skills-manager\skills\lithub"
```

脚本做三件事：`cargo build --release` → 复制 `lithub.exe` 到 `<target>\bin\` → 复制 `SKILL.md` 到 `<target>\`。

## 目录结构

```
lithub/
  src/
    api.rs        axum 路由与 handler
    cli.rs        clap 命令
    db.rs         建表与连接（每项目一个库）
    guide.rs      项目说明渲染
    mcp.rs        MCP stdio 服务与 18 个工具
    model.rs      请求/响应结构
    service.rs    全部业务逻辑（Hub）
  web/
    index.html    管理页（单文件，无构建）
    project-guide.md  说明模板
  skills/lithub/SKILL.md  agent 技能
  scripts/install-skill.ps1
```

## 已知限制

- 只提供 Windows x64 预编译二进制；其他平台自行 `cargo build --release`。
- 没有内置全文检索：`--q` 是标题/摘要的 `LIKE` 匹配，向量检索与 PDF 全文搜索留给下游。
- 没有并发写入保护之外的协作机制：同一数据库多进程写会靠 SQLite 的 WAL + busy_timeout 排队，不适合多人同时编辑。
- 迁移过的老库可能残留指向旧路径的 `pdf_path` / `md_path`，以 `papers/<id>/source.pdf` 实际落盘为准。

## 许可

代码未附许可文件，默认保留所有权利；需要开源协议时再补 `LICENSE`。
