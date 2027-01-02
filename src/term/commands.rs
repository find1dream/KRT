//! Where prompts and the output of commands are, as far as the shell tells (OSC 133).

use std::collections::VecDeque;
use std::ops::Range;

use super::Place;

/// Older ones are forgotten.
const MAX_COMMANDS: usize = 10_000;

#[derive(Debug, Clone, Copy)]
struct Command {
    prompt: Place,
    /// Where its output begins, once it runs.
    output: Option<Place>,
    /// The first place behind its output.
    end: Option<Place>,
}

impl Command {
    fn places(&mut self) -> impl Iterator<Item = &mut Place> {
        [
            Some(&mut self.prompt),
            self.output.as_mut(),
            self.end.as_mut(),
        ]
        .into_iter()
        .flatten()
    }
}

/// The commands on the primary screen and in its history, in the order of their lines.
#[derive(Debug, Default)]
pub(super) struct Commands {
    list: VecDeque<Command>,
}

impl Commands {
    /// A prompt begins. Shells draw it again at the same place, or further up after the screen
    /// was cleared: nothing that was there before is left then.
    pub fn prompt(&mut self, at: Place) {
        while self
            .list
            .back()
            .is_some_and(|last| last.prompt.line >= at.line)
        {
            self.list.pop_back();
        }
        if let Some(last) = self.list.back_mut()
            && last.output.is_some()
        {
            last.end = Some(last.end.map_or(at, |end| end.min(at)));
        }
        if self.list.len() == MAX_COMMANDS {
            self.list.pop_front();
        }
        self.list.push_back(Command {
            prompt: at,
            output: None,
            end: None,
        });
    }

    /// The output of a command begins.
    pub fn output(&mut self, at: Place) {
        if let Some(last) = self.list.back_mut() {
            last.output = Some(at);
            last.end = None;
        }
    }

    /// A command ended. Some shells tell it twice, and only the first time before they write
    /// something themselves.
    pub fn end(&mut self, at: Place) {
        if let Some(last) = self.list.back_mut()
            && last.output.is_some()
            && last.end.is_none()
        {
            last.end = Some(at);
        }
    }

    /// The line of the last prompt before a line.
    pub fn before(&self, line: u64) -> Option<u64> {
        let index = self
            .list
            .partition_point(|command| command.prompt.line < line);
        Some(self.list.get(index.checked_sub(1)?)?.prompt.line)
    }

    /// The line of the first prompt after a line.
    pub fn after(&self, line: u64) -> Option<u64> {
        let index = self
            .list
            .partition_point(|command| command.prompt.line <= line);
        Some(self.list.get(index)?.prompt.line)
    }

    /// Where the output of the last command that ended begins, and the first place behind it.
    pub fn last_output(&self) -> Option<(Place, Place)> {
        let ended = |command: &Command| Some((command.output?, command.end?));
        let (from, to) = self.list.iter().rev().find_map(ended)?;
        (from < to).then_some((from, to))
    }

    /// Lines before `first` are gone.
    pub fn forget_before(&mut self, first: u64) {
        while self
            .list
            .front()
            .is_some_and(|command| command.prompt.line < first)
        {
            self.list.pop_front();
        }
    }

    /// Lines from `end` on got a number that is larger by `count`.
    pub fn renumber(&mut self, end: u64, count: u64) {
        for command in self.list.iter_mut().rev() {
            let is_last = command.prompt.line < end;
            for place in command.places().filter(|place| place.line >= end) {
                place.line += count;
            }
            if is_last {
                // Those before it are further up.
                break;
            }
        }
    }

    /// The text in `lines` moved by so many lines, and what left them is gone.
    pub fn shift(&mut self, lines: Range<u64>, by: i64) {
        let inside = |place: &Place| lines.contains(&place.line);
        self.retain_from(lines.start, |command| {
            let kept = !inside(&command.prompt)
                || (command.prompt.line.checked_add_signed(by))
                    .is_some_and(|line| lines.contains(&line));
            for place in command.places().filter(|place| inside(place)) {
                let line = place.line.saturating_add_signed(by);
                place.line = line.clamp(lines.start, lines.end);
            }
            kept
        });
    }

    /// The text in `lines` was erased.
    pub fn erase(&mut self, lines: Range<u64>) {
        self.retain_from(lines.start, |command| !lines.contains(&command.prompt.line));
    }

    /// Looks at the commands that reach a line or are below it.
    fn retain_from(&mut self, line: u64, mut keep: impl FnMut(&mut Command) -> bool) {
        let first = self
            .list
            .partition_point(|command| command.prompt.line < line);
        let first = first.saturating_sub(1);
        // Only as many as there are lines on the screen.
        let mut last = self.list.split_off(first);
        last.retain_mut(|command| keep(command));
        self.list.append(&mut last);
    }

    /// All places, for finding them again after the text was wrapped differently.
    pub fn anchors(&mut self) -> Vec<(u64, usize)> {
        let places = self.list.iter_mut().flat_map(Command::places);
        places.map(|place| (place.line, place.col)).collect()
    }

    /// Takes the places back, in the order of [`Commands::anchors`].
    pub fn follow(&mut self, anchors: &[(u64, usize)]) {
        let places = self.list.iter_mut().flat_map(Command::places);
        for (place, (line, col)) in places.zip(anchors) {
            *place = Place {
                line: *line,
                col: *col,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: u64, col: usize) -> Place {
        Place { line, col }
    }

    fn two() -> Commands {
        let mut commands = Commands::default();
        commands.prompt(at(0, 0));
        commands.output(at(1, 0));
        commands.end(at(5, 0));
        commands.prompt(at(5, 0));
        commands.output(at(7, 0));
        commands.end(at(9, 3));
        commands.prompt(at(10, 0));
        commands
    }

    #[test]
    fn prompts_are_found_in_both_directions() {
        let commands = two();
        assert_eq!(commands.before(10), Some(5));
        assert_eq!(commands.before(5), Some(0));
        assert_eq!(commands.before(0), None);
        assert_eq!(commands.after(0), Some(5));
        assert_eq!(commands.after(6), Some(10));
        assert_eq!(commands.after(10), None);
    }

    #[test]
    fn the_last_output_is_that_of_the_last_command_that_ended() {
        let mut commands = two();
        assert_eq!(commands.last_output(), Some((at(7, 0), at(9, 3))));
        commands.output(at(11, 0));
        assert_eq!(
            commands.last_output(),
            Some((at(7, 0), at(9, 3))),
            "still running"
        );
        // Some shells do not say that a command ended.
        commands.prompt(at(20, 0));
        assert_eq!(commands.last_output(), Some((at(11, 0), at(20, 0))));
    }

    #[test]
    fn a_prompt_that_is_drawn_again_replaces_what_was_there() {
        let mut commands = two();
        commands.prompt(at(10, 0));
        assert_eq!(commands.before(u64::MAX), Some(10));
        assert_eq!(commands.before(10), Some(5));
        // The screen was cleared.
        commands.prompt(at(5, 0));
        assert_eq!(commands.before(u64::MAX), Some(5));
        assert_eq!(commands.last_output(), Some((at(1, 0), at(5, 0))));
    }

    #[test]
    fn marks_in_the_wrong_order_are_harmless() {
        let mut commands = Commands::default();
        commands.end(at(3, 0));
        commands.output(at(4, 0));
        assert_eq!(commands.last_output(), None);
        commands.prompt(at(5, 0));
        commands.end(at(6, 0));
        assert_eq!(commands.last_output(), None);
        commands.output(at(8, 0));
        // `clear` moved the cursor up.
        commands.end(at(2, 0));
        assert_eq!(commands.last_output(), None);
    }

    #[test]
    fn marks_go_with_their_lines() {
        let mut commands = two();
        commands.forget_before(6);
        assert_eq!(commands.before(u64::MAX), Some(10));
        assert_eq!(commands.before(10), None);
        commands.renumber(8, 2);
        assert_eq!(commands.before(u64::MAX), Some(12));
    }

    #[test]
    fn anchors_go_out_and_come_back() {
        let mut commands = two();
        let anchors = commands.anchors();
        commands.follow(&anchors);
        assert_eq!(commands.anchors(), two().anchors());
        let moved: Vec<_> = anchors.iter().map(|(line, col)| (line * 2, *col)).collect();
        commands.follow(&moved);
        assert_eq!(commands.before(u64::MAX), Some(20));
        assert_eq!(commands.last_output(), Some((at(14, 0), at(18, 3))));
    }

    #[test]
    fn the_number_of_marks_is_limited() {
        let mut commands = Commands::default();
        for line in 0..3 * MAX_COMMANDS as u64 {
            commands.prompt(at(line, 0));
        }
        assert_eq!(commands.list.len(), MAX_COMMANDS);
        assert_eq!(commands.before(u64::MAX), Some(3 * MAX_COMMANDS as u64 - 1));
    }
}
