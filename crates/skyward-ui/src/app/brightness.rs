//! The brightness slider's scale. An eye tells two lights apart by how many
//! times brighter one is than the other, so each equal step along the
//! slider multiplies the light by about as much. The scale is the one
//! Android's own slider has, the hybrid log-gamma curve: the square of the
//! place over the slider's left half and an exponential over its right,
//! the halves meeting at a twelfth of the way from the dimmest light to the
//! brightest.

use super::*;

/// The curve's constants, as the hybrid log-gamma standard gives them, and
/// the light at its top, the halves meeting at 1.
const A: f64 = 0.17883277;
const B: f64 = 0.28466892;
const C: f64 = 0.55991073;
const TOP: f64 = 12.0;

/// The brightness the slider sets at `place`, from 0 at its left end to 1
/// at its right: a share of the panel's normal maximum, from
/// [`MIN_BRIGHTNESS`] up.
pub fn brightness_at(place: f32) -> f32 {
    let place = f64::from(place.clamp(0.0, 1.0));
    let light = if place <= 0.5 { (place * 2.0).powi(2) } else { ((place - C) / A).exp() + B };
    let min = f64::from(MIN_BRIGHTNESS);
    (min + (1.0 - min) * (light / TOP).min(1.0)) as f32
}

/// Where the slider stands at `brightness`, a share of the panel's normal
/// maximum: at its left end for any under [`MIN_BRIGHTNESS`].
pub fn slider_place(brightness: f32) -> f32 {
    let min = f64::from(MIN_BRIGHTNESS);
    let light = ((f64::from(brightness) - min) / (1.0 - min)).clamp(0.0, 1.0) * TOP;
    let place = if light <= 1.0 { light.sqrt() / 2.0 } else { A * (light - B).ln() + C };
    place.min(1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_of_the_slider_are_the_floor_and_the_normal_maximum() {
        assert_eq!(brightness_at(0.0), MIN_BRIGHTNESS);
        assert_eq!(brightness_at(1.0), 1.0);
        assert_eq!(slider_place(MIN_BRIGHTNESS), 0.0);
        assert_eq!(slider_place(1.0), 1.0);
        assert_eq!((brightness_at(-0.3), brightness_at(1.7)), (MIN_BRIGHTNESS, 1.0), "a place past an end is that end");
        assert_eq!((slider_place(0.0), slider_place(MIN_BRIGHTNESS / 2.0)), (0.0, 0.0), "a light under the floor stands at the left end");
    }

    #[test]
    fn the_halves_meet_a_twelfth_of_the_way_up() {
        let met = MIN_BRIGHTNESS + (1.0 - MIN_BRIGHTNESS) / 12.0;
        assert!((brightness_at(0.5) - met).abs() < 1e-6);
        let (below, above) = (brightness_at(0.5 - 1e-4), brightness_at(0.5 + 1e-4));
        assert!(below < met && met < above && above - below < 1e-4, "{below} {met} {above}");
    }

    #[test]
    fn the_light_rises_all_the_way_along_the_slider() {
        let lights: Vec<f32> = (0..=1000).map(|i| brightness_at(i as f32 / 1000.0)).collect();
        assert!(lights.windows(2).all(|pair| pair[0] < pair[1]));
        let places: Vec<f32> = lights.iter().map(|&light| slider_place(light)).collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn a_place_and_its_light_go_round() {
        for i in 0..=1000 {
            let place = i as f32 / 1000.0;
            assert!((slider_place(brightness_at(place)) - place).abs() < 1e-5, "the place {place}");
            let light = MIN_BRIGHTNESS + (1.0 - MIN_BRIGHTNESS) * place;
            assert!((brightness_at(slider_place(light)) - light).abs() < 1e-6, "the light {light}");
        }
    }

    #[test]
    fn each_step_of_the_keys_multiplies_the_light_by_about_as_much() {
        let steps = (1.0 / SLIDER_STEP).round() as usize;
        for i in 0..steps {
            let times = brightness_at((i + 1) as f32 * SLIDER_STEP) / brightness_at(i as f32 * SLIDER_STEP);
            assert!((1.1..1.8).contains(&times), "step {i} makes the light {times} times as bright");
        }
    }
}
