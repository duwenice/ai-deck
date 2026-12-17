//! 真实数据只读冒烟：读本机三家 Agent 的日志和配置，只往指定的临时目录写。
//! 用法：cargo run --release --example smoke -- <数据目录> [导出 JSON 的目录]
use std::collections::BTreeMap;
use std::path::PathBuf;

use ai_deck_lib::app::App;
use ai_deck_lib::infra::env::Env;
use ai_deck_lib::usage::query::{Filter, Range};
use ai_deck_lib::memory::index;
use ai_deck_lib::quota::history::Span;
use ai_deck_lib::{health, quota, skills};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1).map(PathBuf::from);
    let app_data = args.next().expect("第一个参数是数据目录");
    let env = Env { app_data, ..Env::from_system()? };
    let app = App::new(env)?;
    let seats = app.seat_list();
    for round in ["首次扫描", "二次增量"] {
        let r = app.usage.scan(&app.registry, &seats, &|_| {})?;
        println!(
            "{round}：{} 个文件，变化 {}，读 {:.1} MB，新增 {} 条，耗时 {} ms，错误 {}",
            r.files, r.changed_files, r.bytes_read as f64 / 1e6, r.new_events, r.elapsed_ms, r.errors.len()
        );
    }
    let all = app.usage.dashboard(&Filter { agent: None, seat: None, range: Range::All })?;
    for a in &all.agents {
        let s = &a.sum;
        println!(
            "{:<12} 请求 {:>6}  input {}  cache_read {}  写入短/长 {}/{}  output {}  子agent output {}  ≈${:.2}  未定价 {}",
            a.agent, s.requests, s.input, s.cache_read, s.cache_write_short, s.cache_write_long, s.output, s.subagent_output, s.cost, s.unpriced
        );
    }
    for m in all.models.iter().filter(|m| !m.priced) {
        println!("  未收录单价：{} / {}（{} token）", m.agent, m.name, m.sum.total);
    }
    println!("输出速度 ≥{:.1} token/秒（{} 次计时）", all.speed.tok_per_sec.unwrap_or_default(), all.speed.timed_samples);
    for m in &all.speeds {
        let speed = m.speed.tok_per_sec.map_or("—".into(), |v| format!("≥{v:.1}"));
        println!("  {:<12} {:<34} {speed:>8}  计时 {:>6} / 请求 {:>6}  平均 {:.1} 秒", m.agent, m.model, m.speed.timed_samples, m.requests, m.speed.avg_duration_sec.unwrap_or_default());
    }
    let heat = app.usage.heatmap(None)?;
    let (tokens, requests, cost) = heat.iter().fold((0, 0, 0.0), |(t, r, c), d| (t + d.tokens, r + d.requests, c + d.cost));
    println!(
        "热力图 {} 天（{} ~ {}），有用量 {} 天，合计 token {tokens}（全部口径 {}）请求 {requests}（{}）≈${cost:.2}",
        heat.len(), heat[0].day, heat[heat.len() - 1].day, heat.iter().filter(|d| d.requests > 0).count(), all.totals.total, all.totals.requests
    );
    let today = app.usage.dashboard(&Filter { agent: None, seat: None, range: Range::Today })?;
    let hours: Vec<_> = today.series.iter().filter(|b| !b.models.is_empty()).map(|b| b.key.as_str()).collect();
    println!("今日 {} 个小时桶，有用量 {hours:?}", today.series.len());
    let skill = skills::overview(&app.env, &app.registry, &seats);
    let mcp = app.mcp.overview(&app.registry, &seats)?;
    let quota = quota::overview(&app.env, &app.registry, &seats, &app.usage);
    let health = health::check(&app.env, &app.registry, &seats, &app.mcp);
    app.sample_quotas();
    let mut histories = BTreeMap::new();
    let mut spending = BTreeMap::new();
    for seat in &seats {
        let key = format!("{}:{}", seat.agent, seat.id);
        let started = std::time::Instant::now();
        let h = app.quota_history(seat)?;
        println!("额度历史 {}：采样 {} 条，{} ms", key, app.usage.store.quota_samples(&seat.agent, &seat.id)?.len(), started.elapsed().as_millis());
        for g in &h.groups {
            println!("  [{}] 周 {} 个，5 小时 {} 个", g.group.as_deref().unwrap_or("通用"), g.weekly.len(), g.five_hour.len());
            for c in &g.weekly {
                let span = Span { agent: &seat.agent, seat: &seat.id, group: g.group.as_deref(), from: c.start, to: c.end };
                let a = span.attribution(&app.usage, &app.registry)?;
                let day = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|t| t.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string()).unwrap_or_default();
                println!(
                    "    {} ~ {} 已用 {:>5.1}% 消耗 ${:>7.2} 反推 {:>8} 比值 {:<18} 变化 {:<7} {} {:?}{}",
                    day(c.start), day(c.end), c.used, c.cost,
                    c.limit_usd.map_or("—".into(), |l| format!("${l:.0}")),
                    c.week_ratio.as_ref().map_or("—".into(), |r| format!("{:.3}（{:.1} 个）", r.ratio, r.windows)),
                    c.change.map_or("—".into(), |x| format!("{:+.0}%", x * 100.0)),
                    c.models.first().map_or("—", |m| m.model.as_str()), c.tags, if c.maybe_changed { " 可能调整" } else { "" }
                );
                if c.current {
                    for r in a.repos.iter().take(6) {
                        println!("      {:<28} {} 会话 ${:.2}（{} 个工作树）", r.repo, r.sessions, r.sum.cost, r.worktrees.len());
                    }
                    for s in a.sessions.iter().take(3) {
                        println!("      会话 {}/{} {} {} 次 平均上下文 {}K 命中 {:.0}% ${:.2}", s.repo, s.worktree, s.main_model, s.sum.requests, s.avg_context / 1000, s.hit_rate.unwrap_or_default() * 100.0, s.sum.cost);
                    }
                }
                spending.insert(format!("{}|{}|{}", key, g.group.as_deref().unwrap_or_default(), c.start), a);
            }
        }
        histories.insert(key, h);
    }
    if let Some(dir) = args.next() {
        std::fs::create_dir_all(&dir)?;
        for (name, range) in [("today", Range::Today), ("7d", Range::Week), ("30d", Range::Month), ("all", Range::All)] {
            let data = app.usage.dashboard(&Filter { agent: None, seat: None, range })?;
            std::fs::write(dir.join(format!("dashboard-{name}.json")), serde_json::to_vec(&data)?)?;
        }
        let save = |name: &str, data: Vec<u8>| std::fs::write(dir.join(name), data);
        save("heatmap.json", serde_json::to_vec(&heat)?)?;
        save("quota-history.json", serde_json::to_vec(&histories)?)?;
        save("quota-attribution.json", serde_json::to_vec(&spending)?)?;
        save("quota.json", serde_json::to_vec(&quota)?)?;
        save("skills.json", serde_json::to_vec(&skill)?)?;
        save("mcp.json", serde_json::to_vec(&mcp)?)?;
        save("health.json", serde_json::to_vec(&health)?)?;
        save("seats.json", serde_json::to_vec(&app.seats.overview(&app.registry))?)?;
        save("memory.json", serde_json::to_vec(&app.shared_memory().overview())?)?;
        save("instructions.json", serde_json::to_vec(&app.with_instructions(|i| i.list()))?)?;
        save("prices.json", serde_json::to_vec(&app.usage.prices())?)?;
    }
    println!("Skill {} 个，Magpie 中转 {} 条；MCP {} 个；体检问题 {} 条", skill.skills.len(), skill.magpie_links.len(), mcp.servers.len(), health.issues.len());
    for q in &quota {
        println!("额度 {}：{} {:?}", q.agent, q.report.source, q.report.windows.iter().map(|w| (&w.label, w.used_percent, w.resets_at)).collect::<Vec<_>>());
    }
    let memory = app.shared_memory().overview();
    let mut states: BTreeMap<String, usize> = BTreeMap::new();
    for e in &memory.entries {
        *states.entry(format!("{:?}", e.state)).or_default() += 1;
    }
    println!("记忆 {} 篇（{}）：{states:?}", memory.entries.len(), memory.dir);
    let texts: Vec<_> = index::FILES.iter().filter_map(|f| app.shared_memory().read(f).ok()).collect();
    let stuck: Vec<_> = memory.entries.iter().filter(|e| texts.iter().any(|t| !index::remove(&t.text, &e.file).leftover.is_empty())).map(|e| &e.file).collect();
    println!("  索引链接不能自动摘干净的 {} 篇：{stuck:?}", stuck.len());
    for f in app.with_instructions(|i| i.list()) {
        println!("指令文件 [{:?}] {}（{}，存在 {}）", f.scope, f.path, f.label, f.exists);
    }
    for i in &health.issues {
        println!("[{}] {} — {}", i.level, i.title, i.detail);
    }
    Ok(())
}
