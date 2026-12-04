use std::fs;
use std::io;
use std::path::Path;

use crate::util::short_id;

pub fn ensure_dir(path: &Path) -> io::Result<()> {
    if !path.exists() {
        fs::create_dir_all(path)?;
    }
    Ok(())
}

/// 先写同目录临时文件再 rename，避免半个文件被读到。
pub fn write_bytes_atomic(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| io::Error::other("目标路径缺少父目录"))?;
    ensure_dir(parent)?;
    let tmp = parent.join(format!(".tmp_{}", short_id()));
    fs::write(&tmp, bytes)?;
    match fs::rename(&tmp, dest) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            Err(err)
        }
    }
}

pub fn remove_dir_all_if_exists(path: &Path) -> io::Result<()> {
    if path.exists() {
        remove_dir_all_retry(path)?;
    }
    Ok(())
}

/// Windows 上目录删除偶发 ERROR_DIR_NOT_EMPTY（文件处于 delete-pending），做少量重试。
fn remove_dir_all_retry(path: &Path) -> io::Result<()> {
    let mut last_err = None;
    for attempt in 1..=3u32 {
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(100 * attempt as u64));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("删除目录失败")))
}
