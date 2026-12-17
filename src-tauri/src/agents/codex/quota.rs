use serde_json::Value;

use super::Codex;
use crate::core::*;
use crate::infra::env::Env;

impl QuotaReader for Codex {
    fn read(&self, _env: &Env, _seat: &Seat, observed: Option<QuotaObservation>) -> QuotaReport {
        match observed {
            Some(q) => QuotaReport {
                windows: q.windows,
                updated_at: Some(q.captured_at),
                source: "来自最近一次 Codex 会话记录".into(),
                plan: q.plan,
                ..Default::default()
            },
            None => QuotaReport {
                source: "用 ChatGPT 账号跑过一次 Codex 会话后就会显示".into(),
                note: Some("还没有额度数据".into()),
                ..Default::default()
            },
        }
    }

    /// Codex 能接第三方模型（例如 `deepseek-*`），那些不占 OpenAI 的额度。
    /// `unknown` 是老日志没写型号，仍是官方模型
    fn counts_toward(&self, _group: Option<&str>, model: &str) -> bool {
        let model = model.to_ascii_lowercase();
        let reasoning = model.strip_prefix('o').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        reasoning || ["gpt", "codex", "unknown"].iter().any(|p| model.starts_with(p))
    }
}

/// Codex 把服务端返回的额度写在 token_count 事件里；窗口为空的记录不覆盖已有数据。
pub fn observe(limits: &Value, captured_at: i64) -> Option<QuotaObservation> {
    let windows: Vec<_> = ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let w = limits.get(*key)?;
            let minutes = w.get("window_minutes").and_then(Value::as_i64).unwrap_or(0);
            Some(QuotaWindow {
                label: window_label(minutes),
                used_percent: Some(w.get("used_percent")?.as_f64()?),
                resets_at: w.get("resets_at").and_then(Value::as_i64),
                kind: window_kind(minutes).map(Into::into),
                ..Default::default()
            })
        })
        .collect();
    (!windows.is_empty()).then(|| QuotaObservation {
        captured_at,
        windows,
        plan: limits.get("plan_type").and_then(Value::as_str).map(Into::into),
    })
}

fn window_kind(minutes: i64) -> Option<&'static str> {
    match minutes {
        300 => Some(KIND_5H),
        10080 => Some(KIND_WEEKLY),
        _ => None,
    }
}

fn window_label(minutes: i64) -> String {
    match minutes {
        0 => "额度".into(),
        m if m % 1440 == 0 => format!("{} 天", m / 1440),
        m if m % 60 == 0 => format!("{} 小时", m / 60),
        m => format!("{m} 分钟"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 第三方模型不占官方额度() {
        assert!(["gpt-6.2-sol", "codex-mini", "o4-mini", "unknown"].iter().all(|m| Codex.counts_toward(None, m)));
        assert!(["deepseek-v4-flash", "opus", "glm-5"].iter().all(|m| !Codex.counts_toward(None, m)));
    }

    #[test]
    fn 空窗口忽略_窗口长度翻译成人话() {
        assert!(observe(&serde_json::json!({"primary": null, "secondary": null}), 1).is_none());
        let q = observe(&serde_json::json!({"plan_type":"plus","primary":{"used_percent":95.0,"window_minutes":300,"resets_at":9},"secondary":{"used_percent":15.0,"window_minutes":10080,"resets_at":99}}), 1).unwrap();
        assert_eq!(q.windows.iter().map(|w| w.label.as_str()).collect::<Vec<_>>(), ["5 小时", "7 天"]);
        assert_eq!(q.windows.iter().map(|w| w.kind.as_deref()).collect::<Vec<_>>(), [Some(KIND_5H), Some(KIND_WEEKLY)]);
        let old: QuotaObservation = serde_json::from_str(r#"{"captured_at":1,"windows":[{"label":"5 小时","used_percent":7.0,"resets_at":null}],"plan":null}"#).unwrap();
        assert_eq!((old.windows[0].used_percent, &old.windows[0].group), (Some(7.0), &None), "旧数据照样能读");
    }
}
