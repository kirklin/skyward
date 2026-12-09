//! What a module and the recovery say to each other.
//!
//! A module talks over one socket, handed to it as a file descriptor named
//! in its environment, and one message is one `send`: the boundary of a
//! message is kept by the socket, so nothing has to be parsed out of a
//! stream and no line may be mistaken for another. Everything that used to
//! be a file under `in/` or `out/` is a message here — a line of words, a
//! page, an ask, an answer, an event.
//!
//! Pixels never travel this way. Both sides map one buffer that holds two
//! frames, and a module draws into the frame it is not showing and then
//! says which rectangle of it changed. A frame therefore costs a message of
//! twenty-four bytes, and a redrawn line costs a rectangle, not a screen.

use serde::{Deserialize, Serialize};

/// The variable naming the socket a module talks over.
pub const SOCKET_ENV: &str = "SKYWARD_SOCKET";

/// The variable naming the buffer frames are drawn into.
pub const FRAME_ENV: &str = "SKYWARD_FRAME";

/// The variable saying how wide, in pixels, the panel is.
pub const WIDTH_ENV: &str = "SKYWARD_WIDTH";

/// The variable saying how tall, in pixels, the panel is.
pub const HEIGHT_ENV: &str = "SKYWARD_HEIGHT";

/// The variable saying how many frames a second the page will show, when
/// the module declared a rate. Zero or absent means every drawn frame is
/// shown.
pub const FPS_ENV: &str = "SKYWARD_FPS";

/// The most a single message may hold. A page of the largest size a page may
/// be is well inside it; anything larger is a module's mistake rather than
/// something to carry.
pub const MOST_MESSAGE: usize = 1 << 20;

/// The mark at the front of the frame buffer, so that a buffer that is not
/// one is not drawn into.
pub const FRAME_MAGIC: [u8; 8] = *b"SKYFRAME";

/// Where the frames begin: the header, then three frames of the same size.
pub const FRAME_HEAD: usize = 64;

/// How many frames the buffer holds. Two, so that a module draws the next
/// while the one before it is being read.
pub const FRAME_SLOTS: usize = 2;

/// A rectangle of a frame, in pixels from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    /// The whole of a panel this size.
    pub fn whole(width: u32, height: u32) -> Self {
        Self { x: 0, y: 0, w: width, h: height }
    }

    /// Whether this is the whole of a panel this size, which needs no
    /// drawing over what was there before.
    pub fn is_whole(&self, width: u32, height: u32) -> bool {
        self.x == 0 && self.y == 0 && self.w == width && self.h == height
    }

    /// Whether it lies inside a panel this size at all.
    pub fn fits(&self, width: u32, height: u32) -> bool {
        self.w > 0
            && self.h > 0
            && self.x.checked_add(self.w).is_some_and(|right| right <= width)
            && self.y.checked_add(self.h).is_some_and(|down| down <= height)
    }
}

/// The size of the frames a module draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
}

impl Shape {
    /// How many bytes one row of a frame takes: four to a pixel, red first.
    pub fn stride(&self) -> usize {
        self.width as usize * 4
    }

    /// How many bytes one frame takes.
    pub fn slot(&self) -> usize {
        self.stride() * self.height as usize
    }

    /// How many bytes the whole buffer takes, header and both frames.
    pub fn total(&self) -> usize {
        FRAME_HEAD + FRAME_SLOTS * self.slot()
    }
}

/// Whether a rectangle of this shape is drawn from `pixels` without running
/// off its end, which a module that miscounted would.
pub fn fits_in(pixels: &[u8], shape: Shape, rect: Rect) -> bool {
    rect.fits(shape.width, shape.height) && shape.stride() * rect.h as usize <= pixels.len()
}

/// Write the header of a frame buffer: what it is, how large its frames are,
/// and that neither has been drawn yet.
pub fn write_head(head: &mut [u8], shape: Shape) {
    head[..8].copy_from_slice(&FRAME_MAGIC);
    head[8..12].copy_from_slice(&shape.width.to_le_bytes());
    head[12..16].copy_from_slice(&shape.height.to_le_bytes());
    head[16..24].fill(0);
    head[24..32].fill(0);
}

/// What a buffer says its frames are, or none when it is not one.
pub fn read_shape(head: &[u8]) -> Option<Shape> {
    if head.len() < FRAME_HEAD || head[..8] != FRAME_MAGIC {
        return None;
    }
    let width = u32::from_le_bytes(head[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(head[12..16].try_into().ok()?);
    match width > 0 && height > 0 {
        true => Some(Shape { width, height }),
        false => None,
    }
}

/// How many frames have been finished in this buffer.
pub fn seq_of(head: &[u8]) -> u64 {
    u64::from_le_bytes(head[16..24].try_into().unwrap_or_default())
}

/// Say that one more frame is finished, so that whoever reads takes the one
/// that is not being drawn into.
pub fn set_seq(head: &mut [u8], seq: u64) {
    head[16..24].copy_from_slice(&seq.to_le_bytes());
}

/// How many frames have been taken by whoever reads them. A module that is
/// far ahead of this one is drawing frames nobody looked at.
pub fn consumed_of(head: &[u8]) -> u64 {
    u64::from_le_bytes(head[24..32].try_into().unwrap_or_default())
}

/// Say that frames up to `seq` have been taken.
pub fn set_consumed(head: &mut [u8], seq: u64) {
    head[24..32].copy_from_slice(&seq.to_le_bytes());
}

/// Which of the frames a module about to finish the `seq`-th frame draws
/// into, and which of them whoever reads takes it from.
pub fn slot_of(seq: u64) -> usize {
    (seq as usize) % FRAME_SLOTS
}

/// One thing said over the socket.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Words for whoever is looking at the module's page.
    Log(String),
    /// What the module's page holds, laid out in the recovery's own rows.
    Page(crate::page::Page),
    /// A frame has been drawn: which one, and which part of it changed.
    Frame { seq: u64, rect: Rect },
    /// A service of the recovery's own, asked for by name.
    Request { id: u32, service: String, ask: String },
    /// Another module, asked to run and say what it prints.
    Call { id: u32, module: String, args: Vec<String> },
    /// Something said on a topic, for the modules listening to it.
    Publish { topic: String, line: String },
    /// What came of an ask, by the number the ask was given.
    Answer { id: u32, ok: bool, text: String },
    /// A touch, a key or a line typed, as the words a module reads.
    Event(String),
    /// Something said on a topic this module listens to.
    Bus { topic: String, line: String },
    /// Stop of your own accord: what was opened is to be closed.
    Stop,
}

/// The byte that says which of these a message is.
const LOG: u8 = 1;
const PAGE: u8 = 2;
const FRAME: u8 = 3;
const REQUEST: u8 = 4;
const CALL: u8 = 5;
const PUBLISH: u8 = 6;
const ANSWER: u8 = 7;
const EVENT: u8 = 8;
const BUS: u8 = 9;
const STOP: u8 = 10;

fn put_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn take_str(body: &[u8], at: &mut usize) -> Option<String> {
    let end = *at + 4;
    let len = u32::from_le_bytes(body.get(*at..end)?.try_into().ok()?) as usize;
    let from = end;
    let to = from.checked_add(len)?;
    let text = std::str::from_utf8(body.get(from..to)?).ok()?.to_string();
    *at = to;
    Some(text)
}

fn take_u32(body: &[u8], at: &mut usize) -> Option<u32> {
    let end = *at + 4;
    let value = u32::from_le_bytes(body.get(*at..end)?.try_into().ok()?);
    *at = end;
    Some(value)
}

impl Message {
    /// The bytes to send: one byte saying what it is, then what it holds.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Self::Log(line) => {
                out.push(LOG);
                out.extend_from_slice(line.as_bytes());
            }
            Self::Page(page) => {
                out.push(PAGE);
                out.extend_from_slice(page.to_json().as_bytes());
            }
            Self::Frame { seq, rect } => {
                out.push(FRAME);
                out.extend_from_slice(&seq.to_le_bytes());
                for part in [rect.x, rect.y, rect.w, rect.h] {
                    out.extend_from_slice(&part.to_le_bytes());
                }
            }
            Self::Request { id, service, ask } => {
                out.push(REQUEST);
                out.extend_from_slice(&id.to_le_bytes());
                put_str(&mut out, service);
                put_str(&mut out, ask);
            }
            Self::Call { id, module, args } => {
                out.push(CALL);
                out.extend_from_slice(&id.to_le_bytes());
                put_str(&mut out, module);
                out.extend_from_slice(&(args.len() as u32).to_le_bytes());
                for arg in args {
                    put_str(&mut out, arg);
                }
            }
            Self::Publish { topic, line } => {
                out.push(PUBLISH);
                put_str(&mut out, topic);
                put_str(&mut out, line);
            }
            Self::Answer { id, ok, text } => {
                out.push(ANSWER);
                out.extend_from_slice(&id.to_le_bytes());
                out.push(u8::from(*ok));
                put_str(&mut out, text);
            }
            Self::Event(line) => {
                out.push(EVENT);
                out.extend_from_slice(line.as_bytes());
            }
            Self::Bus { topic, line } => {
                out.push(BUS);
                put_str(&mut out, topic);
                put_str(&mut out, line);
            }
            Self::Stop => out.push(STOP),
        }
        out
    }

    /// What was sent, or none when the bytes are not a message this side
    /// knows: a module built against a later interface says things an older
    /// recovery does not read, and those are dropped rather than guessed at.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&kind, body) = bytes.split_first()?;
        let mut at = 0usize;
        match kind {
            LOG => Some(Self::Log(std::str::from_utf8(body).ok()?.to_string())),
            PAGE => Some(Self::Page(crate::page::Page::parse(std::str::from_utf8(body).ok()?).ok()?)),
            FRAME => {
                let seq = u64::from_le_bytes(body.get(..8)?.try_into().ok()?);
                let rect = Rect {
                    x: u32::from_le_bytes(body.get(8..12)?.try_into().ok()?),
                    y: u32::from_le_bytes(body.get(12..16)?.try_into().ok()?),
                    w: u32::from_le_bytes(body.get(16..20)?.try_into().ok()?),
                    h: u32::from_le_bytes(body.get(20..24)?.try_into().ok()?),
                };
                Some(Self::Frame { seq, rect })
            }
            REQUEST => {
                let id = take_u32(body, &mut at)?;
                let service = take_str(body, &mut at)?;
                let ask = take_str(body, &mut at)?;
                Some(Self::Request { id, service, ask })
            }
            CALL => {
                let id = take_u32(body, &mut at)?;
                let module = take_str(body, &mut at)?;
                let count = take_u32(body, &mut at)? as usize;
                let mut args = Vec::with_capacity(count.min(64));
                for _ in 0..count {
                    args.push(take_str(body, &mut at)?);
                }
                Some(Self::Call { id, module, args })
            }
            PUBLISH => {
                let topic = take_str(body, &mut at)?;
                let line = take_str(body, &mut at)?;
                Some(Self::Publish { topic, line })
            }
            ANSWER => {
                let id = take_u32(body, &mut at)?;
                let ok = *body.get(at)? != 0;
                at += 1;
                let text = take_str(body, &mut at)?;
                Some(Self::Answer { id, ok, text })
            }
            EVENT => Some(Self::Event(std::str::from_utf8(body).ok()?.to_string())),
            BUS => {
                let topic = take_str(body, &mut at)?;
                let line = take_str(body, &mut at)?;
                Some(Self::Bus { topic, line })
            }
            STOP => Some(Self::Stop),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(message: Message) -> Message {
        Message::decode(&message.encode()).expect("what was written is read back")
    }

    #[test]
    fn words_survive_the_socket() {
        assert_eq!(round(Message::Log("hello 世界".into())), Message::Log("hello 世界".into()));
        assert_eq!(round(Message::Event("touch 10 20 1".into())), Message::Event("touch 10 20 1".into()));
        assert_eq!(round(Message::Stop), Message::Stop);
    }

    #[test]
    fn an_ask_keeps_its_number_and_its_words() {
        let asked = Message::Request { id: 7, service: "host.time".into(), ask: "".into() };
        assert_eq!(round(asked.clone()), asked);
        let answered = Message::Answer { id: 7, ok: false, text: "not yours".into() };
        assert_eq!(round(answered.clone()), answered);
    }

    #[test]
    fn a_call_keeps_every_word_it_was_given() {
        let call = Message::Call { id: 1, module: "download".into(), args: vec!["a".into(), "".into(), "c".into()] };
        assert_eq!(round(call.clone()), call);
    }

    #[test]
    fn a_frame_says_which_one_and_how_much() {
        let frame = Message::Frame { seq: 42, rect: Rect { x: 0, y: 10, w: 1200, h: 80 } };
        assert_eq!(round(frame.clone()), frame);
        assert!(frame.encode().len() <= 32, "a frame is a handful of bytes, not a screen");
    }

    #[test]
    fn a_message_from_a_later_interface_is_dropped_rather_than_guessed_at() {
        assert_eq!(Message::decode(&[200, 1, 2, 3]), None);
        assert_eq!(Message::decode(&[]), None);
        assert_eq!(Message::decode(&[FRAME, 0, 0]), None, "a frame that is cut short is not a frame");
    }

    #[test]
    fn a_rectangle_is_inside_only_when_all_of_it_is() {
        let (w, h) = (1200, 2670);
        assert!(Rect::whole(w, h).is_whole(w, h));
        assert!(Rect { x: 0, y: 2660, w: 1200, h: 10 }.fits(w, h));
        assert!(!Rect { x: 0, y: 2661, w: 1200, h: 10 }.fits(w, h), "a rectangle reaching past the bottom is outside");
        assert!(!Rect { x: 1199, y: 0, w: 2, h: 1 }.fits(w, h));
        assert!(!Rect { x: 0, y: 0, w: 0, h: 10 }.fits(w, h), "nothing to draw is not a rectangle");
        assert!(!Rect { x: u32::MAX, y: 0, w: 2, h: 1 }.fits(w, h), "a rectangle that would wrap is outside");
    }

    #[test]
    fn a_buffer_says_what_it_holds_and_how_far_it_has_come() {
        let shape = Shape { width: 4, height: 2 };
        assert_eq!(shape.stride(), 16);
        assert_eq!(shape.slot(), 32);
        assert_eq!(shape.total(), FRAME_HEAD + 64);
        let mut head = vec![0u8; FRAME_HEAD];
        write_head(&mut head, shape);
        assert_eq!(read_shape(&head), Some(shape));
        assert_eq!(seq_of(&head), 0);
        set_seq(&mut head, 3);
        set_consumed(&mut head, 1);
        assert_eq!(seq_of(&head), 3);
        assert_eq!(consumed_of(&head), 1);
        assert_eq!(read_shape(&[0u8; FRAME_HEAD]), None, "a buffer with no mark is not one");
    }

    #[test]
    fn the_two_frames_are_taken_in_turn() {
        assert_eq!(slot_of(1), 1);
        assert_eq!(slot_of(2), 0);
        assert_eq!(slot_of(3), 1);
    }
}
