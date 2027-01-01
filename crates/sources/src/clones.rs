use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use refined_windows_core::claude_tasks::site_of;

const MOST_FOLDERS_INSIDE: usize = 300;

/// Where each repository is cloned, among these folders, the ones inside them and the ones beside
/// them. Repositories go by their site and their path in it, like `github.com/ana/shop`. One that is
/// in several folders is left out, because only the user knows in which one they work. It finds
/// nothing once `is_over`.
pub fn find_clones(
    repositories: &[String],
    folders: &[impl AsRef<Path>],
    is_over: impl Fn() -> bool,
) -> HashMap<String, PathBuf> {
    let folders: Vec<&Path> = folders.iter().map(AsRef::as_ref).collect();
    let mut parents: Vec<&Path> = Vec::new();
    for folder in folders
        .iter()
        .copied()
        .chain(folders.iter().filter_map(|folder| folder.parent()))
    {
        if !parents.contains(&folder) {
            parents.push(folder);
        }
    }
    let inside = parents.into_iter().flat_map(folders_inside);
    let candidates = folders.iter().map(|folder| folder.to_path_buf());
    let mut same: HashMap<&String, Vec<PathBuf>> = HashMap::new();
    let mut maybe: HashMap<&String, Vec<PathBuf>> = HashMap::new();
    for folder in candidates.chain(inside) {
        if is_over() {
            return HashMap::new();
        }
        let Ok(config) = fs::read_to_string(folder.join(".git").join("config")) else {
            continue;
        };
        for (site, path) in remotes(&config) {
            for repository in repositories {
                let folders = match likeness(repository, &site, path) {
                    Likeness::Same => same.entry(repository).or_default(),
                    Likeness::MaybeTheSame => maybe.entry(repository).or_default(),
                    Likeness::Another => continue,
                };
                if !folders.iter().any(|known| is_same_folder(known, &folder)) {
                    folders.push(folder.clone());
                }
            }
        }
    }
    maybe.retain(|repository, _| !same.contains_key(repository));
    same.into_iter()
        .chain(maybe)
        .filter_map(|(repository, folders)| {
            let [folder] = <[PathBuf; 1]>::try_from(folders).ok()?;
            Some((repository.clone(), folder))
        })
        .collect()
}

/// Whether the folder still has that repository.
pub fn is_clone_of(folder: &Path, repository: &str) -> bool {
    fs::read_to_string(folder.join(".git").join("config")).is_ok_and(|config| {
        remotes(&config).any(|(site, path)| likeness(repository, &site, path) != Likeness::Another)
    })
}

/// A folder can be written in more than one way, with other capitals or through a link.
fn is_same_folder(one: &Path, other: &Path) -> bool {
    one == other
        || fs::canonicalize(one)
            .ok()
            .zip(fs::canonicalize(other).ok())
            .is_some_and(|(one, other)| one == other)
}

#[derive(Debug, PartialEq, Eq)]
enum Likeness {
    Same,
    /// The remote goes through a name from the SSH settings of the user.
    MaybeTheSame,
    Another,
}

fn likeness(repository: &str, site: &str, path: &str) -> Likeness {
    let Some((wanted_site, wanted_path)) = repository.split_once('/') else {
        return Likeness::Another;
    };
    let is_drive = site.len() == 1;
    if is_drive || !wanted_path.eq_ignore_ascii_case(path) {
        return Likeness::Another;
    }
    let beside = |mark: char| match mark {
        '.' => site
            .strip_suffix(wanted_site)
            .is_some_and(|rest| rest.ends_with(mark)),
        _ => site
            .strip_prefix(wanted_site)
            .is_some_and(|rest| rest.starts_with(mark)),
    };
    if site == wanted_site || beside('.') {
        Likeness::Same
    } else if !site.contains('.') || beside('-') {
        Likeness::MaybeTheSame
    } else {
        Likeness::Another
    }
}

fn folders_inside(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(MOST_FOLDERS_INSIDE)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
}

fn remotes(config: &str) -> impl Iterator<Item = (String, &str)> {
    let mut in_a_remote = false;
    config.lines().filter_map(move |line| {
        let line = line.trim();
        if line.starts_with('[') {
            in_a_remote = line.starts_with("[remote ");
            return None;
        }
        let (key, address) = line.split_once('=')?;
        let is_address = in_a_remote && key.trim() == "url";
        is_address.then(|| repository_of(address.trim())).flatten()
    })
}

/// The site and the path of a repository in an address like `https://github.com/ana/shop.git` or
/// `git@github.com:ana/shop.git`.
fn repository_of(address: &str) -> Option<(String, &str)> {
    let (site, path) = match address.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => address.split_once(':')?,
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    path.contains('/').then(|| (site_of(site), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_address_names_its_repository() {
        for (address, site, repository) in [
            ("https://github.com/ana/shop.git", "github.com", "ana/shop"),
            (
                "https://ana@gitlab.example.com/group/team/shop/",
                "gitlab.example.com",
                "group/team/shop",
            ),
            ("git@GitHub.com:ana/shop.git", "github.com", "ana/shop"),
            ("work:group/shop", "work", "group/shop"),
            (
                "ssh://git@gitlab.example.com:2222/group/shop.git",
                "gitlab.example.com",
                "group/shop",
            ),
        ] {
            let found = Some((site.to_owned(), repository));
            assert_eq!(repository_of(address), found, "{address}");
        }
        assert_eq!(repository_of("../shop"), None);
        assert_eq!(repository_of("https://github.com"), None);
    }

    #[test]
    fn only_the_addresses_of_remotes_count() {
        let config = "[core]\n\tbare = false\n[submodule \"x\"]\n\turl = https://a.b/c/d\n\
            [remote \"origin\"]\n\turl = git@github.com:bea/shop.git\n\tfetch = +refs/heads/*\n\
            [remote \"upstream\"]\n\turl = https://github.com/ana/shop\n";
        assert_eq!(
            remotes(config).map(|(_, path)| path).collect::<Vec<_>>(),
            ["bea/shop", "ana/shop"]
        );
    }

    #[test]
    fn the_same_path_in_another_site_is_another_repository() {
        for (site, likeness_of_it) in [
            ("github.com", Likeness::Same),
            ("ssh.github.com", Likeness::Same),
            ("github.com-work", Likeness::MaybeTheSame),
            ("work", Likeness::MaybeTheSame),
            ("gitlab.example.com", Likeness::Another),
            ("notgithub.com", Likeness::Another),
            ("c", Likeness::Another),
        ] {
            let found = likeness("github.com/ana/shop", site, "Ana/Shop");
            assert_eq!(found, likeness_of_it, "{site}");
        }
        let other = likeness("github.com/ana/shop", "github.com", "ana/docs");
        assert_eq!(other, Likeness::Another);
    }

    #[test]
    fn a_name_of_the_user_counts_only_when_one_folder_has_it() {
        let root =
            std::env::temp_dir().join(format!("refined-windows-names-{}", std::process::id()));
        let clone = |folder: &str, remote: &str| {
            let git = root.join(folder).join(".git");
            fs::create_dir_all(&git).expect("a folder");
            let config = format!("[remote \"origin\"]\n\turl = {remote}\n");
            fs::write(git.join("config"), config).expect("a file");
        };
        clone("a", "https://gitlab.example.com/ana/shop.git");
        clone("b", "work:ana/shop");
        clone("c", "git@github.com:ana/docs.git");
        clone("d", "work:ana/docs");
        clone("e", "work:ana/api");
        clone("f", "home:ana/api");
        let wanted = ["shop", "docs", "api"].map(|name| format!("github.com/ana/{name}"));
        let found = find_clones(&wanted, &[root.join("a")], || false);
        fs::remove_dir_all(&root).expect("cleaned");
        assert_eq!(found.get(&wanted[0]), Some(&root.join("b")));
        assert_eq!(found.get(&wanted[1]), Some(&root.join("c")));
        assert_eq!(found.get(&wanted[2]), None);
    }

    #[test]
    fn a_repository_with_two_clones_is_left_for_the_user_to_say() {
        let root =
            std::env::temp_dir().join(format!("refined-windows-twice-{}", std::process::id()));
        for folder in ["a", "b", "Only"] {
            let git = root.join(folder).join(".git");
            fs::create_dir_all(&git).expect("a folder");
            let name = if folder == "Only" { "docs" } else { "shop" };
            let config = format!(
                "[remote \"origin\"]\n\turl = https://github.com/ana/{name}.git\n\
                 [remote \"backup\"]\n\turl = git@github.com:ana/{name}.git\n"
            );
            fs::write(git.join("config"), config).expect("a file");
        }
        let wanted = ["shop", "docs"].map(|name| format!("github.com/ana/{name}"));
        let known = [root.join("a"), root.join("ONLY"), root.join("Only")];
        let found = find_clones(&wanted, &known, || false);
        let none = find_clones(&wanted, &known, || true);
        fs::remove_dir_all(&root).expect("cleaned");
        assert_eq!(found.get(&wanted[0]), None);
        assert!(found.contains_key(&wanted[1]));
        assert!(none.is_empty());
    }

    #[test]
    fn a_clone_is_found_inside_and_beside_the_known_folders() {
        let root =
            std::env::temp_dir().join(format!("refined-windows-clones-{}", std::process::id()));
        let clone = |folder: &str, repository: &str| {
            let git = root.join(folder).join(".git");
            fs::create_dir_all(&git).expect("a folder");
            let config =
                format!("[remote \"origin\"]\n\turl = https://github.com/{repository}.git\n");
            fs::write(git.join("config"), config).expect("a file");
        };
        clone("known", "ana/known");
        clone("beside", "ana/beside");
        clone("known/inside", "ana/inside");
        let wanted = ["ana/inside", "Ana/Beside", "ana/known", "ana/missing"]
            .map(|path| format!("github.com/{path}"));
        let found = find_clones(&wanted, &[root.join("known")], || false);
        fs::remove_dir_all(&root).expect("cleaned");
        assert_eq!(found.get("github.com/ana/known"), Some(&root.join("known")));
        assert_eq!(
            found.get("github.com/Ana/Beside"),
            Some(&root.join("beside"))
        );
        assert_eq!(
            found.get("github.com/ana/inside"),
            Some(&root.join("known").join("inside"))
        );
        assert_eq!(found.len(), 3);
    }
}
