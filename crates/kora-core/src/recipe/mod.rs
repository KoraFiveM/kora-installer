//! The txAdmin recipe (`txAdminRecipe/recipe.yaml`) as the list of what Kora can install.
//!
//! Each resource is one block of `# @kora key: value` comment lines followed by exactly one
//! `download_github` task, either live (the resource is installed by a txAdmin deploy) or fully
//! commented out (`# - action: ...`, offered but off). The format is strictly regular, so a line
//! scanner reads it; there is deliberately no YAML dependency. The recipe repository validates the
//! same file with a real YAML parser, so the two views cannot drift apart.
//!
//! Keys: `id`, `kind` (`core|default|optional|dev`), `group`, `description` (required);
//! `dependsOn`, `conflictsWith` (`[a, b]`), `requires` (free text; `private` hides the block).
//! `section` titles the group of blocks it starts and is ignored here. Unknown keys are an error: a typo must not vanish.
//! A block is the metadata lines followed at once by one task; a blank line (or anything that is not part of
//! the block) ends it. Commented blocks have `# ` in front of every task line: removing it gives the live block.

use std::collections::HashSet;

/// Public recipe location (read straight from GitHub, like the catalog).
pub const RECIPE_URL: &str = "https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe/main/recipe.yaml";

/// A fixed copy of the recipe for tests only (and other crates' tests through the `fake` feature).
/// It is never compiled into the installer, which always reads [`RECIPE_URL`].
#[cfg(any(test, feature = "fake"))]
pub const EMBEDDED_SNAPSHOT: &str = include_str!("../../assets/recipe.yaml");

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeResource {
    pub id: String,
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

#[derive(Default)]
struct Block {
    start: usize,
    meta: Vec<(String, String)>,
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
    let (group, description) = (need("group")?.to_string(), need("description")?.to_string());
    let src = b.src.as_deref().ok_or_else(|| err(format!("{id}: no download_github src")))?;
    let repo = repo_of(src).ok_or_else(|| err(format!("{id}: src '{src}' is not a https://github.com/<owner>/<repo> URL")))?;
    let git_ref = b.git_ref.clone().ok_or_else(|| err(format!("{id}: no ref")))?;
    let dest = b.dest.clone().ok_or_else(|| err(format!("{id}: no dest")))?;
    if !dest.starts_with("./resources/") || dest.contains("..") {
        return Err(err(format!("{id}: dest '{dest}' must be inside ./resources/")));
    }
    Ok(RecipeResource {
        kind,
        group,
        description,
        depends_on: b.get("dependsOn").map(list).unwrap_or_default(),
        conflicts_with: b.get("conflictsWith").map(list).unwrap_or_default(),
        requires: b.get("requires").map(str::to_string),
        repo,
        git_ref,
        subpath: b.subpath.clone(),
        dest,
        active: b.active,
        id,
    })
}

const KEYS: [&str; 8] = ["id", "kind", "group", "description", "dependsOn", "conflictsWith", "requires", "section"];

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

    #[cfg(any(test, feature = "fake"))]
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
        assert_eq!(ids, ["kora-theme", "kora-lib", "kora-core", "bob74-ipl", "ox-lib", "kora-bridge", "kora-qa"]);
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
        // Every live and commented block survives the "everything live" view too.
        assert_eq!(Recipe::parse(&uncomment_all(EMBEDDED_SNAPSHOT)).unwrap().resources.len(), r.resources.len());
    }
}
