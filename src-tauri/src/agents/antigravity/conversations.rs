//! Antigravity 自己的会话索引库，日志里没有工作目录，只能从这里查。只读打开。
use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};

use crate::core::SessionOrigin;
use crate::usage::projects::path_of;

fn open(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    let wal = path.with_extension("db-wal");
    if wal.exists() {
        return Ok(Connection::open_with_flags(path, flags)?);
    }
    // 没有 WAL 说明它没在运行。按不可变文件打开，免得 SQLite 在别人的目录里建临时文件
    let escaped = path.display().to_string().replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    Ok(Connection::open_with_flags(format!("file:{escaped}?immutable=1"), flags)?)
}

pub fn origins(path: &Path) -> Result<Vec<SessionOrigin>> {
    if !path.is_file() {
        return Ok(vec![]);
    }
    let conn = open(path)?;
    let mut stmt = conn.prepare("SELECT conversation_id, workspace_uris FROM conversation_summaries WHERE conversation_id IS NOT NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter_map(|(session, uris)| origin(session, &uris)).collect())
}

/// 一个会话可以挂多个工作区，第一个是打开它的那个
fn origin(session: String, uris: &str) -> Option<SessionOrigin> {
    let uris: Vec<String> = serde_json::from_str(uris).ok()?;
    Some(SessionOrigin { session, cwd: path_of(uris.first()?), inferred: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 取第一个工作区_空的和坏的跳过_不留下临时文件() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("conversation_summaries.db");
        assert!(origins(&path).unwrap().is_empty(), "没装时什么都不做");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                r#"CREATE TABLE conversation_summaries(conversation_id TEXT, workspace_uris TEXT NOT NULL);
                   INSERT INTO conversation_summaries VALUES('a','["file:///w/fx%20x","file:///w/b"]'),('b','[]'),('c','');"#,
            )
            .unwrap();
        assert_eq!(origins(&path).unwrap(), [SessionOrigin { session: "a".into(), cwd: "/w/fx x".into(), inferred: false }]);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
