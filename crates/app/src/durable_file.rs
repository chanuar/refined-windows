use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let draft = draft_path(path);
    let written = File::create(&draft)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&draft, path));
    if written.is_err() {
        let _removed = fs::remove_file(&draft);
    }
    written
}

fn draft_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_file_leaves_only_the_new_contents() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-durable-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join("file.txt");
        fs::write(&path, "old and longer").expect("seeded");

        replace(&path, b"new").expect("replaced");

        assert_eq!(fs::read(&path).expect("read"), b"new");
        assert_eq!(fs::read_dir(&folder).expect("listing").count(), 1);
        fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_failed_replacement_keeps_the_target_and_leaves_no_draft() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-undone-{}", std::process::id()));
        let occupied = folder.join("occupied");
        fs::create_dir_all(occupied.join("inside")).expect("temp folder");

        assert!(replace(&occupied, b"new").is_err());

        assert!(occupied.join("inside").is_dir());
        assert_eq!(fs::read_dir(&folder).expect("listing").count(), 1);
        fs::remove_dir_all(&folder).expect("cleanup");
    }
}
