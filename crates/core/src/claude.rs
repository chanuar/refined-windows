use crate::claude_tasks::{Failure, TaskPlace};
use crate::time::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RequestId(pub u64);

/// Where the user talks to a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Terminal,
    /// With the name the desktop app gives to the session, when it tells it.
    App(Option<String>),
    /// In the extension of VS Code or of an editor made from it.
    Editor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mood {
    Working,
    Asking,
    WantsPermission,
    Finished,
    OutOfLimit,
    Resting,
}

impl Mood {
    pub const ALL: [Self; 6] = [
        Self::Asking,
        Self::WantsPermission,
        Self::Finished,
        Self::Working,
        Self::OutOfLimit,
        Self::Resting,
    ];

    pub const fn needs_the_user(self) -> bool {
        matches!(self, Self::Asking | Self::WantsPermission)
    }

    /// The lower ones go first, in the bar and in the list.
    pub(crate) const fn rank(self) -> u8 {
        match self {
            Self::Asking | Self::WantsPermission => 0,
            Self::Finished => 1,
            Self::Working => 2,
            Self::OutOfLimit => 3,
            Self::Resting => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Doing {
    #[default]
    Thinking,
    RunningACommand,
    Editing(String),
    Reading(String),
    SearchingTheProject,
    SearchingTheWeb,
    LeadingAgents,
    WaitingForItsTasks,
    Using(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub choices: Vec<Choice>,
    pub takes_several: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Permission {
    RunCommand {
        command: String,
        leaves_the_sandbox: bool,
    },
    ChangeFile(String),
    ReadFile(String),
    Visit(String),
    UseTool {
        name: String,
        input: String,
    },
    /// Its answers are more than yes and no, so it is only answered in Claude.
    FollowPlan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Questions(Vec<Question>),
    Permission(Permission),
}

impl Request {
    pub const fn mood(&self) -> Mood {
        match self {
            Self::Questions(_) => Mood::Asking,
            Self::Permission(_) => Mood::WantsPermission,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    /// For each question, the labels that were chosen.
    Chosen(Vec<Vec<String>>),
}

/// What a session tells about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    Started,
    Prompted {
        first_line: String,
    },
    Doing(Doing),
    Finished {
        answer: String,
        /// Some of its tasks still run, and it goes on when they end.
        goes_on: bool,
    },
    ReachedTheLimit,
    Stopped,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub session: SessionId,
    pub folder: String,
    pub place: Place,
    pub process: Option<u32>,
    pub title: Option<String>,
    pub at_milliseconds: u64,
    pub news: News,
}

impl Report {
    pub(crate) fn at(&self) -> Timestamp {
        Timestamp::from_unix_seconds(i64::try_from(self.at_milliseconds / 1000).unwrap_or(i64::MAX))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mascot {
    #[default]
    Flame,
    Cat,
    Fox,
    Ghost,
}

impl Mascot {
    pub const ALL: [Self; 4] = [Self::Flame, Self::Cat, Self::Fox, Self::Ghost];

    pub const fn looks(self) -> usize {
        match self {
            Self::Flame | Self::Fox | Self::Ghost => 4,
            Self::Cat => 6,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Flame => "flame",
            Self::Cat => "cat",
            Self::Fox => "fox",
            Self::Ghost => "ghost",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mascot| mascot.id() == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeOption {
    Mascots,
    Motion,
    Cards,
    FinishCards,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Neighbor {
    Previous,
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaudeCommand {
    ShowList,
    ShowOptions,
    OpenSession(SessionId),
    CloseSession(SessionId),
    CloseWhileItWorks(SessionId),
    KeepOpen,
    ShowRequest(RequestId),
    ShowNeighbor(Neighbor),
    HideCard,
    Allow(RequestId),
    Deny(RequestId),
    Choose(RequestId, usize),
    SendChoices(RequestId),
    AnswerInClaude(RequestId),
    ChooseMascot(Mascot),
    /// Without one, each project has its own.
    ChooseLook(Option<usize>),
    Switch(ClaudeOption),
    ShowNewTask,
    EditTask,
    SetTask(String),
    /// In the folder used last.
    StartTask,
    StartTaskIn(String, Option<Failure>),
    ChooseFolder(Option<Failure>),
    OpenTasksIn(TaskPlace),
    Fix(Failure),
}

const WORKTREES: &str = "/.claude/worktrees/";

/// The folder of the project, also for a session that works in a copy of it.
pub(crate) fn project_of(folder: &str) -> String {
    let folder = folder.replace('\\', "/");
    let project = folder
        .find(WORKTREES)
        .map_or(folder.as_str(), |end| &folder[..end]);
    project.trim_end_matches('/').to_owned()
}

/// What could show a text in another way than it is, like marks that turn its direction, is
/// written out.
pub fn plainly(text: &str) -> String {
    text.chars()
        .flat_map(|character| {
            let misleads = matches!(
                character,
                '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}'
                    | '\u{FEFF}'
                    | '\u{E0000}'..='\u{E007F}'
            ) || (character.is_control() && !matches!(character, '\n' | '\t'));
            if character == '\r' {
                Vec::new()
            } else if misleads {
                character.escape_unicode().collect()
            } else {
                vec![character]
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_of_a_project_belongs_to_it() {
        for folder in [
            r"C:\work\shop",
            r"C:\work\shop\",
            r"C:\work\shop\.claude\worktrees\login",
        ] {
            assert_eq!(project_of(folder), "C:/work/shop");
        }
    }

    #[test]
    fn hidden_marks_of_a_command_are_written_out() {
        assert_eq!(
            plainly("echo hi\r\n\tls\u{202E}x"),
            "echo hi\n\tls\\u{202e}x"
        );
        assert_eq!(plainly("a\u{8}b"), "a\\u{8}b");
        assert_eq!(
            plainly("git commit -m \"año 🚀\""),
            "git commit -m \"año 🚀\""
        );
    }

    #[test]
    fn mascots_are_saved_by_name() {
        for mascot in Mascot::ALL {
            assert_eq!(Mascot::from_id(mascot.id()), Some(mascot));
        }
        assert_eq!(Mascot::from_id("wave"), None);
    }
}
