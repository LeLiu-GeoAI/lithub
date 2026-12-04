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
        #[arg(long)]
        missing: Option<String>,
        #[arg(long)]
        has: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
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
}

pub async fn dispatch(cli: Cli) -> anyhow::Result<()> {
    let data_dir = resolve_data_dir(cli.data_dir)?;
    let hub = Arc::new(Hub::open(data_dir.clone())?);
    match cli.cmd {
        Cmd::Serve { port } => {
            let app = crate::api::router(hub);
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
            limit,
        } => {
            let out = hub.list_papers(
                &project,
                PaperQuery {
                    q,
                    category_id: category,
                    missing,
                    has,
                    limit: Some(limit),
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
        }
        Cmd::Schema { project, file } => {
            let raw = std::fs::read_to_string(&file)?;
            let body: Value = serde_json::from_str(&raw)?;
            print_json(&hub.register_schema(&project, &body)?)?;
        }
        Cmd::Annotations { project } => {
            print_json(&hub.list_annotation_kinds(&project)?)?;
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
                    name,
                    database,
                    query,
                    executed_at,
                    hits,
                    retrieved,
                    note,
                },
            )?)?;
        }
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

fn print_json<T: serde::Serialize>(value: &T) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}
