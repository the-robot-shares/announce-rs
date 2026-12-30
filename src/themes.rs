//! One flat list of looks for MCP callers: the full-page profiles and the
//! animated backgrounds under a single `theme` name.

use crate::backgrounds;

/// (theme name, description). Backgrounds keep their own name, except
/// `bubbles` and `milady`, which are also profiles (`bubbles-background`,
/// `milady-background`).
pub const THEMES: [(&str, &str); 19] = [
    ("celebration", "fireworks (the default look)"),
    (
        "danger",
        "flames and an alert frame, for failures that need attention now",
    ),
    ("bubbles", "iridescent floating bubbles, low-key"),
    (
        "hourglass",
        "sand hourglass, for something that will take a while",
    ),
    ("clock", "ticking clock"),
    ("split-flap", "airport departure board"),
    ("melt", "melting clock"),
    (
        "milady",
        "pixel milady, speech bubble, announcement on the right",
    ),
    ("aurora", "fireworks over a purple and blue aurora"),
    ("starfield", "fireworks over drifting stars"),
    ("bubbles-background", "fireworks over soft floating bubbles"),
    ("crt", "fireworks over a green CRT terminal glow"),
    ("confetti", "fireworks over falling confetti"),
    ("pulse-grid", "fireworks over a pulsing dark grid"),
    ("plasma", "fireworks over shifting plasma blobs"),
    ("sunburst", "fireworks over radiating gold rays"),
    ("waves", "fireworks over concentric deep-blue waves"),
    ("embers", "fireworks over glowing embers"),
    (
        "milady-background",
        "fireworks over a dark plum field with pastel pixel stars",
    ),
];

/// What a theme name stands for.
#[derive(Debug, PartialEq)]
pub enum Theme {
    /// A profile page, by its canonical name.
    Profile(&'static str),
    /// A background's CSS on the celebration page.
    Background(&'static str),
}

/// Look up a theme name. Case, spaces and underscores are forgiven
/// ("Split Flap" is `split-flap`).
pub fn resolve(spec: &str) -> Result<Theme, String> {
    let wanted = spec.trim().to_ascii_lowercase().replace([' ', '_'], "-");
    let Some((name, _)) = THEMES.iter().find(|(name, _)| *name == wanted) else {
        let names: Vec<&str> = THEMES.iter().map(|(name, _)| *name).collect();
        return Err(format!(
            "unknown theme '{spec}'; themes: {}",
            names.join(", ")
        ));
    };
    if let Some((profile, _)) = crate::known_profile(name) {
        return Ok(Theme::Profile(profile));
    }
    backgrounds::resolve(name.trim_end_matches("-background")).map(Theme::Background)
}

/// The list shown to callers: one `name: description` per line.
pub fn listing() -> String {
    let lines: Vec<String> = THEMES
        .iter()
        .map(|(name, description)| format!("{name}: {description}"))
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every profile and every background is reachable, once each.
    #[test]
    fn themes_cover_every_profile_and_background() {
        let mut profiles = Vec::new();
        let mut css = Vec::new();
        for (name, _) in THEMES {
            match resolve(name).unwrap() {
                Theme::Profile(p) => profiles.push(p),
                Theme::Background(c) => css.push(c),
            }
        }
        for (name, _) in crate::KNOWN_PROFILES {
            assert_eq!(profiles.iter().filter(|p| **p == name).count(), 1, "{name}");
        }
        for (id, _, expected) in backgrounds::BACKGROUNDS.iter() {
            assert_eq!(css.iter().filter(|c| *c == expected).count(), 1, "{id}");
        }
        assert_eq!(profiles.len() + css.len(), THEMES.len());
    }

    #[test]
    fn names_are_forgiving_and_unknown_ones_list_the_choices() {
        assert_eq!(resolve(" Split Flap "), Ok(Theme::Profile("split-flap")));
        assert_eq!(resolve("PULSE_GRID"), resolve("pulse-grid"));
        assert_eq!(resolve("bubbles"), Ok(Theme::Profile("bubbles")));
        assert_eq!(resolve("milady"), Ok(Theme::Profile("milady")));
        assert!(matches!(
            resolve("milady-background"),
            Ok(Theme::Background(_))
        ));
        let err = resolve("nope").unwrap_err();
        assert!(
            err.contains("unknown theme 'nope'") && err.contains("aurora"),
            "{err}"
        );
    }
}
