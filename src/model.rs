use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

// ---------- 项目 ----------

#[derive(Debug, Clone, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectInfo {
    pub project_id: String,
    pub name: String,
    pub description: Option<String>,
    /// 项目文件夹的绝对路径；数据、数据库、说明都在这里
    pub dir: String,
    pub created_at: String,
    pub total_papers: i64,
    /// 至少有一种标注的文献数
    pub annotated: i64,
    pub missing: MissingCounts,
}

#[derive(Debug, Serialize)]
pub struct ProjectListResponse {
    pub projects: Vec<ProjectInfo>,
    pub total_papers: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GuideResponse {
    pub project_id: String,
    pub path: String,
    /// 说明文件由中枢生成，接口不提供写入
    pub read_only: bool,
    pub markdown: String,
}

// ---------- 导入 ----------

#[derive(Debug, Clone, Deserialize)]
pub struct ImportItem {
    pub title: String,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub doi: Option<String>,
    #[serde(default)]
    pub arxiv_id: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, rename = "abstract")]
    pub abstract_text: Option<String>,
    #[serde(default)]
    pub venue: Option<String>,
    /// 检索系统原始记录（pdf_url / oa_locations 等），原样保存供下载阶段使用
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportRequest {
    /// 来源描述，例如 "paper-search-pro / RAG survey / 2026-11-28"
    #[serde(default)]
    pub source: Option<String>,
    /// 导入时可直接打上某个标签
    #[serde(default)]
    pub category_id: Option<String>,
    /// 已存在时是否用新元数据覆盖
    #[serde(default)]
    pub overwrite: bool,
    pub items: Vec<ImportItem>,
}

#[derive(Debug, Serialize)]
pub struct ImportResponse {
    pub inserted: usize,
    pub updated: usize,
    pub skipped: usize,
}

// ---------- 文献 ----------

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PaperQuery {
    #[serde(default)]
    pub q: Option<String>,
    /// 标签：ID 或名字都行；`?category=` 也接受，免得跟 CLI 的 --category 对不上
    #[serde(default, alias = "category")]
    pub category_id: Option<String>,
    #[serde(default)]
    pub uncategorized: Option<bool>,
    /// 期刊 / 会议（子串匹配）
    #[serde(default)]
    pub venue: Option<String>,
    /// 年份下限（含）
    #[serde(default)]
    pub year_from: Option<i64>,
    /// 年份上限（含）
    #[serde(default)]
    pub year_to: Option<i64>,
    /// 只要缺某种客观产物的：pdf / markdown
    #[serde(default)]
    pub missing: Option<String>,
    /// 只要已有某种客观产物的
    #[serde(default)]
    pub has: Option<String>,
    /// 只要缺这种标注目的的
    #[serde(default)]
    pub missing_annotation: Option<String>,
    /// 只要已有这种标注目的的
    #[serde(default)]
    pub has_annotation: Option<String>,
    /// 只要解析不完整的
    #[serde(default)]
    pub partial: Option<bool>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub order: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaperSummary {
    pub paper_id: String,
    pub title: String,
    pub year: Option<i64>,
    pub doi: Option<String>,
    /// 期刊 / 会议，列表里直接展示
    pub venue: Option<String>,
    /// 已有的标注目的（kind），如 ["tag.relevance", "extract.dataset"]
    pub annotations: Vec<String>,
    pub has_pdf: bool,
    pub has_markdown: bool,
    pub md_partial: bool,
    pub archived: bool,
    /// 还缺哪些客观产物：pdf / markdown
    pub missing: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct PaperListResponse {
    pub total: i64,
    pub limit: usize,
    pub offset: usize,
    pub items: Vec<PaperSummary>,
}

#[derive(Debug, Serialize)]
pub struct PaperDetail {
    pub paper_id: String,
    pub title: String,
    pub year: Option<i64>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub venue: Option<String>,
    pub authors: Vec<String>,
    #[serde(rename = "abstract")]
    pub abstract_text: Option<String>,
    pub source: Option<String>,
    pub source_meta: Option<Value>,
    pub annotations: Vec<AnnotationView>,
    /// Markdown 里引用的图片（存放在 papers/<id>/images/）
    pub images: Vec<ImageInfo>,
    pub markdown: Option<String>,
    pub md_pages_total: Option<i64>,
    pub md_pages_parsed: Option<i64>,
    pub md_partial: bool,
    pub archived: bool,
    pub note: Option<String>,
    pub categories: Vec<CategoryRef>,
    /// 还缺哪些客观产物：pdf / markdown
    pub missing: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnnotationView {
    pub kind: String,
    pub values: Value,
    pub model: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageInfo {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageAttachResponse {
    pub paper_id: String,
    pub name: String,
    pub bytes: usize,
    pub image_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageListResponse {
    pub paper_id: String,
    pub images: Vec<ImageInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PaperPatch {
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub venue: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

// ---------- 写入产物 ----------

/// PUT /papers/{id}/tags 与 /papers/{id}/extract 共用。
#[derive(Debug, Clone, Deserialize)]
pub struct WriteValuesRequest {
    pub values: Value,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WriteValuesResponse {
    pub paper_id: String,
    pub kind: String,
    /// 命中的 schema 版本，如 "tag.relevance@v2"；未注册则为 null
    pub schema: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MarkdownQuery {
    #[serde(default)]
    pub pages_total: Option<i64>,
    #[serde(default)]
    pub pages_parsed: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachResponse {
    pub paper_id: String,
    pub kind: String,
    pub path: String,
    pub bytes: usize,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MissingCounts {
    pub pdf: i64,
    pub markdown: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnnotationKindInfo {
    pub kind: String,
    /// 有多少篇文献已有这种标注
    pub papers: i64,
    /// 已注册的 schema 最新版本，无则为 null
    pub schema_version: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnnotationKindsResponse {
    pub kinds: Vec<AnnotationKindInfo>,
}

// ---------- 检索记录 ----------

/// 一次检索（一个库 + 一条检索式）的记录。只记“检索发生了什么”，
/// 不承载文献本身；候选/纳入的区分仍由 papers.source 与标注表达。
#[derive(Debug, Clone, Deserialize)]
pub struct SearchRunInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub executed_at: Option<String>,
    #[serde(default)]
    pub hits: Option<i64>,
    #[serde(default)]
    pub retrieved: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
}

/// 改检索记录用的补丁。和 `SearchRunInput` 的区别在于**能表达“清空”**：
/// 字段缺席 = 不改，字段为 `null` = 清空，字段有值 = 覆盖。
/// 管理页把输入框清空后提交的就是 `null`，否则填错的命中数永远删不掉。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchRunPatch {
    /// 名称是 NOT NULL，只能改名不能清空
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub database: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub query: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub executed_at: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub hits: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub retrieved: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub note: Option<Option<String>>,
}

/// 缺席 → `None`（不改）；显式 `null` → `Some(None)`（清空）；有值 → `Some(Some(v))`。
fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

/// CLI / MCP 只给“要改的字段”，缺省即不改，所以直接映射成 `Some(Some(v))`。
impl From<SearchRunInput> for SearchRunPatch {
    fn from(r: SearchRunInput) -> Self {
        fn up<T>(v: Option<T>) -> Option<Option<T>> {
            v.map(Some)
        }
        Self {
            name: r.name,
            database: up(r.database),
            query: up(r.query),
            executed_at: up(r.executed_at),
            hits: up(r.hits),
            retrieved: up(r.retrieved),
            note: up(r.note),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchRunInfo {
    pub run_id: String,
    pub name: String,
    pub database: Option<String>,
    pub query: Option<String>,
    pub executed_at: Option<String>,
    pub hits: Option<i64>,
    pub retrieved: Option<i64>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct SearchRunListResponse {
    pub items: Vec<SearchRunInfo>,
}

// ---------- 标签（类别） ----------

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCategoryRequest {
    pub name: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryInfo {
    pub category_id: String,
    pub name: String,
    pub note: Option<String>,
    pub paper_count: i64,
}

#[derive(Debug, Serialize)]
pub struct CategoryListResponse {
    pub items: Vec<CategoryInfo>,
    pub uncategorized: i64,
}

/// 项目改名 / 改说明：两个字段都可单独出现，只给一个也合法。
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateProjectRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// 标签改名 / 改说明：同上，可只改其一。
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateCategoryRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssignRequest {
    pub paper_ids: Vec<String>,
    #[serde(default)]
    pub category_ids: Vec<String>,
    /// add | remove | set
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AssignResponse {
    pub mode: String,
    pub paper_count: usize,
    pub link_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryRef {
    pub category_id: String,
    pub name: String,
}

// ---------- 总览 ----------

#[derive(Debug, Serialize)]
pub struct OverviewResponse {
    pub total_papers: i64,
    pub archived: i64,
    /// 至少有一种标注的文献数
    pub annotated: i64,
    pub with_pdf: i64,
    pub parsed: i64,
    pub partial_parse: i64,
    pub uncategorized: i64,
    pub category_count: i64,
    /// 缺少客观产物的篇数
    pub missing: MissingCounts,
    /// 每种标注目的已有多少篇
    pub annotation_kinds: Vec<AnnotationKindInfo>,
}

// ---------- 一致性体检 ----------

#[derive(Debug, Serialize)]
pub struct DoctorIssue {
    /// 孤立目录没有对应文献，此时为 null
    pub paper_id: Option<String>,
    /// pdf | markdown | orphan_dir
    pub kind: String,
    /// stale_path（记录失效但实际文件在）| missing_file（记录与实际都没有）
    /// | unrecorded_file（文件在但库里没记）| orphan_dir（目录没有对应文献）
    pub problem: String,
    pub recorded: Option<String>,
    pub expected: Option<String>,
    pub fixed: bool,
}

#[derive(Debug, Serialize)]
pub struct DoctorResponse {
    pub project_id: String,
    pub papers: i64,
    /// 发现的不一致总数（issues 列表可能被截断，这个数不会）
    pub issue_count: usize,
    pub issues: Vec<DoctorIssue>,
    /// issues 列表超过上限被截断
    pub truncated: bool,
    pub fixed: usize,
    pub ok: bool,
}

// ---------- Schema ----------

#[derive(Debug, Serialize)]
pub struct SchemaInfo {
    pub kind: String,
    pub version: i64,
    pub fields: Value,
}
