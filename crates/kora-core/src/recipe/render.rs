//! Text transforms the installer applies to the recipe's `server.cfg`, `permissions.cfg` and `kora.sql`.
//! Nothing here knows what a Kora resource is: the files stay the recipe's, the installer only fills the
//! txAdmin placeholders (`{{name}}`) and uncomments lines the user asked for.

/// Placeholders whose value is a secret. A line holding one is not written to `server.cfg`: it goes to
/// `secrets.cfg`, and `server.cfg` runs `exec secrets.cfg` in its place.
pub const SECRET_PLACEHOLDERS: [&str; 3] = ["svLicense", "dbConnectionString", "dbPassword"];

pub fn is_secret_line(line: &str) -> bool {
    SECRET_PLACEHOLDERS.iter().any(|p| line.contains(&format!("{{{{{p}}}}}")))
}

/// `text` with every `{{name}}` replaced by `value(name)`. A placeholder `value` does not know is an error, so a
/// new placeholder in the recipe stops the install instead of reaching a config file.
pub fn fill(text: &str, value: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("unterminated placeholder near {:?}", &rest[start..rest.len().min(start + 24)]));
        };
        let name = after[..end].trim();
        match value(name) {
            Some(v) => out.push_str(&v),
            None => return Err(format!("the recipe uses the placeholder {{{{{name}}}}}, which this installer does not know")),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The argument of an `ensure` line that is switched off by a leading `#` (`# ensure [bridges]` -> `[bridges]`).
fn commented_ensure(line: &str) -> Option<&str> {
    let body = line.trim_start().strip_prefix('#')?.trim_start();
    let mut w = body.split_whitespace();
    if w.next()? != "ensure" {
        return None;
    }
    let name = w.next()?;
    // `# ensure spawnmanager  (prose)` and `#ensure` followed by more words are comments, not switched-off lines.
    w.next().is_none().then_some(name)
}

/// `cfg` with each commented `ensure <name>` line for a name in `folders` turned back into `ensure <name>`.
pub fn enable_ensure_lines(cfg: &str, folders: &[String]) -> String {
    let mut out = String::with_capacity(cfg.len());
    for line in cfg.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        match commented_ensure(body) {
            Some(name) if folders.iter().any(|f| f == name) => {
                out.push_str(&format!("ensure {name}"));
                out.push_str(&line[body.len()..]);
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// The resource a switched-off `add_filesystem_permission <writer> write <resource>` line grants to
/// (`#add_filesystem_permission kora_lib write qbx_core` -> `qbx_core`).
fn commented_grant(line: &str) -> Option<&str> {
    let body = line.trim_start().strip_prefix('#')?.trim_start();
    let mut w = body.split_whitespace();
    if w.next()? != "add_filesystem_permission" {
        return None;
    }
    let (_writer, access, resource) = (w.next()?, w.next()?, w.next()?);
    (access == "write" && w.next().is_none()).then_some(resource)
}

/// `cfg` with each commented `add_filesystem_permission <writer> write <resource>` line for a resource in `installed`
/// turned back into a live line. The recipe keeps these lines off for its optional resources; kora_lib needs the grant
/// to patch their `@ox_lib`, `@qb-core` and `@PolyZone` includes.
pub fn enable_grant_lines(cfg: &str, installed: &[String]) -> String {
    let mut out = String::with_capacity(cfg.len());
    for line in cfg.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        match commented_grant(body) {
            Some(res) if installed.iter().any(|i| i == res) => {
                out.push_str(body.trim_start().strip_prefix('#').unwrap_or(body).trim_start());
                out.push_str(&line[body.len()..]);
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// The recipe block of `id` with its comment markers removed from every line but the `# @kora` ones: the text
/// txAdmin would deploy for it (the rule in txAdminRecipe/README.md). `None` when `recipe` has no block with that
/// id. A block that is already live is returned unchanged. Blocks are separated by a blank line.
#[cfg(test)]
pub fn enabled_block(recipe: &str, id: &str) -> Option<String> {
    let want = format!("# @kora id: {id}");
    let mut block: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in recipe.lines() {
        if line.trim().is_empty() {
            if inside {
                break;
            }
            block.clear();
            continue;
        }
        block.push(line);
        if line.trim_end() == want {
            inside = true;
        }
    }
    if !inside {
        return None;
    }
    let mut out = String::new();
    for l in block {
        if l.starts_with("# @kora ") {
            out.push_str(l);
        } else {
            out.push_str(l.strip_prefix("# ").unwrap_or(l));
        }
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vals(n: &str) -> Option<String> {
        match n {
            "a" => Some("1".into()),
            "serverEndpoints" => Some("x\ny".into()),
            _ => None,
        }
    }

    #[test]
    fn fill_replaces_known_and_rejects_unknown() {
        assert_eq!(fill("v {{a}} {{ a }}\n{{serverEndpoints}}\n", &vals).unwrap(), "v 1 1\nx\ny\n");
        assert!(fill("{{nope}}", &vals).unwrap_err().contains("{{nope}}"));
        assert!(fill("{{a", &vals).is_err());
        assert_eq!(fill("no placeholders {single}", &vals).unwrap(), "no placeholders {single}");
    }

    #[test]
    fn secret_lines() {
        assert!(is_secret_line("sv_licenseKey \"{{svLicense}}\""));
        assert!(!is_secret_line("sv_maxclients {{maxClients}}"));
    }

    #[test]
    fn enables_only_switched_off_ensure_lines_of_wanted_folders() {
        let cfg = "ensure [kora]\n# ensure [bridges]\n#ensure [creators]\n# ensure spawnmanager\n# ensure [bridges] and prose\n# Uncomment ensure [bridges]\n";
        let got = enable_ensure_lines(cfg, &["[bridges]".into(), "[creators]".into()]);
        assert_eq!(got, "ensure [kora]\nensure [bridges]\nensure [creators]\n# ensure spawnmanager\n# ensure [bridges] and prose\n# Uncomment ensure [bridges]\n");
        assert_eq!(enable_ensure_lines("# ensure [bridges]\r\n", &["[bridges]".into()]), "ensure [bridges]\r\n");
    }

    #[test]
    fn enables_only_switched_off_grants_of_installed_resources() {
        let cfg = "add_filesystem_permission kora_lib write kora_lib\n#add_filesystem_permission kora_lib write qbx_core\n# add_filesystem_permission kora_lib write community_bridge\n# Add a line for every extra resource\n#add_filesystem_permission kora_lib write other extra\n";
        let got = enable_grant_lines(cfg, &["qbx_core".into(), "community_bridge".into(), "other".into()]);
        assert_eq!(got, "add_filesystem_permission kora_lib write kora_lib\nadd_filesystem_permission kora_lib write qbx_core\nadd_filesystem_permission kora_lib write community_bridge\n# Add a line for every extra resource\n#add_filesystem_permission kora_lib write other extra\n");
        assert_eq!(enable_grant_lines(cfg, &[]), cfg);
    }

    #[test]
    fn enabling_a_block_gives_the_live_resource_for_every_block_of_the_recipe() {
        use crate::recipe::{Recipe, EMBEDDED_SNAPSHOT};
        let recipe = Recipe::embedded();
        assert!(recipe.resources.iter().any(|r| !r.active), "the recipe has switched-off blocks");
        let all: Vec<String> = recipe.resources.iter().map(|r| enabled_block(EMBEDDED_SNAPSHOT, &r.id).unwrap()).collect();
        let live = Recipe::parse(&all.join("\n")).unwrap();
        assert_eq!(live.resources.len(), recipe.resources.len());
        for (l, r) in live.resources.iter().zip(&recipe.resources) {
            assert!(l.active, "{} is live once enabled", r.id);
            assert_eq!((&l.id, &l.repo, &l.git_ref, &l.dest, &l.releases), (&r.id, &r.repo, &r.git_ref, &r.dest, &r.releases));
        }
    }

    #[test]
    fn enabled_block_uncomments_everything_but_the_metadata() {
        let recipe = "tasks:\n\n# @kora id: a\n# @kora kind: core\n- action: download_github\n  src: s\n\n# @kora id: b\n# @kora kind: optional\n# - action: download_github\n#   src: https://github.com/o/r\n#   dest: ./resources/[x]/r\n\n# @kora id: c\n";
        assert_eq!(enabled_block(recipe, "b").unwrap(), "# @kora id: b\n# @kora kind: optional\n- action: download_github\n  src: https://github.com/o/r\n  dest: ./resources/[x]/r\n");
        assert_eq!(enabled_block(recipe, "a").unwrap(), "# @kora id: a\n# @kora kind: core\n- action: download_github\n  src: s\n");
        assert!(enabled_block(recipe, "zzz").is_none());
    }
}
