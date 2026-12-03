//! The txAdmin recipe (`txAdminRecipe/recipe.yaml`) as the list of what Kora can install.
//!
//! Each resource is one block of `# @kora key: value` comment lines followed by exactly one
//! `download_github` task, either live (the resource is installed by a txAdmin deploy) or fully
//! commented out (`# - action: ...`, offered but off). The format is strictly regular, so a line
//! scanner reads it; there is deliberately no YAML dependency. The recipe repository validates the
//! same file with a real YAML parser, so the two views cannot drift apart.
//!
//! Keys: `id`, `kind` (`core|default|optional|dev`), `group`, `description` (required);
//! `dependsOn`, `conflictsWith` (`[a, b]`), `requires` (free text; `private` hides the block), `title`
//! (default: the id with each `-` word capitalised), `docsPath`, `entryPage` (needs `docsPath`) and the
//! repeatable `release: <version> <tag or -> <40-hex commit> [docsPath=<p>] [entryPage=<p>]`, newest
//! first (the first is the latest release; it pins production installs).
//! `section` titles the group of blocks it starts and is ignored here. Unknown keys are an error: a typo must not vanish.
//! A block is the metadata lines followed at once by one task; a blank line (or anything that is not part of
//! the block) ends it. Commented blocks have `# ` in front of every task line: removing it gives the live block.

use std::collections::HashSet;

pub mod files;
pub mod render;

/// The txAdminRecipe commit the installer reads `recipe.yaml`, `server.cfg`, `permissions.cfg` and `kora.sql` from.
/// Always a full commit hash. Change it with `scripts/update-recipe-snapshot.sh <ref>`, which also refreshes the
/// bundled copy in `assets/recipe/`.
pub const RECIPE_REF: &str = "cee13b00684e4b10e07a2c2645f84c5ff81f5098";

/// Where the recipe files are read from: `https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe/<RECIPE_REF>`.
pub const RECIPE_BASE_URL: &str = "https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe";

/// Environment variable that replaces [`RECIPE_REF`] (any branch, tag or commit) for one run, for testing a recipe
/// change before it is pinned. A set value also turns the bundled fallback off.
pub const RECIPE_REF_ENV: &str = "KORA_RECIPE_REF";

/// The bundled copy of `recipe.yaml`: the same bytes as [`RECIPE_REF`] has (a test and CI check it). Used by tests,
/// by the offline fallback in [`files`], and by other crates' tests through the `fake` feature.
pub const EMBEDDED_SNAPSHOT: &str = include_str!("../../assets/recipe/recipe.yaml");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeKind {
    /// Always installed, cannot be unticked.
    Core,
    /// Installed by default, may be unticked.
    Default,
    /// Off by default.
    Optional,
    /// Development servers only.
    Dev,
}

/// One `# @kora release:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeRelease {
    pub version: String,
    /// Empty when the recipe wrote `-` (pinned by commit only).
    pub tag: String,
    pub commit: String,
    pub docs_path: Option<String>,
    pub entry_page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeResource {
    pub id: String,
    /// Explicit `@kora title`, else derived from the id ([`derive_title`]).
    pub title: String,
    pub docs_path: Option<String>,
    pub entry_page: Option<String>,
    /// Newest first; the first entry is the latest release.
    pub releases: Vec<RecipeRelease>,
    pub kind: RecipeKind,
    pub group: String,
    pub description: String,
    pub depends_on: Vec<String>,
    pub conflicts_with: Vec<String>,
    pub requires: Option<String>,
    /// `owner/repo` of the `download_github` source.
    pub repo: String,
    pub git_ref: String,
    /// Folder of the repository that holds the resource, when it is not the repository root.
    pub subpath: Option<String>,
    /// The task's `dest`, e.g. `./resources/[kora]/kora_lib`.
    pub dest: String,
    /// The task is live in the recipe (not commented out).
    pub active: bool,
}

impl RecipeResource {
    /// Folder relative to the server's `resources/` dir (`[kora]/kora_lib`).
    pub fn path(&self) -> &str {
        let d = self.dest.trim_start_matches("./");
        d.strip_prefix("resources/").unwrap_or(d)
    }

    /// Private repositories cannot be cloned by users; their blocks are listed for the owners only.
    pub fn is_private(&self) -> bool {
        self.requires.as_deref().is_some_and(|r| r.trim().eq_ignore_ascii_case("private"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recipe {
    pub resources: Vec<RecipeResource>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("recipe line {line}: {msg}")]
pub struct RecipeError {
    pub line: usize,
    pub msg: String,
}

/// `kora-lib` -> `Kora Lib`.
pub fn derive_title(id: &str) -> String {
    id.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_release(v: &str) -> Result<RecipeRelease, String> {
    let mut p = v.split_whitespace();
    let (Some(version), Some(tag), Some(commit)) = (p.next(), p.next(), p.next()) else {
        return Err(format!("release '{v}' must be '<version> <tag or -> <40-hex commit>'"));
    };
    if commit.len() != 40 || !commit.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(format!("release {version}: '{commit}' is not a 40-character lowercase hex commit"));
    }
    let mut r = RecipeRelease { version: version.to_string(), tag: if tag == "-" { String::new() } else { tag.to_string() }, commit: commit.to_string(), docs_path: None, entry_page: None };
    for extra in p {
        match extra.split_once('=') {
            Some(("docsPath", x)) if !x.is_empty() => r.docs_path = Some(x.to_string()),
            Some(("entryPage", x)) if !x.is_empty() => r.entry_page = Some(x.to_string()),
            _ => return Err(format!("release {version}: unexpected '{extra}' (only docsPath=<p> and entryPage=<p>)")),
        }
    }
    Ok(r)
}

#[derive(Default)]
struct Block {
    start: usize,
    meta: Vec<(String, String)>,
    releases: Vec<RecipeRelease>,
    src: Option<String>,
    git_ref: Option<String>,
    subpath: Option<String>,
    dest: Option<String>,
    active: bool,
    in_task: bool,
}

impl Block {
    fn get(&self, k: &str) -> Option<&str> {
        self.meta.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
    }
}

fn list(v: &str) -> Vec<String> {
    let inner = v.trim().strip_prefix('[').map_or(v, |r| r.split(']').next().unwrap_or(r));
    inner.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// `ox_lib` / `ox-lib` is `kora-lib` (kora_lib provides ox_lib; the recipe has no ox-lib block).
/// Duplicates and a self-reference created by the alias are dropped.
fn alias_ox_lib(own: &str, ids: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in ids {
        let i = if matches!(i.to_ascii_lowercase().replace('_', "-").as_str(), "ox-lib") { "kora-lib".to_string() } else { i };
        if i != own && !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

fn repo_of(src: &str) -> Option<String> {
    let rest = src.strip_prefix("https://github.com/")?.trim_end_matches('/').trim_end_matches(".git");
    let mut p = rest.split('/');
    match (p.next(), p.next(), p.next()) {
        (Some(o), Some(r), None) if !o.is_empty() && !r.is_empty() => Some(format!("{o}/{r}")),
        _ => None,
    }
}

fn finish(b: Block) -> Result<RecipeResource, RecipeError> {
    let err = |msg: String| RecipeError { line: b.start, msg };
    let need = |k: &str| b.get(k).filter(|v| !v.is_empty()).ok_or_else(|| err(format!("block is missing '@kora {k}'")));
    let id = need("id")?.to_string();
    let kind = match need("kind")? {
        "core" => RecipeKind::Core,
        "default" => RecipeKind::Default,
        "optional" => RecipeKind::Optional,
        "dev" => RecipeKind::Dev,
        other => return Err(err(format!("{id}: unknown kind '{other}' (core, default, optional or dev)"))),
    };
    let title = b.get("title").map(str::to_string).filter(|t| !t.is_empty()).unwrap_or_else(|| derive_title(&id));
    let docs_path = b.get("docsPath").filter(|v| !v.is_empty()).map(str::to_string);
    let entry_page = b.get("entryPage").filter(|v| !v.is_empty()).map(str::to_string);
    if entry_page.is_some() && docs_path.is_none() {
        return Err(err(format!("{id}: '@kora entryPage' needs '@kora docsPath'")));
    }
    let mut versions = HashSet::new();
    if let Some(r) = b.releases.iter().find(|r| !versions.insert(r.version.as_str())) {
        return Err(err(format!("{id}: release {} is listed twice", r.version)));
    }
    let (group, description) = (need("group")?.to_string(), need("description")?.to_string());
    let src = b.src.as_deref().ok_or_else(|| err(format!("{id}: no download_github src")))?;
    let repo = repo_of(src).ok_or_else(|| err(format!("{id}: src '{src}' is not a https://github.com/<owner>/<repo> URL")))?;
    let git_ref = b.git_ref.clone().ok_or_else(|| err(format!("{id}: no ref")))?;
    let dest = b.dest.clone().ok_or_else(|| err(format!("{id}: no dest")))?;
    if !dest.starts_with("./resources/") || dest.contains("..") {
        return Err(err(format!("{id}: dest '{dest}' must be inside ./resources/")));
    }
    Ok(RecipeResource {
        title,
        docs_path,
        entry_page,
        releases: b.releases.clone(),
        kind,
        group,
        description,
        depends_on: alias_ox_lib(&id, b.get("dependsOn").map(list).unwrap_or_default()),
        conflicts_with: alias_ox_lib(&id, b.get("conflictsWith").map(list).unwrap_or_default()),
        requires: b.get("requires").map(str::to_string),
        repo,
        git_ref,
        subpath: b.subpath.clone(),
        dest,
        active: b.active,
        id,
    })
}

const KEYS: [&str; 12] = ["id", "kind", "group", "description", "dependsOn", "conflictsWith", "requires", "section", "title", "docsPath", "entryPage", "release"];

impl Recipe {
    pub fn parse(text: &str) -> Result<Recipe, RecipeError> {
        let mut out: Vec<RecipeResource> = Vec::new();
        let mut cur: Option<Block> = None;
        let flush = |cur: &mut Option<Block>, out: &mut Vec<RecipeResource>| -> Result<(), RecipeError> {
            if let Some(b) = cur.take() {
                if b.get("id").is_some() || b.src.is_some() {
                    out.push(finish(b)?);
                }
            }
            Ok(())
        };
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let line = raw.trim_end();
            if let Some(meta) = line.trim_start().strip_prefix("# @kora ") {
                let (k, v) = meta.split_once(':').map_or((meta.trim(), ""), |(k, v)| (k.trim(), v.trim()));
                if !KEYS.contains(&k) {
                    return Err(RecipeError { line: n, msg: format!("unknown key '@kora {k}'") });
                }
                // A new `id` after the task started opens the next block.
                if cur.as_ref().is_some_and(|b| b.src.is_some() || b.in_task) {
                    flush(&mut cur, &mut out)?;
                }
                let b = cur.get_or_insert_with(|| Block { start: n, ..Block::default() });
                if k == "release" {
                    let r = parse_release(v).map_err(|msg| RecipeError { line: n, msg })?;
                    b.releases.push(r);
                    continue;
                }
                if b.get(k).is_some() {
                    return Err(RecipeError { line: n, msg: format!("'@kora {k}' appears twice in one block") });
                }
                b.meta.push((k.to_string(), v.to_string()));
                continue;
            }
            if line.trim().is_empty() {
                flush(&mut cur, &mut out)?;
                continue;
            }
            let Some(b) = cur.as_mut() else { continue };
            // Inside a block: a live task line, or the same line with its comment marker removed.
            let (body, commented) = match line.strip_prefix('#') {
                Some(r) => (r.strip_prefix(' ').unwrap_or(r), true),
                None => (line, false),
            };
            let t = body.trim();
            if let Some(action) = t.strip_prefix("- action:") {
                if b.in_task {
                    return Err(RecipeError { line: n, msg: "a block holds exactly one download_github task".into() });
                }
                if action.trim() != "download_github" {
                    return Err(RecipeError { line: n, msg: format!("expected download_github, found '{}'", action.trim()) });
                }
                b.in_task = true;
                b.active = !commented;
            } else if b.in_task {
                let val = |p: &str| t.strip_prefix(p).map(|v| v.trim().trim_matches(['"', '\'']).to_string());
                let field = [("src:", 0), ("ref:", 1), ("dest:", 2), ("subpath:", 3)].into_iter().find_map(|(p, i)| val(p).map(|v| (i, v)));
                let Some((which, v)) = field else {
                    // Anything else (a prose comment, the next task) ends the block.
                    flush(&mut cur, &mut out)?;
                    continue;
                };
                if commented == b.active {
                    return Err(RecipeError { line: n, msg: "a block is either all live or all commented out".into() });
                }
                match which {
                    0 => b.src = Some(v),
                    1 => b.git_ref = Some(v),
                    2 => b.dest = Some(v),
                    _ => b.subpath = Some(v),
                }
            }
            // Prose comments between metadata and the task are allowed and ignored.
        }
        flush(&mut cur, &mut out)?;
        let mut seen = HashSet::new();
        for r in &out {
            if !seen.insert(r.id.as_str()) {
                return Err(RecipeError { line: 0, msg: format!("duplicate id '{}'", r.id) });
            }
        }
        for r in &out {
            for d in r.depends_on.iter().chain(&r.conflicts_with) {
                if !out.iter().any(|o| o.id == *d) {
                    return Err(RecipeError { line: 0, msg: format!("{}: '{d}' is not a resource in this recipe", r.id) });
                }
            }
        }
        Ok(Recipe { resources: out })
    }

    pub fn embedded() -> Recipe {
        Self::parse(EMBEDDED_SNAPSHOT).expect("embedded recipe snapshot is valid (checked by a test)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/recipe.yaml");

    /// Remove the comment marker from every task line of every block: the "all blocks live" view.
    fn uncomment_all(text: &str) -> String {
        let mut in_block = false;
        let mut out = Vec::new();
        for l in text.lines() {
            if l.trim_start().starts_with("# @kora ") {
                in_block = true;
            } else if l.trim().is_empty() {
                in_block = false;
            }
            let task_line = in_block && (l.starts_with("# - action") || l.starts_with("#   "));
            out.push(if task_line { l[2..].to_string() } else { l.to_string() });
        }
        out.join("\n")
    }

    #[test]
    fn reads_every_block_of_the_fixture() {
        let r = Recipe::parse(FIXTURE).unwrap();
        let ids: Vec<_> = r.resources.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["kora-theme", "kora-lib", "kora-core", "bob74-ipl", "qb-shim", "kora-bridge", "kora-qa"]);
        let lib = &r.resources[1];
        assert_eq!((lib.kind, lib.group.as_str(), lib.active), (RecipeKind::Core, "framework", true));
        assert_eq!(lib.depends_on, ["kora-theme"]);
        assert_eq!((lib.repo.as_str(), lib.git_ref.as_str(), lib.path()), ("KoraFiveM/kora_lib", "main", "[kora]/kora_lib"));
        let ox = &r.resources[4];
        assert_eq!((ox.kind, ox.active, ox.conflicts_with.clone()), (RecipeKind::Optional, false, vec!["kora-lib".to_string()]));
        assert_eq!(r.resources[3].git_ref, "master");
        assert!(r.resources[5].is_private());
        assert_eq!(r.resources[6].kind, RecipeKind::Dev);
        assert!(r.resources[2].description.contains("colon: kept"));
    }

    #[test]
    fn uncommenting_every_block_changes_nothing_but_the_live_flag() {
        let a = Recipe::parse(FIXTURE).unwrap();
        let b = Recipe::parse(&uncomment_all(FIXTURE)).unwrap();
        assert_eq!(a.resources.len(), b.resources.len());
        assert!(b.resources.iter().all(|r| r.active), "every block is live");
        assert!(a.resources.iter().any(|r| !r.active));
        for (x, y) in a.resources.iter().zip(&b.resources) {
            assert_eq!(RecipeResource { active: true, ..x.clone() }, *y);
        }
    }

    #[test]
    fn rejects_what_would_silently_vanish() {
        let bad = |t: &str| Recipe::parse(t).unwrap_err().to_string();
        let blk = "# @kora id: a\n# @kora kind: core\n# @kora group: framework\n# @kora description: d\n- action: download_github\n  src: https://github.com/o/a\n  ref: main\n  dest: ./resources/[kora]/a\n";
        assert!(Recipe::parse(blk).is_ok());
        assert!(bad(&blk.replace("# @kora kind: core", "# @kora kidn: core")).contains("unknown key"));
        assert!(bad(&blk.replace("kind: core", "kind: sometimes")).contains("unknown kind"));
        assert!(bad(&blk.replace("# @kora description: d\n", "")).contains("missing '@kora description'"));
        assert!(bad(&blk.replace("  ref: main\n", "")).contains("no ref"));
        assert!(bad(&blk.replace("./resources/[kora]/a", "./server.cfg")).contains("inside ./resources/"));
        assert!(bad(&blk.replace("https://github.com/o/a", "https://example.com/o/a")).contains("not a https://github.com"));
        assert!(bad(&blk.replace("download_github", "move_path")).contains("expected download_github"));
        assert!(bad(&format!("{blk}\n{blk}")).contains("duplicate id"));
        assert!(bad(&blk.replace("# @kora kind: core\n", "# @kora kind: core\n# @kora dependsOn: [ghost]\n")).contains("'ghost' is not a resource"));
        assert!(bad(&blk.replace("  ref: main\n", "# ref: main\n")).contains("all live or all commented"));
    }

    fn block(extra: &str) -> String {
        format!("# @kora id: kora-lib\n# @kora kind: core\n# @kora group: framework\n# @kora description: d\n{extra}- action: download_github\n  src: https://github.com/o/a\n  ref: main\n  dest: ./resources/[kora]/a\n")
    }

    const SHA1: &str = "c5c87fbd83198b9f55d40ca8feb8e8b13f3e3bca";
    const SHA2: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn parses_releases_titles_and_docs_keys() {
        let r = Recipe::parse(&block(&format!(
            "# @kora docsPath: docs\n# @kora entryPage: index\n# @kora release: 0.2.2 v0.2.2 {SHA1} docsPath=docs/x entryPage=intro\n# @kora release: 0.2.1 - {SHA2}\n"
        )))
        .unwrap();
        let a = &r.resources[0];
        assert_eq!(a.title, "Kora Lib", "derived from the id");
        assert_eq!((a.docs_path.as_deref(), a.entry_page.as_deref()), (Some("docs"), Some("index")));
        assert_eq!(a.releases.len(), 2);
        assert_eq!(a.releases[0], RecipeRelease { version: "0.2.2".into(), tag: "v0.2.2".into(), commit: SHA1.into(), docs_path: Some("docs/x".into()), entry_page: Some("intro".into()) });
        assert_eq!((a.releases[1].tag.as_str(), a.releases[1].commit.as_str(), a.releases[1].docs_path.clone()), ("", SHA2, None), "'-' is no tag");
        assert_eq!(Recipe::parse(&block("# @kora title: Library\n")).unwrap().resources[0].title, "Library");
        assert!(Recipe::parse(&block("")).unwrap().resources[0].releases.is_empty());
        assert_eq!(derive_title("kora-hud-ui"), "Kora Hud Ui");
    }

    #[test]
    fn rejects_malformed_releases() {
        let bad = |extra: String| Recipe::parse(&block(&extra)).unwrap_err();
        let e = bad("# @kora release: 0.1.0 v0.1.0 nothex\n".into());
        assert_eq!(e.line, 5);
        assert!(e.msg.contains("40-character"), "{e}");
        assert!(bad(format!("# @kora release: 0.1.0 v0.1.0 {}\n", SHA1.to_uppercase())).msg.contains("40-character"));
        assert!(bad("# @kora release: 0.1.0\n".into()).msg.contains("must be"));
        assert!(bad(format!("# @kora release: 0.1.0 v0.1.0 {SHA1} colour=red\n")).msg.contains("unexpected"));
        let dup = bad(format!("# @kora release: 0.1.0 v0.1.0 {SHA1}\n# @kora release: 0.1.0 - {SHA2}\n"));
        assert!(dup.msg.contains("release 0.1.0 is listed twice"), "{dup}");
        assert!(bad("# @kora entryPage: index\n".into()).msg.contains("needs '@kora docsPath'"));
        // every other key still errors when repeated
        assert!(bad("# @kora title: A\n# @kora title: B\n".into()).msg.contains("appears twice"));
    }

    #[test]
    fn ox_lib_dependencies_become_kora_lib() {
        let other = block("# @kora dependsOn: [ox_lib, kora-lib, ox-lib]\n").replace("id: kora-lib", "id: other").replace("dest: ./resources/[kora]/a", "dest: ./resources/[kora]/b");
        let r = Recipe::parse(&format!("{}\n{other}", block(""))).unwrap();
        assert_eq!(r.resources[1].depends_on, ["kora-lib"]);
    }

    #[test]
    fn text_outside_blocks_is_ignored() {
        let r = Recipe::parse("$engine: 3\ntasks:\n- action: move_path\n  src: ./a\n  dest: ./b\n# a prose comment\n").unwrap();
        assert!(r.resources.is_empty());
    }

    #[test]
    fn the_embedded_snapshot_is_valid() {
        let r = Recipe::embedded();
        assert!(r.resources.iter().any(|x| x.id == "kora-lib" && x.kind != RecipeKind::Dev));
        assert!(r.resources.iter().all(|x| x.active || !x.dest.is_empty()));
        assert!(r.resources.iter().all(|x| !x.depends_on.iter().chain(&x.conflicts_with).any(|d| d == "ox-lib")));
        assert!(!r.resources.iter().any(|x| x.id == "ox-lib"));
        // Every live and commented block survives the "everything live" view too.
        assert_eq!(Recipe::parse(&uncomment_all(EMBEDDED_SNAPSHOT)).unwrap().resources.len(), r.resources.len());
    }
}
