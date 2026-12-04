use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, Subcommand};
use serde_json::Value;

use crate::model::*;
use crate::service::Hub;

#[derive(Debug, Parser)]
#[command(name = "lithub", about = "文献总库：一个项目一个文件夹一个库，只负责存取")]
pub struct Cli {
    /// 数据目录；缺省为 %LOCALAPPDATA%\LitHub（可用环境变量 LITHUB_DATA_DIR 覆盖）
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// 启动 HTTP 服务（含管理页）
    Serve {
        #[arg(long, default_value_t = 8765)]
        port: u16,
    },
    /// 以 MCP 服务方式运行（stdio + JSON-RPC，供 agent 直接调用工具）
    Mcp,
    /// 列出全部项目
    Projects,
    /// 新建项目（生成文件夹、数据库与说明文档）
    NewProject {
        #[arg(long)]
        name: String,
        #[arg(long)]
        description: Option<String>,
    },
    /// 改项目名 / 改说明（两者可只给一个）
    UpdateProject {
        #[arg(long)]
        project: String,
        #[arg(long)]
        name: Option<String>,
        /// 说明正文：研究问题 / 检索过程 / 筛选口径 / 子库 / 缺口
        #[arg(long)]
        description: Option<String>,
    },
    /// 打印项目说明文档
    Guide {
        #[arg(long)]
        project: String,
    },
    /// 导入检索结果：JSON 数组，或 {items:[...]}
    Import {
        #[arg(long)]
        project: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long, default_value_t = false)]
        overwrite: bool,
    },
    /// 项目概览（含缺口）
    Overview {
        #[arg(long)]
        project: String,
    },
    /// 文献列表
    Papers {
        #[arg(long)]
        project: String,
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        category: Option<String>,
        /// 只要缺这种客观产物：pdf / markdown
        #[arg(long)]
        missing: Option<String>,
        /// 只要已有这种客观产物：pdf / markdown
        #[arg(long)]
        has: Option<String>,
        /// 只要已有这种标注目的（如 tag.relevance）
        #[arg(long = "annotation")]
        has_annotation: Option<String>,
        /// 只要缺这种标注目的
        #[arg(long)]
        missing_annotation: Option<String>,
        /// 只列还没有任何标签的
        #[arg(long, default_value_t = false)]
        uncategorized: bool,
        /// 只列解析不完整的
        #[arg(long, default_value_t = false)]
        partial: bool,
        #[arg(long)]
        venue: Option<String>,
        #[arg(long)]
        year_from: Option<i64>,
        #[arg(long)]
        year_to: Option<i64>,
        /// updated（默认）| year | title
        #[arg(long)]
        order: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// 单篇详情（--markdown 输出全文）
    Paper {
        #[arg(long)]
        project: String,
        paper_id: String,
        #[arg(long, default_value_t = false)]
        markdown: bool,
    },
    /// 从本地文件写入产物：kind = pdf / markdown，或任意标注目的（如 tag.relevance）
    Attach {
        #[arg(long)]
        project: String,
        paper_id: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        pages_total: Option<i64>,
        #[arg(long)]
        pages_parsed: Option<i64>,
        /// kind=image 时的图片文件名
        #[arg(long)]
        name: Option<String>,
    },
    /// 注册产物字段约定
    Schema {
        #[arg(long)]
        project: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// 列出项目里出现过的标注目的与篇数
    Annotations {
        #[arg(long)]
        project: String,
    },
    /// 列出标签（子库）：篇数与说明
    Tags {
        #[arg(long)]
        project: String,
    },
    /// 新建标签（子库）。说明请用 --note 写清装什么、边界在哪
    NewTag {
        #[arg(long)]
        project: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        note: Option<String>,
    },
    /// 改标签名 / 改标签说明
    UpdateTag {
        #[arg(long)]
        project: String,
        /// 标签 ID 或标签名
        #[arg(long)]
        tag: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// 给文献打标签 / 取消标签（--papers 逗号分隔）
    TagPapers {
        #[arg(long)]
        project: String,
        /// 标签 ID 或标签名
        #[arg(long)]
        tag: String,
        #[arg(long)]
        papers: String,
        /// add | remove | set
        #[arg(long, default_value = "add")]
        mode: String,
    },
    /// 删除标签（只删标签与关联，文献本身不受影响）
    DeleteTag {
        #[arg(long)]
        project: String,
        /// 标签 ID 或标签名
        #[arg(long)]
        tag: String,
    },
    /// 一致性体检：库里记的文件路径与磁盘实际是否对得上；--fix 顺手改库
    Doctor {
        #[arg(long)]
        project: String,
        #[arg(long, default_value_t = false)]
        fix: bool,
    },
    /// 列出项目的检索记录（库、检索式、命中/取回）
    SearchRuns {
        #[arg(long)]
        project: String,
    },
    /// 追加一条检索记录
    AddSearchRun {
        #[arg(long)]
        project: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        database: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        executed_at: Option<String>,
        #[arg(long)]
        hits: Option<i64>,
        #[arg(long)]
        retrieved: Option<i64>,
        #[arg(long)]
        note: Option<String>,
    },
    /// 改一条检索记录（只给要改的字段；--run 可写 ID 或名称）
    UpdateSearchRun {
        #[arg(long)]
        project: String,
        /// 检索记录 ID 或名称
        #[arg(long)]
        run: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        database: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        executed_at: Option<String>,
        #[arg(long)]
        hits: Option<i64>,
        #[arg(long)]
        retrieved: Option<i64>,
        #[arg(long)]
        note: Option<String>,
    },
}

pub async fn dispatch(cli: Cli) -> anyhow::Result<()> {
    let data_dir = resolve_data_dir(cli.data_dir)?;
    let hub = Arc::new(Hub::open(data_dir.clone())?);
    // 高频写入走的是节流版说明刷新；命令结束时补一次，保证进程退出时 README 一定是最新的。
    let mut touched: Option<String> = None;
    match cli.cmd {
        Cmd::Serve { port } => {
            let app = crate::api::router(hub.clone());
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("端口 {port} 无法监听"))?;
            tracing::info!("数据目录: {}", data_dir.display());
            tracing::info!("LitHub 文献总库: http://{addr}");
            axum::serve(listener, app).await?;
        }
        Cmd::Mcp => {
            crate::mcp::serve(&hub)?;
        }
        Cmd::Projects => print_json(&hub.list_projects()?)?,
        Cmd::NewProject { name, description } => {
            print_json(&hub.create_project(CreateProjectRequest { name, description })?)?
        }
        Cmd::UpdateProject {
            project,
            name,
            description,
        } => {
            print_json(&hub.update_project(
                &project,
                UpdateProjectRequest { name, description },
            )?)?;
        }
        Cmd::Guide { project } => {
            let guide = hub.project_guide(&project)?;
            println!("{}", guide.markdown);
        }
        Cmd::Import {
            project,
            file,
            source,
            category,
            overwrite,
        } => {
            let raw = std::fs::read_to_string(&file)
                .with_context(|| format!("读取 {} 失败", file.display()))?;
            let parsed: Value = serde_json::from_str(&raw).context("导入文件不是合法 JSON")?;
            let items: Vec<ImportItem> = if parsed.is_array() {
                serde_json::from_value(parsed)?
            } else {
                serde_json::from_value(
                    parsed
                        .get("items")
                        .cloned()
                        .context("对象格式需要 items 字段")?,
                )?
            };
            let out = hub.import_papers(
                &project,
                ImportRequest {
                    source,
                    category_id: category,
                    overwrite,
                    items,
                },
            )?;
            print_json(&out)?;
        }
        Cmd::Overview { project } => print_json(&hub.overview(&project)?)?,
        Cmd::Papers {
            project,
            q,
            category,
            missing,
            has,
            has_annotation,
            missing_annotation,
            uncategorized,
            partial,
            venue,
            year_from,
            year_to,
            order,
            limit,
            offset,
        } => {
            let out = hub.list_papers(
                &project,
                PaperQuery {
                    q,
                    category_id: category,
                    missing,
                    has,
                    has_annotation,
                    missing_annotation,
                    uncategorized: uncategorized.then_some(true),
                    partial: partial.then_some(true),
                    venue,
                    year_from,
                    year_to,
                    order,
                    limit: Some(limit),
                    offset: Some(offset),
                    ..Default::default()
                },
            )?;
            print_json(&out)?;
        }
        Cmd::Paper {
            project,
            paper_id,
            markdown,
        } => {
            let out = hub.get_paper(&project, &paper_id, if markdown { 2_000_000 } else { 12_000 })?;
            if markdown {
                println!("{}", out.markdown.unwrap_or_default());
            } else {
                print_json(&out)?;
            }
        }
        Cmd::Attach {
            project,
            paper_id,
            kind,
            file,
            model,
            pages_total,
            pages_parsed,
            name,
        } => {
            let bytes = std::fs::read(&file)
                .with_context(|| format!("读取 {} 失败", file.display()))?;
            match kind.trim().to_ascii_lowercase().as_str() {
                "pdf" => print_json(&hub.attach_pdf(&project, &paper_id, &bytes)?)?,
                "image" => {
                    let name = name.as_deref().ok_or_else(|| anyhow::anyhow!("kind=image 时需要 --name"))?;
                    print_json(&hub.attach_image(&project, &paper_id, name, &bytes)?)?;
                }
                "markdown" | "md" => print_json(&hub.attach_markdown(
                    &project,
                    &paper_id,
                    &bytes,
                    MarkdownQuery {
                        pages_total,
                        pages_parsed,
                    },
                )?)?,
                annotation_kind => {
                    let values: Value = serde_json::from_slice(&bytes)
                        .with_context(|| "标注结果必须是 JSON 对象")?;
                    print_json(&hub.write_annotation(
                        &project,
                        &paper_id,
                        annotation_kind,
                        WriteValuesRequest { values, model },
                    )?)?;
                }
            }
            touched = Some(project.clone());
        }
        Cmd::Schema { project, file } => {
            let raw = std::fs::read_to_string(&file)?;
            let body: Value = serde_json::from_str(&raw)?;
            print_json(&hub.register_schema(&project, &body)?)?;
        }
        Cmd::Annotations { project } => {
            print_json(&hub.list_annotation_kinds(&project)?)?;
        }
        Cmd::Tags { project } => {
            print_json(&hub.list_categories(&project)?)?;
        }
        Cmd::NewTag {
            project,
            name,
            note,
        } => {
            print_json(&hub.create_category(&project, CreateCategoryRequest { name, note })?)?;
        }
        Cmd::UpdateTag {
            project,
            tag,
            name,
            note,
        } => {
            let cid = resolve_tag(&hub, &project, &tag)?;
            print_json(&hub.update_category(
                &project,
                &cid,
                UpdateCategoryRequest { name, note },
            )?)?;
        }
        Cmd::TagPapers {
            project,
            tag,
            papers,
            mode,
        } => {
            let cid = resolve_tag(&hub, &project, &tag)?;
            let paper_ids: Vec<String> = papers
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if paper_ids.is_empty() {
                anyhow::bail!("--papers 没有给出有效 paper_id");
            }
            print_json(&hub.assign(
                &project,
                AssignRequest {
                    paper_ids,
                    category_ids: vec![cid],
                    mode: Some(mode),
                },
            )?)?;
        }
        Cmd::DeleteTag { project, tag } => {
            let cid = resolve_tag(&hub, &project, &tag)?;
            print_json(&hub.delete_category(&project, &cid)?)?;
            touched = Some(project);
        }
        Cmd::Doctor { project, fix } => {
            let report = hub.doctor(&project, fix)?;
            print_json(&report)?;
            if !report.ok {
                std::process::exit(2);
            }
        }
        Cmd::SearchRuns { project } => {
            print_json(&hub.list_search_runs(&project)?)?;
        }
        Cmd::AddSearchRun {
            project,
            name,
            database,
            query,
            executed_at,
            hits,
            retrieved,
            note,
        } => {
            print_json(&hub.add_search_run(
                &project,
                SearchRunInput {
                    name: Some(name),
                    database,
                    query,
                    executed_at,
                    hits,
                    retrieved,
                    note,
                },
            )?)?;
            touched = Some(project);
        }
        Cmd::UpdateSearchRun {
            project,
            run,
            name,
            database,
            query,
            executed_at,
            hits,
            retrieved,
            note,
        } => {
            print_json(&hub.update_search_run(
                &project,
                &run,
                SearchRunInput {
                    name,
                    database,
                    query,
                    executed_at,
                    hits,
                    retrieved,
                    note,
                },
            )?)?;
            touched = Some(project);
        }
    }
    if let Some(pid) = touched {
        // 失败也不影响命令本身的成功：说明只是附属产物。
        let _ = hub.project_guide(&pid);
    }
    Ok(())
}

/// 数据目录优先级：--data-dir > LITHUB_DATA_DIR > 用户数据目录。
fn resolve_data_dir(explicit: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(dir) = explicit.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(dir);
    }
    if let Some(dir) = std::env::var_os("LITHUB_DATA_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(base).join("LitHub"));
        }
        if let Some(home) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(home).join(".lithub"));
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(base) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(base).join("lithub"));
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(home).join(".local/share/lithub"));
        }
    }
    anyhow::bail!("无法确定默认数据目录，请用 --data-dir 指定")
}

/// 标签可以用 ID 也可以用名字指定。
fn resolve_tag(hub: &Hub, project: &str, needle: &str) -> anyhow::Result<String> {
    let cats = hub.list_categories(project)?;
    cats.items
        .iter()
        .find(|c| c.category_id == needle || c.name == needle)
        .map(|c| c.category_id.clone())
        .ok_or_else(|| anyhow::anyhow!("找不到标签: {needle}（先用 `tags` 看有哪些）"))
}

fn print_json<T: serde::Serialize>(value: &T) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}
