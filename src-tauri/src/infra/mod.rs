//! 与业务无关的基础设施：路径、事务式文件写入、差异、脱敏、子进程。
pub mod autostart;
pub mod diff;
pub mod env;
pub mod frontmatter;
pub mod fs_tx;
pub mod json_doc;
pub mod mask;
pub mod shell;
