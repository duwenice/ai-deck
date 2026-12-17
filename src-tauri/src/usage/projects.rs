//! 会话目录 → 仓库和工作树。同一个仓库的所有 worktree 归到一个名字下。
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// 仓库名；不在任何仓库里时是目录本身（以 `~` 或 `/` 开头），临时目录统一叫 `TEMPORARY`
    pub repo: String,
    /// 主工作区为空
    pub worktree: String,
}

impl Project {
    fn new(repo: impl Into<String>, worktree: impl Into<String>) -> Self {
        Self { repo: repo.into(), worktree: worktree.into() }
    }
}

const ORCA_WORKSPACES: &str = "orca/workspaces";
const CHECKOUTS: &str = "Documents/git";
/// 读这里面的文件、列这里的目录都会弹系统授权；只问路径在不在不会
const PROTECTED: [&str; 3] = ["Documents", "Desktop", "Downloads"];

/// 脚本常在临时目录里建随机名目录来跑 Agent，各算一个项目没有意义
pub const TEMPORARY: &str = "临时目录";
const TEMPORARY_ROOTS: [&str; 4] = ["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"];
/// Orca 列会话时建的一次性目录，用完就删
const ORCA_LISTINGS: &str = "Library/Application Support/orca/acp-listing-sessions";

fn is_temporary(home: &Path, cwd: &Path) -> bool {
    match cwd.strip_prefix(home) {
        Ok(rest) => rest.starts_with(ORCA_LISTINGS),
        Err(_) => TEMPORARY_ROOTS.iter().any(|root| cwd.starts_with(root)),
    }
}

pub fn locate(home: &Path, cwd: &Path) -> Project {
    if is_temporary(home, cwd) {
        return Project::new(TEMPORARY, "");
    }
    // 目录名里就写着仓库和工作树，worktree 删掉以后照样认得
    if let Some([repo, rest @ ..]) = below(&home.join(ORCA_WORKSPACES), cwd).as_deref() {
        return Project::new(repo, rest.first().cloned().unwrap_or_default());
    }
    if let Some(found) = cwd.ancestors().take_while(|d| *d != home).find_map(|dir| checkout(home, dir)) {
        return found;
    }
    if let Some([repo, ..]) = below(&home.join(CHECKOUTS), cwd).as_deref() {
        let dir = home.join(CHECKOUTS).join(repo);
        let removed = if dir.exists() { None } else { beside_repo(&dir) };
        return removed.unwrap_or_else(|| Project::new(repo, ""));
    }
    let shown = match cwd.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) if cwd.is_dir() => format!("~/{}", rest.display()),
        Err(_) if cwd.is_dir() => cwd.display().to_string(),
        // 目录已经不在了，多半是挪走的仓库，用目录名还能和现在的合到一起
        _ => name_of(cwd),
    };
    Project::new(shown, "")
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn below(root: &Path, path: &Path) -> Option<Vec<String>> {
    let parts = path.strip_prefix(root).ok()?.components();
    let names: Vec<_> = parts
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    (!names.is_empty()).then_some(names)
}

/// `.git` 是目录就是主工作区；是文件说明这是 worktree，里面写着主仓库在哪
fn checkout(home: &Path, dir: &Path) -> Option<Project> {
    let git = dir.join(".git");
    if git.is_dir() {
        return Some(Project::new(name_of(dir), ""));
    }
    if git.is_file() && PROTECTED.iter().any(|p| dir.starts_with(home.join(p))) {
        return Some(beside_repo(dir).unwrap_or_else(|| Project::new(name_of(dir), "")));
    }
    let text = std::fs::read_to_string(git).ok()?;
    let target = Path::new(text.strip_prefix("gitdir:")?.trim());
    let main = target.ancestors().find(|p| p.file_name().is_some_and(|n| n == "worktrees")).and_then(|p| p.parent()?.parent());
    Some(main.map_or_else(|| Project::new(name_of(dir), ""), |repo| Project::new(name_of(repo), name_of(dir))))
}

/// 和主仓库并排建的 worktree 习惯叫「仓库名-后缀」，靠还在的主仓库认回来
fn beside_repo(dir: &Path) -> Option<Project> {
    let (root, name) = (dir.parent()?, name_of(dir));
    let cuts = name.rmatch_indices('-').map(|(i, _)| &name[..i]);
    cuts.into_iter().find(|repo| root.join(repo).join(".git").is_dir()).map(|repo| Project::new(repo, name.clone()))
}

/// `file:///a/b%20c` 或普通路径
pub fn path_of(raw: &str) -> PathBuf {
    let Some(encoded) = raw.strip_prefix("file://") else { return raw.into() };
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| encoded.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(home: &Path, rel: &str) -> (String, String) {
        let p = locate(home, &home.join(rel));
        (p.repo, p.worktree)
    }

    fn pair(repo: &str, worktree: &str) -> (String, String) {
        (repo.into(), worktree.into())
    }

    #[test]
    fn 主仓库_orca_工作树和并排工作树归到同一个仓库() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        let main = home.join("Documents/git/demo-repo");
        std::fs::create_dir_all(main.join(".git/worktrees/side")).unwrap();
        std::fs::create_dir_all(main.join("sub/dir")).unwrap();
        let side = home.join("code/side");
        std::fs::create_dir_all(&side).unwrap();
        std::fs::write(side.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees/side").display())).unwrap();

        assert_eq!(at(home, "Documents/git/demo-repo"), pair("demo-repo", ""));
        assert_eq!(at(home, "Documents/git/demo-repo/sub/dir"), pair("demo-repo", ""));
        assert_eq!(at(home, "orca/workspaces/demo-repo/feature-2/src/main"), pair("demo-repo", "feature-2"), "目录不存在也认得");
        assert_eq!(at(home, "code/side"), pair("demo-repo", "side"));
        assert_eq!(at(home, "Documents/git/demo-repo-g123"), pair("demo-repo", "demo-repo-g123"), "已删除的并排工作树");
        assert_eq!(at(home, "Documents/git/gone"), pair("gone", ""));
        assert_eq!(at(home, "Documents/fx/demo-repo"), pair("demo-repo", ""), "挪走的旧目录");
    }

    #[test]
    fn 受系统保护的目录里不读文件_只按名字认工作树() {
        let d = tempfile::tempdir().unwrap();
        let git = d.path().join("Documents/git");
        std::fs::create_dir_all(git.join("web/.git/worktrees/x")).unwrap();
        for name in ["web-f-1", "other"] {
            std::fs::create_dir_all(git.join(name)).unwrap();
            std::fs::write(git.join(name).join(".git"), format!("gitdir: {}\n", git.join("web/.git/worktrees/x").display())).unwrap();
        }
        assert_eq!(at(d.path(), "Documents/git/web-f-1/src"), pair("web", "web-f-1"));
        assert_eq!(at(d.path(), "Documents/git/other"), pair("other", ""), "没去读 .git，认不出主仓库");
    }

    #[test]
    fn 不在仓库里时如实显示目录() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("Documents/git")).unwrap();
        assert_eq!(at(d.path(), "Documents/git"), pair("~/Documents/git", ""));
        assert_eq!(at(d.path(), ""), pair("~", ""));
    }

    #[test]
    fn 临时目录合成一个_不管目录还在不在() {
        let home = Path::new("/Users/me");
        let repo = |cwd: &str| locate(home, Path::new(cwd)).repo;
        for cwd in [
            "/tmp", "/tmp/run-1", "/private/tmp/a/b", "/var/folders/7y/x/T/run-2", "/private/var/folders/7y/x/T/magpie-agy-models-z5iIuW",
            "/Users/me/Library/Application Support/orca/acp-listing-sessions/antigravity/run-xkal32",
        ] {
            assert_eq!(repo(cwd), TEMPORARY, "{cwd}");
        }
        for cwd in ["/tmpfiles/x", "/var/log/x", "/Users/me/Library/Application Support/orca/x"] {
            assert_eq!(repo(cwd), "x", "{cwd}");
        }
        // 克隆在临时目录里的仓库也一样
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("clone/.git")).unwrap();
        assert_eq!(repo(&d.path().join("clone").display().to_string()), TEMPORARY);
    }

    #[test]
    fn 文件地址还原成路径() {
        assert_eq!(path_of("file:///a/AI%20Coding/%E4%B8%AD"), PathBuf::from("/a/AI Coding/中"));
        assert_eq!(path_of("/a/100%"), PathBuf::from("/a/100%"));
    }
}
