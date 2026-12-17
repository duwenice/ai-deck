use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// 一条要执行的外部命令。`stdin` 可能含密钥，只走管道，不进命令行参数。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct RunSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub stdin: Option<String>,
}

impl RunSpec {
    /// 展示用命令行，不含 stdin 内容
    pub fn display(&self) -> String {
        let env = self.env.iter().map(|(k, v)| format!("{k}={} ", quote(v))).collect::<String>();
        let args = self.args.iter().map(|a| format!(" {}", quote(a))).collect::<String>();
        let name = self.program.file_name().unwrap_or_default().to_string_lossy();
        let pipe = if self.stdin.is_some() { "  ← 定义经 stdin 传入" } else { "" };
        format!("{env}{name}{args}{pipe}")
    }
}

pub fn quote(s: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c);
    if !s.is_empty() && s.chars().all(safe) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// 从 Finder 启动的应用 PATH 很短，常见安装位置要自己补上。
pub fn search_path(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![
        home.join(".local/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        home.join(".bun/bin"),
        home.join(".npm-global/bin"),
        home.join(".cargo/bin"),
        "/Applications/Orca.app/Contents/Resources/bin".into(),
        home.join("Applications/Orca.app/Contents/Resources/bin"),
    ];
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

pub fn find_binary(home: &Path, name: &str) -> Option<PathBuf> {
    search_path(home).into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

pub fn joined_path(home: &Path) -> OsString {
    std::env::join_paths(search_path(home)).unwrap_or_default()
}

/// 在 Finder 里选中一个文件。路径由调用方校验过
pub fn reveal(path: &Path) -> Result<()> {
    open(&[OsString::from("-R"), path.into()])
}

/// 用系统浏览器打开网页；其它协议一律不放行
pub fn open_url(url: &str) -> Result<()> {
    let web = ["https://", "http://"].iter().any(|scheme| url.starts_with(scheme));
    ensure!(web && !url.contains(|c: char| c.is_whitespace() || c.is_control()), "只能打开网页链接");
    open(&[url.into()])
}

fn open(args: &[OsString]) -> Result<()> {
    let status = Command::new("/usr/bin/open").args(args).stdin(Stdio::null()).status()?;
    ensure!(status.success(), "系统没能打开它");
    Ok(())
}

/// 单路输出最多留这么多，再多就丢弃，避免失控的命令吃光内存
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// 命令已退出、但它留下的后台进程还占着输出管道时，最多再等这么久
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// 在后台读完一路输出。读到多少随时能取，不必等管道关闭。
struct Drain {
    text: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

impl Drain {
    fn start(mut pipe: impl Read + Send + 'static) -> Self {
        let text = Arc::new(Mutex::new(Vec::new()));
        let shared = text.clone();
        let reader = std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            // 超过上限也继续读走，否则子进程会堵在写管道上
            while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                let mut text = shared.lock().unwrap_or_else(|e| e.into_inner());
                let room = MAX_OUTPUT.saturating_sub(text.len());
                text.extend_from_slice(&chunk[..n.min(room)]);
            }
        });
        Self { text, reader }
    }

    fn collect(self, deadline: Instant) -> String {
        while !self.reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let text = self.text.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&text).trim().to_string()
    }
}

/// 子进程自成一组，连同它拉起的后代一起结束
fn kill_group(child: &mut Child) {
    if let Ok(pgid) = i32::try_from(child.id()) {
        // SAFETY: 只是发信号，不涉及内存；子进程还没被 wait，进程组号不会被复用
        unsafe { libc::kill(-pgid, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn run(home: &Path, spec: &RunSpec, timeout: Duration) -> Result<String> {
    let mut child = Command::new(&spec.program)
        .args(&spec.args)
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .env("PATH", joined_path(home))
        .current_dir(home)
        .process_group(0)
        .stdin(if spec.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("无法启动 {}", spec.program.display()))?;
    if let (Some(text), Some(mut pipe)) = (&spec.stdin, child.stdin.take()) {
        // 子进程可能不读 stdin 就退出，真实原因以它的退出码和 stderr 为准
        let _ = pipe.write_all(text.as_bytes());
    }
    let out = Drain::start(child.stdout.take().expect("piped"));
    let err = Drain::start(child.stderr.take().expect("piped"));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            kill_group(&mut child);
            bail!("命令超过 {} 秒未结束，已终止：{}", timeout.as_secs(), spec.display());
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let deadline = Instant::now() + DRAIN_GRACE;
    let (out, err) = (out.collect(deadline), err.collect(deadline));
    if !status.success() {
        let detail = if err.is_empty() { &out } else { &err };
        bail!("{} 执行失败：{}", spec.display(), super::mask::text(detail));
    }
    Ok(if out.is_empty() { err } else { out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 只放行网页链接() {
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "-R /", "https://a b", "/Applications"] {
            assert!(open_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn 引号和空格路径能安全拼进命令行() {
        assert_eq!(quote("/a/b-1"), "/a/b-1");
        assert_eq!(quote("/a b/it's"), r"'/a b/it'\''s'");
    }

    #[test]
    fn 展示命令不泄漏_stdin() {
        let spec = RunSpec { program: "/x/claude".into(), args: vec!["mcp".into()], env: vec![], stdin: Some("SECRET".into()) };
        assert!(!spec.display().contains("SECRET"));
    }

    fn sh(script: &str, timeout: Duration) -> (Result<String>, Duration) {
        let spec = RunSpec { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], ..Default::default() };
        let started = Instant::now();
        (run(Path::new("/tmp"), &spec, timeout), started.elapsed())
    }

    #[test]
    fn 超时连后代进程一起结束() {
        let d = tempfile::tempdir().unwrap();
        let mark = d.path().join("mark");
        let (result, took) = sh(&format!("(sleep 1; touch '{}') & sleep 30", mark.display()), Duration::from_millis(200));
        assert!(result.is_err() && took < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1300));
        assert!(!mark.exists(), "后台的后代进程也应该被结束");
    }

    #[test]
    fn 后代占着管道时不会一直等() {
        let (result, took) = sh("echo ok; sleep 8 &", Duration::from_secs(5));
        assert_eq!(result.unwrap(), "ok");
        assert!(took < Duration::from_secs(5));
    }

    #[test]
    fn 输出过大时截断而不是撑爆内存() {
        let (result, _) = sh("head -c 6000000 /dev/zero | tr '\\0' a", Duration::from_secs(20));
        assert_eq!(result.unwrap().len(), MAX_OUTPUT);
    }
}
