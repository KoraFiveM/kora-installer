//! `kora panel status`: is this account's panel running, can I sign in, and does Tailscale reach it?
//! Every problem found comes with the one command that fixes it.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use kora_core::monitor::panel_service as svc;
use kora_web::launch::{panel_at, PanelAt, SystemPorts};
use kora_web::remote::{config, is_tailnet_ip, RemoteConfig, Role, SystemWhois, TsSelf, Whois};

/// What `kora panel status` found.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// The background panel is set up for this account.
    pub service: bool,
    /// Its port (saved), or that of a panel in a window.
    pub port: Option<u16>,
    /// Who answers on that port.
    pub at: Option<PanelAt>,
    /// "Port 47120 is used by the Kora Panel of another account (kora)", when that is so.
    pub other: Option<String>,
    /// Tailscale here (`None`: not installed or not answering).
    pub ts: Option<TsSelf>,
    /// The background panel is set up to listen on Tailscale.
    pub listen_tailscale: bool,
    /// Remote access and Tailscale sign-in in the settings.
    pub remote_on: bool,
    pub tailscale_on: bool,
    /// The accounts that may sign in with Tailscale.
    pub tailscale_users: Vec<(String, Role)>,
    /// Something accepts connections on a Tailscale address at the panel's port.
    pub tailnet_listening: bool,
}

/// The problems in `f`, each with what to run. Empty: all is well.
pub(crate) fn problems(f: &Facts) -> Vec<String> {
    let mut out = Vec::new();
    let Some(port) = f.port else {
        out.push("Kora Panel is not set up for this account. Fix:  kora panel --setup".into());
        return out;
    };
    match f.at {
        Some(PanelAt::Other) => out.push(format!(
            "{} Your own panel cannot start there, and sign-in links for it do not work. Fix (moves yours to a free port):  kora panel --setup",
            f.other.clone().unwrap_or_else(|| format!("Port {port} is used by another Kora Panel."))
        )),
        Some(PanelAt::Nothing) | None if f.service => out.push(format!(
            "The background panel is set up but is not answering on port {port}. Fix:  kora panel restart{}",
            if cfg!(target_os = "linux") { "   (details: systemctl --user status kora-panel)" } else { "" }
        )),
        Some(PanelAt::Nothing) | None => out.push("Kora Panel is not running. Fix:  kora panel --setup".into()),
        Some(PanelAt::Ours) | Some(PanelAt::Older) => {}
    }
    let wants_tailscale = f.listen_tailscale || f.tailscale_on;
    if !wants_tailscale {
        return out;
    }
    match &f.ts {
        None => out.push("Tailscale is not installed or not running here. Install it and run `sudo tailscale up`, then:  kora panel --tailscale".into()),
        Some(ts) if !ts.running || !ts.ips.iter().any(|i| is_tailnet_ip(*i)) => out.push("Tailscale is installed but not connected. Fix:  sudo tailscale up".into()),
        Some(ts) if ts.tun == Some(false) => {
            out.push("Tailscale runs in userspace networking mode (no network device), so the panel cannot listen on its address. Give it a TUN device, or use an SSH tunnel.".into())
        }
        Some(_) => {}
    }
    if !f.listen_tailscale {
        out.push("The background panel does not listen on Tailscale. Fix:  kora panel --tailscale".into());
    }
    if !f.remote_on || !f.tailscale_on {
        out.push("Tailscale sign-in is off in the panel's settings. Fix:  kora panel --tailscale".into());
    }
    if f.tailscale_users.is_empty() {
        out.push("No Tailscale account may sign in yet. Fix:  kora panel tailscale allow you@example.com --role admin".into());
    } else if !f.tailscale_users.iter().any(|(_, r)| *r == Role::Admin) {
        out.push("No Tailscale account has the admin role. Fix:  kora panel tailscale allow you@example.com --role admin".into());
    }
    let ts_ok = f.ts.as_ref().is_some_and(|t| t.running && t.tun != Some(false));
    if ts_ok && f.listen_tailscale && matches!(f.at, Some(PanelAt::Ours) | Some(PanelAt::Older)) && !f.tailnet_listening {
        out.push(format!("Nothing answers on this computer's Tailscale address at port {port}. The panel retries by itself every few seconds; if it stays like this, run:  kora panel restart"));
    }
    out
}

fn gather(home: &Path) -> Facts {
    let platform = kora_core::service::Platform::current();
    let service = svc::service_installed(platform);
    let (port, token) = match (svc::saved_port(home), svc::load_token(home)) {
        (Some(p), Some(t)) if service => (Some(p), t),
        _ => match svc::load_running(home) {
            Some(w) => (Some(w.port), w.token),
            None => (svc::saved_port(home).filter(|_| service), String::new()),
        },
    };
    let at = port.map(|p| panel_at(&SystemPorts, p, &token));
    let other = port.and_then(|p| crate::cmd::panel_running::other_panel_on(p, &token, &SystemPorts));
    let ts = SystemWhois.status();
    let cfg = RemoteConfig::load(&config::default_path()).unwrap_or_default();
    let tailnet_listening = match (&ts, port) {
        (Some(t), Some(p)) => t.ips.iter().filter(|i| is_tailnet_ip(**i)).any(|ip| std::net::TcpStream::connect_timeout(&SocketAddr::new(*ip, p), Duration::from_millis(800)).is_ok()),
        _ => false,
    };
    Facts {
        service,
        port,
        at,
        other,
        ts,
        listen_tailscale: svc::saved_tailscale(home),
        remote_on: cfg.enabled,
        tailscale_on: cfg.tailscale,
        tailscale_users: cfg.tailscale_users.iter().map(|(l, r)| (l.clone(), *r)).collect(),
        tailnet_listening,
    }
}

/// `kora panel status`. Exit code 0 when nothing is wrong, 1 otherwise.
pub(crate) fn status(home: &Path) -> i32 {
    let f = gather(home);
    let user = std::env::var("USER").unwrap_or_else(|_| "this account".into());
    println!("Kora Panel for {user}");
    match f.port {
        None => println!("  Panel:      not set up"),
        Some(p) => {
            let state = match f.at {
                Some(PanelAt::Ours) | Some(PanelAt::Older) => "running".to_string(),
                Some(PanelAt::Other) => "NOT running (another Kora Panel holds its port)".to_string(),
                _ => "not answering".to_string(),
            };
            println!("  Panel:      {state}, http://127.0.0.1:{p}/ ({})", if f.service { "background" } else { "in a window" });
            if matches!(f.at, Some(PanelAt::Ours) | Some(PanelAt::Older)) {
                println!("  Sign in:    kora panel --print-link");
            }
        }
    }
    match &f.ts {
        None => println!("  Tailscale:  not installed or not running"),
        Some(t) => {
            let addr = t.dns_name.clone().or_else(|| t.ips.iter().find(|i| i.is_ipv4()).map(|i| i.to_string())).unwrap_or_else(|| "no address".into());
            println!("  Tailscale:  {} ({addr})", if t.running { "connected" } else { "not connected" });
        }
    }
    if f.listen_tailscale || f.tailscale_on {
        println!("  Remote:     panel on Tailscale {}, sign-in {}", if f.listen_tailscale { "yes" } else { "no" }, if f.remote_on && f.tailscale_on { "on" } else { "off" });
        for (l, r) in &f.tailscale_users {
            println!("              {l} ({r})");
        }
        if let (Some(t), Some(p)) = (&f.ts, f.port) {
            // Only for our own panel: on a port another account's panel holds, the address is theirs.
            if f.tailnet_listening && matches!(f.at, Some(PanelAt::Ours) | Some(PanelAt::Older)) {
                if let Some(url) = t.url_with(crate::cmd::panel_tls::tailnet_scheme(home), p) {
                    println!("  Open from your Tailscale devices:  {url}");
                }
            }
        }
    } else if f.ts.as_ref().is_some_and(|t| t.running) {
        println!("  Remote:     off. Open the panel from your own devices with:  kora panel --tailscale");
    }
    let found = problems(&f);
    if found.is_empty() {
        println!();
        println!("No problems found.");
        return 0;
    }
    println!();
    println!("Problems:");
    for p in &found {
        println!("  - {p}");
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts() -> TsSelf {
        TsSelf { running: true, tun: Some(true), ips: vec!["100.64.0.2".parse().unwrap()], ..Default::default() }
    }

    fn healthy() -> Facts {
        Facts {
            service: true,
            port: Some(47120),
            at: Some(PanelAt::Ours),
            ts: Some(ts()),
            listen_tailscale: true,
            remote_on: true,
            tailscale_on: true,
            tailscale_users: vec![("me@x".into(), Role::Admin)],
            tailnet_listening: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_healthy_panel_has_no_problems_and_each_problem_says_what_to_run() {
        assert!(problems(&healthy()).is_empty());
        assert!(problems(&Facts { listen_tailscale: false, tailscale_on: false, ..healthy() }).is_empty(), "Tailscale not wanted: not checked");

        let p = problems(&Facts { at: Some(PanelAt::Other), other: Some("Port 47120 is used by the Kora Panel of another account on this computer (kora), not yours.".into()), ..healthy() });
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("(kora)") && p[0].contains("kora panel --setup"), "{p:?}");

        assert!(problems(&Facts { at: Some(PanelAt::Nothing), ..healthy() })[0].contains("kora panel restart"));
        assert!(problems(&Facts { port: None, ..Default::default() })[0].contains("kora panel --setup"));
        assert!(problems(&Facts { ts: None, ..healthy() }).iter().any(|p| p.contains("not installed or not running")));
        assert!(problems(&Facts { ts: Some(TsSelf { running: false, ..ts() }), ..healthy() }).iter().any(|p| p.contains("sudo tailscale up")));
        assert!(problems(&Facts { ts: Some(TsSelf { tun: Some(false), ..ts() }), ..healthy() }).iter().any(|p| p.contains("userspace")));
        assert!(problems(&Facts { listen_tailscale: false, ..healthy() }).iter().any(|p| p.contains("does not listen on Tailscale")));
        assert!(problems(&Facts { remote_on: false, ..healthy() }).iter().any(|p| p.contains("sign-in is off")));
        assert!(problems(&Facts { tailscale_users: vec![], ..healthy() }).iter().any(|p| p.contains("tailscale allow")));
        assert!(problems(&Facts { tailscale_users: vec![("a@x".into(), Role::Viewer)], ..healthy() }).iter().any(|p| p.contains("admin role")));
        assert!(problems(&Facts { tailnet_listening: false, ..healthy() }).iter().any(|p| p.contains("Tailscale address")));
    }
}
