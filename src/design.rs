//! The design system, read from `model/design.json`: the one source of colour.
//! Code asks for a token by its path in that file and never writes a colour of its own.

use std::sync::LazyLock;

use serde_json::Value;

static DESIGN: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../model/design.json")).expect("design.json is valid JSON")
});

fn token(path: &str) -> &'static Value {
    path.split('.')
        .try_fold(&*DESIGN, |value, key| value.get(key))
        .unwrap_or_else(|| panic!("design.json has no token {path}"))
}

/// A colour token as `0xRRGGBB`, e.g. `color("os.light.ink")`.
pub fn color(path: &str) -> u32 {
    let hex = token(path)
        .as_str()
        .and_then(|text| text.strip_prefix('#'))
        .unwrap_or_else(|| panic!("design.json token {path} is not a #RRGGBB colour"));
    u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 6)
        .unwrap_or_else(|| panic!("design.json token {path} is not a #RRGGBB colour"))
}

/// A colour token as linear light, for the 3D renderer.
pub fn linear(path: &str) -> [f32; 3] {
    let hex = color(path);
    [16, 8, 0].map(|shift| {
        let c = ((hex >> shift) & 0xFF) as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// A pad colour's token: `padColors` names it, and it is drawn in the device's own key
/// colours, the accent keys and the plain white key.
pub fn pad(index: usize) -> String {
    let names = token("padColors")
        .as_array()
        .expect("design.json padColors is a list");
    let name = names[index % names.len()]
        .as_str()
        .expect("design.json padColors are names");
    match name {
        "white" => "color.body.key".to_owned(),
        accent => format!("color.accent.{accent}"),
    }
}

/// How many pad colours there are.
pub fn pads() -> usize {
    token("padColors").as_array().map_or(0, Vec::len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every token the app asks for exists and is a colour, so a typo fails here, not on screen.
    #[test]
    fn every_token_the_app_uses_is_a_colour() {
        for theme in ["light", "dark"] {
            for name in ["background", "ink", "dim", "line", "accent", "onAccent"] {
                color(&format!("os.{theme}.{name}"));
            }
        }
        for name in ["navy", "green", "red", "white"] {
            color(&format!("color.light.{name}"));
        }
        for name in ["navy", "green", "red", "white", "warm"] {
            linear(&format!("color.glow.{name}"));
        }
        assert_eq!(pads(), 4);
        for index in 0..pads() {
            color(&pad(index));
        }
    }

    #[test]
    fn reads_colours() {
        assert_eq!(color("os.dark.background"), 0x000000);
        assert_eq!(linear("color.light.white"), [1.0, 1.0, 1.0]);
    }
}
