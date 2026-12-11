//! The fingers a touch panel follows, each in a slot of its own as the
//! kernel's multitouch protocol B reports them, told as touches: a finger
//! goes by its slot's number.

use crate::app::Touch;

/// One slot, and the finger the panel follows in it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    /// The contact in the slot, as the panel numbers its contacts; negative
    /// with none.
    contact: i32,
    /// The contact last told of.
    told: i32,
    /// Where the contact is, in the panel's own units.
    at: (i32, i32),
    moved: bool,
}

pub struct Slots {
    slots: Vec<Slot>,
    /// The slot the values arriving belong to.
    current: usize,
}

impl Slots {
    /// As many slots as the panel has, no finger in any.
    pub fn new(count: usize) -> Slots {
        Slots { slots: vec![Slot { contact: -1, told: -1, at: (0, 0), moved: false }; count], current: 0 }
    }

    pub fn count(&self) -> usize {
        self.slots.len()
    }

    /// The values arriving from now on belong to `slot`.
    pub fn select(&mut self, slot: usize) {
        assert!(slot < self.slots.len(), "the panel has {} slots, not a slot {slot}", self.slots.len());
        self.current = slot;
    }

    /// The contact in the slot the values belong to: negative once its
    /// finger has lifted.
    pub fn contact(&mut self, id: i32) {
        self.slots[self.current].contact = id;
    }

    pub fn x(&mut self, x: i32) {
        let slot = &mut self.slots[self.current];
        slot.at.0 = x;
        slot.moved = true;
    }

    pub fn y(&mut self, y: i32) {
        let slot = &mut self.slots[self.current];
        slot.at.1 = y;
        slot.moved = true;
    }

    /// Take every slot as the panel holds it now: the slot its values
    /// belong to, and each slot's contact and where that is.
    pub fn restore(&mut self, current: usize, contacts: &[i32], xs: &[i32], ys: &[i32]) {
        self.select(current);
        for (k, slot) in self.slots.iter_mut().enumerate() {
            slot.contact = contacts[k];
            slot.at = (xs[k], ys[k]);
            slot.moved = true;
        }
    }

    /// Where the contact in `slot` is, in the panel's own units.
    pub fn at(&self, slot: usize) -> (i32, i32) {
        self.slots[slot].at
    }

    /// What the fingers did since the last report, each where `place` puts
    /// the panel's own units on screen. The fingers that lifted come first,
    /// so that one landing as another lifts is not taken for a second finger
    /// beside it; a slot whose contact gave way to another had its finger
    /// lift and another land.
    pub fn report(&mut self, place: impl Fn(i32, i32) -> (f32, f32)) -> Vec<Touch> {
        let lifted = |slot: &Slot| slot.told >= 0 && slot.told != slot.contact;
        let mut out: Vec<Touch> = (0..self.slots.len()).filter(|&k| lifted(&self.slots[k])).map(|k| Touch::Up(k as u32)).collect();
        for (k, slot) in self.slots.iter_mut().enumerate() {
            let (x, y) = place(slot.at.0, slot.at.1);
            if slot.contact >= 0 && slot.told != slot.contact {
                out.push(Touch::Down(k as u32, x, y));
            } else if slot.contact >= 0 && slot.moved {
                out.push(Touch::Move(k as u32, x, y));
            }
            slot.told = slot.contact;
            slot.moved = false;
        }
        out
    }

    /// The panel has gone: every finger told of lifts.
    pub fn lift_all(&mut self) -> Vec<Touch> {
        let mut out = Vec::new();
        for (k, slot) in self.slots.iter_mut().enumerate() {
            if slot.told >= 0 {
                out.push(Touch::Up(k as u32));
            }
            slot.contact = -1;
            slot.told = -1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn halved(x: i32, y: i32) -> (f32, f32) {
        (x as f32 / 2.0, y as f32 / 2.0)
    }

    #[test]
    fn two_fingers_are_told_apart_by_their_slots() {
        let mut slots = Slots::new(10);
        slots.contact(41);
        slots.x(200);
        slots.y(600);
        assert_eq!(slots.report(halved), [Touch::Down(0, 100.0, 300.0)]);
        // The second lands while the first rests.
        slots.select(1);
        slots.contact(42);
        slots.x(800);
        slots.y(640);
        assert_eq!(slots.report(halved), [Touch::Down(1, 400.0, 320.0)], "a finger at rest is not told again");
        // Both move in one report.
        slots.select(0);
        slots.x(204);
        slots.select(1);
        slots.y(644);
        assert_eq!(slots.report(halved), [Touch::Move(0, 102.0, 300.0), Touch::Move(1, 400.0, 322.0)]);
        // The first lifts, the second stays.
        slots.select(0);
        slots.contact(-1);
        assert_eq!(slots.report(halved), [Touch::Up(0)]);
        // The first comes down again, in the slot left free, where it lifted.
        slots.contact(43);
        assert_eq!(slots.report(halved), [Touch::Down(0, 102.0, 300.0)], "a slot keeps the place its last finger left");
        slots.select(1);
        slots.contact(-1);
        slots.select(0);
        slots.contact(-1);
        assert_eq!(slots.report(halved), [Touch::Up(0), Touch::Up(1)]);
        assert!(slots.report(halved).is_empty());
    }

    #[test]
    fn a_finger_lifting_is_told_before_one_landing_in_the_same_report() {
        let mut slots = Slots::new(4);
        slots.select(2);
        slots.contact(7);
        slots.x(100);
        slots.y(100);
        slots.report(halved);
        slots.select(0);
        slots.contact(8);
        slots.x(40);
        slots.y(60);
        slots.select(2);
        slots.contact(-1);
        assert_eq!(slots.report(halved), [Touch::Up(2), Touch::Down(0, 20.0, 30.0)]);
    }

    #[test]
    fn a_contact_giving_way_to_another_in_its_slot_lifts_and_lands() {
        let mut slots = Slots::new(2);
        slots.contact(5);
        slots.x(10);
        slots.y(10);
        slots.report(halved);
        slots.contact(-1);
        slots.contact(6);
        slots.x(90);
        assert_eq!(slots.report(halved), [Touch::Up(0), Touch::Down(0, 45.0, 5.0)]);
    }

    #[test]
    fn the_panels_state_read_back_tells_what_changed_meanwhile() {
        let mut slots = Slots::new(3);
        slots.contact(1);
        slots.x(10);
        slots.y(20);
        slots.select(1);
        slots.contact(2);
        slots.x(30);
        slots.y(40);
        slots.report(halved);
        // Events were dropped: the first finger lifted, the second moved,
        // and a third landed.
        slots.restore(2, &[-1, 2, 3], &[10, 36, 50], &[20, 40, 60]);
        assert_eq!(slots.report(halved), [Touch::Up(0), Touch::Move(1, 18.0, 20.0), Touch::Down(2, 25.0, 30.0)]);
        assert_eq!(slots.at(2), (50, 60));
        assert_eq!(slots.lift_all(), [Touch::Up(1), Touch::Up(2)], "a panel gone lifts the fingers it followed");
        assert!(slots.lift_all().is_empty());
    }
}
