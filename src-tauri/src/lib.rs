pub mod agents;
pub mod app;
mod background;
mod commands;
pub mod core;
pub mod health;
pub mod infra;
pub mod mcp;
pub mod memory;
mod popover;
pub mod quota;
pub mod seats;
pub mod settings;
pub mod skills;
mod tray;
pub mod usage;
mod window;
pub mod workflows;

use std::sync::Arc;

use tauri::{RunEvent, WindowEvent};

fn is_autostart(args: &[String]) -> bool {
    args.iter().any(|a| a == infra::autostart::FLAG)
}

pub fn run() {
    let env = infra::env::Env::from_system().expect("读取家目录失败");
    let app = Arc::new(app::App::new(env).expect("初始化数据目录失败"));
    let shared = app.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|handle, args, _| {
            if !is_autostart(&args) {
                window::show(handle);
            }
        }))
        .manage(app)
        .invoke_handler(tauri::generate_handler![
            commands::agents,
            commands::usage_dashboard,
            commands::usage_heatmap,
            commands::usage_scan,
            commands::usage_prices,
            commands::usage_price_save,
            commands::usage_price_remove,
            commands::quota_overview,
            commands::quota_refresh,
            commands::quota_history,
            commands::quota_attribution,
            commands::statusline_status,
            commands::statusline_preview,
            commands::seat_overview,
            commands::seat_create_preview,
            commands::seat_register,
            commands::seat_unregister,
            commands::seat_rename,
            commands::seat_reveal,
            commands::seat_config_get,
            commands::seat_config_preview,
            commands::seat_acknowledge_account,
            commands::seat_launch,
            commands::skill_overview,
            commands::skill_set_preview,
            commands::skill_detail,
            commands::skill_reveal,
            commands::skill_save_preview,
            commands::skill_create_preview,
            commands::skill_delete_preview,
            commands::mcp_overview,
            commands::mcp_reveal,
            commands::mcp_toggle_preview,
            commands::mcp_save_preview,
            commands::mcp_save_template,
            commands::mcp_remove_preview,
            commands::mcp_forget,
            commands::memory_overview,
            commands::memory_search,
            commands::memory_read,
            commands::memory_save_preview,
            commands::memory_create_preview,
            commands::memory_delete_preview,
            commands::memory_set_index_preview,
            commands::memory_reveal,
            commands::instruction_list,
            commands::instruction_read,
            commands::instruction_save_preview,
            commands::instruction_reveal,
            commands::instruction_add,
            commands::instruction_remove,
            commands::workflow_overview,
            commands::workflow_roles_get,
            commands::workflow_roles_save_preview,
            commands::workflow_save_preview,
            commands::workflow_delete_preview,
            commands::workflow_orca_runs,
            commands::workflow_orca_toggle_preview,
            commands::workflow_orca_run_now,
            commands::workflow_prompt_read,
            commands::workflow_prompt_save_preview,
            commands::workflow_prompt_reveal,
            commands::health_check,
            commands::health_fix_preview,
            commands::change_apply,
            commands::backup_list,
            commands::backup_restore_preview,
            commands::settings_get,
            commands::settings_save,
            commands::autostart_status,
            commands::autostart_set,
            commands::popover_fit,
            commands::popover_dismiss,
            commands::open_main_window,
            commands::open_external,
            commands::quit,
        ])
        .setup(move |tauri_app| {
            let handle = tauri_app.handle().clone();
            tray::create(&handle, &shared)?;
            if is_autostart(&std::env::args().collect::<Vec<_>>()) {
                window::stay_in_menu_bar(&handle);
            } else {
                window::show(&handle);
            }
            background::start(&handle, &shared);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("启动失败")
        .run(|handle, event| match event {
            // 关掉最后一个窗口不退出，只有托盘“退出”才真正结束
            RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
            RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == window::LABEL => window::stay_in_menu_bar(handle),
            RunEvent::WindowEvent { label, event: WindowEvent::Focused(false), .. } if label == popover::LABEL => popover::hide(handle),
            RunEvent::Reopen { .. } => window::show(handle),
            _ => {}
        });
}
