use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use tauri::{AppHandle, Emitter};

use crate::app::App;
use crate::tray;
use crate::usage::scanner::ScanReport;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);
const QUOTA_START_DELAY: Duration = Duration::from_secs(5);
const QUOTA_CHECK_INTERVAL: Duration = Duration::from_secs(60);

/// 扫描并通知界面和托盘。进度事件限频，避免上千个文件刷爆 IPC。
pub fn scan(handle: &AppHandle, app: &App) -> Result<ScanReport> {
    let last = Mutex::new(Instant::now() - PROGRESS_INTERVAL);
    let report = app.usage.scan(&app.registry, &app.seat_list(), &|p| {
        let mut last = last.lock().unwrap();
        if last.elapsed() >= PROGRESS_INTERVAL || p.done == p.total {
            *last = Instant::now();
            let _ = handle.emit("scan-progress", &p);
        }
    })?;
    let _ = handle.emit("scan-finished", &report);
    tray::refresh(handle, app);
    Ok(report)
}

/// 用户点「立即刷新」：扫日志，同时看看有没有到点该查的额度
pub fn refresh_now(handle: &AppHandle, app: &Arc<App>) -> Result<ScanReport> {
    let (h, a) = (handle.clone(), app.clone());
    std::thread::spawn(move || refresh_quotas(&h, &a));
    scan(handle, app)
}

fn refresh_quotas(handle: &AppHandle, app: &App) {
    if app.refresh_due_quotas() {
        quota_updated(handle, app);
    }
}

/// 只通知额度变了。借用 `scan-finished` 会让所有页面都重新取数
pub fn quota_updated(handle: &AppHandle, app: &App) {
    let _ = handle.emit("quota-updated", ());
    tray::refresh(handle, app);
}

pub fn start(handle: &AppHandle, app: &Arc<App>) {
    let (h, a) = (handle.clone(), app.clone());
    std::thread::spawn(move || scan_loop(&h, &a));
    let (h, a) = (handle.clone(), app.clone());
    std::thread::spawn(move || quota_loop(&h, &a));
}

/// 启动后立即扫一次，之后按设置的间隔扫。改了间隔最多一分钟生效。
fn scan_loop(handle: &AppHandle, app: &App) {
    loop {
        if let Err(e) = scan(handle, app) {
            let _ = handle.emit("scan-failed", format!("{e:#}"));
        }
        let finished = Instant::now();
        while finished.elapsed() < Duration::from_secs(app.settings().refresh_minutes * 60) {
            std::thread::sleep(Duration::from_secs(20));
        }
    }
}

/// 查额度要十来秒，单独一个线程，不和扫描互相等。
/// 每分钟看一眼：先把 Claude 落在本机的额度记进历史，再看谁到点该查。真正的查询间隔由 `QuotaService` 按落盘时间把关：休眠醒来或重启后都不会多查。
fn quota_loop(handle: &AppHandle, app: &App) {
    std::thread::sleep(QUOTA_START_DELAY);
    loop {
        refresh_quotas(handle, app);
        if app.sample_quotas() {
            quota_updated(handle, app);
        }
        // 菜单栏上的倒计时和「已过重置时间」也靠它更新
        tray::refresh(handle, app);
        std::thread::sleep(QUOTA_CHECK_INTERVAL);
    }
}
