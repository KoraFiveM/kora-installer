//! The gates of an install: everything that has to be true before anything is created, checked
//! together so a person sees every problem at once, each with the one thing to do about it.
//!
//! Gates (see [`evaluate`]): GitHub CLI signed in (only when forking), a checked Cfx.re account,
//! a licence key, the database (installed, running, reachable, the administrator login works and
//! may create a database and user), disk space, and the folders Kora will write to.
//!
//! Reading the facts ([`Facts::gather`]) is separate from judging them ([`evaluate`]), so the rules
//! are tested without a database or GitHub account. Nothing here changes anything: a database
//! service is never started or installed for the person (the exact command is shown instead), and
//! ownership is never changed outside Kora's own folders (a `sudo chown` is shown instead).

use std::path::{Path, PathBuf};

use super::types::{DbChoice, InstallRequest, Source};
use super::{Hooks, LICENCE_URL};
use crate::db::{self, DetectedService};
use crate::git::owners::GhAuth;
use crate::problem::{codes, known, Action, Problem};

/// One thing that is not ready, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gate {
    /// Stable name: `github`, `cfx`, `licence`, `database`, `disk`, `folders`.
    pub id: &'static str,
    /// What is wrong, in one sentence.
    pub what: String,
    /// What to do, in one sentence (a command where there is one).
    pub fix: String,
    pub actions: Vec<Action>,
}

impl Gate {
    pub(super) fn new(id: &'static str, what: impl Into<String>, fix: impl Into<String>) -> Gate {
        Gate { id, what: what.into(), fix: fix.into(), actions: Vec::new() }
    }
    fn with(mut self, a: Action) -> Gate {
        self.actions.push(a);
        self
    }
}

/// What the database looks like from here.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DbFacts {
    pub services: Vec<DetectedService>,
    /// The administrator login was chosen explicitly (request or environment), so detection is skipped.
    pub explicit_admin: bool,
    /// `None` = the administrator login works, else the client's first error line.
    pub login_error: Option<String>,
    /// `SHOW GRANTS` of the administrator login, when it could be read.
    pub grants: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Facts {
    pub gh: Option<GhAuth>,
    pub db: Option<DbFacts>,
    /// Why free space could not be confirmed (already phrased for the person).
    pub disk: Option<String>,
}

impl Facts {
    /// Look at the computer. Only what the answers make relevant is looked at, and nothing is changed.
    pub fn gather(req: &InstallRequest, hooks: &Hooks) -> Facts {
        let gh = (req.source() == Source::Fork).then(|| crate::git::owners::gh_auth(&crate::git::SystemRunner));
        Facts { gh, db: wants_database(req).then(|| gather_db(req)), disk: disk_problem(req, hooks) }
    }
}

/// Not when no database is wanted, and not when a resumed install already made its database
/// (`database.json`): the administrator login is not kept, so it cannot be asked for again.
fn wants_database(req: &InstallRequest) -> bool {
    !req.is_container() && !matches!(req.db, DbChoice::Skip | DbChoice::Container) && !req.dir.join("database.json").is_file()
}

fn gather_db(req: &InstallRequest) -> DbFacts {
    let explicit_admin = super::steps::db_override(req);
    let services = if explicit_admin { Vec::new() } else { db::detect(&db::SystemRunner, db::Os::current()).unwrap_or_default() };
    // A login can only be tried once a server is running (or the person named one to use).
    let can_try = explicit_admin || services.iter().any(|s| s.running);
    if !can_try {
        return DbFacts { services, explicit_admin, ..DbFacts::default() };
    }
    let admin = super::steps::admin_conn_for(req.db_admin.as_ref());
    let login_error = super::steps::login_problem(&admin);
    let grants = login_error.is_none().then(|| db::CommandRunner::run(&db::SystemRunner, &admin.command("SHOW GRANTS FOR CURRENT_USER()")).ok().filter(|o| o.ok()).map(|o| o.stdout)).flatten();
    DbFacts { services, explicit_admin, login_error, grants }
}

fn disk_problem(req: &InstallRequest, hooks: &Hooks) -> Option<String> {
    let resuming = super::meta_dir(&req.dir).is_dir();
    let selected = match &req.resources {
        super::ResourceSelection::All => None,
        super::ResourceSelection::Only(v) => Some(v.len()),
    };
    let mut needs = crate::space::install_needs(&req.dir, crate::space::resource_estimate(selected), resuming);
    if req.service && !resuming {
        if let (Some(root), Ok(exe)) = (crate::service::binary::default_root(crate::service::Platform::current()), std::env::current_exe()) {
            let size = std::fs::metadata(exe).map(|m| m.len()).unwrap_or(0);
            needs.push(crate::space::Need::new("the kora program the background service runs", root, size + 64 * crate::space::MIB));
        }
    }
    crate::space::check(hooks.disk(), &needs).err()
}

/// Every gate that is not ready, in the order a person should deal with them. Empty = go ahead.
pub fn evaluate(req: &InstallRequest, facts: &Facts) -> Vec<Gate> {
    let mut out = Vec::new();
    if let Some(g) = github(req, facts) {
        out.push(g);
    }
    if let Some(g) = cfx(req) {
        out.push(g);
    }
    if let Some(g) = licence(req) {
        out.push(g);
    }
    if let Some(db) = &facts.db {
        out.extend(database(req, db));
    }
    if let Some(why) = &facts.disk {
        out.push(Gate::new("disk", why.clone(), "Free some space, or choose another folder for the server.").with(Action::change_answers("name")));
    }
    out.extend(folders(&req.dir));
    out
}

fn github(req: &InstallRequest, facts: &Facts) -> Option<Gate> {
    if req.source() != Source::Fork {
        return None;
    }
    match facts.gh.as_ref()? {
        GhAuth::LoggedIn { .. } => None,
        GhAuth::Missing => Some(
            Gate::new(
                "github",
                "The GitHub CLI (gh) is not installed. Your own copies of the resources are made with it.",
                "Let Kora install it, or install it from https://cli.github.com, then run `gh auth login`.",
            )
            .with(Action::InstallTool { tool: crate::problem::Tool::Gh }),
        ),
        GhAuth::LoggedOut => Some(
            Gate::new("github", "You are not signed in to GitHub.", "Run `gh auth login` (or use the sign-in button in the install wizard), then try again.")
                .with(Action::SignInGithub { scopes: vec![] }),
        ),
    }
}

/// The txAdmin admin is the person's checked Cfx.re account: `fivem:<number>`.
fn cfx(req: &InstallRequest) -> Option<Gate> {
    let ok = req.cfx_identifier.as_deref().and_then(|c| c.trim().strip_prefix("fivem:")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if ok {
        return None;
    }
    Some(
        Gate::new(
            "cfx",
            "No Cfx.re account was given. It becomes the txAdmin administrator, so you can sign in to txAdmin.",
            "Add `--cfx-user <your forum.cfx.re username>` (or `--cfx-identifier fivem:<id>`). In the panel, fill in the Cfx.re account step.",
        )
        .with(Action::change_answers("cfx")),
    )
}

fn licence(req: &InstallRequest) -> Option<Gate> {
    if req.license_key.as_deref().is_some_and(|k| !k.trim().is_empty()) {
        return None;
    }
    Some(
        Gate::new("licence", "No Cfx.re licence key was given.", format!("Make one at {LICENCE_URL}, then pass it with `--license-key` (or pick a saved key)."))
            .with(Action::change_answers("licence"))
            .with(Action::open_link(LICENCE_URL)),
    )
}

/// Can this administrator login make a database, a user and give it rights? (`SHOW GRANTS` text.)
pub(crate) fn grants_allow_provisioning(grants: &str) -> bool {
    grants.lines().any(|l| {
        let l = l.to_ascii_uppercase();
        l.contains("GRANT OPTION") && (l.contains("ALL PRIVILEGES ON *.*") || (l.contains("CREATE USER") && l.contains(" CREATE")))
    })
}

fn database(req: &InstallRequest, db: &DbFacts) -> Vec<Gate> {
    let mut out = Vec::new();
    let change = Action::change_answers("database");
    if !db.explicit_admin {
        match db.services.iter().find(|s| s.running).or(db.services.first()) {
            None if req.db == DbChoice::InstallIfMissing => return out,
            None => {
                return vec![Gate::new(
                    "database",
                    "No MariaDB or MySQL database server is installed on this computer.",
                    "Install MariaDB (on Debian or Ubuntu: `sudo apt install mariadb-server`), or let Kora set it up with `--db install`, or skip the database with `--db skip`.",
                )
                .with(change)];
            }
            Some(s) if !s.running => {
                let start: Vec<&str> = if cfg!(windows) { vec!["net", "start", &s.name] } else { vec!["systemctl", "start", &s.name] };
                return vec![Gate::new("database", format!("The database server {} is installed but not running.", s.name), format!("Start it with `{}`.", start.join(" ")))
                    .with(Action::StartDatabase)
                    .with(Action::show_command(&start, true))];
            }
            Some(_) => {}
        }
    }
    if let Some(why) = &db.login_error {
        let lower = why.to_ascii_lowercase();
        let unreachable = ["can't connect", "connection refused", "2002", "2003", "timed out", "no such file", "could not run the database client"].iter().any(|m| lower.contains(m));
        let user = req.db_admin.as_ref().map_or("root", |a| a.user.as_str());
        out.push(if unreachable {
            Gate::new(
                "database",
                format!("Kora cannot reach the database server ({}).", first(why)),
                "Check that it is running and that the address and port are right (`--db-admin-host`, `--db-admin-port`).",
            )
            .with(change)
        } else {
            Gate::new(
                "database",
                format!("The database administrator login '{user}' was refused ({}).", first(why)),
                "Pass the administrator login with `--db-admin-user` and the password in `KORA_DB_ADMIN_PASSWORD`, or run Kora as root with MariaDB's unix-socket login.",
            )
            .with(change)
        });
    } else if let Some(grants) = &db.grants {
        if !grants_allow_provisioning(grants) {
            out.push(
                Gate::new(
                    "database",
                    "The database administrator login cannot create a database and user (it lacks CREATE, CREATE USER or GRANT OPTION).",
                    "Use an account with those rights (`--db-admin-user`), for example MariaDB's root.",
                )
                .with(change),
            );
        }
    }
    out
}

fn first(s: &str) -> &str {
    s.lines().next().unwrap_or(s).trim()
}

/// The folders Kora writes to: the server folder (or the nearest existing one above it) and, when the
/// install is being resumed, the folders it made. Each must be writable by whoever runs the install.
/// Reports; never changes ownership or permissions.
pub(crate) fn folders(dir: &Path) -> Vec<Gate> {
    let mut out = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut want = vec![nearest_existing(dir)];
    if dir.is_dir() {
        for sub in ["resources", ".kora", "artifacts"] {
            want.push(dir.join(sub));
        }
    }
    for d in want {
        if !d.is_dir() || seen.contains(&d) {
            continue;
        }
        seen.push(d.clone());
        if let Err(why) = writable(&d) {
            out.push(unwritable(&d, &why));
        }
    }
    out
}

fn nearest_existing(dir: &Path) -> PathBuf {
    dir.ancestors().find(|a| a.is_dir()).map(Path::to_path_buf).unwrap_or_else(|| dir.to_path_buf())
}

fn writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".kora-write-check-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn unwritable(dir: &Path, why: &str) -> Gate {
    let d = dir.display();
    let fix = if cfg!(windows) {
        format!("Run Kora as the folder's owner or as administrator, or choose a folder of your own for the server. ({why})")
    } else {
        format!("Take the folder back with `sudo chown -R \"$USER\": '{d}'`, or choose a folder of your own for the server. ({why})")
    };
    Gate::new("folders", format!("Kora cannot write to {d}."), fix).with(Action::change_answers("name"))
}

/// All gates as one problem a front end can show: every gate with its fix, one per line. `None` = ready.
pub fn problem(gates: &[Gate]) -> Option<Problem> {
    let first = gates.first()?;
    let n = gates.len();
    let list: Vec<String> = gates.iter().map(|g| format!("- {} {}", g.what, g.fix)).collect();
    let headline = if n == 1 { first.what.clone() } else { format!("{n} things need your attention before Kora can install:") };
    let code = match (n, first.id) {
        (1, "github") => known::github_signed_out().code,
        (1, "licence") => codes::INSTALL_LICENCE_MISSING.to_string(),
        (1, "database") => codes::INSTALL_DB_MISSING.to_string(),
        _ => codes::INSTALL_PREFLIGHT.to_string(),
    };
    let mut p = Problem::new(&code, headline).with_details(if n == 1 { first.fix.clone() } else { list.join("\n") });
    if n == 1 && first.id == "licence" {
        p = p.with_message_id("errors.problems.licenceMissing", &[]);
    }
    for a in gates.iter().flat_map(|g| g.actions.iter()) {
        if !p.actions.contains(a) {
            p = p.with_action(a.clone());
        }
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::types::{Mode, Ports, ResourceSelection};

    fn req(dir: &Path) -> InstallRequest {
        InstallRequest {
            mode: Mode::Production,
            source: None,
            versions: None,
            name: "t".into(),
            dir: dir.to_path_buf(),
            hostname: "h".into(),
            license_key: Some("cfxk_x".into()),
            license_key_name: None,
            cfx_identifier: Some("fivem:42".into()),
            ports: Ports::default(),
            txadmin_public: false,
            artifact_url: None,
            game_build: None,
            resources: ResourceSelection::All,
            db: DbChoice::UseExisting,
            service: false,
            firewall: false,
            github_owner: None,
            catalog: None,
            dry_run: false,
            db_admin: None,
            start: false,
            app: None,
            container: None,
        }
    }

    fn svc(running: bool) -> DetectedService {
        DetectedService { name: "mariadb".into(), running, version: None, port: 3306, socket: None }
    }

    fn ids(g: &[Gate]) -> Vec<&'static str> {
        g.iter().map(|g| g.id).collect()
    }

    #[test]
    fn everything_ready_is_no_gates() {
        let t = tempfile::tempdir().unwrap();
        let facts = Facts {
            db: Some(DbFacts { services: vec![svc(true)], grants: Some("GRANT ALL PRIVILEGES ON *.* TO `root`@`localhost` WITH GRANT OPTION".into()), ..Default::default() }),
            ..Default::default()
        };
        assert!(evaluate(&req(&t.path().join("srv")), &facts).is_empty());
        assert!(problem(&[]).is_none());
    }

    #[test]
    fn every_problem_is_listed_together_each_with_its_fix() {
        let t = tempfile::tempdir().unwrap();
        let mut r = req(&t.path().join("srv"));
        r.license_key = None;
        r.cfx_identifier = None;
        r.mode = Mode::Development;
        let facts = Facts { gh: Some(GhAuth::LoggedOut), db: Some(DbFacts { services: vec![svc(false)], ..Default::default() }), disk: Some("Not enough free space on /.".into()) };
        let g = evaluate(&r, &facts);
        assert_eq!(ids(&g), ["github", "cfx", "licence", "database", "disk"]);
        assert!(g.iter().all(|g| !g.fix.is_empty()));
        let p = problem(&g).unwrap();
        assert_eq!(p.code, codes::INSTALL_PREFLIGHT);
        assert!(p.message.starts_with("5 things need your attention"), "{}", p.message);
        let d = p.details.unwrap();
        assert!(d.contains("gh auth login") && d.contains("--cfx-user") && d.contains("--license-key") && d.contains("systemctl start mariadb") && d.contains("free space"), "{d}");
        assert!(p.actions.contains(&Action::StartDatabase) && p.actions.contains(&Action::SignInGithub { scopes: vec![] }));
    }

    #[test]
    fn github_is_only_needed_to_fork() {
        let t = tempfile::tempdir().unwrap();
        let mut r = req(&t.path().join("srv"));
        let facts = Facts { gh: Some(GhAuth::Missing), ..Default::default() };
        assert!(evaluate(&r, &facts).is_empty(), "plain clones need no GitHub account");
        r.source = Some(Source::Fork);
        let g = evaluate(&r, &facts);
        assert_eq!(ids(&g), ["github"]);
        assert!(g[0].actions.contains(&Action::InstallTool { tool: crate::problem::Tool::Gh }));
        assert!(evaluate(&r, &Facts { gh: Some(GhAuth::LoggedIn { login: "me".into() }), ..Default::default() }).is_empty());
    }

    #[test]
    fn the_cfx_account_must_be_a_checked_fivem_id() {
        let t = tempfile::tempdir().unwrap();
        let mut r = req(&t.path().join("srv"));
        for bad in [None, Some(""), Some("fivem:"), Some("fivem:abc"), Some("discord:1")] {
            r.cfx_identifier = bad.map(str::to_string);
            assert_eq!(ids(&evaluate(&r, &Facts::default())), ["cfx"], "{bad:?}");
        }
        r.cfx_identifier = Some("fivem:1234".into());
        assert!(evaluate(&r, &Facts::default()).is_empty());
    }

    #[test]
    fn database_states_each_have_their_own_fix() {
        let t = tempfile::tempdir().unwrap();
        let mut r = req(&t.path().join("srv"));
        let one = |r: &InstallRequest, f: DbFacts| {
            let g = evaluate(r, &Facts { db: Some(f), ..Default::default() });
            assert_eq!(g.len().min(1), g.len(), "{g:?}");
            g.into_iter().next().map(|g| g.fix)
        };
        assert!(one(&r, DbFacts::default()).unwrap().contains("apt install mariadb-server"), "not installed");
        r.db = DbChoice::InstallIfMissing;
        assert!(one(&r, DbFacts::default()).is_none(), "Kora installs it itself with --db install");
        r.db = DbChoice::UseExisting;
        assert!(one(&r, DbFacts { services: vec![svc(false)], ..Default::default() }).unwrap().contains("systemctl start mariadb"), "stopped");
        let refused = DbFacts { services: vec![svc(true)], login_error: Some("ERROR 1045 (28000): Access denied for user 'root'".into()), ..Default::default() };
        assert!(one(&r, refused).unwrap().contains("KORA_DB_ADMIN_PASSWORD"), "credentials");
        let unreachable = DbFacts { explicit_admin: true, login_error: Some("ERROR 2002 (HY000): Can't connect to local server".into()), ..Default::default() };
        assert!(one(&r, unreachable).unwrap().contains("address and port"), "reachable");
        let weak = DbFacts { services: vec![svc(true)], grants: Some("GRANT SELECT ON *.* TO `app`@`%`".into()), ..Default::default() };
        assert!(one(&r, weak).unwrap().contains("--db-admin-user"), "schema rights");
        r.db = DbChoice::Skip;
        assert!(evaluate(&r, &Facts { db: wants_database(&r).then(DbFacts::default), ..Default::default() }).is_empty(), "no database wanted, nothing checked");
        // A resumed install that already made its database is not asked for the administrator login again.
        r.db = DbChoice::UseExisting;
        assert!(wants_database(&r));
        std::fs::create_dir_all(&r.dir).unwrap();
        std::fs::write(r.dir.join("database.json"), "{}").unwrap();
        assert!(!wants_database(&r));
    }

    #[test]
    fn provisioning_rights_are_read_from_the_grants() {
        assert!(grants_allow_provisioning("GRANT ALL PRIVILEGES ON *.* TO `root`@`localhost` IDENTIFIED VIA unix_socket WITH GRANT OPTION"));
        assert!(grants_allow_provisioning("GRANT CREATE, CREATE USER, SELECT ON *.* TO `a`@`%` WITH GRANT OPTION"));
        assert!(!grants_allow_provisioning("GRANT ALL PRIVILEGES ON `kora`.* TO `a`@`%`"));
        assert!(!grants_allow_provisioning("GRANT CREATE ON *.* TO `a`@`%`"));
        assert!(!grants_allow_provisioning(""));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_is_reported_with_the_chown_command() {
        use std::os::unix::fs::PermissionsExt;
        // root can write anywhere, so the check proves nothing there.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let locked = t.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let g = folders(&locked.join("srv"));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(ids(&g), ["folders"]);
        assert!(g[0].fix.contains("sudo chown -R") && g[0].what.contains("locked"), "{g:?}");
        // A folder that does not exist yet is judged by the nearest one that does, and an ordinary one is fine.
        assert!(folders(&t.path().join("new").join("deeper")).is_empty());
        // When resuming, the folders Kora made are checked as well.
        let srv = t.path().join("srv");
        std::fs::create_dir_all(srv.join("resources")).unwrap();
        std::fs::set_permissions(srv.join("resources"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let g = folders(&srv);
        std::fs::set_permissions(srv.join("resources"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(ids(&g), ["folders"]);
        assert!(g[0].what.contains("resources"));
    }
}
