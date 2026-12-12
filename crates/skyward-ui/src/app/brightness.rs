//! The brightness slider's scale. The port keeps the straight scale its
//! pages had before the upstream curve: half the slider is half the panel's
//! normal maximum, which is what the phone's own owner expects of it.

use super::*;

/// The brightness the slider sets at `place`, from 0 at its left end to 1
/// at its right: a share of the panel's normal maximum, from
/// [`MIN_BRIGHTNESS`] up.
pub fn brightness_at(place: f32) -> f32 {
    let place = place.clamp(0.0, 1.0);
    MIN_BRIGHTNESS + (1.0 - MIN_BRIGHTNESS) * place
}

/// Where the slider stands at `brightness`, a share of the panel's normal
/// maximum: at its left end for any under [`MIN_BRIGHTNESS`].
pub fn slider_place(brightness: f32) -> f32 {
    ((brightness - MIN_BRIGHTNESS) / (1.0 - MIN_BRIGHTNESS)).clamp(0.0, 1.0)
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
    fn half_the_slider_is_half_the_light() {
        let half = MIN_BRIGHTNESS + (1.0 - MIN_BRIGHTNESS) / 2.0;
        assert!((brightness_at(0.5) - half).abs() < 1e-6);
        assert!((slider_place(half) - 0.5).abs() < 1e-6);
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
}
