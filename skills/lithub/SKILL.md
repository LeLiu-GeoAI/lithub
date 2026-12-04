---
name: lithub
description: 本地文献总库 LitHub。一个项目 = 一个文件夹 = 一个 SQLite 库；管理元数据、PDF、MinerU Markdown、图片、检索记录，以及任意多种目的的标注（annotation kind），按缺口查询并写回。技能内置 Windows x64 二进制 bin/lithub.exe，可起本地 HTTP 服务（含管理页）或以 MCP（stdio）方式接入 agent。适用于文献入库、检索过程留痕、按缺口补全、分类组织、批量导出等场景。
agent_created: true
---

# LitHub 文献总库

LitHub 是**只负责存取**的文献管理库：不排队、不调度、不判断“齐套”。它回答“哪里有什么、哪里缺什么、这批文献是怎么来的”，接受 agent 写回结果。

- 一个项目 = 一个文件夹 = 一个 `project.db`，项目之间完全隔离
- 一篇文献 = 元数据 + `pdf` + `markdown` + `images/` + 任意多种标注
- 类别只是标签（平铺、多对多），没有层级
- 标注按 `kind` 区分目的，例如 `tag.relevance`、`screen.status`、`extract.dataset`，互不覆盖
- 检索记录（search run）是项目级的一等记录：库、检索式、日期、命中/取回

## 目录

```
<技能目录>/
  SKILL.md
  bin/lithub.exe        Windows x64 二进制（Rust）
```

数据目录由 `--data-dir` 指定，优先级：`--data-dir` > 环境变量 `LITHUB_DATA_DIR` > 默认 `%LOCALAPPDATA%\LitHub`（Windows）。默认不会放在二进制旁边，也不会用启动时的工作目录。结构如下：

```
<data-dir>/
  projects/<project_id>/
    project.db          本项目独享数据库
    README.md           由项目数据生成的说明（只读；改 description/note 后重生成）
    papers/<paper_id>/
      source.pdf
      content.md
      images/*.jpg
  _trash/               删除的项目移到这里
```

## 两种用法

### 1. MCP（推荐给 agent）

在客户端配置里加：

```json
{
  "mcpServers": {
    "lithub": {
      "command": "<技能目录绝对路径>\\bin\\lithub.exe",
      "args": ["--data-dir", "<数据目录绝对路径>", "mcp"]
    }
  }
}
```

之后可直接调用 23 个工具：

| 用途 | 工具 |
| --- | --- |
| 项目 | `hub_projects`、`hub_create_project`、`hub_update_project` |
| 说明 | `hub_guide` |
| 概览 / 缺口 | `hub_overview`、`hub_find_papers` |
| 单篇 | `hub_paper`、`hub_read_markdown`、`hub_file_path`、`hub_images` |
| 写入 | `hub_import`、`hub_write_annotation`、`hub_attach`、`hub_attach_image` |
| 标注目的 | `hub_annotations` |
| 检索记录 | `hub_search_runs`、`hub_add_search_run`、`hub_update_search_run` |
| 标签 | `hub_tags`、`hub_create_tag`、`hub_update_tag`、`hub_assign_tags` |
| 体检 | `hub_doctor` |

### 2. HTTP + 管理页

```powershell
bin\lithub.exe --data-dir <数据目录> serve --port 8765
# 浏览器打开 http://127.0.0.1:8765/
```

管理页用于人工查看：项目、标签、指标卡、缺口筛选、文献详情（元数据 / PDF / 标注 / Markdown 含图片）、项目说明；侧栏「检索记录」可直接新增 / 编辑 / 删除 `search_runs`（清空输入框 = 清空该字段，保存后 README 的检索两节随即重算），`#runs` 深链可直接打开该面板。人工核对时用它，批量写入仍走 CLI / MCP。

## 先做对说明，再谈入库

项目说明不是可选的“文档工作”，它是**项目数据的一部分**。`GET /guide` 与 `papers/<pid>/README.md` 都由 `project.description`、每个标签的 `note`、实时统计、检索记录渲染而成；说明写得含混，README 就一定含混。

### 1）创建项目时必须给 `description`

`description` 至少覆盖下面 5 项，缺一项就算没写完：

1. **研究问题**：这个库服务于哪篇论文 / 哪个决策，边界是什么；
2. **检索过程**：用了哪些库、哪些检索式、检索日期、命中与取回数、去重后多少；
3. **筛选口径**：纳入/排除标准、分档规则、是否用 LLM 分类、分类体系；
4. **子库含义**：每个标签装什么、对应哪条检索集/purpose、在分析里干什么、不装什么；
5. **已知缺口**：哪些层不可用、哪些数字只是下限、哪些要人工复核。

模板：

```text
研究问题：气传致敏花粉与城市双重暴露 → 急性过敏性哮喘；服务于 Paper A。
检索过程：PubMed / Scopus / WoS + 中文库，13 个检索集，2026-11-28；
  PubMed 命中 27,257、取回 26,652；Scopus 7,045；WoS 3,063；跨集去重后 8,364 篇唯一论文。
筛选口径：概念过滤 + A/B/C 分档；只取 8 个目标 purpose 的 core+supporting；
  仅剔除纯真菌孢子；按支柱优先级去重。候选池 16,563 → 入集 12,444 → 唯一 8,364 → 本库 2,455。
子库：01 急性、02 队列、03 横断面、04 建模、05 植被源、06 监测、07 物候、08 负担、09 修饰、
  10 SR/MA 隔离区、11 叙述综述；每个标签的 note 写细。
已知缺口：s06 负担集偏弱；s12 景观集偏离；效应池是下限，进 Meta 前需回原文核对。
```

### 2）创建每个标签时必须给 `note`

`note` 要能让人不看别处就明白这个子库：

```text
装什么：短期花粉暴露与哮喘急诊/住院/症状/用药的原始研究（时间序列、病例交叉）。
对应：P5_asthma_effect；检索集 s03。
用途：主 Meta 的 RR/OR/IQR 与多污染物校正来源。
边界：不混入队列/横断面；不混入综述与 Meta。
```

### 3）说明随数据重生成，改说明就改字段

| 要做的事 | MCP | HTTP | CLI |
| --- | --- | --- | --- |
| 读当前说明 | `hub_guide` | `GET /guide` | `guide --project` |
| 改总库说明 | `hub_update_project` 的 `description` | `PATCH /projects/{pid}` | `update-project --description` |
| 改子库说明 | `hub_update_tag` 的 `note` | `PATCH /categories/{cid}` | `update-tag --note` |

- 三个入口都支持**只改一个字段**：`{"description": "..."}` 或 `{"note": "..."}`，不必回传原名字；两个字段都给空会返回 `400 EMPTY_PATCH`。
- 写回后 README 立即重建：`attach`、写标注、改单篇、标签增删改、导入、分配标签都会触发（高频写入 2 秒节流，CLI 退出前补齐；需要立即可见就读一次 `hub_guide`）。
- `README.md` 是**生成物**、设为只读：不要手改，手改会在下次渲染时被覆盖。看到 README 内容不对，去改 `description` / `note`，不要编辑文件。

### 4）先读说明再动手

开工前先 `hub_guide`：里面已经有研究问题、检索过程、每个子库的 note、来源构成和检索记录。**不要靠项目名猜子库装什么，也不要凭印象写检索数字**——数字只能来自 `hub_search_runs` 或 `hub_overview`。

## 检索到的文献 vs 最终纳入的文献：必须分开

这是系统评价最容易糊掉的一处。建议在 LitHub 里落成四层，而不是只存一个“文献库”：

| 层 | 存什么 | 在 LitHub 里怎么表达 |
| --- | --- | --- |
| 1. 检索记录 | 一次检索：库、检索式、日期、命中、取回 | `search_runs`（`hub_add_search_run`） |
| 2. 候选池 | 去重后的全部命中记录（可只存元数据） | `papers`，`source = "search: <run>/<date>"` |
| 3. 筛选决定 | 每篇的纳入/排除及原因、阶段 | 标注 `screen.status = candidate \| included \| excluded`，`screen.reason`，`screen.stage = title_abstract \| fulltext` |
| 4. 纳入子库 | 最终纳入并按用途分组 | `categories`，只给 `included` 的文献打标签 |

原则：

- **候选池和纳入集不要相加**。它们是漏斗的上下层，不是两个并列的库。
- **子库只装纳入文献**。标签不是检索批次；检索批次用 `source` 或 `search_runs` 表达。
- **只存纳入集时，漏斗数字必须另记**。如果候选池没有入库，至少把“检索命中 / 去重后 / 初筛排除 / 全文评估 / 最终纳入”的计数写进 `description` 或用 `search_runs.note` 留痕，否则 PRISMA 无法从库内复现。
- **同一个数字只在一个地方定义**。README 里写“纳入 2,455”，就不要在别处又写“检索到 2,455”。

推荐的漏斗写法（README 或方法学段落）：

```text
检索命中 27,257（PubMed）+ 7,045（Scopus）+ 3,063（WoS）
  → 去重后候选池 16,563
  → 概念过滤/分档后入集 12,444 条记录（唯一论文 8,364）
  → 8 个目标 purpose 的 core+supporting，按支柱去重 → 纳入 2,455
  → 2026-12 定向补检净新增 283 → 库内 2,738
```

## 推荐工作流

0. `hub_projects` 取 `project_id`；已有项目先 `hub_guide` 读一遍说明，再决定改什么。
1. 没有项目就 `hub_create_project`，**同时写 `description`**。
2. 每跑一条检索式，`hub_add_search_run` 记一条（库、检索式、日期、命中、取回）。
3. `hub_import` 导入候选池；`source` 写清批次，例如 `search: PubMed s03 / 2026-11-28`。
4. 逐篇筛选，`hub_write_annotation` 写 `screen.status` / `screen.reason` / `screen.stage`。
5. `hub_create_tag` 建子库，**每个标签写 `note`**；只把 `included` 的文献 `hub_assign_tags`。
6. 在本地完成 PDF 下载、MinerU 解析、模型打标/抽取，用 `hub_attach`、`hub_attach_image`、`hub_write_annotation` 写回。
7. `hub_overview` / `hub_tags` / `hub_search_runs` 复核；`GET /guide` 检查说明是否完整、漏斗是否对得上。

## 说明质量检查清单

- [ ] `description` 覆盖研究问题、检索过程、筛选口径、子库含义、已知缺口 5 项。
- [ ] 每个标签的 `note` 非空，写清“装什么 / 对应哪条检索集或 purpose / 用途 / 不装什么”。
- [ ] 每条检索都有 `search_runs` 记录：库、检索式、日期、命中、取回。
- [ ] 候选池与纳入集分开计数；漏斗能从检索命中一路对到纳入数。
- [ ] 子库篇数之和大于文献总数时，能解释是多标签而不是重复计数。
- [ ] 综述/Meta 等“仅引用不混算”的层单独隔离，并在 `note` 里写明禁止混入主 Meta。
- [ ] 已知缺口写明哪些数字是下限、哪些层不可用、哪些需人工复核。

## 反模式

- `description` 只写“XX 文献库”“XX 全量分类库”——等于没写。
- 标签 `note` 为空，靠项目名猜每个子库装什么。
- 把检索批次当标签用，或者把 16 个检索集和 8 个纳入子库混成一个数字。
- 只导入纳入集，却在方法学里引用“检索命中 27,257”，库内无法复现。
- 把综述和原始研究混在同一个子库，Meta 时再手工剔除。
- 手改 `README.md`；它由数据生成，下次渲染会被覆盖，改 `description` / `note`。
- 直接 `SELECT`/`UPDATE` 数据库判断「有没有 PDF」：`pdf_path` 可能是迁移前的旧路径，先 `hub_doctor` 体检。

## CLI 速查

```powershell
$H = "<技能目录>\bin\lithub.exe"
$D = "<数据目录>"

& $H --data-dir $D projects
& $H --data-dir $D new-project --name "我的文献库" --description "研究问题/检索过程/筛选口径/子库/缺口"
& $H --data-dir $D update-project --project prj_xxx --description "改后的总库说明"
& $H --data-dir $D overview   --project prj_xxx
& $H --data-dir $D papers     --project prj_xxx --missing pdf --limit 20
& $H --data-dir $D papers     --project prj_xxx --venue USENIX --year-from 2020
& $H --data-dir $D paper      --project prj_xxx <paper_id>
& $H --data-dir $D annotations --project prj_xxx
& $H --data-dir $D guide      --project prj_xxx

# 标签（子库）：--tag 可写 ID 或名字
& $H --data-dir $D tags        --project prj_xxx
& $H --data-dir $D new-tag     --project prj_xxx --name "01_急性效应" --note "装什么/对应/用途/边界"
& $H --data-dir $D update-tag  --project prj_xxx --tag "01_急性效应" --note "改后的子库说明"
& $H --data-dir $D delete-tag  --project prj_xxx --tag "01_急性效应"      # 只删标签与关联，文献不动
& $H --data-dir $D tag-papers  --project prj_xxx --tag "01_急性效应" --papers id1,id2 [--mode add|remove|set]

# 一致性体检：记录与磁盘对不上时（老库迁移、手工拷文件）
& $H --data-dir $D doctor      --project prj_xxx          # 只报告，有问题退出码 2
& $H --data-dir $D doctor      --project prj_xxx --fix    # 按 papers/<id>/ 下的实际文件改库

# 检索记录：query 是必填信息，不是可选装饰——没有检索式，别人（和三个月后的你）无法复现
& $H --data-dir $D search-runs --project prj_xxx
& $H --data-dir $D add-search-run --project prj_xxx --name s03 --database PubMed `
    --query "pollen AND asthma" --executed-at 2026-11-28 --hits 2009 --retrieved 1798 `
    --note "1995-2026；A/B/C 入集 575"
& $H --data-dir $D update-search-run --project prj_xxx --run s03 --hits 2011   # 只改要改的字段
& $H --data-dir $D update-search-run --project prj_xxx --run s03 --query "..."  # 补检索式，别删了重加

# 写入产物（谁算出来的谁写回）
& $H --data-dir $D attach --project prj_xxx <paper_id> --kind pdf --file .\a.pdf
& $H --data-dir $D attach --project prj_xxx <paper_id> --kind markdown --file .\full.md
& $H --data-dir $D attach --project prj_xxx <paper_id> --kind image --name fig1.png --file .\images\fig1.png
& $H --data-dir $D attach --project prj_xxx <paper_id> --kind tag.relevance --file .\tags.json --model "gpt-x"

# 导入元数据（JSON 数组，或 {"items":[...]}；字段 title 必填）
& $H --data-dir $D import --project prj_xxx --file .\items.json --source "search: PubMed s03 / 2026-11-28"
& $H --data-dir $D schema --project prj_xxx --file .\schema.json
```

## HTTP 接口

根路径（不在项目下）：

```
GET    /health                                  服务健康检查（含版本号）
GET    /                                        管理页（单文件，内嵌在 exe 里）
GET    /api/v1/projects                         全部项目
POST   /api/v1/projects                         {"name":"...","description":"..."}
```

项目内接口，前缀 `/api/v1/projects/{pid}`：

```
PATCH  /projects/{pid}                          {"name":"...","description":"..."}  可只给一个
DELETE /projects/{pid}                          整个文件夹移到 data/_trash/（不是立刻销毁）
GET    /guide                                   项目说明（按数据实时渲染，只读）
GET    /overview
GET    /doctor                                  一致性体检（只读）：stale_path / unrecorded_file / missing_file / orphan_dir / path_separators
POST   /doctor                                  {"fix":true} 按 papers/<id>/ 下的实际文件改库
GET    /annotations                             项目里出现过的标注目的与篇数
GET/POST /categories                            标签（name / note）
PATCH  /categories/{cid}                        {"name":"...","note":"..."}          可只给一个
DELETE /categories/{cid}                        只删标签与关联，文献不动
POST   /papers/assign                           {"paper_ids":[],"category_ids":[ID 或名字],"mode":"add|remove|set"}
GET    /papers?missing=pdf&has=markdown&has_annotation=tag.relevance
               &missing_annotation=extract.dataset&venue=SIGIR&year_from=2020&year_to=2024
               &category_id=<ID 或标签名>&uncategorized=true&partial=true&order=year&limit=50&offset=0
POST   /import                                  {"source":"...","items":[...]}
PATCH  /papers/{id}                             {"title":"...","year":2020,"venue":"...","note":"...","archived":true}
DELETE /papers/{id}                             连同 papers/<id>/ 下的文件一起删，不可恢复
GET    /papers/{id}?max_chars=0                 元数据（0 表示不读全文）
GET    /papers/{id}/file?kind=pdf|markdown
GET    /papers/{id}/path?kind=pdf|markdown      本地绝对路径
GET    /papers/{id}/images                      图片列表
GET    /papers/{id}/images/{name}               取图
PUT    /papers/{id}/annotations/{kind}          {"values":{...},"model":"..."}
PUT    /papers/{id}/pdf                         原始 PDF 字节
PUT    /papers/{id}/markdown[?pages_total=&pages_parsed=]   原始 Markdown 文本
PUT    /papers/{id}/images/{name}               原始图片字节
GET/POST /search-runs                           检索记录（库/检索式/日期/命中/取回/说明）
PATCH  /search-runs/{rid}                       只给要改的字段；{rid} 可写 run_id 或检索集名
DELETE /search-runs/{rid}
GET/POST /schemas                               每种标注目的的可选字段约定
```

`missing` 只表示客观产物 `pdf` / `markdown`；标注缺口必须用 `missing_annotation=<kind>` 明确指定。
标签参数（`category_id`、`?category=`、`papers/assign` 里的 `category_ids`）和检索记录（`{rid}`）一样，写 ID 或名字都行；写错会返回 400 并列出可用值，不会静默返回空列表。

## 标注（annotations）

- 一篇 × 一种目的 = 一行；同一 kind 再写是覆盖，不同 kind 并存
- kind 规则：小写字母/数字开头，可含 `.` `_` `-`，最长 64；建议用命名空间，如 `tag.relevance`、`screen.status`、`extract.dataset`
- 可选注册 schema（如 `{"kind":"screen.status","fields":[{"key":"status","type":"enum","options":["candidate","included","excluded"],"required":true}]}`）；注册后写入按最新版校验，不合规返回 `422 SCHEMA_MISMATCH`
- 筛选建议固定三个 kind：`screen.status`、`screen.reason`、`screen.stage`；不要把“是否纳入”塞进 `tag.*`

## 文件与图片

- PDF ≥1000 字节且以 `%PDF-` 开头；Markdown 必须是 UTF-8
- 图片支持 jpg/jpeg/png/webp/gif/bmp，单张 ≤20MB；文件名只允许字母数字和 `. _ -`
- Markdown 里的 `![](images/xxx.jpg)` 不需要改写：`content.md` 与 `images/` 同目录；HTTP 侧用 `GET .../images/{name}`
- 单次 HTTP 请求体上限 128MB

## 注意

- 二进制是 Windows x64 构建；其他平台需在源码目录 `cargo build --release`
- 数据目录默认 `%LOCALAPPDATA%\LitHub`，可用 `--data-dir` 或 `LITHUB_DATA_DIR` 指定；不同数据目录 = 完全不同的库
- 不要直接改 `project.db` 或手写 `papers/` 下的文件，统一走 CLI / HTTP / MCP
- 项目 `README.md` 由数据生成并设为只读；**改 `description` / 标签 `note`，不要手改 README**。`GET /guide` 每次重渲染
- 库和磁盘对不上（路径指向旧目录、文件在但没记录）时先 `hub_doctor`，确认后再 `fix`；它只改库里的路径，不动文件
- `DELETE /projects/{pid}` 会把整个文件夹移到 `data/_trash/`，不会立刻销毁
- 删除文献会删掉它的 `paper` 目录（含 PDF / Markdown / images），不可恢复
