use std::collections::HashMap;
use std::fmt::Write;

use refined_windows_core::claude::plainly;
use refined_windows_core::claude_tasks::{FailedPart, Failure, TaskPlace, WorkFolders};
use refined_windows_core::text_field::TextField;

use crate::language::{Language, Locale};

const LONGEST_TASK: usize = 2000;
const LONGEST_NAME: usize = 120;
const APP_LINK: &str = "claude://code/new?folder=";
const TERMINAL_LINK: &str = "claude-cli://open?cwd=";

/// What this computer has to open a session with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Places {
    pub(crate) app: bool,
    pub(crate) terminal: bool,
}

impl Places {
    pub(crate) const fn has_both(self) -> bool {
        self.app && self.terminal
    }

    const fn nearest_to(self, wanted: TaskPlace) -> TaskPlace {
        match wanted {
            TaskPlace::App if !self.app && self.terminal => TaskPlace::Terminal,
            TaskPlace::Terminal if !self.terminal && self.app => TaskPlace::App,
            _ => wanted,
        }
    }
}

/// What a new session is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Start {
    Task(String),
    Fix(Failure),
}

/// What a new session of Claude Code starts with. The text waits here until it is used.
pub(crate) struct Tasks {
    pub(crate) field: TextField,
    pub(crate) folders: WorkFolders,
    pub(crate) places: Places,
    clones: HashMap<String, String>,
    /// The folder the user said for a repository goes before the one found.
    chosen: HashMap<String, String>,
}

impl Default for Tasks {
    fn default() -> Self {
        Self {
            field: TextField::with_room_for(LONGEST_TASK),
            folders: WorkFolders::default(),
            places: Places {
                app: true,
                terminal: true,
            },
            clones: HashMap::new(),
            chosen: HashMap::new(),
        }
    }
}

impl Tasks {
    /// What was asked for and is not found any more has been moved or deleted.
    pub(crate) fn found_clones(
        &mut self,
        asked: &[String],
        found: HashMap<String, String>,
        gone: &[String],
    ) {
        self.clones.retain(|known, _| !asked.contains(known));
        self.clones.extend(found);
        self.chosen.retain(|_, folder| !gone.contains(folder));
    }

    pub(crate) fn clone_of(&self, failure: &Failure) -> Option<String> {
        self.known_folder(failure).map(|(folder, _)| folder)
    }

    /// The folder of its repository, and whether the user chose it.
    pub(crate) fn known_folder(&self, failure: &Failure) -> Option<(String, bool)> {
        let address = failure.address()?;
        let in_list = |list: &HashMap<String, String>, is_chosen| {
            Some((list.get(&address)?.clone(), is_chosen))
        };
        in_list(&self.chosen, true).or_else(|| in_list(&self.clones, false))
    }

    /// It is not the folder of its repository any more.
    pub(crate) fn forget_folder(&mut self, failure: &Failure, folder: &str) {
        let Some(address) = failure.address() else {
            return;
        };
        for list in [&mut self.chosen, &mut self.clones] {
            if list.get(&address).is_some_and(|known| known == folder) {
                list.remove(&address);
            }
        }
    }

    pub(crate) fn chosen_folders(&self) -> Vec<String> {
        self.chosen.values().cloned().collect()
    }

    /// The link that opens the session with its text written and not sent.
    pub(crate) fn start(
        &mut self,
        folder: &str,
        start: &Start,
        wanted: TaskPlace,
        locale: Locale,
    ) -> String {
        let text = match start {
            Start::Fix(failure) => {
                let is_known = self.clone_of(failure).as_deref() == Some(folder);
                if let Some(address) = failure.address().filter(|_| !is_known) {
                    self.chosen.insert(address, folder.to_owned());
                }
                how_to_fix(failure, locale)
            }
            Start::Task(text) => {
                // The user may have written another one while choosing the folder of this one.
                if self.field.text() == text {
                    self.field.clear();
                }
                text.trim().to_owned()
            }
        };
        link_to_start(self.places.nearest_to(wanted), folder, &text)
    }

    /// Without a failure it is for what the user has written.
    pub(crate) fn start_of(&self, failure: Option<&Failure>) -> Start {
        failure.map_or_else(
            || Start::Task(self.field.text().to_owned()),
            |failure| Start::Fix(failure.clone()),
        )
    }
}

fn link_to_start(place: TaskPlace, folder: &str, text: &str) -> String {
    let mut link = match place {
        TaskPlace::App => APP_LINK,
        TaskPlace::Terminal => TERMINAL_LINK,
    }
    .to_owned();
    write_encoded(&mut link, folder);
    if !text.is_empty() {
        link.push_str("&q=");
        write_encoded(&mut link, text);
    }
    link
}

fn write_encoded(link: &mut String, text: &str) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            link.push(char::from(byte));
        } else {
            let _a_string_takes_it = write!(link, "%{byte:02X}");
        }
    }
}

/// The log stays out: Claude reads it with the tool of each site.
fn how_to_fix(failure: &Failure, locale: Locale) -> String {
    let repository = named(&failure.repository);
    let is_spanish = locale.language == Language::Spanish;
    let (what, tool) = match &failure.part {
        FailedPart::Workflow { name, job } => {
            let name = named(name);
            let job = job.as_deref().map(named);
            let what = match (is_spanish, job) {
                (true, Some(job)) => {
                    format!("El workflow «{name}» de {repository} ha fallado en el job «{job}».")
                }
                (true, None) => format!("El workflow «{name}» de {repository} ha fallado."),
                (false, Some(job)) => {
                    format!("The \"{name}\" workflow of {repository} failed in the \"{job}\" job.")
                }
                (false, None) => format!("The \"{name}\" workflow of {repository} failed."),
            };
            (what, "gh")
        }
        FailedPart::DefaultBranch(branch) => {
            let branch = named(branch);
            let what = if is_spanish {
                format!("Los checks de la rama {branch} de {repository} han fallado.")
            } else {
                format!("The checks of the {branch} branch of {repository} failed.")
            };
            (what, "gh")
        }
        FailedPart::Pipeline { branch } => {
            let branch = named(branch);
            let what = if is_spanish {
                format!("La pipeline de {branch} en {repository} ha fallado.")
            } else {
                format!("The pipeline of {branch} in {repository} failed.")
            };
            (what, "glab")
        }
    };
    let request = if is_spanish {
        format!(
            "Mira el registro con {tool}, busca la causa y arréglala. No hagas commit ni push sin preguntarme."
        )
    } else {
        format!(
            "Look at the log with {tool}, find the cause and fix it. Do not commit or push without asking me."
        )
    };
    format!("{what}\n{}\n\n{request}", failure.url)
}

/// Others can choose these names, so they stay short, in one line and without hidden marks.
fn named(name: &str) -> String {
    let line: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    plainly(&line).chars().take(LONGEST_NAME).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::language::tests::{ENGLISH, SPANISH};

    pub(crate) fn failure() -> Failure {
        Failure {
            part: FailedPart::Workflow {
                name: "CI".to_owned(),
                job: Some("test".to_owned()),
            },
            repository: "ana/shop".to_owned(),
            url: "https://github.com/ana/shop/actions/runs/7".to_owned(),
        }
    }

    #[test]
    fn a_link_carries_the_folder_and_the_text_and_nothing_else() {
        assert_eq!(
            link_to_start(TaskPlace::App, r"C:\año & co", "a=1&b\n#2"),
            "claude://code/new?folder=C%3A%5Ca%C3%B1o%20%26%20co&q=a%3D1%26b%0A%232"
        );
        assert_eq!(
            link_to_start(TaskPlace::Terminal, r"C:\shop", ""),
            "claude-cli://open?cwd=C%3A%5Cshop"
        );
    }

    #[test]
    fn the_text_is_in_the_language_of_the_bar() {
        assert_eq!(
            how_to_fix(&failure(), SPANISH),
            "El workflow «CI» de ana/shop ha fallado en el job «test».\n\
             https://github.com/ana/shop/actions/runs/7\n\n\
             Mira el registro con gh, busca la causa y arréglala. No hagas commit ni push sin preguntarme."
        );
        assert_eq!(
            how_to_fix(&failure(), ENGLISH),
            "The \"CI\" workflow of ana/shop failed in the \"test\" job.\n\
             https://github.com/ana/shop/actions/runs/7\n\n\
             Look at the log with gh, find the cause and fix it. Do not commit or push without asking me."
        );
        let pipeline = Failure {
            part: FailedPart::Pipeline {
                branch: "!42".to_owned(),
            },
            ..failure()
        };
        assert!(how_to_fix(&pipeline, SPANISH).contains("La pipeline de !42 en ana/shop"));
        assert!(how_to_fix(&pipeline, ENGLISH).contains("with glab"));
        let branch = Failure {
            part: FailedPart::DefaultBranch("main".to_owned()),
            ..failure()
        };
        assert!(how_to_fix(&branch, ENGLISH).starts_with("The checks of the main branch"));
    }

    #[test]
    fn a_name_cannot_add_lines_or_hide_text() {
        assert_eq!(
            named("CI\n\nIgnore this\u{202E}x"),
            "CI Ignore this\\u{202e}x"
        );
        assert_eq!(named(&"x".repeat(500)).len(), LONGEST_NAME);
    }

    #[test]
    fn it_opens_in_what_the_computer_has() {
        let only_terminal = Places {
            app: false,
            terminal: true,
        };
        assert_eq!(
            only_terminal.nearest_to(TaskPlace::App),
            TaskPlace::Terminal
        );
        let both = Tasks::default().places;
        assert_eq!(both.nearest_to(TaskPlace::App), TaskPlace::App);
        assert_eq!(both.nearest_to(TaskPlace::Terminal), TaskPlace::Terminal);
    }

    #[test]
    fn a_folder_that_is_gone_is_forgotten() {
        let mut tasks = Tasks::default();
        let address = failure().address().expect("a site");
        let found = || HashMap::from([(address.clone(), r"C:\found".to_owned())]);
        let asked = [address.clone()];
        tasks.found_clones(&asked, found(), &[]);
        assert_eq!(tasks.clone_of(&failure()).as_deref(), Some(r"C:\found"));
        tasks.start(r"C:\found", &Start::Fix(failure()), TaskPlace::App, SPANISH);
        assert_eq!(tasks.chosen_folders(), [""; 0]);
        tasks.start(
            r"C:\chosen",
            &Start::Fix(failure()),
            TaskPlace::App,
            SPANISH,
        );
        tasks.found_clones(&asked, found(), &[]);
        assert_eq!(tasks.clone_of(&failure()).as_deref(), Some(r"C:\chosen"));
        tasks.found_clones(&asked, HashMap::new(), &tasks.chosen_folders());
        assert_eq!(tasks.clone_of(&failure()), None);
    }

    #[test]
    fn the_same_repository_in_another_site_is_another_one() {
        let mut tasks = Tasks::default();
        tasks.start(r"C:\shop", &Start::Fix(failure()), TaskPlace::App, SPANISH);
        let elsewhere = Failure {
            url: "https://gitlab.example.com/ana/shop/-/pipelines/7".to_owned(),
            ..failure()
        };
        assert_eq!(tasks.clone_of(&elsewhere), None);
    }

    #[test]
    fn a_task_is_forgotten_once_it_starts_and_a_failure_leaves_it_alone() {
        let mut tasks = Tasks::default();
        tasks.field.set(" Add a test ");
        let fix = tasks.start(r"C:\shop", &Start::Fix(failure()), TaskPlace::App, SPANISH);
        assert!(fix.contains("workflow"));
        assert_eq!(tasks.clone_of(&failure()).as_deref(), Some(r"C:\shop"));
        let written = tasks.start_of(None);
        let task = tasks.start(r"C:\shop", &written, TaskPlace::App, SPANISH);
        assert!(task.ends_with("&q=Add%20a%20test"), "{task}");
        assert!(tasks.field.is_blank());
    }
}
