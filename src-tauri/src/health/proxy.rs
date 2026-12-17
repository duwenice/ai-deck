//! 本地代理检查：配置里写的本机端口有没有程序在听。只连本机回环地址，别的地址一律不碰。
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

use crate::core::registry::AgentRegistry;
use crate::core::{AgentAdapter, HealthIssue, Seat};
use crate::infra::env::Env;
use crate::infra::mask;

const TIMEOUT: Duration = Duration::from_millis(300);

/// 本机回环地址上的一个端口。只能由 `parse` 造出来，所以拿到它就可以放心去连
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct LocalPort {
    hosts: Vec<IpAddr>,
    port: u16,
}

impl LocalPort {
    /// 不是回环地址的返回空。主机名只认 `localhost`，不做域名解析
    fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
        let authority = rest.split(['/', '?', '#']).next()?;
        let address = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        let (host, port) = match address.strip_prefix('[') {
            Some(v6) => {
                let (host, rest) = v6.split_once(']')?;
                (host, rest.strip_prefix(':'))
            }
            None => address.split_once(':').map_or((address, None), |(h, p)| (h, Some(p))),
        };
        let hosts = match host.to_ascii_lowercase().as_str() {
            "localhost" => vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()],
            "127.0.0.1" => vec![Ipv4Addr::LOCALHOST.into()],
            "::1" => vec![Ipv6Addr::LOCALHOST.into()],
            _ => return None,
        };
        let default = match scheme {
            "https" => 443,
            s if s.starts_with("socks") => 1080,
            _ => 80,
        };
        Some(Self { hosts, port: port.map_or(Some(default), |p| p.parse().ok())? })
    }

    fn is_listening(&self) -> bool {
        self.hosts.iter().any(|ip| TcpStream::connect_timeout(&SocketAddr::new(*ip, self.port), TIMEOUT).is_ok())
    }
}

pub fn check(env: &Env, registry: &AgentRegistry, seats: &[Seat]) -> Vec<HealthIssue> {
    registry.iter().flat_map(|agent| check_agent(env, agent, seats)).collect()
}

fn check_agent(env: &Env, agent: &dyn AgentAdapter, seats: &[Seat]) -> Vec<HealthIssue> {
    let info = agent.info();
    let seats: Vec<_> = seats.iter().filter(|s| s.agent == info.id && s.home.is_dir()).collect();
    let configured: Vec<(&Seat, BTreeMap<String, String>)> = seats.iter().map(|s| (*s, agent.proxies(env, s).into_iter().collect())).collect();
    let mut out = vec![];
    for (seat, proxies) in &configured {
        let addresses: BTreeSet<&String> = proxies.values().collect();
        for url in addresses {
            if LocalPort::parse(url).is_some_and(|p| !p.is_listening()) {
                out.push(HealthIssue {
                    level: "warn",
                    title: format!("{} 的本地代理没有在运行", seat.label(info.name)),
                    detail: format!("设置里走 {}，但这个端口没有程序在监听，会话会连不上网。请打开代理软件，或改掉这项设置", mask::text(url)),
                    fix: None,
                });
            }
        }
    }
    let distinct: BTreeSet<_> = configured.iter().map(|(_, proxies)| proxies).collect();
    if distinct.len() > 1 {
        let lines = configured.iter().map(|(seat, proxies)| {
            let urls: BTreeSet<_> = proxies.values().map(|u| mask::text(u)).collect();
            let shown = if urls.is_empty() { "不走代理".into() } else { urls.into_iter().collect::<Vec<_>>().join(" / ") };
            format!("{}：{shown}", seat.name)
        });
        out.push(HealthIssue {
            level: "warn",
            title: format!("{} 各账号的代理设置不一致", info.name),
            detail: format!("{}。如果不是有意的，建议改成一样", lines.collect::<Vec<_>>().join("；")),
            fix: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn 只认本机回环地址_外部地址不会被连() {
        let port = |url: &str| LocalPort::parse(url).map(|p| p.port);
        assert_eq!(port("http://127.0.0.1:7890"), Some(7890));
        assert_eq!(port("http://user:p@ss@localhost:7890/x"), Some(7890));
        assert_eq!(port("socks5://[::1]:1081"), Some(1081));
        assert_eq!((port("127.0.0.1:8080"), port("socks5://localhost")), (Some(8080), Some(1080)));
        for outside in [
            "http://10.0.0.1:7890", "http://proxy.example.com:80", "http://127.0.0.1.evil.com:80", "http://localhost@1.2.3.4:80",
            "http://127.0.0.2:80", "http://0.0.0.0:80", "http://[fe80::1]:80", "http://127.0.0.1:notaport", "",
        ] {
            assert_eq!(port(outside), None, "{outside}");
        }
    }

    fn fixture(proxies: &[(&str, Option<String>)]) -> (tempfile::TempDir, Vec<HealthIssue>) {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let seats: Vec<_> = proxies
            .iter()
            .map(|(name, url)| {
                let home = d.path().join(name);
                std::fs::create_dir_all(&home).unwrap();
                let vars = url.as_ref().map_or(serde_json::json!({}), |u| serde_json::json!({ "HTTPS_PROXY": u, "http_proxy": u }));
                std::fs::write(home.join("settings.json"), serde_json::json!({ "env": vars }).to_string()).unwrap();
                Seat { agent: "claude".into(), id: (*name).into(), name: (*name).into(), home, builtin: false }
            })
            .collect();
        let issues = check(&env, &AgentRegistry::builtin(), &seats);
        (d, issues)
    }

    #[test]
    fn 端口在听就没事_停了才提醒一次() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        assert!(fixture(&[("a", Some(url.clone()))]).1.is_empty());
        drop(listener);
        let issues = fixture(&[("a", Some(url))]).1;
        assert_eq!(issues.len(), 1, "大小写两个变量指向同一个端口，只报一次");
        assert!(issues[0].title.contains("没有在运行"));
    }

    #[test]
    fn 外部代理不探测_各账号不一致才提醒() {
        let outside = Some("http://192.0.2.1:7890".to_string());
        let started = std::time::Instant::now();
        assert!(fixture(&[("a", outside.clone()), ("b", outside.clone())]).1.is_empty());
        assert!(started.elapsed() < TIMEOUT, "没有发起连接");
        let issues = fixture(&[("a", outside), ("b", None)]).1;
        assert_eq!(issues.len(), 1);
        assert!(issues[0].title.contains("不一致") && issues[0].detail.contains("b：不走代理"));
    }
}
