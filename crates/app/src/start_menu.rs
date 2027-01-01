use std::path::PathBuf;
use std::time::Instant;

use refined_windows_core::scene::Action;
use refined_windows_core::start::{StartCommand, StartMenu};
use refined_windows_core::text_field::{TextEdit, TextField};

use crate::app_search::{has_word_with, search};
use crate::icon_cache::IconCache;
use crate::installed_apps::InstalledApp;
use crate::open_windows::AppSource;
use crate::recent_files::RecentFile;
use crate::scrolled_list::ListLayout;
use crate::start_loader::{IconKey, StartLoaded, StartLoader, StartRequest};

const MOST_APPS_FOUND: usize = 5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum StartView {
    #[default]
    Pinned,
    AllApps,
}

#[derive(Default)]
pub(crate) struct StartMenuState {
    loader: Option<StartLoader>,
    pub(crate) apps: Vec<InstalledApp>,
    pub(crate) recent: Vec<RecentFile>,
    recent_wanted: bool,
    files: Vec<PathBuf>,
    waits_for_files: bool,
    pub(crate) icons: IconCache<IconKey>,
    pub(crate) field: TextField,
    pub(crate) view: StartView,
    pub(crate) menu: Option<StartMenu>,
    /// Where the pointer opened it.
    pub(crate) menu_at: Option<(i32, i32)>,
    pub(crate) list: ListLayout,
    imported_pins: Option<Vec<String>>,
}

impl StartMenuState {
    /// Everything the first view shows is asked for now, so the menu opens complete.
    pub(crate) fn with_loader(loader: Option<StartLoader>, with_recent: bool) -> Self {
        let state = Self {
            loader,
            recent_wanted: with_recent,
            ..Self::default()
        };
        state.ask_again();
        state
    }

    pub(crate) const fn can_load(&self) -> bool {
        self.loader.is_some()
    }

    fn request(&self, request: StartRequest) {
        if let Some(loader) = &self.loader {
            loader.request(request);
        }
    }

    fn search(&self, text: String) {
        if let Some(loader) = &self.loader {
            loader.search(text);
        }
    }

    pub(crate) fn import_pins(&self) {
        self.request(StartRequest::ImportPins);
    }

    /// What is known stays in place until the answer arrives.
    pub(crate) fn ask_again(&self) {
        if self.recent_wanted {
            self.request(StartRequest::Recent);
        }
        self.request(StartRequest::Apps);
    }

    pub(crate) fn set_recent_wanted(&mut self, wanted: bool) {
        self.recent_wanted = wanted;
        if wanted {
            self.request(StartRequest::Recent);
        } else {
            self.recent.clear();
            self.forget_icons(|_| true);
            self.request(StartRequest::ForgetRecent);
        }
    }

    pub(crate) fn closed(&mut self, pins: &[String]) {
        self.show(StartView::Pinned);
        self.field.clear();
        self.files.clear();
        self.forget_icons(|app| pins.iter().any(|pin| pin == app));
    }

    /// An icon goes with the path of its file, so it is only kept while the file is in the menu.
    /// One that is still on its way is not kept when it arrives.
    fn forget_icons(&mut self, keeps_app: impl Fn(&str) -> bool) {
        let (recent, files) = (&self.recent, &self.files);
        let is_kept = |key: &IconKey| match key {
            IconKey::App(id) => keeps_app(id),
            IconKey::File(path) => {
                recent.iter().any(|file| file.path == *path) || files.contains(path)
            }
        };
        self.icons.forget(is_kept, 0);
        self.icons.wait_only_for(is_kept);
    }

    pub(crate) fn take_loaded(&mut self, pins: &[String]) {
        let loaded = self
            .loader
            .as_ref()
            .map_or_else(Vec::new, StartLoader::take_loaded);
        if loaded.is_empty() {
            return;
        }
        for item in loaded {
            self.accept(item);
        }
        self.load_icons(self.first_view(pins));
    }

    fn first_view(&self, pins: &[String]) -> Vec<IconKey> {
        let apps = pins.iter().cloned().map(IconKey::App);
        let files = self
            .recent
            .iter()
            .map(|file| IconKey::File(file.path.clone()));
        apps.chain(files).collect()
    }

    fn accept(&mut self, loaded: StartLoaded) {
        match loaded {
            StartLoaded::Apps(apps) => self.apps = apps,
            StartLoaded::ImportedPins(pins) => self.imported_pins = Some(pins),
            StartLoaded::Recent(recent) if self.recent_wanted => {
                self.recent = recent;
                self.forget_icons(|_| true);
            }
            StartLoaded::Recent(_) => {}
            StartLoaded::Files(text, files) => {
                if text == self.field.text() {
                    self.files = files;
                    self.waits_for_files = false;
                }
            }
            StartLoaded::Icons(icons) => {
                let now = Instant::now();
                for (key, icon) in icons {
                    if self.icons.is_waiting_for(&key) {
                        self.icons.answered(key, icon, now);
                    }
                }
            }
        }
    }

    pub(crate) fn take_imported_pins(&mut self) -> Option<Vec<String>> {
        self.imported_pins.take()
    }

    pub(crate) fn app(&self, id: &str) -> Option<&InstalledApp> {
        self.apps.iter().find(|app| app.id == id)
    }

    pub(crate) fn found_apps(&self) -> Vec<&InstalledApp> {
        search(&self.apps, self.field.text(), MOST_APPS_FOUND)
    }

    /// Until the new answer arrives, the files that still match stay in place.
    pub(crate) fn found_files(&self) -> Vec<&PathBuf> {
        self.files
            .iter()
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| has_word_with(&name.to_string_lossy(), self.field.text()))
            })
            .collect()
    }

    pub(crate) const fn waits_for_files(&self) -> bool {
        self.waits_for_files
    }

    pub(crate) fn typed(&mut self, edit: &TextEdit) {
        let before = self.field.text().to_owned();
        self.menu = None;
        self.field.edit(edit);
        self.text_changed(&before);
    }

    fn text_changed(&mut self, before: &str) {
        if self.field.text() == before {
            return;
        }
        self.list = ListLayout::default();
        if self.field.is_blank() {
            self.files.clear();
        } else {
            self.waits_for_files = self.can_load();
            self.search(self.field.text().to_owned());
        }
    }

    pub(crate) fn step_back(&mut self) -> bool {
        if self.menu.take().is_some() {
            return true;
        }
        if self.field.text().is_empty() {
            return false;
        }
        self.typed(&TextEdit::SelectAll);
        self.typed(&TextEdit::DeleteBefore);
        true
    }

    /// What changes in the menu itself. What it opens is up to the caller.
    pub(crate) fn run(&mut self, command: &StartCommand) {
        match command {
            StartCommand::SetSearch(text) => {
                let before = self.field.text().to_owned();
                self.menu = None;
                self.field.set(text);
                self.text_changed(&before);
            }
            StartCommand::ShowPinned => self.show(StartView::Pinned),
            StartCommand::ShowAllApps => self.show(StartView::AllApps),
            StartCommand::ShowMenu(menu) => {
                let is_open = self.menu.as_ref() == Some(menu);
                self.menu = (!is_open).then(|| menu.clone());
                self.menu_at = None;
            }
            StartCommand::ShowMenuAt(app, at) => {
                self.menu = Some(StartMenu::App(app.clone()));
                self.menu_at = Some(*at);
            }
            _ => self.menu = None,
        }
    }

    fn show(&mut self, view: StartView) {
        self.view = view;
        self.menu = None;
        self.list = ListLayout::default();
    }

    pub(crate) fn reveal(&mut self, action: &Action) {
        self.list.reveal(action);
    }

    pub(crate) fn load_icons(&mut self, wanted: Vec<IconKey>) {
        let now = Instant::now();
        let sources: Vec<(IconKey, AppSource)> = wanted
            .into_iter()
            .filter(|key| self.icons.should_load(key, now))
            .filter_map(|key| {
                let source = match &key {
                    IconKey::App(id) => self.app(id)?.icon_source(),
                    IconKey::File(path) => AppSource {
                        user_model_id: None,
                        executable: Some(path.clone()),
                    },
                };
                Some((key, source))
            })
            .collect();
        if sources.is_empty() || !self.can_load() {
            return;
        }
        for (key, _) in &sources {
            self.icons.asked(key.clone());
        }
        self.request(StartRequest::Icons(sources));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use refined_windows_core::media::Artwork;
    use refined_windows_core::scroll::ScrollMove;
    use refined_windows_core::time::Timestamp;

    use super::*;

    fn insert(text: &str) -> TextEdit {
        TextEdit::Insert(text.to_owned())
    }

    pub(crate) fn with_apps(names: &[&str]) -> StartMenuState {
        let mut state = StartMenuState::default();
        let apps = names
            .iter()
            .map(|name| InstalledApp {
                id: format!("id.{name}"),
                name: (*name).to_owned(),
                executable: Some(PathBuf::from(format!(r"C:\Apps\{name}.exe"))),
            })
            .collect();
        state.accept(StartLoaded::Apps(apps));
        state
    }

    fn files(state: &mut StartMenuState, text: &str, names: &[&str]) {
        let paths = names.iter().map(PathBuf::from).collect();
        state.accept(StartLoaded::Files(text.to_owned(), paths));
    }

    #[test]
    fn an_answer_to_an_older_text_is_ignored() {
        let mut state = StartMenuState::default();
        state.typed(&insert("bu"));
        files(&mut state, "b", &["bread.txt"]);
        assert_eq!(state.found_files(), Vec::<&PathBuf>::new());
        files(&mut state, "bu", &["budget.ods", "bus.pdf"]);
        assert_eq!(state.found_files().len(), 2);
        state.typed(&insert("d"));
        assert_eq!(state.found_files(), [&PathBuf::from("budget.ods")]);
    }

    #[test]
    fn going_back_closes_the_menu_then_clears_the_text() {
        let mut state = StartMenuState::default();
        state.typed(&insert("notes"));
        state.run(&StartCommand::ShowMenu(StartMenu::Power));
        assert!(state.step_back());
        assert_eq!(state.menu, None);
        assert_eq!(state.field.text(), "notes");
        assert!(state.step_back());
        assert_eq!(state.field.text(), "");
        assert!(!state.step_back());
    }

    #[test]
    fn the_same_button_opens_and_closes_its_menu() {
        let mut state = StartMenuState::default();
        let power = StartCommand::ShowMenu(StartMenu::Power);
        state.run(&power);
        assert_eq!(state.menu, Some(StartMenu::Power));
        state.run(&power);
        assert_eq!(state.menu, None);
    }

    #[test]
    fn closing_forgets_what_was_written_and_seen() {
        let mut state = StartMenuState::default();
        state.run(&StartCommand::ShowAllApps);
        state.list.scroll(ScrollMove::By(56));
        state.typed(&insert("a"));
        files(&mut state, "a", &["a.txt"]);
        state.closed(&[]);
        assert_eq!(state.view, StartView::Pinned);
        assert!(state.field.is_blank());
        assert_eq!(state.files, Vec::<PathBuf>::new());
        assert_eq!(state.list, ListLayout::default());
    }

    #[test]
    fn an_icon_that_arrives_after_closing_is_not_kept() {
        let mut state = with_apps(&["Mail"]);
        state.typed(&insert("a"));
        files(&mut state, "a", &["a.txt"]);
        let file = IconKey::File(PathBuf::from("a.txt"));
        let pinned = IconKey::App("id.Mail".to_owned());
        for key in [&file, &pinned] {
            state.icons.asked(key.clone());
        }
        state.closed(&["id.Mail".to_owned()]);
        assert!(state.icons.should_load(&file, Instant::now()));
        let picture = Artwork::from_premultiplied_bgra(1, 1, Arc::from([0u8; 4].as_slice()));
        let late = [&file, &pinned].map(|key| (key.clone(), picture.clone()));
        state.accept(StartLoaded::Icons(late.into()));
        assert!(state.icons.get(&file).is_none());
        assert!(state.icons.get(&pinned).is_some());
        state.icons.asked(file.clone());
        state.accept(StartLoaded::Icons(vec![(file.clone(), None)]));
        state.closed(&[]);
        assert!(state.icons.should_load(&file, Instant::now()));
    }

    #[test]
    fn the_recent_files_wait_ready_for_the_next_time() {
        let mut state = with_apps(&["Mail", "Paint"]);
        state.set_recent_wanted(true);
        let path = PathBuf::from(r"C:\Notes\list.txt");
        let list = RecentFile {
            path: path.clone(),
            opened: Timestamp::from_unix_seconds(0),
        };
        state.accept(StartLoaded::Recent(vec![list.clone()]));
        let pins = ["id.Mail".to_owned()];
        let kept = [IconKey::App("id.Mail".to_owned()), IconKey::File(path)];
        assert_eq!(state.first_view(&pins), kept);
        let picture = Artwork::from_premultiplied_bgra(1, 1, Arc::from([0u8; 4].as_slice()));
        let other = IconKey::App("id.Paint".to_owned());
        let icons = kept.iter().chain([&other]);
        icons
            .clone()
            .cloned()
            .for_each(|key| state.icons.asked(key));
        state.accept(StartLoaded::Icons(
            icons.map(|key| (key.clone(), picture.clone())).collect(),
        ));
        state.closed(&pins);
        assert_eq!(state.recent.len(), 1);
        assert!(kept.iter().all(|key| state.icons.get(key).is_some()));
        assert!(state.icons.get(&other).is_none());
        state.set_recent_wanted(false);
        assert!(state.icons.get(&kept[0]).is_some());
        assert!(state.icons.get(&kept[1]).is_none());
        assert_eq!(state.recent, []);
        state.accept(StartLoaded::Recent(vec![list]));
        assert_eq!(state.recent, []);
    }
}
