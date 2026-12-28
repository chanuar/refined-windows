use std::env;
use std::path::{Path, PathBuf};

const EXECUTABLE: &str = "codex.exe";

struct Target {
    package: &'static str,
    triple: &'static str,
}

const X64: Target = Target {
    package: "codex-win32-x64",
    triple: "x86_64-pc-windows-msvc",
};

const ARM64: Target = Target {
    package: "codex-win32-arm64",
    triple: "aarch64-pc-windows-msvc",
};

fn targets_in_preference_order() -> [Target; 2] {
    if cfg!(target_arch = "aarch64") {
        [ARM64, X64]
    } else {
        [X64, ARM64]
    }
}

pub(super) fn locate_executable() -> Option<PathBuf> {
    SearchPaths::from_environment()
        .candidates()
        .into_iter()
        .find(|candidate| candidate.is_file())
}

struct SearchPaths {
    path_dirs: Vec<PathBuf>,
    app_data: Option<PathBuf>,
}

impl SearchPaths {
    fn from_environment() -> Self {
        Self {
            path_dirs: env::var_os("PATH")
                .map_or_else(Vec::new, |path| env::split_paths(&path).collect()),
            app_data: env::var_os("APPDATA").map(PathBuf::from),
        }
    }

    fn candidates(&self) -> Vec<PathBuf> {
        let absolute_path_dirs = self.path_dirs.iter().filter(|dir| dir.is_absolute());
        let mut candidates = Vec::new();
        for dir in absolute_path_dirs {
            candidates.push(dir.join(EXECUTABLE));
            candidates.extend(npm_install_executables(dir));
        }
        if let Some(app_data) = self.app_data.as_deref().filter(|dir| dir.is_absolute()) {
            candidates.extend(npm_install_executables(&app_data.join("npm")));
        }
        candidates
    }
}

fn npm_install_executables(npm_prefix: &Path) -> Vec<PathBuf> {
    let scope = npm_prefix.join("node_modules").join("@openai");
    let package = scope.join("codex");
    let nested_scope = package.join("node_modules").join("@openai");
    targets_in_preference_order()
        .iter()
        .flat_map(|target| {
            [
                vendored_executable(&nested_scope.join(target.package), target),
                vendored_executable(&scope.join(target.package), target),
                vendored_executable(&package, target),
            ]
        })
        .collect()
}

fn vendored_executable(package: &Path, target: &Target) -> PathBuf {
    package
        .join("vendor")
        .join(target.triple)
        .join("bin")
        .join(EXECUTABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(path_dirs: &[&str], app_data: Option<&str>) -> Vec<PathBuf> {
        SearchPaths {
            path_dirs: path_dirs.iter().map(PathBuf::from).collect(),
            app_data: app_data.map(PathBuf::from),
        }
        .candidates()
    }

    fn native_npm_executable(prefix: &str) -> PathBuf {
        let target = &targets_in_preference_order()[0];
        PathBuf::from(prefix)
            .join(r"node_modules\@openai\codex\node_modules\@openai")
            .join(target.package)
            .join("vendor")
            .join(target.triple)
            .join(r"bin\codex.exe")
    }

    #[test]
    fn a_codex_exe_on_path_comes_first() {
        let candidates = search(&[r"C:\Tools"], Some(r"D:\Profile\Roaming"));
        assert_eq!(candidates[0], PathBuf::from(r"C:\Tools\codex.exe"));
    }

    #[test]
    fn the_native_binary_of_an_npm_install_on_path_comes_next() {
        let candidates = search(&[r"C:\Tools"], None);
        assert_eq!(candidates[1], native_npm_executable(r"C:\Tools"));
    }

    #[test]
    fn path_dirs_keep_their_order_before_the_default_npm_prefix() {
        let candidates = search(&[r"C:\First", r"C:\Second"], Some(r"D:\Profile\Roaming"));
        let first = candidates
            .iter()
            .position(|c| *c == native_npm_executable(r"C:\First"));
        let second = candidates
            .iter()
            .position(|c| *c == native_npm_executable(r"C:\Second"));
        let default_npm = candidates
            .iter()
            .position(|c| *c == native_npm_executable(r"D:\Profile\Roaming\npm"));
        assert!(first < second);
        assert!(second < default_npm);
    }

    #[test]
    fn the_default_npm_prefix_is_searched_without_path() {
        let candidates = search(&[], Some(r"D:\Profile\Roaming"));
        assert_eq!(
            candidates[0],
            native_npm_executable(r"D:\Profile\Roaming\npm")
        );
    }

    #[test]
    fn hoisted_and_bundled_npm_layouts_are_included() {
        let candidates = search(&[], Some(r"D:\Profile\Roaming"));
        let target = &targets_in_preference_order()[0];
        let scope = PathBuf::from(r"D:\Profile\Roaming\npm\node_modules\@openai");
        let hoisted = scope
            .join(target.package)
            .join("vendor")
            .join(target.triple)
            .join(r"bin\codex.exe");
        let bundled = scope
            .join(r"codex\vendor")
            .join(target.triple)
            .join(r"bin\codex.exe");
        assert!(candidates.contains(&hoisted));
        assert!(candidates.contains(&bundled));
    }

    #[test]
    fn both_architectures_are_searched_native_first() {
        let candidates = search(&[], Some(r"D:\Profile\Roaming"));
        let position_of = |target: &Target| {
            candidates
                .iter()
                .position(|c| c.to_string_lossy().contains(target.triple))
        };
        let [native, other] = targets_in_preference_order();
        assert!(position_of(&native) < position_of(&other));
        assert!(position_of(&other).is_some());
    }

    #[test]
    fn relative_and_empty_locations_are_ignored() {
        let candidates = search(&["", r"tools", r".\bin"], Some("Roaming"));
        assert_eq!(candidates, Vec::<PathBuf>::new());
    }

    #[test]
    fn no_locations_give_no_candidates() {
        assert_eq!(search(&[], None), Vec::<PathBuf>::new());
    }
}
