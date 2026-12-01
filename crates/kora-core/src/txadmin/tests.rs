use super::*;

fn cfg() -> ServerConfig {
    ServerConfig {
        name: "Kora Test Server".into(),
        game_port: 30120,
        txadmin_port: 40120,
        max_clients: 48,
        game_build: None,
        license_key: Secret::new("cfxk_ABCDEF123456_xyz"),
        db: Some(DbConnection { user: "kora_ab12".into(), password: Secret::new("p@ss:w/rd\"?#"), host: "127.0.0.1".into(), port: 3306, database: "kora_ab12".into() }),
        master: Some(CfxIdentity { fivem_id: 1234567, username: "stick_alex".into() }),
        ensure: ["[compat]", "[kora]", "[kora]"].iter().map(|s| s.to_string()).collect(),
        installed: vec!["kora_core".into()],
    }
}

fn golden(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/txadmin/golden").join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, actual).unwrap();
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), actual, "golden {name} differs (UPDATE_GOLDEN=1 to refresh)");
}

fn recipe() -> RecipeFiles {
    RecipeFiles::bundled()
}

fn render(c: &ServerConfig) -> Result<ServerFiles> {
    render_server_files(c, &recipe())
}

fn lines<'a>(s: &'a str, prefix: &'a str) -> Vec<&'a str> {
    s.lines().filter(|l| l.starts_with(prefix)).collect()
}

#[test]
fn placeholders_are_filled_and_none_is_left() {
    let f = render(&cfg()).unwrap();
    for (n, t) in [("server.cfg", &f.server_cfg), ("permissions.cfg", &f.permissions_cfg), ("secrets.cfg", &f.secrets_cfg)] {
        assert!(!t.contains("{{"), "{n} still has a placeholder");
    }
    assert!(f.server_cfg.contains("endpoint_add_tcp \"0.0.0.0:30120\"\nendpoint_add_udp \"0.0.0.0:30120\"\n"));
    assert!(f.server_cfg.contains("\nsv_maxclients 48\n"));
    assert!(f.server_cfg.contains("\nsv_enforceGameBuild 3751\n"), "the recipe's build");
    assert!(f.permissions_cfg.contains("# stick_alex\nadd_principal identifier.fivem:1234567 kora_core.god\nadd_principal identifier.fivem:1234567 group.admin\n"));
    assert!(f.permissions_cfg.contains("add_ace group.admin kora_core.admin allow"), "the recipe's own ACEs");
}

#[test]
fn the_files_are_the_recipes_apart_from_the_filled_lines() {
    let c = cfg();
    let f = render(&c).unwrap();
    let r = recipe();
    // every recipe line that is not a placeholder line, a switched-on ensure line or a secret line is in server.cfg unchanged
    for l in r.server_cfg.lines().filter(|l| !l.contains("{{") && !l.trim_start().starts_with("# ensure")) {
        assert!(f.server_cfg.lines().any(|x| x == l), "recipe line missing from server.cfg: {l}");
    }
    assert!(r.permissions_cfg.lines().filter(|l| !l.contains("{{")).all(|l| f.permissions_cfg.lines().any(|x| x == l)));
}

#[test]
fn server_cfg_has_no_secrets() {
    let c = cfg();
    let f = render(&c).unwrap();
    assert!(!f.server_cfg.contains("cfxk_") && !f.server_cfg.contains("mysql_connection_string \"") && !f.server_cfg.contains("p%40ss"));
    assert_eq!(lines(&f.server_cfg, "exec secrets.cfg").len(), 1, "secrets are pulled in once");
    let at = |needle: &str| f.server_cfg.find(needle).unwrap();
    assert!(at("sv_maxclients") < at("exec secrets.cfg") && at("exec secrets.cfg") < at("sv_enforceGameBuild"), "exec stands where the recipe's license line was");
    let k = &f.secrets_cfg;
    assert!(k.contains("sv_licenseKey \"cfxk_") && k.contains("set mysql_connection_string \"mysql://kora_ab12:p%40ss%3Aw%2Frd%22%3F%23@127.0.0.1:3306/kora_ab12?charset=utf8mb4\""));
    assert_eq!(k.lines().filter(|l| l.contains('"')).count(), 2);
    assert!(!format!("{c:?}").contains("cfxk_") && !format!("{c:?}").contains("p@ss"));
}

#[test]
fn without_a_database_secrets_cfg_has_the_example_only() {
    let mut c = cfg();
    c.db = None;
    let f = render(&c).unwrap();
    assert!(f.secrets_cfg.contains("sv_licenseKey \"cfxk_"));
    assert!(f.secrets_cfg.contains("# set mysql_connection_string \"mysql://user:password@host/database"));
    assert!(lines(&f.secrets_cfg, "set mysql_connection_string").is_empty());
}

#[test]
fn injection_rejected() {
    for n in ["a\nensure evil", "a\r", "a\"b", "a\\", "a;quit", "", "x\u{2028}y", &"z".repeat(101)] {
        let mut c = cfg();
        c.name = n.into();
        assert!(render(&c).is_err(), "{n:?}");
    }
    for r in ["a b", "a\nb", "a;b", "[a", "", "../x", "x\"", "[]"] {
        let mut c = cfg();
        c.ensure = vec![r.into()];
        assert!(render(&c).is_err(), "{r:?}");
    }
    let mut c = cfg();
    c.license_key = Secret::new("abc\"\nquit");
    assert!(render(&c).is_err());
    let mut c = cfg();
    c.db.as_mut().unwrap().password = Secret::new("a\nb");
    assert!(render(&c).is_err());
    let mut c = cfg();
    c.db.as_mut().unwrap().host = "h\"x".into();
    assert!(render(&c).is_err());
    c = cfg();
    c.db.as_mut().unwrap().user = "u;x".into();
    assert!(render(&c).is_err());
    c = cfg();
    c.master = Some(CfxIdentity { fivem_id: 1, username: "a\nadd_ace x y allow".into() });
    assert!(render(&c).is_err());
    c = cfg();
    c.txadmin_port = c.game_port;
    assert!(render(&c).is_err());
    c = cfg();
    c.game_build = Some(0);
    assert!(render(&c).is_err());
}

#[test]
fn a_placeholder_the_installer_does_not_know_stops_the_install() {
    let mut r = recipe();
    r.server_cfg.push_str("set something \"{{newPlaceholder}}\"\n");
    let e = render_server_files(&cfg(), &r).unwrap_err().to_string();
    assert!(e.contains("server.cfg") && e.contains("newPlaceholder"), "{e}");
    let mut r = recipe();
    r.permissions_cfg.push_str("{{other}}\n");
    assert!(render_server_files(&cfg(), &r).unwrap_err().to_string().contains("permissions.cfg"));
    let mut r = recipe();
    r.server_cfg = r.server_cfg.replace("{{svLicense}}", "x").replace("{{dbConnectionString}}", "y");
    assert!(render_server_files(&cfg(), &r).is_err(), "a server.cfg that never takes the license key is refused");
}

#[test]
fn game_build_override_replaces_only_that_line() {
    let mut c = cfg();
    c.game_build = Some(3258);
    let f = render(&c).unwrap();
    assert_eq!(lines(&f.server_cfg, "sv_enforceGameBuild"), ["sv_enforceGameBuild 3258"]);
}

#[test]
fn ensure_lines_come_from_the_recipe_and_switch_on_for_selected_folders() {
    let plain = render(&cfg()).unwrap().server_cfg;
    let base = lines(&plain, "ensure ");
    assert!(base.contains(&"ensure [kora]") && base.contains(&"ensure [compat]"));
    assert!(!plain.lines().any(|l| l == "ensure [bridges]"));
    assert!(plain.lines().any(|l| l == "# ensure [bridges]"), "left commented when nothing in [bridges] is installed");
    assert!(plain.lines().any(|l| l == "# ensure spawnmanager"), "other commented ensures stay off");
    // [bridges] selected: the recipe's own commented line is switched on in place, not appended
    let mut c = cfg();
    c.ensure.push("[bridges]".into());
    let with = render(&c).unwrap().server_cfg;
    assert_eq!(with.lines().filter(|l| l.trim_end() == "ensure [bridges]").count(), 1);
    assert!(!with.lines().any(|l| l == "# ensure [bridges]"));
    let at = |n: &str| with.find(n).unwrap();
    assert!(at("ensure [kora]") < at("ensure [bridges]") && at("ensure [bridges]") < at("exec permissions.cfg"), "stays where the recipe has it");
}

#[test]
fn filesystem_grants_of_the_recipe_follow_the_installed_resources() {
    let base = render(&cfg()).unwrap().server_cfg;
    let grants = |s: &str| s.lines().filter(|l| l.starts_with("add_filesystem_permission")).map(String::from).collect::<Vec<_>>();
    let live = grants(&base);
    assert!(live.iter().all(|l| l.starts_with("add_filesystem_permission kora_lib write ")));
    assert!(!live.iter().any(|l| l.ends_with(" qbx_core")), "off while qbx_core is not installed");
    assert!(base.lines().any(|l| l.contains("add_filesystem_permission kora_lib write qbx_core") && l.starts_with('#')));
    let mut c = cfg();
    c.installed.push("qbx_core".into());
    let with = render(&c).unwrap().server_cfg;
    assert_eq!(grants(&with).len(), live.len() + 1);
    assert!(with.lines().any(|l| l == "add_filesystem_permission kora_lib write qbx_core"));
    let at = |n: &str| with.find(n).unwrap();
    assert!(at("add_filesystem_permission kora_lib write qbx_core") < at("ensure [compat]"), "stays above the ensure lines");
}

#[test]
fn folders_the_recipe_does_not_mention_are_added_once_and_in_order() {
    let mut c = cfg();
    c.ensure = vec!["[kora]".into(), "[addons]".into(), "[streamedassets]".into(), "[kora]".into()];
    let s = render(&c).unwrap().server_cfg;
    let ens = lines(&s, "ensure ");
    assert_eq!(ens.iter().filter(|l| **l == "ensure [kora]").count(), 1);
    assert_eq!(&ens[ens.len() - 2..], ["ensure [addons]", "ensure [streamedassets]"]);
}

#[test]
fn kora_sql_is_the_recipes_with_the_database_name() {
    let sql = crate::db::sql::create_database(&recipe().kora_sql, "kora_ab12").unwrap();
    assert!(sql.contains("CREATE DATABASE IF NOT EXISTS `kora_ab12`") && sql.contains("USE `kora_ab12`"));
    assert!(!sql.contains("KORA_DATABASE_NAME") && !sql.contains("{{"));
    assert!(crate::db::sql::create_database(&recipe().kora_sql, "x`; DROP DATABASE y; --").is_err());
}

#[test]
fn writes_files_with_secret_perms() {
    let d = tempfile::tempdir().unwrap();
    write_server_files(d.path(), &cfg(), &recipe()).unwrap();
    for f in ["server.cfg", "permissions.cfg", "secrets.cfg"] {
        assert!(d.path().join(f).is_file());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(d.path().join("secrets.cfg")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // invalid config writes nothing
    let d2 = tempfile::tempdir().unwrap();
    let mut c = cfg();
    c.name = "bad\n".into();
    assert!(write_server_files(d2.path(), &c, &recipe()).is_err());
    assert_eq!(fs::read_dir(d2.path()).unwrap().count(), 0);
}

const HASH: &str = "$2b$10$abcdefghijklmnopqrstuuABCDEFGHIJKLMNOPQRSTUVWXYZ01234";

#[test]
fn golden_admins_and_profile() {
    let cfx = MasterSeed::Cfx(cfg().master.unwrap());
    golden("admins-cfx.json", &admins_json(&cfx, HASH, true).unwrap());
    let local = MasterSeed::Local { username: LOCAL_ADMIN_USER.into(), password: Secret::new("pw-for-golden") };
    golden("admins-local.json", &admins_json(&local, HASH, false).unwrap());
    let d = tempfile::tempdir().unwrap();
    let dir = write_profile(&d.path().join("txData"), "default", Path::new("/srv/server-data"), "server.cfg").unwrap();
    golden("config.json", &fs::read_to_string(dir.join("config.json")).unwrap());
    golden("txadmin-admin.txt", &local_admin_note(LOCAL_ADMIN_USER, &Secret::new("pw-for-golden"), 40120));
}

#[test]
fn admins_shape_matches_txadmin_validation() {
    // Mirrors AdminStore.loadAdminsFile's structure test (txAdmin 8.1.2).
    for (seed, tmp) in [(MasterSeed::Cfx(cfg().master.unwrap()), true), (MasterSeed::Local { username: "kora-admin".into(), password: Secret::new("secret-pw") }, false)] {
        let v: Value = serde_json::from_str(&admins_json(&seed, HASH, tmp).unwrap()).unwrap();
        let a = v.as_array().unwrap();
        assert_eq!(a.len(), 1);
        assert!(a[0]["name"].as_str().unwrap().len() >= 3);
        assert_eq!(a[0]["master"], true);
        assert!(a[0]["password_hash"].as_str().unwrap().starts_with("$2"));
        assert!(a[0]["permissions"].is_array());
        for (_, p) in a[0]["providers"].as_object().unwrap() {
            assert!(p["id"].as_str().unwrap().len() >= 3 && p["identifier"].as_str().unwrap().len() >= 3 && p["data"].is_object());
        }
        assert_eq!(a.iter().filter(|x| x["master"] == true).count(), 1);
    }
    assert!(admins_json(&MasterSeed::Cfx(cfg().master.unwrap()), "plaintext", false).is_err(), "hash required");
    assert!(admins_json(&MasterSeed::Local { username: "ab".into(), password: Secret::new("x") }, HASH, false).is_err());
    assert!(admins_json(&MasterSeed::Local { username: "bad\nname".into(), password: Secret::new("x") }, HASH, false).is_err());
}

#[test]
fn write_admins_is_real_bcrypt_and_never_overwrites() {
    let d = tempfile::tempdir().unwrap();
    let pw = Secret::new(random_token(20).unwrap());
    assert_eq!(pw.expose().len(), 20);
    let seed = MasterSeed::Local { username: LOCAL_ADMIN_USER.into(), password: pw.clone() };
    assert!(write_admins(d.path(), &seed).unwrap());
    let v: Value = serde_json::from_slice(&fs::read(d.path().join("admins.json")).unwrap()).unwrap();
    let h = v[0]["password_hash"].as_str().unwrap();
    assert!(bcrypt::verify(pw.expose(), h).unwrap());
    assert!(v[0].get("password_temporary").is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(d.path().join("admins.json")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let before = fs::read(d.path().join("admins.json")).unwrap();
    assert!(!write_admins(d.path(), &MasterSeed::Cfx(cfg().master.unwrap())).unwrap());
    assert_eq!(before, fs::read(d.path().join("admins.json")).unwrap(), "existing admins.json untouched");
    // identity seed: temporary random hash, provider recorded
    let d2 = tempfile::tempdir().unwrap();
    assert!(write_admins(d2.path(), &MasterSeed::Cfx(cfg().master.unwrap())).unwrap());
    let v: Value = serde_json::from_slice(&fs::read(d2.path().join("admins.json")).unwrap()).unwrap();
    assert_eq!(v[0]["providers"]["citizenfx"]["identifier"], "fivem:1234567");
    assert_eq!(v[0]["password_temporary"], true);
}

#[test]
fn random_tokens_differ_and_use_alphabet() {
    let (a, b) = (random_token(24).unwrap(), random_token(24).unwrap());
    assert_ne!(a, b);
    assert!(a.bytes().all(|c| c.is_ascii_alphanumeric()));
}

#[test]
fn profile_merge() {
    let d = tempfile::tempdir().unwrap();
    let tx = d.path().join("txData");
    fs::create_dir_all(tx.join("default")).unwrap();
    fs::write(tx.join("default/config.json"), r#"{"version":1,"discordBot":{"x":1},"server":{"keep":true,"autoStart":false}}"#).unwrap();
    let dir = write_profile(&tx, "default", Path::new("/srv/server-data"), "server.cfg").unwrap();
    let v: Value = serde_json::from_slice(&fs::read(dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(v["version"], 2);
    assert_eq!(v["discordBot"]["x"], 1);
    assert_eq!(v["server"]["keep"], true);
    assert_eq!(v["server"]["autoStart"], true);
    assert_eq!(v["server"]["dataPath"], "/srv/server-data");
    assert!(!tx.join("default/data").exists() && !tx.join("admins.json").exists());
    assert!(write_profile(&tx, "../x", Path::new("/s"), "server.cfg").is_err());
}

#[test]
fn env() {
    let e = txadmin_env(Path::new("/d"), 40120);
    assert!(e.contains(&("TXHOST_TXA_PORT".into(), "40120".into())));
    assert!(e.contains(&("TXHOST_GAME_NAME".into(), "fivem".into())));
}

#[test]
fn cfg_comments_have_no_semicolon() {
    // FXServer splits a cfg line at ';' even inside a '#' comment ("No such command never.").
    let f = render(&cfg()).unwrap();
    for (n, s) in [("server", f.server_cfg), ("secrets", f.secrets_cfg), ("permissions", f.permissions_cfg)] {
        for l in s.lines().filter(|l| l.trim_start().starts_with('#')) {
            assert!(!l.contains(';'), "{n}.cfg comment contains ';': {l}");
        }
    }
}

#[test]
fn secret_acl_drops_inheritance_and_names_only_the_owner_admins_and_system() {
    let a = secret_acl_args(Path::new("C:\\kora\\secrets.cfg"), "PC\\alice");
    assert_eq!(a[0], "C:\\kora\\secrets.cfg");
    assert_eq!(a[1], "/inheritance:r");
    assert!(a.contains(&"PC\\alice:(F)".to_string()));
    assert!(a.contains(&"*S-1-5-18:(F)".to_string()) && a.contains(&"*S-1-5-32-544:(F)".to_string()));
    assert!(!a.iter().any(|x| x.contains("Users") || x.contains("Everyone") || x.contains("S-1-1-0") || x.contains("S-1-5-32-545")));
}

#[cfg(unix)]
#[test]
fn secret_files_stay_0600_on_unix() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    write_file(&d.path().join("secrets.cfg"), "x", true).unwrap();
    assert_eq!(std::fs::metadata(d.path().join("secrets.cfg")).unwrap().permissions().mode() & 0o777, 0o600);
}
