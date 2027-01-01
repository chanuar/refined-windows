use std::time::{Duration, Instant};

use crate::claude::{Neighbor, Question, Request, RequestId, SessionId};

/// A click meant for the card from before must not answer the one that took its place.
const DEAF: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: RequestId,
    pub session: SessionId,
    pub request: Request,
    chosen: Vec<Vec<usize>>,
    question: usize,
}

impl Waiting {
    /// The question on the card, with its number and what is chosen in it.
    pub fn question(&self) -> Option<(usize, &Question, &[usize])> {
        let Request::Questions(questions) = &self.request else {
            return None;
        };
        let question = questions.get(self.question)?;
        Some((self.question, question, self.chosen.get(self.question)?))
    }

    fn choose(&mut self, choice: usize) -> Progress {
        let Some((number, question, _)) = self.question() else {
            return Progress::Goes;
        };
        if choice >= question.choices.len() {
            return Progress::Goes;
        }
        let takes_several = question.takes_several;
        let chosen = &mut self.chosen[number];
        if !takes_several {
            *chosen = vec![choice];
            return self.go_on();
        }
        match chosen.iter().position(|known| *known == choice) {
            Some(place) => {
                chosen.remove(place);
            }
            None => chosen.push(choice),
        }
        chosen.sort_unstable();
        Progress::Goes
    }

    fn go_on(&mut self) -> Progress {
        let Request::Questions(questions) = &self.request else {
            return Progress::Goes;
        };
        if self.chosen.get(self.question).is_none_or(Vec::is_empty) {
            return Progress::Goes;
        }
        if self.question + 1 < questions.len() {
            self.question += 1;
            return Progress::NextQuestion;
        }
        let labels = questions
            .iter()
            .zip(&self.chosen)
            .map(|(question, chosen)| {
                chosen
                    .iter()
                    .filter_map(|choice| question.choices.get(*choice))
                    .map(|choice| choice.label.clone())
                    .collect()
            })
            .collect();
        Progress::Complete(labels)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Goes,
    NextQuestion,
    Complete(Vec<Vec<String>>),
}

/// What the sessions ask for, in the order it came. One of them is on the card at most.
#[derive(Debug, Default)]
pub struct Requests {
    waiting: Vec<Waiting>,
    on_card: Option<(RequestId, Instant)>,
}

impl Requests {
    pub fn add(&mut self, id: RequestId, session: SessionId, request: Request) {
        let questions = match &request {
            Request::Questions(questions) => questions.len(),
            Request::Permission(_) => 0,
        };
        self.waiting.push(Waiting {
            id,
            session,
            request,
            chosen: vec![Vec::new(); questions],
            question: 0,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub fn has(&self, id: RequestId) -> bool {
        self.position(id).is_some()
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn first_of(&self, session: &SessionId) -> Option<&Waiting> {
        self.waiting
            .iter()
            .find(|waiting| waiting.session == *session)
    }

    pub(crate) fn place_of(&self, session: &SessionId) -> Option<usize> {
        self.waiting
            .iter()
            .position(|waiting| waiting.session == *session)
    }

    /// The one on the card, with its place in the queue.
    pub fn on_card(&self) -> Option<(usize, &Waiting)> {
        let (id, _) = self.on_card?;
        let place = self.position(id)?;
        Some((place, self.waiting.get(place)?))
    }

    pub fn show(&mut self, id: RequestId, now: Instant) {
        if self.position(id).is_some() {
            self.on_card = Some((id, now));
        }
    }

    pub fn show_neighbor(&mut self, neighbor: Neighbor, now: Instant) {
        let Some((place, _)) = self.on_card() else {
            return;
        };
        let count = self.waiting.len();
        let next = match neighbor {
            Neighbor::Previous => (place + count - 1) % count,
            Neighbor::Next => (place + 1) % count,
        };
        self.on_card = self.waiting.get(next).map(|waiting| (waiting.id, now));
    }

    pub const fn hide(&mut self) {
        self.on_card = None;
    }

    /// Whether a click on the card is for this request.
    pub fn listens_to(&self, id: RequestId, now: Instant) -> bool {
        self.on_card
            .is_some_and(|(shown, since)| shown == id && now.duration_since(since) >= DEAF)
    }

    pub fn choose(&mut self, id: RequestId, choice: usize, now: Instant) -> Progress {
        self.progress(id, now, |waiting| waiting.choose(choice))
    }

    pub fn send_choices(&mut self, id: RequestId, now: Instant) -> Progress {
        self.progress(id, now, Waiting::go_on)
    }

    fn progress(
        &mut self,
        id: RequestId,
        now: Instant,
        step: impl FnOnce(&mut Waiting) -> Progress,
    ) -> Progress {
        let Some(place) = self.position(id).filter(|_| self.listens_to(id, now)) else {
            return Progress::Goes;
        };
        let progress = step(&mut self.waiting[place]);
        if progress == Progress::NextQuestion {
            self.on_card = Some((id, now));
        }
        progress
    }

    /// The next one takes its place on the card.
    pub fn remove(&mut self, id: RequestId, now: Instant) -> Option<Waiting> {
        let place = self.position(id)?;
        let removed = self.waiting.remove(place);
        if self.on_card.is_some_and(|(shown, _)| shown == id) {
            let next = self.waiting.get(place).or_else(|| self.waiting.first());
            self.on_card = next.map(|waiting| (waiting.id, now));
        }
        Some(removed)
    }

    pub fn of(&self, session: &SessionId) -> Vec<RequestId> {
        self.waiting
            .iter()
            .filter(|waiting| waiting.session == *session)
            .map(|waiting| waiting.id)
            .collect()
    }

    fn position(&self, id: RequestId) -> Option<usize> {
        self.waiting.iter().position(|waiting| waiting.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::{Choice, Permission};

    fn command() -> Request {
        Request::Permission(Permission::RunCommand {
            command: "npm test".to_owned(),
            leaves_the_sandbox: false,
        })
    }

    fn question(takes_several: bool) -> Question {
        let choice = |label: &str| Choice {
            label: label.to_owned(),
            description: String::new(),
        };
        Question {
            text: "Which one?".to_owned(),
            choices: vec![choice("One"), choice("Two"), choice("Three")],
            takes_several,
        }
    }

    fn queue_of(count: u64) -> Requests {
        let mut requests = Requests::default();
        for id in 1..=count {
            requests.add(
                RequestId(id),
                SessionId::new(format!("session {id}")),
                command(),
            );
        }
        requests
    }

    fn shown(requests: &Requests) -> Option<(usize, u64)> {
        requests
            .on_card()
            .map(|(place, waiting)| (place, waiting.id.0))
    }

    #[test]
    fn a_new_request_does_not_change_the_card() {
        let now = Instant::now();
        let mut requests = queue_of(1);
        requests.show(RequestId(1), now);
        requests.add(RequestId(2), SessionId::new("other"), command());
        assert_eq!(shown(&requests), Some((0, 1)));
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn the_arrows_go_around() {
        let now = Instant::now();
        let mut requests = queue_of(3);
        requests.show(RequestId(1), now);
        requests.show_neighbor(Neighbor::Previous, now);
        assert_eq!(shown(&requests), Some((2, 3)));
        requests.show_neighbor(Neighbor::Next, now);
        assert_eq!(shown(&requests), Some((0, 1)));
    }

    #[test]
    fn the_next_one_takes_the_place_and_ignores_clicks_for_a_moment() {
        let now = Instant::now();
        let mut requests = queue_of(3);
        requests.show(RequestId(2), now);
        let later = now + DEAF;
        assert!(requests.listens_to(RequestId(2), later));
        requests.remove(RequestId(2), later);
        assert_eq!(shown(&requests), Some((1, 3)));
        assert!(!requests.listens_to(RequestId(3), later));
        assert!(requests.listens_to(RequestId(3), later + DEAF));
        requests.remove(RequestId(3), later);
        assert_eq!(shown(&requests), Some((0, 1)));
        requests.remove(RequestId(1), later);
        assert_eq!(shown(&requests), None);
    }

    #[test]
    fn an_answer_given_in_claude_leaves_another_card_alone() {
        let now = Instant::now();
        let mut requests = queue_of(3);
        requests.show(RequestId(3), now);
        requests.remove(RequestId(1), now + DEAF);
        assert_eq!(shown(&requests), Some((1, 3)));
        assert!(requests.listens_to(RequestId(3), now + DEAF));
    }

    #[test]
    fn a_hidden_card_stays_hidden() {
        let now = Instant::now();
        let mut requests = queue_of(2);
        requests.show(RequestId(1), now);
        requests.hide();
        requests.remove(RequestId(1), now);
        assert_eq!(shown(&requests), None);
        assert!(!requests.listens_to(RequestId(2), now + DEAF));
    }

    #[test]
    fn the_last_question_completes_the_answer() {
        let now = Instant::now();
        let (id, mut requests) = (RequestId(1), Requests::default());
        requests.add(
            id,
            SessionId::new("a"),
            Request::Questions(vec![question(false), question(true)]),
        );
        requests.show(id, now);
        assert_eq!(requests.choose(id, 1, now), Progress::Goes);
        let mut now = now + DEAF;
        assert_eq!(requests.choose(id, 1, now), Progress::NextQuestion);
        assert_eq!(requests.choose(id, 0, now), Progress::Goes);
        now += DEAF;
        assert_eq!(requests.send_choices(id, now), Progress::Goes);
        for choice in [2, 1, 0, 1, 9] {
            assert_eq!(requests.choose(id, choice, now), Progress::Goes);
        }
        let (_, waiting) = requests.on_card().expect("shown");
        assert_eq!(
            waiting
                .question()
                .map(|(number, _, chosen)| (number, chosen.to_vec())),
            Some((1, vec![0, 2]))
        );
        assert_eq!(
            requests.send_choices(id, now),
            Progress::Complete(vec![
                vec!["Two".to_owned()],
                vec!["One".to_owned(), "Three".to_owned()]
            ])
        );
    }

    #[test]
    fn one_session_can_wait_for_several_answers() {
        let mut requests = Requests::default();
        let session = SessionId::new("a");
        for id in [1, 2] {
            requests.add(RequestId(id), session.clone(), command());
        }
        assert_eq!(requests.of(&session), [RequestId(1), RequestId(2)]);
        assert_eq!(
            requests.first_of(&session).map(|waiting| waiting.id),
            Some(RequestId(1))
        );
    }
}
