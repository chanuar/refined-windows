use refined_windows_core::claude::{
    Answer, Choice, Doing, News, Permission, Place, Question, Report, Request, SessionId, plainly,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The events of Claude Code that are followed. The second value is the first version with it.
pub const FOLLOWED_EVENTS: [(&str, [u32; 3]); 8] = [
    ("SessionStart", [2, 1, 139]),
    ("SessionEnd", [2, 1, 139]),
    ("UserPromptSubmit", [2, 1, 139]),
    ("PreToolUse", [2, 1, 139]),
    (WAITS_FOR_AN_ANSWER, [2, 1, 139]),
    ("Stop", [2, 1, 139]),
    ("StopFailure", [2, 1, 139]),
    ("Interrupt", [2, 1, 335]),
];
pub const WAITS_FOR_AN_ANSWER: &str = "PermissionRequest";

const QUESTIONS_TOOL: &str = "AskUserQuestion";
const PLAN_TOOL: &str = "ExitPlanMode";
/// The desktop app adds to it when it works with another provider.
const DESKTOP_APP: &str = "claude-desktop";
const EDITOR_EXTENSION: &str = "claude-vscode";
const PROGRAMS_WITHOUT_A_PERSON: &str = "sdk";
const LEAVES_THE_SANDBOX: &str = "dangerouslyDisableSandbox";
const LONGEST_TEXT: usize = 400;
const FIELDS_OF_A_TOOL: [&str; 9] = [
    "command",
    "file_path",
    "notebook_path",
    "path",
    "pattern",
    "query",
    "url",
    "questions",
    "plan",
];
const TOOLS_WITH_LARGE_INPUT: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// What the environment of a hook tells about the session that ran it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    pub entrypoint: Option<String>,
    pub app_session: Option<String>,
    pub process: Option<u32>,
    pub at_milliseconds: u64,
}

/// One run of a hook, on the side of Claude Code.
pub struct HookCall {
    caller: Caller,
    input: Map<String, Value>,
}

impl HookCall {
    pub fn read(json: &[u8], caller: Caller) -> Option<Self> {
        let is_a_program = caller
            .entrypoint
            .as_deref()
            .is_some_and(|name| name.starts_with(PROGRAMS_WITHOUT_A_PERSON));
        if is_a_program {
            return None;
        }
        let input: Map<String, Value> = serde_json::from_slice(json).ok()?;
        let call = Self { caller, input };
        let is_from_a_subagent = call.input.contains_key("agent_id");
        (call.waits_for_an_answer() || !is_from_a_subagent).then_some(call)
    }

    /// Looking for the process takes longer than knowing whether the call matters.
    pub const fn comes_from(&mut self, process: Option<u32>) {
        self.caller.process = process;
    }

    pub fn waits_for_an_answer(&self) -> bool {
        text_in(&self.input, "hook_event_name") == Some(WAITS_FOR_AN_ANSWER)
    }

    /// One line for the bar, without what it does not need.
    pub fn message(&self) -> Option<Vec<u8>> {
        let mut input = Map::new();
        for field in [
            "session_id",
            "cwd",
            "hook_event_name",
            "session_title",
            "tool_name",
            "error",
        ] {
            if let Some(value) = self.input.get(field) {
                input.insert(field.to_owned(), value.clone());
            }
        }
        for field in ["prompt", "last_assistant_message"] {
            if let Some(text) = text_in(&self.input, field) {
                input.insert(field.to_owned(), beginning(text).into());
            }
        }
        if let Some(tasks) = self.input.get("background_tasks").and_then(Value::as_array) {
            input.insert("has_tasks".to_owned(), (!tasks.is_empty()).into());
        }
        if let Some(tool_input) = self.input.get("tool_input").and_then(Value::as_object) {
            input.insert("tool_input".to_owned(), self.short_input(tool_input).into());
        }
        let mut line = serde_json::to_vec(&json!({"caller": self.caller, "input": input})).ok()?;
        line.push(b'\n');
        Some(line)
    }

    fn short_input(&self, tool_input: &Map<String, Value>) -> Map<String, Value> {
        let tool = text_in(&self.input, "tool_name").unwrap_or_default();
        let is_whole = self.waits_for_an_answer() && !TOOLS_WITH_LARGE_INPUT.contains(&tool);
        tool_input
            .iter()
            .filter(|(field, _)| is_whole || FIELDS_OF_A_TOOL.contains(&field.as_str()))
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect()
    }

    /// What Claude Code has to read for this answer. Without one it asks the user itself.
    pub fn output_for(&self, answer: &[u8]) -> Option<Vec<u8>> {
        let decision = match serde_json::from_slice(answer).ok()? {
            WrittenAnswer::Allow => json!({"behavior": "allow"}),
            WrittenAnswer::Deny => json!({
                "behavior": "deny",
                "message": "The user denied this from the taskbar.",
            }),
            WrittenAnswer::Chosen(chosen) => {
                json!({"behavior": "allow", "updatedInput": self.answered(&chosen)?})
            }
        };
        serde_json::to_vec(&json!({
            "hookSpecificOutput": {
                "hookEventName": WAITS_FOR_AN_ANSWER,
                "decision": decision,
            }
        }))
        .ok()
    }

    fn answered(&self, chosen: &[Vec<String>]) -> Option<Map<String, Value>> {
        let mut input = self.input.get("tool_input")?.as_object()?.clone();
        let questions = input.get("questions")?.as_array()?;
        if questions.len() != chosen.len() || chosen.iter().any(Vec::is_empty) {
            return None;
        }
        let answers = questions
            .iter()
            .zip(chosen)
            .map(|(question, labels)| {
                let text = question.get("question")?.as_str()?;
                Some((text.to_owned(), Value::from(labels.join(", "))))
            })
            .collect::<Option<Map<_, _>>>()?;
        input.insert("answers".to_owned(), answers.into());
        Some(input)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WrittenAnswer {
    Allow,
    Deny,
    Chosen(Vec<Vec<String>>),
}

pub fn write_answer(answer: Answer) -> Vec<u8> {
    let written = match answer {
        Answer::Allow => WrittenAnswer::Allow,
        Answer::Deny => WrittenAnswer::Deny,
        Answer::Chosen(chosen) => WrittenAnswer::Chosen(chosen),
    };
    serde_json::to_vec(&written).unwrap_or_default()
}

#[derive(Deserialize)]
struct Message {
    caller: Caller,
    input: Told,
}

#[derive(Deserialize)]
struct Told {
    session_id: String,
    #[serde(default)]
    cwd: String,
    hook_event_name: String,
    session_title: Option<String>,
    #[serde(default)]
    prompt: String,
    tool_name: Option<String>,
    #[serde(default)]
    tool_input: Map<String, Value>,
    #[serde(default)]
    last_assistant_message: String,
    #[serde(default)]
    has_tasks: bool,
    error: Option<String>,
}

/// The other end of [`HookCall::message`], on the side of the bar.
pub fn read_message(line: &[u8]) -> Option<(Report, Option<Request>)> {
    let Message { caller, input } = serde_json::from_slice(line).ok()?;
    let tool = input.tool_name.as_deref().unwrap_or_default();
    let request =
        (input.hook_event_name == WAITS_FOR_AN_ANSWER).then(|| request(tool, &input.tool_input));
    let news = match input.hook_event_name.as_str() {
        "SessionStart" => News::Started,
        "SessionEnd" => News::Ended,
        "UserPromptSubmit" => News::Prompted {
            first_line: plainly(input.prompt.trim())
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned(),
        },
        "PreToolUse" | WAITS_FOR_AN_ANSWER => News::Doing(doing(tool, &input.tool_input)),
        "Stop" => News::Finished {
            answer: plainly(input.last_assistant_message.trim()),
            goes_on: input.has_tasks,
        },
        "StopFailure" if input.error.as_deref() == Some("rate_limit") => News::ReachedTheLimit,
        "StopFailure" | "Interrupt" => News::Stopped,
        _ => return None,
    };
    let place = match caller.entrypoint.as_deref() {
        Some(name) if name.starts_with(DESKTOP_APP) => Place::App(caller.app_session),
        Some(EDITOR_EXTENSION) => Place::Editor,
        _ => Place::Terminal,
    };
    let report = Report {
        session: SessionId::new(input.session_id),
        folder: input.cwd,
        place,
        process: caller.process,
        title: input.session_title.map(|title| plainly(&title)),
        at_milliseconds: caller.at_milliseconds,
        news,
    };
    Some((report, request))
}

fn doing(tool: &str, input: &Map<String, Value>) -> Doing {
    let file = || {
        let path = text_in(input, "file_path").or_else(|| text_in(input, "notebook_path"));
        path.map(|path| plainly(file_name(path)))
    };
    match tool {
        "Bash" | "PowerShell" => Doing::RunningACommand,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            file().map_or(Doing::Thinking, Doing::Editing)
        }
        "Read" => file().map_or(Doing::SearchingTheProject, Doing::Reading),
        "Glob" | "Grep" | "LS" | "LSP" => Doing::SearchingTheProject,
        "WebSearch" | "WebFetch" => Doing::SearchingTheWeb,
        "Agent" | "Task" => Doing::LeadingAgents,
        _ => match tool
            .strip_prefix("mcp__")
            .and_then(|name| name.split_once("__"))
        {
            Some((server, _)) => Doing::Using(plainly(&server.replace('_', " "))),
            None => Doing::Thinking,
        },
    }
}

fn request(tool: &str, input: &Map<String, Value>) -> Request {
    let text = |field| text_in(input, field).map(plainly);
    let named = match tool {
        QUESTIONS_TOOL => {
            if let Some(questions) = questions(input) {
                return Request::Questions(questions);
            }
            None
        }
        PLAN_TOOL => Some(Permission::FollowPlan),
        "Bash" | "PowerShell" => text("command").map(|command| Permission::RunCommand {
            command,
            leaves_the_sandbox: input.get(LEAVES_THE_SANDBOX) == Some(&Value::Bool(true)),
        }),
        "Edit" | "MultiEdit" | "Write" => text("file_path").map(Permission::ChangeFile),
        "NotebookEdit" => text("notebook_path").map(Permission::ChangeFile),
        "Read" => text("file_path").map(Permission::ReadFile),
        "WebFetch" => text("url").map(Permission::Visit),
        _ => None,
    };
    Request::Permission(named.unwrap_or_else(|| Permission::UseTool {
        name: plainly(tool),
        input: plainly(&serde_json::to_string_pretty(input).unwrap_or_default()),
    }))
}

fn questions(input: &Map<String, Value>) -> Option<Vec<Question>> {
    #[derive(Deserialize)]
    struct Asked {
        question: String,
        options: Vec<Offered>,
        #[serde(default, rename = "multiSelect")]
        takes_several: bool,
    }
    #[derive(Deserialize)]
    struct Offered {
        label: String,
        #[serde(default)]
        description: String,
    }
    let asked: Vec<Asked> = serde_json::from_value(input.get("questions")?.clone()).ok()?;
    let can_be_answered =
        !asked.is_empty() && asked.iter().all(|question| !question.options.is_empty());
    can_be_answered.then(|| {
        asked
            .into_iter()
            .map(|asked| Question {
                text: plainly(&asked.question),
                takes_several: asked.takes_several,
                choices: asked
                    .options
                    .into_iter()
                    .map(|offered| Choice {
                        label: offered.label,
                        description: plainly(&offered.description),
                    })
                    .collect(),
            })
            .collect()
    })
}

fn text_in<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    fields.get(name)?.as_str()
}

fn beginning(text: &str) -> String {
    text.trim().chars().take(LONGEST_TEXT).collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The version in what `claude --version` prints.
pub(super) fn parse_version(output: &str) -> Option<[u32; 3]> {
    let mut numbers = output
        .split_whitespace()
        .next()?
        .split('.')
        .map(|number| number.parse().ok());
    Some([numbers.next()??, numbers.next()??, numbers.next()??])
}

#[cfg(test)]
mod tests {
    use refined_windows_core::claude::Mood;

    use super::*;

    fn caller(entrypoint: &str) -> Caller {
        Caller {
            entrypoint: Some(entrypoint.to_owned()),
            app_session: entrypoint
                .starts_with(DESKTOP_APP)
                .then(|| "local_1".to_owned()),
            process: Some(42),
            at_milliseconds: 5_500,
        }
    }

    fn call(input: &Value) -> Option<HookCall> {
        HookCall::read(input.to_string().as_bytes(), caller("cli"))
    }

    fn told(input: &Value) -> (Report, Option<Request>) {
        let message = call(input).expect("followed").message().expect("written");
        assert_eq!(message.split(|byte| *byte == b'\n').count(), 2);
        read_message(&message).expect("read back")
    }

    fn event(name: &str, more: &Value) -> Value {
        let mut input = json!({"session_id": "s", "cwd": r"C:\shop", "hook_event_name": name});
        for (field, value) in more.as_object().expect("fields") {
            input[field] = value.clone();
        }
        input
    }

    fn asks(tool: &str, input: &Value) -> Value {
        event(
            WAITS_FOR_AN_ANSWER,
            &json!({"tool_name": tool, "tool_input": input}),
        )
    }

    #[test]
    fn a_report_keeps_who_and_where() {
        let (report, request) = told(&event("SessionStart", &json!({"session_title": "Login"})));
        assert_eq!(request, None);
        assert_eq!(report.news, News::Started);
        assert_eq!(report.session, SessionId::new("s"));
        assert_eq!(report.folder, r"C:\shop");
        assert_eq!(report.place, Place::Terminal);
        assert_eq!(report.process, Some(42));
        assert_eq!(report.title.as_deref(), Some("Login"));
        assert_eq!(report.at_milliseconds, 5_500);
    }

    #[test]
    fn a_session_of_the_desktop_app_brings_its_name_there() {
        for program in [DESKTOP_APP, "claude-desktop-3p"] {
            assert_eq!(
                place_told_by(program),
                Place::App(Some("local_1".to_owned()))
            );
        }
    }

    #[test]
    fn a_session_of_an_editor_is_not_in_a_terminal() {
        assert_eq!(place_told_by(EDITOR_EXTENSION), Place::Editor);
        assert_eq!(place_told_by("cli"), Place::Terminal);
    }

    fn place_told_by(program: &str) -> Place {
        let input = event("SessionStart", &json!({})).to_string();
        let call = HookCall::read(input.as_bytes(), caller(program)).expect("followed");
        let (report, _) = read_message(&call.message().expect("written")).expect("read");
        report.place
    }

    #[test]
    fn programs_and_the_work_of_subagents_are_left_out() {
        let input = event("SessionStart", &json!({})).to_string();
        assert!(HookCall::read(input.as_bytes(), caller("sdk-cli")).is_none());
        let mut works = event("PreToolUse", &json!({"tool_name": "Bash", "agent_id": "a"}));
        assert!(call(&works).is_none());
        works["hook_event_name"] = WAITS_FOR_AN_ANSWER.into();
        assert!(call(&works).is_some());
    }

    #[test]
    fn what_it_does_is_told_without_the_content() {
        let written = event(
            "PreToolUse",
            &json!({
                "tool_name": "Write",
                "tool_input": {"file_path": r"C:\shop\src\cart.rs", "content": "secret"},
                "transcript_path": "private.jsonl",
            }),
        );
        let message = call(&written).expect("followed").message().expect("line");
        let text = String::from_utf8(message).expect("text");
        assert!(!text.contains("secret") && !text.contains("private"));
        let doing_of = |tool: &str, input: &Value| {
            let input = event(
                "PreToolUse",
                &json!({"tool_name": tool, "tool_input": input}),
            );
            told(&input).0.news
        };
        for (tool, input, expected) in [
            (
                "Write",
                json!({"file_path": r"C:\shop\cart.rs"}),
                Doing::Editing("cart.rs".to_owned()),
            ),
            (
                "Read",
                json!({"file_path": "/shop/cart.rs"}),
                Doing::Reading("cart.rs".to_owned()),
            ),
            ("Bash", json!({"command": "ls"}), Doing::RunningACommand),
            ("Grep", json!({"pattern": "x"}), Doing::SearchingTheProject),
            (
                "mcp__issue_tracker__list",
                json!({}),
                Doing::Using("issue tracker".to_owned()),
            ),
            ("TodoWrite", json!({}), Doing::Thinking),
        ] {
            assert_eq!(doing_of(tool, &input), News::Doing(expected));
        }
    }

    #[test]
    fn the_end_of_a_turn_says_how_it_ended() {
        let news = |name: &str, more: &Value| told(&event(name, more)).0.news;
        assert_eq!(
            news(
                "Stop",
                &json!({"last_assistant_message": " Done.\n", "background_tasks": []})
            ),
            News::Finished {
                answer: "Done.".to_owned(),
                goes_on: false
            }
        );
        assert_eq!(
            news("Stop", &json!({"background_tasks": [{"id": "1"}]})),
            News::Finished {
                answer: String::new(),
                goes_on: true
            }
        );
        assert_eq!(
            news("StopFailure", &json!({"error": "rate_limit"})),
            News::ReachedTheLimit
        );
        assert_eq!(
            news("StopFailure", &json!({"error": "server_error"})),
            News::Stopped
        );
        assert_eq!(news("Interrupt", &json!({})), News::Stopped);
    }

    #[test]
    fn a_command_is_shown_whole_and_plainly() {
        let long = format!("echo {}\u{202E}", "a".repeat(5_000));
        let (_, request) = told(&asks("Bash", &json!({"command": long})));
        let Some(Request::Permission(Permission::RunCommand { command, .. })) = request else {
            panic!("a command was expected");
        };
        assert!(command.starts_with("echo aaa") && command.ends_with("a\\u{202e}"));
        assert_eq!(command.len(), 5_005 + "\\u{202e}".len());
    }

    #[test]
    fn a_command_tells_when_it_leaves_the_sandbox() {
        let leaves = |input: &Value| match told(&asks("Bash", input)).1 {
            Some(Request::Permission(Permission::RunCommand {
                leaves_the_sandbox, ..
            })) => leaves_the_sandbox,
            other => panic!("a command was expected, not {other:?}"),
        };
        assert!(leaves(
            &json!({"command": "ls", "dangerouslyDisableSandbox": true})
        ));
        assert!(!leaves(
            &json!({"command": "ls", "dangerouslyDisableSandbox": false})
        ));
        assert!(!leaves(&json!({"command": "ls"})));
    }

    #[test]
    fn other_permissions_say_what_they_are_for() {
        let permission = |tool: &str, input: &Value| told(&asks(tool, input)).1;
        assert_eq!(
            permission("Edit", &json!({"file_path": "a.rs", "new_string": "x"})),
            Some(Request::Permission(Permission::ChangeFile(
                "a.rs".to_owned()
            )))
        );
        assert_eq!(
            permission(PLAN_TOOL, &json!({"plan": "1. x"})),
            Some(Request::Permission(Permission::FollowPlan))
        );
        assert_eq!(
            permission("mcp__mail__send", &json!({"to": "ana@example.com"})),
            Some(Request::Permission(Permission::UseTool {
                name: "mcp__mail__send".to_owned(),
                input: "{\n  \"to\": \"ana@example.com\"\n}".to_owned(),
            }))
        );
    }

    fn two_questions() -> Value {
        asks(
            QUESTIONS_TOOL,
            &json!({"questions": [
                {"question": "Where?", "header": "Place", "options": [
                    {"label": "Cookie", "description": "Safe"}, {"label": "Memory"}
                ]},
                {"question": "Which?", "multiSelect": true, "options": [
                    {"label": "A"}, {"label": "B"}
                ]},
            ]}),
        )
    }

    #[test]
    fn the_answers_go_back_with_the_questions() {
        let input = two_questions();
        let (_, request) = told(&input);
        let request = request.expect("questions");
        assert_eq!(request.mood(), Mood::Asking);
        let Request::Questions(questions) = request else {
            panic!("questions were expected");
        };
        assert_eq!(questions[0].choices[0].description, "Safe");
        assert!(!questions[0].takes_several && questions[1].takes_several);

        let call = call(&input).expect("followed");
        let chosen = |labels: &[&[&str]]| {
            let labels = labels
                .iter()
                .map(|labels| labels.iter().map(|label| (*label).to_owned()).collect())
                .collect();
            call.output_for(&write_answer(Answer::Chosen(labels)))
        };
        let output = chosen(&[&["Cookie"], &["A", "B"]]).expect("an answer");
        let output: Value = serde_json::from_slice(&output).expect("json");
        let decision = &output["hookSpecificOutput"]["decision"];
        assert_eq!(decision["behavior"], "allow");
        assert_eq!(
            decision["updatedInput"]["answers"],
            json!({"Where?": "Cookie", "Which?": "A, B"})
        );
        assert_eq!(
            decision["updatedInput"]["questions"],
            input["tool_input"]["questions"]
        );
        assert_eq!(chosen(&[&["Cookie"]]), None);
        assert_eq!(chosen(&[&["Cookie"], &[]]), None);
    }

    #[test]
    fn only_a_clear_answer_decides() {
        let call = call(&asks("Bash", &json!({"command": "ls"}))).expect("followed");
        let behavior = |answer: &[u8]| {
            let output: Value = serde_json::from_slice(&call.output_for(answer)?).ok()?;
            let decision = &output["hookSpecificOutput"]["decision"]["behavior"];
            decision.as_str().map(str::to_owned)
        };
        assert_eq!(
            behavior(&write_answer(Answer::Allow)).as_deref(),
            Some("allow")
        );
        assert_eq!(
            behavior(&write_answer(Answer::Deny)).as_deref(),
            Some("deny")
        );
        for unclear in [b"".as_slice(), b"{}", b"\"all\"", b"\"allow"] {
            assert_eq!(behavior(unclear), None);
        }
    }

    #[test]
    fn the_version_is_read() {
        assert_eq!(parse_version("2.1.358 (Claude Code)\n"), Some([2, 1, 358]));
        assert_eq!(parse_version("unknown"), None);
    }
}
