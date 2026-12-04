# {{project_name}}

> 项目 ID：`{{project_id}}`　|　数据库：`project.db`
>
> 本文件由 LitHub 按**项目数据**生成（只读）：「总库说明」来自 `project.description`，「子库说明」来自各标签的 `note`，统计为实时值。改说明请走 `PATCH /api/v1/projects/{{project_id}}`（description）或 `PATCH /api/v1/projects/{{project_id}}/categories/{category_id}`（note），再 `GET .../guide` 重新渲染；不要手改本文件。

## 一、总库说明

{{project_description}}

## 二、数据现状

{{stats_table}}

## 三、子库说明

{{category_table}}

> 标签是平铺、多对多的：一篇文献可以同时属于多个子库，所以各子库篇数之和可能大于文献总数。统计文献量时用「文献总数」，不要用子库篇数相加。

## 四、来源构成

{{source_table}}

> `source` 是导入时填写的来源描述。建议把「检索批次」和「最终纳入」分开写清楚，例如 `search: PubMed s03 / 2026-11-28` 与 `screen: included / 2026-11-29`，不要让两者混在同一个来源名里。

## 五、标注目的

{{annotation_table}}

## 六、检索记录

{{search_run_table}}

{{search_query_block}}

> 检索记录只记录「检索发生了什么」（库、检索式、日期、命中/取回），不代替文献本身。若要区分「检索到的文献」与「最终筛选得到的文献」，建议两层都留：候选池用 `source` 标记检索批次，筛选决定用标注（如 `screen.status = candidate | included | excluded`，附 `reason`）；子库只装最终纳入的文献。README 的漏斗数字应由这两层各自统计，不能互相替代。

---

## 七、结构与接口参考

### 一篇文献 = 元数据 + 客观产物 + 任意多种标注

| 部分 | 是什么 | 写回接口 |
| --- | --- | --- |
| 元数据 | 标题 / 作者 / 年份 / 期刊或会议（venue）/ DOI / arXiv / 摘要 / 来源 | `POST /api/v1/projects/{{project_id}}/import` |
| pdf | 原文 PDF | `PUT .../papers/{paper_id}/pdf` |
| markdown | 解析后的全文 Markdown | `PUT .../papers/{paper_id}/markdown` |
| images | Markdown 引用的图片，和 content.md 放在同一目录下 | `PUT .../papers/{paper_id}/images/{name}` |
| 标注 | 任意目的的标注结果，**按 kind 分开存，互不覆盖** | `PUT .../papers/{paper_id}/annotations/{kind}` |

标注的 kind 由调用方定义，例如：

- 打标：`tag.relevance`（相关性）、`tag.method`（方法分类）、`tag.venue_type`
- 筛选：`screen.status`（candidate / included / excluded）、`screen.reason`
- 全文提取：`extract.dataset`（数据集）、`extract.metric`、`extract.replication`（复现要素）

规则：kind 只用小写字母、数字和 `.` `_` `-`，最长 64 字符。同一个 kind 再写就是覆盖更新；不同 kind 永远并存。中枢不预设有哪些目的，也不替你判断“齐套”。

`venue` 是期刊或会议名，导入时务必填准（`venue` 字段），它和年份是筛选文献的主要依据。

类别只是标签：一篇文献可以有多个，可以没有，标签之间没有层级。

### 先查缺口

```bash
# 概览：总数、有标注/有 PDF/已解析、缺 PDF/解析多少、每种标注已有多少篇
GET /api/v1/projects/{{project_id}}/overview

# 缺某种客观产物的那批（missing 只能是 pdf / markdown）
GET /api/v1/projects/{{project_id}}/papers?missing=pdf&limit=50

# 缺某种标注的那批 / 已有某种标注的那批
GET /api/v1/projects/{{project_id}}/papers?missing_annotation=tag.method&limit=50
GET /api/v1/projects/{{project_id}}/papers?has_annotation=extract.dataset

# 按期刊/会议、年份区间、标签筛
GET /api/v1/projects/{{project_id}}/papers?venue=USENIX&year_from=2020&year_to=2024&category_id=cat_x

# 单篇全部内容；missing 只列 pdf / markdown，标注看 annotations 数组
# max_chars=0 只取元数据（不读全文）
GET /api/v1/projects/{{project_id}}/papers/{paper_id}?max_chars=0

# 项目里出现过哪些标注目的、各有多少篇、schema 到第几版
GET /api/v1/projects/{{project_id}}/annotations

# 取原始文件，或只要本地路径
GET /api/v1/projects/{{project_id}}/papers/{paper_id}/file?kind=pdf
GET /api/v1/projects/{{project_id}}/papers/{paper_id}/path?kind=pdf
```

### 再把结果写回来

```bash
# 任意目的的标注：values 需符合该 kind 已注册的 schema（没注册就不校验）
PUT /api/v1/projects/{{project_id}}/papers/{paper_id}/annotations/tag.relevance
{"values": {"relevance": "高", "topics": ["rag", "attack"]}, "model": "sensenova-6.8-flash"}

PUT /api/v1/projects/{{project_id}}/papers/{paper_id}/annotations/screen.status
{"values": {"status": "included", "reason": "P5 急性哮喘 + 报告 RR/OR"}}

PUT /api/v1/projects/{{project_id}}/papers/{paper_id}/annotations/extract.dataset
{"values": {"datasets": ["Natural Questions"], "metrics": ["exact match"]}, "model": "..."}

# 文件：直接发原始字节，不要包 JSON
PUT /api/v1/projects/{{project_id}}/papers/{paper_id}/pdf        Content-Type: application/pdf
PUT /api/v1/projects/{{project_id}}/papers/{paper_id}/markdown?pages_total=30&pages_parsed=30
                                                                  Content-Type: text/markdown

# Markdown 里的图片：文件名与正文里的 images/xxx 保持一致，落在 papers/<id>/images/
PUT /api/v1/projects/{{project_id}}/papers/{paper_id}/images/fig1.png   Content-Type: image/png
GET /api/v1/projects/{{project_id}}/papers/{paper_id}/images            # 已入库图片列表
GET /api/v1/projects/{{project_id}}/papers/{paper_id}/images/fig1.png   # 取图
```

图片支持 jpg / jpeg / png / webp / gif / bmp，单张不超过 20MB。正文里的 `![](images/fig1.png)` 不需要改写：`content.md` 与 `images/` 同属这篇文献的目录，HTTP 侧用上面的取图接口。

写标注返回 `{paper_id, kind, schema}`；写文件返回 `{paper_id, kind, path, bytes, missing}`，其中 `missing` 只包含 `pdf` / `markdown`。

### 组织

```bash
GET  /api/v1/projects/{{project_id}}/categories        # 标签及每个标签下的篇数
POST /api/v1/projects/{{project_id}}/categories        {"name": "知识库投毒", "note": "这个子库装什么、边界是什么"}
PATCH /api/v1/projects/{{project_id}}/categories/{category_id}   {"name": "...", "note": "..."}

# 给文献加标签 / 去掉标签 / 覆盖成指定标签
POST /api/v1/projects/{{project_id}}/papers/assign
{"paper_ids": ["p_xxx"], "category_ids": ["cat_yyy"], "mode": "add"}
```

### 检索记录

```bash
GET  /api/v1/projects/{{project_id}}/search-runs
POST /api/v1/projects/{{project_id}}/search-runs
{"name": "s03_pollen_asthma_acute", "database": "PubMed",
 "query": "(\"pollen\"[tiab] OR \"aeroallergen\"[tiab]) AND asthma[tiab] AND (...)",
 "executed_at": "2026-11-28", "hits": 2009, "retrieved": 1798,
 "note": "1995-2026；A/B/C 分档后入集 575 条"}

DELETE /api/v1/projects/{{project_id}}/search-runs/{run_id}
```

### 字段约定（可选）

```bash
GET  /api/v1/projects/{{project_id}}/schemas
POST /api/v1/projects/{{project_id}}/schemas
{"kind": "tag.relevance", "fields": [{"key": "relevance", "type": "enum", "options": ["高", "中", "低"], "required": true}]}
```

`kind` 就是标注目的，一个 kind 一套 schema。注册后版本号自动递增；写入不符合最新版会返回 `422 SCHEMA_MISMATCH`，不会静默存下脏数据。
