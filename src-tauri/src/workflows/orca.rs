//! 通过本地 `orca` CLI 读取与同步 Orca 定时任务（纯本地，不碰凭证）。
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::infra::env::Env;
use crate::infra::shell::{self, RunSpec};

const ORCA_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Serialize, Clone, Debug)]
pub struct OrcaAutomation {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub schedule: String,
    pub schedule_raw: String,
    pub precheck: Option<String>,
    pub workspace: Option<String>,
    pub next_run_at: Option<i64>,
    pub last_run_at: Option<i64>,
    pub last_run_status: Option<String>,
    pub prompt: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct OrcaRun {
    pub id: String,
    pub run_number: Option<i64>,
    pub status: String,
    pub trigger: String,
    pub started_at: Option<i64>,
    pub precheck_stdout: Option<String>,
    pub error: Option<String>,
}

pub fn binary(env: &Env) -> Option<PathBuf> {
    shell::find_binary(&env.home, "orca")
}

fn run_json(env: &Env, args: &[&str]) -> Result<Value> {
    let bin = binary(env).context("本机未找到 orca 命令")?;
    let spec = RunSpec { program: bin, args: args.iter().map(|s| (*s).into()).collect(), env: vec![], stdin: None };
    let out = shell::run(&env.home, &spec, ORCA_TIMEOUT)?;
    let parsed: Value = serde_json::from_str(&out).context("无法解析 orca 输出")?;
    if parsed.get("ok").and_then(Value::as_bool) == Some(false) {
        let msg = parsed.pointer("/error/message").and_then(Value::as_str).unwrap_or("orca 返回失败");
        bail!("{msg}");
    }
    Ok(parsed)
}

pub fn list(env: &Env) -> Result<Vec<OrcaAutomation>> {
    let val = run_json(env, &["automations", "list", "--json"])?;
    parse_list(env, &val)
}

pub fn runs(env: &Env, automation_id: &str, limit: usize) -> Result<Vec<OrcaRun>> {
    let lim = limit.clamp(1, 50).to_string();
    let val = run_json(env, &["automations", "runs", "--id", automation_id, "--limit", &lim, "--json"])?;
    Ok(parse_runs(&val))
}

pub fn run_now(env: &Env, automation_id: &str) -> Result<()> {
    let _ = run_json(env, &["automations", "run", automation_id, "--json"])?;
    Ok(())
}

pub fn edit_spec(
    env: &Env,
    automation_id: &str,
    agent: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    enabled: Option<bool>,
) -> Result<RunSpec> {
    let bin = binary(env).context("本机未找到 orca 命令")?;
    let mut args = vec!["automations".into(), "edit".into(), automation_id.into()];
    if let Some(a) = agent.filter(|s| !s.is_empty()) {
        args.push("--agent".into());
        args.push(a.into());
    }
    if let Some(m) = model.filter(|s| !s.is_empty()) {
        args.push("--model".into());
        args.push(m.into());
    }
    if let Some(e) = effort.filter(|s| !s.is_empty()) {
        args.push("--effort".into());
        args.push(e.into());
    }
    if let Some(en) = enabled {
        args.push(if en { "--enabled" } else { "--disabled" }.into());
    }
    args.push("--json".into());
    Ok(RunSpec { program: bin, args, env: vec![], stdin: None })
}

fn parse_list(env: &Env, val: &Value) -> Result<Vec<OrcaAutomation>> {
    let autos = val.pointer("/result/automations").and_then(Value::as_array).cloned().unwrap_or_default();
    let items = val.pointer("/result/items").and_then(Value::as_array).cloned().unwrap_or_default();
    let status_of = |id: &str| -> (Option<String>, Option<i64>) {
        items
            .iter()
            .find(|it| it.get("automationId").and_then(Value::as_str) == Some(id))
            .map(|it| {
                let st = it.pointer("/usageSummary/lastRunStatus").and_then(Value::as_str).map(String::from);
                let at = it.pointer("/usageSummary/lastRunAt").and_then(Value::as_i64).map(|ms| ms / 1000);
                (st, at)
            })
            .unwrap_or((None, None))
    };

    let mut out = Vec::with_capacity(autos.len());
    for a in autos {
        let Some(id) = a.get("id").and_then(Value::as_str) else { continue };
        let name = a.get("name").and_then(Value::as_str).unwrap_or(id).to_string();
        let enabled = a.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let agent = a.get("agentId").and_then(Value::as_str).unwrap_or("").to_string();
        let model = a
            .pointer("/launchSetup/model")
            .or_else(|| a.get("model"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let effort = a
            .pointer("/launchSetup/effort")
            .or_else(|| a.get("effort"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let schedule_raw = a.get("rrule").and_then(Value::as_str).unwrap_or("").to_string();
        let precheck = a.pointer("/precheck/command").and_then(Value::as_str).map(|p| env.tilde(std::path::Path::new(p)));
        let workspace = a.pointer("/runContext/path").and_then(Value::as_str).map(|p| env.tilde(std::path::Path::new(p)));
        let next_run_at = a.get("nextRunAt").and_then(Value::as_i64).map(|ms| ms / 1000);
        let (last_run_status, item_last_at) = status_of(id);
        let last_run_at = item_last_at.or_else(|| a.get("lastRunAt").and_then(Value::as_i64).map(|ms| ms / 1000));
        let prompt = a.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
        out.push(OrcaAutomation {
            id: id.into(),
            name,
            enabled,
            agent,
            model,
            effort,
            schedule: humanize_schedule(&schedule_raw),
            schedule_raw,
            precheck,
            workspace,
            next_run_at,
            last_run_at,
            last_run_status,
            prompt,
        });
    }
    Ok(out)
}

fn parse_runs(val: &Value) -> Vec<OrcaRun> {
    val.pointer("/result/runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r.get("id").and_then(Value::as_str)?.to_string();
            let run_number = r.get("runNumber").and_then(Value::as_i64);
            let status = r.get("status").and_then(Value::as_str).unwrap_or("unknown").to_string();
            let trigger = r.get("trigger").and_then(Value::as_str).unwrap_or("").to_string();
            let started_at = r.get("startedAt").or_else(|| r.get("createdAt")).and_then(Value::as_i64).map(|ms| ms / 1000);
            let precheck_stdout = r
                .pointer("/precheckResult/stdout")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let error = r.get("error").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
            Some(OrcaRun { id, run_number, status, trigger, started_at, precheck_stdout, error })
        })
        .collect()
}

pub fn humanize_schedule(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return "手动触发".into();
    }
    if let Some(rest) = raw.strip_prefix("*/") {
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if parts.len() == 5 && parts[1..] == ["*", "*", "*", "*"] {
            return format!("每 {} 分钟", parts[0]);
        }
    }
    if raw.starts_with("FREQ=") {
        let mut freq = "";
        let mut byday = "";
        let mut hour = None;
        let mut min = None;
        for part in raw.split(';') {
            if let Some((k, v)) = part.split_once('=') {
                match k {
                    "FREQ" => freq = v,
                    "BYDAY" => byday = v,
                    "BYHOUR" => hour = v.parse::<u32>().ok(),
                    "BYMINUTE" => min = v.parse::<u32>().ok(),
                    _ => {}
                }
            }
        }
        let time = match (hour, min) {
            (Some(h), Some(m)) => format!("{h:02}:{m:02}"),
            (Some(h), None) => format!("{h:02}:00"),
            _ => String::new(),
        };
        if freq == "WEEKLY" && byday == "MO,TU,WE,TH,FR" {
            return format!("工作日 {time}").trim().into();
        }
        if freq == "DAILY" {
            return format!("每天 {time}").trim().into();
        }
    }
    raw.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 定时表达式翻译为人话() {
        assert_eq!(humanize_schedule("*/15 * * * *"), "每 15 分钟");
        assert_eq!(humanize_schedule("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;BYHOUR=8;BYMINUTE=30"), "工作日 08:30");
        assert_eq!(humanize_schedule("FREQ=DAILY;BYHOUR=9;BYMINUTE=0"), "每天 09:00");
        assert_eq!(humanize_schedule(""), "手动触发");
    }
}
