//! Finding and replacing in the editor's text: what the bar over the
//! keyboard looks for, as it is written or as a regular expression, and
//! what it puts in its place.

use super::{byte, Bar, Editor, Field, Kind, Mark, Pos, Rule};
use crate::line::Line;
use regex::{Captures, Regex, RegexBuilder};

/// Where a match starts and ends.
pub type Hit = (Pos, Pos);

/// What finding goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    /// Only what is from the first of these to the second is looked
    /// through.
    pub within: Option<(Pos, Pos)>,
}

impl Rules {
    /// Whether `rule` is on.
    pub fn on(&self, rule: Rule) -> bool {
        match rule {
            Rule::Case => self.case,
            Rule::Word => self.word,
            Rule::Regex => self.regex,
            Rule::Within => self.within.is_some(),
        }
    }
}

/// What is looked for, ready to look for it.
struct Finder {
    what: Regex,
    /// It may take in the break between two lines, so all of the text is
    /// looked through at once; else a line at a time is.
    across: bool,
    regex: bool,
}

impl Finder {
    /// None for a regular expression that is not one.
    fn new(query: &str, rules: &Rules) -> Option<Finder> {
        let mut what = if rules.regex { query.to_string() } else { regex::escape(query) };
        if rules.word {
            // A mark at the end of what is looked for is the end of no
            // word.
            let edge = |ch: Option<char>| if rules.regex || ch.is_some_and(super::in_word) { r"\b" } else { "" };
            what = format!("{}(?:{what}){}", edge(query.chars().next()), edge(query.chars().next_back()));
        }
        let what = RegexBuilder::new(&what).case_insensitive(!rules.case).multi_line(true).size_limit(4 << 20).build().ok()?;
        Some(Finder { what, across: rules.regex && query.contains(r"\n"), regex: rules.regex })
    }

    /// What `with` puts in the place of what `found` is: a group of what
    /// was found where it names one, as `$1`, `${name}` or `$0` for all of
    /// it, and a line break or a tab for `\n` and `\t`.
    fn put(with: &str, found: &Captures) -> String {
        let mut out = String::new();
        let mut rest = with.chars();
        while let Some(ch) = rest.next() {
            let after = rest.as_str();
            match ch {
                '\\' => match rest.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(ch) => out.push(ch),
                    None => out.push('\\'),
                },
                '$' if after.starts_with('$') => {
                    out.push('$');
                    rest.next();
                }
                '$' if after.starts_with('{') && after.contains('}') => {
                    let end = after.find('}').expect("checked above");
                    let name = &after[1..end];
                    let group = name.parse().map_or_else(|_| found.name(name), |n| found.get(n));
                    out.push_str(group.map_or("", |group| group.as_str()));
                    rest = after[end + 1..].chars();
                }
                '$' if after.starts_with(|ch: char| ch.is_ascii_digit()) => {
                    // Two digits where there are as many groups.
                    let digits = after.bytes().take(2).take_while(u8::is_ascii_digit).count();
                    let two = after[..digits].parse().ok().filter(|&n: &usize| digits == 1 || n < found.len());
                    let (n, digits) = two.map_or_else(|| (usize::from(after.as_bytes()[0] - b'0'), 1), |n| (n, digits));
                    out.push_str(found.get(n).map_or("", |group| group.as_str()));
                    rest = after[digits..].chars();
                }
                ch => out.push(ch),
            }
        }
        out
    }
}

/// How many characters of `text` stand before each of the bytes asked for,
/// one after another.
struct Counted<'a> {
    text: &'a str,
    ascii: bool,
    byte: usize,
    chars: usize,
}

impl<'a> Counted<'a> {
    fn new(text: &'a str) -> Counted<'a> {
        Counted { text, ascii: text.is_ascii(), byte: 0, chars: 0 }
    }

    fn at(&mut self, byte: usize) -> usize {
        if self.ascii {
            return byte;
        }
        self.chars += self.text[self.byte..byte].chars().count();
        self.byte = byte;
        self.chars
    }
}

impl Editor {
    /// Where `query` stands in the text as `rules` have it, one match after
    /// another; none for a regular expression that is not one. A match of
    /// nothing is no match.
    fn search(&self, query: &str, rules: &Rules) -> Option<Vec<Hit>> {
        if query.is_empty() {
            return Some(Vec::new());
        }
        let finder = Finder::new(query, rules)?;
        let mut out = Vec::new();
        if finder.across {
            let text = self.lines.join("\n");
            let (mut line, mut start) = (0, 0);
            let mut place = |byte: usize| {
                while start + self.lines[line].len() < byte {
                    start += self.lines[line].len() + 1;
                    line += 1;
                }
                (line, self.lines[line][..byte - start].chars().count())
            };
            for found in finder.what.find_iter(&text).filter(|found| !found.is_empty()) {
                out.push((place(found.start()), place(found.end())));
            }
        } else {
            for (line, text) in self.lines.iter().enumerate() {
                let mut chars = Counted::new(text);
                for found in finder.what.find_iter(text).filter(|found| !found.is_empty()) {
                    out.push(((line, chars.at(found.start())), (line, chars.at(found.end()))));
                }
            }
        }
        if let Some((from, to)) = rules.within {
            out.retain(|&(a, b)| a >= from && b <= to);
        }
        Some(out)
    }

    /// What `with` puts in the place of each of `hits`.
    fn puts(&self, query: &str, rules: &Rules, with: &str, hits: &[Hit]) -> Vec<String> {
        let finder = Finder::new(query, rules).filter(|finder| finder.regex);
        let Some(finder) = finder else { return vec![with.to_string(); hits.len()] };
        // Looked for again from where each match starts, for its groups.
        let found = |text: &str, at: usize| finder.what.captures_at(text, at).map_or_else(String::new, |found| Finder::put(with, &found));
        if finder.across {
            let text = self.lines.join("\n");
            let starts: Vec<usize> = self.lines.iter().scan(0, |at, line| Some(std::mem::replace(at, *at + line.len() + 1))).collect();
            return hits.iter().map(|&(from, _)| found(&text, starts[from.0] + byte(&self.lines[from.0], from.1))).collect();
        }
        hits.iter().map(|&(from, _)| found(&self.lines[from.0], byte(&self.lines[from.0], from.1))).collect()
    }

    /// Open the bar that finds and replaces: looking for what is selected
    /// within a line, or for what it last looked for, which the first
    /// letter typed takes the place of. With lines selected, it looks
    /// through those alone.
    pub fn open_find(&mut self) {
        let (last, with, mut rules) = self.looked.take().unwrap_or_default();
        let picked = self.selection().filter(|(from, to)| from.0 == to.0).and_then(|_| self.selected());
        rules.within = self.selection().filter(|(from, to)| from.0 != to.0);
        // What was selected is looked for as it is written.
        rules.regex &= picked.is_none();
        let query = picked.map_or(last, Line::from);
        let found = self.search(&query, &rules);
        let (wrong, hits) = (found.is_none(), found.unwrap_or_default());
        let fresh = !query.is_empty();
        self.bar = Some(Bar::Find { query, with, field: Field::Query, rules, hits, wrong, fresh });
        self.extending = false;
        self.grip = false;
        self.bubble = false;
        self.keys = true;
    }

    /// Close the bar, keeping what it looked for and how for the next time.
    /// Which bar it was, if one was open.
    pub fn close_bar(&mut self) -> Option<Bar> {
        let bar = self.bar.take();
        if let Some(Bar::Find { query, with, rules, .. }) = &bar {
            self.looked = Some((query.clone(), with.clone(), Rules { within: None, ..*rules }));
        }
        bar
    }

    /// Turn `rule` of what the bar goes by on or off, and look again. What
    /// is looked through alone is what is selected, or the lines the cursor
    /// and the selection are on, where that is less than a line.
    pub fn turn_rule(&mut self, rule: Rule) {
        let picked = self.selection().filter(|(from, to)| from.0 != to.0);
        let (from, _) = self.target();
        let Some(Bar::Find { rules, .. }) = &mut self.bar else { return };
        match rule {
            Rule::Case => rules.case = !rules.case,
            Rule::Word => rules.word = !rules.word,
            Rule::Regex => rules.regex = !rules.regex,
            Rule::Within => rules.within = if rules.within.is_some() { None } else { picked },
        }
        self.look(from);
    }

    /// Whether finding can be kept to what is selected: it is already, or
    /// lines are selected.
    pub fn can_look_within(&self) -> bool {
        let looks = matches!(&self.bar, Some(Bar::Find { rules: Rules { within: Some(_), .. }, .. }));
        looks || self.selection().is_some_and(|(from, to)| from.0 != to.0)
    }

    /// The matches of what the bar looks for.
    pub fn hits(&self) -> &[Hit] {
        match &self.bar {
            Some(Bar::Find { hits, .. }) => hits,
            _ => &[],
        }
    }

    /// Which of the matches is selected, if one is.
    pub fn hit_selected(&self) -> Option<usize> {
        self.hits().binary_search(&self.selection()?).ok()
    }

    /// Look for what the bar looks for again, after it or the text changed,
    /// and select the first match from `from` on, or the first of all; with
    /// none, nothing is selected.
    fn look(&mut self, from: Pos) {
        if !self.look_through() {
            return;
        }
        let hits = self.hits();
        let k = hits.partition_point(|&(a, _)| a < from);
        match hits.get(k).or(hits.first()).copied() {
            Some((a, b)) => {
                self.set_mark(Mark { cursor: b, anchor: Some(a) });
                self.reveal();
            }
            None => self.anchor = None,
        }
        self.join = false;
    }

    /// Bring the matches of the bar that finds to what it looks for and the
    /// text as they now are; whether it is open.
    pub(super) fn look_through(&mut self) -> bool {
        let Some(Bar::Find { query, rules, .. }) = &self.bar else { return false };
        let found = self.search(query, rules);
        if let Some(Bar::Find { hits, wrong, .. }) = &mut self.bar {
            *wrong = found.is_none();
            *hits = found.unwrap_or_default();
        }
        true
    }

    /// Select the match after what is selected, or before it, going round
    /// from the last to the first; whether there is a match.
    pub fn find(&mut self, forward: bool) -> bool {
        let (from, to) = self.target();
        let hits = self.hits();
        let pick = if forward {
            hits.get(hits.partition_point(|&(a, _)| a < to)).or(hits.first())
        } else {
            hits[..hits.partition_point(|&(a, _)| a < from)].last().or(hits.last())
        };
        let Some(&(a, b)) = pick else { return false };
        self.set_mark(Mark { cursor: b, anchor: Some(a) });
        self.join = false;
        self.reveal();
        true
    }

    /// Put what the bar replaces with in place of the match selected and go
    /// on to the next; with no match selected, select the next. Whether
    /// there was a match.
    pub fn replace(&mut self) -> bool {
        let Some(k) = self.hit_selected() else { return self.find(true) };
        let Some(Bar::Find { query, with, rules, hits, .. }) = &self.bar else { return false };
        let (from, to) = hits[k];
        let put = self.puts(query, rules, with, &hits[k..=k]).remove(0);
        self.edit(from, to, &put, Kind::Other);
        self.look((self.line, self.at));
        true
    }

    /// Put what the bar replaces with in place of every match, as one
    /// change; how many there were.
    pub fn replace_all(&mut self) -> usize {
        let Some(Bar::Find { query, with, rules, hits, .. }) = &self.bar else { return 0 };
        let (Some(&(from, _)), Some(&(_, to))) = (hits.first(), hits.last()) else { return 0 };
        let mut text = String::new();
        let mut done = from;
        for (&(a, b), put) in hits.iter().zip(self.puts(query, rules, with, hits)) {
            text.push_str(&self.slice(done, a));
            text.push_str(&put);
            done = b;
        }
        let n = hits.len();
        self.edit(from, to, &text, Kind::Other);
        self.look((self.line, self.at));
        self.anchor = None;
        n
    }

    /// The field of the bar the keyboard types into.
    pub fn bar_field(&mut self) -> Option<&mut Line> {
        match &mut self.bar {
            Some(Bar::Find { query, field: Field::Query, .. }) => Some(query),
            Some(Bar::Find { with, .. }) => Some(with),
            Some(Bar::Goto { line }) => Some(line),
            None => None,
        }
    }

    /// Have the keyboard type into `into` of the bar that finds, where a
    /// finger tapped it: what it holds stays as more is typed.
    pub fn type_into(&mut self, into: Field) {
        if let Some(Bar::Find { field, fresh, .. }) = &mut self.bar {
            *field = into;
            *fresh = false;
        }
    }

    /// A key of the keyboard typed into the bar: `ch` goes where the cursor
    /// of its field stands, and none takes the character before the cursor
    /// away; either takes the place of all that is looked for where the bar
    /// came with it. What is looked for is looked for again from where the
    /// selection starts; the bar that goes to a line takes digits alone.
    pub fn bar_typed(&mut self, ch: Option<char>) {
        let from = self.target().0;
        let searched = match &mut self.bar {
            Some(Bar::Find { query, with, field, fresh, .. }) => {
                let text = if *field == Field::Query { query } else { with };
                if *field == Field::Query && std::mem::take(fresh) {
                    *text = Line::default();
                    ch.into_iter().for_each(|ch| text.insert(ch));
                } else {
                    match ch {
                        Some(ch) => text.insert(ch),
                        None => {
                            text.backspace();
                        }
                    }
                }
                *field == Field::Query
            }
            Some(Bar::Goto { line }) => {
                match ch {
                    Some(ch) if ch.is_ascii_digit() && line.len() < 9 => line.insert(ch),
                    Some(_) => {}
                    None => {
                        line.backspace();
                    }
                }
                false
            }
            None => false,
        };
        if searched {
            self.look(from);
        }
    }
}
