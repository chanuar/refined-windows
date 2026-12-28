use std::env;
use std::path::PathBuf;

/// Windows also looks for a program next to the app, where anyone could have left one with the
/// same name.
pub(crate) fn program(name: &str) -> Option<PathBuf> {
    let folders = env::var_os("PATH")?;
    find(name, env::split_paths(&folders))
}

fn find(name: &str, folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    folders
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|program| program.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_folders_are_looked_at() {
        let folder = env::temp_dir().join(format!("refined-programs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let expected = folder.join("tool.exe");
        std::fs::write(&expected, b"").unwrap();
        let folders = || [PathBuf::from("."), PathBuf::new(), folder.clone()].into_iter();
        assert_eq!(find("tool.exe", folders()), Some(expected));
        assert_eq!(find("other.exe", folders()), None);
        assert_eq!(find("Cargo.toml", folders()), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
