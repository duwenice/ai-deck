//! 托盘图标下方的浮窗。启动时就建好并藏起来，点图标时只移动和显示，不会白屏。
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "tray-popover";
const WIDTH: f64 = 340.0;
const INITIAL_HEIGHT: f64 = 420.0;
/// 与界面外框的 max-h 一致，账号再多也在浮窗内部滚动
const MAX_HEIGHT: f64 = 640.0;
const RADIUS: f64 = 16.0;
const GAP: f64 = 6.0;
const SCREEN_MARGIN: f64 = 8.0;
/// 点图标时浮窗会先因失焦收起，这段时间内的按下仍算“点的时候是开着的”
const JUST_HIDDEN: Duration = Duration::from_millis(150);

#[derive(Default)]
pub struct Popover(Mutex<State>);

#[derive(Default)]
struct State {
    anchor: Option<Anchor>,
    hidden_at: Option<Instant>,
    open_at_press: bool,
    /// 弹出前用户正在用的应用
    previous_app: Option<Retained<NSRunningApplication>>,
}

/// 托盘图标和它所在屏幕的位置，单位是 macOS 的逻辑点（各屏缩放不同也能统一算）
#[derive(Clone, Copy, Debug)]
struct Anchor {
    center_x: f64,
    bottom: f64,
    screen_left: f64,
    screen_right: f64,
}

impl Anchor {
    fn locate(handle: &AppHandle, icon: &Rect) -> Result<Self> {
        // 图标坐标按所在屏的缩放换算过，得先用光标认出是哪块屏才能还原
        let primary = handle.primary_monitor()?.context("没有找到屏幕")?;
        let cursor = handle.cursor_position()?.to_logical::<f64>(primary.scale_factor());
        let screen = handle.monitor_from_point(cursor.x, cursor.y)?.unwrap_or(primary);
        let scale = screen.scale_factor();
        let (position, size) = (icon.position.to_logical::<f64>(scale), icon.size.to_logical::<f64>(scale));
        let left = screen.position().to_logical::<f64>(scale).x;
        Ok(Self {
            center_x: position.x + size.width / 2.0,
            bottom: position.y + size.height,
            screen_left: left,
            screen_right: left + screen.size().to_logical::<f64>(scale).width,
        })
    }

    /// 居中对齐图标，放不下时贴着屏幕边缘
    fn origin(&self) -> LogicalPosition<f64> {
        let rightmost = self.screen_right - SCREEN_MARGIN - WIDTH;
        let x = (self.center_x - WIDTH / 2.0).min(rightmost).max(self.screen_left + SCREEN_MARGIN);
        LogicalPosition::new(x, self.bottom + GAP)
    }
}

fn state(handle: &AppHandle) -> MutexGuard<'_, State> {
    handle.state::<Popover>().inner().0.lock().unwrap_or_else(|e| e.into_inner())
}

fn webview(handle: &AppHandle) -> Option<WebviewWindow> {
    handle.get_webview_window(LABEL)
}

pub fn create(handle: &AppHandle) -> tauri::Result<()> {
    handle.manage(Popover::default());
    WebviewWindowBuilder::new(handle, LABEL, WebviewUrl::App("index.html#tray".into()))
        .title("ai-deck")
        .inner_size(WIDTH, INITIAL_HEIGHT)
        .decorations(false)
        .transparent(true)
        .effects(EffectsBuilder::new().effect(Effect::Popover).state(EffectState::Active).radius(RADIUS).build())
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .build()?;
    Ok(())
}

/// 按下图标时先记住浮窗是不是开着：随后它会因失焦收起，松手时已经看不出来了
pub fn on_icon_pressed(handle: &AppHandle) {
    let visible = webview(handle).is_some_and(|w| w.is_visible().unwrap_or(false));
    let mut state = state(handle);
    state.open_at_press = visible || state.hidden_at.is_some_and(|t| t.elapsed() < JUST_HIDDEN);
}

pub fn on_icon_released(handle: &AppHandle, icon: &Rect) {
    if std::mem::take(&mut state(handle).open_at_press) {
        dismiss(handle);
    } else if let Err(e) = show(handle, icon) {
        eprintln!("打开菜单栏浮窗失败：{e:#}");
    }
}

fn show(handle: &AppHandle, icon: &Rect) -> Result<()> {
    let w = webview(handle).context("浮窗不存在")?;
    let anchor = Anchor::locate(handle, icon)?;
    {
        let mut state = state(handle);
        state.anchor = Some(anchor);
        state.previous_app = NSWorkspace::sharedWorkspace().frontmostApplication();
    }
    w.set_position(anchor.origin())?;
    w.show()?;
    w.set_focus()?;
    // 界面收到后重新取数，并跟上主窗口里改过的主题
    w.emit("popover-shown", ())?;
    Ok(())
}

pub fn hide(handle: &AppHandle) {
    let Some(w) = webview(handle).filter(|w| w.is_visible().unwrap_or(false)) else { return };
    state(handle).hidden_at = Some(Instant::now());
    let _ = w.hide();
}

/// 主动关掉浮窗，并把键盘焦点还给之前的应用。
/// 不还的话系统会改为聚焦主窗口，把本来在后台的它带到最前面。
pub fn dismiss(handle: &AppHandle) {
    let previous = state(handle).previous_app.take();
    if let Some(app) = previous {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
    }
    hide(handle);
}

/// 高度跟随内容。窗口变高时重新定一次位置，保证顶边不动。
pub fn fit(handle: &AppHandle, height: f64) -> tauri::Result<()> {
    let Some(w) = webview(handle) else { return Ok(()) };
    w.set_size(LogicalSize::new(WIDTH, height.clamp(1.0, MAX_HEIGHT)))?;
    let anchor = state(handle).anchor;
    anchor.map_or(Ok(()), |a| w.set_position(a.origin()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x(center_x: f64, screen_left: f64, screen_right: f64) -> f64 {
        Anchor { center_x, bottom: 24.0, screen_left, screen_right }.origin().x
    }

    #[test]
    fn 居中对齐图标_靠边时不出屏_副屏同样适用() {
        let a = Anchor { center_x: 1000.0, bottom: 24.0, screen_left: 0.0, screen_right: 1920.0 };
        assert_eq!((a.origin().x, a.origin().y), (830.0, 30.0));
        assert_eq!(x(1900.0, 0.0, 1920.0), 1920.0 - 8.0 - 340.0);
        assert_eq!(x(20.0, 0.0, 1920.0), 8.0);
        assert_eq!(x(-30.0, -1440.0, 0.0), -8.0 - 340.0);
    }
}
