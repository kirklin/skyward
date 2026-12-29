//! What each stretch of a file's text is, for the editor to color: a
//! comment, a text in quotes, a number, a word of the language, a name, a
//! tag. What a file is written in is told by its name, or by how it
//! starts. A line is read from the state the line before it left, so a
//! comment or a text that runs over lines is known for one wherever in it
//! the view stands; those states are kept, and read again only from where
//! the text changed to where they come out as they were.

/// What a stretch of text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tint {
    #[default]
    Plain,
    Comment,
    /// A text in quotes, or one given as it is.
    Text,
    Number,
    /// A word the language keeps for itself.
    Word,
    /// A name given a value or a value taken by its name, an attribute, a
    /// function called.
    Name,
    /// A tag, a section, a type, a line of a log that tells of an error.
    Tag,
}

/// The most text that is colored: a longer file is read plain, so that
/// going to its end takes no longer than going to its start.
const MOST_BYTES: usize = 4 << 20;
/// The longest line that is colored.
const MOST_LINE: usize = 8 << 10;

/// What a line starts within, left open by the line before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum State {
    #[default]
    Code,
    /// A comment that ends by a mark of its own.
    Comment,
    /// A text whose quote is the language's of this number.
    Text(u8),
    /// A tag, and a text within it in quotes of this kind.
    Tag,
    TagText(char),
    /// Text a file gives as it is, up to the mark that ends it.
    Given,
    /// Text a script gives as it is, up to a line of the word whose
    /// letters come to this number, tabs before it left out or not.
    Here(u32, bool),
}

/// What a file is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syntax {
    Plain,
    Shell,
    /// Names given values, one to a line: a prop file, an ini, a toml.
    Values,
    /// Words in columns: what mounts where, what an init script does.
    Columns,
    Init,
    Yaml,
    Json,
    Xml,
    Markdown,
    Log,
    Smali,
    /// A programming language, its words and marks as they are listed.
    Code(&'static Code),
}

/// A programming language as it is read.
#[derive(Debug, PartialEq, Eq)]
struct Code {
    /// What starts a comment that ends with its line.
    line: &'static [&'static str],
    /// What starts and ends one that runs over lines.
    block: Option<(&'static str, &'static str)>,
    /// The quotes of a text that runs over lines, and those of one that
    /// ends with its line.
    long: &'static [&'static str],
    short: &'static [char],
    /// The words it keeps for itself, and those that stand for a value.
    words: &'static [&'static str],
    values: &'static [&'static str],
    /// Its words are written in capitals or not.
    any_case: bool,
    /// A lone `'` starts no text, as where it names a lifetime.
    ticks: bool,
}

const VALUES: &[&str] = &["true", "false", "null", "nil", "None", "True", "False", "undefined", "nullptr", "NULL"];
const SLASHES: Option<(&str, &str)> = Some(("/*", "*/"));

static C: Code = Code {
    line: &["//"],
    block: SLASHES,
    long: &["\"\"\""],
    short: &['"', '\''],
    words: &[
        "abstract", "as", "auto", "bool", "boolean", "break", "byte", "case", "catch", "char", "class", "companion", "const", "constexpr", "continue", "data",
        "default", "delete", "do", "double", "else", "enum", "extends", "extern", "final", "finally", "float", "for", "fun", "goto", "if", "implements",
        "import", "in", "inline", "instanceof", "int", "interface", "internal", "is", "lateinit", "long", "namespace", "new", "object", "open", "operator",
        "override", "package", "private", "protected", "public", "register", "return", "sealed", "short", "signed", "sizeof", "static", "struct", "super",
        "suspend", "switch", "synchronized", "template", "this", "throw", "throws", "transient", "try", "typedef", "typename", "union", "unsigned", "using",
        "val", "var", "virtual", "void", "volatile", "when", "while",
    ],
    values: VALUES,
    any_case: false,
    ticks: false,
};
static SCRIPT: Code = Code {
    line: &["//"],
    block: SLASHES,
    long: &["`"],
    short: &['"', '\''],
    words: &[
        "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "declare", "default", "delete", "do", "else", "enum",
        "export", "extends", "finally", "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof", "interface", "let", "new", "of",
        "private", "protected", "public", "readonly", "return", "set", "static", "super", "switch", "this", "throw", "try", "type", "typeof", "var", "void",
        "while", "with", "yield",
    ],
    values: VALUES,
    any_case: false,
    ticks: false,
};
static STYLE: Code = Code {
    line: &[],
    block: SLASHES,
    long: &[],
    short: &['"', '\''],
    words: &["@charset", "@font-face", "@import", "@keyframes", "@media", "@supports"],
    values: &[],
    any_case: false,
    ticks: false,
};
static RUST: Code = Code {
    line: &["//"],
    block: SLASHES,
    long: &["\""],
    short: &['\''],
    words: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match",
        "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "type", "unsafe", "use", "where", "while",
    ],
    values: VALUES,
    any_case: false,
    ticks: true,
};
static GO: Code = Code {
    line: &["//"],
    block: SLASHES,
    long: &["`"],
    short: &['"', '\''],
    words: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface",
        "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
    ],
    values: VALUES,
    any_case: false,
    ticks: false,
};
static PYTHON: Code = Code {
    line: &["#"],
    block: None,
    long: &["\"\"\"", "'''"],
    short: &['"', '\''],
    words: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if",
        "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
    ],
    values: VALUES,
    any_case: false,
    ticks: false,
};
static LUA: Code = Code {
    line: &["--"],
    block: Some(("--[[", "]]")),
    long: &[],
    short: &['"', '\''],
    words: &[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or", "repeat", "return", "then", "until", "while",
    ],
    values: VALUES,
    any_case: false,
    ticks: false,
};
static SQL: Code = Code {
    line: &["--"],
    block: SLASHES,
    long: &["'"],
    short: &['"'],
    words: &[
        "add", "alter", "and", "as", "asc", "begin", "between", "by", "case", "column", "commit", "constraint", "create", "database", "default", "delete",
        "desc", "distinct", "drop", "else", "end", "exists", "foreign", "from", "group", "having", "if", "in", "index", "inner", "insert", "integer", "into",
        "is", "join", "key", "left", "like", "limit", "not", "on", "or", "order", "outer", "pragma", "primary", "references", "replace", "right", "select",
        "set", "table", "text", "then", "transaction", "trigger", "union", "unique", "update", "values", "view", "when", "where", "with",
    ],
    values: &["null", "true", "false"],
    any_case: true,
    ticks: false,
};
/// What an update zip's script is written in where it is no shell script,
/// and the rules of SELinux, which share little but their comments.
static EDIFY: Code = Code {
    line: &["#"],
    block: None,
    long: &["\""],
    short: &[],
    words: &["else", "endif", "if", "then"],
    values: &["t"],
    any_case: false,
    ticks: false,
};
static POLICY: Code = Code {
    line: &["#", ";"],
    block: None,
    long: &[],
    short: &['"'],
    words: &[
        "allow", "allowx", "attribute", "attribute_role", "auditallow", "bool", "class", "constrain", "define", "dontaudit", "expandattribute", "genfscon", "if",
        "ifelse", "module", "neverallow", "neverallowx", "permissive", "require", "role", "sid", "type", "type_transition", "typeattribute", "typeattributeset",
        "userdebug_or_eng",
    ],
    values: VALUES,
    any_case: false,
    ticks: false,
};
static MAKE: Code = Code {
    line: &["#"],
    block: None,
    long: &[],
    short: &['"', '\''],
    words: &["define", "else", "endef", "endif", "export", "ifdef", "ifeq", "ifndef", "ifneq", "include", "override"],
    values: VALUES,
    any_case: false,
    ticks: false,
};

/// The words a shell keeps for itself.
const SHELL: &[&str] = &[
    "alias", "break", "case", "continue", "declare", "do", "done", "elif", "else", "esac", "eval", "exec", "exit", "export", "fi", "for", "function", "if", "in",
    "local", "readonly", "return", "select", "set", "shift", "source", "then", "trap", "typeset", "umask", "unalias", "unset", "until", "wait", "while",
];

/// The words that start a section of an init script.
const INIT: &[&str] = &["import", "on", "service"];

/// What a file is by its name: source and settings, or a text to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    Code,
    Text,
}

/// What the file of name `name` is, where its name alone tells.
pub fn written_in(name: &str) -> Option<Written> {
    match told(name, "") {
        Syntax::Plain => None,
        Syntax::Log | Syntax::Markdown | Syntax::Columns => Some(Written::Text),
        _ => Some(Written::Code),
    }
}

/// What the file of name `name`, which starts with `first`, is written in.
fn told(name: &str, first: &str) -> Syntax {
    let name = name.to_ascii_lowercase();
    // A copy kept beside a file is written as the file is.
    let name = [".bak", ".orig", ".old", "~"].iter().fold(name.as_str(), |name, end| name.strip_suffix(end).unwrap_or(name));
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    let by_end = match end {
        "sh" | "bash" | "zsh" | "ksh" | "ash" | "mksh" | "bashrc" | "zshrc" | "mkshrc" | "profile" | "env" => Syntax::Shell,
        "prop" | "properties" | "ini" | "toml" | "cfg" | "conf" | "config" | "inf" | "desktop" | "service" | "gitconfig" | "editorconfig" => Syntax::Values,
        "rc" => Syntax::Init,
        "yaml" | "yml" => Syntax::Yaml,
        "json" | "json5" | "jsonc" | "jsonl" | "webmanifest" => Syntax::Json,
        "xml" | "html" | "htm" | "xhtml" | "svg" | "plist" | "iml" | "xsd" | "xsl" => Syntax::Xml,
        "md" | "markdown" => Syntax::Markdown,
        "log" | "logcat" | "dmesg" | "kmsg" => Syntax::Log,
        "smali" => Syntax::Smali,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "java" | "kt" | "kts" | "gradle" | "groovy" | "aidl" | "dts" | "dtsi" | "bp" | "proto" | "cs" | "swift" | "scala" | "dart" => {
            Syntax::Code(&C)
        }
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => Syntax::Code(&SCRIPT),
        "css" | "scss" | "less" => Syntax::Code(&STYLE),
        "rs" => Syntax::Code(&RUST),
        "go" => Syntax::Code(&GO),
        "py" | "pyw" => Syntax::Code(&PYTHON),
        "lua" => Syntax::Code(&LUA),
        "sql" => Syntax::Code(&SQL),
        "te" | "cil" => Syntax::Code(&POLICY),
        "mk" | "mak" => Syntax::Code(&MAKE),
        _ => Syntax::Plain,
    };
    if by_end != Syntax::Plain {
        return by_end;
    }
    let shell = first.starts_with("#!") && first.contains("sh");
    match name {
        "makefile" | "gnumakefile" => Syntax::Code(&MAKE),
        "updater-script" if !shell => Syntax::Code(&EDIFY),
        "prop.default" => Syntax::Values,
        "last_kmsg" | "last_log" | "dmesg" | "logcat" | "console-ramoops" => Syntax::Log,
        _ if shell => Syntax::Shell,
        _ if first.starts_with("#!") && first.contains("python") => Syntax::Code(&PYTHON),
        _ if first.starts_with("#!") && first.contains("lua") => Syntax::Code(&LUA),
        _ if first.starts_with("#!") && first.contains("node") => Syntax::Code(&SCRIPT),
        "update-binary" => Syntax::Shell,
        _ if first.starts_with("<?xml") || first.to_ascii_lowercase().starts_with("<!doctype") => Syntax::Xml,
        _ if name.contains("fstab") || name.ends_with("_contexts") || matches!(name, "hosts" | "passwd" | "group" | "mounts") => Syntax::Columns,
        _ => Syntax::Plain,
    }
}

/// What a text is written in, and the state each of its lines starts in as
/// far as it has been read.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Paint {
    syntax: Syntax,
    states: Vec<State>,
    /// How many lines have the state they start in known.
    known: usize,
    /// The lines from the first of these to the second hold the states they
    /// had before the text over them changed: read down to one that comes
    /// out as it was, all of them are right again.
    again: Option<(usize, usize)>,
}

/// The stretches of a line as they are read: each ends where the next
/// starts, and those of a kind run together.
struct Runs(Vec<(usize, Tint)>);

impl Runs {
    /// What stands up to byte `end`, from where the last stretch ended, is
    /// `tint`.
    fn to(&mut self, end: usize, tint: Tint) {
        let from = self.0.last().map_or(0, |&(end, _)| end);
        match self.0.last_mut() {
            _ if end <= from => {}
            Some((last, of)) if *of == tint => *last = end,
            _ => self.0.push((end, tint)),
        }
    }
}

impl Paint {
    /// What the file at `path` holding `lines` is written in, none of it
    /// read yet.
    pub(super) fn of(path: &str, lines: &[String]) -> Paint {
        let first = lines.first().map_or("", String::as_str);
        let small = lines.iter().map(String::len).sum::<usize>() <= MOST_BYTES;
        let syntax = if small { told(path.rsplit('/').next().unwrap_or(path), first) } else { Syntax::Plain };
        Paint { syntax, states: vec![State::Code], known: 1, again: None }
    }

    /// How many lines have been read up to.
    #[cfg(test)]
    pub(super) fn known(&self) -> usize {
        self.known
    }

    /// What starts and ends a comment on a line of its own.
    pub(super) fn comment(&self) -> (&'static str, &'static str) {
        match self.syntax {
            Syntax::Xml | Syntax::Markdown => ("<!--", "-->"),
            Syntax::Json => ("//", ""),
            Syntax::Code(code) => match (code.line.first(), code.block) {
                (Some(line), _) => (line, ""),
                (None, Some(block)) => block,
                (None, None) => ("#", ""),
            },
            Syntax::Plain | Syntax::Shell | Syntax::Values | Syntax::Columns | Syntax::Init | Syntax::Yaml | Syntax::Log | Syntax::Smali => ("#", ""),
        }
    }

    /// The lines from `from` to `to` gave way to `n` lines.
    pub(super) fn spliced(&mut self, from: usize, to: usize, n: usize) {
        if self.syntax == Syntax::Plain {
            return;
        }
        let moved = |line: usize| line + n - (to + 1 - from);
        let (first, end) = self.again.unwrap_or((0, self.known));
        let first = if first > to { moved(first) } else { from + n };
        let end = if end > to + 1 { moved(end) } else { 0 };
        let len = self.states.len();
        if from < len {
            self.states.splice((from + 1).min(len)..(to + 1).min(len), std::iter::repeat_n(State::Code, n - 1));
        }
        self.known = self.known.min(from + 1);
        self.again = (first < end).then_some((first, end));
    }

    /// Read `lines` on until the state each of the first `end` of them
    /// starts in is known.
    pub(super) fn read_to(&mut self, lines: &[String], end: usize) {
        if self.syntax == Syntax::Plain {
            return;
        }
        while self.known < end.min(lines.len()) {
            let line = self.known;
            let state = self.read(&lines[line - 1], self.states[line - 1], &mut Runs(Vec::new()));
            if let Some((first, end)) = self.again
                && (first..end).contains(&line)
                && self.states[line] == state
            {
                (self.known, self.again) = (end, None);
                continue;
            }
            if line < self.states.len() { self.states[line] = state } else { self.states.push(state) }
            self.known += 1;
            // The lines read just now no longer hold what they had before.
            self.again = self.again.map(|(first, end)| (first.max(self.known), end)).filter(|(first, end)| first < end);
        }
    }

    /// What each stretch of `line` is, by the byte it ends at; nothing for
    /// a line that is all plain.
    pub(super) fn tints(&self, lines: &[String], line: usize) -> Vec<(usize, Tint)> {
        if self.syntax == Syntax::Plain {
            return Vec::new();
        }
        let state = if line < self.known { self.states[line] } else { State::Code };
        let mut runs = Runs(Vec::new());
        self.read(&lines[line], state, &mut runs);
        runs.0
    }

    /// Read `text`, a line that starts in `state`, into `runs`; returns the
    /// state the next line starts in.
    fn read(&self, text: &str, state: State, runs: &mut Runs) -> State {
        if text.len() > MOST_LINE {
            return state;
        }
        match self.syntax {
            Syntax::Plain => State::Code,
            Syntax::Shell => shell(text, state, runs),
            Syntax::Values => values(text, state, runs),
            Syntax::Columns => in_columns(text, runs),
            Syntax::Init => init(text, runs),
            Syntax::Yaml => yaml(text, runs),
            Syntax::Json => json(text, state, runs),
            Syntax::Xml => xml(text, state, runs),
            Syntax::Markdown => markdown(text, state, runs),
            Syntax::Log => log(text, runs),
            Syntax::Smali => smali(text, runs),
            Syntax::Code(of) => code(of, text, state, runs),
        }
    }
}

/// Where the run of characters from byte `at` of `text` that `takes` takes
/// ends.
fn run(text: &str, at: usize, takes: impl Fn(char) -> bool) -> usize {
    text[at..].char_indices().find(|&(_, ch)| !takes(ch)).map_or(text.len(), |(b, _)| at + b)
}

/// Where the text that goes on from byte `at` of `text` ends, just past the
/// `quote` that ends it, a backslash taking the character after it along if
/// `escapes`; none if it runs on past the line.
fn closed(text: &str, at: usize, quote: &str, escapes: bool) -> Option<usize> {
    let mut chars = text[at..].char_indices();
    while let Some((b, ch)) = chars.next() {
        if escapes && ch == '\\' {
            chars.next();
        } else if text[at + b..].starts_with(quote) {
            return Some(at + b + quote.len());
        }
    }
    None
}

/// The character at byte `at` of `text`.
fn char_at(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

fn in_name(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Whether `word` is a number: digits, with a sign before them, a point or
/// a unit's letters among them, or one in hex.
fn is_number(word: &str) -> bool {
    let digits = word.strip_prefix(['-', '+']).unwrap_or(word);
    if let Some(hex) = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_');
    }
    let rest = digits.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '.' || ch == '_');
    digits.starts_with(|ch: char| ch.is_ascii_digit()) && rest.len() <= 3 && rest.chars().all(|ch| ch.is_ascii_alphabetic() || ch == '%' || ch == '-')
}

/// The number that stands for `word` in a line's state.
fn mark(word: &str) -> u32 {
    word.bytes().fold(0x811c_9dc5, |sum, b| (sum ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Read a value a script or a setting takes by name from byte `at`, where a
/// `$` is; returns where it ends, or just past the `$` where no name is.
fn dollar(text: &str, at: usize) -> usize {
    let next = at + 1;
    match char_at(text, next) {
        Some('{') => text[next..].find('}').map_or(text.len(), |b| next + b + 1),
        Some(ch) if ch.is_alphabetic() || ch == '_' => run(text, next, in_name),
        Some(ch) if ch.is_ascii_digit() || "@*#?$!-".contains(ch) => next + 1,
        _ => next,
    }
}

/// Read on in a script's text in double quotes from byte `at`, the values
/// it takes by name told apart; returns where it ends, and whether it does
/// on this line.
fn double(text: &str, mut at: usize, runs: &mut Runs) -> (usize, bool) {
    while let Some(ch) = char_at(text, at) {
        match ch {
            '"' => {
                runs.to(at + 1, Tint::Text);
                return (at + 1, true);
            }
            '\\' => {
                at += 1;
                at += char_at(text, at).map_or(0, char::len_utf8);
                runs.to(at, Tint::Text);
            }
            '$' => {
                let end = dollar(text, at);
                runs.to(end, if end > at + 1 { Tint::Name } else { Tint::Text });
                at = end;
            }
            ch => {
                at += ch.len_utf8();
                runs.to(at, Tint::Text);
            }
        }
    }
    (text.len(), false)
}

fn shell(text: &str, state: State, runs: &mut Runs) -> State {
    let mut at = 0;
    match state {
        State::Here(word, tabs) => {
            let line = if tabs { text.trim_start_matches('\t') } else { text };
            let ends = mark(line) == word;
            runs.to(text.len(), if ends { Tint::Word } else { Tint::Text });
            return if ends { State::Code } else { state };
        }
        State::Text(1) => match closed(text, 0, "'", false) {
            Some(end) => {
                runs.to(end, Tint::Text);
                at = end;
            }
            None => {
                runs.to(text.len(), Tint::Text);
                return state;
            }
        },
        State::Text(_) => match double(text, 0, runs) {
            (end, true) => at = end,
            _ => return state,
        },
        _ => {}
    }
    let mut here = None;
    // Whether a word may start where the reading is: after a gap or a mark.
    let mut fresh = true;
    while let Some(ch) = char_at(text, at) {
        let was_fresh = std::mem::replace(&mut fresh, false);
        match ch {
            '#' if was_fresh => {
                runs.to(text.len(), Tint::Comment);
                break;
            }
            '\'' => match closed(text, at + 1, "'", false) {
                Some(end) => {
                    runs.to(end, Tint::Text);
                    at = end;
                }
                None => {
                    runs.to(text.len(), Tint::Text);
                    return State::Text(1);
                }
            },
            '"' => {
                runs.to(at + 1, Tint::Text);
                match double(text, at + 1, runs) {
                    (end, true) => at = end,
                    _ => return State::Text(0),
                }
            }
            '\\' => {
                at += 1;
                at += char_at(text, at).map_or(0, char::len_utf8);
                runs.to(at, Tint::Plain);
            }
            '$' => {
                let end = dollar(text, at);
                runs.to(end, if end > at + 1 { Tint::Name } else { Tint::Plain });
                at = end;
            }
            '<' if text[at..].starts_with("<<") && !text[at..].starts_with("<<<") && here.is_none() => {
                let tabs = text[at + 2..].starts_with('-');
                let from = run(text, at + 2 + usize::from(tabs), |ch| ch == ' ');
                let end = run(text, from, |ch| in_name(ch) || matches!(ch, '\'' | '"' | '\\' | '-' | '.'));
                let word: String = text[from..end].chars().filter(|ch| !matches!(ch, '\'' | '"' | '\\')).collect();
                runs.to(from, Tint::Plain);
                if word.starts_with(|ch: char| ch.is_alphabetic() || ch == '_') {
                    here = Some(State::Here(mark(&word), tabs));
                    runs.to(end, Tint::Word);
                }
                at = end.max(from);
            }
            ch if was_fresh && (ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/')) => {
                let end = run(text, at, |ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | ':' | '+' | ',' | '@' | '%'));
                let word = &text[at..end];
                let name = run(text, at, in_name);
                let given = name > at && (text[name..].starts_with('=') || text[name..].starts_with("+=")) && !ch.is_ascii_digit();
                if given {
                    runs.to(name, Tint::Name);
                    at = name + 1 + usize::from(text[name..].starts_with('+'));
                    runs.to(at, Tint::Plain);
                    fresh = true;
                } else {
                    let tint = if SHELL.contains(&word) {
                        Tint::Word
                    } else if is_number(word) {
                        Tint::Number
                    } else {
                        Tint::Plain
                    };
                    // A function where it is written.
                    let tint = if tint == Tint::Plain && text[end..].trim_start().starts_with("()") { Tint::Name } else { tint };
                    runs.to(end, tint);
                    at = end;
                }
            }
            ch => {
                fresh = ch.is_whitespace() || ";|&(){}`[]!=<>".contains(ch);
                at += ch.len_utf8();
                runs.to(at, Tint::Plain);
            }
        }
    }
    here.unwrap_or_default()
}

/// Read a value from byte `at` to the end of a line: a text in quotes, a
/// number, a word that stands for a value, what is taken by name, and if
/// `notes`, a comment after a gap.
fn value(text: &str, mut at: usize, notes: bool, runs: &mut Runs) {
    let mut fresh = true;
    while let Some(ch) = char_at(text, at) {
        let was_fresh = std::mem::replace(&mut fresh, false);
        match ch {
            '#' if notes && was_fresh => {
                runs.to(text.len(), Tint::Comment);
                return;
            }
            '"' | '\'' if was_fresh => {
                let quote = &text[at..at + 1];
                at = closed(text, at + 1, quote, ch == '"').unwrap_or(text.len());
                runs.to(at, Tint::Text);
            }
            '$' => {
                let end = dollar(text, at);
                runs.to(end, if end > at + 1 { Tint::Name } else { Tint::Plain });
                at = end;
            }
            ch if was_fresh && (ch.is_alphanumeric() || matches!(ch, '-' | '+' | '_')) => {
                let end = run(text, at, |ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '+' | '.' | ':' | '/' | '@' | '%'));
                let word = &text[at..end];
                let whole = is_number(word) || ["true", "false", "yes", "no", "on", "off", "null", "none"].contains(&word.to_ascii_lowercase().as_str());
                runs.to(end, if whole { Tint::Number } else { Tint::Plain });
                at = end;
            }
            ch => {
                fresh = ch.is_whitespace() || ",=[]{}();|<>".contains(ch);
                at += ch.len_utf8();
                runs.to(at, Tint::Plain);
            }
        }
    }
}

fn values(text: &str, state: State, runs: &mut Runs) -> State {
    const LONG: [&str; 2] = ["\"\"\"", "'''"];
    if let State::Text(k) = state {
        let end = closed(text, 0, LONG[k as usize], k == 0);
        runs.to(end.unwrap_or(text.len()), Tint::Text);
        if let Some(end) = end {
            value(text, end, true, runs);
        }
        return if end.is_some() { State::Code } else { state };
    }
    let from = run(text, 0, char::is_whitespace);
    match char_at(text, from) {
        None => {}
        Some('#' | ';' | '!') => runs.to(text.len(), Tint::Comment),
        Some('[') if text.trim_end().ends_with(']') || text.contains("] #") => {
            let end = text.rfind(']').map_or(text.len(), |b| b + 1);
            runs.to(end, Tint::Tag);
            value(text, end, true, runs);
        }
        Some(_) => match text[from..].find('=').or_else(|| text[from..].find(": ")).map(|b| from + b) {
            Some(mark) => {
                runs.to(from + text[from..mark].trim_end().len(), Tint::Name);
                runs.to(mark + 1, Tint::Plain);
                let given = run(text, mark + 1, char::is_whitespace);
                if let Some(k) = LONG.iter().position(|quote| text[given..].starts_with(quote)) {
                    runs.to(given, Tint::Plain);
                    let end = closed(text, given + 3, LONG[k], k == 0);
                    runs.to(end.unwrap_or(text.len()), Tint::Text);
                    return if end.is_some() { State::Code } else { State::Text(k as u8) };
                }
                value(text, mark + 1, true, runs);
            }
            None => value(text, from, true, runs),
        },
    }
    State::Code
}

fn in_columns(text: &str, runs: &mut Runs) -> State {
    let from = run(text, 0, char::is_whitespace);
    if text[from..].starts_with('#') {
        runs.to(text.len(), Tint::Comment);
        return State::Code;
    }
    let end = run(text, from, |ch| !ch.is_whitespace());
    runs.to(end, Tint::Name);
    let mut at = end;
    while at < text.len() {
        let from = run(text, at, char::is_whitespace);
        runs.to(from, Tint::Plain);
        let end = run(text, from, |ch| !ch.is_whitespace());
        let word = &text[from..end];
        // A label of SELinux's, and a comment after what a line says.
        let tint = match word {
            _ if word.starts_with("u:") => Tint::Tag,
            _ if word.starts_with('#') => {
                runs.to(text.len(), Tint::Comment);
                return State::Code;
            }
            _ if is_number(word) => Tint::Number,
            _ => Tint::Plain,
        };
        runs.to(end, tint);
        at = end;
    }
    State::Code
}

fn init(text: &str, runs: &mut Runs) -> State {
    let from = run(text, 0, char::is_whitespace);
    if text[from..].starts_with('#') {
        runs.to(text.len(), Tint::Comment);
        return State::Code;
    }
    runs.to(from, Tint::Plain);
    let end = run(text, from, |ch| !ch.is_whitespace());
    let word = &text[from..end];
    if from == 0 && INIT.contains(&word) {
        runs.to(end, Tint::Word);
        // A service's name.
        if word == "service" {
            let name = run(text, end, char::is_whitespace);
            runs.to(name, Tint::Plain);
            let end = run(text, name, |ch| !ch.is_whitespace());
            runs.to(end, Tint::Tag);
            value(text, end, true, runs);
            return State::Code;
        }
    } else {
        runs.to(end, Tint::Name);
    }
    value(text, end, true, runs);
    State::Code
}

fn yaml(text: &str, runs: &mut Runs) -> State {
    let mut from = run(text, 0, char::is_whitespace);
    if text.starts_with("---") || text.starts_with("...") {
        runs.to(text.len(), Tint::Word);
        return State::Code;
    }
    while text[from..].starts_with("- ") {
        from = run(text, from + 1, char::is_whitespace);
    }
    if text[from..].starts_with('#') {
        runs.to(from, Tint::Plain);
        runs.to(text.len(), Tint::Comment);
        return State::Code;
    }
    // A name is what stands before a colon with a gap or the line's end
    // after it.
    let colon = text[from..].char_indices().map(|(b, _)| from + b).find(|&b| text[b..].starts_with(": ") || &text[b..] == ":");
    let quoted = text[from..].starts_with(['"', '\'', '[', '{']) && colon.is_some_and(|colon| !text[..colon].trim_end().ends_with(['"', '\'']));
    match colon.filter(|_| !quoted) {
        Some(colon) => {
            runs.to(from, Tint::Plain);
            runs.to(colon, Tint::Name);
            runs.to(colon + 1, Tint::Plain);
            value(text, colon + 1, true, runs);
        }
        None => {
            runs.to(from, Tint::Plain);
            value(text, from, true, runs);
        }
    }
    State::Code
}

fn json(text: &str, state: State, runs: &mut Runs) -> State {
    let mut at = 0;
    if state == State::Comment {
        match text.find("*/") {
            Some(b) => at = b + 2,
            None => {
                runs.to(text.len(), Tint::Comment);
                return state;
            }
        }
        runs.to(at, Tint::Comment);
    }
    while let Some(ch) = char_at(text, at) {
        match ch {
            '"' => {
                let end = closed(text, at + 1, "\"", true).unwrap_or(text.len());
                runs.to(end, if text[end..].trim_start().starts_with(':') { Tint::Name } else { Tint::Text });
                at = end;
            }
            '/' if text[at..].starts_with("//") => {
                runs.to(text.len(), Tint::Comment);
                break;
            }
            '/' if text[at..].starts_with("/*") => match text[at + 2..].find("*/") {
                Some(b) => {
                    at += b + 4;
                    runs.to(at, Tint::Comment);
                }
                None => {
                    runs.to(text.len(), Tint::Comment);
                    return State::Comment;
                }
            },
            ch if ch.is_alphanumeric() || ch == '-' => {
                let end = run(text, at, |ch| ch.is_alphanumeric() || matches!(ch, '-' | '+' | '.' | '_'));
                let word = &text[at..end];
                let tint = if VALUES.contains(&word) {
                    Tint::Word
                } else if word.starts_with(|ch: char| ch.is_ascii_digit() || ch == '-') {
                    Tint::Number
                } else {
                    Tint::Plain
                };
                runs.to(end, tint);
                at = end;
            }
            ch => {
                at += ch.len_utf8();
                runs.to(at, Tint::Plain);
            }
        }
    }
    State::Code
}

fn xml(text: &str, state: State, runs: &mut Runs) -> State {
    let (mut at, mut state) = (0, state);
    while at < text.len() {
        match state {
            State::Comment | State::Given => {
                let (end, tint) = if state == State::Comment { ("-->", Tint::Comment) } else { ("]]>", Tint::Text) };
                match text[at..].find(end) {
                    Some(b) => (at, state) = (at + b + 3, State::Code),
                    None => at = text.len(),
                }
                runs.to(at, tint);
            }
            State::TagText(quote) => {
                match text[at..].find(quote) {
                    Some(b) => (at, state) = (at + b + 1, State::Tag),
                    None => at = text.len(),
                }
                runs.to(at, Tint::Text);
            }
            State::Tag => match char_at(text, at) {
                Some('>') => {
                    at += 1;
                    runs.to(at, Tint::Tag);
                    state = State::Code;
                }
                Some(quote @ ('"' | '\'')) => {
                    at += 1;
                    runs.to(at, Tint::Text);
                    state = State::TagText(quote);
                }
                Some('/' | '?') => {
                    at += 1;
                    runs.to(at, Tint::Tag);
                }
                Some(ch) if ch.is_alphanumeric() || matches!(ch, '_' | ':' | '@') => {
                    at = run(text, at, |ch| ch.is_alphanumeric() || matches!(ch, '_' | ':' | '-' | '.' | '@'));
                    runs.to(at, Tint::Name);
                }
                Some(ch) => {
                    at += ch.len_utf8();
                    runs.to(at, Tint::Plain);
                }
                None => {}
            },
            _ if text[at..].starts_with("<!--") => {
                at += 4;
                runs.to(at, Tint::Comment);
                state = State::Comment;
            }
            _ if text[at..].starts_with("<![CDATA[") => {
                at += 9;
                runs.to(at, Tint::Text);
                state = State::Given;
            }
            _ if text[at..].starts_with('<') => {
                at = run(text, at + 1, |ch| ch.is_alphanumeric() || matches!(ch, '/' | '?' | '!' | '_' | ':' | '-' | '.'));
                runs.to(at, Tint::Tag);
                state = State::Tag;
            }
            _ if text[at..].starts_with('&') => {
                let end = run(text, at + 1, |ch| ch.is_alphanumeric() || ch == '#');
                let whole = text[end..].starts_with(';');
                at = end + usize::from(whole);
                runs.to(at, if whole { Tint::Number } else { Tint::Plain });
            }
            _ => {
                at = text[at..].find(['<', '&']).map_or(text.len(), |b| at + b);
                runs.to(at, Tint::Plain);
            }
        }
    }
    if matches!(state, State::Text(_) | State::Here(..)) { State::Code } else { state }
}

fn markdown(text: &str, state: State, runs: &mut Runs) -> State {
    let line = text.trim_start();
    let fence = line.starts_with("```") || line.starts_with("~~~");
    if state == State::Given {
        runs.to(text.len(), Tint::Text);
        return if fence { State::Code } else { state };
    }
    if fence {
        runs.to(text.len(), Tint::Text);
        return State::Given;
    }
    if line.starts_with('#') && line.trim_start_matches('#').starts_with([' ', '\t']) {
        runs.to(text.len(), Tint::Word);
        return State::Code;
    }
    if line.starts_with('>') {
        runs.to(text.len(), Tint::Comment);
        return State::Code;
    }
    let mut at = text.len() - line.len();
    // The mark of a list's item.
    let digits = run(line, 0, |ch| ch.is_ascii_digit());
    let item = if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ") {
        1
    } else if digits > 0 && line[digits..].starts_with(". ") {
        digits + 1
    } else {
        0
    };
    runs.to(at, Tint::Plain);
    at += item;
    runs.to(at, Tint::Tag);
    while let Some(ch) = char_at(text, at) {
        let end = match ch {
            '`' => text[at + 1..].find('`').map(|b| (at + b + 2, Tint::Text)),
            '[' => text[at..].find("](").and_then(|b| text[at + b..].find(')').map(|e| (at + b + e + 1, Tint::Name))),
            '*' if text[at..].starts_with("**") => text[at + 2..].find("**").map(|b| (at + b + 4, Tint::Word)),
            _ if text[at..].starts_with("http://") || text[at..].starts_with("https://") => {
                Some((run(text, at, |ch| !ch.is_whitespace() && !matches!(ch, ')' | '>' | '"')), Tint::Name))
            }
            _ => None,
        };
        let (end, tint) = end.unwrap_or((at + ch.len_utf8(), Tint::Plain));
        runs.to(end, tint);
        at = end;
    }
    State::Code
}

/// The words a log tells of a failure by, and of what may lead to one.
const FAILS: [&str; 9] = ["error", "errors", "fail", "failed", "failure", "fatal", "denied", "panic", "crash"];
const WARNS: [&str; 3] = ["warn", "warning", "warnings"];

fn log(text: &str, runs: &mut Runs) -> State {
    // When a line was written: a clock, a date, a count of seconds in
    // brackets, up to where words start.
    let stamp = match text.starts_with(['[', '<']) || text.starts_with(|ch: char| ch.is_ascii_digit()) {
        true => {
            let end = run(text, 0, |ch| ch.is_ascii_digit() || matches!(ch, '[' | ']' | '<' | '>' | ' ' | '.' | ':' | '-' | '/' | ',' | 'T' | 'Z' | '+' | '@'));
            text[..end].trim_end().len()
        }
        false => 0,
    };
    runs.to(stamp, Tint::Comment);
    // The letter a line of logcat has after it.
    let level = text[stamp..].trim_start();
    let at = text.len() - level.len();
    let mut chars = level.chars();
    let level = match (chars.next(), chars.next()) {
        (Some('E' | 'F'), Some(' ' | '/')) => Some(Tint::Tag),
        (Some('W'), Some(' ' | '/')) => Some(Tint::Number),
        (Some('V' | 'D' | 'I'), Some(' ' | '/')) if stamp > 0 => Some(Tint::Plain),
        _ => None,
    };
    if let Some(tint) = level.filter(|&tint| tint != Tint::Plain) {
        runs.to(at, Tint::Plain);
        runs.to(text.len(), tint);
        return State::Code;
    }
    let mut at = stamp;
    while let Some(ch) = char_at(text, at) {
        if ch.is_alphanumeric() {
            let end = run(text, at, char::is_alphanumeric);
            let word = text[at..end].to_ascii_lowercase();
            let tint = if FAILS.contains(&word.as_str()) {
                Tint::Tag
            } else if WARNS.contains(&word.as_str()) {
                Tint::Number
            } else {
                Tint::Plain
            };
            runs.to(end, tint);
            at = end;
        } else if ch == '"' {
            at = closed(text, at + 1, "\"", true).unwrap_or(at + 1);
            runs.to(at, Tint::Text);
        } else {
            at += ch.len_utf8();
            runs.to(at, Tint::Plain);
        }
    }
    State::Code
}

/// What a directive of smali says of what it opens or ends.
const SMALI_WORDS: [&str; 20] = [
    "public", "private", "protected", "static", "final", "abstract", "constructor", "synthetic", "bridge", "varargs", "native", "synchronized", "volatile",
    "transient", "interface", "enum", "annotation", "method", "field", "class",
];

fn smali(text: &str, runs: &mut Runs) -> State {
    let mut at = run(text, 0, char::is_whitespace);
    let directive = text[at..].starts_with('.');
    runs.to(at, Tint::Plain);
    let mut opening = true;
    while let Some(ch) = char_at(text, at) {
        let first = std::mem::replace(&mut opening, false);
        let word = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '/' | '$');
        match ch {
            '#' => {
                runs.to(text.len(), Tint::Comment);
                break;
            }
            '"' => {
                at = closed(text, at + 1, "\"", true).unwrap_or(text.len());
                runs.to(at, Tint::Text);
            }
            '.' if first => {
                at = run(text, at + 1, word);
                runs.to(at, Tint::Word);
            }
            ':' if text[at + 1..].starts_with(char::is_alphabetic) && (first || text[..at].ends_with([' ', '{'])) => {
                at = run(text, at + 1, word);
                runs.to(at, Tint::Number);
            }
            'L' if text[at..].contains(';') && !text[..at].ends_with(char::is_alphanumeric) => {
                at = run(text, at, |ch| ch != ';' && !ch.is_whitespace());
                at += usize::from(text[at..].starts_with(';'));
                runs.to(at, Tint::Tag);
            }
            ch if ch.is_alphanumeric() || ch == '-' => {
                let end = run(text, at + ch.len_utf8(), word);
                let named = &text[at..end];
                let register = named.starts_with(['v', 'p']) && named.len() > 1 && named[1..].bytes().all(|b| b.is_ascii_digit());
                let tint = match () {
                    () if register => Tint::Name,
                    () if is_number(named) => Tint::Number,
                    () if first || (directive && SMALI_WORDS.contains(&named)) => Tint::Word,
                    () => Tint::Plain,
                };
                runs.to(end, tint);
                at = end;
            }
            ch => {
                opening = first && ch.is_whitespace();
                at += ch.len_utf8();
                runs.to(at, Tint::Plain);
            }
        }
    }
    State::Code
}

fn code(of: &Code, text: &str, state: State, runs: &mut Runs) -> State {
    let mut at = 0;
    match (state, of.block) {
        (State::Comment, Some((_, end))) => match text.find(end) {
            Some(b) => {
                at = b + end.len();
                runs.to(at, Tint::Comment);
            }
            None => {
                runs.to(text.len(), Tint::Comment);
                return state;
            }
        },
        (State::Text(k), _) => match closed(text, 0, of.long[k as usize], true) {
            Some(end) => {
                at = end;
                runs.to(at, Tint::Text);
            }
            None => {
                runs.to(text.len(), Tint::Text);
                return state;
            }
        },
        _ => {}
    }
    while let Some(ch) = char_at(text, at) {
        let rest = &text[at..];
        // A comment over lines first: in some languages what starts it
        // starts one that ends with its line, too.
        if let Some((open, end)) = of.block.filter(|(open, _)| rest.starts_with(open)) {
            match rest[open.len()..].find(end) {
                Some(b) => {
                    at += open.len() + b + end.len();
                    runs.to(at, Tint::Comment);
                    continue;
                }
                None => {
                    runs.to(text.len(), Tint::Comment);
                    return State::Comment;
                }
            }
        }
        if of.line.iter().any(|mark| rest.starts_with(mark)) {
            runs.to(text.len(), Tint::Comment);
            return State::Code;
        }
        if let Some(k) = of.long.iter().position(|quote| rest.starts_with(quote)) {
            match closed(text, at + of.long[k].len(), of.long[k], true) {
                Some(end) => {
                    at = end;
                    runs.to(at, Tint::Text);
                    continue;
                }
                None => {
                    runs.to(text.len(), Tint::Text);
                    return State::Text(k as u8);
                }
            }
        }
        if of.short.contains(&ch) {
            let quote = &rest[..1];
            let end = closed(text, at + 1, quote, true);
            // One character between two ticks is a text; a lone tick is a
            // mark.
            let lone = of.ticks && !end.is_some_and(|end| text[at + 1..end - 1].starts_with('\\') || text[at + 1..end - 1].chars().count() == 1);
            at = if lone { at + 1 } else { end.unwrap_or(text.len()) };
            runs.to(at, if lone { Tint::Plain } else { Tint::Text });
            continue;
        }
        // What is told a compiler or a tool: `#include`, `@Override`.
        if matches!(ch, '#' | '@') && rest[1..].starts_with(char::is_alphabetic) {
            at = run(text, at + 1, |ch| in_name(ch) || ch == '-' || ch == '.');
            runs.to(at, Tint::Word);
            continue;
        }
        if ch == '$' {
            let end = dollar(text, at);
            runs.to(end, if end > at + 1 { Tint::Name } else { Tint::Plain });
            at = end;
            continue;
        }
        if ch.is_ascii_digit() {
            at = run(text, at, |ch| in_name(ch) || ch == '.');
            runs.to(at, Tint::Number);
            continue;
        }
        if in_name(ch) {
            let end = run(text, at, in_name);
            let word = &rest[..end - at];
            let listed = |list: &[&str]| if of.any_case { list.contains(&word.to_ascii_lowercase().as_str()) } else { list.contains(&word) };
            let tint = if listed(of.words) {
                Tint::Word
            } else if listed(of.values) {
                Tint::Number
            } else if text[end..].starts_with('(') {
                Tint::Name
            } else {
                Tint::Plain
            };
            runs.to(end, tint);
            at = end;
            continue;
        }
        at += ch.len_utf8();
        runs.to(at, Tint::Plain);
    }
    State::Code
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each stretch of each line of `text` is, in a file of `name`: the
    /// stretch, and what it is, the plain ones left out.
    fn read(name: &str, text: &str) -> Vec<Vec<(String, Tint)>> {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let mut paint = Paint::of(name, &lines);
        paint.read_to(&lines, lines.len());
        let of_line = |line: usize| {
            let mut from = 0;
            let mut out = Vec::new();
            for (end, tint) in paint.tints(&lines, line) {
                if tint != Tint::Plain {
                    out.push((lines[line][from..end].to_string(), tint));
                }
                from = end;
            }
            assert!(from <= lines[line].len());
            out
        };
        (0..lines.len()).map(of_line).collect()
    }

    /// The same for a file of one line.
    fn line(name: &str, text: &str) -> Vec<(String, Tint)> {
        read(name, text).remove(0)
    }

    fn told_as(parts: &[(&str, Tint)]) -> Vec<(String, Tint)> {
        parts.iter().map(|&(text, tint)| (text.to_string(), tint)).collect()
    }

    use Tint::{Comment, Name, Number, Tag, Text, Word};

    #[test]
    fn a_script_has_its_words_texts_values_and_comments_told_apart() {
        assert_eq!(line("a.sh", "if [ -f $X ]; then # why"), told_as(&[("if", Word), ("$X", Name), ("then", Word), ("# why", Comment)]));
        assert_eq!(line("a.sh", "A=1 echo \"to ${B} \\\" $1\" 'it $C'"), told_as(&[("A", Name), ("1", Number), ("\"to ", Text), ("${B}", Name), (" \\\" ", Text), ("$1", Name), ("\"", Text), ("'it $C'", Text)]));
        assert_eq!(line("a.sh", "echo a#b ${X#y} do-it"), told_as(&[("${X#y}", Name)]), "a # within a word is no comment, and a word is whole");
        assert_eq!(line("a.sh", "main() {"), told_as(&[("main", Name)]));
        let over = read("a.sh", "echo 'one\ntwo' done\ncat <<-EOF\nit's $A\n\tEOF\nfi");
        assert_eq!(over[1], told_as(&[("two'", Text), ("done", Word)]), "a text runs over the line's end");
        assert_eq!(over[3], told_as(&[("it's $A", Text)]), "what a script gives as it is");
        assert_eq!((&over[4], &over[5]), (&told_as(&[("\tEOF", Word)]), &told_as(&[("fi", Word)])), "up to the word that ends it");
    }

    #[test]
    fn a_file_is_told_by_its_name_or_by_how_it_starts() {
        let shell = told("x.sh", "");
        assert_eq!((told("update-binary", "#!/sbin/sh"), told("run", "#!/system/bin/sh"), told("x.sh.bak", "")), (shell, shell, shell));
        assert_eq!(told("updater-script", "ui_print(\"a\");"), Syntax::Code(&EDIFY));
        assert_eq!(told("updater-script", "#MAGISK"), Syntax::Code(&EDIFY));
        assert_eq!((told("build.prop", ""), told("BUILD.PROP", "")), (Syntax::Values, Syntax::Values));
        assert_eq!((told("init.rc", ""), told("fstab.gs101", ""), told("file_contexts", "")), (Syntax::Init, Syntax::Columns, Syntax::Columns));
        assert_eq!((told("a", "<?xml version=\"1.0\"?>"), told("last_kmsg", "")), (Syntax::Xml, Syntax::Log));
        assert_eq!((told("notes.txt", "hello"), told("notes", "")), (Syntax::Plain, Syntax::Plain));
    }

    #[test]
    fn settings_have_their_names_and_values_told_apart() {
        assert_eq!(line("build.prop", "ro.debuggable=1"), told_as(&[("ro.debuggable", Name), ("1", Number)]));
        assert_eq!(line("build.prop", "ro.product.model=Pixel 7 Pro"), told_as(&[("ro.product.model", Name), ("7", Number)]));
        assert_eq!(line("build.prop", "# a=b"), told_as(&[("# a=b", Comment)]));
        assert_eq!(line("a.ini", "[main]"), told_as(&[("[main]", Tag)]));
        assert_eq!(line("a.toml", "on = true # yes"), told_as(&[("on", Name), ("true", Number), ("# yes", Comment)]));
        let long = read("a.toml", "a = \"\"\"one\ntwo\"\"\"\nb = 1");
        assert_eq!((&long[1], &long[2]), (&told_as(&[("two\"\"\"", Text)]), &told_as(&[("b", Name), ("1", Number)])));
        assert_eq!(line("a.yaml", "- name: \"x\" # y"), told_as(&[("name", Name), ("\"x\"", Text), ("# y", Comment)]));
        assert_eq!(line("a.yaml", "url: http://a:80/b"), told_as(&[("url", Name)]));
        assert_eq!(line("init.rc", "service adbd /system/bin/adbd"), told_as(&[("service", Word), ("adbd", Tag)]));
        assert_eq!(line("init.rc", "    setprop sys.usb ${a.b}"), told_as(&[("setprop", Name), ("${a.b}", Name)]));
        assert_eq!(line("file_contexts", "/data(/.*)? u:object_r:x:s0"), told_as(&[("/data(/.*)?", Name), ("u:object_r:x:s0", Tag)]));
    }

    #[test]
    fn markup_and_data_have_their_tags_names_and_texts_told_apart() {
        assert_eq!(line("a.json", "{\"a\": \"b\", \"c\": [1, -2.5, true]}"), told_as(&[("\"a\"", Name), ("\"b\"", Text), ("\"c\"", Name), ("1", Number), ("-2.5", Number), ("true", Word)]));
        assert_eq!(line("a.xml", "<a b=\"c\">d &amp; e</a>"), told_as(&[("<a", Tag), ("b", Name), ("\"c\"", Text), (">", Tag), ("&amp;", Number), ("</a>", Tag)]));
        let over = read("a.xml", "<!-- one\n<b> --><c\n  d='e\nf'/>\n<![CDATA[<x>\n]]><y/>");
        assert_eq!(over[1], told_as(&[("<b> -->", Comment), ("<c", Tag)]));
        assert_eq!(over[2], told_as(&[("d", Name), ("'e", Text)]));
        assert_eq!(over[3], told_as(&[("f'", Text), ("/>", Tag)]));
        assert_eq!(over[5], told_as(&[("]]>", Text), ("<y/>", Tag)]));
        let notes = read("a.md", "# Title\n- see `x` and [y](z)\n```\n# not\n```\n1. a");
        assert_eq!(notes[0], told_as(&[("# Title", Word)]));
        assert_eq!(notes[1], told_as(&[("-", Tag), ("`x`", Text), ("[y](z)", Name)]));
        assert_eq!((&notes[3], &notes[5]), (&told_as(&[("# not", Text)]), &told_as(&[("1.", Tag)])));
    }

    #[test]
    fn code_has_its_words_calls_texts_and_comments_told_apart() {
        assert_eq!(line("a.c", "#include <x.h>"), told_as(&[("#include", Word)]));
        assert_eq!(line("A.java", "return f(\"a\", 0x1F); // b"), told_as(&[("return", Word), ("f", Name), ("\"a\"", Text), ("0x1F", Number), ("// b", Comment)]));
        let over = read("a.js", "/* a\nb */ let x = `c\nd` + null");
        assert_eq!(over[1], told_as(&[("b */", Comment), ("let", Word), ("`c", Text)]));
        assert_eq!(over[2], told_as(&[("d`", Text), ("null", Number)]));
        assert_eq!(line("a.rs", "fn f<'a>(x: &'a str) { 'x' }"), told_as(&[("fn", Word), ("'x'", Text)]), "a lifetime is no text");
        let doc = read("a.py", "\"\"\"one\ntwo\"\"\"\ndef f(): # c");
        assert_eq!((&doc[1], &doc[2]), (&told_as(&[("two\"\"\"", Text)]), &told_as(&[("def", Word), ("f", Name), ("# c", Comment)])));
        assert_eq!(read("a.lua", "--[[ a\nb ]] x = 1 -- c")[1], told_as(&[("b ]]", Comment), ("1", Number), ("-- c", Comment)]));
        assert_eq!(line("a.sql", "SELECT a FROM b"), told_as(&[("SELECT", Word), ("FROM", Word)]));
        assert_eq!(line("updater-script", "ui_print(\"a\"); # b"), told_as(&[("ui_print", Name), ("\"a\"", Text), ("# b", Comment)]));
        assert_eq!(line("a.te", "allow a b:c { d };"), told_as(&[("allow", Word), (";", Comment)]));
        assert_eq!(line("a.smali", "    invoke-direct {p0}, Lj/O;-><init>()V # x"), told_as(&[("invoke-direct", Word), ("p0", Name), ("Lj/O;", Tag), ("# x", Comment)]));
        assert_eq!(line("a.smali", ".method public a()V"), told_as(&[(".method", Word), ("public", Word)]));
        assert_eq!(line("a.smali", ".end method"), told_as(&[(".end", Word), ("method", Word)]));
        assert_eq!(line("a.smali", "    iget v0, method"), told_as(&[("iget", Word), ("v0", Name)]));
    }

    #[test]
    fn a_log_has_when_a_line_was_written_and_what_failed_told_apart() {
        assert_eq!(line("recovery.log", "[   12.345678] init: failed to mount"), told_as(&[("[   12.345678]", Comment), ("failed", Tag)]));
        assert_eq!(line("a.log", "01-02 03:04:05.678  123  456 E Tag: no"), told_as(&[("01-02 03:04:05.678  123  456", Comment), ("E Tag: no", Tag)]));
        assert_eq!(line("a.log", "warning: x"), told_as(&[("warning", Number)]));
        assert_eq!(line("a.log", "Everything is well"), []);
    }

    #[test]
    fn a_change_is_read_again_only_until_the_lines_come_out_as_they_were() {
        let mut lines: Vec<String> = (0..500).map(|n| format!("let x{n} = {n};")).collect();
        let mut paint = Paint::of("a.js", &lines);
        paint.read_to(&lines, 500);
        assert_eq!(paint.known, 500);
        // A line typed on: nothing under it changes.
        lines[10] = "let y = 1;".into();
        paint.spliced(10, 10, 1);
        assert_eq!((paint.known, paint.again), (11, Some((11, 500))));
        paint.read_to(&lines, 12);
        assert_eq!((paint.known, paint.again), (500, None), "one line read, and the rest stand");
        // A comment opened there takes in all that follows, until closed.
        lines[10] = "/* let y = 1;".into();
        paint.spliced(10, 10, 1);
        paint.read_to(&lines, 40);
        assert_eq!((paint.known, paint.again), (40, Some((40, 500))), "read no further than asked, and those read are not as they were");
        assert_eq!(paint.tints(&lines, 30), [(lines[30].len(), Comment)]);
        lines.splice(20..=20, ["*/".to_string(), "a".to_string(), "b".to_string()]);
        paint.spliced(20, 20, 3);
        paint.read_to(&lines, 502);
        assert_eq!((paint.known, lines.len()), (502, 502));
        let mut fresh = Paint::of("a.js", &lines);
        fresh.read_to(&lines, 502);
        assert_eq!(paint.states[..502], fresh.states[..502], "as if read from the start");
        // Lines taken away, and the end of the text with them.
        lines.truncate(15);
        lines[14].clear();
        paint.spliced(14, 501, 1);
        paint.read_to(&lines, 15);
        let mut fresh = Paint::of("a.js", &lines);
        fresh.read_to(&lines, 15);
        assert_eq!((paint.known, &paint.states[..15]), (15, &fresh.states[..15]));
    }

    #[test]
    fn any_text_is_read_whole_in_every_language() {
        // Marks left open, letters of more than one byte, and marks at the
        // end of the line: nothing is read past, and every stretch ends
        // where a character does.
        let odd = ["", "\\", "\"\\", "'", "é\"é\\é", "${", "$", "中文=\"中", "<", "<a é='", "&é", "&", "<<", "<<-", "- ", "[a](", "`", "L;", ":", "'é", "'\\''", "#", "@é", "--[[", "/*", "E ", "0x", "-", "\t\t", "é: é", ": "];
        let names = [
            "a.sh", "a.prop", "fstab", "a.rc", "a.yaml", "a.json", "a.xml", "a.md", "a.log", "a.smali", "a.c", "a.js", "a.css", "a.rs", "a.go", "a.py", "a.lua",
            "a.sql", "updater-script", "a.te", "a.mk",
        ];
        // Two of them side by side, then lines of any of them, picked by a
        // generator that always picks the same.
        let pairs = odd.iter().flat_map(|a| odd.iter().map(move |b| vec![format!("{a}{b}"), b.to_string(), a.to_string()]));
        let mut seed = 7u32;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        let more = ["a", " ", "名", "}", "\"", "-->", "*/", "]]>", "EOF", "?>", "=", "fn", "9", "é", "//", "--", ">", ")"];
        let any: Vec<Vec<String>> = (0..400)
            .map(|_| (0..4).map(|_| (0..pick(9)).map(|_| if pick(2) == 0 { odd[pick(odd.len())] } else { more[pick(more.len())] }).collect()).collect())
            .collect();
        let texts: Vec<Vec<String>> = pairs.chain(any).collect();
        for name in names {
            for lines in &texts {
                let mut paint = Paint::of(name, lines);
                assert_ne!(paint.syntax, Syntax::Plain, "{name}");
                paint.read_to(lines, lines.len());
                for (n, line) in lines.iter().enumerate() {
                    let tints = paint.tints(lines, n);
                    for (end, _) in &tints {
                        assert!(line.is_char_boundary(*end), "{name}: {line:?} to {end}");
                    }
                    assert!(tints.is_sorted_by(|a, b| a.0 < b.0), "{name}: {line:?} in {tints:?}");
                }
            }
        }
    }

    #[test]
    fn a_long_line_and_a_large_file_are_left_plain() {
        let lines = vec!["\"".repeat(MOST_LINE + 1), "let x = 1".to_string()];
        let mut paint = Paint::of("a.js", &lines);
        paint.read_to(&lines, 2);
        assert_eq!(paint.tints(&lines, 0), []);
        assert_eq!(paint.tints(&lines, 1), [(3, Tint::Word), (8, Tint::Plain), (9, Tint::Number)], "the line after it is read as ever");
        let large = vec!["x".repeat(MOST_BYTES), "let".to_string()];
        assert_eq!(Paint::of("a.js", &large).syntax, Syntax::Plain);
    }
}
