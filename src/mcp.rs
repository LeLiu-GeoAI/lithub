//! 极简 MCP（Model Context Protocol）服务：stdio + 行分隔 JSON-RPC。
//!
//! 只是把 Hub 的查询/写入能力换一种入参形式暴露给 agent：
//! 工具列表本身就是说明书，大文件用本地路径传递，避免把 PDF/全文塞进 JSON。

use std::io::{self, BufRead, Write};

use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::model::*;
use crate::service::Hub;

const PROTOCOL_VERSION: &str = "2024-11-05";

const INSTRUCTIONS: &str = "\
LitHub 是本地文献总库，一个项目 = 一个文件夹 = 一个数据库。

每篇文献 = 元数据 + 客观产物（pdf / markdown）+ 任意多种“标注”。
标注按目的区分，kind 由你命名，例如 tag.relevance、tag.method、extract.dataset、extract.replication。
中枢不预设目的，也不判断齐套：缺什么用 hub_find_papers（missing=pdf / missing_annotation=tag.method）
或 hub_overview 查出来，你在本地算完再写回来（hub_write_annotation / hub_attach）。

约定：
- 所有工具都要 project（项目 ID，先调 hub_projects 拿）。
- 动手前先 hub_guide 读项目说明：总库说明、每个子库的 note、检索记录都在里面，别靠猜。
- 说明是数据不是文档：改总库说明用 hub_update_project 的 description，改子库说明用 hub_update_tag 的 note；不要手改 README，它会被重渲染覆盖。
- 每个子库（标签）必须有 note：装什么、对应哪条检索集或 purpose、用途、不装什么。
- 标注 kind 只用小写字母、数字和 . _ -，例如 tag.relevance。
- 大文件（PDF、Markdown、图片）用本地路径传参，不要把内容塞进 JSON。
- Markdown 里的 images/xxx 用 hub_attach_image 逐个上传，文件名保持一致。
- 写某个 kind 前先看 hub_annotations 是否已有同 kind 的 schema。
- 怀疑库和磁盘对不上（迁移过、手工拷过文件）时先跑 hub_doctor 体检，fix=true 会按 papers/<id>/ 下的实际文件改库。
";

pub fn serve(hub: &Hub) -> anyhow::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(err) => {
                write_msg(
                    &mut stdout,
                    json!({"jsonrpc": "2.0", "id": null,
                           "error": {"code": -32700, "message": format!("JSON 解析失败: {err}")}}),
                )?;
                continue;
            }
        };
        // 通知（没有 id）不回复
        if msg.get("id").is_none() {
            continue;
        }
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or_default();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        let response = match method {
            "initialize" => ok(id, initialize_result(&params)),
            "ping" => ok(id, json!({})),
            "tools/list" => ok(id, json!({ "tools": tool_defs() })),
            "tools/call" => match call_tool(hub, &params) {
                Ok(text) => ok(
                    id,
                    json!({"content": [{"type": "text", "text": text}], "isError": false}),
                ),
                Err(err) => ok(
                    id,
                    json!({"content": [{"type": "text", "text": format!("{}: {}", err.code, err.message)}],
                           "isError": true}),
                ),
            },
            other => json!({"jsonrpc": "2.0", "id": id,
                            "error": {"code": -32601, "message": format!("未知方法: {other}")}}),
        };
        write_msg(&mut stdout, response)?;
    }
    Ok(())
}

fn ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn write_msg(out: &mut impl Write, value: Value) -> io::Result<()> {
    serde_json::to_writer(&mut *out, &value)?;
    out.write_all(b"\n")?;
    out.flush()
}

fn initialize_result(params: &Value) -> Value {
    // 只声明我们真正实现了的版本；客户端要更新的就给我们的版本，让它降级。
    let requested = params
        .get("protocolVersion")
        .and_then(|v| v.as_str())
        .unwrap_or(PROTOCOL_VERSION);
    let version = if requested == PROTOCOL_VERSION {
        requested
    } else {
        PROTOCOL_VERSION
    };
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "lithub", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

// ---------------------------------------------------------------------------
// 工具定义
// ---------------------------------------------------------------------------

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn tool(name: &str, description: &str, schema: Value) -> Value {
    json!({ "name": name, "description": description, "inputSchema": schema })
}

fn tool_defs() -> Vec<Value> {
    vec![
        tool(
            "hub_projects",
            "列出全部项目：每个项目的目录、篇数、齐套数与缺口计数。先调这个拿 project ID。",
            obj(json!({}), &[]),
        ),
        tool(
            "hub_create_project",
            "新建项目：在数据目录下建立独立文件夹、数据库与只读说明文档。",
            obj(
                json!({
                    "name": {"type": "string", "description": "项目名"},
                    "description": {"type": "string", "description": "可选描述"}
                }),
                &["name"],
            ),
        ),
        tool(
            "hub_overview",
            "项目的全局概览：总数、有标注/有 PDF/已解析、缺 PDF/解析多少、每种标注已有多少篇。",
            obj(json!({"project": {"type": "string"}}), &["project"]),
        ),
        tool(
            "hub_update_project",
            "改项目名 / 改说明（description），只给一个字段也行。说明是数据：改完 README 会按新说明重渲染，所以写说明就改它，不要去手改 README。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "name": {"type": "string", "description": "新项目名，可省略"},
                    "description": {"type": "string",
                                    "description": "新的总库说明：研究问题 / 检索过程 / 筛选口径 / 子库含义 / 已知缺口"}
                }),
                &["project"],
            ),
        ),
        tool(
            "hub_guide",
            "读项目说明（与 README 同源）：总库说明、每个子库的 note、实时统计、来源构成、检索记录。动手前先读，别靠猜。",
            obj(json!({"project": {"type": "string"}}), &["project"]),
        ),
        tool(
            "hub_doctor",
            "一致性体检：列出库里记的 PDF / Markdown 路径与磁盘实际文件不符的文献（stale_path / unrecorded_file / missing_file），以及没有对应文献的残留目录。fix=true 时按 papers/<id>/ 下的实际文件改写库记录；找不到文件的只报告不删。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "fix": {"type": "boolean", "description": "默认 false 只报告；true 才改库"}
                }),
                &["project"],
            ),
        ),
        tool(
            "hub_find_papers",
            "按缺口/已有产物/关键词/标签筛文献，返回精简列表（含 missing 数组）。例如 missing=\"pdf\" 捞出所有缺 PDF 的文献。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "missing": {"type": "string", "enum": ["pdf", "markdown"],
                                "description": "只要缺这种客观产物的"},
                    "has": {"type": "string", "enum": ["pdf", "markdown"],
                            "description": "只要已有这种客观产物的"},
                    "missing_annotation": {"type": "string",
                                           "description": "只要缺这种标注目的的，如 tag.relevance"},
                    "has_annotation": {"type": "string",
                                       "description": "只要已有这种标注目的的"},
                    "q": {"type": "string", "description": "标题 / DOI / 摘要关键词"},
                    "tag": {"type": "string", "description": "标签 ID"},
                    "venue": {"type": "string", "description": "期刊 / 会议名，子串匹配"},
                    "year_from": {"type": "integer", "description": "年份下限（含）"},
                    "year_to": {"type": "integer", "description": "年份上限（含）"},
                    "archived": {"type": "boolean"},
                    "limit": {"type": "integer", "description": "默认 50，最多 500"},
                    "offset": {"type": "integer"}
                }),
                &["project"],
            ),
        ),
        tool(
            "hub_paper",
            "单篇文献的元数据 + 全部标注 + missing（不含全文；全文用 hub_read_markdown）。",
            obj(
                json!({"project": {"type": "string"}, "paper_id": {"type": "string"}}),
                &["project", "paper_id"],
            ),
        ),
        tool(
            "hub_read_markdown",
            "分页读取解析后的全文 Markdown，避免一次拉满上下文。返回 text、total_chars、next_offset。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_id": {"type": "string"},
                    "offset": {"type": "integer", "description": "起始字符位置，默认 0"},
                    "limit": {"type": "integer", "description": "最多返回多少字符，默认 20000"}
                }),
                &["project", "paper_id"],
            ),
        ),
        tool(
            "hub_file_path",
            "拿到 PDF / Markdown 的本地绝对路径与大小，方便用自己的文件工具读取或发送。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_id": {"type": "string"},
                    "kind": {"type": "string", "enum": ["pdf", "markdown"]}
                }),
                &["project", "paper_id", "kind"],
            ),
        ),
        tool(
            "hub_write_annotation",
            "写回某种目的的标注结果（如 tag.relevance / extract.dataset）。values 需符合该 kind 已注册的 schema。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_id": {"type": "string"},
                    "kind": {"type": "string", "description": "标注目的，如 tag.relevance"},
                    "values": {"type": "object", "description": "标注结果对象"},
                    "model": {"type": "string", "description": "产出该结果的模型名"}
                }),
                &["project", "paper_id", "kind", "values"],
            ),
        ),
        tool(
            "hub_annotations",
            "项目里出现过的标注目的：每种 kind 有多少篇、已注册到第几版 schema。",
            obj(json!({"project": {"type": "string"}}), &["project"]),
        ),
        tool(
            "hub_search_runs",
            "项目的检索记录：每条检索的库、检索式、日期、命中/取回数。用于把 PRISMA 漏斗写清楚。",
            obj(json!({"project": {"type": "string"}}), &["project"]),
        ),
        tool(
            "hub_add_search_run",
            "追加一条检索记录。每跑完一条检索式就记一条，不要等最后补。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "name": {"type": "string", "description": "检索集名，如 s03_pollen_asthma_acute"},
                    "database": {"type": "string", "description": "PubMed / Scopus / WoS / OpenAlex ..."},
                    "query": {"type": "string", "description": "检索式原文"},
                    "executed_at": {"type": "string", "description": "检索日期，如 2026-11-28"},
                    "hits": {"type": "integer", "description": "库内命中数"},
                    "retrieved": {"type": "integer", "description": "实际取回并解析数"},
                    "note": {"type": "string", "description": "年份范围、分档、去重、入集数等"}
                }),
                &["project", "name"],
            ),
        ),
        tool(
            "hub_update_search_run",
            "改一条检索记录（只传要改的字段）。命中数写错、检索式后补，都用它，别删了重加——重加会打乱 s01→s13 的顺序。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "run": {"type": "string", "description": "run_id 或检索集名"},
                    "name": {"type": "string"},
                    "database": {"type": "string"},
                    "query": {"type": "string", "description": "检索式原文"},
                    "executed_at": {"type": "string"},
                    "hits": {"type": "integer"},
                    "retrieved": {"type": "integer"},
                    "note": {"type": "string"}
                }),
                &["project", "run"],
            ),
        ),
        tool(
            "hub_attach",
            "按本地文件路径写回 PDF 或 Markdown 产物（不要把文件内容塞进参数）。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_id": {"type": "string"},
                    "kind": {"type": "string", "enum": ["pdf", "markdown"]},
                    "path": {"type": "string", "description": "本地文件绝对路径"},
                    "pages_total": {"type": "integer", "description": "markdown：PDF 总页数"},
                    "pages_parsed": {"type": "integer", "description": "markdown：实际解析页数"}
                }),
                &["project", "paper_id", "kind", "path"],
            ),
        ),
        tool(
            "hub_attach_image",
            "上传 Markdown 引用的图片（落盘到 papers/<id>/images/，Markdown 里的 images/xxx 相对路径即可对上）。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_id": {"type": "string"},
                    "name": {"type": "string", "description": "图片文件名，如 abc123.jpg"},
                    "path": {"type": "string", "description": "本地图片绝对路径"}
                }),
                &["project", "paper_id", "name", "path"],
            ),
        ),
        tool(
            "hub_images",
            "列出某篇文献已入库的图片名与大小。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_id": {"type": "string"}
                }),
                &["project", "paper_id"],
            ),
        ),
        tool(
            "hub_import",
            "批量导入检索结果（元数据）。items 为数组，字段：title（必填）、year、doi、arxiv_id、authors、abstract、venue 等。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "source": {"type": "string", "description": "来源描述"},
                    "tag": {"type": "string", "description": "导入时直接打上的标签 ID"},
                    "overwrite": {"type": "boolean"},
                    "items": {"type": "array", "items": {"type": "object"}}
                }),
                &["project", "items"],
            ),
        ),
        tool(
            "hub_tags",
            "项目的标签（类别）列表及每个标签下的篇数。",
            obj(json!({"project": {"type": "string"}}), &["project"]),
        ),
        tool(
            "hub_create_tag",
            "新建标签（本项目内有效，平铺无层级）。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "name": {"type": "string"},
                    "note": {"type": "string"}
                }),
                &["project", "name"],
            ),
        ),
        tool(
            "hub_update_tag",
            "改标签名 / 改标签说明 note（只给一个也行）。note 要写清：装什么、对应哪条检索集或 purpose、用途、不装什么。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "tag_id": {"type": "string"},
                    "name": {"type": "string", "description": "新标签名，可省略"},
                    "note": {"type": "string", "description": "新的子库说明，可省略"}
                }),
                &["project", "tag_id"],
            ),
        ),
        tool(
            "hub_assign_tags",
            "给文献加标签 / 去标签 / 覆盖为指定标签。mode: add | remove | set。",
            obj(
                json!({
                    "project": {"type": "string"},
                    "paper_ids": {"type": "array", "items": {"type": "string"}},
                    "tag_ids": {"type": "array", "items": {"type": "string"}},
                    "mode": {"type": "string", "enum": ["add", "remove", "set"]}
                }),
                &["project", "paper_ids", "tag_ids"],
            ),
        ),
    ]
}

// ---------------------------------------------------------------------------
// 工具实现
// ---------------------------------------------------------------------------

fn call_tool(hub: &Hub, params: &Value) -> AppResult<String> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::bad_request("BAD_REQUEST", "缺少工具名"))?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    match name {
        "hub_projects" => to_text(&hub.list_projects()?),
        "hub_create_project" => to_text(&hub.create_project(CreateProjectRequest {
            name: need_str(&args, "name")?,
            description: opt_str(&args, "description"),
        })?),
        "hub_overview" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.overview(&pid)?)
        }
        "hub_update_project" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.update_project(
                &pid,
                UpdateProjectRequest {
                    name: opt_str(&args, "name"),
                    description: opt_str(&args, "description"),
                },
            )?)
        }
        "hub_guide" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.project_guide(&pid)?)
        }
        "hub_doctor" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.doctor(&pid, opt_bool(&args, "fix").unwrap_or(false))?)
        }
        "hub_find_papers" => {
            let pid = need_str(&args, "project")?;
            let query = PaperQuery {
                q: opt_str(&args, "q"),
                category_id: opt_str(&args, "tag"),
                uncategorized: None,
                venue: opt_str(&args, "venue"),
                year_from: opt_i64(&args, "year_from"),
                year_to: opt_i64(&args, "year_to"),
                missing: opt_str(&args, "missing"),
                has: opt_str(&args, "has"),
                missing_annotation: opt_str(&args, "missing_annotation"),
                has_annotation: opt_str(&args, "has_annotation"),
                partial: None,
                archived: opt_bool(&args, "archived"),
                limit: opt_i64(&args, "limit").map(|v| v.clamp(1, 500) as usize),
                offset: opt_i64(&args, "offset").map(|v| v.max(0) as usize),
                order: opt_str(&args, "order"),
            };
            to_text(&hub.list_papers(&pid, query)?)
        }
        "hub_paper" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            let detail = hub.get_paper(&pid, &paper_id, 0)?;
            let mut value = serde_json::to_value(&detail).map_err(AppError::internal)?;
            if let Value::Object(ref mut map) = value {
                map.remove("markdown");
            }
            to_text(&value)
        }
        "hub_read_markdown" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            let offset = opt_i64(&args, "offset").unwrap_or(0).max(0) as usize;
            let limit = opt_i64(&args, "limit").unwrap_or(20_000).clamp(1, 200_000) as usize;
            let path = hub.paper_file(&pid, &paper_id, "markdown")?;
            let text = std::fs::read_to_string(&path).map_err(AppError::internal)?;
            let total = text.chars().count();
            let taken: String = text.chars().skip(offset).take(limit).collect();
            let next = offset + taken.chars().count();
            to_text(&json!({
                "paper_id": paper_id,
                "total_chars": total,
                "offset": offset,
                "next_offset": if next < total { Value::from(next) } else { Value::Null },
                "text": taken,
            }))
        }
        "hub_file_path" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            let kind = need_str(&args, "kind")?;
            let path = hub.paper_file(&pid, &paper_id, &kind)?;
            let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            to_text(&json!({
                "paper_id": paper_id,
                "kind": kind,
                "path": path.display().to_string(),
                "bytes": bytes,
            }))
        }
        "hub_write_annotation" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            let kind = need_str(&args, "kind")?;
            let values = args
                .get("values")
                .cloned()
                .ok_or_else(|| AppError::bad_request("MISSING_ARG", "缺少参数 values"))?;
            to_text(&hub.write_annotation(
                &pid,
                &paper_id,
                &kind,
                WriteValuesRequest {
                    values,
                    model: opt_str(&args, "model"),
                },
            )?)
        }
        "hub_annotations" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.list_annotation_kinds(&pid)?)
        }
        "hub_search_runs" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.list_search_runs(&pid)?)
        }
        "hub_add_search_run" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.add_search_run(
                &pid,
                SearchRunInput {
                    name: Some(need_str(&args, "name")?),
                    database: opt_str(&args, "database"),
                    query: opt_str(&args, "query"),
                    executed_at: opt_str(&args, "executed_at"),
                    hits: opt_i64(&args, "hits"),
                    retrieved: opt_i64(&args, "retrieved"),
                    note: opt_str(&args, "note"),
                },
            )?)
        }
        "hub_update_search_run" => {
            let pid = need_str(&args, "project")?;
            let run = need_str(&args, "run")?;
            to_text(&hub.update_search_run(
                &pid,
                &run,
                SearchRunInput {
                    name: opt_str(&args, "name"),
                    database: opt_str(&args, "database"),
                    query: opt_str(&args, "query"),
                    executed_at: opt_str(&args, "executed_at"),
                    hits: opt_i64(&args, "hits"),
                    retrieved: opt_i64(&args, "retrieved"),
                    note: opt_str(&args, "note"),
                },
            )?)
        }
        "hub_attach" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            let kind = need_str(&args, "kind")?;
            let path = need_str(&args, "path")?;
            let bytes = std::fs::read(&path)
                .map_err(|e| AppError::bad_request("READ_FAILED", format!("读取 {path} 失败: {e}")))?;
            match kind.as_str() {
                "pdf" => to_text(&hub.attach_pdf(&pid, &paper_id, &bytes)?),
                "markdown" | "md" => to_text(&hub.attach_markdown(
                    &pid,
                    &paper_id,
                    &bytes,
                    MarkdownQuery {
                        pages_total: opt_i64(&args, "pages_total"),
                        pages_parsed: opt_i64(&args, "pages_parsed"),
                    },
                )?),
                other => Err(AppError::bad_request(
                    "BAD_KIND",
                    format!("kind 只能是 pdf 或 markdown，收到 {other}"),
                )),
            }
        }
        "hub_attach_image" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            let name = need_str(&args, "name")?;
            let path = need_str(&args, "path")?;
            let bytes = std::fs::read(&path)
                .map_err(|e| AppError::bad_request("READ_FAILED", format!("读取 {path} 失败: {e}")))?;
            to_text(&hub.attach_image(&pid, &paper_id, &name, &bytes)?)
        }
        "hub_images" => {
            let pid = need_str(&args, "project")?;
            let paper_id = need_str(&args, "paper_id")?;
            to_text(&hub.list_images(&pid, &paper_id)?)
        }
        "hub_import" => {
            let pid = need_str(&args, "project")?;
            let items: Vec<ImportItem> = serde_json::from_value(
                args.get("items")
                    .cloned()
                    .ok_or_else(|| AppError::bad_request("MISSING_ARG", "缺少参数 items"))?,
            )
            .map_err(|e| AppError::bad_request("INVALID_ITEMS", format!("items 格式错误: {e}")))?;
            to_text(&hub.import_papers(
                &pid,
                ImportRequest {
                    source: opt_str(&args, "source"),
                    category_id: opt_str(&args, "tag"),
                    overwrite: opt_bool(&args, "overwrite").unwrap_or(false),
                    items,
                },
            )?)
        }
        "hub_tags" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.list_categories(&pid)?)
        }
        "hub_create_tag" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.create_category(
                &pid,
                CreateCategoryRequest {
                    name: need_str(&args, "name")?,
                    note: opt_str(&args, "note"),
                },
            )?)
        }
        "hub_update_tag" => {
            let pid = need_str(&args, "project")?;
            let tid = need_str(&args, "tag_id")?;
            to_text(&hub.update_category(
                &pid,
                &tid,
                UpdateCategoryRequest {
                    name: opt_str(&args, "name"),
                    note: opt_str(&args, "note"),
                },
            )?)
        }
        "hub_assign_tags" => {
            let pid = need_str(&args, "project")?;
            to_text(&hub.assign(
                &pid,
                AssignRequest {
                    paper_ids: need_str_list(&args, "paper_ids")?,
                    category_ids: need_str_list(&args, "tag_ids")?,
                    mode: opt_str(&args, "mode"),
                },
            )?)
        }
        other => Err(AppError::bad_request(
            "UNKNOWN_TOOL",
            format!("未知工具: {other}"),
        )),
    }
}

fn to_text<T: serde::Serialize>(value: &T) -> AppResult<String> {
    serde_json::to_string(value).map_err(AppError::internal)
}

fn need_str(args: &Value, key: &str) -> AppResult<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| AppError::bad_request("MISSING_ARG", format!("缺少参数 {key}")))
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

fn opt_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| v.as_i64())
}

fn opt_bool(args: &Value, key: &str) -> Option<bool> {
    args.get(key).and_then(|v| v.as_bool())
}

fn need_str_list(args: &Value, key: &str) -> AppResult<Vec<String>> {
    let arr = args
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::bad_request("MISSING_ARG", format!("缺少参数 {key}")))?;
    Ok(arr
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect())
}
