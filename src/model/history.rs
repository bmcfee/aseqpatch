use crate::model::Connection;

const DEFAULT_MAX_DEPTH: usize = 100;

/// An undoable mutation representing a set of connections added and/or removed together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchAction {
    pub label: String,
    pub added: Vec<Connection>,
    pub removed: Vec<Connection>,
}

impl PatchAction {
    #[must_use]
    pub fn connect(label: impl Into<String>, conn: Connection) -> Self {
        Self {
            label: label.into(),
            added: vec![conn],
            removed: Vec::new(),
        }
    }

    #[must_use]
    pub fn disconnect(label: impl Into<String>, conn: Connection) -> Self {
        Self {
            label: label.into(),
            added: Vec::new(),
            removed: vec![conn],
        }
    }

    #[must_use]
    pub fn batch(
        label: impl Into<String>,
        added: Vec<Connection>,
        removed: Vec<Connection>,
    ) -> Self {
        Self {
            label: label.into(),
            added,
            removed,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

/// Concrete backend operations required to apply an undo or redo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoDelta {
    pub label: String,
    pub to_connect: Vec<Connection>,
    pub to_disconnect: Vec<Connection>,
}

/// Bounded undo/redo stack for MIDI patchbay actions.
#[derive(Debug, Clone)]
pub struct UndoStack {
    undo_stack: Vec<PatchAction>,
    redo_stack: Vec<PatchAction>,
    max_depth: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_DEPTH)
    }
}

impl UndoStack {
    #[must_use]
    pub const fn new(max_depth: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_depth,
        }
    }

    /// Pushes a completed action and clears any pending redo history.
    ///
    /// Empty (no-op) actions are ignored.
    pub fn push(&mut self, action: PatchAction) {
        if action.is_empty() || self.max_depth == 0 {
            return;
        }
        self.redo_stack.clear();
        if self.undo_stack.len() >= self.max_depth {
            let overflow = self.undo_stack.len() + 1 - self.max_depth;
            self.undo_stack.drain(0..overflow);
        }
        self.undo_stack.push(action);
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    #[must_use]
    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|a| a.label.as_str())
    }

    #[must_use]
    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|a| a.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Pops the latest action for undo, returning the inverse backend delta.
    pub fn undo(&mut self) -> Option<UndoDelta> {
        let action = self.undo_stack.pop()?;
        let delta = UndoDelta {
            label: action.label.clone(),
            to_connect: action.removed.clone(),
            to_disconnect: action.added.clone(),
        };
        self.redo_stack.push(action);
        Some(delta)
    }

    /// Pops the latest undone action for redo, returning the forward backend delta.
    pub fn redo(&mut self) -> Option<UndoDelta> {
        let action = self.redo_stack.pop()?;
        let delta = UndoDelta {
            label: action.label.clone(),
            to_connect: action.added.clone(),
            to_disconnect: action.removed.clone(),
        };
        self.undo_stack.push(action);
        Some(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PortAddr;

    fn conn(sc: i32, sp: i32, dc: i32, dp: i32) -> Connection {
        Connection::new(PortAddr::new(sc, sp), PortAddr::new(dc, dp))
    }

    #[test]
    fn undo_and_redo_round_trip() {
        let mut stack = UndoStack::default();
        let c1 = conn(20, 0, 28, 0);
        let c2 = conn(20, 0, 32, 0);

        stack.push(PatchAction::connect("Connect KeyStep -> reface", c1));
        stack.push(PatchAction::connect("Connect KeyStep -> Prophet", c2));
        assert!(stack.can_undo());
        assert!(!stack.can_redo());

        let d1 = stack.undo().expect("undo c2");
        assert_eq!(d1.to_disconnect, vec![c2]);
        assert!(d1.to_connect.is_empty());
        assert!(stack.can_redo());

        let d2 = stack.undo().expect("undo c1");
        assert_eq!(d2.to_disconnect, vec![c1]);
        assert!(!stack.can_undo());

        let r1 = stack.redo().expect("redo c1");
        assert_eq!(r1.to_connect, vec![c1]);
        assert!(r1.to_disconnect.is_empty());
    }

    #[test]
    fn new_action_clears_redo_stack() {
        let mut stack = UndoStack::default();
        let c1 = conn(20, 0, 28, 0);
        let c2 = conn(20, 0, 32, 0);

        stack.push(PatchAction::connect("Connect 1", c1));
        assert!(stack.undo().is_some());
        assert!(stack.can_redo());

        stack.push(PatchAction::connect("Connect 2", c2));
        assert!(!stack.can_redo());
        assert_eq!(stack.undo_label(), Some("Connect 2"));
    }

    #[test]
    fn disconnect_all_records_single_batch_undo() {
        let mut stack = UndoStack::default();
        let all = vec![conn(20, 0, 28, 0), conn(20, 0, 32, 0), conn(128, 0, 28, 0)];
        stack.push(PatchAction::batch(
            "Disconnect All",
            Vec::new(),
            all.clone(),
        ));

        let undone = stack.undo().expect("undo disconnect all");
        assert_eq!(undone.to_connect, all);
        assert!(undone.to_disconnect.is_empty());
        assert!(!stack.can_undo());

        let redone = stack.redo().expect("redo disconnect all");
        assert_eq!(redone.to_disconnect, all);
        assert!(redone.to_connect.is_empty());
    }

    #[test]
    fn empty_actions_ignored_and_depth_bounded() {
        let mut stack = UndoStack::new(2);
        stack.push(PatchAction::batch("noop", Vec::new(), Vec::new()));
        assert!(!stack.can_undo());

        stack.push(PatchAction::connect("A", conn(1, 0, 2, 0)));
        stack.push(PatchAction::connect("B", conn(1, 0, 3, 0)));
        stack.push(PatchAction::connect("C", conn(1, 0, 4, 0)));

        assert_eq!(stack.undo().map(|d| d.label), Some("C".to_string()));
        assert_eq!(stack.undo().map(|d| d.label), Some("B".to_string()));
        assert!(stack.undo().is_none());
    }
}
