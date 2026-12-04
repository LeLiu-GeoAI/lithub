/// 项目说明文档模板。创建项目时渲染一次；之后由 `GET /guide`
/// 按项目数据重新渲染（说明来自 project.description 与 categories.note，
/// 不再依赖手写 README）。
pub const TEMPLATE: &str = include_str!("../web/project-guide.md");

pub struct GuideCategory {
    pub name: String,
    pub note: String,
    pub papers: i64,
}

pub struct GuideSource {
    pub source: String,
    pub papers: i64,
}

pub struct GuideAnnotation {
    pub kind: String,
    pub papers: i64,
    pub schema_version: Option<i64>,
}

pub struct GuideSearchRun {
    pub name: String,
    pub database: String,
    pub executed_at: String,
    pub hits: Option<i64>,
    pub retrieved: Option<i64>,
    pub note: String,
    /// 实际检索式：表格里放不下，单独以代码块列在后面，供别人复现
    pub query: String,
}

pub struct GuideData {
    pub project_id: String,
    pub project_name: String,
    pub description: String,
    pub total_papers: i64,
    pub with_pdf: i64,
    pub parsed: i64,
    pub archived: i64,
    pub categories: Vec<GuideCategory>,
    pub sources: Vec<GuideSource>,
    pub annotations: Vec<GuideAnnotation>,
    pub search_runs: Vec<GuideSearchRun>,
}

const EMPTY_DESCRIPTION: &str = "（未填写）创建项目或更新项目时，请通过 `description` 写清：\n\n\
1. **研究问题**：这个库服务于哪篇论文/哪个问题；\n\
2. **检索过程**：用了哪些库、哪些检索式、检索日期、命中与取回数；\n\
3. **筛选口径**：纳入/排除标准、分档规则、去重方式；\n\
4. **子库含义**：每个标签装什么、在分析里承担什么角色、有什么边界；\n\
5. **已知缺口**：哪些层不可用、哪些需要人工复核。\n\n\
> 说明是数据，不是模板：`GET /guide` 会把这里的内容与实时统计一起渲染出来。";

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace('\n', "<br>")
        .trim()
        .to_string()
}

fn dash(v: Option<i64>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "—".to_string())
}

fn table(headers: &[&str], rows: Vec<Vec<String>>, empty: &str) -> String {
    if rows.is_empty() {
        return empty.to_string();
    }
    let mut out = String::new();
    out.push_str("| ");
    out.push_str(&headers.join(" | "));
    out.push_str(" |\n|");
    for _ in headers {
        out.push_str(" --- |");
    }
    out.push('\n');
    for row in rows {
        out.push_str("| ");
        out.push_str(&row.join(" | "));
        out.push_str(" |\n");
    }
    out
}

pub fn render(d: &GuideData) -> String {
    let description = if d.description.trim().is_empty() {
        EMPTY_DESCRIPTION.to_string()
    } else {
        d.description.trim().to_string()
    };

    let stats = table(
        &["指标", "数值"],
        vec![
            vec!["文献总数".into(), d.total_papers.to_string()],
            vec!["已有 PDF".into(), d.with_pdf.to_string()],
            vec!["已解析 Markdown".into(), d.parsed.to_string()],
            vec!["缺 PDF".into(), (d.total_papers - d.with_pdf).to_string()],
            vec!["缺 Markdown".into(), (d.total_papers - d.parsed).to_string()],
            vec!["已归档".into(), d.archived.to_string()],
            vec!["标签（子库）数".into(), d.categories.len().to_string()],
        ],
        "（暂无数据）",
    );

    let category_rows: Vec<Vec<String>> = d
        .categories
        .iter()
        .map(|c| {
            vec![
                cell(&c.name),
                c.papers.to_string(),
                if c.note.trim().is_empty() {
                    "（未填写：创建标签时应通过 `note` 写清它装什么、边界是什么）".to_string()
                } else {
                    cell(&c.note)
                },
            ]
        })
        .collect();
    let category_table = table(
        &["子库 / 标签", "篇数", "说明"],
        category_rows,
        "（还没有标签）",
    );

    let source_rows: Vec<Vec<String>> = d
        .sources
        .iter()
        .map(|s| vec![cell(&s.source), s.papers.to_string()])
        .collect();
    let source_table = table(&["来源", "篇数"], source_rows, "（还没有文献）");

    let annotation_rows: Vec<Vec<String>> = d
        .annotations
        .iter()
        .map(|a| {
            vec![
                cell(&a.kind),
                a.papers.to_string(),
                a.schema_version
                    .map(|v| format!("v{v}"))
                    .unwrap_or_else(|| "—".to_string()),
            ]
        })
        .collect();
    let annotation_table = table(
        &["标注目的（kind）", "篇数", "schema"],
        annotation_rows,
        "（还没有标注）",
    );

    let run_rows: Vec<Vec<String>> = d
        .search_runs
        .iter()
        .map(|r| {
            vec![
                cell(&r.name),
                if r.database.trim().is_empty() {
                    "—".into()
                } else {
                    cell(&r.database)
                },
                if r.executed_at.trim().is_empty() {
                    "—".into()
                } else {
                    cell(&r.executed_at)
                },
                dash(r.hits),
                dash(r.retrieved),
                if r.note.trim().is_empty() {
                    "—".into()
                } else {
                    cell(&r.note)
                },
            ]
        })
        .collect();
    let search_run_table = table(
        &["检索", "数据库", "日期", "命中", "取回", "说明"],
        run_rows,
        "（还没有检索记录。建议每跑一条检索式就记一条：库、检索式、日期、命中/取回数。）",
    );

    // 检索式单独成块：表格里放不下，而它恰恰是别人复现检索的唯一依据。
    let search_query_block = {
        let mut out = String::new();
        for r in d.search_runs.iter().filter(|r| !r.query.trim().is_empty()) {
            let db = if r.database.trim().is_empty() {
                "—"
            } else {
                r.database.trim()
            };
            let when = if r.executed_at.trim().is_empty() {
                "—"
            } else {
                r.executed_at.trim()
            };
            // 极少数检索式会带反引号，避免把 fenced block 提前闭合
            let query = r.query.trim().replace("```", "'''");
            out.push_str(&format!("**{}**（{}，{}）\n\n```text\n{}\n```\n\n", r.name, db, when, query));
        }
        if out.is_empty() {
            "**检索式**：（未记录。`search_runs.query` 空着就没法复现，建议每条检索都填上。）".to_string()
        } else {
            format!("### 检索式\n\n{out}").trim_end().to_string()
        }
    };

    TEMPLATE
        .replace("{{project_id}}", &d.project_id)
        .replace("{{project_name}}", &d.project_name)
        .replace("{{project_description}}", &description)
        .replace("{{stats_table}}", stats.trim_end())
        .replace("{{category_table}}", category_table.trim_end())
        .replace("{{source_table}}", source_table.trim_end())
        .replace("{{annotation_table}}", annotation_table.trim_end())
        .replace("{{search_run_table}}", search_run_table.trim_end())
        .replace("{{search_query_block}}", &search_query_block)
}

pub const FILE_NAME: &str = "README.md";
