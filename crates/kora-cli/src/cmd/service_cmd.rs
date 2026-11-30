//! `kora service ...`: Kora's administrator service (see `kora_core::privsvc`).
//!
//! * `kora service status`: is it installed, running, and does it serve this account?
//! * `kora service list|allow|deny`: who may use it (administrators only; relaunched with sudo / the
//!   Windows permission prompt like other privileged commands).
//! * `kora service serve`: the service itself (started by `kora.service` / the Windows service; not for people).

use clap::Subcommand;
use kora_core::privsvc::manage;
#[cfg(unix)]
use kora_core::privsvc::paths;

#[derive(Subcommand, Debug)]
pub enum ServiceCmd {
    /// Run the service (started by the system; not for people).
    #[command(hide = true)]
    Serve,
    /// Say whether the service is installed and running, and whether it serves your account.
    Status,
    /// List the accounts that may use the service.
    List,
    /// Let accounts use the service (administrators only). Give the accounts' names.
    Allow {
        /// Account names (Windows: DOMAIN\name or a SID; Linux: the user name or uid:1000).
        #[arg(required = true)]
        accounts: Vec<String>,
    },
    /// Allow the person who started Kora's installer, when an administrator typed the password for them (Windows; run by the installer, not by
    /// people). Windows tells it which process started the installation; it asks Windows who that is and who asked for the permission,
    /// and allows that person only when the answer is sound (see `kora_core::privsvc::installer_user`).
    #[command(hide = true)]
    AllowInstaller {
        /// The process that started the installation (the installer's `ClientProcessId`).
        client_pid: String,
    },
    /// Install the service on this computer (needs administrator rights; asks once). Linux: downloads this
    /// version's program from the official release, checks its checksum and puts it in /usr/lib/kora.
    /// For Debian and Ubuntu the `.deb` package does the same.
    Install {
        /// Also let this account use the service (the account that ran sudo is always added).
        #[arg(long = "allow", value_name = "ACCOUNT")]
        allow: Vec<String>,
    },
    /// Remove the service (needs administrator rights). Servers it set up keep working.
    Uninstall {
        /// Also remove the list of allowed accounts, the ownership records and the audit log.
        #[arg(long)]
        purge: bool,
    },
    /// Bring an earlier Kora layout (0.6.x / 0.7.0) over to the service without touching servers or data
    /// (administrators only; the package and the MSI run it): the old Linux helper goes, update tasks lose their
    /// full administrator token, servers set up the old way are recorded as yours.
    Migrate {
        /// Say nothing unless something is wrong.
        #[arg(long)]
        quiet: bool,
        /// Only say what would be done.
        #[arg(long)]
        dry_run: bool,
    },
    /// Finish upgrading for YOUR account (no administrator rights): your earlier copy of Kora is set aside, its
    /// PATH entry removed and the background panel pointed at the installed program.
    FinishUpgrade {
        /// Only say what would be done.
        #[arg(long)]
        dry_run: bool,
    },
    /// Print the systemd unit text (the package is built from it; not for people).
    #[command(hide = true)]
    Unit,
    /// Stop an account using the service (administrators only). Servers it set up keep working.
    Deny { account: String },
}

/// Where the settings file is on this system.
#[cfg(unix)]
fn policy_path() -> std::path::PathBuf {
    paths::LINUX_POLICY.into()
}
#[cfg(windows)]
fn policy_path() -> std::path::PathBuf {
    kora_core::privsvc::winsvc::policy_path()
}

pub fn service(cmd: ServiceCmd) -> i32 {
    let fail = |m: String| {
        eprintln!("error: {m}");
        1
    };
    match cmd {
        ServiceCmd::Serve => {
            #[cfg(unix)]
            let r = kora_core::privsvc::unixsvc::run_service();
            #[cfg(windows)]
            let r = kora_core::privsvc::winsvc::run_service();
            match r {
                Ok(()) => 0,
                Err(e) => fail(e),
            }
        }
        ServiceCmd::Status => {
            #[cfg(unix)]
            {
                println!("installed: {}", if std::path::Path::new(policy_path().as_path()).exists() || std::path::Path::new("/lib/systemd/system/kora.service").exists() { "yes" } else { "no" });
                match kora_core::privsvc::unixsvc::probe(std::path::Path::new(paths::LINUX_SOCKET)) {
                    Ok(v) => {
                        println!("running: yes (version {v})");
                        println!("serves this account: yes");
                    }
                    Err(kora_core::privsvc::unixsvc::ClientError::Refused(why)) => {
                        println!("running: yes");
                        println!("serves this account: no ({why})");
                    }
                    Err(kora_core::privsvc::unixsvc::ClientError::Unavailable(why) | kora_core::privsvc::unixsvc::ClientError::Broken(why)) => {
                        println!("running: no ({why})");
                    }
                }
            }
            #[cfg(windows)]
            {
                use kora_core::privsvc::conn::ClientError;
                println!("installed: {}", if policy_path().exists() { "yes" } else { "no" });
                match kora_core::privsvc::winsvc::probe() {
                    Ok(v) => {
                        println!("running: yes (version {v})");
                        println!("serves this account: yes");
                    }
                    Err(ClientError::Refused(why)) => {
                        println!("running: yes");
                        println!("serves this account: no ({why})");
                    }
                    Err(ClientError::Unavailable(why) | ClientError::Broken(why)) => println!("running: no ({why})"),
                }
            }
            0
        }
        ServiceCmd::List => match manage::list(&policy_path()) {
            Ok(v) if v.is_empty() => {
                println!("No account may use Kora's administrator service yet. Add one with `kora service allow <account>`.");
                0
            }
            Ok(v) => {
                for l in v {
                    println!("{l}");
                }
                0
            }
            Err(e) => fail(e),
        },
        ServiceCmd::Migrate { quiet, dry_run } => migrate(quiet, dry_run),
        ServiceCmd::FinishUpgrade { dry_run } => {
            let lines = kora_core::privsvc::migrate_os::finish_upgrade_user(dry_run);
            if lines.is_empty() {
                println!("Nothing to finish: there is no earlier copy of Kora of yours to set aside (or this is not the installed Kora).");
            }
            for l in lines {
                println!("{l}");
            }
            0
        }
        ServiceCmd::Unit => {
            print!("{}", kora_core::privsvc::install::unit_text());
            0
        }
        ServiceCmd::Install { allow } => install(&allow),
        ServiceCmd::Uninstall { purge } => apply_plan_for(kora_core::privsvc::install::uninstall_plan(purge), "Kora's administrator service is removed. Servers it set up keep working."),
        ServiceCmd::Allow { accounts } => {
            let mut code = 0;
            // empty names are skipped: the installer passes optional properties through
            // and as ONE argument that may hold several accounts (the MSI's ALLOWUSERS)
            for a in accounts.iter().flat_map(|a| manage::split_accounts(a)) {
                match manage::allow(&policy_path(), a) {
                    Ok(m) => println!("{m}"),
                    Err(e) => code = fail(e),
                }
            }
            nudge_service();
            code
        }
        ServiceCmd::AllowInstaller { client_pid } => allow_installer(&client_pid),
        ServiceCmd::Deny { account } => match manage::deny(&policy_path(), &account) {
            Ok(m) => {
                nudge_service();
                println!("{m}");
                0
            }
            Err(e) => fail(e),
        },
    }
}

/// `kora service allow-installer <pid>` (the installer's second enrolment, after the account that runs it).
fn allow_installer(client_pid: &str) -> i32 {
    #[cfg(any(windows, not(windows)))]
    let fail = |m: String| {
        eprintln!("error: {m}");
        1
    };
    #[cfg(windows)]
    {
        use kora_core::privsvc::installer_user as iu;
        let Some(pid) = iu::parse_pid(client_pid) else {
            // The installer passes the property through even when Windows has none: nothing to do, and never a failure of the install.
            println!("No process started the installation that Kora can look at; only the account that runs the installer is allowed.");
            return 0;
        };
        let Some(facts) = kora_core::privsvc::winclient::process_facts(pid) else {
            println!("Kora could not look at the program that started the installer; only the account that runs the installer is allowed. Allow others with `kora service allow <account>`.");
            return 0;
        };
        match iu::decide(&facts) {
            Ok(sid) => match manage::allow(&policy_path(), &sid) {
                Ok(m) => {
                    println!("{m}");
                    0
                }
                Err(e) => fail(e),
            },
            Err(why) => {
                println!("Only the account that runs the installer is allowed ({}). Allow the person who uses Kora with `kora service allow <account>`.", why.text());
                0
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = client_pid;
        fail("this is part of the Windows installer".to_string())
    }
}

/// Windows: have the running service use the new list for its pipe at once (it would notice within a couple of seconds).
fn nudge_service() {
    #[cfg(windows)]
    kora_core::privsvc::winsvc::nudge_listener();
}

fn apply_plan_for(plan: kora_core::service::Plan, done: &str) -> i32 {
    #[cfg(unix)]
    {
        for d in plan.descriptions() {
            println!("- {d}");
        }
        match kora_core::service::apply_plan(&plan, &kora_core::service::SystemRunner) {
            Ok(()) => {
                println!("{done}");
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (plan, done);
        eprintln!("error: on Windows remove Kora in Settings > Apps > Installed apps (its uninstaller removes the service)");
        1
    }
}

fn migrate(quiet: bool, dry_run: bool) -> i32 {
    let mut say = |l: &str| {
        if !quiet {
            println!("{l}");
        }
    };
    if !kora_core::elevate::is_elevated() {
        eprintln!("error: this needs administrator rights: run `sudo kora service migrate` (Windows: from an administrator terminal)");
        return 1;
    }
    #[cfg(unix)]
    let r = kora_core::privsvc::migrate_os::unix::migrate(&kora_core::privsvc::unixsvc::Files::system(), dry_run, &mut say);
    #[cfg(windows)]
    let r = (|| -> Result<(), String> {
        let sys = kora_core::privsvc::winapi::system_dirs();
        let files = paths_windows(&sys.program_files);
        let policy = manage::load_or_new(&policy_path())?;
        kora_core::privsvc::migrate_os::windows::unelevate_tasks(&sys.program_files, dry_run, &mut say)?;
        kora_core::privsvc::migrate_os::windows::adopt(&policy, std::path::Path::new(&files), dry_run, &mut say)
    })();
    match r {
        Ok(()) => {
            say("Nothing else to bring over: your servers and data were not touched.");
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

#[cfg(windows)]
fn paths_windows(program_files: &str) -> String {
    kora_core::privsvc::paths::windows_files(program_files).ledger
}

/// Linux: program from the verified release, folders, unit, settings, start. Same layout as the `.deb`.
#[cfg(unix)]
fn install(allow: &[String]) -> i32 {
    use kora_core::privsvc::install as inst;
    use kora_core::self_update::{self, release, replace};
    let fail = |m: String| {
        eprintln!("error: {m}");
        1
    };
    if !kora_core::elevate::is_elevated() {
        return fail("installing the service needs administrator rights: run `sudo kora service install`".into());
    }
    let mut accounts: Vec<String> = allow.to_vec();
    if let Some(uid) = inst::enrolling_uid(std::env::var("SUDO_UID").ok().as_deref(), std::env::var("PKEXEC_UID").ok().as_deref()) {
        accounts.push(format!("uid:{uid}"));
    }
    let (before, after) = inst::install_plan();
    for d in before.descriptions() {
        println!("- {d}");
    }
    if let Err(e) = kora_core::service::apply_plan(&before, &kora_core::service::SystemRunner) {
        return fail(e.to_string());
    }
    // The program: the verified release of THIS version (never a file from anywhere else), unless this
    // already is the installed program.
    let running = std::env::current_exe().ok();
    if running.as_deref() != Some(std::path::Path::new(inst::PROGRAM)) {
        println!("- Download Kora {} from the official release and check its checksum", env!("CARGO_PKG_VERSION"));
        let src = self_update::Source::from_env();
        let rels = match self_update::fetch_releases(&src) {
            Ok(r) => r,
            Err(e) => return fail(e.to_string()),
        };
        let Some(rel) = release::pick_tag(&rels, env!("CARGO_PKG_VERSION")) else {
            return fail(format!("there is no published release {} to install the service from (this may be a development build)", env!("CARGO_PKG_VERSION")));
        };
        let Some(asset) = release::this_asset_name() else { return fail("there is no published build of Kora for this system".into()) };
        // The target must not exist as a link; replace() writes next to it in the root-owned folder.
        if let Err(e) = self_update::apply(&src, rel, asset, std::path::Path::new(inst::PROGRAM), &replace::RealFs, replace::Flow::Unix) {
            return fail(e.to_string());
        }
    }
    for a in &accounts {
        match manage::allow(&policy_path(), a) {
            Ok(m) => println!("- {m}"),
            Err(e) => eprintln!("note: {e}"),
        }
    }
    if accounts.is_empty() {
        println!("- No account may use the service yet: run `sudo kora service allow <your account>`.");
    }
    for d in after.descriptions() {
        println!("- {d}");
    }
    if let Err(e) = kora_core::service::apply_plan(&after, &kora_core::service::SystemRunner) {
        return fail(e.to_string());
    }
    println!("Kora's administrator service is installed and running. Kora Panel can now do the administrator parts of installs by itself.");
    0
}

/// Windows: the checked `.msi` from the release, run with the one permission prompt.
#[cfg(windows)]
fn install(allow: &[String]) -> i32 {
    match kora_core::privsvc::wininstall::install(allow, &mut |l| println!("{l}")) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_service_commands_are_classified_so_changes_ask_for_administrator_rights() {
        use clap::Parser;
        let kind = |a: &[&str]| crate::command_kind(&crate::Cli::try_parse_from(std::iter::once("kora").chain(a.iter().copied())).unwrap().command);
        assert_eq!(kind(&["service", "status"]), kora_core::elevate::CmdKind::Other);
        assert_eq!(kind(&["service", "serve"]), kora_core::elevate::CmdKind::Other);
        assert_eq!(kind(&["service", "allow", "jo"]), kora_core::elevate::CmdKind::Uninstall { dry_run: false });
        assert_eq!(kind(&["service", "deny", "jo"]), kora_core::elevate::CmdKind::Uninstall { dry_run: false });
        // sudo on Linux; on Windows the install has its own single prompt and removal is Apps & features
        let own = if cfg!(windows) { kora_core::elevate::CmdKind::Other } else { kora_core::elevate::CmdKind::Uninstall { dry_run: false } };
        assert_eq!(kind(&["service", "install"]), own);
        assert_eq!(kind(&["service", "uninstall", "--purge"]), own);
        assert_eq!(kind(&["service", "unit"]), kora_core::elevate::CmdKind::Other);
    }

    /// The service never forwards a caller's text: it builds the child's arguments from its typed operation
    /// (`privsvc::op::Op::child_args`). Every one of them must be understood by THIS command-line definition as the
    /// command it stands for, so a changed flag breaks here and not in a customer's install.
    #[test]
    fn what_the_service_runs_is_understood_by_this_command_line() {
        use crate::cmd::schedule::ScheduleCmd;
        use crate::cmd::service_jobs::BackupJobCmd;
        use crate::cmd::toolchain::ToolsCmd;
        use crate::{Cli, Command};
        use clap::Parser;
        use kora_core::privsvc::op::{DbAction, Known, Op, StepId, When};
        let cases = [
            Op::Step { undo: false, step: StepId::Service, dir: "/srv/a".into(), known: None, keep_files: false, keep_db: false },
            Op::Step { undo: true, step: StepId::Firewall, dir: "/srv/a".into(), known: Some(Known { name: "a".into(), game_port: 30120, txadmin_port: 40120 }), keep_files: true, keep_db: true },
            Op::Step { undo: false, step: StepId::ReachFirewall, dir: "/srv/a".into(), known: None, keep_files: false, keep_db: false },
            Op::Step { undo: false, step: StepId::PrepareDb, dir: r"C:\Users\Jo Smith\kora\a".into(), known: None, keep_files: false, keep_db: false },
            Op::DbServer(DbAction::Start),
            Op::DbServer(DbAction::Install),
            Op::StartDatabase,
            Op::ScheduleSet { dir: "/srv/a".into(), when: When::Default },
            Op::ScheduleSet { dir: "/srv/a".into(), when: When::Daily { hour: 3, minute: 5 } },
            Op::ScheduleSet { dir: "/srv/a".into(), when: When::Weekly { day: "fri", hour: 4, minute: 0 } },
            Op::ScheduleOff { dir: "/srv/a".into() },
            Op::BackupJobSet { dir: "/srv/a".into(), when: When::Daily { hour: 3, minute: 30 } },
            Op::BackupJobSet { dir: "/srv/a".into(), when: When::Weekly { day: "sun", hour: 4, minute: 0 } },
            Op::BackupJobOff { dir: "/srv/a".into() },
            Op::HandOver { dir: "/srv/a".into() },
            Op::ServerControl { dir: "/srv/a".into(), action: kora_core::service::ControlAction::Start },
            Op::ServerControl { dir: "/srv/a".into(), action: kora_core::service::ControlAction::Restart },
            Op::InstallGit,
            Op::UpdateApply { version: None },
            Op::UpdateApply { version: Some("v99.0.0".into()) },
        ];
        for op in cases {
            let args = op.child_args();
            let cli = Cli::try_parse_from(std::iter::once("kora".to_string()).chain(args.iter().cloned())).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert!(cli.no_elevate, "{args:?}: the child never asks for administrator rights itself");
            let ok = match (&op, cli.command) {
                (Op::Step { undo, step, dir, .. }, Some(Command::AdminStep(a))) => a.action == if *undo { "undo" } else { "run" } && a.step == step.id() && a.dir == std::path::Path::new(dir),
                (Op::DbServer(a), Some(Command::AdminDb(b))) => b.action == if *a == DbAction::Start { "start" } else { "install" },
                (Op::StartDatabase, Some(Command::Check { start_database: true })) => true,
                (Op::ScheduleSet { dir: server, .. }, Some(Command::Schedule { cmd: ScheduleCmd::Set { server: s, as_user, as_system, .. } })) => s == *server && as_user && !as_system,
                (Op::ScheduleOff { dir: server }, Some(Command::Schedule { cmd: ScheduleCmd::Off { server: s } })) => s == *server,
                (Op::BackupJobSet { dir, when }, Some(Command::BackupJob { cmd: BackupJobCmd::Set { dir: d, daily, weekly } })) => {
                    d == std::path::Path::new(dir)
                        && match when {
                            When::Daily { hour, minute } => daily.as_deref() == Some(&format!("{hour:02}:{minute:02}")) && weekly.is_none(),
                            When::Weekly { day, hour, minute } => daily.is_none() && weekly.as_deref() == Some(&[day.to_string(), format!("{hour:02}:{minute:02}")][..]),
                            When::Default => false,
                        }
                }
                (Op::BackupJobOff { dir }, Some(Command::BackupJob { cmd: BackupJobCmd::Off { dir: d } })) => d == std::path::Path::new(dir),
                (Op::HandOver { dir }, Some(Command::HandOver(a))) => a.dir == std::path::Path::new(dir),
                (Op::ServerControl { dir, action }, Some(Command::ServerControl(a))) => a.dir == std::path::Path::new(dir) && a.action == kora_core::privsvc::op::control_word(*action),
                (Op::InstallGit, Some(Command::Tools { cmd: ToolsCmd::Install { tool: Some(t) } })) => t == "git",
                (Op::UpdateApply { version }, Some(Command::SelfUpdate { yes, version: v, .. })) => yes && v == *version,
                _ => false,
            };
            assert!(ok, "{args:?} was not understood as {op:?}");
        }
    }

    /// The command the panel shows ("Show me the command") when the administrator service is missing is built from the
    /// install request, including source (clone / fork), versions (released / latest) and the fork owner. It must be
    /// understood by this command line, and what the service later reads from the folder's record must still parse.
    #[test]
    fn the_install_command_shown_without_the_service_is_understood_with_the_new_fields() {
        use crate::{Cli, Command};
        use clap::Parser;
        use kora_core::installer::{DbChoice, InstallRequest, Mode, Ports, ResourceSelection, Source, Versions};
        let mut req = InstallRequest {
            source: Some(Source::Fork),
            versions: Some(Versions::Latest),
            mode: Mode::Development,
            name: "Alpha Town".into(),
            dir: "/home/jo/kora/alpha".into(),
            hostname: "Alpha".into(),
            license_key: None,
            license_key_name: None,
            cfx_identifier: None,
            ports: Ports::default(),
            txadmin_public: false,
            artifact_url: None,
            game_build: None,
            resources: ResourceSelection::All,
            db: DbChoice::UseExisting,
            service: true,
            firewall: true,
            github_owner: Some("my-org".into()),
            catalog: None,
            dry_run: false,
            db_admin: None,
            start: false,
            container: None,
            app: None,
        };
        for (source, versions) in [(Source::Fork, Versions::Latest), (Source::Clone, Versions::Released), (Source::Clone, Versions::Latest), (Source::Fork, Versions::Released)] {
            req.source = Some(source);
            req.versions = Some(versions);
            let args = kora_core::api::install::install_command(&req);
            assert!(args.windows(2).any(|w| w[0] == "--source" && w[1] == if source == Source::Clone { "clone" } else { "fork" }), "{args:?}");
            let cli = Cli::try_parse_from(args.iter().cloned()).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert!(matches!(cli.command, Some(Command::Install(_))), "{args:?}");
        }
        // the record a server folder holds (what the service reads) still has the fields the service needs
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["name"], "Alpha Town");
        assert_eq!(json["ports"]["game"], 30120);
        assert!(serde_json::from_value::<InstallRequest>(json).is_ok());
    }
}
