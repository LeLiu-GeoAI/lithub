use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::db;
use crate::error::{AppError, AppResult};
use crate::guide;
use crate::model::*;
use crate::schema::{self, SchemaDef};
use crate::storage;
use crate::util::{compute_paper_id, now_ts, short_id};

/// 一个项目一个文件夹一个库。Hub 只做两件事：
///   1. 管项目目录（建、改名、移到回收站）
///   2. 把请求路由到对应项目的 project.db
pub struct Hub {
    pub root: PathBuf,
    projects_dir: PathBuf,
    cache: Mutex<HashMap<String, Arc<Mutex<Connection>>>>,
    /// 高频写入（attach / 标注）时给说明重建节流，避免每条都重渲染一遍 README
    guide_at: Mutex<HashMap<String, Instant>>,
}

impl Hub {
    pub fn open(root: PathBuf) -> anyhow::Result<Self> {
        // 统一分隔符：`--data-dir C:/x` 与 `C:\x` 若混用，join 出来的路径会写成
        // `C:/x\projects\...`，虽然能用，但落库和展示都难看，也会让字符串比对失效。
        #[cfg(windows)]
        let root = PathBuf::from(root.to_string_lossy().replace('/', "\\"));
        let projects_dir = root.join("projects");
        storage::ensure_dir(&projects_dir)?;
        Ok(Self {
            root,
            projects_dir,
            cache: Mutex::new(HashMap::new()),
            guide_at: Mutex::new(HashMap::new()),
        })
    }

    fn valid_project_id(pid: &str) -> bool {
        !pid.is_empty()
            && pid.len() <= 64
            && pid
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }

    fn project_dir(&self, pid: &str) -> AppResult<PathBuf> {
        if !Self::valid_project_id(pid) {
            return Err(AppError::not_found(
                "PROJECT_NOT_FOUND",
                format!("项目 ID 不合法: {pid}"),
            ));
        }
        let dir = self.projects_dir.join(pid);
        if !dir.join("project.db").is_file() {
            return Err(AppError::not_found(
                "PROJECT_NOT_FOUND",
                format!("项目不存在: {pid}"),
            ));
        }
        Ok(dir)
    }

    fn conn(&self, pid: &str) -> AppResult<Arc<Mutex<Connection>>> {
        if let Some(hit) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(pid)
            .cloned()
        {
            return Ok(hit);
        }
        let dir = self.project_dir(pid)?;
        let conn = db::open_project(&dir).map_err(AppError::internal)?;
        let arc = Arc::new(Mutex::new(conn));
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(pid.to_string(), arc.clone());
        Ok(arc)
    }

    fn lock(conn: &Arc<Mutex<Connection>>) -> MutexGuard<'_, Connection> {
        conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// paper_id 会拼进文件路径，只允许安全字符。
    fn safe_paper_id(paper_id: &str) -> AppResult<()> {
        let ok = !paper_id.is_empty()
            && paper_id.len() <= 64
            && paper_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if ok {
            Ok(())
        } else {
            Err(AppError::bad_request(
                "BAD_PAPER_ID",
                format!("paper_id 不合法: {paper_id}"),
            ))
        }
    }

    // ------------------------------------------------------------------
    // 项目
    // ------------------------------------------------------------------

    pub fn list_projects(&self) -> AppResult<ProjectListResponse> {
        let entries = fs::read_dir(&self.projects_dir).map_err(AppError::internal)?;
        let mut projects = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let pid = entry.file_name().to_string_lossy().to_string();
            if !Self::valid_project_id(&pid) || !path.join("project.db").is_file() {
                continue;
            }
            let conn_arc = match self.conn(&pid) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let conn = Self::lock(&conn_arc);
            let meta: Option<(String, Option<String>, String)> = conn
                .query_row(
                    "SELECT name, description, created_at FROM project WHERE project_id = ?1",
                    [&pid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((name, description, created_at)) = meta else {
                continue;
            };
            let (total_papers, annotated, missing) = project_counts(&conn)?;
            projects.push(ProjectInfo {
                project_id: pid,
                name,
                description,
                dir: path.display().to_string(),
                created_at,
                total_papers,
                annotated,
                missing,
            });
        }
        projects.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        let total_papers = projects.iter().map(|p| p.total_papers).sum();
        Ok(ProjectListResponse {
            projects,
            total_papers,
        })
    }

    pub fn create_project(&self, req: CreateProjectRequest) -> AppResult<ProjectInfo> {
        let name = req.name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::bad_request("EMPTY_NAME", "项目名不能为空"));
        }
        let pid = format!("prj_{}", short_id());
        let dir = self.projects_dir.join(&pid);
        let conn = db::open_project(&dir).map_err(AppError::internal)?;
        let now = now_ts();
        conn.execute(
            "INSERT INTO project (project_id, name, description, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![pid, name, req.description, now],
        )?;
        self.write_guide(&dir, &pid, &conn)?;
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(pid.clone(), Arc::new(Mutex::new(conn)));
        Ok(ProjectInfo {
            project_id: pid,
            name,
            description: req.description,
            dir: dir.display().to_string(),
            created_at: now,
            total_papers: 0,
            annotated: 0,
            missing: MissingCounts {
                pdf: 0,
                markdown: 0,
            },
        })
    }

    /// 改项目名 / 改说明。两者都可单独给；都不给就是空请求。
    pub fn update_project(&self, pid: &str, req: UpdateProjectRequest) -> AppResult<Value> {
        let name = match req.name.as_deref().map(str::trim) {
            Some("") => {
                return Err(AppError::bad_request("EMPTY_NAME", "项目名不能为空"))
            }
            Some(n) => Some(n.to_string()),
            None => None,
        };
        if name.is_none() && req.description.is_none() {
            return Err(AppError::bad_request(
                "EMPTY_PATCH",
                "name 与 description 至少给一个",
            ));
        }
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let n = conn.execute(
            "UPDATE project SET name = COALESCE(?2, name), description = COALESCE(?3, description)
              WHERE project_id = ?1",
            params![pid, name, req.description],
        )?;
        if n == 0 {
            return Err(AppError::not_found("PROJECT_NOT_FOUND", "项目不存在"));
        }
        self.write_guide(&dir, pid, &conn)?;
        let current: String = conn.query_row(
            "SELECT name FROM project WHERE project_id = ?1",
            [pid],
            |r| r.get(0),
        )?;
        drop(conn);
        Ok(json!({ "project_id": pid, "name": current }))
    }

    pub fn delete_project(&self, pid: &str) -> AppResult<Value> {
        let dir = self.project_dir(pid)?;
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(pid);
        let trash = self.root.join("_trash");
        storage::ensure_dir(&trash)?;
        let dest = trash.join(format!("{pid}_{}", short_id()));
        fs::rename(&dir, &dest).map_err(|e| {
            AppError::internal(format!(
                "项目文件被占用，暂时无法移走（可能正在读写）: {e}"
            ))
        })?;
        Ok(json!({ "deleted": pid, "moved_to": dest.display().to_string() }))
    }

    pub fn project_guide(&self, pid: &str) -> AppResult<GuideResponse> {
        let dir = self.project_dir(pid)?;
        let path = dir.join(guide::FILE_NAME);
        {
            let conn_arc = self.conn(pid)?;
            let conn = Self::lock(&conn_arc);
            self.write_guide(&dir, pid, &conn)?;
        }
        let markdown = fs::read_to_string(&path).map_err(AppError::internal)?;
        Ok(GuideResponse {
            project_id: pid.to_string(),
            path: path.display().to_string(),
            read_only: true,
            markdown,
        })
    }

    // README 用「只读」表达它是生成物：想改内容就去改 description / note。
    #[allow(clippy::permissions_set_readonly_false)]
    fn write_guide(&self, dir: &Path, pid: &str, conn: &Connection) -> AppResult<()> {
        let data = Self::collect_guide_data(pid, conn)?;
        let path = dir.join(guide::FILE_NAME);
        if path.exists() {
            let mut perms = fs::metadata(&path).map_err(AppError::internal)?.permissions();
            perms.set_readonly(false);
            fs::set_permissions(&path, perms).map_err(AppError::internal)?;
        }
        fs::write(&path, guide::render(&data)).map_err(AppError::internal)?;
        let mut perms = fs::metadata(&path).map_err(AppError::internal)?.permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).map_err(AppError::internal)?;
        self.guide_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(pid.to_string(), Instant::now());
        Ok(())
    }

    /// 高频写入路径（attach / 标注 / 单篇修改）用它刷新说明：
    /// 同一项目 2 秒内只重渲染一次；失败只记日志——说明刷新不该让写回失败。
    /// 需要立即可见时用 `project_guide`（`GET /guide`），它总是重渲染。
    fn refresh_guide(&self, pid: &str, conn: &Connection) {
        const MIN_INTERVAL: Duration = Duration::from_secs(2);
        {
            let guard = self.guide_at.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(last) = guard.get(pid) {
                if last.elapsed() < MIN_INTERVAL {
                    return;
                }
            }
        }
        let dir = match self.project_dir(pid) {
            Ok(dir) => dir,
            Err(e) => {
                tracing::warn!("刷新项目说明失败（{pid}）：{e}");
                return;
            }
        };
        if let Err(e) = self.write_guide(&dir, pid, conn) {
            tracing::warn!("刷新项目说明失败（{pid}）：{e}");
        }
    }

    /// 说明是数据，不是模板：README 的每一节都从库里现查。
    fn collect_guide_data(pid: &str, conn: &Connection) -> AppResult<guide::GuideData> {
        let (name, description): (String, Option<String>) = conn
            .query_row(
                "SELECT name, description FROM project WHERE project_id = ?1",
                [pid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_else(|| (pid.to_string(), None));

        let (total, with_pdf, parsed, archived): (i64, i64, i64, i64) = conn.query_row(
            "SELECT COUNT(*),
                    SUM(pdf_path IS NOT NULL AND pdf_path <> ''),
                    SUM(md_path IS NOT NULL AND md_path <> ''),
                    SUM(archived = 1)
               FROM papers",
            [],
            |r| {
                let opt = |i: usize| r.get::<_, Option<i64>>(i).map(|v| v.unwrap_or(0));
                Ok((r.get(0)?, opt(1)?, opt(2)?, opt(3)?))
            },
        )?;

        let mut cstmt = conn.prepare(
            "SELECT c.name, IFNULL(c.note, ''),
                    (SELECT COUNT(*) FROM paper_categories pc WHERE pc.category_id = c.category_id)
               FROM categories c ORDER BY c.created_at",
        )?;
        let categories = cstmt
            .query_map([], |r| {
                Ok(guide::GuideCategory {
                    name: r.get(0)?,
                    note: r.get(1)?,
                    papers: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut sstmt = conn.prepare(
            "SELECT IFNULL(NULLIF(source, ''), '（未标注来源）') AS src, COUNT(*)
               FROM papers GROUP BY source ORDER BY COUNT(*) DESC, src",
        )?;
        let sources = sstmt
            .query_map([], |r| {
                Ok(guide::GuideSource {
                    source: r.get(0)?,
                    papers: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let annotations = annotation_kinds(conn)?
            .into_iter()
            .map(|a| guide::GuideAnnotation {
                kind: a.kind,
                papers: a.papers,
                schema_version: a.schema_version,
            })
            .collect();

        let mut rstmt = conn.prepare(
            "SELECT name, IFNULL(database, ''), IFNULL(executed_at, ''), hits, retrieved,
                    IFNULL(note, ''), IFNULL(query, '')
               FROM search_runs ORDER BY created_at",
        )?;
        let search_runs = rstmt
            .query_map([], |r| {
                Ok(guide::GuideSearchRun {
                    name: r.get(0)?,
                    database: r.get(1)?,
                    executed_at: r.get(2)?,
                    hits: r.get(3)?,
                    retrieved: r.get(4)?,
                    note: r.get(5)?,
                    query: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(guide::GuideData {
            project_id: pid.to_string(),
            project_name: name,
            description: description.unwrap_or_default(),
            total_papers: total,
            with_pdf,
            parsed,
            archived,
            categories,
            sources,
            annotations,
            search_runs,
        })
    }

    // ------------------------------------------------------------------
    // 检索记录
    // ------------------------------------------------------------------

    pub fn add_search_run(&self, pid: &str, req: SearchRunInput) -> AppResult<SearchRunInfo> {
        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        if name.is_empty() {
            return Err(AppError::bad_request("EMPTY_NAME", "检索名称不能为空"));
        }
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let run_id = format!("run_{}", short_id());
        let created_at = now_ts();
        let executed_at = req.executed_at.unwrap_or_else(|| created_at.clone());
        conn.execute(
            "INSERT INTO search_runs
                (run_id, name, database, query, executed_at, hits, retrieved, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                run_id,
                name,
                req.database,
                req.query,
                executed_at,
                req.hits,
                req.retrieved,
                req.note,
                created_at
            ],
        )?;
        self.write_guide(&dir, pid, &conn)?;
        Ok(conn.query_row(SELECT_RUN, [&run_id], search_run_from_row)?)
    }

    pub fn list_search_runs(&self, pid: &str) -> AppResult<SearchRunListResponse> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let mut stmt = conn.prepare(
            "SELECT run_id, name, database, query, executed_at, hits, retrieved, note, created_at
               FROM search_runs ORDER BY created_at",
        )?;
        let items = stmt
            .query_map([], search_run_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(SearchRunListResponse { items })
    }

    /// 改一条检索记录：`key` 可以是 run_id 也可以是名称，只给要改的字段。
    /// 删除+重建会把 created_at 顶到末尾、打乱 s01→s13 的顺序，所以改要能原地改。
    /// 字段缺席=不改，显式 `null`=清空（管理页清空输入框走的就是这条）。
    pub fn update_search_run(
        &self,
        pid: &str,
        key: &str,
        req: impl Into<SearchRunPatch>,
    ) -> AppResult<SearchRunInfo> {
        let req: SearchRunPatch = req.into();
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let run_id = resolve_search_run(&conn, key)?;
        let name = match req.name.as_deref().map(str::trim) {
            Some("") => return Err(AppError::bad_request("EMPTY_NAME", "检索名称不能为空")),
            other => other.map(str::to_string),
        };
        if matches!(req.hits, Some(Some(h)) if h < 0) {
            return Err(AppError::bad_request("INVALID_COUNT", "命中数不能为负"));
        }
        if matches!(req.retrieved, Some(Some(r)) if r < 0) {
            return Err(AppError::bad_request("INVALID_COUNT", "取回数不能为负"));
        }
        // 每个可选字段用「是否给值 + 新值」两个参数表达，
        // 这样 `Some(None)` 能真正写成 NULL，而 `None` 保持原值。
        let (set_db, db) = split(req.database);
        let (set_q, q) = split(req.query);
        let (set_at, at) = split(req.executed_at);
        let (set_hits, hits) = split(req.hits);
        let (set_ret, ret) = split(req.retrieved);
        let (set_note, note) = split(req.note);
        conn.execute(
            "UPDATE search_runs SET
                name = COALESCE(?2, name),
                database = CASE WHEN ?3 THEN ?4 ELSE database END,
                query = CASE WHEN ?5 THEN ?6 ELSE query END,
                executed_at = CASE WHEN ?7 THEN ?8 ELSE executed_at END,
                hits = CASE WHEN ?9 THEN ?10 ELSE hits END,
                retrieved = CASE WHEN ?11 THEN ?12 ELSE retrieved END,
                note = CASE WHEN ?13 THEN ?14 ELSE note END
              WHERE run_id = ?1",
            params![
                run_id, name, set_db, db, set_q, q, set_at, at, set_hits, hits, set_ret, ret, set_note,
                note
            ],
        )?;
        self.write_guide(&dir, pid, &conn)?;
        Ok(conn.query_row(SELECT_RUN, [&run_id], search_run_from_row)?)
    }

    pub fn delete_search_run(&self, pid: &str, run_id: &str) -> AppResult<Value> {
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let n = conn.execute("DELETE FROM search_runs WHERE run_id = ?1", [run_id])?;
        if n == 0 {
            return Err(AppError::not_found("RUN_NOT_FOUND", "检索记录不存在"));
        }
        self.write_guide(&dir, pid, &conn)?;
        Ok(json!({ "deleted": run_id }))
    }

    // ------------------------------------------------------------------
    // Schema
    // ------------------------------------------------------------------

    pub fn register_schema(&self, pid: &str, body: &Value) -> AppResult<SchemaInfo> {
        let mut def: SchemaDef = serde_json::from_value(body.clone())
            .map_err(|e| AppError::bad_request("INVALID_SCHEMA", format!("Schema 格式错误: {e}")))?;
        def.validate_shape()
            .map_err(|e| AppError::bad_request("INVALID_SCHEMA", e))?;
        let kind = normalize_annotation_kind(&def.kind)?;
        def.kind = kind.clone();
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let version: i64 = conn.query_row(
            "SELECT IFNULL(MAX(version), 0) + 1 FROM schemas WHERE kind = ?1",
            [&kind],
            |r| r.get(0),
        )?;
        let fields = serde_json::to_value(&def.fields).map_err(AppError::internal)?;
        conn.execute(
            "INSERT INTO schemas (kind, version, definition_json, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![
                kind,
                version,
                serde_json::to_string(&def).map_err(AppError::internal)?,
                now_ts()
            ],
        )?;
        Ok(SchemaInfo {
            kind,
            version,
            fields,
        })
    }

    pub fn list_schemas(&self, pid: &str) -> AppResult<Vec<SchemaInfo>> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let mut stmt =
            conn.prepare("SELECT kind, MAX(version) FROM schemas GROUP BY kind ORDER BY kind")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for (kind, version) in rows {
            let fields = conn
                .query_row(
                    "SELECT definition_json FROM schemas WHERE kind = ?1 AND version = ?2",
                    params![kind, version],
                    |r| r.get::<_, String>(0),
                )
                .map(|s| {
                    serde_json::from_str::<SchemaDef>(&s)
                        .ok()
                        .and_then(|d| serde_json::to_value(d.fields).ok())
                        .unwrap_or(Value::Null)
                })?;
            out.push(SchemaInfo {
                kind,
                version,
                fields,
            });
        }
        Ok(out)
    }

    fn active_schema(conn: &Connection, kind: &str) -> AppResult<Option<(i64, SchemaDef)>> {
        let row: Option<(i64, String)> = conn
            .query_row(
                "SELECT version, definition_json FROM schemas WHERE kind = ?1 ORDER BY version DESC LIMIT 1",
                [kind],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(v, raw)| serde_json::from_str::<SchemaDef>(&raw).ok().map(|d| (v, d))))
    }

    // ------------------------------------------------------------------
    // 导入
    // ------------------------------------------------------------------

    pub fn import_papers(&self, pid: &str, req: ImportRequest) -> AppResult<ImportResponse> {
        if req.items.is_empty() {
            return Err(AppError::bad_request("EMPTY_IMPORT", "items 为空"));
        }
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let mut conn = Self::lock(&conn_arc);
        let tx = conn.transaction()?;
        let now = now_ts();
        let mut out = ImportResponse {
            inserted: 0,
            updated: 0,
            skipped: 0,
        };

        if let Some(cid) = req.category_id.as_deref() {
            let ok: i64 = tx.query_row(
                "SELECT COUNT(*) FROM categories WHERE category_id = ?1",
                [cid],
                |r| r.get(0),
            )?;
            if ok == 0 {
                return Err(AppError::not_found("CATEGORY_NOT_FOUND", "标签不存在"));
            }
        }

        for item in &req.items {
            let title = item.title.trim();
            if title.is_empty() {
                out.skipped += 1;
                continue;
            }
            let (paper_id, _) = compute_paper_id(
                item.doi.as_deref(),
                item.arxiv_id.as_deref(),
                title,
                item.year,
                &item.authors,
            );
            let exists: i64 = tx.query_row(
                "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
                [&paper_id],
                |r| r.get(0),
            )?;
            let authors_json = serde_json::to_string(&item.authors).map_err(AppError::internal)?;
            let source_meta = if item.extra.is_empty() {
                None
            } else {
                Some(serde_json::to_string(&item.extra).map_err(AppError::internal)?)
            };

            if exists == 0 {
                tx.execute(
                    "INSERT INTO papers (paper_id, doi, arxiv_id, title, year, authors_json,
                        abstract_text, venue, source, source_meta_json, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
                    params![
                        paper_id,
                        item.doi,
                        item.arxiv_id,
                        title,
                        item.year,
                        authors_json,
                        item.abstract_text,
                        item.venue,
                        req.source,
                        source_meta,
                        now
                    ],
                )?;
                out.inserted += 1;
            } else if req.overwrite {
                tx.execute(
                    "UPDATE papers SET doi = COALESCE(?2, doi), arxiv_id = COALESCE(?3, arxiv_id),
                        title = ?4, year = COALESCE(?5, year),
                        authors_json = CASE WHEN ?6 = '[]' THEN authors_json ELSE ?6 END,
                        abstract_text = COALESCE(?7, abstract_text), venue = COALESCE(?8, venue),
                        source_meta_json = COALESCE(?9, source_meta_json), updated_at = ?10
                      WHERE paper_id = ?1",
                    params![
                        paper_id,
                        item.doi,
                        item.arxiv_id,
                        title,
                        item.year,
                        authors_json,
                        item.abstract_text,
                        item.venue,
                        source_meta,
                        now
                    ],
                )?;
                out.updated += 1;
            } else {
                out.skipped += 1;
            }

            if let Some(cid) = req.category_id.as_deref() {
                tx.execute(
                    "INSERT OR IGNORE INTO paper_categories (paper_id, category_id, added_at)
                     VALUES (?1, ?2, ?3)",
                    params![paper_id, cid, now],
                )?;
            }
        }
        tx.commit()?;
        self.write_guide(&dir, pid, &conn)?;
        Ok(out)
    }

    // ------------------------------------------------------------------
    // 文献查询
    // ------------------------------------------------------------------

    pub fn list_papers(&self, pid: &str, q: PaperQuery) -> AppResult<PaperListResponse> {
        let limit = q.limit.unwrap_or(50).clamp(1, 500);
        let offset = q.offset.unwrap_or(0);
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);

        let mut clauses: Vec<String> = vec!["1=1".to_string()];
        let mut args: Vec<rusqlite::types::Value> = Vec::new();
        use rusqlite::types::Value as SqlValue;

        if let Some(kw) = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let like = format!("%{kw}%");
            clauses.push(
                "(p.title LIKE ? OR IFNULL(p.doi,'') LIKE ? OR IFNULL(p.arxiv_id,'') LIKE ?
                  OR IFNULL(p.abstract_text,'') LIKE ?)"
                    .to_string(),
            );
            for _ in 0..4 {
                args.push(SqlValue::Text(like.clone()));
            }
        }
        if let Some(raw) = q.category_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            // 和 CLI 的 --tag 保持一致：ID 与名字都能用，否则 agent 传名字会静默查到 0 篇。
            let cid = resolve_category_arg(&conn, raw)?;
            clauses.push(
                "EXISTS (SELECT 1 FROM paper_categories pc
                  WHERE pc.paper_id = p.paper_id AND pc.category_id = ?)"
                    .to_string(),
            );
            args.push(SqlValue::Text(cid));
        }
        if q.uncategorized.unwrap_or(false) {
            clauses.push(
                "NOT EXISTS (SELECT 1 FROM paper_categories pc WHERE pc.paper_id = p.paper_id)"
                    .to_string(),
            );
        }
        if let Some(v) = q.venue.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("IFNULL(p.venue,'') LIKE ?".to_string());
            args.push(SqlValue::Text(format!("%{v}%")));
        }
        if let Some(from) = q.year_from {
            clauses.push("p.year >= ?".to_string());
            args.push(SqlValue::Integer(from));
        }
        if let Some(to) = q.year_to {
            clauses.push("p.year <= ?".to_string());
            args.push(SqlValue::Integer(to));
        }
        if let Some(raw) = q.missing.as_deref().filter(|s| !s.is_empty()) {
            let kind = artifact_column(raw).ok_or_else(|| {
                AppError::bad_request(
                    "BAD_ARTIFACT",
                    format!("missing 只能是 pdf / markdown，收到 {raw}"),
                )
            })?;
            clauses.push(format!("IFNULL({kind}, '') = ''"));
        }
        if let Some(raw) = q.has.as_deref().filter(|s| !s.is_empty()) {
            let kind = artifact_column(raw).ok_or_else(|| {
                AppError::bad_request(
                    "BAD_ARTIFACT",
                    format!("has 只能是 pdf / markdown，收到 {raw}"),
                )
            })?;
            clauses.push(format!("IFNULL({kind}, '') <> ''"));
        }
        if let Some(kind) = q
            .missing_annotation
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            clauses.push(
                "NOT EXISTS (SELECT 1 FROM annotations a
                  WHERE a.paper_id = p.paper_id AND a.kind = ?)"
                    .to_string(),
            );
            args.push(SqlValue::Text(kind.to_string()));
        }
        if let Some(kind) = q
            .has_annotation
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            clauses.push(
                "EXISTS (SELECT 1 FROM annotations a
                  WHERE a.paper_id = p.paper_id AND a.kind = ?)"
                    .to_string(),
            );
            args.push(SqlValue::Text(kind.to_string()));
        }
        if q.partial.unwrap_or(false) {
            clauses.push(
                "p.md_pages_total IS NOT NULL AND p.md_pages_parsed IS NOT NULL
                 AND p.md_pages_parsed < p.md_pages_total"
                    .to_string(),
            );
        }
        match q.archived {
            Some(true) => clauses.push("p.archived = 1".to_string()),
            Some(false) => clauses.push("p.archived = 0".to_string()),
            None => {}
        }
        let where_sql = clauses.join(" AND ");
        let order = match q.order.as_deref() {
            Some("year") => "ORDER BY p.year DESC NULLS LAST, p.title",
            Some("title") => "ORDER BY p.title",
            _ => "ORDER BY p.updated_at DESC, p.paper_id",
        };

        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM papers p WHERE {where_sql}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get(0),
        )?;

        let mut list_args = args.clone();
        list_args.push(SqlValue::Integer(limit as i64));
        list_args.push(SqlValue::Integer(offset as i64));
        let sql = format!(
            "SELECT p.paper_id, p.title, p.year, p.doi, p.venue,
                    (SELECT json_group_array(a.kind) FROM annotations a
                      WHERE a.paper_id = p.paper_id),
                    p.pdf_path, p.md_path, p.md_pages_total, p.md_pages_parsed,
                    p.archived, p.created_at, p.updated_at
             FROM papers p WHERE {where_sql} {order} LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map(rusqlite::params_from_iter(list_args.iter()), |row| {
                let annotations: Vec<String> = row
                    .get::<_, Option<String>>(5)?
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
                    .unwrap_or_default();
                let total_pages: Option<i64> = row.get(8)?;
                let parsed_pages: Option<i64> = row.get(9)?;
                let has_pdf = row.get::<_, Option<String>>(6)?.is_some();
                let has_markdown = row.get::<_, Option<String>>(7)?.is_some();
                Ok(PaperSummary {
                    paper_id: row.get(0)?,
                    title: row.get(1)?,
                    year: row.get(2)?,
                    doi: row.get(3)?,
                    venue: row.get(4)?,
                    annotations,
                    has_pdf,
                    has_markdown,
                    md_partial: matches!((total_pages, parsed_pages), (Some(t), Some(p)) if p < t),
                    archived: row.get::<_, i64>(10)? != 0,
                    missing: missing_of(has_pdf, has_markdown),
                    created_at: row.get(11)?,
                    updated_at: row.get(12)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(PaperListResponse {
            total,
            limit,
            offset,
            items,
        })
    }

    pub fn get_paper(&self, pid: &str, paper_id: &str, max_chars: usize) -> AppResult<PaperDetail> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let row = conn
            .query_row(
                "SELECT paper_id, title, year, doi, arxiv_id, venue, authors_json, abstract_text,
                        source, source_meta_json, md_path, md_pages_total, md_pages_parsed,
                        archived, note, created_at, updated_at
                   FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, Option<String>>(8)?,
                        r.get::<_, Option<String>>(9)?,
                        r.get::<_, Option<String>>(10)?,
                        r.get::<_, Option<i64>>(11)?,
                        r.get::<_, Option<i64>>(12)?,
                        r.get::<_, i64>(13)?,
                        r.get::<_, Option<String>>(14)?,
                        r.get::<_, String>(15)?,
                        r.get::<_, String>(16)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| {
                AppError::not_found("PAPER_NOT_FOUND", format!("文献不存在: {paper_id}"))
            })?;

        let (
            pid_row, title, year, doi, arxiv_id, venue, authors_raw, abstract_text, source,
            source_meta, md_path, pages_total, pages_parsed, archived, note, created_at,
            updated_at,
        ) = row;

        let markdown = if max_chars == 0 {
            None
        } else {
            md_path.as_deref().and_then(|path| {
                let text = fs::read_to_string(path).ok()?;
                if text.chars().count() > max_chars {
                    Some(text.chars().take(max_chars).collect())
                } else {
                    Some(text)
                }
            })
        };

        let categories = paper_categories(&conn, paper_id)?;
        let annotations = paper_annotations(&conn, paper_id)?;
        let missing = missing_for(&conn, paper_id)?;
        drop(conn);
        let images = self.list_images(pid, paper_id)?.images;

        Ok(PaperDetail {
            paper_id: pid_row,
            title,
            year,
            doi,
            arxiv_id,
            venue,
            authors: authors_raw
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default(),
            abstract_text,
            source,
            source_meta: source_meta.as_deref().and_then(|s| serde_json::from_str(s).ok()),
            annotations,
            images,
            markdown,
            md_pages_total: pages_total,
            md_pages_parsed: pages_parsed,
            md_partial: matches!((pages_total, pages_parsed), (Some(t), Some(p)) if p < t),
            archived: archived != 0,
            note,
            categories,
            missing,
            created_at,
            updated_at,
        })
    }

    pub fn paper_file(&self, pid: &str, paper_id: &str, kind: &str) -> AppResult<PathBuf> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let (pdf, md): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT pdf_path, md_path FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| {
                AppError::not_found("PAPER_NOT_FOUND", format!("文献不存在: {paper_id}"))
            })?;
        let raw = match kind {
            "pdf" => pdf,
            "markdown" | "md" => md,
            other => {
                return Err(AppError::bad_request(
                    "BAD_KIND",
                    format!("kind 只能是 pdf 或 markdown，收到 {other}"),
                ))
            }
        };
        let path = raw
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::not_found("ARTIFACT_MISSING", format!("该文献还没有 {kind}")))?;
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(AppError::not_found(
                "ARTIFACT_FILE_MISSING",
                format!("记录存在但文件丢失: {}", path.display()),
            ));
        }
        Ok(path)
    }

    pub fn patch_paper(&self, pid: &str, paper_id: &str, patch: PaperPatch) -> AppResult<PaperDetail> {
        if let Some(title) = patch.title.as_deref() {
            if title.trim().is_empty() {
                return Err(AppError::bad_request("EMPTY_TITLE", "标题不能为空"));
            }
        }
        {
            let conn_arc = self.conn(pid)?;
            let conn = Self::lock(&conn_arc);
            let n = conn.execute(
                "UPDATE papers SET note = COALESCE(?2, note),
                    archived = COALESCE(?3, archived), year = COALESCE(?4, year),
                    venue = COALESCE(?5, venue), title = COALESCE(?6, title), updated_at = ?7
                  WHERE paper_id = ?1",
                params![
                    paper_id,
                    patch.note,
                    patch.archived.map(|b| if b { 1 } else { 0 }),
                    patch.year,
                    patch.venue,
                    patch.title,
                    now_ts()
                ],
            )?;
            if n == 0 {
                return Err(AppError::not_found("PAPER_NOT_FOUND", "文献不存在"));
            }
            self.refresh_guide(pid, &conn);
        }
        self.get_paper(pid, paper_id, 12_000)
    }

    pub fn delete_paper(&self, pid: &str, paper_id: &str) -> AppResult<Value> {
        Self::safe_paper_id(paper_id)?;
        {
            let conn_arc = self.conn(pid)?;
            let mut conn = Self::lock(&conn_arc);
            let tx = conn.transaction()?;
            let exists: i64 = tx.query_row(
                "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| r.get(0),
            )?;
            if exists == 0 {
                return Err(AppError::not_found("PAPER_NOT_FOUND", "文献不存在"));
            }
            tx.execute("DELETE FROM paper_categories WHERE paper_id = ?1", [paper_id])?;
            tx.execute("DELETE FROM annotations WHERE paper_id = ?1", [paper_id])?;
            tx.execute("DELETE FROM papers WHERE paper_id = ?1", [paper_id])?;
            tx.commit()?;
            self.refresh_guide(pid, &conn);
        }
        let dir = self.project_dir(pid)?.join("papers").join(paper_id);
        storage::remove_dir_all_if_exists(&dir).ok();
        Ok(json!({ "deleted": paper_id }))
    }

    // ------------------------------------------------------------------
    // 写入产物（调用方计算好后直接写回来）
    // ------------------------------------------------------------------

    pub fn write_annotation(
        &self,
        pid: &str,
        paper_id: &str,
        kind: &str,
        req: WriteValuesRequest,
    ) -> AppResult<WriteValuesResponse> {
        Self::safe_paper_id(paper_id)?;
        let kind = normalize_annotation_kind(kind)?;
        let values = req
            .values
            .as_object()
            .ok_or_else(|| AppError::bad_request("MISSING_VALUES", "values 必须是对象"))?;
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let schema_ref = match Self::active_schema(&conn, &kind)? {
            Some((version, def)) => {
                let errors = schema::validate_values(&def, values);
                if !errors.is_empty() {
                    return Err(AppError::unprocessable(
                        "SCHEMA_MISMATCH",
                        format!(
                            "结果不符合 {}@v{} 的定义: {}",
                            kind,
                            version,
                            errors.join("; ")
                        ),
                    ));
                }
                Some(format!("{kind}@v{version}"))
            }
            None => None,
        };
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
            [paper_id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Err(AppError::not_found("PAPER_NOT_FOUND", "文献不存在"));
        }
        let json = req.values.to_string();
        let now = now_ts();
        conn.execute(
            "INSERT INTO annotations (paper_id, kind, values_json, model, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(paper_id, kind) DO UPDATE SET
                values_json = excluded.values_json,
                model = excluded.model,
                updated_at = excluded.updated_at",
            params![paper_id, kind, json, req.model, now],
        )?;
        conn.execute(
            "UPDATE papers SET updated_at = ?2 WHERE paper_id = ?1",
            params![paper_id, now],
        )?;
        self.refresh_guide(pid, &conn);
        Ok(WriteValuesResponse {
            paper_id: paper_id.to_string(),
            kind,
            schema: schema_ref,
        })
    }

    pub fn attach_pdf(&self, pid: &str, paper_id: &str, bytes: &[u8]) -> AppResult<AttachResponse> {
        Self::safe_paper_id(paper_id)?;
        if bytes.len() < 1000 {
            return Err(AppError::unprocessable("PDF_TOO_SMALL", "文件过小，可能不是 PDF"));
        }
        if !bytes.starts_with(b"%PDF-") {
            return Err(AppError::unprocessable("INVALID_PDF", "文件头不是 %PDF-"));
        }
        let conn_arc = self.conn(pid)?;
        {
            let conn = Self::lock(&conn_arc);
            let exists: i64 = conn.query_row(
                "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| r.get(0),
            )?;
            if exists == 0 {
                return Err(AppError::not_found("PAPER_NOT_FOUND", "文献不存在"));
            }
        }
        let dir = self.project_dir(pid)?.join("papers").join(paper_id);
        storage::ensure_dir(&dir)?;
        let dest = dir.join("source.pdf");
        storage::write_bytes_atomic(&dest, bytes)?;

        let conn = Self::lock(&conn_arc);
        conn.execute(
            "UPDATE papers SET pdf_path = ?2, updated_at = ?3 WHERE paper_id = ?1",
            params![paper_id, dest.display().to_string(), now_ts()],
        )?;
        let missing = missing_for(&conn, paper_id)?;
        self.refresh_guide(pid, &conn);
        Ok(AttachResponse {
            paper_id: paper_id.to_string(),
            kind: "pdf".to_string(),
            path: dest.display().to_string(),
            bytes: bytes.len(),
            missing,
        })
    }

    pub fn attach_markdown(
        &self,
        pid: &str,
        paper_id: &str,
        bytes: &[u8],
        meta: MarkdownQuery,
    ) -> AppResult<AttachResponse> {
        Self::safe_paper_id(paper_id)?;
        let text = std::str::from_utf8(bytes)
            .map_err(|_| AppError::unprocessable("INVALID_MARKDOWN", "内容不是 UTF-8 文本"))?;
        if text.trim().is_empty() {
            return Err(AppError::unprocessable("EMPTY_MARKDOWN", "Markdown 为空"));
        }
        let conn_arc = self.conn(pid)?;
        {
            let conn = Self::lock(&conn_arc);
            let exists: i64 = conn.query_row(
                "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| r.get(0),
            )?;
            if exists == 0 {
                return Err(AppError::not_found("PAPER_NOT_FOUND", "文献不存在"));
            }
        }
        let dir = self.project_dir(pid)?.join("papers").join(paper_id);
        storage::ensure_dir(&dir)?;
        let dest = dir.join("content.md");
        storage::write_bytes_atomic(&dest, bytes)?;

        let conn = Self::lock(&conn_arc);
        conn.execute(
            "UPDATE papers SET md_path = ?2, md_pages_total = ?3, md_pages_parsed = ?4,
                updated_at = ?5 WHERE paper_id = ?1",
            params![
                paper_id,
                dest.display().to_string(),
                meta.pages_total,
                meta.pages_parsed,
                now_ts()
            ],
        )?;
        let missing = missing_for(&conn, paper_id)?;
        self.refresh_guide(pid, &conn);
        Ok(AttachResponse {
            paper_id: paper_id.to_string(),
            kind: "markdown".to_string(),
            path: dest.display().to_string(),
            bytes: bytes.len(),
            missing,
        })
    }

    /// 上传 Markdown 引用的图片，落在 papers/<id>/images/<name>。
    pub fn attach_image(
        &self,
        pid: &str,
        paper_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> AppResult<ImageAttachResponse> {
        Self::safe_paper_id(paper_id)?;
        let name = normalize_image_name(name)?;
        if bytes.is_empty() {
            return Err(AppError::unprocessable("EMPTY_IMAGE", "图片内容为空"));
        }
        if bytes.len() > 20 * 1024 * 1024 {
            return Err(AppError::new(
                axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                "IMAGE_TOO_LARGE",
                "单张图片不能超过 20MB",
            ));
        }
        let conn_arc = self.conn(pid)?;
        {
            let conn = Self::lock(&conn_arc);
            let exists: i64 = conn.query_row(
                "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| r.get(0),
            )?;
            if exists == 0 {
                return Err(AppError::not_found("PAPER_NOT_FOUND", "文献不存在"));
            }
        }
        let dir = self
            .project_dir(pid)?
            .join("papers")
            .join(paper_id)
            .join("images");
        storage::ensure_dir(&dir)?;
        storage::write_bytes_atomic(&dir.join(&name), bytes)?;
        let count = self.list_images(pid, paper_id)?.images.len();
        let conn = Self::lock(&conn_arc);
        conn.execute(
            "UPDATE papers SET updated_at = ?2 WHERE paper_id = ?1",
            params![paper_id, now_ts()],
        )?;
        Ok(ImageAttachResponse {
            paper_id: paper_id.to_string(),
            name,
            bytes: bytes.len(),
            image_count: count,
        })
    }

    pub fn list_images(&self, pid: &str, paper_id: &str) -> AppResult<ImageListResponse> {
        Self::safe_paper_id(paper_id)?;
        let dir = self
            .project_dir(pid)?
            .join("papers")
            .join(paper_id)
            .join("images");
        let mut images = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if path.is_file() && image_content_type(&name).is_some() {
                    images.push(ImageInfo {
                        bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                        name,
                    });
                }
            }
        }
        images.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(ImageListResponse {
            paper_id: paper_id.to_string(),
            images,
        })
    }

    pub fn image_path(&self, pid: &str, paper_id: &str, name: &str) -> AppResult<PathBuf> {
        Self::safe_paper_id(paper_id)?;
        let name = normalize_image_name(name)?;
        let path = self
            .project_dir(pid)?
            .join("papers")
            .join(paper_id)
            .join("images")
            .join(&name);
        if !path.is_file() {
            return Err(AppError::not_found(
                "IMAGE_NOT_FOUND",
                format!("图片不存在: {name}"),
            ));
        }
        Ok(path)
    }

    // ------------------------------------------------------------------
    // 标签（类别）
    // ------------------------------------------------------------------

    pub fn list_categories(&self, pid: &str) -> AppResult<CategoryListResponse> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let mut stmt = conn.prepare(
            "SELECT c.category_id, c.name, c.note,
                    (SELECT COUNT(*) FROM paper_categories pc WHERE pc.category_id = c.category_id)
               FROM categories c ORDER BY c.created_at",
        )?;
        let items = stmt
            .query_map([], |r| {
                Ok(CategoryInfo {
                    category_id: r.get(0)?,
                    name: r.get(1)?,
                    note: r.get(2)?,
                    paper_count: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let uncategorized: i64 = conn.query_row(
            "SELECT COUNT(*) FROM papers p WHERE NOT EXISTS
                (SELECT 1 FROM paper_categories pc WHERE pc.paper_id = p.paper_id)",
            [],
            |r| r.get(0),
        )?;
        Ok(CategoryListResponse {
            items,
            uncategorized,
        })
    }

    pub fn create_category(&self, pid: &str, req: CreateCategoryRequest) -> AppResult<CategoryInfo> {
        let name = req.name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::bad_request("EMPTY_NAME", "标签名不能为空"));
        }
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let dup: i64 = conn.query_row(
            "SELECT COUNT(*) FROM categories WHERE name = ?1",
            [&name],
            |r| r.get(0),
        )?;
        if dup > 0 {
            return Err(AppError::bad_request(
                "CATEGORY_EXISTS",
                format!("已经有同名标签: {name}"),
            ));
        }
        let category_id = format!("cat_{}", short_id());
        conn.execute(
            "INSERT INTO categories (category_id, name, note, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![category_id, name, req.note, now_ts()],
        )?;
        let dir = self.project_dir(pid)?;
        self.write_guide(&dir, pid, &conn)?;
        Ok(CategoryInfo {
            category_id,
            name,
            note: req.note,
            paper_count: 0,
        })
    }

    /// 改标签名 / 改说明。两者都可单独给。
    pub fn update_category(
        &self,
        pid: &str,
        category_id: &str,
        req: UpdateCategoryRequest,
    ) -> AppResult<Value> {
        let name = match req.name.as_deref().map(str::trim) {
            Some("") => {
                return Err(AppError::bad_request("EMPTY_NAME", "标签名不能为空"))
            }
            Some(n) => Some(n.to_string()),
            None => None,
        };
        if name.is_none() && req.note.is_none() {
            return Err(AppError::bad_request(
                "EMPTY_PATCH",
                "name 与 note 至少给一个",
            ));
        }
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        if let Some(new_name) = name.as_deref() {
            let dup: i64 = conn.query_row(
                "SELECT COUNT(*) FROM categories WHERE name = ?1 AND category_id <> ?2",
                params![new_name, category_id],
                |r| r.get(0),
            )?;
            if dup > 0 {
                return Err(AppError::bad_request(
                    "CATEGORY_EXISTS",
                    format!("已经有同名标签: {new_name}"),
                ));
            }
        }
        let n = conn.execute(
            "UPDATE categories SET name = COALESCE(?2, name), note = COALESCE(?3, note)
              WHERE category_id = ?1",
            params![category_id, name, req.note],
        )?;
        if n == 0 {
            return Err(AppError::not_found("CATEGORY_NOT_FOUND", "标签不存在"));
        }
        let dir = self.project_dir(pid)?;
        self.write_guide(&dir, pid, &conn)?;
        let current: String = conn.query_row(
            "SELECT name FROM categories WHERE category_id = ?1",
            [category_id],
            |r| r.get(0),
        )?;
        Ok(json!({ "category_id": category_id, "name": current }))
    }

    pub fn delete_category(&self, pid: &str, category_id: &str) -> AppResult<Value> {
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let mut conn = Self::lock(&conn_arc);
        let tx = conn.transaction()?;
        let exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM categories WHERE category_id = ?1",
            [category_id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Err(AppError::not_found("CATEGORY_NOT_FOUND", "标签不存在"));
        }
        tx.execute(
            "DELETE FROM paper_categories WHERE category_id = ?1",
            [category_id],
        )?;
        tx.execute("DELETE FROM categories WHERE category_id = ?1", [category_id])?;
        tx.commit()?;
        self.write_guide(&dir, pid, &conn)?;
        Ok(json!({ "deleted": category_id }))
    }

    pub fn assign(&self, pid: &str, req: AssignRequest) -> AppResult<AssignResponse> {
        if req.paper_ids.is_empty() {
            return Err(AppError::bad_request("EMPTY_SELECTION", "没有选中文献"));
        }
        let mode = req.mode.as_deref().unwrap_or("add").to_ascii_lowercase();
        if !matches!(mode.as_str(), "add" | "remove" | "set") {
            return Err(AppError::bad_request("BAD_MODE", "mode 只能是 add / remove / set"));
        }
        if mode != "set" && req.category_ids.is_empty() {
            return Err(AppError::bad_request("EMPTY_CATEGORY", "没有指定标签"));
        }
        let dir = self.project_dir(pid)?;
        let conn_arc = self.conn(pid)?;
        let mut conn = Self::lock(&conn_arc);
        let now = now_ts();
        let tx = conn.transaction()?;
        let mut resolved_ids: Vec<String> = Vec::with_capacity(req.category_ids.len());
        for cid in &req.category_ids {
            // 和查询一样：ID 或标签名都认，写错就报错，不要静默当"标签不存在"以外的行为
            let resolved = resolve_category_arg(&tx, cid)?;
            let ok: i64 = tx.query_row(
                "SELECT COUNT(*) FROM categories WHERE category_id = ?1",
                [&resolved],
                |r| r.get(0),
            )?;
            if ok == 0 {
                return Err(AppError::not_found(
                    "CATEGORY_NOT_FOUND",
                    format!("标签不存在: {cid}"),
                ));
            }
            resolved_ids.push(resolved);
        }
        let mut links = 0usize;
        for paper_id in &req.paper_ids {
            let ok: i64 = tx.query_row(
                "SELECT COUNT(*) FROM papers WHERE paper_id = ?1",
                [paper_id],
                |r| r.get(0),
            )?;
            if ok == 0 {
                return Err(AppError::not_found(
                    "PAPER_NOT_FOUND",
                    format!("文献不存在: {paper_id}"),
                ));
            }
            if mode == "set" {
                tx.execute("DELETE FROM paper_categories WHERE paper_id = ?1", [paper_id])?;
            }
            for cid in &resolved_ids {
                if mode == "remove" {
                    links += tx.execute(
                        "DELETE FROM paper_categories WHERE paper_id = ?1 AND category_id = ?2",
                        params![paper_id, cid],
                    )?;
                } else {
                    links += tx.execute(
                        "INSERT OR IGNORE INTO paper_categories (paper_id, category_id, added_at)
                         VALUES (?1, ?2, ?3)",
                        params![paper_id, cid, now],
                    )?;
                }
            }
        }
        tx.commit()?;
        self.write_guide(&dir, pid, &conn)?;
        Ok(AssignResponse {
            mode,
            paper_count: req.paper_ids.len(),
            link_count: links,
        })
    }

    // ------------------------------------------------------------------
    // 总览
    // ------------------------------------------------------------------

    pub fn overview(&self, pid: &str) -> AppResult<OverviewResponse> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        let (total, archived, with_pdf, parsed): (i64, i64, i64, i64) = conn.query_row(
            "SELECT COUNT(*), SUM(archived = 1),
                    SUM(pdf_path IS NOT NULL AND pdf_path <> ''),
                    SUM(md_path IS NOT NULL AND md_path <> '')
               FROM papers",
            [],
            |r| {
                let opt = |i: usize| r.get::<_, Option<i64>>(i).map(|v| v.unwrap_or(0));
                Ok((r.get(0)?, opt(1)?, opt(2)?, opt(3)?))
            },
        )?;
        let annotated: i64 = conn.query_row(
            "SELECT COUNT(DISTINCT paper_id) FROM annotations",
            [],
            |r| r.get(0),
        )?;
        let partial_parse: i64 = conn.query_row(
            "SELECT COUNT(*) FROM papers
              WHERE md_pages_total IS NOT NULL AND md_pages_parsed IS NOT NULL
                AND md_pages_parsed < md_pages_total",
            [],
            |r| r.get(0),
        )?;
        let uncategorized: i64 = conn.query_row(
            "SELECT COUNT(*) FROM papers p WHERE NOT EXISTS
                (SELECT 1 FROM paper_categories pc WHERE pc.paper_id = p.paper_id)",
            [],
            |r| r.get(0),
        )?;
        let category_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))?;

        Ok(OverviewResponse {
            total_papers: total,
            archived,
            annotated,
            with_pdf,
            parsed,
            partial_parse,
            uncategorized,
            category_count,
            missing: MissingCounts {
                pdf: total - with_pdf,
                markdown: total - parsed,
            },
            annotation_kinds: annotation_kinds(&conn)?,
        })
    }

    /// 一致性体检：库里记的路径与磁盘实际文件对不上时列出来，`fix=true` 顺手把库改对。
    /// 只修「能让记录与磁盘一致」的情况；文件确实不存在只报告，不删记录、不删文件。
    pub fn doctor(&self, pid: &str, fix: bool) -> AppResult<DoctorResponse> {
        const MAX_ISSUES: usize = 200;
        let dir = self.project_dir(pid)?;
        let papers_dir = dir.join("papers");
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);

        let rows = {
            let mut stmt =
                conn.prepare("SELECT paper_id, pdf_path, md_path FROM papers ORDER BY paper_id")?;
            let collected = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            collected
        };

        let mut issues: Vec<DoctorIssue> = Vec::new();
        let mut issue_count = 0usize;
        let mut truncated = false;
        let mut fixed = 0usize;
        let mut known: HashSet<String> = HashSet::new();

        // 所有判定都走这里，保证 issue_count / fixed / issues 三者口径一致：
        // 修了才计 fixed，但无论修没修都要计 issue_count。
        let mut record = |paper_id: &str,
                          kind: &str,
                          problem: &str,
                          recorded: Option<&str>,
                          expected: Option<String>,
                          can_fix: bool|
         -> AppResult<()> {
            if fix && can_fix {
                let column = artifact_field(kind)
                    .ok_or_else(|| AppError::internal("未知产物类型"))?;
                let target = expected
                    .clone()
                    .ok_or_else(|| AppError::internal("可修复项缺少实际路径"))?;
                conn.execute(
                    &format!("UPDATE papers SET {column} = ?2, updated_at = ?3 WHERE paper_id = ?1"),
                    params![paper_id, target, now_ts()],
                )?;
                fixed += 1;
            }
            issue_count += 1;
            if issues.len() < MAX_ISSUES {
                issues.push(DoctorIssue {
                    paper_id: Some(paper_id.to_string()),
                    kind: kind.to_string(),
                    problem: problem.to_string(),
                    recorded: recorded.map(str::to_string),
                    expected,
                    fixed: fix && can_fix,
                });
            } else {
                truncated = true;
            }
            Ok(())
        };

        for (paper_id, pdf_path, md_path) in &rows {
            known.insert(paper_id.clone());
            let paper_dir = papers_dir.join(paper_id);
            for (kind, recorded, file) in [
                ("pdf", pdf_path.as_deref(), "source.pdf"),
                ("markdown", md_path.as_deref(), "content.md"),
            ] {
                let actual = paper_dir.join(file);
                let actual_ok = actual.is_file();
                let recorded_ok = recorded.map(|p| Path::new(p).is_file()).unwrap_or(false);
                if recorded_ok {
                    // 文件能找到，只是分隔符混用（`C:/x\y`）：口径上不算坏，顺手规范成同一串。
                    #[cfg(windows)]
                    if let Some(p) = recorded {
                        let native = actual.display().to_string();
                        if *p != native && p.replace('/', "\\") == native {
                            record(
                                paper_id,
                                kind,
                                "path_separators",
                                Some(p),
                                Some(native),
                                true,
                            )?;
                        }
                    }
                    continue;
                }
                let (problem, can_fix) = match (recorded, actual_ok) {
                    (Some(_), true) => ("stale_path", true),
                    (Some(_), false) => ("missing_file", false),
                    (None, true) => ("unrecorded_file", true),
                    (None, false) => continue,
                };
                record(
                    paper_id,
                    kind,
                    problem,
                    recorded,
                    if actual_ok {
                        Some(actual.display().to_string())
                    } else {
                        None
                    },
                    can_fix,
                )?;
            }
        }

        // 目录在、库里没有对应文献：多半是导入失败或手工拷贝的残留，只报告不动手。
        if let Ok(entries) = fs::read_dir(&papers_dir) {
            for entry in entries.flatten() {
                if !entry.path().is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if known.contains(&name) {
                    continue;
                }
                record(
                    &name,
                    "orphan_dir",
                    "orphan_dir",
                    None,
                    Some(entry.path().display().to_string()),
                    false,
                )?;
            }
        }

        let ok = issues.iter().all(|i| i.fixed);
        Ok(DoctorResponse {
            project_id: pid.to_string(),
            papers: rows.len() as i64,
            issue_count,
            issues,
            truncated,
            fixed,
            ok,
        })
    }

    /// 项目里出现过的标注目的（含已注册 schema 但还没写过的）。
    pub fn list_annotation_kinds(&self, pid: &str) -> AppResult<AnnotationKindsResponse> {
        let conn_arc = self.conn(pid)?;
        let conn = Self::lock(&conn_arc);
        Ok(AnnotationKindsResponse {
            kinds: annotation_kinds(&conn)?,
        })
    }
}

// ----------------------------------------------------------------------
// 内部辅助
// ----------------------------------------------------------------------

fn project_counts(conn: &Connection) -> AppResult<(i64, i64, MissingCounts)> {
    let (total, with_pdf, parsed): (i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*), SUM(pdf_path IS NOT NULL AND pdf_path <> ''),
                SUM(md_path IS NOT NULL AND md_path <> '') FROM papers",
        [],
        |r| {
            let opt = |i: usize| r.get::<_, Option<i64>>(i).map(|v| v.unwrap_or(0));
            Ok((r.get(0)?, opt(1)?, opt(2)?))
        },
    )?;
    let annotated: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT paper_id) FROM annotations",
        [],
        |r| r.get(0),
    )?;
    Ok((
        total,
        annotated,
        MissingCounts {
            pdf: total - with_pdf,
            markdown: total - parsed,
        },
    ))
}

fn paper_categories(conn: &Connection, paper_id: &str) -> AppResult<Vec<CategoryRef>> {
    let mut stmt = conn.prepare(
        "SELECT c.category_id, c.name FROM paper_categories pc
           JOIN categories c ON c.category_id = pc.category_id
          WHERE pc.paper_id = ?1 ORDER BY c.created_at",
    )?;
    let rows = stmt
        .query_map([paper_id], |r| {
            Ok(CategoryRef {
                category_id: r.get(0)?,
                name: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn paper_annotations(conn: &Connection, paper_id: &str) -> AppResult<Vec<AnnotationView>> {
    let mut stmt = conn.prepare(
        "SELECT kind, values_json, model, updated_at FROM annotations
          WHERE paper_id = ?1 ORDER BY kind",
    )?;
    let rows = stmt
        .query_map([paper_id], |r| {
            let raw: String = r.get(1)?;
            Ok(AnnotationView {
                kind: r.get(0)?,
                values: serde_json::from_str(&raw).unwrap_or(Value::Null),
                model: r.get(2)?,
                updated_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// 项目里出现过的标注目的 + 已注册 schema 的目的，附篇数与 schema 版本。
fn annotation_kinds(conn: &Connection) -> AppResult<Vec<AnnotationKindInfo>> {
    let mut stmt = conn.prepare(
        "SELECT kind, COUNT(*) FROM annotations GROUP BY kind",
    )?;
    let mut counts: std::collections::BTreeMap<String, i64> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<_>>()?;

    let mut stmt = conn.prepare("SELECT DISTINCT kind FROM schemas")?;
    let schema_kinds: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for kind in schema_kinds {
        counts.entry(kind).or_insert(0);
    }

    let mut out = Vec::new();
    for (kind, papers) in counts {
        let version: Option<i64> = conn
            .query_row(
                "SELECT MAX(version) FROM schemas WHERE kind = ?1",
                [&kind],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten();
        out.push(AnnotationKindInfo {
            kind,
            papers,
            schema_version: version,
        });
    }
    Ok(out)
}

/// 标注目的必须是安全标识符：小写字母/数字开头，可含 `._-`，最长 64。
fn normalize_annotation_kind(raw: &str) -> AppResult<String> {
    let kind = raw.trim().to_ascii_lowercase();
    let mut chars = kind.chars();
    let ok = kind.len() <= 64
        && matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(kind)
    } else {
        Err(AppError::bad_request(
            "BAD_KIND",
            format!("标注 kind 不合法（小写字母/数字开头，可含 . _ -）: {raw}"),
        ))
    }
}

/// Markdown 图片名：只允许安全字符，且必须是受支持的位图格式。
fn normalize_image_name(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && image_content_type(name).is_some();
    if ok {
        Ok(name.to_string())
    } else {
        Err(AppError::bad_request(
            "BAD_IMAGE_NAME",
            format!("图片名不合法（只允许字母数字 . _ -，且扩展名须为 jpg/jpeg/png/webp/gif/bmp）: {raw}"),
        ))
    }
}

pub fn image_content_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn missing_for(conn: &Connection, paper_id: &str) -> AppResult<Vec<String>> {
    let (pdf, markdown): (bool, bool) = conn.query_row(
        "SELECT pdf_path IS NOT NULL, md_path IS NOT NULL FROM papers WHERE paper_id = ?1",
        [paper_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(missing_of(pdf, markdown))
}

/// 检索记录的固定查询，三处（新增后回读 / 列表 / 更新后回读）共用一份列顺序。
const SELECT_RUN: &str = "SELECT run_id, name, database, query, executed_at, hits, retrieved, note,
        created_at FROM search_runs WHERE run_id = ?1";

fn search_run_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SearchRunInfo> {
    Ok(SearchRunInfo {
        run_id: r.get(0)?,
        name: r.get(1)?,
        database: r.get(2)?,
        query: r.get(3)?,
        executed_at: r.get(4)?,
        hits: r.get(5)?,
        retrieved: r.get(6)?,
        note: r.get(7)?,
        created_at: r.get(8)?,
    })
}

/// 把「改或不改、改成什么」拆成两个 SQL 参数。
/// `None`（字段没给）→ (false, None)：保持原值；`Some(v)` → (true, v)：写入 v，v 为 None 时写 NULL。
fn split<T>(v: Option<Option<T>>) -> (bool, Option<T>) {
    match v {
        Some(x) => (true, x),
        None => (false, None),
    }
}

/// 检索记录参数既可以是 `run_xxx` 也可以是名称，和标签的处理方式保持一致。
fn resolve_search_run(conn: &Connection, key: &str) -> AppResult<String> {    let by_id: i64 = conn.query_row(
        "SELECT COUNT(*) FROM search_runs WHERE run_id = ?1",
        [key],
        |r| r.get(0),
    )?;
    if by_id > 0 {
        return Ok(key.to_string());
    }
    let hits: Vec<String> = {
        let mut stmt =
            conn.prepare("SELECT run_id FROM search_runs WHERE name = ?1 ORDER BY created_at")?;
        let rows = stmt
            .query_map([key], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    match hits.len() {
        1 => Ok(hits[0].clone()),
        0 => {
            let names: Vec<String> = {
                let mut stmt = conn.prepare("SELECT name FROM search_runs ORDER BY created_at")?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            Err(AppError::bad_request(
                "RUN_NOT_FOUND",
                if names.is_empty() {
                    format!("没有这条检索记录：{key}（项目还没有检索记录）")
                } else {
                    format!("没有这条检索记录：{key}；已有：{}", names.join(" / "))
                },
            ))
        }
        _ => Err(AppError::bad_request(
            "AMBIGUOUS_RUN",
            format!("检索记录名 {key} 不唯一，请改用 run_id"),
        )),
    }
}

fn artifact_column(kind: &str) -> Option<&'static str> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "pdf" | "download" => Some("p.pdf_path"),
        "markdown" | "md" | "parse" => Some("p.md_path"),
        _ => None,
    }
}

/// 不带表别名的列名，供 UPDATE 使用。
fn artifact_field(kind: &str) -> Option<&'static str> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "pdf" | "download" => Some("pdf_path"),
        "markdown" | "md" | "parse" => Some("md_path"),
        _ => None,
    }
}

/// 标签参数既可以是 `cat_xxx` 也可以是标签名：先按 ID 查，再按名字查。
/// 查不到直接报错并列出已有标签，避免"名字写错 → 静默返回 0 篇"这种最难查的情形。
fn resolve_category_arg(conn: &Connection, raw: &str) -> AppResult<String> {
    let by_id: i64 = conn.query_row(
        "SELECT COUNT(*) FROM categories WHERE category_id = ?1",
        [raw],
        |r| r.get(0),
    )?;
    if by_id > 0 {
        return Ok(raw.to_string());
    }
    let hits: Vec<String> = {
        let mut stmt =
            conn.prepare("SELECT category_id FROM categories WHERE name = ?1 ORDER BY created_at")?;
        let rows = stmt
            .query_map([raw], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    match hits.len() {
        1 => Ok(hits[0].clone()),
        0 => {
            let names: Vec<String> = {
                let mut stmt = conn.prepare("SELECT name FROM categories ORDER BY name")?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            Err(AppError::bad_request(
                "CATEGORY_NOT_FOUND",
                if names.is_empty() {
                    format!("没有这个标签：{raw}（项目还没有任何标签）")
                } else {
                    format!("没有这个标签：{raw}；已有：{}", names.join(" / "))
                },
            ))
        }
        _ => Err(AppError::bad_request(
            "AMBIGUOUS_CATEGORY",
            format!("标签名 {raw} 不唯一，请改用 category_id"),
        )),
    }
}

fn missing_of(pdf: bool, markdown: bool) -> Vec<String> {
    let mut out = Vec::new();
    if !pdf {
        out.push("pdf".to_string());
    }
    if !markdown {
        out.push("markdown".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        CreateProjectRequest, ImportItem, ImportRequest, MarkdownQuery, PaperQuery,
        WriteValuesRequest,
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn missing_is_ordered_and_complete() {
        assert_eq!(missing_of(false, false), vec!["pdf", "markdown"]);
        assert_eq!(missing_of(true, false), vec!["markdown"]);
        assert!(missing_of(true, true).is_empty());
    }

    #[test]
    fn artifact_kind_aliases() {
        assert_eq!(artifact_column("PDF"), Some("p.pdf_path"));
        assert_eq!(artifact_column(" md "), Some("p.md_path"));
        assert_eq!(artifact_column("download"), Some("p.pdf_path"));
        assert_eq!(artifact_column("parse"), Some("p.md_path"));
        assert_eq!(artifact_column("tags"), None);
        assert_eq!(artifact_column("bogus"), None);
    }

    #[test]
    fn image_name_validation() {
        assert_eq!(normalize_image_name("fig1.PNG").unwrap(), "fig1.PNG");
        assert!(normalize_image_name("../evil.png").is_err());
        assert!(normalize_image_name("a/b.png").is_err());
        assert!(normalize_image_name("notes.txt").is_err());
        assert!(normalize_image_name(".hidden.png").is_err());
        assert_eq!(image_content_type("x.jpeg"), Some("image/jpeg"));
    }

    #[test]
    fn annotation_kind_validation() {
        assert_eq!(normalize_annotation_kind(" Tag.Relevance ").unwrap(), "tag.relevance");
        assert!(normalize_annotation_kind("").is_err());
        assert!(normalize_annotation_kind("../evil").is_err());
        assert!(normalize_annotation_kind("中文").is_err());
    }

    #[test]
    fn project_id_validation() {
        assert!(Hub::valid_project_id("prj_abc123"));
        assert!(!Hub::valid_project_id(""));
        assert!(!Hub::valid_project_id("../evil"));
        assert!(!Hub::valid_project_id("a b"));
    }

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lithub_test_{tag}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// README 是只读的，删目录前要先解除，否则 Windows 上会失败。
    fn cleanup(root: &Path) {
        fn unlock(path: &Path) {
            if let Ok(meta) = std::fs::metadata(path) {
                let mut perm = meta.permissions();
                if perm.readonly() {
                    perm.set_readonly(false);
                    let _ = std::fs::set_permissions(path, perm);
                }
            }
            if path.is_dir() {
                if let Ok(entries) = std::fs::read_dir(path) {
                    for entry in entries.flatten() {
                        unlock(&entry.path());
                    }
                }
            }
        }
        unlock(root);
        let _ = std::fs::remove_dir_all(root);
    }

    fn sample(authors: Vec<String>) -> ImportItem {
        ImportItem {
            title: "Paper A".into(),
            year: Some(2024),
            doi: Some("10.1000/test.a".into()),
            arxiv_id: None,
            authors,
            abstract_text: None,
            venue: Some("Nature".into()),
            extra: Default::default(),
        }
    }

    #[test]
    fn project_artifacts_filters_and_cleanup() {
        let root = temp_root("flow");
        let hub = Hub::open(root.clone()).unwrap();
        let proj = hub
            .create_project(CreateProjectRequest {
                name: "测试项目".into(),
                description: None,
            })
            .unwrap();
        let pid = proj.project_id.clone();
        let proj_dir = PathBuf::from(&proj.dir);

        let guide = proj_dir.join(crate::guide::FILE_NAME);
        assert!(guide.is_file(), "应生成项目说明");
        assert!(std::fs::metadata(&guide).unwrap().permissions().readonly());

        let res = hub
            .import_papers(
                &pid,
                ImportRequest {
                    source: Some("test".into()),
                    category_id: None,
                    overwrite: false,
                    items: vec![sample(vec!["A. Author".into()])],
                },
            )
            .unwrap();
        assert_eq!(res.inserted, 1);

        let found = hub
            .list_papers(
                &pid,
                PaperQuery {
                    year_from: Some(2024),
                    year_to: Some(2024),
                    venue: Some("nat".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.items[0].missing.len(), 2);
        assert!(found.items[0].annotations.is_empty());
        let paper_id = found.items[0].paper_id.clone();

        let empty = hub
            .list_papers(
                &pid,
                PaperQuery {
                    year_from: Some(2025),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(empty.total, 0);

        let bad = hub
            .list_papers(
                &pid,
                PaperQuery {
                    missing: Some("bogus".into()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(bad.code, "BAD_ARTIFACT");

        let pdf = [b"%PDF-1.4\n".as_slice(), &[b'0'; 2000]].concat();
        let out = hub.attach_pdf(&pid, &paper_id, &pdf).unwrap();
        assert_eq!(out.missing, vec!["markdown"]);

        // 同一个 project 里两种不同目的的标注互不覆盖
        hub.write_annotation(
            &pid,
            &paper_id,
            "tag.relevance",
            WriteValuesRequest {
                values: serde_json::json!({"relevance": "高"}),
                model: Some("test".into()),
            },
        )
        .unwrap();
        hub.write_annotation(
            &pid,
            &paper_id,
            "extract.dataset",
            WriteValuesRequest {
                values: serde_json::json!({"datasets": ["Natural Questions"]}),
                model: Some("test".into()),
            },
        )
        .unwrap();

        let detail = hub.get_paper(&pid, &paper_id, 0).unwrap();
        let kinds: Vec<&str> = detail.annotations.iter().map(|a| a.kind.as_str()).collect();
        assert_eq!(kinds, vec!["extract.dataset", "tag.relevance"]);
        assert_eq!(detail.annotations[1].values["relevance"], "高");

        // 覆盖同一 kind：值更新，数量不变
        hub.write_annotation(
            &pid,
            &paper_id,
            "tag.relevance",
            WriteValuesRequest {
                values: serde_json::json!({"relevance": "低"}),
                model: Some("test2".into()),
            },
        )
        .unwrap();
        let detail = hub.get_paper(&pid, &paper_id, 0).unwrap();
        assert_eq!(detail.annotations.len(), 2);
        assert_eq!(detail.annotations[1].values["relevance"], "低");
        assert_eq!(detail.annotations[1].model.as_deref(), Some("test2"));

        // 按标注目的筛：有 / 缺
        let has = hub
            .list_papers(
                &pid,
                PaperQuery {
                    has_annotation: Some("tag.relevance".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(has.total, 1);
        assert_eq!(has.items[0].annotations.len(), 2);

        let missing = hub
            .list_papers(
                &pid,
                PaperQuery {
                    missing_annotation: Some("tag.method".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(missing.total, 1);

        let kinds_resp = hub.list_annotation_kinds(&pid).unwrap();
        assert_eq!(kinds_resp.kinds.len(), 2);
        assert_eq!(kinds_resp.kinds[0].papers, 1);

        let out = hub
            .attach_markdown(
                &pid,
                &paper_id,
                b"# hello\n",
                MarkdownQuery {
                    pages_total: Some(2),
                    pages_parsed: Some(2),
                },
            )
            .unwrap();
        assert!(out.missing.is_empty());

        let img = hub
            .attach_image(&pid, &paper_id, "fig1.png", b"\x89PNG\r\n\x1a\nfake")
            .unwrap();
        assert_eq!(img.image_count, 1);
        let detail = hub.get_paper(&pid, &paper_id, 0).unwrap();
        assert_eq!(detail.images.len(), 1);
        assert_eq!(detail.images[0].name, "fig1.png");
        assert!(hub.image_path(&pid, &paper_id, "fig1.png").unwrap().is_file());
        assert_eq!(
            hub.attach_image(&pid, &paper_id, "../evil.png", b"x")
                .unwrap_err()
                .code,
            "BAD_IMAGE_NAME"
        );
        assert_eq!(
            hub.attach_image(&pid, &paper_id, "notes.txt", b"x")
                .unwrap_err()
                .code,
            "BAD_IMAGE_NAME"
        );
        assert_eq!(
            hub.attach_image(&pid, "p_none", "a.png", b"x").unwrap_err().code,
            "PAPER_NOT_FOUND"
        );

        let missing_paper = hub.attach_pdf(&pid, "p_none", &pdf).unwrap_err();
        assert_eq!(missing_paper.code, "PAPER_NOT_FOUND");
        assert!(!proj_dir.join("papers").join("p_none").exists());

        // 稀疏覆盖导入不清空已有作者
        hub.import_papers(
            &pid,
            ImportRequest {
                source: None,
                category_id: None,
                overwrite: true,
                items: vec![sample(vec![])],
            },
        )
        .unwrap();
        let detail = hub.get_paper(&pid, &paper_id, 0).unwrap();
        assert_eq!(detail.authors, vec!["A. Author"]);
        assert!(detail.markdown.is_none(), "max_chars=0 不应返回正文");

        let path = hub.paper_file(&pid, &paper_id, "pdf").unwrap();
        assert!(path.is_file());

        hub.delete_paper(&pid, &paper_id).unwrap();
        assert!(!proj_dir.join("papers").join(&paper_id).exists());

        hub.delete_project(&pid).unwrap();
        assert!(!proj_dir.exists());
        assert!(root.join("_trash").is_dir());

        cleanup(&root);
    }
}
