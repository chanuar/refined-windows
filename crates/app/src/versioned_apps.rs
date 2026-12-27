use std::path::{Path, PathBuf};

const VERSION_PREFIX: &str = "app-";
const UPDATER: &str = "Update.exe";
const START_ARGUMENT: &str = "--processStart";

/// Some installers give each version of a program its own folder, so its path changes with every
/// update. The path without the version stays the same.
pub(crate) fn without_version(executable: &Path) -> PathBuf {
    parts_of(executable).map_or_else(|| executable.to_path_buf(), |(root, name)| root.join(name))
}

/// The same program in the version that is installed now.
pub(crate) fn installed_now(executable: &Path) -> PathBuf {
    if executable.exists() {
        return executable.to_path_buf();
    }
    parts_of(executable)
        .and_then(|(root, name)| starter(root, name).or_else(|| newest(root, name)))
        .unwrap_or_else(|| executable.to_path_buf())
}

/// What to open so the program keeps opening after an update.
pub(crate) fn lasting(executable: &Path) -> PathBuf {
    parts_of(executable)
        .and_then(|(root, name)| starter(root, name))
        .unwrap_or_else(|| executable.to_path_buf())
}

/// Shortcuts of these programs may open their updater, which then starts the program.
pub(crate) fn started_by_updater(updater: &Path, arguments: &str) -> Option<PathBuf> {
    let is_updater = updater.file_name()?.to_str()?.eq_ignore_ascii_case(UPDATER);
    let (_, rest) = arguments.split_once(START_ARGUMENT)?;
    let rest = rest.trim_start_matches(['=', ' ']);
    let name = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => rest.split_whitespace().next()?,
    };
    if !is_updater || Path::new(name).file_name()? != Path::new(name) {
        return None;
    }
    let root = updater.parent()?;
    newest(root, name).or_else(|| starter(root, name))
}

fn parts_of(executable: &Path) -> Option<(&Path, &str)> {
    let folder = executable.parent()?;
    version_of(folder.file_name()?.to_str()?)?;
    Some((folder.parent()?, executable.file_name()?.to_str()?))
}

fn starter(root: &Path, name: &str) -> Option<PathBuf> {
    let starter = root.join(name);
    starter.is_file().then_some(starter)
}

fn newest(root: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version = version_of(entry.file_name().to_str()?)?;
            let executable = entry.path().join(name);
            executable.is_file().then_some((version, executable))
        })
        .max()
        .map(|(_, executable)| executable)
}

fn version_of(folder: &str) -> Option<Vec<u64>> {
    let (prefix, version) = folder.split_at_checked(VERSION_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(VERSION_PREFIX)
        || !version.starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    Some(
        version
            .split(|character: char| !character.is_ascii_digit())
            .filter_map(|number| number.parse().ok())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Install(PathBuf);

    impl Install {
        fn new(name: &str, files: &[&str]) -> Self {
            let root = std::env::temp_dir().join(format!(
                "refined-windows-versions-{name}-{}",
                std::process::id()
            ));
            for file in files {
                let path = root.join(file);
                std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
                std::fs::write(path, "").expect("file");
            }
            Self(root)
        }
    }

    impl Drop for Install {
        fn drop(&mut self) {
            let _removed = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_a_folder_with_a_version_is_left_out() {
        let same = |path: &str| without_version(Path::new(path)) == Path::new(path);
        assert_eq!(
            without_version(Path::new(r"C:\Chat\app-1.0.9\Chat.exe")),
            Path::new(r"C:\Chat\Chat.exe")
        );
        assert!(same(r"C:\Chat\Chat.exe"));
        assert!(same(r"C:\app-tools\Chat.exe"));
        assert!(same(r"C:\Chat\app-\Chat.exe"));
    }

    #[test]
    fn an_updated_program_is_found_in_its_newest_version() {
        let install = Install::new(
            "newest",
            &[
                "app-1.0.9/Chat.exe",
                "app-1.0.10/Chat.exe",
                "app-1.0.11/other.txt",
            ],
        );
        let gone = install.0.join("app-1.0.8").join("Chat.exe");
        let newest = install.0.join("app-1.0.10").join("Chat.exe");
        assert_eq!(installed_now(&gone), newest);
        assert_eq!(installed_now(&newest), newest);
        assert_eq!(lasting(&newest), newest);
    }

    #[test]
    fn a_program_that_starts_its_newest_version_is_preferred() {
        let install = Install::new("starter", &["Chat.exe", "app-1.0.9/Chat.exe"]);
        let starter = install.0.join("Chat.exe");
        assert_eq!(
            lasting(&install.0.join("app-1.0.9").join("Chat.exe")),
            starter
        );
        assert_eq!(
            installed_now(&install.0.join("app-1.0.8").join("Chat.exe")),
            starter
        );
    }

    #[test]
    fn the_updater_names_the_program_it_starts() {
        let install = Install::new("updater", &["Update.exe", "app-2.0/Chat.exe"]);
        let updater = install.0.join("Update.exe");
        let program = Some(install.0.join("app-2.0").join("Chat.exe"));
        for arguments in [
            "--processStart Chat.exe",
            r#"--processStart "Chat.exe" --process-start-args "x""#,
            "--processStart=Chat.exe",
        ] {
            assert_eq!(started_by_updater(&updater, arguments), program);
        }
        assert_eq!(started_by_updater(&updater, "--uninstall"), None);
        assert_eq!(
            started_by_updater(&updater, r"--processStart ..\x.exe"),
            None
        );
        assert_eq!(
            started_by_updater(Path::new(r"C:\other.exe"), "--processStart Chat.exe"),
            None
        );
    }

    #[test]
    fn a_program_that_is_gone_keeps_its_path() {
        for path in [r"C:\Missing\Chat.exe", r"C:\Missing\app-1.0\Chat.exe"] {
            assert_eq!(installed_now(Path::new(path)), Path::new(path));
            assert_eq!(lasting(Path::new(path)), Path::new(path));
        }
    }
}
