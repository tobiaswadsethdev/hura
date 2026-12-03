//! Projects: a repository someone has decided to work on.
//!
//! A worktree is created *inside* a project rather than from a repository
//! picked afresh each time, which is the difference between a list of sessions
//! and a workspace. Picking the repository was the first question of every
//! create; making it a standing answer means the question asked when starting
//! work is the one that varies -- what this worktree is for.
//!
//! **A project is a decision, not a discovery.** `repos::discover_in` finds
//! every checkout on the machine, which is tens of them; a project is the
//! handful someone has said they are working on. That is why this is stored
//! rather than derived from the sessions that exist: a project with no
//! worktrees in it yet is the normal state of one you have just made, and
//! grouping sessions by their clone URL could never represent it.
//!
//! What it holds is a clone URL and the checkout it was named from. The URL is
//! what a sandbox clones; the path is what `Inspect` reads to say which branch
//! is checked out and what has drifted. Two projects may share a URL -- two
//! checkouts of the same repository is a normal thing to have -- which is why a
//! worktree records the project it belongs to rather than being matched back to
//! one by URL.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A repository someone is working on.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Unique, and what a worktree records to say where it belongs. Derived
    /// from the folder unless one was given.
    pub name: String,
    /// Clone URL. Every worktree in the project starts from this.
    pub repo: String,
    /// The checkout on the server this was named from, as a path.
    pub path: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub created_at: u64,
    /// What a new worktree in it starts with, over the server's own.
    #[serde(default, skip_serializing_if = "ProjectDefaults::is_empty")]
    pub defaults: ProjectDefaults,
    /// Its groups of worktrees, in the order they were made. See [`Group`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
}

/// A group of related worktrees within a project: a feature split across
/// several, or a batch of tickets worked together. Named, and only a way of
/// arranging the list; a worktree says which it is in, by
/// [`crate::session::Session::group`].
///
/// Kept with the project, on the server, so every client arranges the list
/// the same way. Whether one is folded is not: that is how much of the list
/// one window has room for, which is that window's.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Made by the client that made the group, so it can put worktrees in it
    /// before the answer comes back, and so a group a client kept for itself
    /// before the server kept them keeps the id its worktrees name.
    pub id: String,
    pub name: String,
}

/// What can be done to a project's groups.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum GroupChange {
    /// At the end of the project's. An id already there is left alone, so a
    /// client sending its own groups twice makes each once.
    Create { id: String, name: String },
    /// A blank name keeps the old one.
    Rename { id: String, name: String },
    /// The group goes; its worktrees stay, back among the project's own.
    Remove { id: String },
}

/// What a new worktree in a project starts with, over the server's config:
/// T3 Code's project defaults. Each one unset is the server's. Kept with the
/// project, on the server, so every client starting a worktree there agrees.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDefaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<crate::chat::Interface>,
    /// A git worktree on the server, as its user, rather than a sandbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchains: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<String>>,
}

impl ProjectDefaults {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A project a client is asking for.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProject {
    pub path: String,
    /// Clone URL, which the picker already knows: it is `origin` of the
    /// checkout. Sent rather than re-read so a project cannot end up pointing
    /// at a different remote from the one that was on screen.
    pub repo: String,
    /// `None` to name it after the folder.
    pub name: Option<String>,
}

fn default_path() -> PathBuf {
    crate::store::Store::default_path().with_file_name("projects.json")
}

/// Every project, in the order they were put in: oldest first until someone
/// moves one, which [`reorder`] keeps by writing the file in the new order.
pub fn list() -> Vec<Project> {
    list_at(&default_path())
}

/// As with [`crate::comments`], each of these has a twin taking the file: the
/// store lives in the config directory, and a test that had to move
/// `XDG_CONFIG_HOME` to reach it would race every other test doing the same.
pub fn list_at(path: &Path) -> Vec<Project> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn write(path: &Path, projects: &[Project]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(projects).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| format!("could not write {}: {e}", path.display()))
}

pub fn add(new: NewProject) -> Result<Vec<Project>, String> {
    add_at(&default_path(), new)
}

pub fn add_at(path: &Path, new: NewProject) -> Result<Vec<Project>, String> {
    // A checkout with no origin has nothing for a sandbox to clone. Refused
    // here rather than at the first worktree, which is a long way from the
    // decision that caused it.
    if new.repo.trim().is_empty() {
        return Err("that checkout has no origin, so nothing could be cloned from it".into());
    }
    let mut all = list_at(path);
    if let Some(existing) = all.iter().find(|p| p.path == new.path) {
        return Err(format!(
            "that folder is already the project `{}`",
            existing.name
        ));
    }

    let wanted = new
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| folder_name(&new.path));
    let name = unique(&wanted, &all);

    all.push(Project {
        name,
        repo: new.repo,
        path: new.path,
        created_at: crate::session::now_epoch(),
        defaults: ProjectDefaults::default(),
        groups: Vec::new(),
    });
    write(path, &all)?;
    Ok(all)
}

/// Forget a project. The worktrees in it are left alone: a sandbox is a real
/// thing with an agent in it, and removing one is `hura rm`'s job, said out loud.
pub fn remove(name: &str) -> Result<Vec<Project>, String> {
    remove_at(&default_path(), name)
}

pub fn remove_at(path: &Path, name: &str) -> Result<Vec<Project>, String> {
    let mut all = list_at(path);
    all.retain(|p| p.name != name);
    write(path, &all)?;
    Ok(all)
}

/// Put the projects in the order given. Any the client did not name -- one
/// made on another machine since its list was fetched -- keep their places
/// relative to each other after the named ones, and a name with no project is
/// passed over: neither is worth refusing a drag over.
pub fn reorder(names: &[String]) -> Result<Vec<Project>, String> {
    reorder_at(&default_path(), names)
}

pub fn reorder_at(path: &Path, names: &[String]) -> Result<Vec<Project>, String> {
    let mut all = list_at(path);
    all.sort_by_key(|p| {
        names
            .iter()
            .position(|n| *n == p.name)
            .unwrap_or(usize::MAX)
    });
    write(path, &all)?;
    Ok(all)
}

/// Set what a project's new worktrees start with. Blank text is unset, as a
/// field left empty in a form is.
pub fn set_defaults(name: &str, defaults: ProjectDefaults) -> Result<Vec<Project>, String> {
    set_defaults_at(&default_path(), name, defaults)
}

pub fn set_defaults_at(
    path: &Path,
    name: &str,
    mut defaults: ProjectDefaults,
) -> Result<Vec<Project>, String> {
    let blank = |v: &mut Option<String>| {
        if v.as_deref().is_some_and(|s| s.trim().is_empty()) {
            *v = None;
        }
    };
    blank(&mut defaults.policy);
    blank(&mut defaults.base);
    let mut all = list_at(path);
    let project = all
        .iter_mut()
        .find(|p| p.name == name)
        .ok_or_else(|| format!("no project named `{name}`"))?;
    project.defaults = defaults;
    write(path, &all)?;
    Ok(all)
}

/// Change one of a project's groups, and answer with the projects.
///
/// Removing one leaves its worktrees naming it; see [`Group`] for why that
/// needs no tidying.
pub fn change_group(project: &str, change: &GroupChange) -> Result<Vec<Project>, String> {
    change_group_at(&default_path(), project, change)
}

pub fn change_group_at(
    path: &Path,
    project: &str,
    change: &GroupChange,
) -> Result<Vec<Project>, String> {
    let tidy = |name: &str| name.trim().to_string();
    let mut all = list_at(path);
    let groups = &mut all
        .iter_mut()
        .find(|p| p.name == project)
        .ok_or_else(|| format!("no project named `{project}`"))?
        .groups;
    match change {
        GroupChange::Create { id, name } => {
            if id.trim().is_empty() {
                return Err("a group needs an id".into());
            }
            if !groups.iter().any(|g| g.id == *id) {
                let name = tidy(name);
                groups.push(Group {
                    id: id.clone(),
                    // A header with no name has nothing to read, so it is
                    // called what both clients called one left unnamed.
                    name: if name.is_empty() {
                        "New group".into()
                    } else {
                        name
                    },
                });
            }
        }
        GroupChange::Rename { id, name } => {
            let name = tidy(name);
            if let Some(g) = groups.iter_mut().find(|g| g.id == *id)
                && !name.is_empty()
            {
                g.name = name;
            }
        }
        GroupChange::Remove { id } => groups.retain(|g| g.id != *id),
    }
    write(path, &all)?;
    Ok(all)
}

/// The last segment of a path, as a person would say it.
fn folder_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "project".to_string())
}

/// `name`, `name-2`, `name-3` ... Two checkouts of one repository are a normal
/// thing to have, and they cannot both be called `hura`.
fn unique(wanted: &str, existing: &[Project]) -> String {
    if !existing.iter().any(|p| p.name == wanted) {
        return wanted.to_string();
    }
    (2..)
        .map(|n| format!("{wanted}-{n}"))
        .find(|candidate| !existing.iter().any(|p| &p.name == candidate))
        .unwrap_or_else(|| wanted.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hura-projects-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("projects.json")
    }

    fn draft(path: &str, repo: &str) -> NewProject {
        NewProject {
            path: path.into(),
            repo: repo.into(),
            name: None,
        }
    }

    #[test]
    fn a_project_is_named_after_its_folder_and_round_trips() {
        let store = scratch("roundtrip");
        let all = add_at(&store, draft("/home/x/dev/hura", "https://h/o/hura.git")).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "hura");
        assert_eq!(list_at(&store)[0].repo, "https://h/o/hura.git");
    }

    /// Two checkouts of one repository is a normal thing to have, and they
    /// cannot both be called `hura`.
    #[test]
    fn a_second_checkout_of_the_same_repository_gets_its_own_name() {
        let store = scratch("dupe");
        add_at(&store, draft("/a/hura", "https://h/o/hura.git")).unwrap();
        let all = add_at(&store, draft("/b/hura", "https://h/o/hura.git")).unwrap();
        assert_eq!(all[1].name, "hura-2");
    }

    /// The same folder twice is a mistake, not a second project, and saying so
    /// beats two entries that behave identically.
    #[test]
    fn the_same_folder_twice_is_refused_by_name() {
        let store = scratch("same");
        add_at(&store, draft("/a/hura", "https://h/o/hura.git")).unwrap();
        let err = add_at(&store, draft("/a/hura", "https://h/o/hura.git")).unwrap_err();
        assert!(err.contains("already the project `hura`"), "{err}");
    }

    /// A checkout with no origin cannot be cloned from, so it is refused at the
    /// decision rather than at the first worktree.
    #[test]
    fn a_checkout_with_no_origin_is_refused() {
        let store = scratch("noorigin");
        assert!(add_at(&store, draft("/a/thing", "")).is_err());
        assert!(list_at(&store).is_empty());
    }

    /// The order is the file's, so it is every client's; one the client did
    /// not know of stays behind the ones it moved, and a stale name is ignored.
    #[test]
    fn reordering_writes_the_projects_in_the_order_given() {
        let store = scratch("reorder");
        add_at(&store, draft("/a/one", "https://h/o/one.git")).unwrap();
        add_at(&store, draft("/b/two", "https://h/o/two.git")).unwrap();
        add_at(&store, draft("/c/three", "https://h/o/three.git")).unwrap();
        let names = |all: &[Project]| all.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let all = reorder_at(&store, &["three".into(), "gone".into(), "one".into()]).unwrap();
        assert_eq!(names(&all), ["three", "one", "two"]);
        assert_eq!(names(&list_at(&store)), ["three", "one", "two"]);
    }

    #[test]
    fn forgetting_a_project_leaves_the_others() {
        let store = scratch("forget");
        add_at(&store, draft("/a/one", "https://h/o/one.git")).unwrap();
        add_at(&store, draft("/b/two", "https://h/o/two.git")).unwrap();
        let all = remove_at(&store, "one").unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "two");
    }

    /// A project's defaults are kept with it, blank text is no default, and a
    /// file from before them reads as having none.
    #[test]
    fn a_projects_defaults_are_kept_and_blank_is_none() {
        let path = scratch("defaults");
        add_at(&path, draft("/srv/shop", "git@x:shop.git")).unwrap();
        let defaults = ProjectDefaults {
            policy: Some("locked-down".into()),
            base: Some("  ".into()),
            toolchains: Some(vec!["node".into()]),
            ..Default::default()
        };
        let all = set_defaults_at(&path, "shop", defaults).unwrap();
        assert_eq!(all[0].defaults.policy.as_deref(), Some("locked-down"));
        assert_eq!(all[0].defaults.base, None);
        assert_eq!(
            list_at(&path)[0].defaults.toolchains,
            Some(vec!["node".to_string()])
        );
        assert!(set_defaults_at(&path, "nope", ProjectDefaults::default()).is_err());

        let old = r#"[{"name":"a","repo":"r","path":"/p","created_at":1}]"#;
        let read: Vec<Project> = serde_json::from_str(old).unwrap();
        assert!(read[0].defaults.is_empty());
        assert!(!serde_json::to_string(&read).unwrap().contains("defaults"));
    }

    /// A group made twice -- a client sending the groups it kept for itself
    /// again -- is one group, and one renamed blank keeps its name.
    #[test]
    fn groups_are_made_once_renamed_and_removed() {
        let store = scratch("groups");
        add_at(&store, draft("/a/one", "https://h/o/one.git")).unwrap();
        let create = |id: &str, name: &str| GroupChange::Create {
            id: id.into(),
            name: name.into(),
        };
        change_group_at(&store, "one", &create("g1", "Login")).unwrap();
        change_group_at(&store, "one", &create("g1", "Login again")).unwrap();
        let all = change_group_at(&store, "one", &create("g2", "  ")).unwrap();
        let names = |all: &[Project]| {
            all[0]
                .groups
                .iter()
                .map(|g| g.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&all), ["Login", "New group"]);

        let rename = |id: &str, name: &str| GroupChange::Rename {
            id: id.into(),
            name: name.into(),
        };
        change_group_at(&store, "one", &rename("g2", "Billing")).unwrap();
        let all = change_group_at(&store, "one", &rename("g1", " ")).unwrap();
        assert_eq!(names(&all), ["Login", "Billing"]);

        let all = change_group_at(&store, "one", &GroupChange::Remove { id: "g1".into() }).unwrap();
        assert_eq!(names(&all), ["Billing"]);
        assert!(change_group_at(&store, "gone", &create("g3", "x")).is_err());
    }
}
