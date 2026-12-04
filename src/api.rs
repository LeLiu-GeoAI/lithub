use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::response::{Html, IntoResponse};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::model::*;
use crate::service::Hub;

/// 单次上传上限（PDF 可能很大）。
const MAX_BODY: usize = 128 * 1024 * 1024;

pub fn router(hub: Arc<Hub>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/api/v1/health", get(health))
        // 项目
        .route("/api/v1/projects", get(list_projects).post(create_project))
        .route("/api/v1/projects/{pid}", patch(update_project))
        .route("/api/v1/projects/{pid}", delete(delete_project))
        .route("/api/v1/projects/{pid}/guide", get(project_guide))
        .route(
            "/api/v1/projects/{pid}/search-runs",
            get(list_search_runs).post(add_search_run),
        )
        .route(
            "/api/v1/projects/{pid}/search-runs/{rid}",
            delete(delete_search_run).patch(update_search_run),
        )
        .route("/api/v1/projects/{pid}/overview", get(overview))
        .route(
            "/api/v1/projects/{pid}/doctor",
            get(doctor_report).post(doctor),
        )
        .route(
            "/api/v1/projects/{pid}/annotations",
            get(list_annotation_kinds),
        )
        // 标签
        .route(
            "/api/v1/projects/{pid}/categories",
            get(list_categories).post(create_category),
        )
        .route(
            "/api/v1/projects/{pid}/categories/{cid}",
            patch(update_category),
        )
        .route(
            "/api/v1/projects/{pid}/categories/{cid}",
            delete(delete_category),
        )
        // 文献
        .route("/api/v1/projects/{pid}/import", post(import_papers))
        .route("/api/v1/projects/{pid}/papers", get(list_papers))
        .route("/api/v1/projects/{pid}/papers/assign", post(assign))
        .route("/api/v1/projects/{pid}/papers/{id}", get(get_paper))
        .route("/api/v1/projects/{pid}/papers/{id}", patch(patch_paper))
        .route("/api/v1/projects/{pid}/papers/{id}", delete(delete_paper))
        .route(
            "/api/v1/projects/{pid}/papers/{id}/file",
            get(paper_file),
        )
        .route(
            "/api/v1/projects/{pid}/papers/{id}/path",
            get(paper_path),
        )
        // 写入产物：谁算出来的谁写回来
        .route(
            "/api/v1/projects/{pid}/papers/{id}/annotations/{kind}",
            put(put_annotation),
        )
        .route("/api/v1/projects/{pid}/papers/{id}/pdf", put(put_pdf))
        .route(
            "/api/v1/projects/{pid}/papers/{id}/markdown",
            put(put_markdown),
        )
        .route(
            "/api/v1/projects/{pid}/papers/{id}/images",
            get(list_images),
        )
        .route(
            "/api/v1/projects/{pid}/papers/{id}/images/{name}",
            put(put_image).get(get_image),
        )
        // 约定
        .route(
            "/api/v1/projects/{pid}/schemas",
            get(list_schemas).post(register_schema),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(hub)
}

async fn run_blocking<T, F>(hub: Arc<Hub>, f: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce(&Hub) -> AppResult<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(move || f(&hub)).await {
        Ok(result) => result,
        Err(err) => Err(AppError::internal(err)),
    }
}

async fn index() -> Html<&'static str> {
    Html(crate::webui::INDEX_HTML)
}

async fn health(State(hub): State<Arc<Hub>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "lithub",
        "version": env!("CARGO_PKG_VERSION"),
        "data_root": hub.root.display().to_string(),
    }))
}

// ---------- 项目 ----------

async fn list_projects(State(hub): State<Arc<Hub>>) -> AppResult<Json<ProjectListResponse>> {
    Ok(Json(run_blocking(hub, |h| h.list_projects()).await?))
}

async fn create_project(
    State(hub): State<Arc<Hub>>,
    Json(req): Json<CreateProjectRequest>,
) -> AppResult<Json<ProjectInfo>> {
    Ok(Json(run_blocking(hub, move |h| h.create_project(req)).await?))
}

async fn update_project(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Json(req): Json<UpdateProjectRequest>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        run_blocking(hub, move |h| h.update_project(&pid, req)).await?,
    ))
}

async fn delete_project(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        run_blocking(hub, move |h| h.delete_project(&pid)).await?,
    ))
}

async fn project_guide(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<GuideResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.project_guide(&pid)).await?,
    ))
}

async fn list_search_runs(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<SearchRunListResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.list_search_runs(&pid)).await?,
    ))
}

async fn add_search_run(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Json(req): Json<SearchRunInput>,
) -> AppResult<Json<SearchRunInfo>> {
    Ok(Json(
        run_blocking(hub, move |h| h.add_search_run(&pid, req)).await?,
    ))
}

async fn delete_search_run(
    State(hub): State<Arc<Hub>>,
    Path((pid, rid)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        run_blocking(hub, move |h| h.delete_search_run(&pid, &rid)).await?,
    ))
}

/// 改检索记录：`{rid}` 可以是 run_id 也可以是名称，body 里只给要改的字段；
/// 某一项给 `null` 表示清空（管理页清空输入框就是这么发的）。
async fn update_search_run(
    State(hub): State<Arc<Hub>>,
    Path((pid, rid)): Path<(String, String)>,
    Json(req): Json<SearchRunPatch>,
) -> AppResult<Json<SearchRunInfo>> {
    Ok(Json(
        run_blocking(hub, move |h| h.update_search_run(&pid, &rid, req)).await?,
    ))
}

async fn overview(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<OverviewResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.overview(&pid)).await?,
    ))
}

#[derive(Debug, Default, Deserialize)]
struct DoctorRequest {
    #[serde(default)]
    fix: bool,
}

/// 一致性体检：GET 只报告；POST `{"fix": true}` 顺手把库改对。
async fn doctor(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    body: Bytes,
) -> AppResult<Json<DoctorResponse>> {
    let fix = if body.is_empty() {
        false
    } else {
        serde_json::from_slice::<DoctorRequest>(&body)
            .map_err(|e| AppError::bad_request("BAD_JSON", format!("请求体不是合法 JSON: {e}")))?
            .fix
    };
    Ok(Json(
        run_blocking(hub, move |h| h.doctor(&pid, fix)).await?,
    ))
}

async fn doctor_report(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<DoctorResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.doctor(&pid, false)).await?,
    ))
}

async fn list_annotation_kinds(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<AnnotationKindsResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.list_annotation_kinds(&pid)).await?,
    ))
}

// ---------- 标签 ----------

async fn list_categories(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<CategoryListResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.list_categories(&pid)).await?,
    ))
}

async fn create_category(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Json(req): Json<CreateCategoryRequest>,
) -> AppResult<Json<CategoryInfo>> {
    Ok(Json(
        run_blocking(hub, move |h| h.create_category(&pid, req)).await?,
    ))
}

async fn update_category(
    State(hub): State<Arc<Hub>>,
    Path((pid, cid)): Path<(String, String)>,
    Json(req): Json<UpdateCategoryRequest>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        run_blocking(hub, move |h| h.update_category(&pid, &cid, req)).await?,
    ))
}

async fn delete_category(
    State(hub): State<Arc<Hub>>,
    Path((pid, cid)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        run_blocking(hub, move |h| h.delete_category(&pid, &cid)).await?,
    ))
}

// ---------- 文献 ----------

async fn import_papers(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Json(req): Json<ImportRequest>,
) -> AppResult<Json<ImportResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.import_papers(&pid, req)).await?,
    ))
}

async fn list_papers(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Query(query): Query<PaperQuery>,
) -> AppResult<Json<PaperListResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.list_papers(&pid, query)).await?,
    ))
}

async fn assign(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Json(req): Json<AssignRequest>,
) -> AppResult<Json<AssignResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.assign(&pid, req)).await?,
    ))
}

#[derive(Debug, Deserialize)]
struct DetailQuery {
    #[serde(default)]
    max_chars: Option<usize>,
}

async fn get_paper(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
    Query(q): Query<DetailQuery>,
) -> AppResult<Json<PaperDetail>> {
    // 0 表示不返回正文（只取元数据），供 agent / worker 省流量
    let max_chars = q.max_chars.unwrap_or(12_000).min(2_000_000);
    Ok(Json(
        run_blocking(hub, move |h| h.get_paper(&pid, &id, max_chars)).await?,
    ))
}

async fn patch_paper(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
    Json(req): Json<PaperPatch>,
) -> AppResult<Json<PaperDetail>> {
    Ok(Json(
        run_blocking(hub, move |h| h.patch_paper(&pid, &id, req)).await?,
    ))
}

async fn delete_paper(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        run_blocking(hub, move |h| h.delete_paper(&pid, &id)).await?,
    ))
}

#[derive(Debug, Deserialize)]
struct FileQuery {
    kind: String,
}

async fn paper_file(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
) -> AppResult<axum::response::Response> {
    let kind = q.kind.clone();
    let (bytes, mime) = run_blocking(hub, move |h| {
        let path = h.paper_file(&pid, &id, &kind)?;
        let bytes = std::fs::read(&path).map_err(AppError::internal)?;
        let mime = if path.extension().and_then(|e| e.to_str()) == Some("pdf") {
            "application/pdf"
        } else {
            "text/markdown; charset=utf-8"
        };
        Ok((bytes, mime))
    })
    .await?;
    axum::response::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, mime)
        .body(axum::body::Body::from(bytes))
        .map_err(AppError::internal)
}

async fn paper_path(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
) -> AppResult<Json<Value>> {
    let kind = q.kind.clone();
    let paper_id = id.clone();
    let (path, bytes) = run_blocking(hub, move |h| {
        let path = h.paper_file(&pid, &id, &kind)?;
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Ok((path, bytes))
    })
    .await?;
    Ok(Json(json!({
        "paper_id": paper_id,
        "kind": q.kind,
        "path": path.display().to_string(),
        "bytes": bytes,
    })))
}

async fn put_annotation(
    State(hub): State<Arc<Hub>>,
    Path((pid, id, kind)): Path<(String, String, String)>,
    Json(req): Json<WriteValuesRequest>,
) -> AppResult<Json<WriteValuesResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.write_annotation(&pid, &id, &kind, req)).await?,
    ))
}

async fn put_pdf(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
    body: Bytes,
) -> AppResult<Json<AttachResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.attach_pdf(&pid, &id, &body)).await?,
    ))
}

async fn put_markdown(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
    Query(meta): Query<MarkdownQuery>,
    body: Bytes,
) -> AppResult<Json<AttachResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.attach_markdown(&pid, &id, &body, meta)).await?,
    ))
}

async fn list_images(
    State(hub): State<Arc<Hub>>,
    Path((pid, id)): Path<(String, String)>,
) -> AppResult<Json<ImageListResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.list_images(&pid, &id)).await?,
    ))
}

async fn put_image(
    State(hub): State<Arc<Hub>>,
    Path((pid, id, name)): Path<(String, String, String)>,
    body: Bytes,
) -> AppResult<Json<ImageAttachResponse>> {
    Ok(Json(
        run_blocking(hub, move |h| h.attach_image(&pid, &id, &name, &body)).await?,
    ))
}

async fn get_image(
    State(hub): State<Arc<Hub>>,
    Path((pid, id, name)): Path<(String, String, String)>,
) -> AppResult<axum::response::Response> {
    let ctype = crate::service::image_content_type(&name)
        .ok_or_else(|| AppError::bad_request("BAD_IMAGE_NAME", "不支持的图片格式"))?;
    let data = run_blocking(hub, move |h| {
        let path = h.image_path(&pid, &id, &name)?;
        std::fs::read(&path).map_err(AppError::from)
    })
    .await?;
    Ok(([(CONTENT_TYPE, ctype)], data).into_response())
}

// ---------- Schema ----------

async fn register_schema(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<SchemaInfo>> {
    Ok(Json(
        run_blocking(hub, move |h| h.register_schema(&pid, &body)).await?,
    ))
}

async fn list_schemas(
    State(hub): State<Arc<Hub>>,
    Path(pid): Path<String>,
) -> AppResult<Json<Vec<SchemaInfo>>> {
    Ok(Json(
        run_blocking(hub, move |h| h.list_schemas(&pid)).await?,
    ))
}
