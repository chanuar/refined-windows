use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const EXECUTABLE: &str = "claude.exe";
const DESKTOP_DATA_FOLDER: &str = "Claude-Data";
const DESKTOP_INSTALL_PREFIX: &str = "claude_";
const BUNDLED_CLI_FOLDER: &str = "claude-code";

pub fn locate_cli() -> Option<PathBuf> {
    let paths = SearchPaths::from_environment();
    paths
        .standalone_candidates()
        .into_iter()
        .find(|candidate| candidate.is_file())
        .or_else(|| {
            paths
                .bundled_candidates(&child_folders)
                .into_iter()
                .find(|candidate| candidate.is_file())
        })
}

fn child_folders(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

struct SearchPaths {
    user_profile: Option<PathBuf>,
    path_dirs: Vec<PathBuf>,
    local_app_data: Option<PathBuf>,
}

impl SearchPaths {
    fn from_environment() -> Self {
        Self {
            user_profile: env::var_os("USERPROFILE").map(PathBuf::from),
            path_dirs: env::var_os("PATH")
                .map_or_else(Vec::new, |path| env::split_paths(&path).collect()),
            local_app_data: env::var_os("LOCALAPPDATA").map(PathBuf::from),
        }
    }

    fn standalone_candidates(&self) -> Vec<PathBuf> {
        let native_install = self
            .user_profile
            .iter()
            .filter(|dir| dir.is_absolute())
            .map(|profile| profile.join(".local").join("bin").join(EXECUTABLE));
        let on_path = self
            .path_dirs
            .iter()
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(EXECUTABLE));
        native_install.chain(on_path).collect()
    }

    fn bundled_candidates(&self, child_folders: &dyn Fn(&Path) -> Vec<PathBuf>) -> Vec<PathBuf> {
        let Some(local_app_data) = self
            .local_app_data
            .as_deref()
            .filter(|dir| dir.is_absolute())
        else {
            return Vec::new();
        };
        let mut builds = Vec::new();
        for install in child_folders(&local_app_data.join(DESKTOP_DATA_FOLDER)) {
            if !folder_name(&install).is_some_and(|name| name.starts_with(DESKTOP_INSTALL_PREFIX)) {
                continue;
            }
            for version_folder in child_folders(&install.join(BUNDLED_CLI_FOLDER)) {
                let Some(version) = folder_name(&version_folder).and_then(Version::parse) else {
                    continue;
                };
                for build in child_folders(&version_folder) {
                    builds.push((version.clone(), build.join(EXECUTABLE)));
                }
            }
        }
        builds.sort_by(|(left_version, left_path), (right_version, right_path)| {
            right_version
                .cmp(left_version)
                .then_with(|| left_path.cmp(right_path))
        });
        builds.into_iter().map(|(_, path)| path).collect()
    }
}

fn folder_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Version(Vec<u32>);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        text.split('.')
            .map(|part| part.parse().ok())
            .collect::<Option<Vec<u32>>>()
            .map(Self)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const LOCAL_APP_DATA: &str = r"D:\Profile\Local";

    fn search(user_profile: Option<&str>, path_dirs: &[&str]) -> SearchPaths {
        SearchPaths {
            user_profile: user_profile.map(PathBuf::from),
            path_dirs: path_dirs.iter().map(PathBuf::from).collect(),
            local_app_data: Some(PathBuf::from(LOCAL_APP_DATA)),
        }
    }

    fn fake_tree(folders: &[&str]) -> HashMap<PathBuf, Vec<PathBuf>> {
        let mut tree: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for folder in folders {
            let path = PathBuf::from(LOCAL_APP_DATA).join(folder);
            let parent = path.parent().expect("nested").to_path_buf();
            tree.entry(parent).or_default().push(path);
        }
        tree
    }

    fn bundled(folders: &[&str]) -> Vec<PathBuf> {
        let tree = fake_tree(folders);
        let children = |folder: &Path| tree.get(folder).cloned().unwrap_or_default();
        search(None, &[]).bundled_candidates(&children)
    }

    fn bundled_exe(relative: &str) -> PathBuf {
        PathBuf::from(LOCAL_APP_DATA)
            .join(relative)
            .join(EXECUTABLE)
    }

    #[test]
    fn the_native_installer_comes_before_path() {
        let candidates =
            search(Some(r"D:\Profile"), &[r"C:\Tools", r"C:\Other"]).standalone_candidates();
        assert_eq!(
            candidates,
            vec![
                PathBuf::from(r"D:\Profile\.local\bin\claude.exe"),
                PathBuf::from(r"C:\Tools\claude.exe"),
                PathBuf::from(r"C:\Other\claude.exe"),
            ]
        );
    }

    #[test]
    fn relative_and_empty_locations_are_ignored() {
        let candidates = search(Some("Profile"), &["", "tools", r".\bin"]).standalone_candidates();
        assert_eq!(candidates, Vec::<PathBuf>::new());
        let paths = SearchPaths {
            user_profile: None,
            path_dirs: Vec::new(),
            local_app_data: Some(PathBuf::from("Local")),
        };
        assert_eq!(
            paths.bundled_candidates(&|_| vec![PathBuf::from("anything")]),
            Vec::<PathBuf>::new()
        );
    }

    #[test]
    fn the_highest_bundled_version_comes_first_compared_as_numbers() {
        let candidates = bundled(&[
            r"Claude-Data\claude_abc",
            r"Claude-Data\claude_abc\claude-code",
            r"Claude-Data\claude_abc\claude-code\2.1.9",
            r"Claude-Data\claude_abc\claude-code\2.1.9\aaaa",
            r"Claude-Data\claude_abc\claude-code\2.1.10",
            r"Claude-Data\claude_abc\claude-code\2.1.10\bbbb",
            r"Claude-Data\claude_abc\claude-code\2.0.300",
            r"Claude-Data\claude_abc\claude-code\2.0.300\cccc",
        ]);
        assert_eq!(
            candidates,
            vec![
                bundled_exe(r"Claude-Data\claude_abc\claude-code\2.1.10\bbbb"),
                bundled_exe(r"Claude-Data\claude_abc\claude-code\2.1.9\aaaa"),
                bundled_exe(r"Claude-Data\claude_abc\claude-code\2.0.300\cccc"),
            ]
        );
    }

    #[test]
    fn versions_from_every_desktop_install_are_merged() {
        let candidates = bundled(&[
            r"Claude-Data\claude_one",
            r"Claude-Data\claude_one\claude-code",
            r"Claude-Data\claude_one\claude-code\1.4.0",
            r"Claude-Data\claude_one\claude-code\1.4.0\aaaa",
            r"Claude-Data\claude_two",
            r"Claude-Data\claude_two\claude-code",
            r"Claude-Data\claude_two\claude-code\1.5.0",
            r"Claude-Data\claude_two\claude-code\1.5.0\bbbb",
        ]);
        assert_eq!(
            candidates.first(),
            Some(&bundled_exe(
                r"Claude-Data\claude_two\claude-code\1.5.0\bbbb"
            ))
        );
        assert_eq!(candidates.len(), 2);
    }

    #[test]
    fn unrelated_folders_and_versions_are_skipped() {
        let candidates = bundled(&[
            r"Claude-Data\Cache",
            r"Claude-Data\Cache\claude-code",
            r"Claude-Data\Cache\claude-code\9.0.0",
            r"Claude-Data\Cache\claude-code\9.0.0\aaaa",
            r"Claude-Data\claude_abc",
            r"Claude-Data\claude_abc\claude-code-spare",
            r"Claude-Data\claude_abc\claude-code-spare\9.0.0",
            r"Claude-Data\claude_abc\claude-code-spare\9.0.0\bbbb",
            r"Claude-Data\claude_abc\claude-code",
            r"Claude-Data\claude_abc\claude-code\latest",
            r"Claude-Data\claude_abc\claude-code\latest\cccc",
            r"Claude-Data\claude_abc\claude-code\1.0.0",
            r"Claude-Data\claude_abc\claude-code\1.0.0\dddd",
        ]);
        assert_eq!(
            candidates,
            vec![bundled_exe(
                r"Claude-Data\claude_abc\claude-code\1.0.0\dddd"
            )]
        );
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(Version::parse("2.1.10") > Version::parse("2.1.9"));
        assert!(Version::parse("10.0") > Version::parse("9.99.99"));
        assert_eq!(Version::parse("2.1.x"), None);
        assert_eq!(Version::parse(""), None);
    }

    #[test]
    fn no_desktop_install_gives_no_bundled_candidates() {
        assert_eq!(bundled(&[]), Vec::<PathBuf>::new());
    }
}
