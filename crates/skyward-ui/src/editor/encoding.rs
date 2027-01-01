//! The encodings the editor reads and writes files in: which one a file is
//! in, told by the mark it starts with or by what its bytes make, and the
//! bytes that make nothing in it kept, each as a character that stands for
//! it, so that a file is written back with every byte it held.

use encoding_rs::EncoderResult;
use std::borrow::Cow;

/// The characters that stand for the bytes of a file its encoding makes
/// nothing of, counted from this one for the byte 0: a private range no
/// text is written in.
pub(super) const STRAY: u32 = 0xef00;

/// The mark a file of UTF-8 may start with, and those one of UTF-16 does.
const UTF8_MARK: &[u8] = b"\xef\xbb\xbf";
const LE_MARK: &[u8] = b"\xff\xfe";
const BE_MARK: &[u8] = b"\xfe\xff";

/// An encoding a file's text is kept in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// UTF-8 after the mark that says so.
    Utf8Marked,
    Utf16Le,
    Utf16Be,
    /// Simplified Chinese; GBK and GB2312 are parts of it.
    Gb18030,
    /// Traditional Chinese.
    Big5,
    /// Japanese.
    ShiftJis,
    /// Korean.
    EucKr,
    /// Western European.
    Windows1252,
    /// Cyrillic.
    Windows1251,
}

/// The encoding and the line endings a file is written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    /// Its lines end in CR LF, as Windows ends them, and not in LF alone.
    pub crlf: bool,
}

/// The text a file's bytes make, and whether some of them made none.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Read {
    pub text: String,
    pub strays: bool,
}

/// The byte a character stands for, where the file held it outside text.
pub(super) fn stray(ch: char) -> Option<u8> {
    (ch as u32).checked_sub(STRAY).and_then(|n| u8::try_from(n).ok())
}

/// The character that stands for `byte`.
fn stands_for(byte: u8) -> char {
    char::from_u32(STRAY + u32::from(byte)).expect("the private range holds characters")
}

/// The text of a file as it is read, a stretch of it at a time.
#[derive(Default)]
struct Reading {
    text: String,
    strays: bool,
    /// The text itself holds characters that stand for bytes.
    genuine: bool,
}

impl Reading {
    fn text(&mut self, text: &str) {
        self.genuine |= text.chars().any(|ch| stray(ch).is_some());
        self.text.push_str(text);
    }

    fn stray(&mut self, bytes: &[u8]) {
        self.strays |= !bytes.is_empty();
        self.text.extend(bytes.iter().map(|&b| stands_for(b)));
    }

    /// The text read; none for what is no text file: it holds a zero, or
    /// holds those characters as well as bytes they would stand for.
    fn done(self) -> Option<Read> {
        let whole = !self.text.contains('\0') && !(self.strays && self.genuine);
        whole.then_some(Read { text: self.text, strays: self.strays })
    }
}

/// The encoding the file that holds `bytes` is in, and its text; none if
/// what it holds is not text.
pub(super) fn read(bytes: &[u8]) -> Option<(Encoding, Read)> {
    let encoding = Encoding::of(bytes);
    Some((encoding, encoding.read(bytes)?))
}

impl Encoding {
    pub const ALL: [Encoding; 10] = [
        Encoding::Utf8,
        Encoding::Utf8Marked,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Gb18030,
        Encoding::Big5,
        Encoding::ShiftJis,
        Encoding::EucKr,
        Encoding::Windows1252,
        Encoding::Windows1251,
    ];

    /// Its name, which is the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Marked => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Gb18030 => "GB18030 / GBK",
            Encoding::Big5 => "Big5",
            Encoding::ShiftJis => "Shift_JIS",
            Encoding::EucKr => "EUC-KR",
            Encoding::Windows1252 => "Windows-1252",
            Encoding::Windows1251 => "Windows-1251",
        }
    }

    /// Its name where there is little room: of the two most know it by, the
    /// shorter.
    pub fn short(self) -> &'static str {
        match self {
            Encoding::Gb18030 => "GBK",
            _ => self.name(),
        }
    }

    /// The table its bytes are read by; none for those of Unicode.
    fn table(self) -> Option<&'static encoding_rs::Encoding> {
        Some(match self {
            Encoding::Utf8 | Encoding::Utf8Marked | Encoding::Utf16Le | Encoding::Utf16Be => return None,
            Encoding::Gb18030 => encoding_rs::GB18030,
            Encoding::Big5 => encoding_rs::BIG5,
            Encoding::ShiftJis => encoding_rs::SHIFT_JIS,
            Encoding::EucKr => encoding_rs::EUC_KR,
            Encoding::Windows1252 => encoding_rs::WINDOWS_1252,
            Encoding::Windows1251 => encoding_rs::WINDOWS_1251,
        })
    }

    /// The encoding `bytes` are most likely in: the one their mark says, or
    /// UTF-8 if they are it or little of them is not, or the one of the
    /// others they make sense in.
    fn of(bytes: &[u8]) -> Encoding {
        if bytes.starts_with(UTF8_MARK) {
            return Encoding::Utf8Marked;
        }
        if bytes.starts_with(LE_MARK) && bytes.len().is_multiple_of(2) {
            return Encoding::Utf16Le;
        }
        if bytes.starts_with(BE_MARK) && bytes.len().is_multiple_of(2) {
            return Encoding::Utf16Be;
        }
        let (mut good, mut bad) = (0, 0);
        for chunk in bytes.utf8_chunks() {
            good += chunk.valid().chars().filter(|ch| !ch.is_ascii()).count();
            bad += chunk.invalid().len();
        }
        if bad == 0 || good >= bad || bytes.contains(&0) {
            return Encoding::Utf8;
        }
        let guesses = [Encoding::ShiftJis, Encoding::Gb18030, Encoding::Big5, Encoding::Windows1251, Encoding::Windows1252];
        guesses.into_iter().find(|guess| guess.makes_sense_of(bytes)).unwrap_or(Encoding::Utf8)
    }

    /// Whether `bytes`, read as this encoding, make text as it is written in
    /// the languages the encoding is for.
    fn makes_sense_of(self, bytes: &[u8]) -> bool {
        let Some(Read { text, strays: false }) = self.read(bytes) else { return false };
        let odd: Vec<char> = text.chars().filter(|ch| !ch.is_ascii()).collect();
        let share = |of: &dyn Fn(char) -> bool| odd.iter().filter(|&&ch| of(ch)).count() as f32 / odd.len().max(1) as f32;
        let beside = text.chars().zip(text.chars().skip(1)).filter(|(a, b)| !a.is_ascii() && !b.is_ascii()).count();
        let han = |ch: char| matches!(ch, '\u{4e00}'..='\u{9fff}' | '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ff5e}' | '\u{2010}'..='\u{2026}');
        match self {
            // Kana stand among the characters of any Japanese text, and
            // Chinese read as Japanese makes the narrow ones.
            Encoding::ShiftJis => share(&|ch| matches!(ch, '\u{3040}'..='\u{30ff}')) >= 0.2 && share(&|ch| matches!(ch, '\u{ff61}'..='\u{ff9f}')) < 0.1,
            // The characters in use stand in the part of its table where
            // both bytes are high; those of Big5 do not.
            Encoding::Gb18030 => {
                let (mut high, mut pairs, mut at) = (0, 0, 0);
                while at < bytes.len() {
                    if bytes[at] < 0x80 {
                        at += 1;
                        continue;
                    }
                    pairs += 1;
                    high += usize::from(bytes[at] >= 0xa1 && bytes.get(at + 1).is_some_and(|&b| b >= 0xa1));
                    at += 2;
                }
                share(&han) >= 0.9 && high * 10 >= pairs * 7
            }
            Encoding::Big5 => share(&han) >= 0.9,
            // Words of these letters alone, small ones for the most part.
            Encoding::Windows1251 => beside * 2 >= odd.len() && share(&|ch| matches!(ch, '\u{400}'..='\u{4ff}')) >= 0.9 && share(&|ch| matches!(ch, 'а'..='я' | 'ё' | 'і' | 'ї' | 'є')) >= 0.6,
            // Letters with accents, few of them side by side.
            Encoding::Windows1252 => odd.len() >= 3 && share(&char::is_alphabetic) >= 0.8 && beside * 5 <= odd.len(),
            Encoding::Utf8 | Encoding::Utf8Marked | Encoding::Utf16Le | Encoding::Utf16Be | Encoding::EucKr => false,
        }
    }

    /// The text `bytes` make in this encoding, without the mark they start
    /// with; none if they make no text.
    pub(super) fn read(self, bytes: &[u8]) -> Option<Read> {
        let mut reading = Reading::default();
        match (self, self.table()) {
            (_, Some(table)) if self.writes_back(bytes) => reading.text(&table.decode_without_bom_handling(bytes).0),
            // Some bytes make no character, or one that is written as
            // others: those are kept as bytes, for the file to be written as
            // it was. No character has the byte of a line break in it.
            (_, Some(table)) => {
                for line in bytes.split_inclusive(|&b| b == b'\n') {
                    if self.writes_back(line) {
                        reading.text(&table.decode_without_bom_handling(line).0);
                        continue;
                    }
                    let mut at = 0;
                    while at < line.len() {
                        let first = |n: usize| Some((n, table.decode_without_bom_handling_and_without_replacement(line.get(at..at + n)?)?));
                        let (n, text) = [1, 2, 4].into_iter().find_map(first).unwrap_or((1, Cow::Borrowed("")));
                        let one = &line[at..at + n];
                        if self.writes_back(one) { reading.text(&text) } else { reading.stray(one) }
                        at += n;
                    }
                }
            }
            (Encoding::Utf16Le | Encoding::Utf16Be, None) => {
                let (mark, unit): (_, fn([u8; 2]) -> u16) = if self == Encoding::Utf16Le { (LE_MARK, u16::from_le_bytes) } else { (BE_MARK, u16::from_be_bytes) };
                let (pairs, odd) = bytes.strip_prefix(mark).unwrap_or(bytes).as_chunks::<2>();
                let mut buf = [0u8; 4];
                let mut at = 0;
                for ch in char::decode_utf16(pairs.iter().map(|&pair| unit(pair))) {
                    match ch {
                        Ok(ch) => {
                            reading.text(ch.encode_utf8(&mut buf));
                            at += ch.len_utf16();
                        }
                        Err(_) => {
                            reading.stray(&pairs[at]);
                            at += 1;
                        }
                    }
                }
                reading.stray(odd);
            }
            _ => {
                let bytes = if self == Encoding::Utf8Marked { bytes.strip_prefix(UTF8_MARK).unwrap_or(bytes) } else { bytes };
                for chunk in bytes.utf8_chunks() {
                    reading.text(chunk.valid());
                    reading.stray(chunk.invalid());
                }
            }
        }
        reading.done()
    }

    /// Whether `bytes` are characters of the encoding's table, each of which
    /// is written as the bytes it was read from.
    fn writes_back(self, bytes: &[u8]) -> bool {
        let read = self.table().and_then(|table| table.decode_without_bom_handling_and_without_replacement(bytes));
        let mut back = Vec::with_capacity(bytes.len());
        read.is_some_and(|text| self.put(&text, &mut back).is_ok()) && back == bytes
    }

    /// `text` as the bytes of a file, after the mark the encoding has; with
    /// `strays`, the characters that stand for bytes as those bytes. Or the
    /// first character of it the encoding has nothing for.
    pub(super) fn write(self, text: &str, strays: bool) -> Result<Vec<u8>, char> {
        let mut out = match self {
            Encoding::Utf8Marked => UTF8_MARK.to_vec(),
            Encoding::Utf16Le => LE_MARK.to_vec(),
            Encoding::Utf16Be => BE_MARK.to_vec(),
            _ => Vec::new(),
        };
        out.reserve(text.len());
        let mut rest = text;
        while !rest.is_empty() {
            let end = if strays { rest.find(|ch| stray(ch).is_some()).unwrap_or(rest.len()) } else { rest.len() };
            let (now, after) = rest.split_at(end);
            self.put(now, &mut out)?;
            let mut chars = after.chars();
            out.extend(chars.next().and_then(stray));
            rest = chars.as_str();
        }
        Ok(out)
    }

    fn put(self, text: &str, out: &mut Vec<u8>) -> Result<(), char> {
        match (self, self.table()) {
            (_, Some(table)) => {
                let mut encoder = table.new_encoder();
                let mut at = 0;
                loop {
                    out.reserve(encoder.max_buffer_length_from_utf8_without_replacement(text.len() - at).unwrap_or(4096));
                    let (told, read) = encoder.encode_from_utf8_to_vec_without_replacement(&text[at..], out, true);
                    at += read;
                    match told {
                        EncoderResult::InputEmpty => return Ok(()),
                        EncoderResult::OutputFull => {}
                        EncoderResult::Unmappable(ch) => return Err(ch),
                    }
                }
            }
            (Encoding::Utf16Le, None) => out.extend(text.encode_utf16().flat_map(u16::to_le_bytes)),
            (Encoding::Utf16Be, None) => out.extend(text.encode_utf16().flat_map(u16::to_be_bytes)),
            _ => out.extend_from_slice(text.as_bytes()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Texts the typeface has no glyphs for, written in bytes for the test
    /// that looks for such not to find them here.
    const KOREAN: &str = utf8(b"# \xec\x84\xa4\xec\xa0\x95 \xed\x8c\x8c\xec\x9d\xbc.\n");
    const FACE: &str = utf8(b"a=\xe4\xb8\xad\xe6\x96\x87 \xc3\xa9 \xf0\x9f\x98\x80\n");

    const fn utf8(bytes: &[u8]) -> &str {
        match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => panic!("the bytes are UTF-8"),
        }
    }

    const SAMPLES: [(Encoding, &str); 10] = [
        (Encoding::Utf8, "a=中文 é\n"),
        (Encoding::Utf8Marked, "a=中文 é\n"),
        (Encoding::Utf16Le, FACE),
        (Encoding::Utf16Be, FACE),
        (Encoding::Gb18030, "# 这是一个配置文件，用来设置系统。\nname=名称\n"),
        (Encoding::Big5, "# 這是一個設定檔，用來設定系統。\nname=名稱\n"),
        (Encoding::ShiftJis, "# これは設定ファイルです。\nname=名前\n"),
        (Encoding::EucKr, KOREAN),
        (Encoding::Windows1252, "# Prüfung für Größe, café, señor\n"),
        (Encoding::Windows1251, "# Это файл настроек системы\nname=имя\n"),
    ];

    #[test]
    fn a_file_is_read_in_the_encoding_it_is_in_and_written_back_as_it_was() {
        for (encoding, text) in SAMPLES {
            let bytes = encoding.write(text, false).expect("the encoding has the characters");
            assert_eq!(encoding.read(&bytes), Some(Read { text: text.into(), strays: false }), "{encoding:?}");
            // Korean reads as Chinese does, and is left to be told.
            if encoding != Encoding::EucKr {
                assert_eq!(Encoding::of(&bytes), encoding, "{text:?}");
            }
        }
        assert_eq!(Encoding::of(b"plain"), Encoding::Utf8);
        assert_eq!(Encoding::of(b""), Encoding::Utf8);
    }

    #[test]
    fn every_byte_a_file_held_is_written_back_whatever_it_is_read_as() {
        let mut bytes: Vec<u8> = (1..=255).collect();
        bytes.extend(b"\xe4\xb8\xad\xff\xd8\x00\x00".iter().filter(|&&b| b != 0));
        bytes.extend((1..=255u8).rev());
        for encoding in Encoding::ALL {
            // What a mark is put before gains it.
            let Some(read) = encoding.read(&bytes) else {
                assert_eq!(encoding, Encoding::Utf16Be, "a pair of the bytes is a character that stands for one");
                continue;
            };
            let back = encoding.write(&read.text, read.strays).unwrap_or_else(|ch| panic!("{encoding:?} has nothing for {ch:?}"));
            let back = [UTF8_MARK, LE_MARK, BE_MARK].iter().find_map(|mark| back.strip_prefix(*mark)).unwrap_or(&back);
            assert_eq!(back, bytes, "{encoding:?}");
        }
        let lone = b"\xff\xfea\x00\x00\xd8b\x00";
        let (encoding, read) = super::read(lone).expect("half a character is told of, and not given up on");
        assert_eq!((encoding, read.strays), (Encoding::Utf16Le, true));
        assert_eq!(encoding.write(&read.text, true).unwrap(), lone);
    }

    #[test]
    fn a_short_name_is_part_of_the_whole() {
        for encoding in Encoding::ALL {
            assert!(encoding.name().contains(encoding.short()), "{encoding:?}");
            assert!(encoding.short().len() <= "Windows-1252".len(), "{encoding:?} fits beside a path");
        }
    }

    #[test]
    fn a_text_in_utf_8_with_a_byte_astray_is_still_utf_8() {
        let astray = ["名称=中文\nx=".as_bytes(), b"\xe9\n"].concat();
        let (encoding, read) = super::read(&astray).expect("it is text");
        assert_eq!((encoding, read.strays), (Encoding::Utf8, true));
        assert_eq!(super::read(b"caf\xe9\n").map(|(encoding, read)| (encoding, read.strays)), Some((Encoding::Utf8, true)), "one byte tells too little");
    }

    #[test]
    fn a_character_the_encoding_has_nothing_for_is_told() {
        assert_eq!(Encoding::Windows1252.write("aé中", false), Err('中'));
        assert_eq!(Encoding::Big5.write(&FACE.replace('é', "e"), false), Err('\u{1f600}'));
        assert!(Encoding::Gb18030.write(FACE, false).is_ok(), "all of Unicode is in it");
    }

    #[test]
    fn what_holds_a_zero_is_no_text() {
        assert_eq!(super::read(b"\x7fELF\x02\x01\x01\0"), None);
        assert_eq!(super::read(b"\xff\xfe\0\0"), None);
        assert_eq!(super::read(b"\xff\xfea\0b\0").map(|(encoding, read)| (encoding, read.text)), Some((Encoding::Utf16Le, "ab".to_string())));
    }
}
