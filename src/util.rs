use chrono::{SecondsFormat, Utc};
use sha2::{Digest, Sha256};

/// 当前 UTC 时间，固定为 `YYYY-MM-DDTHH:MM:SSZ`，便于字符串比较与排序。
pub fn now_ts() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex(&hasher.finalize())
}

pub fn short_hash(data: &[u8]) -> String {
    sha256_hex(data)[..16].to_string()
}

pub fn short_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn normalize_doi(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    for prefix in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
            break;
        }
    }
    s
}

pub fn normalize_arxiv(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    for prefix in [
        "https://arxiv.org/abs/",
        "http://arxiv.org/abs/",
        "https://arxiv.org/pdf/",
        "http://arxiv.org/pdf/",
        "arxiv:",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
            break;
        }
    }
    if let Some(rest) = s.strip_suffix(".pdf") {
        s = rest.to_string();
    }
    strip_arxiv_version(&s)
}

fn strip_arxiv_version(s: &str) -> String {
    if let Some(pos) = s.rfind('v') {
        let tail = &s[pos + 1..];
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            return s[..pos].to_string();
        }
    }
    s.to_string()
}

pub fn normalize_title(raw: &str) -> String {
    normalize_words(&raw.to_lowercase())
}

pub fn normalize_author(raw: &str) -> String {
    normalize_words(&raw.to_lowercase())
}

fn normalize_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 按 DOI -> arXiv -> 元数据指纹 的优先级生成确定性 paper_id。
pub fn compute_paper_id(
    doi: Option<&str>,
    arxiv: Option<&str>,
    title: &str,
    year: Option<i64>,
    authors: &[String],
) -> (String, &'static str) {
    if let Some(d) = doi {
        let norm = normalize_doi(d);
        if !norm.is_empty() {
            return (
                format!("p_{}", short_hash(format!("doi:{norm}").as_bytes())),
                "doi",
            );
        }
    }
    if let Some(a) = arxiv {
        let norm = normalize_arxiv(a);
        if !norm.is_empty() {
            return (
                format!("p_{}", short_hash(format!("arxiv:{norm}").as_bytes())),
                "arxiv",
            );
        }
    }
    let first_author = authors
        .first()
        .map(|s| normalize_author(s))
        .unwrap_or_default();
    let key = format!(
        "{}|{}|{}",
        normalize_title(title),
        year.map(|y| y.to_string()).unwrap_or_default(),
        first_author
    );
    (
        format!("p_{}", short_hash(format!("meta:{key}").as_bytes())),
        "meta",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doi_takes_priority_and_is_normalized() {
        let (a, src) = compute_paper_id(Some("https://doi.org/10.1000/ABC"), None, "t", None, &[]);
        let (b, _) = compute_paper_id(Some("10.1000/abc"), Some("2402.00001v2"), "t", None, &[]);
        assert_eq!(src, "doi");
        assert_eq!(a, b);
        assert!(a.starts_with("p_") && a.len() == 18);
    }

    #[test]
    fn arxiv_version_is_stripped() {
        assert_eq!(normalize_arxiv("arXiv:2402.00001v3"), "2402.00001");
        assert_eq!(normalize_arxiv("https://arxiv.org/pdf/2402.00001v2.pdf"), "2402.00001");
    }

    #[test]
    fn meta_fingerprint_falls_back() {
        let (a, src) = compute_paper_id(None, None, "Some  Title!", Some(2024), &["A. Author".into()]);
        let (b, _) = compute_paper_id(None, None, "some title", Some(2024), &["a. author".into()]);
        assert_eq!(src, "meta");
        assert_eq!(a, b);
    }
}
