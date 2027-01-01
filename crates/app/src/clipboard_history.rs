use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use refined_windows_core::clipboard::TextKind;
use refined_windows_core::media::Artwork;
use refined_windows_core::time::Timestamp;
use refined_windows_shell::{
    ClipboardVersion, ReadyToPaste, changes_clipboard, clipboard_frees_up, clipboard_text,
    history_item_in_clipboard, is_free_to_paste, start_com_thread, write_plain_text,
    write_to_clipboard,
};
use windows::ApplicationModel::DataTransfer::{
    Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus,
    SetHistoryItemAsContentStatus, StandardDataFormats,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::core::{Error, Result};

use crate::app_search::plain;
use crate::error_log::Incidents;
use crate::kept_copy::{KeptCopy, Look, look_in, picture_stream, text_in};
use crate::media::decode_within;
use crate::notifications::timestamp_of;

const LOG_NAME: &str = "Clipboard history";
/// Enough for a thumbnail on a screen at 300 %.
const PICTURE_SIDE: u32 = 168;
const LONGEST_PREVIEW: usize = 400;
const LONGEST_SEARCHED: usize = 100_000;
/// Windows takes some milliseconds, or never does it.
const FIRST_TRY: Duration = Duration::from_millis(100);
const SECOND_TRY: Duration = Duration::from_secs(1);
/// From the moment the user chooses something until it is pasted, with every try in it.
const LONGEST_PASTE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CopiedContent {
    Text {
        kind: TextKind,
        preview: String,
        /// The text as it is searched.
        searched: String,
    },
    /// Its picture arrives a little later.
    Picture(Option<Artwork>),
}

impl CopiedContent {
    pub(crate) fn of_text(text: &str) -> Self {
        let text = text.trim();
        let searched: String = text.chars().take(LONGEST_SEARCHED).collect();
        Self::Text {
            kind: TextKind::of(text),
            preview: text.chars().take(LONGEST_PREVIEW).collect(),
            searched: plain(&searched),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CopiedItem {
    pub(crate) id: String,
    pub(crate) at: Timestamp,
    pub(crate) content: CopiedContent,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum History {
    Off,
    Unreadable,
    Items(Vec<CopiedItem>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClipboardRequest {
    Read,
    /// Puts it in the clipboard again.
    Use {
        item: String,
        plain: bool,
    },
    /// Puts in the clipboard an item that the app keeps.
    UseKept {
        copy: Arc<KeptCopy>,
        plain: bool,
    },
    Keep(String),
    Look {
        item: String,
        /// The one the app keeps, if it does.
        copy: Option<Arc<KeptCopy>>,
    },
    Delete(String),
    DeleteAll,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClipboardAnswer {
    History(History),
    Picture(String, Artwork),
    /// Nothing when it could not be read.
    Kept(String, Option<Kept>),
    Look(String, Option<Look>),
    ReadyToPaste(ReadyToPaste),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kept {
    pub(crate) copy: Arc<KeptCopy>,
    pub(crate) thumbnail: Option<Artwork>,
}

/// What the user chose to paste, in order. Each time the panel opens it has another thread, and
/// the one from before may still be busy with something that was chosen earlier. That must not
/// reach the clipboard after the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Choice {
    number: u64,
    until: Instant,
}

impl Choice {
    fn time_left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }
}

#[derive(Clone, Default)]
pub(crate) struct Choices {
    last: Arc<AtomicU64>,
    writing: Arc<Mutex<()>>,
}

impl Choices {
    fn choose(&self) -> Choice {
        Choice {
            number: self.last.fetch_add(1, Ordering::SeqCst) + 1,
            until: Instant::now() + LONGEST_PASTE,
        }
    }

    fn is_last(&self, choice: Choice) -> bool {
        self.last.load(Ordering::SeqCst) == choice.number
    }

    fn is_wanted(&self, choice: Choice) -> bool {
        self.is_last(choice) && !choice.time_left().is_zero()
    }

    /// Nothing when something else has been chosen since, or when it is too late.
    fn write<T>(
        &self,
        choice: Choice,
        write: impl FnOnce() -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let _one_at_a_time = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_wanted(choice) {
            write()
        } else {
            Ok(None)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    request: ClipboardRequest,
    /// When it is something to paste.
    choice: Option<Choice>,
}

/// The history belongs to Windows. What is read from it is gone with this, when the panel closes.
pub(crate) struct ClipboardHistory {
    requests: Option<Sender<Asked>>,
    choices: Choices,
    answers: Receiver<ClipboardAnswer>,
}

impl ClipboardHistory {
    /// Windows only gives the history to threads with a single-threaded apartment.
    pub(crate) fn start(
        incidents: Arc<Mutex<Incidents>>,
        choices: Choices,
        on_answer: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        let of_all = choices.clone();
        start_com_thread("clipboard-history", COINIT_APARTMENTTHREADED, move || {
            let mut reader = Reader::new(incidents, of_all);
            let mut asked = VecDeque::new();
            while let Some(work) = next_work(&inbox, &mut asked, &mut reader.pictures) {
                let answer = match work {
                    Work::Request(asked) => reader.answer(&asked),
                    Work::Picture(item) => reader.picture(item),
                };
                let Some(answer) = answer else {
                    continue;
                };
                if outbox.send(answer).is_err() {
                    return;
                }
                on_answer();
            }
        })
        .ok()?;
        Some(Self {
            requests: Some(requests),
            choices,
            answers,
        })
    }

    pub(crate) fn request(&self, request: ClipboardRequest) {
        let Some(requests) = &self.requests else {
            return;
        };
        let choice = match request {
            ClipboardRequest::Use { .. } | ClipboardRequest::UseKept { .. } => {
                Some(self.choices.choose())
            }
            _ => None,
        };
        let _sent = requests.send(Asked { request, choice });
    }

    /// What was asked for is still answered.
    pub(crate) fn finish(&mut self) {
        self.requests = None;
    }

    pub(crate) fn take_answers(&self) -> Vec<ClipboardAnswer> {
        self.answers.try_iter().collect()
    }
}

enum Work {
    Request(Asked),
    Picture(String),
}

/// Pictures take longer than texts, so they wait until nothing else is asked for. Of the previews
/// only the last one is still wanted.
fn next_work(
    inbox: &Receiver<Asked>,
    asked: &mut VecDeque<Asked>,
    pictures: &mut VecDeque<String>,
) -> Option<Work> {
    let is_over = loop {
        match inbox.try_recv() {
            Ok(request) => asked.push_back(request),
            Err(error) => break error == TryRecvError::Disconnected,
        }
    };
    let is_look = |asked: &Asked| matches!(asked.request, ClipboardRequest::Look { .. });
    while let Some(request) = asked.pop_front() {
        if !is_look(&request) || !asked.iter().any(is_look) {
            return Some(Work::Request(request));
        }
    }
    if is_over {
        return None;
    }
    match pictures.pop_front() {
        Some(picture) => Some(Work::Picture(picture)),
        None => inbox.recv().ok().map(Work::Request),
    }
}

struct Reader {
    items: Vec<(String, ClipboardHistoryItem)>,
    pictures: VecDeque<String>,
    incidents: Arc<Mutex<Incidents>>,
    choices: Choices,
}

impl Reader {
    const fn new(incidents: Arc<Mutex<Incidents>>, choices: Choices) -> Self {
        Self {
            items: Vec::new(),
            pictures: VecDeque::new(),
            incidents,
            choices,
        }
    }

    fn answer(&mut self, asked: &Asked) -> Option<ClipboardAnswer> {
        match &asked.request {
            ClipboardRequest::Read => Some(self.read()),
            ClipboardRequest::Use { item, plain } => {
                let choice = asked.choice?;
                let used = self.put_back(choice, item, *plain);
                self.ready_to_paste(choice, used)
            }
            ClipboardRequest::UseKept { copy, plain } => {
                let choice = asked.choice?;
                let used = self.put_copy(choice, copy, *plain);
                self.ready_to_paste(choice, used)
            }
            ClipboardRequest::Keep(item) => {
                Some(ClipboardAnswer::Kept(item.clone(), self.kept(item).ok()))
            }
            ClipboardRequest::Look { item, copy } => {
                let look = match copy {
                    Some(copy) => copy.look(),
                    None => self.item(item).and_then(|item| look_in(&item.Content()?)),
                };
                Some(ClipboardAnswer::Look(item.clone(), look.ok()))
            }
            ClipboardRequest::Delete(item) => {
                let deleted = self
                    .item(item)
                    .and_then(Clipboard::DeleteItemFromHistory)
                    .and_then(done);
                self.worked(deleted).is_none().then(|| self.read())
            }
            ClipboardRequest::DeleteAll => {
                let deleted = Clipboard::ClearHistory().and_then(done);
                self.worked(deleted);
                Some(self.read())
            }
        }
    }

    /// Nothing when what was chosen later is the one that will be pasted.
    fn ready_to_paste(
        &self,
        choice: Choice,
        used: Result<Option<ClipboardVersion>>,
    ) -> Option<ClipboardAnswer> {
        let until = choice.until;
        let ready = match self.worked(used).flatten() {
            Some(version) if is_free_to_paste(version, until) => {
                ReadyToPaste::Yes { version, until }
            }
            _ => ReadyToPaste::No,
        };
        self.choices
            .is_last(choice)
            .then_some(ClipboardAnswer::ReadyToPaste(ready))
    }

    fn worked<T>(&self, result: Result<T>) -> Option<T> {
        let mut incidents = self
            .incidents
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(done) => {
                incidents.worked(LOG_NAME);
                Some(done)
            }
            Err(error) => {
                incidents.failed(LOG_NAME, error.code());
                None
            }
        }
    }

    fn picture(&self, id: String) -> Option<ClipboardAnswer> {
        let picture = self.item(&id).and_then(picture_in).ok()??;
        Some(ClipboardAnswer::Picture(id, picture))
    }

    fn kept(&self, id: &str) -> Result<Kept> {
        let copy = KeptCopy::of(&self.item(id)?.Content()?)?;
        Ok(Kept {
            thumbnail: copy.thumbnail(PICTURE_SIDE),
            copy: Arc::new(copy),
        })
    }

    /// It waits for other programs before its turn, so it never holds up what is chosen later.
    fn write<T>(
        &self,
        choice: Choice,
        write: impl FnOnce() -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        if clipboard_frees_up(|| self.choices.is_last(choice), choice.until) {
            self.choices.write(choice, write)
        } else {
            Ok(None)
        }
    }

    fn put_copy(
        &self,
        choice: Choice,
        copy: &KeptCopy,
        plain: bool,
    ) -> Result<Option<ClipboardVersion>> {
        copy.written_by(plain, |content| {
            self.write(choice, || write_to_clipboard(content, choice.until))
        })
    }

    fn put_back(&self, choice: Choice, id: &str, plain: bool) -> Result<Option<ClipboardVersion>> {
        let item = self.item(id)?;
        if plain && let Ok(text) = text_in(&item.Content()?) {
            return self.write(choice, || write_plain_text(&text, choice.until));
        }
        let set = |id: &str, item, longest: Duration| {
            set_as_content(id, item, choice.until.min(Instant::now() + longest))
        };
        let is_there = || history_item_in_clipboard().is_some_and(|there| there == id);
        let put = self.write(choice, || match ClipboardVersion::of(is_there) {
            Some(version) => Ok(Some(version)),
            None => set(id, item, FIRST_TRY),
        })?;
        if put.is_some() {
            return Ok(put);
        }
        // Windows does nothing with the last item it put, also when another program has copied
        // something since that the history leaves out.
        let mut others = self.items.iter().filter(|(known, _)| known != id);
        let set_again = |id: &str, item| self.write(choice, || set(id, item, SECOND_TRY));
        if others.any(|(id, item)| set_again(id, item).is_ok()) {
            let put = set_again(id, item)?;
            if put.is_some() {
                return Ok(put);
            }
        }
        if !self.choices.is_wanted(choice) {
            return Ok(None);
        }
        self.put_copy(choice, &KeptCopy::of(&item.Content()?)?, false)
    }

    fn item(&self, id: &str) -> Result<&ClipboardHistoryItem> {
        self.items
            .iter()
            .find_map(|(known, item)| (known == id).then_some(item))
            .ok_or_else(|| E_FAIL.into())
    }

    fn read(&mut self) -> ClipboardAnswer {
        self.items.clear();
        self.pictures.clear();
        let items = match history_items() {
            Ok(Some(items)) => items,
            Ok(None) => return ClipboardAnswer::History(History::Off),
            Err(error) => {
                self.worked::<()>(Err(error));
                return ClipboardAnswer::History(History::Unreadable);
            }
        };
        let mut copied = Vec::new();
        for item in items {
            let Ok(Some(found)) = copied_item(&item) else {
                continue;
            };
            if matches!(found.content, CopiedContent::Picture(_)) {
                self.pictures.push_back(found.id.clone());
            }
            self.items.push((found.id.clone(), item));
            copied.push(found);
        }
        self.worked(Ok(()));
        ClipboardAnswer::History(History::Items(copied))
    }
}

fn done(done: bool) -> Result<()> {
    if done { Ok(()) } else { Err(E_FAIL.into()) }
}

/// `None` when the user has the history turned off in Windows.
fn history_items() -> Result<Option<Vec<ClipboardHistoryItem>>> {
    let result = Clipboard::GetHistoryItemsAsync()?.join()?;
    match result.Status()? {
        ClipboardHistoryItemsResultStatus::Success => {
            Ok(Some(result.Items()?.into_iter().collect()))
        }
        ClipboardHistoryItemsResultStatus::ClipboardHistoryDisabled => Ok(None),
        _ => Err(E_ACCESSDENIED.into()),
    }
}

/// `None` for what is neither a text nor a picture.
fn copied_item(item: &ClipboardHistoryItem) -> Result<Option<CopiedItem>> {
    let content = item.Content()?;
    let content = if content.Contains(&StandardDataFormats::Text()?)? {
        let text = text_in(&content)?;
        (!text.trim().is_empty()).then(|| CopiedContent::of_text(&text))
    } else {
        let is_picture = content.Contains(&StandardDataFormats::Bitmap()?)?;
        is_picture.then_some(CopiedContent::Picture(None))
    };
    let Some(content) = content else {
        return Ok(None);
    };
    Ok(Some(CopiedItem {
        id: item.Id()?.to_string_lossy(),
        at: timestamp_of(item.Timestamp()?),
        content,
    }))
}

fn picture_in(item: &ClipboardHistoryItem) -> Result<Option<Artwork>> {
    decode_within(&picture_stream(&item.Content()?)?, PICTURE_SIDE)
}

/// Nothing when it is not that item what the clipboard holds after it.
fn set_as_content(
    id: &str,
    item: &ClipboardHistoryItem,
    until: Instant,
) -> Result<Option<ClipboardVersion>> {
    let ask = || match Clipboard::SetHistoryItemAsContent(item)? {
        SetHistoryItemAsContentStatus::Success => Ok(()),
        SetHistoryItemAsContentStatus::AccessDenied => Err(E_ACCESSDENIED.into()),
        _ => Err(Error::from(E_FAIL)),
    };
    changes_clipboard(ask, || holds(id, item), until)
}

/// The mark of Windows is not documented, so without it the text has to be the same. A picture
/// without the mark cannot be told from another.
fn holds(id: &str, item: &ClipboardHistoryItem) -> bool {
    let text = || item.Content().and_then(|content| text_in(&content)).ok();
    history_item_in_clipboard().map_or_else(
        || is_same_text(clipboard_text().as_deref(), text().as_deref()),
        |there| there == id,
    )
}

fn is_same_text(there: Option<&str>, wanted: Option<&str>) -> bool {
    there.is_some() && there == wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(item: &str) -> ClipboardRequest {
        ClipboardRequest::Look {
            item: item.to_owned(),
            copy: None,
        }
    }

    const fn asked_for(request: ClipboardRequest) -> Asked {
        Asked {
            request,
            choice: None,
        }
    }

    #[test]
    fn nothing_is_written_once_it_is_too_late() {
        let choices = Choices::default();
        let choice = choices.choose();
        assert!(choice.time_left() > LONGEST_PASTE / 2);
        let late = Choice {
            until: Instant::now(),
            ..choice
        };
        let write = |choice| choices.write(choice, || Ok(Some(())));
        assert!(write(late).is_ok_and(|done| done.is_none()));
        assert!(write(choice).is_ok_and(|done| done.is_some()));
        assert!(choices.is_last(late) && !choices.is_wanted(late));
        assert_eq!(late.time_left(), Duration::ZERO);
    }

    #[test]
    fn what_was_chosen_before_never_goes_over_the_last_one() {
        let choices = Choices::default();
        let clipboard = Arc::new(Mutex::new(Vec::new()));
        let write = |choices: &Choices, clipboard: &Mutex<Vec<u64>>, choice: Choice| {
            choices.write(choice, || {
                clipboard.lock().expect("alive").push(choice.number);
                Ok(Some(()))
            })
        };
        let first = choices.choose();
        assert!(write(&choices, &clipboard, first).is_ok_and(|done| done.is_some()));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let (choices, clipboard) = (choices.clone(), Arc::clone(&clipboard));
                let choice = choices.choose();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        write(&choices, &clipboard, choice).expect("no failure");
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().expect("it ends");
        }
        let written = clipboard.lock().expect("alive");
        assert!(written.is_sorted() && written.last() == Some(&9));
        assert!(!choices.is_last(first));
    }

    #[test]
    fn only_what_is_pasted_counts_as_a_choice() {
        let (requests, inbox) = mpsc::channel();
        let history = ClipboardHistory {
            requests: Some(requests),
            choices: Choices::default(),
            answers: mpsc::channel().1,
        };
        let paste = |item: &str| ClipboardRequest::Use {
            item: item.to_owned(),
            plain: false,
        };
        let keep = ClipboardRequest::Keep("a".to_owned());
        for request in [paste("a"), keep, paste("b"), ClipboardRequest::Read] {
            history.request(request);
        }
        let choices: Vec<Option<Choice>> = inbox.try_iter().map(|asked| asked.choice).collect();
        let numbers = choices.iter().map(|choice| choice.map(|one| one.number));
        assert!(numbers.eq([Some(1), None, Some(2), None]));
        assert!(choices[2].is_some_and(|last| history.choices.is_wanted(last)));
    }

    #[test]
    fn only_the_last_preview_is_read_and_the_rest_keeps_its_order() {
        let (requests, inbox) = mpsc::channel();
        let (mut asked, mut pictures) = (VecDeque::new(), VecDeque::from(["a".to_owned()]));
        let delete = ClipboardRequest::Delete("b".to_owned());
        for request in [look("a"), look("b"), delete.clone(), look("c"), look("d")] {
            requests.send(asked_for(request)).expect("heard");
        }
        let mut next = || next_work(&inbox, &mut asked, &mut pictures);
        assert!(matches!(next(), Some(Work::Request(asked)) if asked.request == delete));
        assert!(matches!(next(), Some(Work::Request(asked)) if asked.request == look("d")));
        assert!(matches!(next(), Some(Work::Picture(picture)) if picture == "a"));
        let delete_all = asked_for(ClipboardRequest::DeleteAll);
        requests.send(delete_all.clone()).expect("heard");
        drop(requests);
        assert!(matches!(next(), Some(Work::Request(asked)) if asked == delete_all));
        assert!(next().is_none());
    }

    #[test]
    fn two_things_without_text_are_not_taken_for_the_same() {
        assert!(!is_same_text(None, None));
        assert!(!is_same_text(None, Some("a")));
        assert!(!is_same_text(Some("a"), None));
        assert!(!is_same_text(Some("a"), Some("b")));
        assert!(is_same_text(Some("a"), Some("a")));
    }
}

#[cfg(test)]
mod on_this_computer {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use super::*;

    const SAMPLE: &str = "Refined Windows sample";
    const MOST_ITEMS: usize = 25;
    const LONGEST: Duration = Duration::from_secs(20);

    fn ask(reader: &mut Reader, request: ClipboardRequest) -> Option<ClipboardAnswer> {
        let choice = Some(reader.choices.choose());
        reader.answer(&Asked { request, choice })
    }

    fn read(reader: &mut Reader) -> Vec<CopiedItem> {
        let started = Instant::now();
        let ClipboardAnswer::History(History::Items(items)) = reader.read() else {
            panic!("the history is on and can be read");
        };
        let taken = started.elapsed().as_millis();
        println!("{} items in {taken} ms", items.len());
        items
    }

    fn copy_in_another_program(text: &str) {
        let mut clip = Command::new("clip.exe")
            .stdin(Stdio::piped())
            .spawn()
            .expect("clip.exe");
        clip.stdin
            .take()
            .expect("its input")
            .write_all(text.as_bytes())
            .expect("written");
        clip.wait().expect("copied");
        std::thread::sleep(Duration::from_millis(700));
    }

    fn is_ready(answer: Option<&ClipboardAnswer>) -> bool {
        matches!(
            answer,
            Some(ClipboardAnswer::ReadyToPaste(ReadyToPaste::Yes { .. }))
        )
    }

    /// Other programs read what is copied, and that must not look like a change.
    fn stays_ready(answer: Option<&ClipboardAnswer>) {
        let Some(ClipboardAnswer::ReadyToPaste(ReadyToPaste::Yes { version, .. })) = answer else {
            panic!("ready to paste");
        };
        assert_eq!(ClipboardVersion::current(), *version);
        clipboard_text();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(ClipboardVersion::current(), *version);
    }

    fn use_and_delete(reader: &mut Reader) {
        copy_in_another_program(SAMPLE);
        let items = read(reader);
        let ours = items
            .iter()
            .find(|item| item.content == CopiedContent::of_text(SAMPLE))
            .expect("in the history")
            .id
            .clone();
        for plain in [true, false, true, false] {
            write_plain_text("something else", Instant::now() + LONGEST).expect("written");
            let request = ClipboardRequest::Use {
                item: ours.clone(),
                plain,
            };
            let started = Instant::now();
            let answer = ask(reader, request);
            println!("plain {plain}: {} ms", started.elapsed().as_millis());
            stays_ready(answer.as_ref());
            assert_eq!(clipboard_text().as_deref(), Some(SAMPLE));
            let put_by_windows = (!plain).then(|| ours.clone());
            assert_eq!(history_item_in_clipboard(), put_by_windows);
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(read(reader).len(), items.len());
        let copy = keep_and_delete(reader, &ours);
        write_plain_text("something else", Instant::now() + LONGEST).expect("written");
        assert_eq!(copy.look().ok(), Some(Look::Text(SAMPLE.to_owned())));
        let used = ask(reader, ClipboardRequest::UseKept { copy, plain: false });
        stays_ready(used.as_ref());
        assert_eq!(clipboard_text().as_deref(), Some(SAMPLE));
    }

    fn keep_and_delete(reader: &mut Reader, id: &str) -> Arc<KeptCopy> {
        let kept = ask(reader, ClipboardRequest::Keep(id.to_owned()));
        let Some(ClipboardAnswer::Kept(_, Some(kept))) = kept else {
            panic!("a copy of the item");
        };
        let deleted = ask(reader, ClipboardRequest::Delete(id.to_owned()));
        assert_eq!(deleted, None);
        assert!(read(reader).iter().all(|item| item.id != id));
        kept.copy
    }

    fn copy_a_picture_in_another_program() {
        let script = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; \
            [Windows.Forms.Clipboard]::SetImage((New-Object Drawing.Bitmap 64, 48))";
        let copied = Command::new("powershell.exe")
            .args(["-NoProfile", "-STA", "-Command", script])
            .status()
            .expect("powershell.exe");
        assert!(copied.success());
        std::thread::sleep(Duration::from_millis(700));
    }

    fn keep_a_picture(reader: &mut Reader) {
        let known = read(reader);
        copy_a_picture_in_another_program();
        let items = read(reader);
        let is_new = |item: &&CopiedItem| known.iter().all(|known| known.id != item.id);
        let ours = items.iter().find(is_new).expect("in the history");
        assert_eq!(ours.content, CopiedContent::Picture(None));
        let started = Instant::now();
        let copy = keep_and_delete(reader, &ours.id);
        println!("picture kept in {} ms", started.elapsed().as_millis());
        let look = copy.look().expect("a picture");
        assert!(matches!(
            look,
            Look::Picture {
                width: 64,
                height: 48,
                ..
            }
        ));
        assert!(copy.thumbnail(32).is_some_and(|small| small.width() == 32));
        let used = ask(reader, ClipboardRequest::UseKept { copy, plain: false });
        stays_ready(used.as_ref());
    }

    fn is_the_same_picture(item: &ClipboardHistoryItem) -> bool {
        let Ok(Look::Picture { width, height, .. }) =
            item.Content().and_then(|content| look_in(&content))
        else {
            return false;
        };
        let script = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; \
            $picture = [Windows.Forms.Clipboard]::GetImage(); \
            \"$($picture.Width) $($picture.Height)\"";
        let size = Command::new("powershell.exe")
            .args(["-NoProfile", "-STA", "-Command", script])
            .output()
            .expect("powershell.exe");
        String::from_utf8_lossy(&size.stdout).trim() == format!("{width} {height}")
    }

    /// Goes on only when what is in the clipboard now can be put back.
    #[test]
    #[ignore = "uses the clipboard of this computer and puts it back"]
    fn a_copied_text_is_found_used_and_deleted() {
        let (done, ended) = mpsc::channel();
        start_com_thread("clipboard-test", COINIT_APARTMENTTHREADED, move || {
            let mut reader = Reader::new(Arc::default(), Choices::default());
            let mut before = read(&mut reader);
            let is_sample = |item: &CopiedItem| item.content == CopiedContent::of_text(SAMPLE);
            for left in before.extract_if(.., |item| is_sample(item)) {
                ask(&mut reader, ClipboardRequest::Delete(left.id));
            }
            assert!(before.len() < MOST_ITEMS, "a sample would push out an item");
            let newest = before.first().expect("something copied").clone();
            let has_the_same = match clipboard_text() {
                Some(text) => CopiedContent::of_text(&text) == newest.content,
                None => is_the_same_picture(reader.item(&newest.id).expect("read")),
            };
            assert!(
                has_the_same,
                "the history could not give back what is in the clipboard"
            );
            let steps = std::panic::AssertUnwindSafe(|| {
                use_and_delete(&mut reader);
                keep_a_picture(&mut reader);
            });
            let passed = std::panic::catch_unwind(steps).is_ok();
            read(&mut reader);
            let back = ask(
                &mut reader,
                ClipboardRequest::Use {
                    item: newest.id,
                    plain: false,
                },
            );
            let _sent = done.send((passed, back));
        })
        .expect("a thread");
        let (passed, back) = ended.recv_timeout(LONGEST).expect("an answer");
        assert!(is_ready(back.as_ref()));
        assert!(passed);
    }
}
