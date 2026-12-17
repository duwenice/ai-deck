mod headline;

use std::sync::Arc;

use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::app::App;
use crate::{background, popover, window};

pub use headline::{options, TrayOption};

use headline::Headline;

const TRAY_ID: &str = "main";

/// 左键弹浮窗；右键留一份最简的原生菜单，随时能退出
pub fn create(handle: &AppHandle, app: &App) -> tauri::Result<()> {
    popover::create(handle)?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../../icons/tray.png"))?;
    let menu = MenuBuilder::new(handle).text("open", "打开主窗口").text("scan", "立即刷新").separator().text("quit", "退出").build()?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(icon)
        .tooltip("ai-deck")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray, event| on_click(tray.app_handle(), event))
        .build(handle)?;
    refresh(handle, app);
    Ok(())
}

pub fn refresh(handle: &AppHandle, app: &App) {
    let Some(tray) = handle.tray_by_id(TRAY_ID) else { return };
    let Headline { title, tooltip } = headline::current(app);
    let _ = tray.set_title(title.as_deref());
    let _ = tray.set_tooltip(Some(tooltip));
}

fn on_click(handle: &AppHandle, event: TrayIconEvent) {
    let TrayIconEvent::Click { button: MouseButton::Left, button_state, rect, .. } = event else { return };
    match button_state {
        MouseButtonState::Down => popover::on_icon_pressed(handle),
        MouseButtonState::Up => popover::on_icon_released(handle, &rect),
    }
}

fn on_menu(handle: &AppHandle, event: tauri::menu::MenuEvent) {
    match event.id().as_ref() {
        "open" => window::show(handle),
        "quit" => handle.exit(0),
        "scan" => {
            let (handle, app) = (handle.clone(), handle.state::<Arc<App>>().inner().clone());
            std::thread::spawn(move || background::refresh_now(&handle, &app));
        }
        _ => {}
    }
}
