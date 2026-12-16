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

/// The glow colour token of a key's light, by the meaning design.json gives it
/// (`system.light.keys` names the role, `system.light.roles` the colour).
pub fn key_light(led: &str) -> String {
    let role = token(&format!("system.light.keys.{led}"))
        .as_str()
        .unwrap_or_else(|| panic!("design.json gives {led} no role"));
    let color = token(&format!("system.light.roles.{role}"))
        .as_str()
        .unwrap_or_else(|| panic!("design.json role {role} names no colour"));
    format!("color.glow.{color}")
}

/// The glow colour token of every knob's light ring: one colour, so colour stays for meaning.
pub fn ring_light() -> String {
    let name = token("system.light.ring")
        .as_str()
        .expect("design.json system.light.ring names a colour");
    format!("color.glow.{name}")
}

/// A pad colour on the touch screen or the device's screen, in that screen's own theme:
/// the device's red is the theme's accent, and the others have their own token there, so
/// every colour reads on the screen's background.
pub fn pad_on_screen(index: usize, light: bool) -> String {
    let names = token("padColors")
        .as_array()
        .expect("design.json padColors is a list");
    let name = names[index % names.len()]
        .as_str()
        .expect("design.json padColors are names");
    let theme = if light { "light" } else { "dark" };
    match name {
        "red" => format!("os.{theme}.accent"),
        other => format!("os.{theme}.{other}"),
    }
}

/// A number token, e.g. `number("os.radius.small")`.
pub fn number(path: &str) -> f32 {
    token(path)
        .as_f64()
        .unwrap_or_else(|| panic!("design.json token {path} is not a number")) as f32
}

/// A list of numbers, e.g. `numbers("os.size.text")`.
pub fn numbers(path: &str) -> Vec<f32> {
    token(path)
        .as_array()
        .unwrap_or_else(|| panic!("design.json token {path} is not a list"))
        .iter()
        .map(|value| {
            value
                .as_f64()
                .unwrap_or_else(|| panic!("design.json token {path} holds a non-number"))
                as f32
        })
        .collect()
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
            color(&pad_on_screen(index, true));
            color(&pad_on_screen(index, false));
        }
        for role in ["here", "time", "pads", "write"] {
            let name = token(&format!("system.light.roles.{role}"))
                .as_str()
                .unwrap();
            linear(&format!("color.glow.{name}"));
        }
        linear(&ring_light());
        for size in ["small", "medium", "large"] {
            assert!(number(&format!("os.radius.{size}")) > 0.0);
            assert!(number(&format!("os.size.key.{size}")) > 0.0);
        }
    }

    /// Every typeface the design names is bundled with the app, under its name without spaces.
    #[test]
    fn every_typeface_is_bundled() {
        let faces = token("os.type").as_object().expect("os.type is a table");
        for name in faces.values().filter_map(Value::as_str) {
            let file = format!(
                "{}/assets/fonts/{}.ttf",
                env!("CARGO_MANIFEST_DIR"),
                name.replace(' ', "")
            );
            assert!(
                std::path::Path::new(&file).exists(),
                "{name} is not bundled"
            );
        }
    }

    fn luminance(hex: u32) -> f32 {
        let [r, g, b] = [16, 8, 0].map(|shift| {
            let c = ((hex >> shift) & 0xFF) as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: &str, b: &str) -> f32 {
        let (a, b) = (luminance(color(a)), luminance(color(b)));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// On both themes: text, dim text included, reads at 4.5:1, and the pads' and values'
    /// colours stand out from the background at 3:1.
    #[test]
    fn the_screen_reads_in_both_themes() {
        for theme in ["light", "dark"] {
            let back = format!("os.{theme}.background");
            for text in ["ink", "dim"] {
                let ratio = contrast(&back, &format!("os.{theme}.{text}"));
                assert!(ratio >= 4.5, "{theme} {text}: {ratio:.2}");
            }
            for index in 0..pads() {
                let mark = pad_on_screen(index, theme == "light");
                let ratio = contrast(&back, &mark);
                assert!(ratio >= 3.0, "{mark}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn reads_colours() {
        assert_eq!(color("os.dark.background"), 0x000000);
        assert_eq!(linear("color.light.white"), [1.0, 1.0, 1.0]);
    }
}
