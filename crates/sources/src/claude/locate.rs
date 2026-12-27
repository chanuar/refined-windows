use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const EXECUTABLE: &str = "claude.exe";
const PROGRAM_SIGNATURE: [u8; 2] = *b"MZ";
const NPM_PLATFORM_PACKAGES: [&str; 2] = if cfg!(target_arch = "aarch64") {
    ["claude-code-win32-arm64", "claude-code-win32-x64"]
} else {
    ["claude-code-win32-x64", "claude-code-win32-arm64"]
};
const DESKTOP_DATA_FOLDER: &str = "Claude-Data";
const DESKTOP_INSTALL_PREFIX: &str = "claude_";
const BUNDLED_CLI_FOLDER: &str = "claude-code";

pub fn locate_cli() -> Option<PathBuf> {
    let paths = SearchPaths::from_environment();
    paths
        .standalone_candidates()
        .into_iter()
        .chain(paths.npm_candidates())
        .find(|candidate| is_program(candidate))
        .or_else(|| {
            paths
                .bundled_candidates(&child_folders)
                .into_iter()
                .find(|candidate| is_program(candidate))
        })
}

fn is_program(path: &Path) -> bool {
    let mut signature = [0; PROGRAM_SIGNATURE.len()];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut signature))
        .is_ok_and(|()| signature == PROGRAM_SIGNATURE)
}

fn npm_install_programs(npm_prefix: &Path) -> Vec<PathBuf> {
    let scope = npm_prefix.join("node_modules").join("@anthropic-ai");
    let package = scope.join("claude-code");
    let nested_scope = package.join("node_modules").join("@anthropic-ai");
    NPM_PLATFORM_PACKAGES
        .iter()
        .flat_map(|platform| [nested_scope.join(platform), scope.join(platform)])
        .chain([package.join("bin")])
        .map(|folder| folder.join(EXECUTABLE))
        .collect()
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
    app_data: Option<PathBuf>,
    local_app_data: Option<PathBuf>,
}

impl SearchPaths {
    fn from_environment() -> Self {
        Self {
            user_profile: env::var_os("USERPROFILE").map(PathBuf::from),
            path_dirs: env::var_os("PATH")
                .map_or_else(Vec::new, |path| env::split_paths(&path).collect()),
            app_data: env::var_os("APPDATA").map(PathBuf::from),
            local_app_data: env::var_os("LOCALAPPDATA").map(PathBuf::from),
        }
    }

    fn npm_candidates(&self) -> Vec<PathBuf> {
        let default_prefix = self.app_data.iter().map(|app_data| app_data.join("npm"));
        self.path_dirs
            .iter()
            .cloned()
            .chain(default_prefix)
            .filter(|prefix| prefix.is_absolute())
            .flat_map(|prefix| npm_install_programs(&prefix))
            .collect()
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
            app_data: None,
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
            app_data: Some(PathBuf::from("Roaming")),
            local_app_data: Some(PathBuf::from("Local")),
        };
        assert_eq!(
            paths.bundled_candidates(&|_| vec![PathBuf::from("anything")]),
            Vec::<PathBuf>::new()
        );
        assert_eq!(paths.npm_candidates(), Vec::<PathBuf>::new());
    }

    #[test]
    fn npm_installs_are_searched_on_path_and_in_the_default_prefix() {
        let paths = SearchPaths {
            app_data: Some(PathBuf::from(r"D:\Profile\Roaming")),
            ..search(None, &[r"C:\Node", "relative"])
        };
        let candidates = paths.npm_candidates();
        let platform = NPM_PLATFORM_PACKAGES[0];
        let position = |path: String| {
            let wanted = PathBuf::from(path);
            candidates.iter().position(|candidate| *candidate == wanted)
        };
        let on_path = position(format!(
            r"C:\Node\node_modules\@anthropic-ai\claude-code\node_modules\@anthropic-ai\{platform}\claude.exe"
        ));
        let linked =
            position(r"C:\Node\node_modules\@anthropic-ai\claude-code\bin\claude.exe".to_owned());
        let hoisted = position(format!(
            r"D:\Profile\Roaming\npm\node_modules\@anthropic-ai\{platform}\claude.exe"
        ));
        assert_eq!(on_path, Some(0));
        assert!(on_path < linked);
        assert!(linked < hoisted);
    }

    #[test]
    fn the_script_npm_leaves_in_place_of_the_program_is_skipped() {
        let folder =
            env::temp_dir().join(format!("refined-windows-npm-stub-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("temp folder");
        let file = folder.join(EXECUTABLE);
        assert!(!is_program(&file));
        fs::write(&file, "echo \"native binary not installed\"").expect("stub");
        assert!(!is_program(&file));
        fs::write(&file, b"MZ\x90\x00").expect("program");
        assert!(is_program(&file));
        fs::remove_dir_all(&folder).expect("cleanup");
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
