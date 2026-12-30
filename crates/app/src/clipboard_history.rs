use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use refined_windows_core::clipboard::TextKind;
use refined_windows_core::media::Artwork;
use refined_windows_core::time::Timestamp;
use refined_windows_shell::{
    changes_clipboard, clipboard_text, history_item_in_clipboard, start_com_thread,
    write_plain_text,
};
use windows::ApplicationModel::DataTransfer::{
    Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackageView,
    SetHistoryItemAsContentStatus, StandardDataFormats,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::core::{Error, Result};

use crate::app_search::plain;
use crate::error_log::Incidents;
use crate::media::decode_within;
use crate::notifications::timestamp_of;

const LOG_NAME: &str = "Clipboard history";
const PICTURE_SIDE: u32 = 360;
const LONGEST_PREVIEW: usize = 400;
const LONGEST_SEARCHED: usize = 100_000;
/// Windows takes some milliseconds, or never does it.
const FIRST_TRY: Duration = Duration::from_millis(100);
const SECOND_TRY: Duration = Duration::from_secs(1);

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
    Delete(String),
    DeleteAll,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClipboardAnswer {
    History(History),
    Picture(String, Artwork),
    ReadyToPaste(bool),
}

/// The history belongs to Windows. What is read from it is gone with this, when the panel closes.
pub(crate) struct ClipboardHistory {
    requests: Option<Sender<ClipboardRequest>>,
    answers: Receiver<ClipboardAnswer>,
}

impl ClipboardHistory {
    /// Windows only gives the history to threads with a single-threaded apartment.
    pub(crate) fn start(
        incidents: Arc<Mutex<Incidents>>,
        on_answer: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        start_com_thread("clipboard-history", COINIT_APARTMENTTHREADED, move || {
            let mut reader = Reader::new(incidents);
            while let Some(work) = next_work(&inbox, &mut reader.pictures) {
                let answer = match work {
                    Work::Request(request) => reader.answer(&request),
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
            answers,
        })
    }

    pub(crate) fn request(&self, request: ClipboardRequest) {
        if let Some(requests) = &self.requests {
            let _sent = requests.send(request);
        }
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
    Request(ClipboardRequest),
    Picture(String),
}

/// Pictures take longer than texts, so they wait until nothing else is asked for.
fn next_work(inbox: &Receiver<ClipboardRequest>, pictures: &mut VecDeque<String>) -> Option<Work> {
    match inbox.try_recv() {
        Ok(request) => return Some(Work::Request(request)),
        Err(TryRecvError::Disconnected) => return None,
        Err(TryRecvError::Empty) => {}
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
}

impl Reader {
    const fn new(incidents: Arc<Mutex<Incidents>>) -> Self {
        Self {
            items: Vec::new(),
            pictures: VecDeque::new(),
            incidents,
        }
    }

    fn answer(&mut self, request: &ClipboardRequest) -> Option<ClipboardAnswer> {
        match request {
            ClipboardRequest::Read => Some(self.read()),
            ClipboardRequest::Use { item, plain } => {
                let used = self.put_back(item, *plain);
                Some(ClipboardAnswer::ReadyToPaste(self.worked(used)))
            }
            ClipboardRequest::Delete(item) => {
                let deleted = self
                    .item(item)
                    .and_then(Clipboard::DeleteItemFromHistory)
                    .and_then(done);
                (!self.worked(deleted)).then(|| self.read())
            }
            ClipboardRequest::DeleteAll => {
                let deleted = Clipboard::ClearHistory().and_then(done);
                self.worked(deleted);
                Some(self.read())
            }
        }
    }

    fn worked(&self, result: Result<()>) -> bool {
        let mut incidents = self
            .incidents
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(()) => {
                incidents.worked(LOG_NAME);
                true
            }
            Err(error) => {
                incidents.failed(LOG_NAME, error.code());
                false
            }
        }
    }

    fn picture(&self, id: String) -> Option<ClipboardAnswer> {
        let picture = self.item(&id).and_then(picture_in).ok()??;
        Some(ClipboardAnswer::Picture(id, picture))
    }

    fn put_back(&self, id: &str, plain: bool) -> Result<()> {
        let item = self.item(id)?;
        let text = text_in(&item.Content()?);
        if plain && let Ok(text) = &text {
            return write_plain_text(text);
        }
        let is_there = history_item_in_clipboard().is_some_and(|there| there == id);
        if is_there || set_as_content(id, item, FIRST_TRY)? {
            return Ok(());
        }
        // Windows does nothing with the last item it put, also when another program has copied
        // something since that the history leaves out.
        let mut others = self.items.iter().filter(|(known, _)| known != id);
        if others.any(|(id, item)| set_as_content(id, item, SECOND_TRY).is_ok()) {
            return set_as_content(id, item, SECOND_TRY).and_then(done);
        }
        write_plain_text(&text?)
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
                self.worked(Err(error));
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

fn text_in(content: &DataPackageView) -> Result<String> {
    Ok(content.GetTextAsync()?.join()?.to_string_lossy())
}

fn picture_in(item: &ClipboardHistoryItem) -> Result<Option<Artwork>> {
    let picture = item.Content()?.GetBitmapAsync()?.join()?;
    decode_within(&picture.OpenReadAsync()?.join()?, PICTURE_SIDE)
}

/// Tells whether it is that item what the clipboard holds now.
fn set_as_content(id: &str, item: &ClipboardHistoryItem, longest: Duration) -> Result<bool> {
    let ask = || match Clipboard::SetHistoryItemAsContent(item)? {
        SetHistoryItemAsContentStatus::Success => Ok(()),
        SetHistoryItemAsContentStatus::AccessDenied => Err(E_ACCESSDENIED.into()),
        _ => Err(Error::from(E_FAIL)),
    };
    changes_clipboard(ask, || holds(id, item), longest)
}

/// The mark of Windows is not documented, so without it the text has to be the same.
fn holds(id: &str, item: &ClipboardHistoryItem) -> bool {
    history_item_in_clipboard().map_or_else(
        || clipboard_text() == item.Content().and_then(|content| text_in(&content)).ok(),
        |there| there == id,
    )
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
            write_plain_text("something else").expect("written");
            let request = ClipboardRequest::Use {
                item: ours.clone(),
                plain,
            };
            let started = Instant::now();
            let answer = reader.answer(&request);
            println!("plain {plain}: {} ms", started.elapsed().as_millis());
            assert_eq!(answer, Some(ClipboardAnswer::ReadyToPaste(true)));
            assert_eq!(clipboard_text().as_deref(), Some(SAMPLE));
            let put_by_windows = (!plain).then(|| ours.clone());
            assert_eq!(history_item_in_clipboard(), put_by_windows);
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(read(reader).len(), items.len());
        let deleted = reader.answer(&ClipboardRequest::Delete(ours.clone()));
        assert_eq!(deleted, None);
        assert!(read(reader).iter().all(|item| item.id != ours));
    }

    /// Goes on only when what is in the clipboard now can be put back.
    #[test]
    #[ignore = "uses the clipboard of this computer and puts it back"]
    fn a_copied_text_is_found_used_and_deleted() {
        let (done, ended) = mpsc::channel();
        start_com_thread("clipboard-test", COINIT_APARTMENTTHREADED, move || {
            let mut reader = Reader::new(Arc::default());
            let mut before = read(&mut reader);
            let is_sample = |item: &CopiedItem| item.content == CopiedContent::of_text(SAMPLE);
            for left in before.extract_if(.., |item| is_sample(item)) {
                reader.answer(&ClipboardRequest::Delete(left.id));
            }
            assert!(before.len() < MOST_ITEMS, "a sample would push out an item");
            let newest = before.first().expect("something copied").clone();
            let current = clipboard_text().map(|text| CopiedContent::of_text(&text));
            assert!(
                current == Some(newest.content),
                "the history could not give back what is in the clipboard"
            );
            let steps = std::panic::AssertUnwindSafe(|| use_and_delete(&mut reader));
            let passed = std::panic::catch_unwind(steps).is_ok();
            read(&mut reader);
            let back = reader.answer(&ClipboardRequest::Use {
                item: newest.id,
                plain: false,
            });
            let _sent = done.send((passed, back));
        })
        .expect("a thread");
        let (passed, back) = ended.recv_timeout(LONGEST).expect("an answer");
        assert_eq!(back, Some(ClipboardAnswer::ReadyToPaste(true)));
        assert!(passed);
    }
}
