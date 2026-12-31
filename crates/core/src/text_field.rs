const LONGEST_LINE: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEdit {
    Insert(String),
    DeleteBefore,
    DeleteWordBefore,
    DeleteAfter,
    Left,
    Right,
    Start,
    End,
    SelectAll,
}

/// One line of text with a caret. The only selection is the whole text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextField {
    text: String,
    caret: usize,
    all_selected: bool,
    longest: usize,
}

impl Default for TextField {
    fn default() -> Self {
        Self::with_room_for(LONGEST_LINE)
    }
}

impl TextField {
    pub const fn with_room_for(characters: usize) -> Self {
        Self {
            text: String::new(),
            caret: 0,
            all_selected: false,
            longest: characters,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn before_caret(&self) -> &str {
        &self.text[..self.caret]
    }

    pub const fn all_selected(&self) -> bool {
        self.all_selected
    }

    /// The same field with its text hidden.
    #[must_use]
    pub fn with_each_character_as(&self, character: char) -> Self {
        let hidden = |text: &str| -> String { text.chars().map(|_| character).collect() };
        Self {
            text: hidden(&self.text),
            caret: hidden(self.before_caret()).len(),
            all_selected: self.all_selected,
            longest: self.longest,
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::with_room_for(self.longest);
    }

    pub fn set(&mut self, text: &str) {
        self.clear();
        self.insert(text);
    }

    pub fn edit(&mut self, edit: &TextEdit) {
        let selected = std::mem::take(&mut self.all_selected);
        match edit {
            TextEdit::SelectAll => self.all_selected = !self.text.is_empty(),
            TextEdit::Insert(text) => {
                if selected {
                    self.clear();
                }
                self.insert(text);
            }
            TextEdit::DeleteBefore | TextEdit::DeleteWordBefore | TextEdit::DeleteAfter
                if selected =>
            {
                self.clear();
            }
            TextEdit::DeleteBefore => self.delete_back_to(self.previous()),
            TextEdit::DeleteWordBefore => self.delete_back_to(self.word_start()),
            TextEdit::DeleteAfter => {
                let next = self.next();
                self.text.drain(self.caret..next);
            }
            TextEdit::Left if selected => self.caret = 0,
            TextEdit::Right if selected => self.caret = self.text.len(),
            TextEdit::Left => self.caret = self.previous(),
            TextEdit::Right => self.caret = self.next(),
            TextEdit::Start => self.caret = 0,
            TextEdit::End => self.caret = self.text.len(),
        }
    }

    fn insert(&mut self, text: &str) {
        let room = self.longest.saturating_sub(self.text.chars().count());
        let line: String = text
            .chars()
            .map(|character| {
                if character.is_whitespace() {
                    ' '
                } else {
                    character
                }
            })
            .filter(|character| !character.is_control())
            .take(room)
            .collect();
        self.text.insert_str(self.caret, &line);
        self.caret += line.len();
    }

    fn delete_back_to(&mut self, start: usize) {
        self.text.drain(start..self.caret);
        self.caret = start;
    }

    fn previous(&self) -> usize {
        self.before_caret()
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next(&self) -> usize {
        self.text[self.caret..]
            .chars()
            .next()
            .map_or(self.caret, |character| self.caret + character.len_utf8())
    }

    fn word_start(&self) -> usize {
        let before = self.before_caret().trim_end();
        before
            .char_indices()
            .rev()
            .find(|(_, character)| character.is_whitespace())
            .map_or(0, |(index, space)| index + space.len_utf8())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> TextField {
        let mut field = TextField::default();
        field.set(text);
        field
    }

    #[test]
    fn letters_with_accents_are_whole_steps() {
        let mut field = typed("año");
        field.edit(&TextEdit::Left);
        field.edit(&TextEdit::DeleteBefore);
        assert_eq!(field.text(), "ao");
        field.edit(&TextEdit::Insert("ñ".to_owned()));
        assert_eq!(field.text(), "año");
        assert_eq!(field.before_caret(), "añ");
        field.edit(&TextEdit::Start);
        field.edit(&TextEdit::Right);
        field.edit(&TextEdit::DeleteAfter);
        assert_eq!(field.text(), "ao");
    }

    #[test]
    fn the_ends_of_the_text_stop_the_caret() {
        let mut field = typed("a");
        for edit in [TextEdit::Right, TextEdit::DeleteAfter, TextEdit::Right] {
            field.edit(&edit);
        }
        assert_eq!(field.text(), "a");
        field.edit(&TextEdit::Start);
        for edit in [TextEdit::Left, TextEdit::DeleteBefore] {
            field.edit(&edit);
        }
        assert_eq!(field.text(), "a");
    }

    #[test]
    fn a_word_goes_with_the_space_after_it() {
        let mut field = typed("visual studio  ");
        field.edit(&TextEdit::DeleteWordBefore);
        assert_eq!(field.text(), "visual ");
        field.edit(&TextEdit::DeleteWordBefore);
        assert_eq!(field.text(), "");
    }

    #[test]
    fn typing_over_the_whole_text_replaces_it() {
        let mut field = typed("notas");
        field.edit(&TextEdit::SelectAll);
        assert!(field.all_selected());
        field.edit(&TextEdit::Insert("c".to_owned()));
        assert_eq!(field.text(), "c");
        assert!(!field.all_selected());
        field.edit(&TextEdit::SelectAll);
        field.edit(&TextEdit::DeleteAfter);
        assert_eq!(field, TextField::default());
        field.edit(&TextEdit::SelectAll);
        assert!(!field.all_selected());
    }

    #[test]
    fn pasted_text_becomes_one_short_line() {
        let mut field = TextField::default();
        field.edit(&TextEdit::Insert("one\r\ntwo\u{7}".to_owned()));
        assert_eq!(field.text(), "one  two");
        field.edit(&TextEdit::Insert("x".repeat(LONGEST_LINE * 2)));
        assert_eq!(field.text().chars().count(), LONGEST_LINE);
    }

    #[test]
    fn a_field_keeps_its_room_when_its_text_is_replaced() {
        let mut field = TextField::with_room_for(3);
        for _ in 0..2 {
            field.set("shop");
            assert_eq!(field.text(), "sho");
        }
    }
}
