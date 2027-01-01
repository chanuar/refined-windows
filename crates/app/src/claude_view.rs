use std::collections::HashMap;
use std::time::{Duration, Instant};

use refined_windows_core::claude::{
    Answer, ClaudeCommand, Mood, News, Place, Report, RequestId, SessionId,
};
use refined_windows_core::claude_requests::Progress;
use refined_windows_core::claude_sessions::{Event, Session, Sessions};
use refined_windows_core::claude_tasks::Failure;
use refined_windows_core::scene::{Scene, TextMetrics};
use refined_windows_core::text_field::TextEdit;
use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::UsageLimits;
use refined_windows_shell::PillView;

use crate::claude_card::{finish_card, request_card};
use crate::claude_folders::Job;
use crate::claude_hooks::HooksRemoval;
use crate::claude_link::{self, ClaudeLink, Incoming, Reply};
use crate::claude_panel::{ClaudeList, claude_list, claude_options};
use crate::claude_pill::{Stage, claude_pill};
use crate::claude_task_scenes::{ask_folder, new_task};
use crate::claude_tasks::{Start, Tasks};
use crate::format;
use crate::language::Locale;
use crate::local_time::to_local;
use crate::on_demand::OnDemand;
use crate::scrolled_list::ListLayout;
use crate::settings::ClaudeSettings;
use crate::theme::Palette;

const NOTICE_LASTS: Duration = Duration::from_secs(8);
const NOTICE_EVERY: Duration = Duration::from_millis(500);
/// The panel says for how many minutes each session works.
const PANEL_EVERY: Duration = Duration::from_secs(10);
const REST_EVERY: Duration = Duration::from_secs(30);
/// The percentages arrive rounded.
const ALL_OF_IT: f64 = 99.5;

/// What the pill, the panel and the card are drawn with.
#[derive(Clone, Copy)]
pub(crate) struct Drawing<'a> {
    pub(crate) settings: &'a ClaudeSettings,
    pub(crate) palette: &'a Palette,
    pub(crate) metrics: &'a dyn TextMetrics,
    pub(crate) locale: Locale,
    pub(crate) now: Timestamp,
}

impl<'a> Drawing<'a> {
    fn on(self, sessions: &'a Sessions, limit_is_back: Option<Timestamp>) -> Stage<'a> {
        let back = limit_is_back.and_then(to_local);
        Stage {
            sessions,
            settings: self.settings,
            limit_is_back: back
                .zip(to_local(self.now))
                .map(|(back, today)| format::on_moment(today, back, self.locale)),
            palette: self.palette,
            metrics: self.metrics,
            locale: self.locale,
        }
    }
}

/// While any panel is open the card waits, and its mascot is back in the bar.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum OpenPanel {
    #[default]
    None,
    Ours,
    Another,
}

/// Why the bar does not hear the sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    Settings,
    Listening,
    HooksLeft,
}

impl Trouble {
    pub(crate) const fn told_in(self, locale: Locale) -> &'static str {
        match self {
            Self::Settings => locale.pick(
                "No se han podido cambiar los ajustes de Claude Code",
                "The settings of Claude Code could not be changed",
            ),
            Self::Listening => locale.pick(
                "No se puede recibir lo que cuenta Claude Code. Se volverá a intentar.",
                "What Claude Code tells cannot be received. It will be tried again.",
            ),
            Self::HooksLeft => locale.pick(
                "No se han podido quitar los hooks de los ajustes de Claude Code. Se volverá a intentar al abrir la aplicación.",
                "The hooks could not be removed from the settings of Claude Code. It will be tried again when the app opens.",
            ),
        }
    }
}

/// What became of closing a session from the panel.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum Closing {
    #[default]
    No,
    /// It works, so it is asked first.
    Asked(SessionId),
    Failed,
}

/// What the panel shows.
#[derive(Default, PartialEq, Eq)]
enum View {
    #[default]
    List,
    Options,
    NewTask,
    AskFolder(Failure),
}

#[derive(Default)]
pub(crate) struct ClaudeState {
    link: OnDemand<ClaudeLink>,
    hooks_removal: Option<HooksRemoval>,
    pub(crate) sessions: Sessions,
    replies: HashMap<RequestId, Reply>,
    hooks_failed: bool,
    is_deaf: bool,
    view: View,
    tasks: Tasks,
    /// The link of a new session, for who can open it.
    pub(crate) starts: Option<String>,
    /// The failure whose folder is being checked, until the user does something else.
    checking: Option<Failure>,
    /// The user has to be asked for a folder, and the panel is not open.
    asks_for_a_folder: bool,
    closing: Closing,
    notice: Option<Notice>,
    open_panel: OpenPanel,
    limit_is_back: Option<Timestamp>,
    pub(crate) list: ListLayout,
}

/// A session has finished. It goes away by itself, but not while the pointer is over it.
struct Notice {
    session: SessionId,
    left: Duration,
    counts_since: Option<Instant>,
    is_hovered: bool,
}

impl Notice {
    const fn new(session: SessionId) -> Self {
        Self {
            session,
            left: NOTICE_LASTS,
            counts_since: None,
            is_hovered: false,
        }
    }

    fn is_over(&self, now: Instant) -> bool {
        self.counts_since
            .is_some_and(|since| now.duration_since(since) >= self.left)
    }

    /// It only counts while the user can see it.
    fn count(&mut self, now: Instant) {
        if !self.is_hovered {
            self.counts_since.get_or_insert(now);
        }
    }

    fn hover(&mut self, is_hovered: bool, now: Instant) {
        self.is_hovered = is_hovered;
        if is_hovered && let Some(since) = self.counts_since.take() {
            self.left = self.left.saturating_sub(now.duration_since(since));
        }
    }
}

impl ClaudeState {
    pub(crate) fn started_by(
        start: impl Fn() -> Option<ClaudeLink> + 'static,
        hooks_removal: HooksRemoval,
    ) -> Self {
        Self {
            link: OnDemand::started_by(start),
            hooks_removal: Some(hooks_removal),
            ..Self::default()
        }
    }

    pub(crate) fn start_if(&mut self, is_on: bool) {
        self.run_while(is_on);
        if !is_on && let Some(removal) = &self.hooks_removal {
            removal.resume();
        }
    }

    pub(crate) fn run_while(&mut self, is_on: bool) {
        if is_on && let Some(removal) = &self.hooks_removal {
            removal.forget_failure();
        }
        self.link.run_while(is_on);
        if !is_on || self.link.running.is_none() {
            self.is_deaf = is_on;
            self.hooks_failed = false;
        }
    }

    pub(crate) fn trouble(&self) -> Option<Trouble> {
        let removal = self.hooks_removal.as_ref();
        if self.hooks_failed {
            Some(Trouble::Settings)
        } else if self.is_deaf {
            Some(Trouble::Listening)
        } else if removal.is_some_and(HooksRemoval::has_failed) {
            Some(Trouble::HooksLeft)
        } else {
            None
        }
    }

    pub(crate) const fn is_running(&self) -> bool {
        self.link.running.is_some()
    }

    pub(crate) fn turn_off(&mut self) {
        let link = std::mem::take(&mut self.link);
        if let Some(link) = &link.running {
            link.ask(Job::Forget);
        }
        let hooks_removal = self.hooks_removal.take();
        if let Some(removal) = &hooks_removal {
            removal.start();
        }
        *self = Self {
            link,
            hooks_removal,
            ..Self::default()
        };
        self.link.run_while(false);
    }

    fn ask(&self, job: Job) {
        if let Some(link) = &self.link.running {
            link.ask(job);
        }
    }

    pub(crate) fn take(&mut self, settings: &ClaudeSettings, now: Instant, locale: Locale) {
        let news: Vec<Incoming> = self
            .link
            .running
            .as_ref()
            .map_or_default(|link| link.take().collect());
        for incoming in news {
            self.hear(incoming, settings, now, locale);
        }
        let requests = &self.sessions.requests;
        self.replies.retain(|id, _| requests.has(*id));
        let is_over = |notice: &Notice| {
            let session = self.sessions.get(&notice.session);
            let has_finished =
                session.is_some_and(|session| self.sessions.mood_of(session) == Mood::Finished);
            !has_finished || notice.is_over(now)
        };
        if self.notice.as_ref().is_some_and(is_over) {
            self.notice = None;
        }
    }

    fn hear(
        &mut self,
        incoming: Incoming,
        settings: &ClaudeSettings,
        now: Instant,
        locale: Locale,
    ) {
        match incoming {
            Incoming::Told(report) => {
                self.remember_folder(&report);
                let is_free = self.open_panel != OpenPanel::Ours
                    && self.sessions.requests.on_card().is_none();
                if let Some(Event::Finished(session)) = self.sessions.hear(report)
                    && settings.finish_cards
                    && is_free
                {
                    self.notice = Some(Notice::new(session));
                }
            }
            Incoming::WasOpen(report) => {
                let folder = report.folder.clone();
                if self.sessions.was_open(report) && self.tasks.folders.add_older([folder]) {
                    self.save_folders();
                }
            }
            Incoming::Asked {
                id,
                report,
                request,
                reply,
            } => {
                if !self.sessions.ask(id, report, request) {
                    return;
                }
                self.replies.insert(id, reply);
                let is_free = self.open_panel != OpenPanel::Ours
                    && self.sessions.requests.on_card().is_none();
                if settings.cards && is_free {
                    self.show(id, now);
                }
            }
            Incoming::Withdrawn(id) => {
                self.sessions.requests.remove(id, now);
            }
            Incoming::ProcessEnded {
                process,
                at_milliseconds,
            } => self.sessions.process_ended(process, at_milliseconds),
            Incoming::NotClosed(session) => {
                if self.sessions.get(&session).is_some() {
                    self.sessions.put_away(&session);
                    self.closing = Closing::Failed;
                }
            }
            Incoming::HooksReady(are_ready) => self.hooks_failed = !are_ready,
            Incoming::Listening(listens) => self.is_deaf = !listens,
            Incoming::Folders(known) => {
                let has_newer = !self.tasks.folders.all().is_empty();
                if self.tasks.folders.add_older(known) && has_newer {
                    self.save_folders();
                }
            }
            Incoming::Surveyed { places, gone } => {
                self.tasks.places = places;
                if self.tasks.folders.remove(&gone) {
                    self.save_folders();
                }
            }
            Incoming::Clones { asked, found, gone } => {
                self.tasks.found_clones(&asked, found, &gone);
                self.offer_the_clone_first();
            }
            Incoming::Checked {
                failure,
                folder,
                is_right,
            } => {
                if self
                    .checking
                    .take_if(|checked| *checked == failure)
                    .is_none()
                {
                    return;
                }
                if !is_right {
                    self.tasks.forget_folder(&failure, &folder);
                }
                // A search that ended meanwhile may know better.
                if self.tasks.clone_of(&failure).as_deref() == Some(&folder) {
                    self.start(&folder, &Start::Fix(failure), settings, locale);
                } else {
                    self.fix(&failure);
                    self.asks_for_a_folder = self.checking.is_none();
                }
            }
            Incoming::Chosen { folder, start } => {
                self.start(&folder, &start, settings, locale);
            }
        }
    }

    /// Opening the wrong repository would be worse than asking, so its folder is looked at first.
    fn fix(&mut self, failure: &Failure) {
        if let Some((folder, is_chosen)) = self.tasks.known_folder(failure) {
            self.checking = Some(failure.clone());
            self.ask(Job::Check {
                failure: failure.clone(),
                folder,
                is_chosen,
            });
        } else {
            self.view = View::AskFolder(failure.clone());
            self.ask(Job::Survey(self.tasks.folders.all().to_vec()));
            self.find_clones(failure.address().into_iter().collect());
        }
    }

    fn leave_the_fix(&mut self) {
        self.checking = None;
        self.asks_for_a_folder = false;
    }

    pub(crate) fn take_question_about_a_folder(&mut self) -> bool {
        std::mem::take(&mut self.asks_for_a_folder)
    }

    /// It was found while the user was asked for it.
    fn offer_the_clone_first(&mut self) {
        let View::AskFolder(failure) = &self.view else {
            return;
        };
        if let Some(folder) = self.tasks.clone_of(failure)
            && self.tasks.folders.used(&folder)
        {
            self.save_folders();
        }
    }

    fn remember_folder(&mut self, report: &Report) {
        if !self.sessions.is_news(report) {
            return;
        }
        let folders = &mut self.tasks.folders;
        let changed = match report.news {
            News::Prompted { .. } => folders.used(&report.folder),
            News::Ended => false,
            _ => folders.add_older([report.folder.clone()]),
        };
        if changed {
            self.save_folders();
        }
    }

    fn save_folders(&self) {
        self.ask(Job::Save(self.tasks.folders.all().to_vec()));
    }

    /// Before the user asks to fix something of them.
    pub(crate) fn find_clones(&self, repositories: Vec<String>) {
        if !repositories.is_empty() {
            self.ask(Job::FindClones {
                repositories,
                folders: self.tasks.folders.all().to_vec(),
                chosen: self.tasks.chosen_folders(),
            });
        }
    }

    fn start(&mut self, folder: &str, start: &Start, settings: &ClaudeSettings, locale: Locale) {
        if self.tasks.folders.used(folder) {
            self.save_folders();
        }
        let link = self.tasks.start(folder, start, settings.opens_in, locale);
        self.starts = Some(link);
    }

    pub(crate) fn typed(&mut self, edit: &TextEdit) {
        self.tasks.field.edit(edit);
    }

    /// Whether the panel is where a task starts.
    pub(crate) fn is_about_a_task(&self) -> bool {
        self.is_running() && matches!(self.view, View::NewTask | View::AskFolder(_))
    }

    fn show(&mut self, id: RequestId, now: Instant) {
        self.notice = None;
        self.sessions.requests.show(id, now);
    }

    /// The next readings already talk about the window after, so the time is kept until it comes.
    pub(crate) fn follow_the_limit(&mut self, limits: Option<&UsageLimits>, now: Timestamp) {
        let waits = self
            .sessions
            .in_order()
            .iter()
            .any(|session| self.sessions.mood_of(session) == Mood::OutOfLimit);
        if !waits {
            self.limit_is_back = None;
        } else if self.limit_is_back.is_none_or(|back| back > now) {
            let next = limits.and_then(end_of_the_limit).filter(|back| *back > now);
            self.limit_is_back = next.or(self.limit_is_back);
        }
        self.sessions.rest(now, self.limit_is_back);
    }

    pub(crate) fn pill(&self, drawing: Drawing<'_>) -> Option<PillView> {
        self.link.running.as_ref()?;
        let stage = drawing.on(&self.sessions, self.limit_is_back);
        Some(claude_pill(&stage, self.away_from_the_bar()))
    }

    fn away_from_the_bar(&self) -> Option<&SessionId> {
        self.on_card()
            .filter(|_| self.open_panel == OpenPanel::None)
    }

    pub(crate) fn on_card(&self) -> Option<&SessionId> {
        match self.sessions.requests.on_card() {
            Some((_, waiting)) => Some(&waiting.session),
            None => self.notice.as_ref().map(|notice| &notice.session),
        }
    }

    pub(crate) fn card(&self, drawing: Drawing<'_>, room: f32) -> Option<PillView> {
        let stage = &drawing.on(&self.sessions, self.limit_is_back);
        let session = self.sessions.get(self.on_card()?)?;
        Some(match self.sessions.requests.on_card() {
            Some(waiting) => request_card(stage, session, waiting, room),
            None => finish_card(stage, session),
        })
    }

    pub(crate) fn card_in_sight(&mut self, now: Instant) {
        if let Some(notice) = &mut self.notice {
            notice.count(now);
        }
    }

    pub(crate) fn hover_card(&mut self, is_hovered: bool, now: Instant) {
        if let Some(notice) = &mut self.notice {
            notice.hover(is_hovered, now);
        }
    }

    pub(crate) fn panel(&mut self, drawing: Drawing<'_>) -> Scene {
        let stage = drawing.on(&self.sessions, self.limit_is_back);
        match &self.view {
            View::List => {}
            View::Options => return claude_options(&stage),
            View::NewTask => return new_task(&stage, &self.tasks),
            View::AskFolder(failure) => return ask_folder(&stage, &self.tasks, failure),
        }
        let (scene, list) = claude_list(&ClaudeList {
            stage,
            scrolled: self.list.scrolled,
            closing: &self.closing,
            trouble: self.trouble(),
            now: drawing.now,
        });
        self.list = list;
        scene
    }

    /// Whether the settings changed too.
    pub(crate) fn run(
        &mut self,
        command: &ClaudeCommand,
        settings: &mut ClaudeSettings,
        at: (Timestamp, Instant),
        locale: Locale,
    ) -> bool {
        let (now, instant) = at;
        match command {
            ClaudeCommand::ShowList => self.view = View::List,
            ClaudeCommand::ShowOptions => {
                self.view = View::Options;
                self.closing = Closing::No;
            }
            ClaudeCommand::OpenSession(session) => self.open(session, now),
            ClaudeCommand::CloseSession(session) => self.ask_to_close(session),
            ClaudeCommand::CloseWhileItWorks(session) => self.close(session),
            ClaudeCommand::KeepOpen => self.closing = Closing::No,
            ClaudeCommand::ShowRequest(id) => self.show(*id, instant),
            ClaudeCommand::ShowNeighbor(neighbor) => {
                self.sessions.requests.show_neighbor(*neighbor, instant);
            }
            ClaudeCommand::HideCard => self.hide_card(now),
            ClaudeCommand::Allow(id) => self.permit(*id, Answer::Allow, instant),
            ClaudeCommand::Deny(id) => self.permit(*id, Answer::Deny, instant),
            ClaudeCommand::Choose(id, choice) => {
                let progress = self.sessions.requests.choose(*id, *choice, instant);
                self.go_on(*id, progress, instant);
            }
            ClaudeCommand::SendChoices(id) => {
                let progress = self.sessions.requests.send_choices(*id, instant);
                self.go_on(*id, progress, instant);
            }
            ClaudeCommand::AnswerInClaude(id) => {
                let session = self
                    .sessions
                    .requests
                    .on_card()
                    .filter(|(_, waiting)| waiting.id == *id)
                    .map(|(_, waiting)| waiting.session.clone());
                if let Some(session) = session {
                    self.open(&session, now);
                    self.sessions.requests.hide();
                }
            }
            ClaudeCommand::ChooseMascot(mascot) => {
                settings.mascot = *mascot;
                settings.look = None;
                return true;
            }
            ClaudeCommand::ChooseLook(look) => {
                settings.look = *look;
                return true;
            }
            ClaudeCommand::Switch(option) => {
                settings.switch(*option);
                return true;
            }
            ClaudeCommand::OpenTasksIn(place) => {
                settings.opens_in = *place;
                return true;
            }
            ClaudeCommand::ShowNewTask
            | ClaudeCommand::EditTask
            | ClaudeCommand::SetTask(_)
            | ClaudeCommand::StartTask
            | ClaudeCommand::StartTaskIn(..)
            | ClaudeCommand::ChooseFolder(_)
            | ClaudeCommand::Fix(_) => self.run_task(command, settings, locale),
        }
        false
    }

    fn run_task(&mut self, command: &ClaudeCommand, settings: &ClaudeSettings, locale: Locale) {
        self.leave_the_fix();
        match command {
            ClaudeCommand::ShowNewTask => {
                self.view = View::NewTask;
                self.closing = Closing::No;
                self.ask(Job::Survey(self.tasks.folders.all().to_vec()));
            }
            ClaudeCommand::SetTask(text) => self.tasks.field.set(text),
            ClaudeCommand::StartTask => match self.tasks.folders.all().first().cloned() {
                Some(folder) => {
                    let start = self.tasks.start_of(None);
                    self.start(&folder, &start, settings, locale);
                }
                None => self.choose_folder(None, locale),
            },
            ClaudeCommand::StartTaskIn(folder, failure) => {
                let start = self.tasks.start_of(failure.as_ref());
                self.start(folder, &start, settings, locale);
            }
            ClaudeCommand::ChooseFolder(failure) => self.choose_folder(failure.as_ref(), locale),
            ClaudeCommand::Fix(failure) => self.fix(failure),
            _ => {}
        }
    }

    fn choose_folder(&self, failure: Option<&Failure>, locale: Locale) {
        let title = locale.pick(
            "Elige la carpeta para Claude",
            "Choose the folder for Claude",
        );
        let start = self.tasks.start_of(failure);
        self.ask(Job::Choose { title, start });
    }

    fn open(&mut self, session: &SessionId, now: Timestamp) {
        if let Some(open) = self.sessions.get(session) {
            claude_link::open(open);
        }
        self.sessions.seen(session, now);
        self.notice = None;
    }

    fn hide_card(&mut self, now: Timestamp) {
        self.sessions.requests.hide();
        if let Some(notice) = self.notice.take() {
            self.sessions.seen(&notice.session, now);
        }
    }

    fn ask_to_close(&mut self, id: &SessionId) {
        let Some(session) = self.sessions.get(id) else {
            return;
        };
        let mood = self.sessions.mood_of(session);
        let is_busy = mood == Mood::Working || mood.needs_the_user();
        if is_busy && ends_with_its_terminal(session).is_some() {
            self.closing = Closing::Asked(id.clone());
        } else {
            self.close(id);
        }
    }

    /// Only the ones of a terminal can be closed. The rest just leave the bar.
    fn close(&mut self, id: &SessionId) {
        self.closing = Closing::No;
        let process = self.sessions.get(id).and_then(ends_with_its_terminal);
        match (process, &self.link.running) {
            (Some(process), Some(link)) => link.close(id.clone(), process),
            _ => self.sessions.put_away(id),
        }
    }

    fn permit(&mut self, id: RequestId, answer: Answer, now: Instant) {
        if self.sessions.requests.listens_to(id, now) {
            self.answer(id, answer, now);
        }
    }

    fn go_on(&mut self, id: RequestId, progress: Progress, now: Instant) {
        if let Progress::Complete(labels) = progress {
            self.answer(id, Answer::Chosen(labels), now);
        }
    }

    fn answer(&mut self, id: RequestId, answer: Answer, now: Instant) {
        if let Some(reply) = self.replies.remove(&id) {
            reply.send(answer);
        }
        self.sessions.requests.remove(id, now);
    }

    pub(crate) fn tick(&self) -> Option<Duration> {
        if self.notice.is_some() {
            return Some(NOTICE_EVERY);
        }
        if self.open_panel == OpenPanel::Ours {
            return Some(PANEL_EVERY);
        }
        let changes_by_itself = self.sessions.in_order().iter().any(|session| {
            matches!(
                self.sessions.mood_of(session),
                Mood::Finished | Mood::OutOfLimit
            )
        });
        changes_by_itself.then_some(REST_EVERY)
    }

    /// The list already says what the card said.
    pub(crate) fn panel_opened(&mut self, is_ours: bool) {
        self.open_panel = if is_ours {
            OpenPanel::Ours
        } else {
            OpenPanel::Another
        };
        self.notice = None;
        self.leave_the_fix();
        if is_ours {
            self.sessions.requests.hide();
        }
    }

    pub(crate) fn panel_closed(&mut self) {
        self.open_panel = OpenPanel::None;
        self.view = View::List;
        self.closing = Closing::No;
        self.leave_the_fix();
        self.list = ListLayout::default();
    }
}

fn ends_with_its_terminal(session: &Session) -> Option<u32> {
    session.process.filter(|_| session.place == Place::Terminal)
}

fn end_of_the_limit(limits: &UsageLimits) -> Option<Timestamp> {
    let weekly = limits
        .weekly
        .filter(|weekly| weekly.used.value() >= ALL_OF_IT);
    weekly.or(limits.short)?.resets_at
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use refined_windows_core::claude::{
        Choice, ClaudeOption, Mascot, Permission, Question, Request,
    };
    use refined_windows_core::claude_tasks::TaskPlace;
    use refined_windows_core::scene::Shape;
    use refined_windows_core::usage::{Percent, UsageWindow};

    use super::*;
    use crate::account_view::tests::texts;
    use crate::claude_tasks::tests::failure;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;

    pub(crate) const NOW: Timestamp = Timestamp::from_unix_seconds(1_900_000_000);
    const DEAF: Duration = Duration::from_millis(500);

    pub(crate) fn all_texts(shapes: &[Shape]) -> Vec<String> {
        shapes
            .iter()
            .flat_map(|shape| match shape {
                Shape::Text { text, .. } => vec![text.clone()],
                Shape::Clipped { shapes, .. } | Shape::Reacting { still: shapes, .. } => {
                    all_texts(shapes)
                }
                _ => Vec::new(),
            })
            .collect()
    }

    pub(crate) fn report(session: &str, news: News) -> Report {
        Report {
            session: SessionId::new(session),
            folder: format!("C:/work/{session}"),
            place: Place::Terminal,
            process: Some(7),
            title: Some(format!("Task of {session}")),
            at_milliseconds: 1_900_000_000_000,
            news,
        }
    }

    pub(crate) fn works() -> News {
        News::Prompted {
            first_line: "Go".to_owned(),
        }
    }

    pub(crate) fn finished() -> News {
        News::Finished {
            answer: "All the tests pass.".to_owned(),
            goes_on: false,
        }
    }

    pub(crate) fn command(text: &str) -> Request {
        Request::Permission(Permission::RunCommand {
            command: text.to_owned(),
            leaves_the_sandbox: false,
        })
    }

    pub(crate) fn question(takes_several: bool) -> Question {
        let choice = |label: &str| Choice {
            label: label.to_owned(),
            description: format!("About {label}"),
        };
        Question {
            text: "Where do I keep it?".to_owned(),
            choices: vec![choice("Memory"), choice("Disk")],
            takes_several,
        }
    }

    type Heard = Arc<Mutex<Option<Vec<u8>>>>;

    struct Bar {
        state: ClaudeState,
        settings: ClaudeSettings,
        now: Instant,
        last_id: u64,
    }

    impl Bar {
        fn new() -> Self {
            Self {
                state: ClaudeState::default(),
                settings: ClaudeSettings::default(),
                now: Instant::now(),
                last_id: 0,
            }
        }

        fn told(&mut self, session: &str, news: News) {
            let told = Incoming::Told(report(session, news));
            self.state.hear(told, &self.settings, self.now, SPANISH);
        }

        fn asked(&mut self, session: &str, request: Request) -> Heard {
            self.last_id += 1;
            let (reply, heard) = Reply::heard_by();
            let asked = Incoming::Asked {
                id: RequestId(self.last_id),
                report: report(session, works()),
                request,
                reply,
            };
            self.state.hear(asked, &self.settings, self.now, SPANISH);
            heard
        }

        fn checked(&mut self, folder: &str, is_right: bool) {
            let checked = Incoming::Checked {
                failure: failure(),
                folder: folder.to_owned(),
                is_right,
            };
            self.state.hear(checked, &self.settings, self.now, SPANISH);
        }

        fn found(&mut self, folder: &str) {
            let repository = failure().address().expect("a page");
            let found = Incoming::Clones {
                asked: vec![repository.clone()],
                found: [(repository, folder.to_owned())].into(),
                gone: Vec::new(),
            };
            self.state.hear(found, &self.settings, self.now, SPANISH);
        }

        fn does(&mut self, command: &ClaudeCommand) -> bool {
            let at = (NOW, self.now);
            self.state.run(command, &mut self.settings, at, SPANISH)
        }

        fn later(&mut self, time: Duration) {
            self.now += time;
            self.state.take(&self.settings, self.now, SPANISH);
        }

        fn on_card(&self) -> Option<&str> {
            self.state.on_card().map(SessionId::as_str)
        }

        fn card(&mut self) -> Option<PillView> {
            self.state.card_in_sight(self.now);
            self.state.card(self.drawing(), 1000.0)
        }

        const fn drawing(&self) -> Drawing<'_> {
            Drawing {
                settings: &self.settings,
                palette: &PALETTE,
                metrics: &FixedWidthText,
                locale: SPANISH,
                now: NOW,
            }
        }
    }

    static PALETTE: Palette = Palette::dark();

    fn answer_of(heard: &Heard) -> Option<String> {
        let answer = heard.lock().expect("alive").clone()?;
        Some(String::from_utf8(answer).expect("text"))
    }

    #[test]
    fn a_new_request_waits_behind_the_one_on_the_card() {
        let mut bar = Bar::new();
        let first = bar.asked("a", command("npm test"));
        let second = bar.asked("b", command("npm start"));
        assert_eq!(bar.on_card(), Some("a"));
        bar.later(DEAF);
        bar.does(&ClaudeCommand::Allow(RequestId(1)));
        assert_eq!(answer_of(&first).as_deref(), Some("\"allow\""));
        assert_eq!(bar.on_card(), Some("b"));
        bar.does(&ClaudeCommand::Allow(RequestId(2)));
        assert_eq!(answer_of(&second), None, "the click was for the other card");
        bar.later(DEAF);
        bar.does(&ClaudeCommand::Deny(RequestId(2)));
        assert_eq!(answer_of(&second).as_deref(), Some("\"deny\""));
        assert_eq!(bar.on_card(), None);
    }

    #[test]
    fn a_minimized_request_is_not_answered_and_a_new_one_opens_its_card() {
        let mut bar = Bar::new();
        let first = bar.asked("a", command("npm test"));
        bar.does(&ClaudeCommand::HideCard);
        bar.later(DEAF);
        assert_eq!(bar.on_card(), None);
        bar.does(&ClaudeCommand::Allow(RequestId(1)));
        assert_eq!(answer_of(&first), None);
        bar.asked("b", command("npm start"));
        assert_eq!(bar.on_card(), Some("b"));
        bar.does(&ClaudeCommand::ShowRequest(RequestId(1)));
        assert_eq!(bar.on_card(), Some("a"));
    }

    #[test]
    fn nothing_opens_over_the_list_nor_without_its_option() {
        let mut bar = Bar::new();
        bar.state.panel_opened(true);
        bar.asked("a", command("npm test"));
        bar.told("b", finished());
        assert_eq!(bar.on_card(), None);
        bar.state.panel_closed();
        bar.does(&ClaudeCommand::Switch(ClaudeOption::Cards));
        bar.does(&ClaudeCommand::Switch(ClaudeOption::FinishCards));
        bar.asked("c", command("npm start"));
        bar.told("d", finished());
        assert_eq!(bar.on_card(), None);
        assert_eq!(bar.state.sessions.requests.len(), 2);
    }

    #[test]
    fn the_mascot_is_back_in_the_bar_while_another_panel_covers_its_card() {
        let mut bar = Bar::new();
        bar.asked("a", command("npm test"));
        let away = |bar: &Bar| bar.state.away_from_the_bar().is_some();
        assert!(away(&bar));
        bar.state.panel_opened(false);
        assert!(!away(&bar));
        bar.state.panel_closed();
        assert!(away(&bar));
    }

    #[test]
    fn what_is_answered_in_claude_leaves_the_queue() {
        let mut bar = Bar::new();
        bar.asked("a", command("npm test"));
        bar.asked("b", command("npm start"));
        let withdrawn = Incoming::Withdrawn(RequestId(1));
        bar.state.hear(withdrawn, &bar.settings, bar.now, SPANISH);
        bar.later(Duration::ZERO);
        assert_eq!(bar.on_card(), Some("b"));
        assert_eq!(bar.state.replies.len(), 1);
        let ended = Incoming::ProcessEnded {
            process: 7,
            at_milliseconds: u64::MAX,
        };
        bar.state.hear(ended, &bar.settings, bar.now, SPANISH);
        bar.later(Duration::ZERO);
        assert!(bar.state.sessions.is_empty());
        assert!(bar.state.replies.is_empty());
    }

    #[test]
    fn every_question_is_answered_before_anything_is_sent() {
        let mut bar = Bar::new();
        let questions = vec![question(false), question(true)];
        let heard = bar.asked("a", Request::Questions(questions));
        let id = RequestId(1);
        bar.later(DEAF);
        bar.does(&ClaudeCommand::Choose(id, 1));
        assert_eq!(answer_of(&heard), None);
        bar.later(DEAF);
        bar.does(&ClaudeCommand::SendChoices(id));
        assert_eq!(answer_of(&heard), None, "nothing is chosen yet");
        for choice in [1, 0] {
            bar.does(&ClaudeCommand::Choose(id, choice));
        }
        bar.does(&ClaudeCommand::SendChoices(id));
        let answer = answer_of(&heard).expect("sent");
        assert!(
            answer.contains("Disk") && answer.contains("Memory"),
            "{answer}"
        );
        assert_eq!(bar.on_card(), None);
    }

    #[test]
    fn a_notice_goes_away_by_itself_but_not_under_the_pointer() {
        let mut bar = Bar::new();
        bar.told("a", works());
        bar.told("a", finished());
        bar.later(NOTICE_LASTS * 3);
        assert_eq!(bar.on_card(), Some("a"), "nobody has seen it");
        let card = bar.card().expect("a card");
        assert!(texts(&card.scene).contains(&"All the tests pass.".to_owned()));
        bar.later(NOTICE_LASTS / 2);
        bar.state.hover_card(true, bar.now);
        bar.card();
        bar.later(NOTICE_LASTS * 3);
        assert_eq!(bar.on_card(), Some("a"));
        bar.state.hover_card(false, bar.now);
        bar.card();
        bar.later(NOTICE_LASTS / 4);
        assert_eq!(bar.on_card(), Some("a"));
        bar.later(NOTICE_LASTS / 4);
        assert_eq!(bar.on_card(), None);
    }

    #[test]
    fn a_notice_leaves_when_the_session_goes_on_or_another_one_asks() {
        let mut bar = Bar::new();
        bar.told("a", finished());
        bar.told("a", works());
        bar.later(Duration::ZERO);
        assert_eq!(bar.on_card(), None);
        bar.told("a", finished());
        bar.asked("b", command("npm test"));
        assert_eq!(bar.on_card(), Some("b"));
        bar.does(&ClaudeCommand::HideCard);
        assert_eq!(bar.on_card(), None);
    }

    #[test]
    fn closing_one_that_works_is_asked_first() {
        let mut bar = Bar::new();
        bar.told("a", works());
        bar.does(&ClaudeCommand::CloseSession(SessionId::new("a")));
        let scene = |bar: &mut Bar| {
            let mut state = std::mem::take(&mut bar.state);
            let scene = state.panel(bar.drawing());
            bar.state = state;
            all_texts(&scene.shapes)
        };
        let asks = "Está trabajando. ¿La cierro?".to_owned();
        assert!(scene(&mut bar).contains(&asks));
        bar.does(&ClaudeCommand::KeepOpen);
        assert!(!scene(&mut bar).contains(&asks));
    }

    #[test]
    fn one_outside_a_terminal_only_leaves_the_bar() {
        for place in [Place::App(Some("local_a".to_owned())), Place::Editor] {
            let mut bar = Bar::new();
            let mut told = report("a", works());
            told.place = place;
            let told = Incoming::Told(told);
            bar.state.hear(told, &bar.settings, bar.now, SPANISH);
            bar.does(&ClaudeCommand::CloseSession(SessionId::new("a")));
            assert!(bar.state.sessions.is_empty());
        }
    }

    #[test]
    fn one_that_cannot_be_closed_leaves_the_bar_and_the_panel_says_it() {
        let mut bar = Bar::new();
        bar.told("a", works());
        bar.state.panel_opened(true);
        let says_so = |bar: &mut Bar| {
            let mut state = std::mem::take(&mut bar.state);
            let scene = state.panel(bar.drawing());
            bar.state = state;
            let texts = all_texts(&scene.shapes).concat();
            texts.contains("No se ha podido cerrar")
        };
        let not_closed = || Incoming::NotClosed(SessionId::new("a"));
        bar.state
            .hear(not_closed(), &bar.settings, bar.now, SPANISH);
        assert!(bar.state.sessions.is_empty());
        assert!(says_so(&mut bar));
        bar.state.panel_closed();
        assert!(!says_so(&mut bar));
        bar.state
            .hear(not_closed(), &bar.settings, bar.now, SPANISH);
        assert!(!says_so(&mut bar), "it had ended meanwhile");
    }

    #[test]
    fn a_limit_ends_when_the_reading_said() {
        let window = |used: f64, seconds: i64| {
            Some(UsageWindow {
                used: Percent::new(used).expect("a number"),
                length: Duration::from_hours(5),
                resets_at: Some(Timestamp::from_unix_seconds(NOW.unix_seconds() + seconds)),
            })
        };
        let at = |seconds: i64| Timestamp::from_unix_seconds(NOW.unix_seconds() + seconds);
        let limits = |short, weekly| UsageLimits { short, weekly };
        let mut bar = Bar::new();
        bar.told("a", News::ReachedTheLimit);
        let mood = |bar: &Bar| {
            let session = bar.state.sessions.get(&SessionId::new("a")).expect("open");
            bar.state.sessions.mood_of(session)
        };
        let old = limits(window(90.0, -600), window(30.0, 90_000));
        bar.state.follow_the_limit(Some(&old), at(1));
        assert_eq!(mood(&bar), Mood::OutOfLimit, "that window ended before");
        let full = limits(window(100.0, 600), window(30.0, 90_000));
        bar.state.follow_the_limit(Some(&full), at(2));
        assert_eq!(bar.state.limit_is_back, Some(at(600)));
        let next = limits(window(1.0, 18_600), window(31.0, 90_000));
        bar.state.follow_the_limit(Some(&next), at(601));
        assert_eq!(mood(&bar), Mood::Resting);

        bar.told("a", News::ReachedTheLimit);
        bar.state.limit_is_back = None;
        let week = limits(window(40.0, 700), window(100.0, 90_000));
        bar.state.follow_the_limit(Some(&week), at(602));
        assert_eq!(bar.state.limit_is_back, Some(at(90_000)));
    }

    #[test]
    fn a_task_starts_in_the_folder_used_last() {
        let mut bar = Bar::new();
        let known = Incoming::Folders(vec!["C:/work/old".to_owned()]);
        bar.state.hear(known, &bar.settings, bar.now, SPANISH);
        bar.told("b", News::Started);
        bar.told("a", works());
        bar.does(&ClaudeCommand::ShowNewTask);
        bar.state.typed(&TextEdit::Insert("Go".to_owned()));
        assert!(bar.does(&ClaudeCommand::OpenTasksIn(TaskPlace::Terminal)));
        bar.does(&ClaudeCommand::StartTask);
        assert_eq!(
            bar.state.starts.take().as_deref(),
            Some("claude-cli://open?cwd=C%3A%5Cwork%5Ca&q=Go")
        );
        let folders = bar.state.tasks.folders.all();
        assert_eq!(folders, [r"C:\work\a", r"C:\work\old", r"C:\work\b"]);
    }

    #[test]
    fn a_folder_chosen_late_leaves_the_next_task_alone() {
        let mut bar = Bar::new();
        bar.does(&ClaudeCommand::ShowNewTask);
        bar.state.typed(&TextEdit::Insert("First".to_owned()));
        let asked_with = bar.state.tasks.start_of(None);
        bar.does(&ClaudeCommand::SetTask("Second".to_owned()));
        let chosen = |start| Incoming::Chosen {
            folder: r"C:\shop".to_owned(),
            start,
        };
        bar.state
            .hear(chosen(asked_with), &bar.settings, bar.now, SPANISH);
        let link = bar.state.starts.take().expect("a link");
        assert!(link.ends_with("&q=First"));
        assert_eq!(bar.state.tasks.field.text(), "Second");
        let asked_with = bar.state.tasks.start_of(None);
        bar.state
            .hear(chosen(asked_with), &bar.settings, bar.now, SPANISH);
        assert_eq!(bar.state.tasks.field.text(), "");
    }

    #[test]
    fn a_failure_asks_for_its_folder_only_once() {
        let mut bar = Bar::new();
        let fix = ClaudeCommand::Fix(failure());
        bar.does(&fix);
        assert_eq!(bar.state.starts, None);
        assert!(bar.state.view == View::AskFolder(failure()));
        let other = "github.com/ana/other".to_owned();
        let found = Incoming::Clones {
            asked: vec![other.clone()],
            found: [(other, r"C:\code\other".to_owned())].into(),
            gone: Vec::new(),
        };
        bar.state.hear(found, &bar.settings, bar.now, SPANISH);
        assert_eq!(bar.state.tasks.folders.all(), [""; 0]);
        let chosen = Incoming::Chosen {
            folder: r"C:\code\shop".to_owned(),
            start: Start::Fix(failure()),
        };
        bar.state.hear(chosen, &bar.settings, bar.now, SPANISH);
        let first = bar.state.starts.take().expect("a link");
        bar.state.panel_closed();
        bar.does(&fix);
        assert_eq!(bar.state.starts, None, "its folder is looked at first");
        bar.checked(r"C:\code\shop", true);
        assert_eq!(bar.state.starts, Some(first));
        assert!(bar.state.view == View::List);
    }

    #[test]
    fn a_clone_that_has_changed_is_not_opened() {
        let mut bar = Bar::new();
        let fix = ClaudeCommand::Fix(failure());
        bar.found(r"C:\code\shop");
        bar.does(&fix);
        bar.checked(r"C:\code\shop", false);
        assert_eq!(bar.state.starts, None);
        assert!(bar.state.view == View::AskFolder(failure()));
        assert!(bar.state.take_question_about_a_folder());
        assert!(!bar.state.take_question_about_a_folder());
    }

    #[test]
    fn a_clone_found_while_another_was_checked_is_checked_too() {
        let mut bar = Bar::new();
        bar.found(r"C:\code\shop");
        bar.does(&ClaudeCommand::Fix(failure()));
        bar.found(r"C:\new\shop");
        bar.checked(r"C:\code\shop", true);
        assert_eq!(bar.state.starts, None);
        assert!(!bar.state.take_question_about_a_folder());
        bar.checked(r"C:\new\shop", true);
        let link = bar.state.starts.take().expect("a link");
        assert!(link.contains("new%5Cshop"));
    }

    #[test]
    fn a_fix_that_the_user_leaves_opens_nothing_later() {
        let leaves: [fn(&mut Bar); 3] = [
            |bar| bar.state.panel_opened(false),
            |bar| bar.state.panel_closed(),
            |bar| {
                bar.does(&ClaudeCommand::ShowNewTask);
            },
        ];
        for leave in leaves {
            let mut bar = Bar::new();
            bar.found(r"C:\code\shop");
            bar.does(&ClaudeCommand::Fix(failure()));
            leave(&mut bar);
            bar.checked(r"C:\code\shop", true);
            bar.checked(r"C:\code\shop", false);
            assert_eq!(bar.state.starts, None);
            assert!(!bar.state.take_question_about_a_folder());

            bar.does(&ClaudeCommand::Fix(failure()));
            bar.checked(r"C:\code\shop", false);
            assert!(bar.state.asks_for_a_folder);
            leave(&mut bar);
            assert!(!bar.state.take_question_about_a_folder());
        }
    }

    #[test]
    fn what_was_open_hours_ago_goes_after_what_is_known() {
        const HOURS: u64 = 5 * 3_600_000;
        let mut bar = Bar::new();
        let was_open = |bar: &mut Bar, session: &str| {
            let mut report = report(session, works());
            report.at_milliseconds -= HOURS;
            bar.state
                .hear(Incoming::WasOpen(report), &bar.settings, bar.now, SPANISH);
        };
        bar.told("old", works());
        bar.told("new", works());
        bar.told("closed", News::Ended);
        bar.told("hidden", News::Started);
        let hidden = SessionId::new("hidden");
        bar.state.sessions.put_away(&hidden);
        bar.state
            .tasks
            .folders
            .remove(&[r"C:\work\hidden".to_owned()]);
        for session in ["old", "closed", "hidden", "another"] {
            was_open(&mut bar, session);
        }
        let folders = [r"C:\work\new", r"C:\work\old", r"C:\work\another"];
        assert_eq!(bar.state.tasks.folders.all(), folders);
        assert!(bar.state.sessions.get(&hidden).is_none());
    }

    #[test]
    fn what_arrives_late_does_not_move_the_folders() {
        let mut bar = Bar::new();
        let told = |bar: &mut Bar, session: &str, second: u64, news: News| {
            let mut told = report(session, news);
            told.at_milliseconds = second * 1000;
            bar.state
                .hear(Incoming::Told(told), &bar.settings, bar.now, SPANISH);
        };
        told(&mut bar, "a", 5, works());
        told(&mut bar, "b", 6, works());
        let folders = [r"C:\work\b", r"C:\work\a"];
        assert_eq!(bar.state.tasks.folders.all(), folders);
        told(&mut bar, "a", 4, works());
        assert_eq!(bar.state.tasks.folders.all(), folders);
        told(&mut bar, "a", 8, News::Ended);
        told(&mut bar, "a", 7, works());
        assert_eq!(bar.state.tasks.folders.all(), folders);
        told(&mut bar, "a", 10, works());
        assert_eq!(bar.state.tasks.folders.all(), [folders[1], folders[0]]);
    }

    #[test]
    fn folders_that_are_gone_leave_the_list() {
        let mut bar = Bar::new();
        bar.told("a", works());
        let surveyed = Incoming::Surveyed {
            places: bar.state.tasks.places,
            gone: vec![r"C:\work\a".to_owned()],
        };
        bar.state.hear(surveyed, &bar.settings, bar.now, SPANISH);
        assert_eq!(bar.state.tasks.folders.all(), [""; 0]);
    }

    #[test]
    fn another_mascot_starts_with_a_look_for_each_project() {
        let mut bar = Bar::new();
        assert!(bar.does(&ClaudeCommand::ChooseLook(Some(3))));
        assert!(bar.does(&ClaudeCommand::ChooseMascot(Mascot::Cat)));
        assert_eq!(bar.settings.mascot, Mascot::Cat);
        assert_eq!(bar.settings.look, None);
        assert!(!bar.does(&ClaudeCommand::ShowOptions));
    }
}
