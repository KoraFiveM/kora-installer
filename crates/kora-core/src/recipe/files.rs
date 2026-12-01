//! The four files the installer takes from the txAdmin recipe repository: `recipe.yaml`, `server.cfg`,
//! `permissions.cfg` and `kora.sql`, all read at one ref ([`super::RECIPE_REF`]).
//!
//! A copy of the four files at that ref is compiled in (`assets/recipe/`). It is used only when GitHub cannot be
//! reached and nothing else was asked for; it is byte-identical to the files at the pinned commit
//! (`scripts/update-recipe-snapshot.sh --check`), so it is the same recipe, not an older one.

use super::{RECIPE_BASE_URL, RECIPE_REF, RECIPE_REF_ENV};
use crate::catalog::CatalogSource;
use std::path::Path;

pub const RECIPE_YAML: &str = "recipe.yaml";
pub const SERVER_CFG: &str = "server.cfg";
pub const PERMISSIONS_CFG: &str = "permissions.cfg";
pub const KORA_SQL: &str = "kora.sql";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeFiles {
    pub recipe: String,
    pub server_cfg: String,
    pub permissions_cfg: String,
    pub kora_sql: String,
}

/// Where the files are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// A `https://` folder URL or a local folder; the file names are appended.
    pub base: String,
    /// The bundled copy may stand in when the files cannot be fetched: only for the pinned ref.
    pub fallback: bool,
}

pub fn file_url(base: &str, name: &str) -> String {
    format!("{}/{name}", base.trim_end_matches('/'))
}

fn base_for_ref(git_ref: &str) -> String {
    format!("{RECIPE_BASE_URL}/{git_ref}")
}

/// The pinned ref, or `KORA_RECIPE_REF` when it is set.
pub fn source_base() -> Source {
    source_for(std::env::var(RECIPE_REF_ENV).ok().as_deref())
}

fn source_for(env_ref: Option<&str>) -> Source {
    match env_ref.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => Source { base: base_for_ref(r), fallback: false },
        None => Source { base: base_for_ref(RECIPE_REF), fallback: true },
    }
}

/// The folder a `--catalog` recipe URL or path sits in: its siblings are the other three files.
pub fn base_of_recipe(location: &str) -> String {
    match location.rsplit_once(['/', '\\']) {
        Some((dir, _)) if !dir.is_empty() => dir.to_string(),
        Some(_) => "/".to_string(),
        None => ".".to_string(),
    }
}

fn is_url(base: &str) -> bool {
    base.starts_with("https://") || base.starts_with("http://")
}

fn read_one(src: &dyn CatalogSource, base: &str, name: &str) -> Result<String, String> {
    if is_url(base) {
        src.fetch(&file_url(base, name)).map_err(|e| format!("{name}: {e}"))
    } else {
        std::fs::read_to_string(Path::new(base).join(name)).map_err(|e| format!("{name}: {e}"))
    }
}

impl RecipeFiles {
    /// The copy built into the installer.
    pub fn bundled() -> RecipeFiles {
        RecipeFiles {
            recipe: super::EMBEDDED_SNAPSHOT.to_string(),
            server_cfg: include_str!("../../assets/recipe/server.cfg").to_string(),
            permissions_cfg: include_str!("../../assets/recipe/permissions.cfg").to_string(),
            kora_sql: include_str!("../../assets/recipe/kora.sql").to_string(),
        }
    }

    /// All four files from `base` (a folder URL or a local folder). Any missing file is an error.
    pub fn fetch(src: &dyn CatalogSource, base: &str) -> Result<RecipeFiles, String> {
        Ok(RecipeFiles {
            recipe: read_one(src, base, RECIPE_YAML)?,
            server_cfg: read_one(src, base, SERVER_CFG)?,
            permissions_cfg: read_one(src, base, PERMISSIONS_CFG)?,
            kora_sql: read_one(src, base, KORA_SQL)?,
        })
    }
}

/// The files for an install: from `override_recipe` (a `--catalog` URL or path to a `recipe.yaml`; its folder holds
/// the other three), else the pinned ref. Returns a note when the bundled copy was used.
pub fn load(src: &dyn CatalogSource, override_recipe: Option<&str>) -> Result<(RecipeFiles, Option<String>), String> {
    if let Some(loc) = override_recipe {
        return Ok((RecipeFiles::fetch(src, &base_of_recipe(loc))?, None));
    }
    let s = source_base();
    match RecipeFiles::fetch(src, &s.base) {
        Ok(f) => Ok((f, None)),
        Err(e) if s.fallback => {
            Ok((RecipeFiles::bundled(), Some(format!("Could not read the Kora recipe from GitHub ({e}); using the copy built into this installer (txAdminRecipe {}).", &RECIPE_REF[..12]))))
        }
        Err(e) => Err(e),
    }
}

/// Only `recipe.yaml` (the resource list), with the same fallback as [`load`]. For commands that never write a config.
pub fn load_recipe_text(src: &dyn CatalogSource) -> Result<String, String> {
    let s = source_base();
    match read_one(src, &s.base, RECIPE_YAML) {
        Ok(t) => Ok(t),
        Err(_) if s.fallback => Ok(super::EMBEDDED_SNAPSHOT.to_string()),
        Err(e) => Err(e),
    }
}

/// Only `kora.sql`, with the same fallback as [`load`]. For commands that create a database without a full install.
pub fn load_kora_sql(src: &dyn CatalogSource) -> Result<String, String> {
    let s = source_base();
    match read_one(src, &s.base, KORA_SQL) {
        Ok(t) => Ok(t),
        Err(_) if s.fallback => Ok(RecipeFiles::bundled().kora_sql),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake(RefCell<Vec<String>>, bool);
    impl CatalogSource for Fake {
        fn fetch(&self, url: &str) -> Result<String, String> {
            self.0.borrow_mut().push(url.to_string());
            if self.1 {
                Ok(format!("body of {url}"))
            } else {
                Err("offline".into())
            }
        }
    }

    #[test]
    fn default_source_is_the_pinned_commit() {
        let s = source_for(None);
        assert_eq!(s.base, format!("https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe/{RECIPE_REF}"));
        assert!(s.fallback);
        let s = source_for(Some(" main "));
        assert_eq!(s.base, "https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe/main");
        assert!(!s.fallback, "a ref chosen on purpose never falls back to the bundled copy");
        assert!(source_for(Some("  ")).fallback);
    }

    #[test]
    fn recipe_ref_is_a_full_commit_and_matches_the_bundled_copy() {
        assert!(RECIPE_REF.len() == 40 && RECIPE_REF.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(include_str!("../../assets/recipe/REF").trim(), RECIPE_REF, "run scripts/update-recipe-snapshot.sh");
    }

    #[test]
    fn fetches_the_four_files_from_one_base() {
        let f = Fake(RefCell::default(), true);
        let (files, note) = load(&f, None).unwrap();
        assert!(note.is_none());
        let urls = f.0.borrow();
        let want: Vec<String> =
            ["recipe.yaml", "server.cfg", "permissions.cfg", "kora.sql"].iter().map(|n| format!("https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe/{RECIPE_REF}/{n}")).collect();
        assert_eq!(*urls, want);
        assert!(files.kora_sql.ends_with("kora.sql"));
    }

    #[test]
    fn offline_uses_the_bundled_copy_and_says_so() {
        let (files, note) = load(&Fake(RefCell::default(), false), None).unwrap();
        assert_eq!(files, RecipeFiles::bundled());
        assert!(note.unwrap().contains(&RECIPE_REF[..12]));
    }

    #[test]
    fn an_explicit_recipe_never_falls_back() {
        let f = Fake(RefCell::default(), false);
        assert!(load(&f, Some("https://example.test/r/recipe.yaml")).is_err());
        assert_eq!(f.0.borrow()[0], "https://example.test/r/recipe.yaml");
        let ok = Fake(RefCell::default(), true);
        load(&ok, Some("https://example.test/r/recipe.yaml")).unwrap();
        assert_eq!(ok.0.borrow()[3], "https://example.test/r/kora.sql");
    }

    #[test]
    fn local_folder_override() {
        let d = tempfile::tempdir().unwrap();
        let b = RecipeFiles::bundled();
        for (n, t) in [(RECIPE_YAML, &b.recipe), (SERVER_CFG, &b.server_cfg), (PERMISSIONS_CFG, &b.permissions_cfg), (KORA_SQL, &b.kora_sql)] {
            std::fs::write(d.path().join(n), t).unwrap();
        }
        let (f, _) = load(&Fake(RefCell::default(), false), Some(d.path().join("recipe.yaml").to_str().unwrap())).unwrap();
        assert_eq!(f, b);
        std::fs::remove_file(d.path().join(KORA_SQL)).unwrap();
        assert!(load(&Fake(RefCell::default(), false), Some(d.path().join("recipe.yaml").to_str().unwrap())).unwrap_err().contains("kora.sql"));
    }

    #[test]
    fn base_of_recipe_cuts_the_file_name() {
        assert_eq!(base_of_recipe("https://h/x/recipe.yaml"), "https://h/x");
        assert_eq!(base_of_recipe("/tmp/r/recipe.yaml"), "/tmp/r");
        assert_eq!(base_of_recipe("recipe.yaml"), ".");
        assert_eq!(base_of_recipe("C:\\r\\recipe.yaml"), "C:\\r");
    }
}
