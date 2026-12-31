use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const MOST_FOLDERS_INSIDE: usize = 300;

/// Where each repository is cloned, among these folders, the ones inside them and the ones beside
/// them. Repositories go by their path in their site, like `ana/shop`.
pub fn find_clones(
    repositories: &[String],
    folders: &[impl AsRef<Path>],
) -> HashMap<String, PathBuf> {
    let mut found = HashMap::new();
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
    for folder in candidates.chain(inside) {
        if found.len() == repositories.len() {
            break;
        }
        let Ok(config) = fs::read_to_string(folder.join(".git").join("config")) else {
            continue;
        };
        for remote in remotes(&config) {
            let known = repositories
                .iter()
                .find(|repository| repository.eq_ignore_ascii_case(remote));
            if let Some(repository) = known {
                found
                    .entry(repository.clone())
                    .or_insert_with(|| folder.clone());
            }
        }
    }
    found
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

fn remotes(config: &str) -> impl Iterator<Item = &str> {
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

/// The path of a repository in an address like `https://github.com/ana/shop.git` or
/// `git@github.com:ana/shop.git`.
fn repository_of(address: &str) -> Option<&str> {
    let path = match address.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?.1,
        None => address.split_once(':')?.1,
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    path.contains('/').then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_address_names_its_repository() {
        for (address, repository) in [
            ("https://github.com/ana/shop.git", "ana/shop"),
            (
                "https://ana@gitlab.example.com/group/team/shop/",
                "group/team/shop",
            ),
            ("git@github.com:ana/shop.git", "ana/shop"),
            ("work:group/shop", "group/shop"),
            (
                "ssh://git@gitlab.example.com:2222/group/shop.git",
                "group/shop",
            ),
        ] {
            assert_eq!(repository_of(address), Some(repository), "{address}");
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
            remotes(config).collect::<Vec<_>>(),
            ["bea/shop", "ana/shop"]
        );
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
        let wanted = ["ana/inside", "Ana/Beside", "ana/known", "ana/missing"].map(str::to_owned);
        let found = find_clones(&wanted, &[root.join("known")]);
        fs::remove_dir_all(&root).expect("cleaned");
        assert_eq!(found.get("ana/known"), Some(&root.join("known")));
        assert_eq!(found.get("Ana/Beside"), Some(&root.join("beside")));
        assert_eq!(
            found.get("ana/inside"),
            Some(&root.join("known").join("inside"))
        );
        assert_eq!(found.len(), 3);
    }
}
