use crate::claude::project_of;

const MOST_FOLDERS: usize = 12;

/// Where a new session of Claude Code opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TaskPlace {
    #[default]
    App,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailedPart {
    Workflow { name: String, job: Option<String> },
    DefaultBranch(String),
    Pipeline { branch: String },
}

/// What failed in GitHub or GitLab, for Claude to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub part: FailedPart,
    /// With its owner or its groups, like `ana/shop`.
    pub repository: String,
    pub url: String,
}

impl Failure {
    pub fn project(&self) -> &str {
        self.repository.rsplit('/').next().unwrap_or_default()
    }

    /// With its site, like `github.com/ana/shop`.
    pub fn address(&self) -> Option<String> {
        address_of(&self.url, &self.repository)
    }
}

/// The same path can be another repository in another site. `page` is any page of its site.
pub fn address_of(page: &str, repository: &str) -> Option<String> {
    let (_, rest) = page.split_once("://")?;
    let site = site_of(rest.split(['/', '?', '#']).next()?);
    (!site.is_empty()).then(|| format!("{site}/{repository}"))
}

/// Without the user and the port that can come with it.
pub fn site_of(authority: &str) -> String {
    let host = authority.rsplit('@').next().unwrap_or(authority);
    host.split(':').next().unwrap_or(host).to_ascii_lowercase()
}

/// The folders where the user works with Claude. The last one used goes first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkFolders(Vec<String>);

impl WorkFolders {
    pub fn all(&self) -> &[String] {
        &self.0
    }

    /// Whether the list changed.
    pub fn used(&mut self, folder: &str) -> bool {
        let Some(folder) = work_folder(folder) else {
            return false;
        };
        if self.0.first().is_some_and(|first| is_same(first, &folder)) {
            return false;
        }
        self.0.retain(|known| !is_same(known, &folder));
        self.0.insert(0, folder);
        self.0.truncate(MOST_FOLDERS);
        true
    }

    /// The ones from before go after the ones already seen. Whether the list changed.
    pub fn add_older(&mut self, folders: impl IntoIterator<Item = String>) -> bool {
        let before = self.0.len();
        for folder in folders
            .into_iter()
            .filter_map(|folder| work_folder(&folder))
        {
            if self.0.len() < MOST_FOLDERS && !self.0.iter().any(|known| is_same(known, &folder)) {
                self.0.push(folder);
            }
        }
        self.0.len() > before
    }

    /// Whether any of them was in the list.
    pub fn remove(&mut self, folders: &[String]) -> bool {
        let before = self.0.len();
        self.0.retain(|known| !folders.contains(known));
        self.0.len() < before
    }
}

/// Claude does not open folders of the network from a link.
fn work_folder(folder: &str) -> Option<String> {
    let folder = project_of(folder).replace('/', "\\");
    let mut start = folder.chars();
    let has_drive = start
        .next()
        .is_some_and(|drive| drive.is_ascii_alphabetic())
        && start.next() == Some(':');
    match folder.len() {
        _ if !has_drive => None,
        2 => Some(format!("{folder}\\")),
        _ => Some(folder),
    }
}

fn is_same(folder: &str, other: &str) -> bool {
    folder.to_lowercase() == other.to_lowercase()
}

pub fn folder_name(folder: &str) -> &str {
    folder
        .rsplit('\\')
        .find(|part| !part.is_empty())
        .unwrap_or(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_goes_with_its_site() {
        let address = |page| address_of(page, "ana/shop");
        let github = Some("github.com/ana/shop".to_owned());
        assert_eq!(address("https://GitHub.com/ana/shop/actions"), github);
        let gitlab = Some("git.example.com/ana/shop".to_owned());
        assert_eq!(address("https://ana@git.example.com:8443/x"), gitlab);
        assert_eq!(address("ana/shop"), None);
        assert_eq!(address("https:///x"), None);
    }

    #[test]
    fn the_last_folder_used_goes_first_and_only_once() {
        let mut folders = WorkFolders::default();
        assert!(folders.used("C:/work/shop"));
        assert!(folders.used(r"C:\work\docs\"));
        assert!(folders.used(r"c:\Work\Shop\.claude\worktrees\login"));
        assert!(!folders.used(r"C:\work\shop"));
        assert_eq!(folders.all(), [r"c:\Work\Shop", r"C:\work\docs"]);
    }

    #[test]
    fn folders_that_a_link_cannot_open_are_left_out() {
        let mut folders = WorkFolders::default();
        for folder in ["", r"\\server\share", "/home/ana", "shop"] {
            assert!(!folders.used(folder), "{folder}");
        }
        assert!(folders.used("D:\\"));
        assert_eq!(folders.all(), ["D:\\"]);
        assert_eq!(folder_name("D:\\"), "D:");
        assert_eq!(folder_name(r"C:\work\shop"), "shop");
    }

    #[test]
    fn older_folders_go_after_the_ones_already_seen() {
        let mut folders = WorkFolders::default();
        folders.used(r"C:\work\shop");
        let older = (0..20).map(|index| format!(r"C:\work\{index}"));
        assert!(folders.add_older([r"C:\work\SHOP".to_owned()].into_iter().chain(older)));
        assert_eq!(folders.all().len(), MOST_FOLDERS);
        assert_eq!(folders.all()[..2], [r"C:\work\shop", r"C:\work\0"]);
        assert!(folders.remove(&[r"C:\work\shop".to_owned()]));
        assert!(!folders.remove(&[r"C:\work\shop".to_owned()]));
        assert_eq!(folders.all()[0], r"C:\work\0");
    }
}
