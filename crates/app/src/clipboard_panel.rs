use std::cell::OnceCell;
use std::sync::Arc;

use refined_windows_core::clipboard::{ClipboardCommand, ClipboardView, Step, TextKind};
use refined_windows_core::text_field::{TextEdit, TextField};
use refined_windows_shell::ReadyToPaste;

use crate::app_search::plain;
use crate::clipboard_history::{
    ClipboardAnswer, ClipboardHistory, ClipboardRequest, CopiedContent, CopiedItem, History, Kept,
};
use crate::kept_copy::{KeptCopy, Look};
use crate::on_demand::OnDemand;
use crate::scrolled_list::ListLayout;

/// As many as Windows keeps in its history. The oldest one leaves its place to the next.
const MOST_PINS: usize = 25;
/// All the pins together. Large pictures would take much more.
const MOST_PINNED_BYTES: usize = 32 * 1024 * 1024;

/// The open menu of an item.
struct ItemMenu {
    item: String,
    /// Where the pointer asked for it.
    at: Option<(i32, i32)>,
}

struct Pin {
    item: CopiedItem,
    /// `None` until it has been read.
    copy: Option<Arc<KeptCopy>>,
}

/// What the preview shows of an item.
pub(crate) struct Preview {
    item: String,
    pub(crate) look: Look,
    /// Folding a long text takes a while, so it is done once.
    pub(crate) lines: OnceCell<Vec<String>>,
    pub(crate) list: ListLayout,
}

/// What was copied is only here while the panel is open. What the user pins stays until the app
/// ends.
#[derive(Default)]
pub(crate) struct ClipboardPanelState {
    reader: OnDemand<ClipboardHistory>,
    /// `None` while it is being read.
    pub(crate) history: Option<History>,
    pub(crate) field: TextField,
    pub(crate) list: ListLayout,
    /// The height of the panel the last time, so it opens as it is going to stay.
    pub(crate) last_height: Option<f32>,
    pins: Vec<Pin>,
    view: ClipboardView,
    /// The last thing that was pasted was pinned, so more of them will follow.
    opens_with_pins: bool,
    preview: Option<Preview>,
    /// The item whose preview is being read.
    looks_for: Option<String>,
    menu: Option<ItemMenu>,
    asks_to_delete_all: bool,
    is_open: bool,
    ready_to_paste: Option<ReadyToPaste>,
}

impl ClipboardPanelState {
    pub(crate) fn started_by(start: impl Fn() -> Option<ClipboardHistory> + 'static) -> Self {
        Self {
            reader: OnDemand::started_by(start),
            ..Self::default()
        }
    }

    pub(crate) fn open(&mut self) {
        self.take_answers();
        self.close();
        self.view = if self.opens_with_pins && !self.pins.is_empty() {
            ClipboardView::Pinned
        } else {
            ClipboardView::All
        };
        self.reader.run_while(false);
        self.reader.run_while(true);
        self.is_open = true;
        self.ready_to_paste = None;
        if self.reader.running.is_none() {
            self.history = Some(History::Unreadable);
        }
        self.request(ClipboardRequest::Read);
    }

    /// The chosen item may still be on its way to the clipboard.
    pub(crate) fn close(&mut self) {
        if let Some(reader) = self.reader.running.as_mut() {
            reader.finish();
        }
        self.is_open = false;
        self.history = None;
        self.field.clear();
        self.list = ListLayout::default();
        self.close_what_is_over();
    }

    fn close_what_is_over(&mut self) {
        self.menu = None;
        self.asks_to_delete_all = false;
        self.preview = None;
        self.looks_for = None;
    }

    pub(crate) const fn view(&self) -> ClipboardView {
        self.view
    }

    pub(crate) fn is_pinned(&self, id: &str) -> bool {
        self.pins.iter().any(|pin| pin.item.id == id)
    }

    pub(crate) const fn pin_count(&self) -> usize {
        self.pins.len()
    }

    fn copy_of(&self, id: &str) -> Option<Arc<KeptCopy>> {
        self.pins.iter().find(|pin| pin.item.id == id)?.copy.clone()
    }

    /// The preview that is open and its item.
    pub(crate) fn preview(&self) -> Option<(&CopiedItem, &Preview)> {
        let preview = self.preview.as_ref()?;
        let item = self.find(&preview.item)?;
        Some((item, preview))
    }

    pub(crate) const fn preview_list(&mut self) -> Option<&mut ListLayout> {
        match &mut self.preview {
            Some(preview) => Some(&mut preview.list),
            None => None,
        }
    }

    /// The item whose menu is open, and where the pointer asked for it.
    pub(crate) fn menu(&self) -> Option<(&CopiedItem, Option<(i32, i32)>)> {
        let menu = self.menu.as_ref()?;
        let item = self.find(&menu.item)?;
        Some((item, menu.at))
    }

    pub(crate) fn asks_to_delete_all(&self) -> bool {
        self.asks_to_delete_all && self.can_delete_all()
    }

    /// The pinned ones are taken out one by one.
    pub(crate) fn can_delete_all(&self) -> bool {
        self.view != ClipboardView::Pinned && !self.items().is_empty()
    }

    fn request(&self, request: ClipboardRequest) {
        if let Some(reader) = &self.reader.running {
            reader.request(request);
        }
    }

    pub(crate) fn take_answers(&mut self) {
        let answers = self
            .reader
            .running
            .as_ref()
            .map_or_else(Vec::new, ClipboardHistory::take_answers);
        for answer in answers {
            self.accept(answer);
        }
    }

    fn accept(&mut self, answer: ClipboardAnswer) {
        match answer {
            ClipboardAnswer::ReadyToPaste(ready) => self.ready_to_paste = Some(ready),
            ClipboardAnswer::History(history) if self.is_open => {
                self.history = Some(history);
                self.keep_what_is_missing();
            }
            ClipboardAnswer::Picture(id, picture) => {
                if let Some(item) = self.items_mut().iter_mut().find(|item| item.id == id) {
                    item.content = CopiedContent::Picture(Some(picture));
                }
            }
            ClipboardAnswer::Kept(id, kept) => self.accept_kept(&id, kept),
            ClipboardAnswer::Look(id, look) if self.looks_for.as_ref() == Some(&id) => {
                self.looks_for = None;
                if let Some(look) = look {
                    self.preview = Some(Preview {
                        item: id,
                        look,
                        lines: OnceCell::new(),
                        list: ListLayout::default(),
                    });
                }
            }
            ClipboardAnswer::History(_) | ClipboardAnswer::Look(..) => {}
        }
    }

    fn accept_kept(&mut self, id: &str, kept: Option<Kept>) {
        let Some(place) = self.pins.iter().position(|pin| pin.item.id == id) else {
            return;
        };
        let Some(kept) = kept.filter(|kept| kept.copy.bytes() <= MOST_PINNED_BYTES) else {
            self.pins.remove(place);
            return;
        };
        let pin = &mut self.pins[place];
        pin.copy = Some(kept.copy);
        if let CopiedContent::Picture(picture) = &mut pin.item.content {
            *picture = kept.thumbnail;
        }
        self.let_the_oldest_go();
    }

    /// One that is still being read takes no place yet, because it may not come to stay.
    fn let_the_oldest_go(&mut self) {
        let (mut count, mut bytes) = (0, 0);
        self.pins.retain(|pin| {
            let Some(copy) = &pin.copy else {
                return true;
            };
            count += 1;
            bytes += copy.bytes();
            count <= MOST_PINS && bytes <= MOST_PINNED_BYTES
        });
    }

    /// The panel can close before an item is read.
    fn keep_what_is_missing(&mut self) {
        let Some(History::Items(items)) = &self.history else {
            return;
        };
        self.pins
            .retain(|pin| pin.copy.is_some() || items.iter().any(|item| item.id == pin.item.id));
        for pin in self.pins.iter().filter(|pin| pin.copy.is_none()) {
            self.request(ClipboardRequest::Keep(pin.item.id.clone()));
        }
    }

    pub(crate) fn take_ready_to_paste(&mut self) -> Option<ReadyToPaste> {
        self.take_answers();
        let ready = self.ready_to_paste.take();
        if ready.is_some() && !self.is_open {
            self.reader.run_while(false);
        }
        ready
    }

    pub(crate) fn items(&self) -> &[CopiedItem] {
        match &self.history {
            Some(History::Items(items)) => items,
            _ => &[],
        }
    }

    fn items_mut(&mut self) -> &mut [CopiedItem] {
        match &mut self.history {
            Some(History::Items(items)) => items,
            _ => &mut [],
        }
    }

    fn find(&self, id: &str) -> Option<&CopiedItem> {
        let copied = self.items().iter();
        copied
            .chain(self.pins.iter().map(|pin| &pin.item))
            .find(|item| item.id == id)
    }

    /// What the view has, before searching.
    pub(crate) fn in_view(&self) -> Vec<&CopiedItem> {
        let shows = |item: &&CopiedItem| match (self.view, &item.content) {
            (ClipboardView::Pictures, content) => matches!(content, CopiedContent::Picture(_)),
            (ClipboardView::Links, CopiedContent::Text { kind, .. }) => *kind == TextKind::Link,
            (ClipboardView::Links, CopiedContent::Picture(_)) => false,
            (ClipboardView::All | ClipboardView::Pinned, _) => true,
        };
        if self.view == ClipboardView::Pinned {
            self.pins.iter().map(|pin| &pin.item).collect()
        } else {
            self.items().iter().filter(shows).collect()
        }
    }

    pub(crate) fn found(&self) -> Vec<&CopiedItem> {
        let wanted = plain(self.field.text().trim());
        let mut found = self.in_view();
        found.retain(|item| match &item.content {
            CopiedContent::Text { searched, .. } => searched.contains(&wanted),
            CopiedContent::Picture(_) => wanted.is_empty(),
        });
        found
    }

    pub(crate) fn typed(&mut self, edit: &TextEdit) {
        self.close_what_is_over();
        self.change_text(|field| field.edit(edit));
    }

    fn change_text(&mut self, change: impl FnOnce(&mut TextField)) {
        let before = self.field.text().to_owned();
        change(&mut self.field);
        if self.field.text() != before {
            self.list = ListLayout::default();
        }
    }

    pub(crate) fn step_back(&mut self) -> bool {
        if self.menu().is_some() || self.asks_to_delete_all() || self.preview.is_some() {
            self.close_what_is_over();
            return true;
        }
        let had_text = !self.field.text().is_empty();
        self.change_text(TextField::clear);
        had_text
    }

    pub(crate) fn run(&mut self, command: &ClipboardCommand) {
        match command {
            ClipboardCommand::Preview(item) => {
                self.menu = None;
                self.look_for(item.clone());
                return;
            }
            ClipboardCommand::StepPreview(step) => return self.step_preview(*step),
            ClipboardCommand::TogglePin(item) => return self.toggle_pin(item),
            ClipboardCommand::ShowMenu(_) | ClipboardCommand::ShowMenuAt(..)
                if self.preview.is_some() =>
            {
                return;
            }
            _ => {}
        }
        self.close_what_is_over();
        match command {
            ClipboardCommand::SetSearch(text) => self.change_text(|field| field.set(text)),
            ClipboardCommand::Paste { item, plain } => self.paste(item, *plain),
            ClipboardCommand::ShowView(view) => self.show(*view),
            ClipboardCommand::StepView(step) => self.show(self.view.beside(*step)),
            ClipboardCommand::Delete(id) => {
                if let Some(History::Items(items)) = &mut self.history {
                    items.retain(|item| item.id != *id);
                }
                self.request(ClipboardRequest::Delete(id.clone()));
            }
            ClipboardCommand::DeleteAll => self.request(ClipboardRequest::DeleteAll),
            ClipboardCommand::AskDeleteAll => self.asks_to_delete_all = true,
            ClipboardCommand::ShowMenu(item) => self.show_menu(item, None),
            ClipboardCommand::ShowMenuAt(item, at) => self.show_menu(item, Some(*at)),
            ClipboardCommand::Preview(_)
            | ClipboardCommand::StepPreview(_)
            | ClipboardCommand::ClosePreview
            | ClipboardCommand::TogglePin(_)
            | ClipboardCommand::EditSearch
            | ClipboardCommand::KeepAll
            | ClipboardCommand::CloseMenu
            | ClipboardCommand::OpenWindowsSettings => {}
        }
    }

    /// Windows gives an item back whole, so it does it while it still has it.
    fn paste(&mut self, id: &str, plain: bool) {
        self.opens_with_pins = self.view == ClipboardView::Pinned;
        let is_in_history = self.items().iter().any(|item| item.id == id);
        let request = match self.copy_of(id).filter(|_| !is_in_history) {
            Some(copy) => ClipboardRequest::UseKept { copy, plain },
            None => ClipboardRequest::Use {
                item: id.to_owned(),
                plain,
            },
        };
        self.request(request);
    }

    fn show(&mut self, view: ClipboardView) {
        if self.view != view {
            self.view = view;
            self.list = ListLayout::default();
        }
    }

    fn toggle_pin(&mut self, id: &str) {
        self.menu = None;
        self.asks_to_delete_all = false;
        if self.is_pinned(id) {
            self.pins.retain(|pin| pin.item.id != id);
            if self.view == ClipboardView::Pinned {
                self.preview = None;
            }
            return;
        }
        let Some(item) = self.items().iter().find(|item| item.id == id).cloned() else {
            return;
        };
        self.pins.insert(0, Pin { item, copy: None });
        self.request(ClipboardRequest::Keep(id.to_owned()));
    }

    fn look_for(&mut self, item: String) {
        let copy = self.copy_of(&item);
        self.looks_for = Some(item.clone());
        self.request(ClipboardRequest::Look { item, copy });
    }

    /// Several steps can be asked for before the first one is read.
    fn step_preview(&mut self, step: Step) {
        let shown = self.preview.as_ref().map(|preview| &preview.item);
        let Some(from) = self.looks_for.as_ref().or(shown) else {
            return;
        };
        let found = self.found();
        let place = found.iter().position(|item| item.id == *from);
        let next = place.and_then(|place| match step {
            Step::Next => found.get(place + 1),
            Step::Previous => found.get(place.checked_sub(1)?),
        });
        if let Some(next) = next.map(|item| item.id.clone()) {
            self.look_for(next);
        }
    }

    fn show_menu(&mut self, item: &str, at: Option<(i32, i32)>) {
        self.menu = Some(ItemMenu {
            item: item.to_owned(),
            at,
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use refined_windows_core::time::Timestamp;
    use refined_windows_shell::ClipboardVersion;

    use super::*;

    pub(crate) const TEXTS: [&str; 4] = [
        "La reunión pasa al jueves a las 10:30, en la sala pequeña.",
        "https://example.com/recetas/pan-de-centeno",
        "git switch -c nueva-rama\ngit push -u origin nueva-rama",
        "Gracias por avisar. Lo reviso esta tarde y te digo algo antes de las siete, que mañana estoy fuera todo el día.",
    ];

    pub(crate) fn state_with(history: Option<History>) -> ClipboardPanelState {
        ClipboardPanelState {
            history,
            is_open: true,
            ..ClipboardPanelState::default()
        }
    }

    pub(crate) fn copied(count: usize) -> ClipboardPanelState {
        let texts = TEXTS
            .iter()
            .cycle()
            .map(|text| CopiedContent::of_text(text));
        let mut contents: Vec<CopiedContent> = texts.take(count).collect();
        if count > 2 {
            contents[2] = CopiedContent::Picture(None);
        }
        let items = (0..)
            .zip(contents)
            .map(|(place, content)| CopiedItem {
                id: format!("item {place}"),
                at: Timestamp::from_unix_seconds(1_800_000_000 - place * 60),
                content,
            })
            .collect();
        state_with(Some(History::Items(items)))
    }

    pub(crate) fn keep(state: &mut ClipboardPanelState, id: &str) {
        keep_text(state, id, id);
    }

    fn keep_text(state: &mut ClipboardPanelState, id: &str, text: &str) {
        state.run(&ClipboardCommand::TogglePin(id.to_owned()));
        let kept = Kept {
            copy: Arc::new(KeptCopy::of_text(text)),
            thumbnail: None,
        };
        state.accept(ClipboardAnswer::Kept(id.to_owned(), Some(kept)));
    }

    pub(crate) fn look_at(state: &mut ClipboardPanelState, id: &str, look: Look) {
        state.run(&ClipboardCommand::Preview(id.to_owned()));
        state.accept(ClipboardAnswer::Look(id.to_owned(), Some(look)));
    }

    fn ids(state: &ClipboardPanelState) -> Vec<&str> {
        state.found().iter().map(|item| item.id.as_str()).collect()
    }

    fn write(state: &mut ClipboardPanelState, text: &str) {
        state.typed(&TextEdit::Insert(text.to_owned()));
    }

    #[test]
    fn it_finds_texts_whatever_their_accents_and_case() {
        let mut state = copied(4);
        assert_eq!(state.found().len(), 4);
        write(&mut state, " REUNION pasa ");
        let found = state.found();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "item 0");
    }

    #[test]
    fn pictures_are_only_there_while_nothing_is_searched() {
        let mut state = copied(4);
        write(&mut state, "a");
        assert!(state.found().iter().all(|item| item.id != "item 2"));
        assert!(state.step_back());
        assert_eq!(state.found().len(), 4);
        assert!(!state.step_back());
    }

    #[test]
    fn going_back_closes_what_is_over_the_list_before_clearing_the_text() {
        let mut state = copied(4);
        write(&mut state, "reunion");
        state.run(&ClipboardCommand::ShowMenu("item 0".to_owned()));
        assert!(state.menu().is_some());
        assert!(state.step_back());
        assert!(state.menu().is_none());
        state.run(&ClipboardCommand::AskDeleteAll);
        assert!(state.asks_to_delete_all());
        assert!(state.step_back());
        assert!(!state.asks_to_delete_all());
        assert_eq!(state.field.text(), "reunion");
        assert!(state.step_back());
        assert!(!state.step_back());
    }

    #[test]
    fn writing_closes_the_menu_and_the_question() {
        let mut state = copied(4);
        state.run(&ClipboardCommand::ShowMenu("item 1".to_owned()));
        write(&mut state, "a");
        assert!(state.menu().is_none());
        state.run(&ClipboardCommand::AskDeleteAll);
        write(&mut state, "b");
        assert!(!state.asks_to_delete_all());
    }

    #[test]
    fn the_menu_goes_away_with_its_item() {
        let mut state = copied(3);
        state.run(&ClipboardCommand::ShowMenu("item 1".to_owned()));
        state.accept(ClipboardAnswer::History(History::Items(Vec::new())));
        assert!(state.menu().is_none());
        assert!(!state.step_back());
    }

    #[test]
    fn nothing_copied_stays_once_the_panel_closes() {
        let mut state = copied(4);
        write(&mut state, "git");
        state.close();
        assert_eq!(state.history, None);
        assert_eq!(state.field.text(), "");
        state.accept(ClipboardAnswer::History(History::Items(Vec::new())));
        assert_eq!(state.history, None);
    }

    #[test]
    fn a_deleted_item_leaves_the_list_at_once() {
        let mut state = copied(3);
        state.run(&ClipboardCommand::Delete("item 1".to_owned()));
        let left: Vec<&str> = state.items().iter().map(|item| item.id.as_str()).collect();
        assert_eq!(left, ["item 0", "item 2"]);
    }

    #[test]
    fn what_is_ready_to_paste_is_told_once() {
        let mut state = copied(1);
        assert_eq!(state.take_ready_to_paste(), None);
        state.close();
        let ready = ReadyToPaste::Yes {
            version: ClipboardVersion::current(),
            until: std::time::Instant::now(),
        };
        state.accept(ClipboardAnswer::ReadyToPaste(ready));
        assert_eq!(state.take_ready_to_paste(), Some(ready));
        assert_eq!(state.take_ready_to_paste(), None);
    }

    #[test]
    fn each_view_has_its_own_items_and_searches_among_them() {
        let mut state = copied(4);
        keep(&mut state, "item 3");
        for (view, expected) in [
            (ClipboardView::Pictures, vec!["item 2"]),
            (ClipboardView::Links, vec!["item 1"]),
            (ClipboardView::Pinned, vec!["item 3"]),
            (
                ClipboardView::All,
                vec!["item 0", "item 1", "item 2", "item 3"],
            ),
        ] {
            state.run(&ClipboardCommand::ShowView(view));
            assert_eq!(ids(&state), expected);
        }
        write(&mut state, "reunion");
        assert_eq!(ids(&state), ["item 0"]);
        state.run(&ClipboardCommand::StepView(Step::Previous));
        assert_eq!(state.view(), ClipboardView::Pinned);
        assert_eq!(ids(&state), <[&str; 0]>::default());
    }

    #[test]
    fn what_is_pinned_stays_when_the_history_forgets_it() {
        let mut state = copied(4);
        keep(&mut state, "item 1");
        keep(&mut state, "item 0");
        state.run(&ClipboardCommand::Delete("item 1".to_owned()));
        state.accept(ClipboardAnswer::History(History::Items(Vec::new())));
        state.close();
        state.accept(ClipboardAnswer::ReadyToPaste(ReadyToPaste::No));
        state.run(&ClipboardCommand::ShowView(ClipboardView::Pinned));
        assert_eq!(ids(&state), ["item 0", "item 1"]);
        state.run(&ClipboardCommand::TogglePin("item 0".to_owned()));
        assert_eq!(ids(&state), ["item 1"]);
        assert!(!state.can_delete_all());
    }

    #[test]
    fn an_item_that_cannot_be_kept_is_not_pinned() {
        let mut state = copied(2);
        state.run(&ClipboardCommand::TogglePin("item 0".to_owned()));
        assert!(state.is_pinned("item 0"));
        state.accept(ClipboardAnswer::Kept("item 0".to_owned(), None));
        assert!(!state.is_pinned("item 0"));
        state.run(&ClipboardCommand::TogglePin("item 1".to_owned()));
        state.accept(ClipboardAnswer::History(History::Items(Vec::new())));
        assert!(!state.is_pinned("item 1"));
    }

    #[test]
    fn a_pin_that_takes_too_much_does_not_push_out_the_others() {
        let mut state = copied(3);
        keep(&mut state, "item 0");
        let too_much = "a".repeat(MOST_PINNED_BYTES + 1);
        keep_text(&mut state, "item 1", &too_much);
        assert!(state.is_pinned("item 0") && !state.is_pinned("item 1"));
    }

    #[test]
    fn the_oldest_pins_leave_when_they_take_too_much() {
        let mut state = copied(4);
        let a_third = "a".repeat(MOST_PINNED_BYTES / 3);
        for place in 0..4 {
            keep_text(&mut state, &format!("item {place}"), &a_third);
        }
        assert_eq!(state.pin_count(), 3);
        assert!(!state.is_pinned("item 0"));
    }

    #[test]
    fn only_what_comes_to_stay_takes_the_place_of_the_oldest_pin() {
        let mut state = copied(25);
        for place in 0..25 {
            keep(&mut state, &format!("item {place}"));
        }
        let more = (0..2).map(|place| CopiedItem {
            id: format!("new {place}"),
            at: Timestamp::from_unix_seconds(1_800_000_100),
            content: CopiedContent::of_text("new"),
        });
        state.accept(ClipboardAnswer::History(History::Items(more.collect())));
        for copy in [None, Some("a".repeat(MOST_PINNED_BYTES + 1))] {
            state.run(&ClipboardCommand::TogglePin("new 1".to_owned()));
            let kept = copy.map(|text| Kept {
                copy: Arc::new(KeptCopy::of_text(&text)),
                thumbnail: None,
            });
            state.accept(ClipboardAnswer::Kept("new 1".to_owned(), kept));
            assert_eq!(state.pin_count(), MOST_PINS);
            assert!(state.is_pinned("item 0") && !state.is_pinned("new 1"));
        }
        keep(&mut state, "new 0");
        assert_eq!(state.pin_count(), MOST_PINS);
        assert!(state.is_pinned("new 0") && !state.is_pinned("item 0"));
    }

    #[test]
    fn it_opens_with_the_pins_after_pasting_one_of_them() {
        let mut state = copied(3);
        keep(&mut state, "item 1");
        let paste = ClipboardCommand::Paste {
            item: "item 1".to_owned(),
            plain: false,
        };
        state.run(&ClipboardCommand::ShowView(ClipboardView::Pinned));
        state.run(&paste);
        state.open();
        assert_eq!(state.view(), ClipboardView::Pinned);
        state.run(&ClipboardCommand::ShowView(ClipboardView::Links));
        state.run(&paste);
        state.open();
        assert_eq!(state.view(), ClipboardView::All);
    }

    #[test]
    fn the_preview_goes_from_item_to_item_and_closes_before_anything_else() {
        let mut state = copied(4);
        let text = || Look::Text("one".to_owned());
        look_at(&mut state, "item 0", text());
        let shown = |state: &ClipboardPanelState| state.preview().map(|(item, _)| item.id.clone());
        assert_eq!(shown(&state).as_deref(), Some("item 0"));
        state.run(&ClipboardCommand::StepPreview(Step::Previous));
        assert_eq!(state.looks_for, None);
        state.run(&ClipboardCommand::StepPreview(Step::Next));
        state.run(&ClipboardCommand::StepPreview(Step::Next));
        state.accept(ClipboardAnswer::Look("item 1".to_owned(), Some(text())));
        assert_eq!(shown(&state).as_deref(), Some("item 0"));
        state.accept(ClipboardAnswer::Look("item 2".to_owned(), Some(text())));
        assert_eq!(shown(&state).as_deref(), Some("item 2"));
        state.run(&ClipboardCommand::TogglePin("item 2".to_owned()));
        assert!(state.preview().is_some());
        assert!(state.step_back());
        assert!(state.preview().is_none());
        assert!(!state.step_back());
    }
}
