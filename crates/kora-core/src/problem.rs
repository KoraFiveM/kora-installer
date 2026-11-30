//! [`Problem`]: an error a person can act on. It says in plain words what happened, can carry the
//! technical details for a "Show details" box, and lists the [`Action`]s the user can take (the
//! panel draws one button per action).
//!
//! # Raising a Problem
//!
//! ```
//! use kora_core::problem::{codes, Action, Problem, Tool};
//!
//! let p = Problem::new(codes::GH_MISSING, "The GitHub CLI (gh) is not installed. Kora needs it for development servers.")
//!     .with_details("`gh --version` could not be run")
//!     .with_action(Action::InstallTool { tool: Tool::Gh })
//!     .with_action(Action::ChangeAnswers { section: Some("source".into()) });
//! assert_eq!(p.actions.len(), 2);
//! ```
//!
//! # One error convention (typed errors)
//!
//! An error that can reach a person is a [`Problem`] from where it is raised to where it is shown.
//! Nothing packs a Problem into a string: functions return `Result<T, Problem>` ([`Res`]), the web
//! panel turns it into its JSON error envelope (`ApiError::from`), and the command line prints it
//! in one place (`kora-cli`'s `ui::fail`, which uses `Display`: message, details, one hint per
//! action).
//!
//! * Raise one with [`Problem::new`] (+ details and actions), or [`Problem::generic`] for a plain
//!   sentence. A bare `String` or `&str` converts into a generic Problem (`?` and `.into()` work),
//!   so a sentence written for a person needs no ceremony.
//! * Low-level errors (`std::io::Error`, `serde_json::Error`, `ureq::Error`, SQLite errors,
//!   [`crate::git::GitError`]) convert into a Problem whose message is a generic sentence and whose
//!   `details` hold the low-level text (never the message: a person does not need `os error 13`).
//!   The internal enums that callers `match` on (`GitError`, `LockError`, `UpdateError`, `DbError`,
//!   ...) stay enums; `problem/convert.rs` holds their `From` conversions.
//! * Add words with [`Problem::context`] / [`Context::context`] (`.context("saving the server
//!   list")`), [`Problem::lead`] (`"could not save: <message>"`) or [`Problem::and_say`]
//!   (`"<message>. Nothing was changed."`) instead of `format!("...: {e}")`: the code, the actions
//!   and the details survive. [`Problem::one_line`] is for the few places that must keep a plain
//!   string (a field of a wire type, a log line, a summary list).
//! * Error codes are the constants in a `codes` module, never a string literal at the place a
//!   Problem is raised (a test greps for it). They stay `&str` constants, and `Problem::code` a
//!   `String`, because the wire format is that string and other branches add codes the same way; a
//!   newtype would only have made every one of them a merge conflict.
//! * Old data: job errors stored by v0.7.0 may hold a packed string. The one function that still
//!   reads that form is `store::jobs::read_legacy_packed` (read only, never written). A test
//!   (`tests/problem_conventions.rs`) greps the tree for the packed marker and the removed helper
//!   names.
//!
//! # What each part became
//!
//! | Area | Before | After |
//! |---|---|---|
//! | `api::Res<T>`, the `Backend` trait, `SystemBackend`, `FakeBackend` | `Result<T, String>` (maybe packed) | `Result<T, Problem>` |
//! | `paidassets`, `support::service`, `backup::*`, `reach`, `update::manual`, `addresources`, `feedback`, `hub::config` | `String` | `Problem` |
//! | `InstallError`, `installer::Result` | wrapper over a (maybe packed) string | gone: `Result<T, Problem>` |
//! | `StepError::Failed` | `String` | `Problem` (io and JSON variants stay) |
//! | `Registry`, `ServerFile`, `Profile`, saved answers, paused installs | `io::Result`, store problems flattened by `problem_to_io` | `Result<T, Problem>` (the flatteners are deleted) |
//! | job bodies and job rows | `Err(String)`, maybe packed or JSON text | `Err(JobFailure)` = `Problem` + extras; the stored `error` is that flat JSON (as before) |
//! | `ApiError::core`, handlers | `is_encoded` / `decode`, words sniffed for 404 and "no record" | `ApiError::from(Problem)`; codes (`server.not_kora`, `needs_db_password`, `branch.busy`) |
//! | CLI | `plain_text(&string)` at each print | `ui::fail(problem)` |
//! | privileged service protocol | refusals are text, a step's failure is a Problem as JSON inside `data` | unchanged (it never carried a packed string) |
//! | removed | `encode`, `decode`, `is_encoded`, `plain_text`, `message_of`, `From<Problem> for String`, `problem_to_io`, `problem_to_string`, `is_busy_message`, the packed marker | |
//!
//! Plain `String` errors that remain on purpose: validation helpers whose text is only ever the
//! message (`validate_name`'s callers, `backup::dest::check_space`, `check_passphrase`), the
//! parsers and byte-level helpers inside `self_update`, `tools::unpack`, `installer::http`,
//! `installer::pinned`, `cfx`, `console`, the privileged service's own refusals (`privsvc::wire::Rejected`),
//! the panel's sign-in, certificate and Tailscale plumbing (`kora-web` `remote/`, `tls/`), the hub
//! transport, and the panel start-up helpers in `kora-web/launch.rs`. They are sentences for a person
//! with nothing to attach; the handlers show them as they are (`ApiError::bad_request`).
//!
//! # Adding an action
//!
//! 1. Add a variant to [`Action`] (snake_case `kind` on the wire; fields are plain data, never
//!    secrets). [`Action`] is `#[non_exhaustive]`, so other crates already match it with a `_` arm
//!    and nothing else has to change.
//! 2. Optionally give it a terminal hint in `Action::terminal_hint`.
//! 3. In the panel, add a handler for the `kind` in `web/src/lib/problemActions.ts` (an action
//!    without a handler is not shown, so an older panel ignores newer actions safely).

mod convert;

use serde::{Deserialize, Serialize};

/// Stable machine codes. Front ends and tests branch on these; never change an existing one.
/// Group them by area with a dotted prefix (`install.`, `github.`, `admin.`).
pub mod codes {
    /// Anything without a more specific code (also every plain string error).
    pub const FAILED: &str = "failed";
    /// A git or GitHub command failed (made from `git::GitError`).
    pub const GIT_FAILED: &str = "git.failed";
    /// The folder has no `kora-server.json`: it was added from an existing folder, not installed by Kora.
    pub const SERVER_NOT_KORA: &str = "server.not_kora";
    /// The disk is full (made from `std::io::Error` of kind `StorageFull`).
    pub const STORAGE_FULL: &str = "storage_full";
    /// A file or folder could not be read or written (made from `std::io::Error`).
    pub const IO: &str = "io";
    /// Saved data could not be read (from `serde_json` errors; `rusqlite` errors have their own codes in `store`).
    pub const DATA: &str = "data";
    /// An internet request failed (from `ureq::Error`).
    pub const NETWORK: &str = "network";

    /// Codes made by the automatic conversions from low-level errors; `Problem::context` rewrites
    /// the (generic) message of these.
    pub fn is_low_level(code: &str) -> bool {
        matches!(code, IO | DATA | NETWORK)
    }
    /// Administrator / root rights are needed and Kora does not have them.
    pub const NEEDS_ELEVATION: &str = "needs_elevation";
    /// Kora's administrator service is installed but not turned on for this account.
    pub const SERVICE_NOT_ALLOWED: &str = "service.not_allowed";
    /// Kora's administrator service stopped answering in the middle of a step.
    pub const SERVICE_LOST: &str = "service.lost";

    /// An install step failed for a reason that has no code of its own.
    pub const INSTALL_STEP_FAILED: &str = "install.step_failed";
    /// No licence key was given.
    pub const INSTALL_LICENCE_MISSING: &str = "install.licence_missing";
    /// Several things are not ready for an install (each is listed with what to do).
    pub const INSTALL_PREFLIGHT: &str = "install.not_ready";
    /// A port was taken after the questions were answered.
    pub const INSTALL_PORTS_BUSY: &str = "install.ports_busy";
    /// A tool (git, gh) is missing and Kora could not install it here.
    pub const INSTALL_TOOL_MISSING: &str = "install.tool_missing";
    /// A tool was just installed but this process cannot see it yet.
    pub const INSTALL_TOOL_NOT_FOUND_YET: &str = "install.tool_not_found_yet";
    /// No database server was found and the answers say not to install one.
    pub const INSTALL_DB_MISSING: &str = "install.db_missing";
    /// The database server is installed but stopped.
    pub const INSTALL_DB_STOPPED: &str = "install.db_stopped";
    /// Kora could not log in to the database server as an administrator.
    pub const INSTALL_DB_LOGIN: &str = "install.db_login_failed";
    /// Some forks could not be made.
    pub const INSTALL_FORKS_FAILED: &str = "install.forks_failed";
    /// The step to retry or skip is not known, not failed, or not safe to skip.
    pub const INSTALL_CANNOT_RESUME: &str = "install.cannot_resume";

    /// A remote sign-in made with a token asked for something that stays off until `remote actions` is on.
    pub const REMOTE_ACTIONS_OFF: &str = "remote.actions_off";
    /// A remote session signed in with a passkey or one-time code asked for a sensitive action without a recent check.
    pub const REMOTE_REAUTH: &str = "remote.reauth_required";
    /// A saved licence key's value is not in the place Kora wrote it to (the system keychain entry is gone).
    pub const KEYS_VALUE_MISSING: &str = "keys.value_missing";
    /// The saved licence keys file (`secrets.json`) cannot be read or is damaged: nothing is changed.
    pub const KEYS_UNREADABLE: &str = "keys.unreadable";
    /// No saved licence key has that name (never saved, renamed or deleted).
    pub const KEYS_NOT_FOUND: &str = "keys.not_found";
    /// A saved licence key already has that name.
    pub const KEYS_NAME_TAKEN: &str = "keys.name_taken";
    /// That licence key is already saved (under another name).
    pub const KEYS_DUPLICATE: &str = "keys.duplicate";
    /// The key name or the key itself is not acceptable.
    pub const KEYS_INVALID: &str = "keys.invalid";
    /// Kora could not find or change the licence key in the server's own configuration.
    pub const KEYS_SERVER_CONFIG: &str = "keys.server_config";

    /// The GitHub CLI (`gh`) is not installed.
    pub const GH_MISSING: &str = "github.gh_missing";
    /// `gh` is installed but not signed in.
    pub const GH_SIGNED_OUT: &str = "github.signed_out";
    /// Signed in, but without the permissions (scopes) Kora needs.
    pub const GH_MISSING_SCOPES: &str = "github.missing_scopes";
    /// The browser sign-in was started but did not finish.
    pub const GH_SIGN_IN_INCOMPLETE: &str = "github.sign_in_incomplete";
    /// The chosen fork owner cannot be used.
    pub const GH_OWNER_INVALID: &str = "github.owner_invalid";
    /// GitHub answered "slow down".
    pub const GH_RATE_LIMITED: &str = "github.rate_limited";
    /// Reading the GitHub accounts failed.
    pub const GH_UNAVAILABLE: &str = "github.unavailable";

    /// Kora's own copy of git or gh could not be downloaded (offline, a proxy, GitHub busy).
    pub const TOOLS_DOWNLOAD_FAILED: &str = "tools.download_failed";
    /// There is no copy of the tool for this kind of computer.
    pub const TOOLS_UNSUPPORTED: &str = "tools.unsupported";
    /// The download did not match the checksum Kora expects, so nothing was installed.
    pub const TOOLS_CHECKSUM: &str = "tools.checksum_mismatch";
    /// A server was removed but its database could not be dropped: the database administrator's password is needed.
    pub const DB_NEEDS_PASSWORD: &str = "needs_db_password";
    /// The panel can be reached from other computers over plain HTTP.
    pub const TLS_MISSING: &str = "tls.missing";
    /// The panel's HTTPS certificate expires soon or has expired.
    pub const TLS_EXPIRING: &str = "tls.expiring";
    /// Starting the database server did not work.
    pub const DB_START_FAILED: &str = "db.start_failed";
}

/// Ready-made problems that several places raise (the installer and the panel's GitHub routes).
pub mod known {
    use super::{codes, Action, Problem, Tool};

    /// Where the GitHub CLI can be downloaded by hand.
    pub const GH_URL: &str = "https://cli.github.com";
    /// Where Git can be downloaded by hand.
    pub const GIT_URL: &str = "https://git-scm.com/downloads";

    /// The server has no `kora-server.json` (Kora did not install it).
    pub fn not_a_kora_server() -> Problem {
        Problem::new(
            codes::SERVER_NOT_KORA,
            "This server was added from an existing folder, so Kora did not install it and has no record of how it was set up. Updates, resources, ports and starting from Kora only work for servers that Kora installed.",
        )
    }

    /// `gh` is not installed.
    pub fn gh_missing() -> Problem {
        Problem::new(codes::GH_MISSING, "The GitHub CLI (gh) is not installed. Kora needs it to work with GitHub.")
            .with_message_id("errors.problems.ghMissing", &[])
            .with_action(Action::InstallTool { tool: Tool::Gh })
            .with_action(Action::open_link(GH_URL))
    }

    /// Git is not installed (and Kora has no copy of its own yet).
    pub fn git_missing() -> Problem {
        Problem::new(codes::INSTALL_TOOL_MISSING, "Git is not installed. Kora needs it to download and update resources.")
            .with_message_id("errors.problems.gitMissing", &[])
            .with_action(Action::InstallTool { tool: Tool::Git })
            .with_action(Action::open_link(GIT_URL))
    }

    /// A database server is installed but not running.
    pub fn db_stopped(name: &str) -> Problem {
        Problem::new(codes::INSTALL_DB_STOPPED, format!("The database server {name} is installed but not running."))
            .with_message_id("errors.problems.dbStopped", &[("name", name)])
            .with_action(Action::StartDatabase)
    }

    /// `gh` is installed but not signed in.
    pub fn github_signed_out() -> Problem {
        Problem::new(codes::GH_SIGNED_OUT, "You are not signed in to GitHub.").with_message_id("errors.problems.githubSignedOut", &[]).with_action(Action::SignInGithub { scopes: vec![] })
    }

    /// Signed in without the permissions Kora needs.
    pub fn github_missing_scopes(missing: &[String]) -> Problem {
        Problem::new(codes::GH_MISSING_SCOPES, "Your GitHub sign-in does not give Kora all the permissions it needs. Sign in again to give them.")
            .with_message_id("errors.problems.githubMissingScopes", &[])
            .with_details(format!("Missing permissions (scopes): {}", missing.join(", ")))
            .with_action(Action::SignInGithub { scopes: missing.to_vec() })
    }
}

/// A tool Kora can install or point to. `#[non_exhaustive]`: new tools may be added.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Git,
    /// The GitHub CLI.
    Gh,
    Mariadb,
    /// A tool this build does not know (sent by a newer Kora).
    #[serde(other)]
    Unknown,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Git => "Git",
            Tool::Gh => "the GitHub CLI (gh)",
            Tool::Mariadb => "MariaDB",
            Tool::Unknown => "the missing tool",
        }
    }
}

/// Something the user can do about a [`Problem`]. Plain data: the front end decides what each
/// one does (the panel's handler registry; a terminal prints a hint). Never put secrets in here.
///
/// JSON: `{"kind": "<snake_case variant>", ...fields}`. An unknown `kind` reads as
/// [`Action::Unknown`], which front ends do not show.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// Do the same thing again (the generic "Try again").
    Retry,
    /// Run this step of a paused install again (`POST /installs/{job}/resume`).
    RetryStep { step: String },
    /// Skip this step of a paused install and carry on. Only offered for steps that are safe to
    /// skip (`installer::PlannedStep::skippable`).
    SkipStep { step: String },
    /// Go back to the install answers; `section` names the wizard page to open (`licence`,
    /// `source`, `name`, `ports`, `database`, `options`, `github`, ...), `None` = the summary.
    ChangeAnswers {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        section: Option<String>,
    },
    /// Sign in to GitHub (again). `scopes`: the permissions that are missing (empty = a plain sign-in).
    SignInGithub {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        scopes: Vec<String>,
    },
    /// Install a tool for the user.
    InstallTool { tool: Tool },
    /// Install Kora's administrator service (one administrator approval, once). The panel launches the
    /// installer where it can (Windows) and otherwise shows the command (`kora service install`).
    InstallAdminService,
    /// Carry on without the parts that need administrator rights.
    ContinueWithoutAdmin,
    /// Show a command the user can run themselves, with a copy button. `elevated`: it must be
    /// run as administrator / root (the panel adds `sudo` on Linux).
    ShowCommand {
        command: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        elevated: bool,
    },
    /// Open a web page (only `https://` addresses are shown).
    OpenLink { url: String },
    /// Show the log: of a panel job (`job`) or a file on this computer (`path`).
    OpenLog {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        job: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        path: Option<String>,
    },
    /// Copy the message and details (for a bug report).
    CopyDetails,
    /// Start the installed (but stopped) database server for the user.
    StartDatabase,
    /// Make your own copy (a fork) of a resource that is a plain clone; `None` = every resource of the server.
    MakeFork {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        resource: Option<String>,
    },
    /// An action this build does not know (sent by a newer Kora). Never shown.
    #[serde(other)]
    Unknown,
}

impl Action {
    pub fn change_answers(section: &str) -> Self {
        Action::ChangeAnswers { section: Some(section.to_string()) }
    }

    pub fn show_command<S: AsRef<str>>(command: &[S], elevated: bool) -> Self {
        Action::ShowCommand { command: command.iter().map(|s| s.as_ref().to_string()).collect(), elevated }
    }

    pub fn open_link(url: &str) -> Self {
        Action::OpenLink { url: url.to_string() }
    }

    /// The line a terminal prints for this action (`None`: nothing useful to say there).
    fn terminal_hint(&self) -> Option<String> {
        match self {
            Action::ShowCommand { command, elevated } => Some(format!("{}: {}", if *elevated { "Run as administrator" } else { "Run" }, command.join(" "))),
            Action::OpenLink { url } => Some(format!("See {url}")),
            Action::SignInGithub { scopes } if !scopes.is_empty() => Some(format!("Sign in again with more permissions: gh auth refresh -h github.com -s {}", scopes.join(","))),
            Action::SignInGithub { .. } => Some("Sign in to GitHub: gh auth login".into()),
            Action::InstallTool { tool } => Some(format!("Install {}.", tool.label())),
            Action::StartDatabase => Some("Start the database: kora check --start-database".into()),
            Action::InstallAdminService => Some("Install Kora's administrator service once: kora service install".into()),
            _ => None,
        }
    }
}

/// An error a person can act on. See the module documentation.
///
/// JSON: `{"code", "message", "details"?, "actions": [..]}` (`details` left out when empty).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Problem {
    /// Stable machine code ([`codes`]).
    pub code: String,
    /// What happened, in plain words, for anyone. One or two sentences; no stack traces.
    pub message: String,
    /// Technical details (command output, error text) for the "Show details" box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub details: Option<String>,
    /// What the user can do, best first. Empty: the front end offers its generic choices.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// The same message as a catalogue id plus named parameters, so a front end can show it in its own language
    /// (`docs/translations.md`). Optional and backwards compatible: without it, `message` (English) is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub i18n: Option<Box<MessageRef>>,
}

/// A message for a front end's catalogue: the id (`errors.problems.<name>`) and its parameters, all as text (a front end
/// reads a count as a number where its message says so). The English `message` of the problem is what this id says in English.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MessageRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub params: std::collections::BTreeMap<String, String>,
}

impl Problem {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into(), details: None, actions: Vec::new(), i18n: None }
    }

    /// A problem with no specific code and no actions (what every plain string error becomes).
    pub fn generic(message: impl Into<String>) -> Self {
        Self::new(codes::FAILED, message)
    }

    /// Say which catalogue message this is (`id`) and its parameters, for front ends that translate.
    pub fn with_message_id(mut self, id: &str, params: &[(&str, &str)]) -> Self {
        self.i18n = Some(Box::new(MessageRef { id: id.to_string(), params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }));
        self
    }

    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        let d = details.into();
        self.details = (!d.trim().is_empty()).then_some(d);
        self
    }

    /// Add an action (once: an action that is already there is not added again).
    pub fn with_action(mut self, a: Action) -> Self {
        self.push_action(a);
        self
    }

    pub fn with_actions(mut self, actions: impl IntoIterator<Item = Action>) -> Self {
        for a in actions {
            self.push_action(a);
        }
        self
    }

    /// Add an action at the end unless it is already there.
    pub fn push_action(&mut self, a: Action) {
        if !self.actions.contains(&a) {
            self.actions.push(a);
        }
    }

    pub fn has_code(&self, code: &str) -> bool {
        self.code == code
    }

    /// The JSON the panel reads.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Read a problem from JSON that has at least `message` (missing `code` = [`codes::FAILED`];
    /// unknown fields are ignored, so job errors with extra fields read fine).
    pub fn from_json(v: &serde_json::Value) -> Option<Self> {
        let message = v.get("message")?.as_str()?.to_string();
        let code = v.get("code").and_then(|c| c.as_str()).unwrap_or(codes::FAILED).to_string();
        let details = v.get("details").and_then(|d| d.as_str()).map(String::from);
        let actions = v.get("actions").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or_default();
        let i18n = v.get("i18n").and_then(|m| serde_json::from_value::<MessageRef>(m.clone()).ok()).map(Box::new);
        Some(Self { code, message, details, actions, i18n })
    }
}

/// For terminals: the message, the details, and a line for each action that needs one.
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)?;
        if let Some(d) = &self.details {
            write!(f, "\n{d}")?;
        }
        for h in self.actions.iter().filter_map(Action::terminal_hint) {
            write!(f, "\n{h}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Problem {}

/// `Result<T, Problem>`: what every function that can fail in front of a person returns.
pub type Res<T> = Result<T, Problem>;

/// A sentence written for a person becomes a generic problem.
impl From<String> for Problem {
    fn from(s: String) -> Self {
        Self::generic(s)
    }
}

impl From<&str> for Problem {
    fn from(s: &str) -> Self {
        Self::generic(s)
    }
}

impl Problem {
    /// A low-level failure: a generic message for the person, the technical text in `details`.
    fn low_level(code: &str, message: &str, e: &dyn std::fmt::Display) -> Self {
        Self::new(code, message).with_details(e.to_string())
    }

    /// Say what Kora was doing when this failed (`"saving the server list"`), keeping the code and
    /// the actions. A problem that came from a low-level error ([`codes::IO`] and friends) gets the
    /// friendly sentence "Kora hit a problem while ..."; any other problem gets a "While ..." line
    /// at the start of its details.
    pub fn context(mut self, doing: &str) -> Self {
        let doing = doing.trim().trim_end_matches('.');
        if codes::is_low_level(&self.code) {
            self.message = format!("Kora hit a problem while {doing}.");
        } else {
            let line = format!("While {doing}.");
            self.details = Some(match self.details.take() {
                Some(d) => format!("{line}\n{d}"),
                None => line,
            });
        }
        self
    }

    /// Put a short lead-in before the message: the replacement for `format!("could not save: {e}")`
    /// that keeps the code, the details and the actions (`"could not save"` -> "could not save: <message>").
    pub fn lead(mut self, lead: &str) -> Self {
        self.message = format!("{}: {}", lead.trim_end_matches([':', ' ']), self.message);
        self
    }

    /// Add a sentence after the message (`"Nothing was changed."`): the replacement for
    /// `format!("{e}. Nothing was changed.")` that keeps the code, details and actions.
    pub fn and_say(mut self, more: &str) -> Self {
        let m = self.message.trim_end_matches(['.', ' ']).to_string();
        self.message = format!("{m}. {more}");
        self
    }

    /// The whole problem on one line, for the few places that must keep a plain string (a field of a
    /// wire type, a log line): the message, then the details in brackets. Not for showing a Problem
    /// to a person: pass the Problem on instead.
    pub fn one_line(&self) -> String {
        match &self.details {
            Some(d) => format!("{} ({})", self.message, d.replace('\n', "; ")),
            None => self.message.clone(),
        }
    }

    /// Like [`Problem::context`] but takes the text from a closure (only built on the error path).
    pub fn context_with(self, doing: impl FnOnce() -> String) -> Self {
        self.context(&doing())
    }
}

/// `.context("saving the server list")` on any `Result` whose error converts into a [`Problem`].
pub trait Context<T> {
    fn context(self, doing: &str) -> Res<T>;
}

impl<T, E: Into<Problem>> Context<T> for Result<T, E> {
    fn context(self, doing: &str) -> Res<T> {
        self.map_err(|e| e.into().context(doing))
    }
}

impl From<std::io::Error> for Problem {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::StorageFull {
            return Self::new(codes::STORAGE_FULL, "There is no space left on the disk. Free up some space, then try again.").with_details(e.to_string()).with_action(Action::Retry);
        }
        Self::low_level(codes::IO, "Kora could not read or write a file.", &e)
    }
}

impl From<serde_json::Error> for Problem {
    fn from(e: serde_json::Error) -> Self {
        Self::low_level(codes::DATA, "Kora could not read some of its saved data.", &e)
    }
}

impl From<ureq::Error> for Problem {
    fn from(e: ureq::Error) -> Self {
        Self::low_level(codes::NETWORK, "Kora could not reach the internet address it needed.", &e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Problem {
        Problem::new(codes::GH_MISSING_SCOPES, "Your GitHub sign-in is missing a permission.")
            .with_details("missing: read:org")
            .with_action(Action::SignInGithub { scopes: vec!["read:org".into()] })
            .with_action(Action::RetryStep { step: "prepare.tools".into() })
            .with_action(Action::show_command(&["gh", "auth", "refresh"], false))
    }

    #[test]
    fn the_json_shape_is_stable() {
        let v = sample().to_json();
        assert_eq!(
            v,
            json!({
                "code": "github.missing_scopes",
                "message": "Your GitHub sign-in is missing a permission.",
                "details": "missing: read:org",
                "actions": [
                    {"kind": "sign_in_github", "scopes": ["read:org"]},
                    {"kind": "retry_step", "step": "prepare.tools"},
                    {"kind": "show_command", "command": ["gh", "auth", "refresh"]},
                ],
            })
        );
        let every = vec![
            Action::Retry,
            Action::SkipStep { step: "launch".into() },
            Action::ChangeAnswers { section: None },
            Action::change_answers("database"),
            Action::SignInGithub { scopes: vec![] },
            Action::InstallTool { tool: Tool::Gh },
            Action::InstallAdminService,
            Action::ContinueWithoutAdmin,
            Action::show_command(&["kora", "x"], true),
            Action::open_link("https://cli.github.com"),
            Action::OpenLog { job: Some("j".into()), path: None },
            Action::CopyDetails,
        ];
        assert_eq!(
            serde_json::to_value(&every).unwrap(),
            json!([
                {"kind": "retry"},
                {"kind": "skip_step", "step": "launch"},
                {"kind": "change_answers"},
                {"kind": "change_answers", "section": "database"},
                {"kind": "sign_in_github"},
                {"kind": "install_tool", "tool": "gh"},
                {"kind": "install_admin_service"},
                {"kind": "continue_without_admin"},
                {"kind": "show_command", "command": ["kora", "x"], "elevated": true},
                {"kind": "open_link", "url": "https://cli.github.com"},
                {"kind": "open_log", "job": "j"},
                {"kind": "copy_details"},
            ])
        );
        let back: Vec<Action> = serde_json::from_value(serde_json::to_value(&every).unwrap()).unwrap();
        assert_eq!(back, every);
    }

    #[test]
    fn json_round_trips_and_unknown_kinds_are_tolerated() {
        let p = sample();
        assert_eq!(serde_json::from_value::<Problem>(p.to_json()).unwrap(), p);
        // A newer Kora's action or tool reads as Unknown instead of failing the whole problem.
        let v = json!({"code": "x", "message": "m", "actions": [{"kind": "teleport", "where": 1}, {"kind": "install_tool", "tool": "node"}]});
        let p: Problem = serde_json::from_value(v).unwrap();
        assert_eq!(p.actions, vec![Action::Unknown, Action::InstallTool { tool: Tool::Unknown }]);
        // No details and no actions: both are optional.
        let p: Problem = serde_json::from_value(json!({"code": "failed", "message": "m"})).unwrap();
        assert_eq!(p, Problem::generic("m"));
        assert!(Problem::generic("m").to_json().get("details").is_none());
    }

    #[test]
    fn strings_become_generic_problems() {
        let p = Problem::from("disk full");
        assert_eq!((p.code.as_str(), p.message.as_str(), p.actions.len()), (codes::FAILED, "disk full", 0));
    }

    #[test]
    fn terminals_get_readable_text() {
        let t = sample().to_string();
        assert_eq!(t, "Your GitHub sign-in is missing a permission.\nmissing: read:org\nSign in again with more permissions: gh auth refresh -h github.com -s read:org\nRun: gh auth refresh");
        assert!(!t.contains("kora-problem") && !t.contains('{'));
    }

    #[test]
    fn low_level_errors_keep_their_text_in_the_details() {
        let e = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let p: Problem = e.into();
        assert_eq!(p.code, codes::IO);
        assert!(!p.message.contains("denied") && p.details.as_deref() == Some("denied"));
        let p = Err::<(), _>(std::io::Error::other("full")).context("saving the server list").unwrap_err();
        assert_eq!(p.message, "Kora hit a problem while saving the server list.");
        assert_eq!(p.details.as_deref(), Some("full"));
    }

    #[test]
    fn context_keeps_the_code_and_the_actions() {
        let p = sample().context("updating a resource");
        assert_eq!(p.code, codes::GH_MISSING_SCOPES);
        assert_eq!(p.actions.len(), 3);
        assert_eq!(p.message, sample().message);
        assert_eq!(p.details.as_deref(), Some("While updating a resource.\nmissing: read:org"));
    }

    #[test]
    fn from_json_reads_job_errors_with_extra_fields() {
        let v = json!({"message": "m", "kept": ["x"], "log_path": "/l", "actions": [{"kind": "retry"}]});
        let p = Problem::from_json(&v).unwrap();
        assert_eq!((p.code.as_str(), p.actions.clone()), (codes::FAILED, vec![Action::Retry]));
        assert!(Problem::from_json(&json!({"code": "x"})).is_none());
    }

    #[test]
    fn actions_are_added_once_and_empty_details_are_dropped() {
        let p = Problem::generic("m").with_action(Action::Retry).with_action(Action::Retry).with_details("  ");
        assert_eq!((p.actions.len(), p.details), (1, None));
    }

    #[test]
    fn a_message_id_travels_with_the_problem_and_is_optional() {
        // Known problems say which catalogue message they are, with parameters.
        let p = known::db_stopped("MariaDB");
        let m = p.i18n.clone().expect("a known problem has a message id");
        assert_eq!(m.id, "errors.problems.dbStopped");
        assert_eq!(m.params.get("name").map(String::as_str), Some("MariaDB"));
        // It survives the JSON the panel reads.
        assert_eq!(Problem::from_json(&p.to_json()).unwrap(), p);
        // Without one nothing is sent (older panels see exactly what they saw before).
        let plain = Problem::new(codes::FAILED, "x");
        assert!(plain.to_json().get("i18n").is_none());
        // A problem from an older Kora, with no field, still reads.
        let old = serde_json::json!({ "code": "failed", "message": "old", "actions": [] });
        assert_eq!(Problem::from_json(&old).unwrap().i18n, None);
        assert_eq!(serde_json::from_value::<Problem>(old).unwrap().i18n, None);
    }
}
