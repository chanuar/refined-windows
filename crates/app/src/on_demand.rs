type Start<T> = Box<dyn Fn() -> Option<T>>;

/// A service that only runs while something on the screen needs it.
pub(crate) struct OnDemand<T> {
    start: Option<Start<T>>,
    pub(crate) running: Option<T>,
}

impl<T> Default for OnDemand<T> {
    fn default() -> Self {
        Self {
            start: None,
            running: None,
        }
    }
}

impl<T> OnDemand<T> {
    pub(crate) fn started_by(start: impl Fn() -> Option<T> + 'static) -> Self {
        Self {
            start: Some(Box::new(start)),
            running: None,
        }
    }

    pub(crate) fn run_while(&mut self, needed: bool) {
        if !needed {
            self.running = None;
        } else if self.running.is_none() {
            self.running = self.start.as_ref().and_then(|start| start());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn it_starts_once_and_again_after_it_was_not_needed() {
        let starts = Rc::new(Cell::new(0));
        let counted = Rc::clone(&starts);
        let mut service = OnDemand::started_by(move || {
            counted.set(counted.get() + 1);
            Some(counted.get())
        });
        for (needed, running) in [
            (false, None),
            (true, Some(1)),
            (true, Some(1)),
            (false, None),
            (true, Some(2)),
        ] {
            service.run_while(needed);
            assert_eq!(service.running, running);
        }
    }

    #[test]
    fn one_that_could_not_start_is_tried_again() {
        let ready = Rc::new(Cell::new(false));
        let is_ready = Rc::clone(&ready);
        let mut service = OnDemand::started_by(move || is_ready.get().then_some(()));
        service.run_while(true);
        assert_eq!(service.running, None);
        ready.set(true);
        service.run_while(true);
        assert_eq!(service.running, Some(()));
    }
}
