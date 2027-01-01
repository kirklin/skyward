//! What the phone's C library asks of Android's ICU, for a recovery, which
//! has none: `libicu.so` with the three functions behind `wcwidth` and the
//! `isw` ones. Without it no character past ASCII has a width or is
//! printable, and `ls` writes a Chinese name as its bytes in octal.
//!
//! The C library asks these of ASCII too as soon as they are there, so each
//! answers for every character. The numbers are those of ICU's `uchar.h`,
//! which stay as they are from one version to the next.

use unicode_width::UnicodeWidthChar;

/// The general categories told apart here, as `UCharCategory` numbers them.
const UNASSIGNED: i8 = 0;
const UPPERCASE_LETTER: i8 = 1;
const LOWERCASE_LETTER: i8 = 2;
const OTHER_LETTER: i8 = 5;
const NON_SPACING_MARK: i8 = 6;
const DECIMAL_DIGIT_NUMBER: i8 = 9;
const SPACE_SEPARATOR: i8 = 12;
const CONTROL_CHAR: i8 = 15;
const OTHER_SYMBOL: i8 = 27;

/// The properties the C library asks for, as `UProperty` numbers them.
const ALPHABETIC: i32 = 0;
const DEFAULT_IGNORABLE: i32 = 5;
const LOWERCASE: i32 = 22;
const UPPERCASE: i32 = 30;
const WHITE_SPACE: i32 = 31;
const POSIX_ALNUM: i32 = 44;
const POSIX_BLANK: i32 = 45;
const POSIX_GRAPH: i32 = 46;
const POSIX_PRINT: i32 = 47;
const POSIX_XDIGIT: i32 = 48;
const EAST_ASIAN_WIDTH: i32 = 0x1004;

/// How wide a character is, as `UEastAsianWidth` numbers it.
const NEUTRAL: i32 = 0;
const WIDE: i32 = 5;

fn char_of(c: i32) -> Option<char> {
    u32::try_from(c).ok().and_then(char::from_u32)
}

/// Whether `ch` is a blank that parts words on one line.
fn blank(ch: char) -> bool {
    ch == '\t' || (ch.is_whitespace() && !ch.is_control() && !matches!(ch, '\u{2028}' | '\u{2029}'))
}

/// The general category of `c`. Only what the C library tells apart is told
/// apart: what is no letter, digit, space, mark or control is a symbol.
#[unsafe(no_mangle)]
pub extern "C" fn u_charType(c: i32) -> i8 {
    let Some(ch) = char_of(c) else { return UNASSIGNED };
    match ch {
        _ if ch.is_control() => CONTROL_CHAR,
        _ if blank(ch) => SPACE_SEPARATOR,
        _ if ch.width() == Some(0) => NON_SPACING_MARK,
        _ if ch.is_uppercase() => UPPERCASE_LETTER,
        _ if ch.is_lowercase() => LOWERCASE_LETTER,
        _ if ch.is_alphabetic() => OTHER_LETTER,
        _ if ch.is_numeric() => DECIMAL_DIGIT_NUMBER,
        _ => OTHER_SYMBOL,
    }
}

/// Whether `c` has the property `which`; one not known here it has not.
#[unsafe(no_mangle)]
pub extern "C" fn u_hasBinaryProperty(c: i32, which: i32) -> i8 {
    let Some(ch) = char_of(c) else { return 0 };
    let graph = !ch.is_control() && !ch.is_whitespace();
    let has = match which {
        ALPHABETIC => ch.is_alphabetic(),
        LOWERCASE => ch.is_lowercase(),
        UPPERCASE => ch.is_uppercase(),
        WHITE_SPACE => ch.is_whitespace(),
        POSIX_ALNUM => ch.is_alphanumeric(),
        POSIX_BLANK => blank(ch),
        POSIX_GRAPH => graph,
        POSIX_PRINT => graph || (blank(ch) && ch != '\t'),
        POSIX_XDIGIT => ch.is_ascii_hexdigit(),
        DEFAULT_IGNORABLE => !ch.is_control() && ch.width() == Some(0),
        _ => false,
    };
    i8::from(has)
}

/// The value of the property `which` of `c`: how wide it is. The other one
/// the C library asks for, the kind of a Hangul syllable, only matters for
/// what is wide or has no width already.
#[unsafe(no_mangle)]
pub extern "C" fn u_getIntPropertyValue(c: i32, which: i32) -> i32 {
    match which {
        EAST_ASIAN_WIDTH if char_of(c).and_then(char::width).is_some_and(|w| w > 1) => WIDE,
        EAST_ASIAN_WIDTH => NEUTRAL,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(ch: char, which: i32) -> bool {
        u_hasBinaryProperty(ch as i32, which) != 0
    }

    #[test]
    fn a_character_is_wide_where_a_terminal_gives_it_two_columns() {
        let width = |ch: char| u_getIntPropertyValue(ch as i32, EAST_ASIAN_WIDTH);
        for ch in ['资', '料', 'あ', '한', '，', '😀'] {
            assert_eq!(width(ch), WIDE, "{ch}");
            assert!(has(ch, POSIX_PRINT) && !has(ch, DEFAULT_IGNORABLE) && u_charType(ch as i32) != CONTROL_CHAR, "{ch}");
        }
        for ch in ['a', 'é', 'Я', '─', '…'] {
            assert_eq!(width(ch), NEUTRAL, "{ch}");
        }
        assert_eq!(u_charType(0x301), NON_SPACING_MARK, "an accent goes on the character before it");
        assert!(has('\u{200d}', DEFAULT_IGNORABLE));
    }

    #[test]
    fn ascii_is_told_apart_as_the_c_locale_does() {
        for byte in 0..=0x7fu8 {
            let ch = char::from(byte);
            for (which, as_c) in [
                (ALPHABETIC, byte.is_ascii_alphabetic()),
                (LOWERCASE, byte.is_ascii_lowercase()),
                (UPPERCASE, byte.is_ascii_uppercase()),
                (WHITE_SPACE, byte.is_ascii_whitespace() || byte == 0x0b),
                (POSIX_ALNUM, byte.is_ascii_alphanumeric()),
                (POSIX_BLANK, matches!(byte, b' ' | b'\t')),
                (POSIX_GRAPH, byte.is_ascii_graphic()),
                (POSIX_PRINT, byte.is_ascii_graphic() || byte == b' '),
                (POSIX_XDIGIT, byte.is_ascii_hexdigit()),
            ] {
                assert_eq!(has(ch, which), as_c, "property {which} of {byte:#04x}");
            }
            assert_eq!(u_charType(i32::from(byte)) == CONTROL_CHAR, byte.is_ascii_control(), "{byte:#04x}");
        }
    }

    #[test]
    fn what_is_no_character_has_nothing() {
        for c in [-1, 0xd800, 0x110000] {
            assert_eq!((u_charType(c), u_hasBinaryProperty(c, POSIX_PRINT), u_getIntPropertyValue(c, EAST_ASIAN_WIDTH)), (UNASSIGNED, 0, NEUTRAL));
        }
    }
}
