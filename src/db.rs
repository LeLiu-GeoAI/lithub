use std::path::Path;

use anyhow::Context;
use rusqlite::Connection;

use crate::storage::ensure_dir;

/// 一个项目 = 一个文件夹 = 一个数据库。
/// 项目之间没有任何共享表，跨项目也就没有“归类歧义”。
const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS project (
    project_id       TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    description      TEXT,
    created_at       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS papers (
    paper_id         TEXT PRIMARY KEY,
    doi              TEXT,
    arxiv_id         TEXT,
    title            TEXT NOT NULL,
    year             INTEGER,
    authors_json     TEXT,
    abstract_text    TEXT,
    venue            TEXT,
    source           TEXT,
    source_meta_json TEXT,

    pdf_path         TEXT,

    md_path          TEXT,
    md_pages_total   INTEGER,
    md_pages_parsed  INTEGER,

    archived         INTEGER NOT NULL DEFAULT 0,
    note             TEXT,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_papers_doi ON papers(doi);
CREATE INDEX IF NOT EXISTS idx_papers_arxiv ON papers(arxiv_id);

-- 类别就是标签：平铺、可多选、没有层级
CREATE TABLE IF NOT EXISTS categories (
    category_id      TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    note             TEXT,
    created_at       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS paper_categories (
    paper_id         TEXT NOT NULL,
    category_id      TEXT NOT NULL,
    added_at         TEXT NOT NULL,
    PRIMARY KEY (paper_id, category_id),
    FOREIGN KEY (paper_id) REFERENCES papers(paper_id),
    FOREIGN KEY (category_id) REFERENCES categories(category_id)
);

CREATE INDEX IF NOT EXISTS idx_paper_categories_cat ON paper_categories(category_id);

-- 一篇文献 × 一种标注目的 = 一行。kind 由调用方定义（tag.relevance / extract.dataset ...），
-- 中枢不预设目的，也不判断“齐套”。
CREATE TABLE IF NOT EXISTS annotations (
    paper_id     TEXT NOT NULL,
    kind         TEXT NOT NULL,
    values_json  TEXT NOT NULL,
    model        TEXT,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (paper_id, kind),
    FOREIGN KEY (paper_id) REFERENCES papers(paper_id)
);

CREATE INDEX IF NOT EXISTS idx_annotations_kind ON annotations(kind);

CREATE TABLE IF NOT EXISTS schemas (
    kind             TEXT NOT NULL,
    version          INTEGER NOT NULL,
    definition_json  TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    PRIMARY KEY (kind, version)
);

-- 检索过程记录：一次检索 = 数据库 + 检索式 + 命中/取回数 + 说明。
-- 它只记录“检索发生了什么”，不代替 papers 里的候选/纳入文献。
CREATE TABLE IF NOT EXISTS search_runs (
    run_id           TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    database         TEXT,
    query            TEXT,
    executed_at      TEXT,
    hits             INTEGER,
    retrieved        INTEGER,
    note             TEXT,
    created_at       TEXT NOT NULL
);
"#;

/// 打开（必要时创建）某个项目目录下的 project.db。
pub fn open_project(dir: &Path) -> anyhow::Result<Connection> {
    ensure_dir(dir).with_context(|| format!("无法创建项目目录 {}", dir.display()))?;
    ensure_dir(&dir.join("papers"))?;
    let db_path = dir.join("project.db");
    let conn = Connection::open(&db_path)
        .with_context(|| format!("无法打开数据库 {}", db_path.display()))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;",
    )?;
    conn.execute_batch(SCHEMA_SQL)?;
    Ok(conn)
}
