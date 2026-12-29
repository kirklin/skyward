//! What is done with whole lines of the editor's text, those the selection
//! or the cursor is on: taken away, copied under themselves, moved past
//! their neighbours, made comments, and moved in and out; and the brackets
//! that go together.

use super::{byte, columns, Editor, Kind, Mark, Pos, Tint};

/// How many lines are looked through for the bracket that goes with one at
/// the cursor each time the page is drawn, and when the cursor goes to it.
const NEAR: usize = 2000;
const FAR: usize = usize::MAX;

/// The bracket that closes `open`.
pub(super) fn closing(open: char) -> char {
    match open {
        '{' => '}',
        '(' => ')',
        '[' => ']',
        other => unreachable!("{other:?} opens nothing"),
    }
}

/// The bracket that goes with `ch`, and whether `ch` opens; none for a
/// character that is no bracket.
fn pair(ch: char) -> Option<(char, bool)> {
    Some(match ch {
        '{' => ('}', true),
        '(' => (')', true),
        '[' => (']', true),
        '}' => ('{', false),
        ')' => ('(', false),
        ']' => ('[', false),
        _ => return None,
    })
}

impl Editor {
    /// The lines the selection or the cursor is on, from the first to the
    /// last. A selection that ends at the very start of a line does not
    /// take that line in.
    fn picked(&self) -> (usize, usize) {
        match self.selection() {
            Some((from, to)) if to.1 == 0 && to.0 > from.0 => (from.0, to.0 - 1),
            Some((from, to)) => (from.0, to.0),
            None => (self.line, self.line),
        }
    }

    /// Put `lines` in place of the lines from `first` to `last`, as many of
    /// them, each character of the cursor and the selection moved along its
    /// line as `along` has it.
    fn rewrite(&mut self, first: usize, last: usize, lines: Vec<String>, along: impl Fn(Pos) -> usize) {
        let mark = self.mark();
        let kept = |pos: Pos| if (first..=last).contains(&pos.0) { (pos.0, along(pos)) } else { pos };
        let after = Mark { cursor: kept(mark.cursor), anchor: mark.anchor.map(kept) };
        let text = lines.join("\n");
        if text != self.slice((first, 0), (last, self.len(last))) {
            self.edit_to((first, 0), (last, self.len(last)), &text, Kind::Other, Some(after));
        }
    }

    /// Take the lines away; the cursor goes to the line that takes their
    /// place, as far along it as it was.
    pub fn delete_lines(&mut self) {
        let ((first, last), at) = (self.picked(), self.at);
        let (from, to) = if last + 1 < self.lines.len() {
            ((first, 0), (last + 1, 0))
        } else if first > 0 {
            ((first - 1, self.len(first - 1)), (last, self.len(last)))
        } else {
            ((0, 0), (last, self.len(last)))
        };
        // What stands there once they are gone.
        let line = if last + 1 < self.lines.len() { first } else { first.saturating_sub(1) };
        let there = if last + 1 < self.lines.len() {
            self.len(last + 1)
        } else if first > 0 {
            self.len(first - 1)
        } else {
            0
        };
        self.edit_to(from, to, "", Kind::Other, Some(Mark { cursor: (line, at.min(there)), anchor: None }));
    }

    /// Put a copy of the lines under them, the cursor and the selection on
    /// the copy.
    pub fn duplicate(&mut self) {
        let (first, last) = self.picked();
        let end = (last, self.len(last));
        let copy = format!("\n{}", self.slice((first, 0), end));
        let (mark, by) = (self.mark(), last - first + 1);
        let down = |pos: Pos| (pos.0 + by, pos.1);
        self.edit_to(end, end, &copy, Kind::Other, Some(Mark { cursor: down(mark.cursor), anchor: mark.anchor.map(down) }));
    }

    /// Move the lines up past the line over them; false on the first line.
    pub fn raise_lines(&mut self) -> bool {
        let (first, last) = self.picked();
        if first == 0 {
            return false;
        }
        let end = (last, self.len(last));
        let text = format!("{}\n{}", self.slice((first, 0), end), self.lines[first - 1]);
        let mark = self.mark();
        let up = |pos: Pos| (pos.0 - 1, pos.1);
        self.edit_to((first - 1, 0), end, &text, Kind::Other, Some(Mark { cursor: up(mark.cursor), anchor: mark.anchor.map(up) }));
        true
    }

    /// Move the lines down past the line under them; false on the last
    /// line.
    pub fn lower_lines(&mut self) -> bool {
        let (first, last) = self.picked();
        if last + 1 == self.lines.len() {
            return false;
        }
        let end = (last + 1, self.len(last + 1));
        let text = format!("{}\n{}", self.lines[last + 1], self.slice((first, 0), (last, self.len(last))));
        let mark = self.mark();
        // A selection that ends at the start of the line under them ends
        // at the end of the last of them.
        let down = |pos: Pos| if pos.0 > last { (last + 1, self.len(last)) } else { (pos.0 + 1, pos.1) };
        let after = Mark { cursor: down(mark.cursor), anchor: mark.anchor.map(down) };
        self.edit_to((first, 0), end, &text, Kind::Other, Some(after));
        true
    }

    /// Move the lines in by a stop; an empty line stays empty, unless it is
    /// the only one.
    pub fn indent_lines(&mut self) {
        let (first, last) = self.picked();
        let step = self.indent.text();
        let n = step.chars().count();
        let moves = |line: &str| first == last || !line.is_empty();
        let lines: Vec<String> = self.lines[first..=last].iter().map(|line| if moves(line) { format!("{step}{line}") } else { line.clone() }).collect();
        let grown: Vec<bool> = self.lines[first..=last].iter().map(|line| moves(line)).collect();
        // A selection from the start of a line goes on taking in all of it.
        let whole = self.selection().is_some();
        self.rewrite(first, last, lines, |pos| if grown[pos.0 - first] && !(whole && pos.1 == 0) { pos.1 + n } else { pos.1 });
    }

    /// Move the lines out by a stop, each as far as it is in.
    pub fn outdent_lines(&mut self) {
        let (first, last) = self.picked();
        let step = self.indent.columns();
        let out = |line: &String| match line.starts_with('\t') {
            true => 1,
            false => line.bytes().take(step).take_while(|&b| b == b' ').count(),
        };
        let gone: Vec<usize> = self.lines[first..=last].iter().map(out).collect();
        let lines = self.lines[first..=last].iter().zip(&gone).map(|(line, &n)| line[n..].to_string()).collect();
        self.rewrite(first, last, lines, |pos| pos.1.saturating_sub(gone[pos.0 - first]));
    }

    /// Make the lines comments, or if every one of them with words on it is
    /// one already, code again.
    pub fn comment_lines(&mut self) {
        let (first, last) = self.picked();
        let (open, close) = self.paint.comment();
        let picked = &self.lines[first..=last];
        let written = |line: &&String| !line.trim().is_empty();
        let is_comment = |line: &String| line.trim_start().starts_with(open) && line.trim_end().ends_with(close);
        let undo = picked.iter().any(|line| written(&line)) && picked.iter().filter(written).all(is_comment);
        // The marks stand in one column, as far in as the line least in.
        let depth = |line: &String| line.chars().take_while(|ch| ch.is_whitespace()).count();
        let column = picked.iter().filter(written).map(depth).min().unwrap_or(0);
        // How each line changed: from which character, and by how many.
        let mut moved = Vec::new();
        let lines = picked
            .iter()
            .map(|line| {
                if line.trim().is_empty() && (undo || first != last) {
                    moved.push((0, 0));
                    return line.clone();
                }
                if undo {
                    let at = depth(line);
                    let body = &line[byte(line, at) + open.len()..];
                    let gap = usize::from(body.starts_with(' '));
                    let body = &body[gap..];
                    let body = body.trim_end().strip_suffix(close).unwrap_or(body);
                    let body = if close.is_empty() { body } else { body.strip_suffix(' ').unwrap_or(body) };
                    moved.push((at, -((open.chars().count() + gap) as isize)));
                    return format!("{}{body}", &line[..byte(line, at)]);
                }
                let at = byte(line, column.min(line.chars().count()));
                moved.push((column, open.chars().count() as isize + 1));
                let end = if close.is_empty() { String::new() } else { format!(" {close}") };
                format!("{}{open} {}{end}", &line[..at], &line[at..])
            })
            .collect();
        let ends: Vec<usize> = picked.iter().map(|line| line.chars().count()).collect();
        self.rewrite(first, last, lines, |pos| {
            let (from, by) = moved[pos.0 - first];
            if pos.1 < from || (pos.1 == from && by < 0) || (pos.1 == 0 && ends[pos.0 - first] > 0) {
                pos.1
            } else {
                pos.1.saturating_add_signed(by).max(from)
            }
        });
        // A line cut shorter than where the cursor stood on it.
        self.at = self.at.min(self.len(self.line));
        if let Some((line, at)) = self.anchor {
            self.anchor = Some((line, at.min(self.len(line))));
        }
    }

    /// Select the lines whole, and what can be done with them offered.
    pub fn pick_lines(&mut self) {
        let (first, last) = self.picked();
        let end = (last, self.len(last));
        self.extending = false;
        self.set_mark(Mark { cursor: end, anchor: Some((first, 0)) });
        self.join = false;
        self.grip = false;
        self.bubble = true;
    }

    /// The bracket at the cursor, after it or else before it, and the one
    /// that goes with it.
    pub fn brackets(&self) -> Option<(Pos, Pos)> {
        self.at_bracket(NEAR)
    }

    fn at_bracket(&self, reach: usize) -> Option<(Pos, Pos)> {
        let text = &self.lines[self.line];
        let here = |at: usize| text[byte(text, at)..].chars().next().filter(|&ch| pair(ch).is_some()).map(|_| (self.line, at));
        let at = here(self.at).or_else(|| here(self.at.checked_sub(1)?))?;
        Some((at, self.partner(at, reach)?))
    }

    /// Whether what stands at byte `at` of a line read as `tints` is of a
    /// comment or a text, where brackets go with none of the code's.
    fn quoted(tints: &[(usize, Tint)], at: usize) -> bool {
        let k = tints.partition_point(|&(end, _)| end <= at);
        tints.get(k).is_some_and(|&(_, tint)| matches!(tint, Tint::Comment | Tint::Text))
    }

    /// The brackets of `line`, each with its character's place, but those in
    /// a comment or a text unless `quoted`.
    fn brackets_of(&self, line: usize, quoted: bool) -> Vec<(usize, char)> {
        let text = &self.lines[line];
        if !text.bytes().any(|b| matches!(b, b'{' | b'}' | b'(' | b')' | b'[' | b']')) {
            return Vec::new();
        }
        let tints = self.tints(line);
        let found = text.char_indices().enumerate().filter(|&(_, (_, ch))| pair(ch).is_some());
        found.filter(|&(_, (b, _))| Self::quoted(&tints, b) == quoted).map(|(n, (_, ch))| (n, ch)).collect()
    }

    /// The bracket that goes with the one at `at`, looked for no more than
    /// `reach` lines away.
    fn partner(&self, at: Pos, reach: usize) -> Option<Pos> {
        let text = &self.lines[at.0];
        let b = byte(text, at.1);
        let ch = text[b..].chars().next()?;
        let (other, opens) = pair(ch)?;
        let quoted = Self::quoted(&self.tints(at.0), b);
        self.across(at, opens, reach, quoted, |found, depth| {
            if found == ch {
                *depth += 1;
            } else if found == other {
                if *depth == 0 {
                    return true;
                }
                *depth -= 1;
            }
            false
        })
    }

    /// The first bracket past `at`, going on from it or back, that `takes`
    /// takes, told each on the way and how deep among them it is. A text
    /// or a comment is looked through no further than its line.
    fn across(&self, at: Pos, on: bool, reach: usize, quoted: bool, takes: impl Fn(char, &mut usize) -> bool) -> Option<Pos> {
        let mut depth = 0;
        let reach = if quoted { 0 } else { reach };
        if on {
            for line in at.0..=at.0.saturating_add(reach).min(self.lines.len() - 1) {
                for (n, ch) in self.brackets_of(line, quoted) {
                    if (line > at.0 || n > at.1) && takes(ch, &mut depth) {
                        return Some((line, n));
                    }
                }
            }
        } else {
            for line in (at.0.saturating_sub(reach)..=at.0).rev() {
                for (n, ch) in self.brackets_of(line, quoted).into_iter().rev() {
                    if (line < at.0 || n < at.1) && takes(ch, &mut depth) {
                        return Some((line, n));
                    }
                }
            }
        }
        None
    }

    /// The brackets nearest around what is selected, or around the cursor.
    fn around(&self) -> Option<(Pos, Pos)> {
        let (from, to) = self.target();
        let mut at = from;
        loop {
            let open = self.across(at, false, FAR, false, |ch, depth| match pair(ch) {
                Some((_, true)) if *depth == 0 => true,
                Some((_, true)) => {
                    *depth -= 1;
                    false
                }
                _ => {
                    *depth += 1;
                    false
                }
            })?;
            match self.partner(open, FAR) {
                Some(close) if close >= to => return Some((open, close)),
                _ => at = open,
            }
        }
    }

    /// Move the cursor from the bracket at it to the one that goes with
    /// it, or from between two brackets to the one that opens; false where
    /// there is none.
    pub fn to_bracket(&mut self) -> bool {
        self.know_all();
        let Some(to) = self.at_bracket(FAR).map(|(_, to)| to).or_else(|| self.around().map(|(open, _)| open)) else { return false };
        self.go_to(to);
        true
    }

    /// Select what is between the brackets around the cursor, or if that is
    /// selected, around them; false where there are none.
    pub fn select_within(&mut self) -> bool {
        self.know_all();
        let Some((open, close)) = self.around() else { return false };
        let inside = ((open.0, open.1 + 1), close);
        // All between them selected already: the brackets go in with it.
        let (from, to) = if self.selection() == Some(inside) || inside.0 == inside.1 { (open, (close.0, close.1 + 1)) } else { inside };
        self.extending = false;
        self.set_mark(Mark { cursor: to, anchor: Some(from) });
        self.join = false;
        self.grip = false;
        self.bubble = true;
        true
    }

    /// Read on to the end of the text, for all of it to tell its texts and
    /// comments from its code.
    fn know_all(&mut self) {
        self.paint.read_to(&self.lines, self.lines.len());
    }

    /// The columns the marks stand at that show how far in line `line` is,
    /// one for each stop before its text starts.
    pub fn stops(&self, line: usize) -> Vec<usize> {
        let text = &self.lines[line];
        let blank = &text[..text.len() - text.trim_start_matches([' ', '\t']).len()];
        let step = self.indent.columns();
        if blank.len() == text.len() { Vec::new() } else { (0..columns(blank)).step_by(step).collect() }
    }
}
