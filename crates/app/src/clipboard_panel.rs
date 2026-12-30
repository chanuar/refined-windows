use refined_windows_core::clipboard::ClipboardCommand;
use refined_windows_core::text_field::{TextEdit, TextField};

use crate::app_search::plain;
use crate::clipboard_history::{
    ClipboardAnswer, ClipboardHistory, ClipboardRequest, CopiedContent, CopiedItem, History,
};
use crate::on_demand::OnDemand;
use crate::scrolled_list::ListLayout;

/// The open menu of an item.
struct ItemMenu {
    item: String,
    /// Where the pointer asked for it.
    at: Option<(i32, i32)>,
}

/// What was copied is only here while the panel is open.
#[derive(Default)]
pub(crate) struct ClipboardPanelState {
    reader: OnDemand<ClipboardHistory>,
    /// `None` while it is being read.
    pub(crate) history: Option<History>,
    pub(crate) field: TextField,
    pub(crate) list: ListLayout,
    /// The height of the panel the last time, so it opens as it is going to stay.
    pub(crate) last_height: Option<f32>,
    menu: Option<ItemMenu>,
    asks_to_delete_all: bool,
    is_open: bool,
    ready_to_paste: Option<bool>,
}

impl ClipboardPanelState {
    pub(crate) fn started_by(start: impl Fn() -> Option<ClipboardHistory> + 'static) -> Self {
        Self {
            reader: OnDemand::started_by(start),
            ..Self::default()
        }
    }

    pub(crate) fn open(&mut self) {
        self.close();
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
    }

    /// The item whose menu is open, and where the pointer asked for it.
    pub(crate) fn menu(&self) -> Option<(&CopiedItem, Option<(i32, i32)>)> {
        let menu = self.menu.as_ref()?;
        let item = self.items().iter().find(|item| item.id == menu.item)?;
        Some((item, menu.at))
    }

    pub(crate) fn asks_to_delete_all(&self) -> bool {
        self.asks_to_delete_all && !self.items().is_empty()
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
            ClipboardAnswer::History(history) if self.is_open => self.history = Some(history),
            ClipboardAnswer::Picture(id, picture) => {
                if let Some(item) = self.items_mut().iter_mut().find(|item| item.id == id) {
                    item.content = CopiedContent::Picture(Some(picture));
                }
            }
            ClipboardAnswer::History(_) => {}
        }
    }

    pub(crate) fn take_ready_to_paste(&mut self) -> Option<bool> {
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

    pub(crate) fn found(&self) -> Vec<&CopiedItem> {
        let wanted = plain(self.field.text().trim());
        self.items()
            .iter()
            .filter(|item| match &item.content {
                CopiedContent::Text { searched, .. } => searched.contains(&wanted),
                CopiedContent::Picture(_) => wanted.is_empty(),
            })
            .collect()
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
        if self.menu().is_some() || self.asks_to_delete_all() {
            self.close_what_is_over();
            return true;
        }
        let had_text = !self.field.text().is_empty();
        self.change_text(TextField::clear);
        had_text
    }

    pub(crate) fn run(&mut self, command: &ClipboardCommand) {
        self.close_what_is_over();
        match command {
            ClipboardCommand::SetSearch(text) => self.change_text(|field| field.set(text)),
            ClipboardCommand::Paste { item, plain } => self.request(ClipboardRequest::Use {
                item: item.clone(),
                plain: *plain,
            }),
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
            ClipboardCommand::EditSearch
            | ClipboardCommand::KeepAll
            | ClipboardCommand::CloseMenu
            | ClipboardCommand::OpenWindowsSettings => {}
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
        state.accept(ClipboardAnswer::ReadyToPaste(true));
        assert_eq!(state.take_ready_to_paste(), Some(true));
        assert_eq!(state.take_ready_to_paste(), None);
    }
}
