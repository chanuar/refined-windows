use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};

use refined_windows_core::time::Timestamp;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::WindowsProgramming::DRIVE_REMOTE;
use windows::core::HSTRING;

use crate::pinned_apps;

const RECENT_FOLDER: &str = r"Microsoft\Windows\Recent";
const MOST_LINKS_READ: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecentFile {
    pub(crate) path: PathBuf,
    pub(crate) opened: Timestamp,
}

/// Windows keeps a shortcut to everything opened, unless the user turned that off. Reading a
/// shortcut is the slow part, so each one is read again only when it changes.
#[derive(Default)]
pub(crate) struct RecentFiles {
    targets: HashMap<Link, Option<PathBuf>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Link {
    path: PathBuf,
    changed: SystemTime,
}

impl RecentFiles {
    pub(crate) fn newest(&mut self, most: usize) -> Vec<RecentFile> {
        let Some(data) = std::env::var_os("APPDATA") else {
            return Vec::new();
        };
        let links = newest_links(&PathBuf::from(data).join(RECENT_FOLDER));
        self.files_behind(links, most, |link| pinned_apps::target_of(link.to_str()?))
    }

    fn files_behind(
        &mut self,
        links: Vec<Link>,
        most: usize,
        target_of: impl Fn(&Path) -> Option<PathBuf>,
    ) -> Vec<RecentFile> {
        let mut before = std::mem::take(&mut self.targets);
        let mut files: Vec<RecentFile> = Vec::new();
        for link in links.into_iter().take(MOST_LINKS_READ) {
            if files.len() == most {
                break;
            }
            let target = before
                .remove(&link)
                .unwrap_or_else(|| target_of(&link.path).filter(|path| is_on_this_computer(path)));
            let present = target
                .as_ref()
                .filter(|path| files.iter().all(|file| file.path != **path) && path.exists());
            files.extend(
                present
                    .zip(seconds(link.changed))
                    .map(|(path, opened)| RecentFile {
                        path: path.clone(),
                        opened,
                    }),
            );
            self.targets.insert(link, target);
        }
        files
    }
}

fn newest_links(folder: &Path) -> Vec<Link> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut links: Vec<Link> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let is_link = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"));
            let changed = entry.metadata().ok()?.modified().ok()?;
            is_link.then_some(Link { path, changed })
        })
        .collect();
    links.sort_by_key(|link| std::cmp::Reverse(link.changed));
    links
}

fn seconds(at: SystemTime) -> Option<Timestamp> {
    let since = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(since).ok().map(Timestamp::from_unix_seconds)
}

/// A computer that is off would hold the list for many seconds.
fn is_on_this_computer(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => !is_network_drive(letter),
        _ => false,
    }
}

fn is_network_drive(letter: u8) -> bool {
    let root = HSTRING::from(format!("{}:\\", char::from(letter)));
    // SAFETY: `root` is a null-terminated string that outlives the call.
    unsafe { GetDriveTypeW(&root) == DRIVE_REMOTE }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(name: &str, files: &[&str]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        for file in files {
            std::fs::write(folder.join(file), b"").expect("file");
        }
        folder
    }

    fn change(file: &Path, minutes_ago: u64) {
        let at = SystemTime::now() - std::time::Duration::from_mins(minutes_ago);
        std::fs::File::options()
            .write(true)
            .open(file)
            .and_then(|file| file.set_modified(at))
            .expect("changed");
    }

    #[test]
    fn links_come_newest_first_and_nothing_else_counts() {
        let folder = folder_with("recent-links", &["old.lnk", "new.LNK", "notes.txt"]);
        change(&folder.join("old.lnk"), 5);
        let links = newest_links(&folder);
        std::fs::remove_dir_all(&folder).expect("removed");
        let names: Vec<_> = links
            .iter()
            .filter_map(|link| link.path.file_name())
            .collect();
        assert_eq!(names, ["new.LNK", "old.lnk"]);
        assert_eq!(newest_links(&folder), []);
    }

    #[test]
    fn a_link_is_read_again_only_when_it_changes() {
        let folder = folder_with("recent-cache", &["a.lnk", "b.lnk", "gone.lnk", "a", "b"]);
        let read = std::cell::Cell::new(0);
        let mut recent = RecentFiles::default();
        let mut count = || {
            let files = recent.files_behind(newest_links(&folder), 6, |link| {
                read.set(read.get() + 1);
                Some(link.with_extension(""))
            });
            (files.len(), read.take())
        };
        let first = count();
        let second = count();
        change(&folder.join("a.lnk"), 5);
        let after_a_change = count();
        std::fs::remove_file(folder.join("b")).expect("removed");
        let after_a_removal = count();
        std::fs::remove_dir_all(&folder).expect("removed");
        assert_eq!(first, (2, 3));
        assert_eq!(second, (2, 0));
        assert_eq!(after_a_change, (2, 1));
        assert_eq!(after_a_removal, (1, 0));
    }

    #[test]
    fn two_links_to_the_same_folder_show_it_once() {
        let folder = folder_with("recent-twice", &["a.lnk", "b.lnk"]);
        let links = newest_links(&folder);
        let files = RecentFiles::default().files_behind(links, 6, |_| Some(folder.clone()));
        std::fs::remove_dir_all(&folder).expect("removed");
        assert_eq!(files.len(), 1);
    }

    #[test]
    fn files_of_other_computers_are_left_out() {
        assert!(is_on_this_computer(Path::new(r"C:\Notes\list.txt")));
        assert!(!is_on_this_computer(Path::new(r"\\server\share\list.txt")));
    }
}
