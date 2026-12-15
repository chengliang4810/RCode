use std::collections::VecDeque;
pub mod delegation;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    #[default]
    Steer,
    FollowUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checkpoint {
    BeforeInference,
    LoopFinished,
}

pub struct Inbox<T> {
    pending: VecDeque<(Delivery, T)>,
    pub default_delivery: Delivery,
}

impl<T> Inbox<T> {
    pub fn new(default_delivery: Delivery) -> Self {
        Self {
            pending: VecDeque::new(),
            default_delivery,
        }
    }

    pub fn enqueue(&mut self, message: T, delivery: Option<Delivery>) {
        self.pending
            .push_back((delivery.unwrap_or(self.default_delivery), message));
    }

    pub fn pending(&self) -> impl Iterator<Item = &(Delivery, T)> {
        self.pending.iter()
    }

    pub fn move_follow_up(
        &mut self,
        expected: &[String],
        active: &str,
        over: &str,
        id: impl Fn(&T) -> &str,
    ) -> bool {
        let slots: Vec<_> = self
            .pending
            .iter()
            .enumerate()
            .filter_map(|(index, (mode, item))| {
                (*mode == Delivery::FollowUp).then_some((index, id(item)))
            })
            .collect();
        if active == over
            || !slots
                .iter()
                .map(|(_, key)| *key)
                .eq(expected.iter().map(String::as_str))
        {
            return false;
        }
        let position = |key: &str| slots.iter().position(|(_, value)| *value == key);
        let (Some(from), Some(to)) = (position(active), position(over)) else {
            return false;
        };
        let indices: Vec<_> = slots[from.min(to)..=from.max(to)]
            .iter()
            .map(|(index, _)| *index)
            .collect();
        if from < to {
            for pair in indices.windows(2) {
                self.pending.swap(pair[0], pair[1]);
            }
        } else {
            for pair in indices.windows(2).rev() {
                self.pending.swap(pair[0], pair[1]);
            }
        }
        true
    }

    pub fn steer(&mut self, matches: impl Fn(&T) -> bool) -> Option<&T> {
        let (delivery, item) = self.pending.iter_mut().find(|(_, item)| matches(item))?;
        *delivery = Delivery::Steer;
        Some(item)
    }

    pub fn withdraw(&mut self, matches: impl Fn(&T) -> bool) -> Option<T> {
        let index = self
            .pending
            .iter()
            .position(|(_, message)| matches(message))?;
        self.pending.remove(index).map(|(_, message)| message)
    }

    pub fn take_next(&mut self, checkpoint: Checkpoint) -> Option<T> {
        let index = self.next_index(checkpoint)?;
        self.pending.remove(index).map(|(_, message)| message)
    }

    pub fn try_take_next<R, E>(
        &mut self,
        checkpoint: Checkpoint,
        commit: impl FnOnce(Delivery, &T) -> Result<R, E>,
    ) -> Result<Option<(Delivery, T, R)>, E> {
        let Some(index) = self.next_index(checkpoint) else {
            return Ok(None);
        };
        let (delivery, item) = &self.pending[index];
        let result = commit(*delivery, item)?;
        Ok(self
            .pending
            .remove(index)
            .map(|(delivery, message)| (delivery, message, result)))
    }

    fn next_index(&self, checkpoint: Checkpoint) -> Option<usize> {
        self.pending
            .iter()
            .position(|(mode, _)| *mode == Delivery::Steer)
            .or_else(|| {
                (checkpoint == Checkpoint::LoopFinished && !self.pending.is_empty()).then_some(0)
            })
    }

    pub fn recover_drafts(&mut self) -> Vec<T> {
        self.pending.drain(..).map(|(_, message)| message).collect()
    }
}
