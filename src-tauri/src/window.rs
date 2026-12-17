use serde::{Deserialize, Serialize};
use tauri::{ActivationPolicy, AppHandle, Emitter, Manager, TitleBarStyle, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "main";

/// 打开主窗口后要落到哪一页，`agent` 是页内选中的 Agent
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Destination {
    pub page: String,
    pub agent: Option<String>,
}

impl Destination {
    /// 拼进地址栏的 `#`，只留得下简单标识
    fn hash(&self) -> String {
        let simple = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>();
        let agent = self.agent.as_deref().map(|a| format!("/{}", simple(a))).unwrap_or_default();
        format!("{}{agent}", simple(&self.page))
    }
}

pub fn show(handle: &AppHandle) {
    open(handle, None);
}

/// 关窗即销毁 WebView，只留托盘常驻；再次打开时重建。
pub fn open(handle: &AppHandle, destination: Option<Destination>) {
    let _ = handle.set_activation_policy(ActivationPolicy::Regular);
    if let Some(w) = handle.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        if let Some(d) = destination {
            let _ = w.emit_to(LABEL, "navigate", d);
        }
        return;
    }
    // 新窗口还没开始监听事件，目的地随地址带过去
    let url = destination.map_or_else(WebviewUrl::default, |d| WebviewUrl::App(format!("index.html#{}", d.hash()).into()));
    let built = WebviewWindowBuilder::new(handle, LABEL, url)
        .title("ai-deck")
        .inner_size(1180.0, 780.0)
        .min_inner_size(940.0, 620.0)
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .center()
        .build();
    match built {
        Ok(w) => drop(w.set_focus()),
        Err(e) => eprintln!("创建窗口失败：{e}"),
    }
}

/// 没有主窗口时不占 Dock
pub fn stay_in_menu_bar(handle: &AppHandle) {
    let _ = handle.set_activation_policy(ActivationPolicy::Accessory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 目的地只留简单标识() {
        let d = |page: &str, agent: Option<&str>| Destination { page: page.into(), agent: agent.map(Into::into) }.hash();
        assert_eq!(d("seats", Some("claude")), "seats/claude");
        assert_eq!(d("seats", None), "seats");
        assert_eq!(d("../x?y", Some("a/b#c")), "xy/abc");
    }
}
