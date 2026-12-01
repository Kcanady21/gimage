// SPDX-License-Identifier: GPL-3.0-or-later
//! A small undo/redo stack.
//!
//! One history belongs to the whole edit session. In M3a it holds pen
//! strokes; crop, rotate and flip keep their own upstream handling and are
//! not recorded here. The rule is written down in `docs/notes/M3a.md`.

#[derive(Debug, Clone)]
pub struct History<T> {
    done: Vec<T>,
    undone: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            done: Vec::new(),
            undone: Vec::new(),
        }
    }
}

impl<T> History<T> {
    pub fn push(&mut self, item: T) {
        self.done.push(item);
        self.undone.clear();
    }

    pub fn undo(&mut self) -> Option<&T> {
        let item = self.done.pop()?;
        self.undone.push(item);
        self.undone.last()
    }

    pub fn redo(&mut self) -> Option<&T> {
        let item = self.undone.pop()?;
        self.done.push(item);
        self.done.last()
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.done.is_empty()
    }

    pub fn len(&self) -> usize {
        self.done.len()
    }

    pub fn items(&self) -> &[T] {
        &self.done
    }
}

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn undo_and_redo_walk_the_stack() {
        let mut history = History::default();
        assert!(!history.can_undo());
        assert!(!history.can_redo());

        history.push("one");
        history.push("two");
        history.push("three");
        assert_eq!(history.len(), 3);

        assert_eq!(history.undo(), Some(&"three"));
        assert_eq!(history.undo(), Some(&"two"));
        assert_eq!(history.len(), 1);
        assert!(history.can_redo());
        assert_eq!(history.undo(), Some(&"one"));
        assert_eq!(history.undo(), None);
        assert!(history.is_empty());

        assert_eq!(history.redo(), Some(&"one"));
        assert_eq!(history.redo(), Some(&"two"));
        assert_eq!(history.redo(), Some(&"three"));
        assert_eq!(history.redo(), None);
        assert_eq!(history.items(), &["one", "two", "three"]);
    }

    #[test]
    fn a_new_action_drops_the_redo_stack() {
        let mut history = History::default();
        history.push(1);
        history.push(2);
        history.undo();
        assert!(history.can_redo());

        history.push(3);
        assert!(!history.can_redo());
        assert_eq!(history.items(), &[1, 3]);
    }
}
