//! Which columns are on and how wide they are. Widths are kept as weights, so they scale with the window.

use serde::{Deserialize, Serialize};

/// The narrowest a column gets at the default zoom; `Look::min_column` has it for the others.
pub const MIN_WIDTH: f32 = 140.0;
/// Width of the handle between two columns.
pub const SPLITTER: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Fights,
    Lists,
    Person,
    /// Only in the window when there is a translation server: see `Columns::has_chat`.
    Chat,
}

impl Col {
    /// Left to right.
    pub const ALL: [Col; 4] = [Col::Fights, Col::Lists, Col::Person, Col::Chat];

    /// Used in element keys.
    pub fn id(self) -> &'static str {
        match self {
            Col::Fights => "fights",
            Col::Lists => "lists",
            Col::Person => "person",
            Col::Chat => "chat",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Col::Fights => "場次",
            Col::Lists => "名單",
            Col::Person => "個人",
            Col::Chat => "聊天",
        }
    }

    fn default_weight(self) -> f32 {
        match self {
            Col::Fights => 18.0,
            Col::Lists => 24.0,
            Col::Person => 32.0,
            Col::Chat => 26.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    #[serde(default = "on")]
    pub on: bool,
    /// Missing reads as 0, which `repair` turns into the default.
    #[serde(default)]
    pub weight: f32,
}

fn on() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Columns {
    pub fights: Column,
    pub lists: Column,
    pub person: Column,
    pub chat: Column,
    /// Set on each start, not kept. Without it the chat column is off and cannot be turned on;
    /// its saved values stay.
    #[serde(skip)]
    pub has_chat: bool,
}

impl Default for Columns {
    fn default() -> Self {
        let column = |col: Col| Column { on: true, weight: col.default_weight() };
        Self {
            fights: column(Col::Fights),
            lists: column(Col::Lists),
            person: column(Col::Person),
            chat: column(Col::Chat),
            has_chat: false,
        }
    }
}

impl Columns {
    fn get(&self, col: Col) -> &Column {
        match col {
            Col::Fights => &self.fights,
            Col::Lists => &self.lists,
            Col::Person => &self.person,
            Col::Chat => &self.chat,
        }
    }

    fn get_mut(&mut self, col: Col) -> &mut Column {
        match col {
            Col::Fights => &mut self.fights,
            Col::Lists => &mut self.lists,
            Col::Person => &mut self.person,
            Col::Chat => &mut self.chat,
        }
    }

    /// The columns this window can show, left to right.
    pub fn available(&self) -> impl Iterator<Item = Col> {
        let has_chat = self.has_chat;
        Col::ALL.into_iter().filter(move |&col| col != Col::Chat || has_chat)
    }

    pub fn is_on(&self, col: Col) -> bool {
        self.get(col).on
    }

    /// The columns that are on, left to right.
    pub fn shown(&self) -> Vec<Col> {
        self.available().filter(|&col| self.is_on(col)).collect()
    }

    /// Makes values read from a file usable.
    pub fn repair(&mut self) {
        for col in Col::ALL {
            let column = self.get_mut(col);
            if !column.weight.is_finite() || column.weight <= 0.0 {
                column.weight = col.default_weight();
            }
        }
        if self.shown().is_empty() {
            self.lists.on = true;
        }
    }

    /// The last column that is on stays on.
    pub fn toggle(&mut self, col: Col) {
        if self.shown() != [col] {
            let column = self.get_mut(col);
            column.on = !column.on;
        }
    }

    pub fn restore_weights(&mut self) {
        for col in Col::ALL {
            self.get_mut(col).weight = col.default_weight();
        }
    }

    /// Widths of the columns that are on in a window this wide, splitters taken off. Each gets at
    /// least `min`, unless the window has no room for that; then they share it evenly.
    pub fn widths(&self, window: f32, min: f32) -> Vec<(Col, f32)> {
        let shown = self.shown();
        let room = (window - SPLITTER * (shown.len() - 1) as f32).max(0.0);
        if room <= min * shown.len() as f32 {
            let each = room / shown.len() as f32;
            return shown.into_iter().map(|col| (col, each)).collect();
        }
        // Columns whose share is under the minimum get the minimum; the others split what is left.
        // That can push another one under, so repeat.
        let mut fixed: Vec<Col> = Vec::new();
        loop {
            let left = room - min * fixed.len() as f32;
            let weights: f32 = shown.iter().filter(|col| !fixed.contains(col)).map(|&col| self.get(col).weight).sum();
            let share = |col: Col| left * self.get(col).weight / weights;
            let small: Vec<Col> =
                shown.iter().copied().filter(|col| !fixed.contains(col) && share(*col) < min).collect();
            if small.is_empty() {
                let width = |col: Col| if fixed.contains(&col) { min } else { share(col) };
                return shown.iter().map(|&col| (col, width(col))).collect();
            }
            fixed.extend(small);
        }
    }

    /// Puts the edge between `left` and `right` so that `left` is `width` wide. Only these two change.
    pub fn resize(&mut self, left: Col, right: Col, width: f32, window: f32, min: f32) {
        let mut widths = self.widths(window, min);
        let at = |col: Col, widths: &[(Col, f32)]| widths.iter().position(|(c, _)| *c == col);
        let (Some(l), Some(r)) = (at(left, &widths), at(right, &widths)) else { return };
        let pair = widths[l].1 + widths[r].1;
        if pair < min * 2.0 {
            return;
        }
        widths[l].1 = width.clamp(min, pair - min);
        widths[r].1 = pair - widths[l].1;
        // Back to weights with the same sum, so a hidden column keeps its share.
        let weights: f32 = widths.iter().map(|&(col, _)| self.get(col).weight).sum();
        let room: f32 = widths.iter().map(|(_, width)| width).sum();
        for (col, width) in widths {
            self.get_mut(col).weight = width / room * weights;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(columns: &Columns, window: f32) -> Vec<f32> {
        columns.widths(window, MIN_WIDTH).into_iter().map(|(_, width)| width.round()).collect()
    }

    #[test]
    fn widths_follow_the_weights_and_fill_the_window() {
        let columns = Columns::default();
        assert_eq!(px(&columns, 740.0 + 2.0 * SPLITTER), [180.0, 240.0, 320.0]);
    }

    #[test]
    fn a_narrow_window_keeps_the_minimum_then_shares_evenly() {
        let columns = Columns::default();
        assert_eq!(px(&columns, 500.0 + 2.0 * SPLITTER), [140.0, 154.0, 206.0]);
        // Fixing the first pushes the second under too.
        assert_eq!(px(&columns, 430.0 + 2.0 * SPLITTER), [140.0, 140.0, 150.0]);
        assert_eq!(px(&columns, 300.0 + 2.0 * SPLITTER), [100.0, 100.0, 100.0]);
        assert_eq!(px(&columns, 0.0), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn resize_changes_two_columns_and_stops_at_the_minimum() {
        let window = 740.0 + 2.0 * SPLITTER;
        let mut columns = Columns::default();
        columns.resize(Col::Fights, Col::Lists, 200.0, window, MIN_WIDTH);
        assert_eq!(px(&columns, window), [200.0, 220.0, 320.0]);
        columns.resize(Col::Lists, Col::Person, 9000.0, window, MIN_WIDTH);
        assert_eq!(px(&columns, window), [200.0, 400.0, 140.0]);
        columns.resize(Col::Fights, Col::Lists, -9000.0, window, MIN_WIDTH);
        assert_eq!(px(&columns, window), [140.0, 460.0, 140.0]);
    }

    #[test]
    fn resize_beside_a_hidden_column_keeps_its_share() {
        let window = 740.0 + SPLITTER;
        let mut columns = Columns::default();
        columns.toggle(Col::Lists);
        columns.resize(Col::Fights, Col::Person, 370.0, window, MIN_WIDTH);
        assert_eq!(px(&columns, window), [370.0, 370.0]);
        assert_eq!(columns.lists.weight, 24.0);
        assert!((columns.fights.weight + columns.person.weight - 50.0).abs() < 0.01);
    }

    #[test]
    fn chat_is_a_column_only_when_it_is_available() {
        let mut columns = Columns::default();
        assert_eq!(columns.shown(), [Col::Fights, Col::Lists, Col::Person]);
        columns.has_chat = true;
        assert_eq!(px(&columns, 1000.0 + 3.0 * SPLITTER), [180.0, 240.0, 320.0, 260.0]);
        columns.toggle(Col::Chat);
        assert_eq!(columns.shown(), [Col::Fights, Col::Lists, Col::Person]);
    }

    #[test]
    fn the_last_column_does_not_toggle_off() {
        let mut columns = Columns::default();
        columns.toggle(Col::Fights);
        columns.toggle(Col::Person);
        columns.toggle(Col::Lists);
        assert_eq!(columns.shown(), [Col::Lists]);
        columns.toggle(Col::Person);
        assert_eq!(columns.shown(), [Col::Lists, Col::Person]);
    }
}
