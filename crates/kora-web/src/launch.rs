//! Starting Kora Panel for a person: is there a screen to open a browser on, how to open it, which
//! port to use, and what to print. Everything that touches the machine (environment, ports, the
//! opener program) goes through a small seam so the decisions are tested without a desktop.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::DEFAULT_PORT;

/// Ports tried, in order, when the default one is taken by something else.
pub const FALLBACK_PORTS: std::ops::RangeInclusive<u16> = 47121..=47140;

/// How long to wait for the browser opener before assuming it is the browser itself (still running).
pub const OPENER_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

/// Reads an environment variable; empty counts as unset.
pub type EnvFn<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn real_env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

/// No screen to open a browser on: an SSH session, or Linux without a graphical display.
pub fn headless_with(os: Os, env: EnvFn<'_>) -> bool {
    if env("SSH_CONNECTION").is_some() {
        return true;
    }
    os == Os::Linux && env("DISPLAY").is_none() && env("WAYLAND_DISPLAY").is_none()
}

/// [`headless_with`] for this machine.
pub fn is_headless() -> bool {
    headless_with(Os::current(), &real_env)
}

/// A program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenerCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// Which program opens `url` in a browser. On Linux under `sudo` (we are root and `SUDO_USER` is a
/// real person) the browser belongs to that person's desktop, so the opener runs as them with their
/// display settings.
pub fn opener_command(os: Os, url: &str, env: EnvFn<'_>, as_root: bool) -> OpenerCommand {
    let cmd = |p: &str, a: Vec<String>| OpenerCommand { program: p.into(), args: a };
    match os {
        Os::Windows => cmd("rundll32", vec!["url.dll,FileProtocolHandler".into(), url.into()]),
        Os::MacOs => cmd("open", vec![url.into()]),
        Os::Linux => match env("SUDO_USER").filter(|u| as_root && u != "root") {
            Some(user) => {
                let mut args = vec!["-u".into(), user, "--".into(), "env".into()];
                let uid = env("SUDO_UID").filter(|u| u.bytes().all(|b| b.is_ascii_digit()));
                for key in ["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
                    let value = env(key).or_else(|| match (key, &uid) {
                        ("XDG_RUNTIME_DIR", Some(u)) => Some(format!("/run/user/{u}")),
                        ("DBUS_SESSION_BUS_ADDRESS", Some(u)) => Some(format!("unix:path=/run/user/{u}/bus")),
                        _ => None,
                    });
                    if let Some(v) = value {
                        args.push(format!("{key}={v}"));
                    }
                }
                args.push("xdg-open".into());
                args.push(url.into());
                cmd("runuser", args)
            }
            None => cmd("xdg-open", vec![url.into()]),
        },
    }
}

/// What became of the opener after waiting for it.
#[derive(Debug, PartialEq, Eq)]
pub enum OpenerExit {
    /// Exited with this code (`None`: killed by a signal).
    Exited(Option<i32>),
    /// Still running after the wait: it is the browser itself, which is fine.
    StillRunning,
}

/// Did opening the browser work? A non-zero exit is a real failure (e.g. `xdg-open` found no browser).
pub fn opener_result(r: std::io::Result<OpenerExit>, program: &str) -> Result<(), String> {
    match r {
        Err(e) => Err(format!("could not run {program}: {e}")),
        Ok(OpenerExit::StillRunning) | Ok(OpenerExit::Exited(Some(0))) => Ok(()),
        Ok(OpenerExit::Exited(Some(c))) => Err(format!("{program} failed (exit code {c})")),
        Ok(OpenerExit::Exited(None)) => Err(format!("{program} was stopped")),
    }
}

/// Run `cmd` with no input or output and wait up to `wait` for it to finish.
pub fn run_and_wait(cmd: &OpenerCommand, wait: Duration) -> std::io::Result<OpenerExit> {
    let mut child = Command::new(&cmd.program).args(&cmd.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(OpenerExit::Exited(status.code()));
        }
        if start.elapsed() >= wait {
            // Leave it running: it is most likely the browser window.
            return Ok(OpenerExit::StillRunning);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Open `url` in a browser on this machine and say whether it really worked.
pub fn open_browser(url: &str) -> Result<(), String> {
    let os = Os::current();
    let as_root = os == Os::Linux && current_uid() == Some(0);
    let cmd = opener_command(os, url, &real_env, as_root);
    opener_result(run_and_wait(&cmd, OPENER_WAIT), &cmd.program)
}

/// The effective user id on Linux (`None` elsewhere or when unknown).
pub fn current_uid() -> Option<u32> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("Uid:"))?;
    // Uid: real effective saved fs
    line.split_whitespace().nth(2)?.parse().ok()
}

/// The command to run on your own computer to reach a panel on a server with no screen. The server
/// address comes from `SSH_CONNECTION` when we are in an SSH session.
pub fn ssh_hint(port: u16, env: EnvFn<'_>) -> String {
    let user = env("SUDO_USER").filter(|u| u != "root").or_else(|| env("USER")).or_else(|| env("LOGNAME")).unwrap_or_else(|| "you".into());
    let host = env("SSH_CONNECTION").and_then(|c| c.split_whitespace().nth(2).map(str::to_string)).unwrap_or_else(|| "your-server".into());
    format!("ssh -L {port}:127.0.0.1:{port} {user}@{host}")
}

/// The sign-in link of a panel on this computer.
pub fn sign_in_link(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/#token={token}")
}

/// `link` (`http://host:port/#code=...`) opening on `page` (`/install`) instead of the start page.
/// Anything that is not a plain absolute page path leaves the link as it is.
pub fn with_landing(link: &str, page: &str) -> String {
    let plain = page.starts_with('/') && !page.starts_with("//") && page.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_'));
    match link.split_once("/#") {
        Some((base, rest)) if plain && page != "/" => format!("{base}{page}#{rest}"),
        _ => link.to_string(),
    }
}

/// A sign-in link with a one-time code (works once, for a few minutes), so the long-lived token
/// never sits in a browser's history.
pub fn code_link(port: u16, code: &str) -> String {
    format!("http://127.0.0.1:{port}/#code={code}")
}

/// Ask the panel on 127.0.0.1:`port` for a one-time sign-in code, proving who we are with its token
/// (`POST /api/v1/session/link`). `Err` when it does not answer, or is a version without codes.
pub fn request_link_code(port: u16, token: &str) -> Result<String, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    let body = "{}";
    let req = format!(
        "POST /api/v1/session/link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Kora: 1\r\n\
Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let _ = s.take(64 * 1024).read_to_end(&mut buf);
    parse_link_code(&String::from_utf8_lossy(&buf))
}

/// The code from the raw answer to `POST /api/v1/session/link`.
pub fn parse_link_code(response: &str) -> Result<String, String> {
    let (head, body) = response.split_once("\r\n\r\n").ok_or("no answer")?;
    let status = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
    if status != "200" && status != "201" {
        return Err(format!("the panel answered {status}"));
    }
    let v: serde_json::Value = serde_json::from_str(body.trim()).map_err(|_| "not JSON".to_string())?;
    let code = v["code"].as_str().unwrap_or("");
    // Only a plain code goes into a link.
    if code.len() >= 16 && code.len() <= 128 && code.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Ok(code.to_string())
    } else {
        Err("no code in the answer".into())
    }
}

/// The best link to sign in to the panel on `port` (started with `token`): a one-time code.
///
/// A panel of this version (or none yet: it is starting, and runs this same program) accepts codes
/// signed with the token, so the code is made here and nothing can fail on the way. An older panel
/// (still running right after `kora self-update`) is asked for a code; if it gives none, the token link.
pub fn fresh_link(port: u16, token: &str) -> String {
    fresh_link_with(port, token, &SystemPorts)
}

/// [`fresh_link`] with the port checks given.
pub fn fresh_link_with(port: u16, token: &str, ports: &dyn PortCheck) -> String {
    match ports.kora_instance(port) {
        // A panel of this version (it says who it is), or none yet: it takes codes signed with the token.
        Some(Some(_)) | None => code_link(port, &crate::security::mint_link_code(token, unix_now())),
        // An older panel (still running right after `kora self-update`) only knows the codes it made itself.
        Some(None) => match request_link_code(port, token) {
            Ok(code) => code_link(port, &code),
            Err(_) => sign_in_link(port, token),
        },
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whose Kora Panel answers on a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAt {
    /// Nothing that looks like a Kora Panel.
    Nothing,
    /// The panel started with our token.
    Ours,
    /// A Kora Panel started with another token: another account's, or ours from before `--new-token`.
    Other,
    /// A Kora Panel too old to say which it is (treated as ours, as before).
    Older,
}

/// Whose Kora Panel answers on 127.0.0.1:`port`, for a panel started with `token`.
pub fn panel_at(ports: &dyn PortCheck, port: u16, token: &str) -> PanelAt {
    match ports.kora_instance(port) {
        None => PanelAt::Nothing,
        // Too old to say who it is: ask whether it takes our token (a refused token on this computer is
        // not counted as a failed sign-in, and nothing is made).
        Some(None) => match ports.accepts_token(port, token) {
            Some(true) => PanelAt::Ours,
            Some(false) => PanelAt::Other,
            None => PanelAt::Older,
        },
        Some(Some(id)) if crate::security::ct_eq(&id, &crate::security::instance_id(token)) => PanelAt::Ours,
        Some(Some(_)) => PanelAt::Other,
    }
}

/// Is the Kora Panel on `port` ours (or too old to tell)?
pub fn is_our_panel(ports: &dyn PortCheck, port: u16, token: &str) -> bool {
    matches!(panel_at(ports, port, token), PanelAt::Ours | PanelAt::Older)
}

/// Wait until OUR panel (started with `token`) answers on `port`, checking every `every`, for at most
/// `timeout`. Another account's panel on the same port does not count.
pub fn wait_for_our_panel(port: u16, token: &str, timeout: Duration, every: Duration, ports: &dyn PortCheck) -> bool {
    let start = Instant::now();
    loop {
        if is_our_panel(ports, port, token) {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(every);
    }
}

/// The account that listens on 127.0.0.1:`port` (Linux, from `/proc/net/tcp`), for messages such as
/// "port 47120 is used by the Kora Panel of the account kora". `None` elsewhere or when unknown.
pub fn port_owner(port: u16) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let uid = ["/proc/net/tcp", "/proc/net/tcp6"].iter().find_map(|f| listen_uid(&std::fs::read_to_string(f).ok()?, port))?;
    user_name(&std::fs::read_to_string("/etc/passwd").ok()?, uid).or_else(|| Some(format!("uid {uid}")))
}

/// The uid of the socket listening on `port` in a `/proc/net/tcp` table.
pub fn listen_uid(table: &str, port: u16) -> Option<u32> {
    let want = format!(":{port:04X}");
    table.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        // sl local_address rem_address st tx_queue:rx_queue tr:tm->when retrnsmt uid ...
        (f.len() > 7 && f[1].ends_with(&want) && f[3] == "0A").then(|| f[7].parse().ok()).flatten()
    })
}

/// The name of `uid` in an `/etc/passwd` text.
pub fn user_name(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 2 && f[2].parse::<u32>().ok() == Some(uid)).then(|| f[0].to_string())
    })
}

/// What to print once the panel is up. `opened` is the browser result (`None`: not tried).
pub fn ready_message(link: &str, port: u16, headless: bool, opened: Option<&Result<(), String>>, env: EnvFn<'_>) -> Vec<String> {
    let mut out = Vec::new();
    match opened {
        Some(Ok(())) => out.push("Kora Panel is open in your browser.".to_string()),
        Some(Err(e)) => out.push(format!("Could not open a browser ({e}). Open the link below yourself.")),
        None => {}
    }
    out.push(String::new());
    out.push("  Sign in to Kora Panel with this link:".into());
    out.push(format!("  {link}"));
    out.push(String::new());
    if headless {
        out.push("This computer has no screen. On your own computer, run this first and keep it open:".into());
        out.push(format!("  {}", ssh_hint(port, env)));
        out.push("then open the link above in your browser there.".into());
    }
    if link.contains("#code=") {
        out.push("The link works once, within 30 minutes. Get a new one with `kora panel --print-link`.".into());
    } else {
        out.push("The link contains your sign-in token: keep it private. Show it again with `kora panel --print-link`.".into());
    }
    out
}

/// Port checks, so the choice of port is tested without real sockets.
pub trait PortCheck {
    /// Nothing listens on 127.0.0.1:`port` and we may listen there.
    fn is_free(&self, port: u16) -> bool;
    /// A Kora Panel answers on 127.0.0.1:`port`.
    fn is_kora_panel(&self, port: u16) -> bool;
    /// The Kora Panel on `port` and which one it is ([`crate::security::instance_id`]): `None` when no
    /// Kora Panel answers, `Some(None)` for one too old to say. Fakes that do not care: every panel is ours.
    fn kora_instance(&self, port: u16) -> Option<Option<String>> {
        self.is_kora_panel(port).then_some(None)
    }
    /// Does the Kora Panel on `port` take `token` (`None`: cannot tell)? Only asked of panels too old
    /// to send their instance.
    fn accepts_token(&self, _port: u16, _token: &str) -> Option<bool> {
        None
    }
}

pub struct SystemPorts;

impl PortCheck for SystemPorts {
    fn is_free(&self, port: u16) -> bool {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        // Windows lets two programs share a port in some cases, so "someone answers" also means taken.
        TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err() && TcpListener::bind(addr).is_ok()
    }
    fn is_kora_panel(&self, port: u16) -> bool {
        probe_meta(port).is_some_and(|r| looks_like_kora_meta(&r))
    }
    fn kora_instance(&self, port: u16) -> Option<Option<String>> {
        let r = probe_meta(port)?;
        looks_like_kora_meta(&r).then(|| instance_of(&r))
    }
    fn accepts_token(&self, port: u16, token: &str) -> Option<bool> {
        if token.is_empty() {
            return None;
        }
        let r = probe_meta_as(port, Some(token))?;
        meta_identity(&r)
    }
}

/// From a raw `GET /api/v1/meta` answer: did it see us signed in (`identity` set)? `None` when it is
/// not a Kora Panel's answer.
pub fn meta_identity(response: &str) -> Option<bool> {
    if !looks_like_kora_meta(response) {
        return None;
    }
    let (_, body) = response.split_once("\r\n\r\n")?;
    let v: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    Some(v["identity"].is_object())
}

/// The instance header of a raw `GET /api/v1/meta` response, if it has one.
pub fn instance_of(response: &str) -> Option<String> {
    let (head, _) = response.split_once("\r\n\r\n")?;
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        let v = v.trim();
        (k.trim().eq_ignore_ascii_case(crate::security::INSTANCE_HEADER) && !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_ascii_lowercase())
    })
}

fn probe_meta(port: u16) -> Option<String> {
    probe_meta_as(port, None)
}

fn probe_meta_as(port: u16, token: Option<&str>) -> Option<String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
    let req = format!("GET /api/v1/meta HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\n{auth}Connection: close\r\n\r\n");
    s.write_all(req.as_bytes()).ok()?;
    let mut buf = Vec::new();
    let _ = s.take(64 * 1024).read_to_end(&mut buf);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Is `response` (a raw HTTP response to `GET /api/v1/meta`) from a Kora Panel?
pub fn looks_like_kora_meta(response: &str) -> bool {
    let Some((head, body)) = response.split_once("\r\n\r\n") else {
        return false;
    };
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return false;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body.trim()) else {
        return false;
    };
    v["api"].as_u64() == Some(1) && v["ops"].is_array() && v["version"].is_string()
}

/// The ports to try: the wanted one, then (unless it was asked for explicitly) the default and the
/// fallback range.
pub fn candidate_ports(preferred: u16, explicit: bool) -> Vec<u16> {
    let mut v = vec![preferred];
    if !explicit {
        for p in std::iter::once(DEFAULT_PORT).chain(FALLBACK_PORTS) {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

/// The first free port of [`candidate_ports`], or `None` when all are taken.
pub fn pick_port(preferred: u16, explicit: bool, ports: &dyn PortCheck) -> Option<u16> {
    candidate_ports(preferred, explicit).into_iter().find(|p| ports.is_free(*p))
}

/// Wait until a Kora Panel answers on `port`, checking every `every`, for at most `timeout`.
pub fn wait_for_panel(port: u16, timeout: Duration, every: Duration, ports: &dyn PortCheck) -> bool {
    let start = Instant::now();
    loop {
        if ports.is_kora_panel(port) {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(every);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_link_can_open_on_another_page() {
        let l = "http://127.0.0.1:47120/#code=abc123";
        assert_eq!(super::with_landing(l, "/install"), "http://127.0.0.1:47120/install#code=abc123");
        assert_eq!(super::with_landing(l, "/"), l, "the start page is the default");
        assert_eq!(super::with_landing("http://127.0.0.1:47120/#token=t", "/install"), "http://127.0.0.1:47120/install#token=t");
        for bad in ["install", "//evil.example", "/a b", "/x?y=1", "/../x"] {
            assert_eq!(super::with_landing(l, bad), l, "{bad}");
        }
        assert_eq!(super::with_landing("http://127.0.0.1:47120/", "/install"), "http://127.0.0.1:47120/", "no sign-in part: unchanged");
    }

    use super::*;
    use std::collections::HashMap;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| m.get(k).cloned().filter(|v| !v.is_empty())
    }

    #[test]
    fn headless_means_ssh_or_linux_without_a_display() {
        assert!(headless_with(Os::Linux, &env_of(&[])));
        assert!(!headless_with(Os::Linux, &env_of(&[("DISPLAY", ":0")])));
        assert!(!headless_with(Os::Linux, &env_of(&[("WAYLAND_DISPLAY", "wayland-0")])));
        assert!(headless_with(Os::Linux, &env_of(&[("DISPLAY", "localhost:10"), ("SSH_CONNECTION", "1 2 3 4")])));
        assert!(!headless_with(Os::Windows, &env_of(&[])));
        assert!(!headless_with(Os::MacOs, &env_of(&[])));
        assert!(headless_with(Os::Windows, &env_of(&[("SSH_CONNECTION", "1 2 3 4")])));
        assert!(headless_with(Os::Linux, &env_of(&[("DISPLAY", "")])), "empty is unset");
    }

    #[test]
    fn the_opener_fits_each_system() {
        let url = "http://127.0.0.1:47120/#token=abc";
        let none = env_of(&[]);
        let c = opener_command(Os::Windows, url, &none, false);
        assert_eq!(c.program, "rundll32");
        assert_eq!(c.args, vec!["url.dll,FileProtocolHandler", url]);
        let c = opener_command(Os::MacOs, url, &none, false);
        assert_eq!((c.program.as_str(), c.args), ("open", vec![url.to_string()]));
        let c = opener_command(Os::Linux, url, &none, false);
        assert_eq!((c.program.as_str(), c.args), ("xdg-open", vec![url.to_string()]));
        // Root without sudo (signed in as root on a desktop): plain xdg-open.
        let c = opener_command(Os::Linux, url, &none, true);
        assert_eq!(c.program, "xdg-open");
        // SUDO_USER left over but we are not root: plain xdg-open.
        let c = opener_command(Os::Linux, url, &env_of(&[("SUDO_USER", "sam")]), false);
        assert_eq!(c.program, "xdg-open");
        // `sudo` from root itself: plain xdg-open.
        let c = opener_command(Os::Linux, url, &env_of(&[("SUDO_USER", "root")]), true);
        assert_eq!(c.program, "xdg-open");
    }

    #[test]
    fn under_sudo_the_browser_opens_as_the_person_with_their_desktop() {
        let url = "http://127.0.0.1:47120/";
        let env = env_of(&[("SUDO_USER", "sam"), ("SUDO_UID", "1000"), ("DISPLAY", ":0")]);
        let c = opener_command(Os::Linux, url, &env, true);
        assert_eq!(c.program, "runuser");
        assert_eq!(c.args, vec!["-u", "sam", "--", "env", "DISPLAY=:0", "XDG_RUNTIME_DIR=/run/user/1000", "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus", "xdg-open", url]);
        // Values that sudo kept are passed on as they are; a strange SUDO_UID is ignored.
        let env = env_of(&[("SUDO_USER", "sam"), ("SUDO_UID", "1000; rm"), ("WAYLAND_DISPLAY", "wayland-0"), ("XDG_RUNTIME_DIR", "/run/user/1000")]);
        let c = opener_command(Os::Linux, url, &env, true);
        assert_eq!(c.args[4..], ["WAYLAND_DISPLAY=wayland-0", "XDG_RUNTIME_DIR=/run/user/1000", "xdg-open", url]);
    }

    #[test]
    fn a_failing_opener_is_reported() {
        assert!(opener_result(Ok(OpenerExit::Exited(Some(0))), "xdg-open").is_ok());
        assert!(opener_result(Ok(OpenerExit::StillRunning), "xdg-open").is_ok(), "the browser itself");
        let e = opener_result(Ok(OpenerExit::Exited(Some(3))), "xdg-open").unwrap_err();
        assert!(e.contains("xdg-open") && e.contains('3'), "{e}");
        assert!(opener_result(Ok(OpenerExit::Exited(None)), "open").is_err());
        let e = opener_result(Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no such file")), "xdg-open").unwrap_err();
        assert!(e.contains("could not run xdg-open"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn the_exit_status_is_waited_for() {
        let sh = |script: &str| OpenerCommand { program: "sh".into(), args: vec!["-c".into(), script.into()] };
        let wait = Duration::from_secs(5);
        assert_eq!(run_and_wait(&sh("exit 0"), wait).unwrap(), OpenerExit::Exited(Some(0)));
        assert_eq!(run_and_wait(&sh("exit 4"), wait).unwrap(), OpenerExit::Exited(Some(4)));
        assert_eq!(run_and_wait(&sh("sleep 2"), Duration::from_millis(100)).unwrap(), OpenerExit::StillRunning);
        let missing = OpenerCommand { program: "/nonexistent/kora-opener".into(), args: vec![] };
        assert!(run_and_wait(&missing, wait).is_err());
    }

    #[test]
    fn the_tunnel_hint_names_this_server_when_it_can() {
        let env = env_of(&[("SSH_CONNECTION", "203.0.113.9 51000 198.51.100.7 22"), ("USER", "sam")]);
        assert_eq!(ssh_hint(47121, &env), "ssh -L 47121:127.0.0.1:47121 sam@198.51.100.7");
        // Under sudo the person who signed in is SUDO_USER, not root.
        let env = env_of(&[("SUDO_USER", "sam"), ("USER", "root")]);
        assert_eq!(ssh_hint(47120, &env), "ssh -L 47120:127.0.0.1:47120 sam@your-server");
        assert_eq!(ssh_hint(1, &env_of(&[("LOGNAME", "kim")])), "ssh -L 1:127.0.0.1:1 kim@your-server");
        assert_eq!(ssh_hint(1, &env_of(&[])), "ssh -L 1:127.0.0.1:1 you@your-server");
    }

    #[test]
    fn the_ready_message_always_shows_the_link() {
        let link = sign_in_link(47120, "ab12");
        assert_eq!(link, "http://127.0.0.1:47120/#token=ab12");
        let env = env_of(&[("SSH_CONNECTION", "a b 10.0.0.5 22"), ("USER", "sam")]);
        let text = ready_message(&link, 47120, true, None, &env).join("\n");
        assert!(text.contains(&link), "{text}");
        assert!(text.contains("ssh -L 47120:127.0.0.1:47120 sam@10.0.0.5"), "{text}");
        let once = ready_message(&code_link(47120, "c0de"), 47120, true, None, &env).join("\n");
        assert!(once.contains("works once") && !once.contains("contains your sign-in token"), "{once}");
        let text = ready_message(&link, 47120, false, Some(&Ok(())), &env).join("\n");
        assert!(text.contains("open in your browser") && text.contains(&link) && !text.contains("ssh -L"), "{text}");
        let failed = Err("xdg-open failed (exit code 3)".to_string());
        let text = ready_message(&link, 47120, false, Some(&failed), &env).join("\n");
        assert!(text.contains("Could not open a browser") && text.contains(&link), "{text}");
    }

    #[test]
    fn link_codes_are_read_strictly() {
        let ok = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"code\":\"0123456789abcdef0123456789abcdef\",\"expires_in\":600}";
        assert_eq!(parse_link_code(ok).unwrap(), "0123456789abcdef0123456789abcdef");
        assert!(parse_link_code("HTTP/1.1 404 Not Found\r\n\r\n{\"error\":\"x\"}").is_err(), "an older panel");
        assert!(parse_link_code("HTTP/1.1 200 OK\r\n\r\n{\"code\":\"abc&x=<script>\"}").is_err(), "only a plain code goes in a link");
        assert!(parse_link_code("HTTP/1.1 200 OK\r\n\r\n{\"code\":\"short\"}").is_err());
        assert!(parse_link_code("").is_err());
        assert_eq!(code_link(47120, "abcd"), "http://127.0.0.1:47120/#code=abcd");
    }

    #[test]
    fn an_older_panel_is_asked_for_a_code_and_falls_back_to_the_token() {
        use std::net::TcpListener;
        struct Older;
        impl PortCheck for Older {
            fn is_free(&self, _: u16) -> bool {
                false
            }
            fn is_kora_panel(&self, _: u16) -> bool {
                true
            }
        }
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = c.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"code\":\"feedfacefeedfacefeedfacefeedface\"}").unwrap();
            req
        });
        assert_eq!(fresh_link_with(port, "tok", &Older), format!("http://127.0.0.1:{port}/#code=feedfacefeedfacefeedfacefeedface"));
        let req = server.join().unwrap();
        assert!(req.starts_with("POST /api/v1/session/link ") && req.contains("Authorization: Bearer tok"), "{req}");
        // An older panel that does not answer: the token link, so the person is never left without a way in.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(fresh_link_with(free, "tok", &Older), format!("http://127.0.0.1:{free}/#token=tok"));
    }

    #[test]
    fn our_own_panel_gets_a_code_made_here_without_asking_it() {
        struct One(Option<Option<String>>);
        impl PortCheck for One {
            fn is_free(&self, _: u16) -> bool {
                false
            }
            fn is_kora_panel(&self, _: u16) -> bool {
                self.0.is_some()
            }
            fn kora_instance(&self, _: u16) -> Option<Option<String>> {
                self.0.clone()
            }
        }
        let ours = One(Some(Some(crate::security::instance_id("tok"))));
        assert_eq!(panel_at(&ours, 1, "tok"), PanelAt::Ours);
        assert_eq!(panel_at(&One(Some(Some(crate::security::instance_id("other")))), 1, "tok"), PanelAt::Other);
        assert_eq!(panel_at(&One(Some(None)), 1, "tok"), PanelAt::Older);
        struct OldPanel(Option<bool>);
        impl PortCheck for OldPanel {
            fn is_free(&self, _: u16) -> bool {
                false
            }
            fn is_kora_panel(&self, _: u16) -> bool {
                true
            }
            fn accepts_token(&self, _: u16, _: &str) -> Option<bool> {
                self.0
            }
        }
        assert_eq!(panel_at(&OldPanel(Some(true)), 1, "tok"), PanelAt::Ours, "an older panel that takes our token");
        // ...is still asked for its own kind of code: it cannot check a signed one. (Nothing answers on this
        // port, so the request fails and the token link is the way in.)
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(fresh_link_with(free, "tok", &OldPanel(Some(true))), format!("http://127.0.0.1:{free}/#token=tok"));
        assert_eq!(panel_at(&OldPanel(Some(false)), 1, "tok"), PanelAt::Other, "an older panel of another account");
        let meta = |identity: &str| format!("HTTP/1.1 200 OK\r\n\r\n{{\"api\":1,\"ops\":[],\"version\":\"0.8.4\",\"identity\":{identity}}}");
        assert_eq!(meta_identity(&meta("{\"name\":\"local\"}")), Some(true));
        assert_eq!(meta_identity(&meta("null")), Some(false));
        assert_eq!(meta_identity("HTTP/1.1 200 OK\r\n\r\n{}"), None);
        assert_eq!(panel_at(&One(None), 1, "tok"), PanelAt::Nothing);
        assert!(!is_our_panel(&One(Some(Some(crate::security::instance_id("other")))), 1, "tok"), "another account's panel is not ours");
        for p in [ours, One(None)] {
            let link = fresh_link_with(47120, "tok", &p);
            let code = link.strip_prefix("http://127.0.0.1:47120/#code=").unwrap();
            assert!(crate::security::LinkCodes::new("tok").consume(code), "{link}");
        }
    }

    #[test]
    fn the_instance_header_and_the_port_owner_are_read_strictly() {
        let r = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nX-Kora-Instance: 0123ABCDef456789\r\n\r\n{}";
        assert_eq!(instance_of(r).as_deref(), Some("0123abcdef456789"));
        assert_eq!(instance_of("HTTP/1.1 200 OK\r\nx-kora-instance: <script>\r\n\r\n{}"), None);
        assert_eq!(instance_of("HTTP/1.1 200 OK\r\n\r\n{}"), None);
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:B810 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1004        0 1 1 0000000000000000 100 0 0 10 0\n\
   1: 0100007F:B811 0100007F:B810 01 00000000:00000000 00:00000000 00000000  1005        0 2 1 0000000000000000 100 0 0 10 0\n";
        assert_eq!(listen_uid(table, 47120), Some(1004));
        assert_eq!(listen_uid(table, 47121), None, "only listening sockets");
        assert_eq!(user_name("root:x:0:0::/root:/bin/bash\nkora:x:1004:1004::/home/kora:/bin/sh\n", 1004).as_deref(), Some("kora"));
        assert_eq!(user_name("root:x:0:0::/root:/bin/bash\n", 1004), None);
    }

    struct Fake {
        taken: Vec<u16>,
        ours: Vec<u16>,
    }
    impl PortCheck for Fake {
        fn is_free(&self, p: u16) -> bool {
            !self.taken.contains(&p) && !self.ours.contains(&p)
        }
        fn is_kora_panel(&self, p: u16) -> bool {
            self.ours.contains(&p)
        }
    }

    #[test]
    fn the_next_free_port_is_used_unless_one_was_asked_for() {
        let f = Fake { taken: vec![47120, 47121], ours: vec![] };
        assert_eq!(pick_port(47120, false, &f), Some(47122));
        assert_eq!(pick_port(47120, true, &f), None, "an explicit port is never changed");
        assert_eq!(pick_port(47200, true, &f), Some(47200));
        // A saved port that is now taken falls back to the default, then the range.
        let f = Fake { taken: vec![47300], ours: vec![] };
        assert_eq!(pick_port(47300, false, &f), Some(47120));
        let all = Fake { taken: candidate_ports(47120, false), ours: vec![] };
        assert_eq!(pick_port(47120, false, &all), None);
        assert_eq!(candidate_ports(47120, false).len(), 21);
        assert_eq!(candidate_ports(47125, false)[..3], [47125, 47120, 47121]);
    }

    #[test]
    fn waiting_for_the_panel_stops_when_it_answers_or_times_out() {
        let f = Fake { taken: vec![], ours: vec![47120] };
        let t = Duration::from_millis(30);
        assert!(wait_for_panel(47120, t, Duration::from_millis(5), &f));
        assert!(!wait_for_panel(47121, t, Duration::from_millis(5), &f));
    }

    #[test]
    fn only_a_kora_meta_answer_counts_as_our_panel() {
        let ok = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"version\":\"0.4.3\",\"api\":1,\"platform\":\"linux\",\"ops\":[]}";
        assert!(looks_like_kora_meta(ok));
        assert!(!looks_like_kora_meta("HTTP/1.1 404 Not Found\r\n\r\n{\"api\":1,\"ops\":[],\"version\":\"x\"}"));
        assert!(!looks_like_kora_meta("HTTP/1.1 200 OK\r\n\r\n<html>someone else</html>"));
        assert!(!looks_like_kora_meta("HTTP/1.1 200 OK\r\n\r\n{\"api\":2}"));
        assert!(!looks_like_kora_meta(""));
    }
}
