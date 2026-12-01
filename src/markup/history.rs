// SPDX-License-Identifier: GPL-3.0-or-later
//! One history for the marks in an edit session. Crop and other image
//! operations still have their own reset.

use std::collections::BTreeSet;

#[derive(Debug)]
enum Action<T> {
    Add(T),
    Erase(Vec<(usize, T)>),
}

#[derive(Debug)]
pub struct History<T> {
    marks: Vec<T>,
    done: Vec<Action<T>>,
    undone: Vec<Action<T>>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            marks: Vec::new(),
            done: Vec::new(),
            undone: Vec::new(),
        }
    }
}

impl<T: Clone> History<T> {
    pub fn push(&mut self, mark: T) {
        self.marks.push(mark.clone());
        self.done.push(Action::Add(mark));
        self.undone.clear();
    }

    pub fn erase(&mut self, indices: &BTreeSet<usize>) -> bool {
        if indices.is_empty() {
            return false;
        }

        let mut removed: Vec<_> = indices
            .iter()
            .rev()
            .map(|&index| (index, self.marks.remove(index)))
            .collect();
        removed.reverse();
        self.done.push(Action::Erase(removed));
        self.undone.clear();
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(action) = self.done.pop() else {
            return false;
        };
        match &action {
            Action::Add(_) => {
                self.marks.pop();
            }
            Action::Erase(removed) => {
                for (index, mark) in removed {
                    self.marks.insert(*index, mark.clone());
                }
            }
        }
        self.undone.push(action);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(action) = self.undone.pop() else {
            return false;
        };
        match &action {
            Action::Add(mark) => self.marks.push(mark.clone()),
            Action::Erase(removed) => {
                for (index, _) in removed.iter().rev() {
                    self.marks.remove(*index);
                }
            }
        }
        self.done.push(action);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub fn items(&self) -> &[T] {
        &self.marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_walk_the_stack() {
        let mut history = History::default();
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        history.push("one");
        history.push("two");
        assert!(history.undo());
        assert!(history.undo());
        assert!(!history.undo());
        assert!(history.is_empty());
        assert!(history.redo());
        assert!(history.redo());
        assert!(!history.redo());
        assert_eq!(history.items(), &["one", "two"]);
    }

    #[test]
    fn one_erase_removes_multiple_marks_and_undo_restores_order() {
        let mut history = History::default();
        for mark in [1, 2, 3, 4] {
            history.push(mark);
        }
        assert!(history.erase(&BTreeSet::from([0, 2, 3])));
        assert_eq!(history.items(), &[2]);
        assert!(history.undo());
        assert_eq!(history.items(), &[1, 2, 3, 4]);
        assert!(history.redo());
        assert_eq!(history.items(), &[2]);
        assert!(history.erase(&BTreeSet::from([0])));
        assert!(history.is_empty());
        assert!(history.can_undo());
        assert!(history.undo());
        assert_eq!(history.items(), &[2]);
        assert!(!history.erase(&BTreeSet::new()));
        assert!(history.can_redo());
        history.push(5);
        assert!(!history.can_redo());
        assert_eq!(history.items(), &[2, 5]);
    }
}
