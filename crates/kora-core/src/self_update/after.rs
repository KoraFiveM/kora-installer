//! What has to happen after `kora self-update` replaced the program on Linux, so that the new version
//! actually runs.
//!
//! Replacing `/usr/lib/kora/kora` does not change a process that is already running: it keeps the old
//! (deleted) program. Before this module, an update left Kora's administrator service (`kora.service`) and
//! the person's panel (`kora-panel.service`, a user unit) on the old version until a reboot. Fixes that needed
//! the new service (0.9.3: starting a server's background service) then still failed after "Updated to v0.9.3".
//! The .deb's postinst restarts the service; `self-update` swaps the file itself, so it must restart it too.
//!
//! The restart of `kora.service` is **scheduled** a few seconds later in a transient systemd timer, never run
//! inline: when the panel's Update button asked for the update, this process is the administrator service's own
//! child, inside `kora.service`. Restarting the service inline would kill this update before it could answer.

use std::path::Path;

/// The facts the plan depends on (read by [`facts`], made up in tests).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// Linux with systemd as the init system.
    pub systemd: bool,
    /// Running as root.
    pub root: bool,
    /// `kora.service` is running the program that was just replaced.
    pub service_runs_target: bool,
    /// This process runs inside `kora.service` (the panel's Update button, through the administrator service).
    pub inside_service: bool,
    /// The account that ran `sudo kora self-update` (not root), if any.
    pub sudo_user: Option<String>,
}

/// One thing to run, and what to tell the person if it fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub program: &'static str,
    pub args: Vec<String>,
    /// Said when it worked.
    pub done: String,
    /// Said when it failed: what to run by hand.
    pub otherwise: String,
}

/// The transient unit that restarts the service; one fixed name, so two updates in a row never stack restarts.
pub const RESTART_UNIT: &str = "kora-update-restart";

/// What to run after the program was replaced, and the lines to print whatever happens.
pub fn plan(f: &Facts) -> (Vec<Action>, Vec<String>) {
    let mut actions = vec![];
    let mut notes = vec![];
    if !f.systemd {
        return (actions, notes);
    }
    if f.service_runs_target {
        if f.root {
            actions.push(Action {
                program: "systemd-run",
                args: [
                    "--on-active=3",
                    "--collect",
                    &format!("--unit={RESTART_UNIT}"),
                    "--description=Restart Kora's administrator service after an update",
                    "/bin/sh",
                    "-c",
                    "systemctl daemon-reload; systemctl try-restart kora.service",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect(),
                done: "Kora's administrator service restarts with the new version in a few seconds.".into(),
                otherwise: "Kora's administrator service still runs the old version. Restart it: sudo systemctl restart kora.service".into(),
            });
        } else {
            notes.push("Kora's administrator service still runs the old version. Restart it: sudo systemctl restart kora.service".into());
        }
    }
    // The panel is the person's own user unit. Restarted here only for `sudo kora self-update`, where the panel is
    // not the one asking: after the panel's Update button, the panel offers "Restart now" itself.
    if !f.inside_service {
        match f.sudo_user.as_deref().filter(|u| valid_account(u)) {
            Some(u) if f.root => actions.push(Action {
                program: "systemctl",
                args: vec!["--user".into(), format!("--machine={u}@"), "try-restart".into(), "kora-panel.service".into()],
                done: format!("Kora Panel ({u}) restarted with the new version, if it was running."),
                otherwise: "If Kora Panel is running, restart it to load the new version: kora panel restart".into(),
            }),
            _ => notes.push("If Kora Panel is running, restart it to load the new version: kora panel restart".into()),
        }
    }
    (actions, notes)
}

/// An account name as `useradd` makes them; anything else is never put on a command line.
fn valid_account(u: &str) -> bool {
    !u.is_empty() && u != "root" && u.len() <= 32 && !u.starts_with('-') && u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Read the facts for `target` (the program that was just replaced).
pub fn facts(target: &Path) -> Facts {
    if !cfg!(target_os = "linux") || !Path::new("/run/systemd/system").is_dir() {
        return Facts::default();
    }
    let exec = std::process::Command::new("systemctl")
        .args(["show", "-p", "ExecStart", "--value", "kora.service"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    Facts {
        systemd: true,
        root: crate::elevate::is_elevated(),
        service_runs_target: runs(&exec, target),
        inside_service: cgroup.lines().any(|l| l.ends_with("/kora.service") || l.contains("/kora.service/")),
        sudo_user: std::env::var("SUDO_USER").ok(),
    }
}

/// Does `systemctl show -p ExecStart` name `target` as the program (`{ path=/usr/lib/kora/kora ; argv[]=... }`)?
fn runs(exec_start: &str, target: &Path) -> bool {
    let t = target.to_string_lossy();
    !t.is_empty() && exec_start.split([';', '{', '}']).map(str::trim).any(|part| part.strip_prefix("path=").is_some_and(|p| p.trim() == t))
}

/// Run the plan; returns the lines to print.
pub fn run(target: &Path) -> Vec<String> {
    let (actions, mut out) = plan(&facts(target));
    let mut lines = vec![];
    for a in actions {
        let ok = std::process::Command::new(a.program)
            .args(&a.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        lines.push(if ok { a.done } else { a.otherwise });
    }
    lines.append(&mut out);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_sudo() -> Facts {
        Facts { systemd: true, root: true, service_runs_target: true, inside_service: false, sudo_user: Some("jamie".into()) }
    }
    fn lines(a: &[Action]) -> Vec<String> {
        a.iter().map(|a| format!("{} {}", a.program, a.args.join(" "))).collect()
    }

    #[test]
    fn sudo_self_update_restarts_the_service_later_and_the_persons_panel() {
        let (a, notes) = plan(&root_sudo());
        assert_eq!(
            lines(&a),
            [
                "systemd-run --on-active=3 --collect --unit=kora-update-restart --description=Restart Kora's administrator service after an update /bin/sh -c systemctl daemon-reload; systemctl try-restart kora.service",
                "systemctl --user --machine=jamie@ try-restart kora-panel.service",
            ]
        );
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn from_the_panels_update_button_the_service_restarts_later_and_the_panel_is_left_to_its_own_button() {
        let (a, notes) = plan(&Facts { inside_service: true, sudo_user: None, ..root_sudo() });
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].program, "systemd-run", "never an inline restart: it would kill this update");
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn a_copy_the_service_does_not_run_restarts_no_service() {
        let (a, notes) = plan(&Facts { service_runs_target: false, sudo_user: None, ..root_sudo() });
        assert!(a.is_empty());
        assert_eq!(notes, ["If Kora Panel is running, restart it to load the new version: kora panel restart"]);
    }

    #[test]
    fn without_root_it_says_what_to_run() {
        let (a, notes) = plan(&Facts { root: false, ..root_sudo() });
        assert!(a.is_empty());
        assert_eq!(notes.len(), 2);
        assert!(notes[0].contains("sudo systemctl restart kora.service"));
    }

    #[test]
    fn nothing_without_systemd() {
        assert_eq!(plan(&Facts { systemd: false, ..root_sudo() }), (vec![], vec![]));
    }

    #[test]
    fn an_odd_sudo_user_never_reaches_a_command_line() {
        for u in ["root", "-M", "a b", "a;b", "", "jo@x"] {
            let (a, notes) = plan(&Facts { sudo_user: Some(u.into()), ..root_sudo() });
            assert_eq!(a.len(), 1, "{u}");
            assert!(notes[0].contains("kora panel restart"), "{u}");
        }
    }

    #[test]
    fn the_service_program_is_read_from_systemctl_show() {
        let show = "{ path=/usr/lib/kora/kora ; argv[]=/usr/lib/kora/kora service serve ; ignore_errors=no ; start_time=[n/a] ; stop_time=[n/a] ; pid=0 ; code=(null) ; status=0/0 }";
        assert!(runs(show, Path::new("/usr/lib/kora/kora")));
        assert!(!runs(show, Path::new("/home/jo/.local/bin/kora")));
        assert!(!runs(show, Path::new("/usr/lib/kora")));
        assert!(!runs("", Path::new("/usr/lib/kora/kora")));
    }
}
