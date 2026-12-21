//! Animated announcement backgrounds: pure-CSS keyframe animations injected
//! as a `<style>` block into the temp page copy. No images, fonts, scripts,
//! or `url()` references — layered gradients only. Every background renders
//! a fixed full-viewport layer *behind* the page content (z-index -1) with a
//! solid fallback color, and disables its animation under
//! `prefers-reduced-motion: reduce`.

use std::sync::LazyLock;

/// (id, display name, css) for each background, in CLI/MCP numbering order
/// (1-10). Assembled once on first use (the CSS shells are formatted at
/// runtime, so a plain `const` table is not possible).
pub static BACKGROUNDS: LazyLock<Vec<(&'static str, &'static str, String)>> =
    LazyLock::new(|| {
        vec![
            ("aurora", "aurora", wrap(AURORA_INNER)),
            ("starfield", "starfield", wrap(STARFIELD_INNER)),
            ("bubbles", "bubbles", wrap(BUBBLES_INNER)),
            ("crt", "crt", wrap(CRT_INNER)),
            ("confetti", "confetti", wrap(CONFETTI_INNER)),
            ("pulse-grid", "pulse-grid", wrap(PULSE_GRID_INNER)),
            ("plasma", "plasma", wrap(PLASMA_INNER)),
            ("sunburst", "sunburst", wrap(SUNBURST_INNER)),
            ("waves", "waves", wrap(WAVES_INNER)),
            ("embers", "embers", wrap(EMBERS_INNER)),
        ]
    });

/// Reduce-motion block shared by every background: kill the animation, keep
/// the static fallback gradient/color.
const REDUCED_MOTION: &str = "@media (prefers-reduced-motion: reduce) {\n  .announce-bg, .announce-bg::before, .announce-bg::after { animation: none !important; }\n}\n";

/// One-liner error listing the valid background ids (used by CLI and MCP).
pub fn unknown_background_error(spec: &str) -> String {
    let names: Vec<&str> = BACKGROUNDS.iter().map(|(id, _, _)| *id).collect();
    format!(
        "unknown background '{spec}'; valid: {} (or 1-{})",
        names.join(", "),
        BACKGROUNDS.len()
    )
}

/// Resolve `<name|1-10>` (case-insensitive) to that background's CSS.
pub fn resolve(spec: &str) -> Result<&'static str, String> {
    if let Ok(n) = spec.trim().parse::<usize>() {
        if n >= 1 && n <= BACKGROUNDS.len() {
            return Ok(BACKGROUNDS[n - 1].2.as_str());
        }
        return Err(unknown_background_error(spec));
    }
    BACKGROUNDS
        .iter()
        .find(|(id, _, _)| id.eq_ignore_ascii_case(spec.trim()))
        .map(|(_, _, css)| css.as_str())
        .ok_or_else(|| unknown_background_error(spec))
}

/// Wrap raw background CSS in the shared layer shell: a fixed, full-viewport
/// element behind the page content with a solid fallback color, a body-level
/// transparency override (the celebrate page paints `html,body` opaque, which
/// would hide the layer — see the injected rule below), plus the
/// reduce-motion block.
fn wrap(keyframes_and_layers: &str) -> String {
    format!(
        ".announce-bg {{ position: fixed; inset: 0; z-index: -1; overflow: hidden; background-color: #101018; }}\nhtml,body{{background:transparent !important;}}\n#fx{{mix-blend-mode:screen;}}\n{keyframes_and_layers}\n{REDUCED_MOTION}"
    )
}

const AURORA_INNER: &str = r#"
.announce-bg { background: linear-gradient(180deg, #0b1026 0%, #101018 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: -50%;
  background: linear-gradient(120deg, rgba(0,255,170,.25), rgba(70,80,255,.25), rgba(255,0,190,.25), rgba(0,255,170,.25));
  filter: blur(80px); animation: announce-aurora 18s linear infinite;
}
.announce-bg::after { animation-duration: 26s; animation-direction: reverse; opacity: .7; }
@keyframes announce-aurora {
  0%   { transform: translate(0,0) rotate(0deg) scale(1); }
  33%  { transform: translate(8%, -6%) rotate(8deg) scale(1.15); }
  66%  { transform: translate(-6%, 7%) rotate(-6deg) scale(1.1); }
  100% { transform: translate(0,0) rotate(0deg) scale(1); }
}"#;

const STARFIELD_INNER: &str = r#"
.announce-bg { background: radial-gradient(1px 1px at 20% 30%, #fff 50%, transparent 51%), radial-gradient(1px 1px at 70% 60%, #cfe 50%, transparent 51%), radial-gradient(2px 2px at 40% 80%, #fff 50%, transparent 51%), radial-gradient(1px 1px at 90% 20%, #ffe9c4 50%, transparent 51%), radial-gradient(1.5px 1.5px at 10% 70%, #fff 50%, transparent 51%), radial-gradient(1px 1px at 55% 10%, #fff 50%, transparent 51%), #06070f; background-size: 500px 500px; }
.announce-bg::before {
  content: ""; position: absolute; inset: -100% 0 0 0; height: 200%;
  background: inherit; background-size: 500px 500px; opacity: .6;
  animation: announce-stars 60s linear infinite;
}
@keyframes announce-stars {
  from { transform: translateY(0); }
  to   { transform: translateY(500px); }
}"#;

const BUBBLES_INNER: &str = r#"
.announce-bg { background: linear-gradient(180deg, #04223a 0%, #06131f 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; top: 100%; left: 0; right: 0; height: 100%;
  background:
    radial-gradient(circle at 10% 100%, rgba(255,255,255,.35) 0 14px, transparent 15px),
    radial-gradient(circle at 30% 100%, rgba(160,220,255,.30) 0 22px, transparent 23px),
    radial-gradient(circle at 52% 100%, rgba(255,255,255,.25) 0 10px, transparent 11px),
    radial-gradient(circle at 74% 100%, rgba(120,255,220,.30) 0 18px, transparent 19px),
    radial-gradient(circle at 92% 100%, rgba(255,255,255,.30) 0 12px, transparent 13px);
  animation: announce-bubbles 12s linear infinite;
}
.announce-bg::after { animation-duration: 19s; animation-delay: -6s; }
@keyframes announce-bubbles {
  from { transform: translateY(0); }
  to   { transform: translateY(-200%); }
}"#;

const CRT_INNER: &str = r#"
.announce-bg { background: #07160c; }
.announce-bg::before {
  content: ""; position: absolute; left: 0; right: 0; top: -500px; height: calc(100% + 1000px);
  background: repeating-linear-gradient(180deg, rgba(0,255,120,.16) 0 2px, rgba(0,0,0,0) 2px 5px);
  animation: announce-scan 8s linear infinite;
}
.announce-bg::after {
  content: ""; position: absolute; inset: 0;
  background: linear-gradient(180deg, rgba(0,255,120,.22), transparent 12%);
  animation: announce-sweep 5s linear infinite;
}
@keyframes announce-scan {
  from { transform: translateY(0); }
  to   { transform: translateY(500px); }
}
@keyframes announce-sweep {
  from { transform: translateY(-100%); }
  to   { transform: translateY(100%); }
}"#;

const CONFETTI_INNER: &str = r#"
.announce-bg { background: linear-gradient(180deg, #1a0b2e 0%, #101018 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; top: -100%; left: 0; right: 0; height: 200%;
  background:
    linear-gradient(90deg, transparent 0 49%, rgba(255,80,120,.85) 49% 51%, transparent 51%) 5% 0/8px 60px no-repeat,
    linear-gradient(90deg, transparent 0 49%, rgba(80,220,255,.85) 49% 51%, transparent 51%) 25% 0/8px 80px no-repeat,
    linear-gradient(90deg, transparent 0 49%, rgba(255,220,80,.85) 49% 51%, transparent 51%) 45% 0/8px 50px no-repeat,
    linear-gradient(90deg, transparent 0 49%, rgba(120,255,150,.85) 49% 51%, transparent 51%) 65% 0/8px 90px no-repeat,
    linear-gradient(90deg, transparent 0 49%, rgba(200,120,255,.85) 49% 51%, transparent 51%) 85% 0/8px 70px no-repeat;
  animation: announce-confetti 6s linear infinite;
}
.announce-bg::after { animation-duration: 9s; animation-delay: -3s; }
@keyframes announce-confetti {
  from { transform: translateY(0) rotate(0deg); }
  to   { transform: translateY(200%) rotate(180deg); }
}"#;

const PULSE_GRID_INNER: &str = r#"
.announce-bg { background: #0a0a14; }
.announce-bg::before {
  content: ""; position: absolute; inset: 0;
  background:
    repeating-linear-gradient(0deg, rgba(0,200,255,.20) 0 1px, transparent 1px 60px),
    repeating-linear-gradient(90deg, rgba(0,200,255,.20) 0 1px, transparent 1px 60px);
  animation: announce-grid 2.5s ease-in-out infinite;
}
.announce-bg::after {
  content: ""; position: absolute; inset: 0;
  background: radial-gradient(circle at 50% 50%, rgba(0,200,255,.20) 0%, transparent 60%);
  animation: announce-pulse 2.5s ease-out infinite;
}
@keyframes announce-grid {
  0%, 100% { transform: scale(1); opacity: .8; }
  50%      { transform: scale(1.06); opacity: 1; }
}
@keyframes announce-pulse {
  0%   { transform: scale(.4); opacity: .9; }
  100% { transform: scale(1.6); opacity: 0; }
}"#;

const PLASMA_INNER: &str = r#"
.announce-bg { background: #100820; }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: -40%;
  background:
    radial-gradient(closest-side at 30% 40%, rgba(255,60,220,.55), transparent 70%),
    radial-gradient(closest-side at 70% 60%, rgba(40,80,255,.55), transparent 70%);
  filter: blur(40px); mix-blend-mode: screen;
  animation: announce-plasma 14s ease-in-out infinite alternate;
}
.announce-bg::after {
  background:
    radial-gradient(closest-side at 60% 30%, rgba(60,255,180,.45), transparent 70%),
    radial-gradient(closest-side at 35% 70%, rgba(255,180,40,.40), transparent 70%);
  animation-duration: 20s; animation-direction: alternate-reverse;
}
@keyframes announce-plasma {
  0%   { transform: translate(0,0) scale(1) rotate(0deg); }
  50%  { transform: translate(10%, -8%) scale(1.2) rotate(20deg); }
  100% { transform: translate(-8%, 10%) scale(1.1) rotate(-15deg); }
}"#;

const SUNBURST_INNER: &str = r#"
.announce-bg { background: #140f04; }
.announce-bg::before {
  content: ""; position: absolute; left: 50%; top: 50%; width: 300vmax; height: 300vmax;
  transform: translate(-50%, -50%);
  background: repeating-conic-gradient(from 0deg, rgba(255,200,60,.28) 0deg 9deg, transparent 9deg 18deg);
  animation: announce-sunburst 40s linear infinite;
}
.announce-bg::after {
  content: ""; position: absolute; inset: 0;
  background: radial-gradient(circle at 50% 50%, rgba(255,170,40,.35) 0%, transparent 45%);
  animation: announce-sun-glow 4s ease-in-out infinite alternate;
}
@keyframes announce-sunburst {
  from { transform: translate(-50%, -50%) rotate(0deg); }
  to   { transform: translate(-50%, -50%) rotate(360deg); }
}
@keyframes announce-sun-glow {
  from { opacity: .7; }
  to   { opacity: 1; }
}"#;

const WAVES_INNER: &str = r#"
.announce-bg { background: linear-gradient(180deg, #04283c 0%, #061420 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; left: -50%; right: -50%; height: 200%;
  background: repeating-radial-gradient(circle at 50% 100%, transparent 0 40px, rgba(80,220,255,.22) 40px 42px, transparent 42px 80px);
  animation: announce-waves 10s linear infinite;
}
.announce-bg::after { animation-duration: 16s; animation-direction: reverse; opacity: .6; }
@keyframes announce-waves {
  from { transform: translateY(30%) rotate(0deg); }
  50%  { transform: translateY(25%) rotate(2deg); }
  to   { transform: translateY(30%) rotate(0deg); }
}"#;

const EMBERS_INNER: &str = r#"
.announce-bg { background: linear-gradient(180deg, #1c0a04 0%, #0d0503 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; top: 100%; left: 0; right: 0; height: 100%;
  background:
    radial-gradient(circle at 12% 100%, rgba(255,140,40,.9) 0 3px, transparent 4px),
    radial-gradient(circle at 30% 100%, rgba(255,90,20,.8) 0 2px, transparent 3px),
    radial-gradient(circle at 48% 100%, rgba(255,180,70,.9) 0 4px, transparent 5px),
    radial-gradient(circle at 66% 100%, rgba(255,110,30,.8) 0 2px, transparent 3px),
    radial-gradient(circle at 84% 100%, rgba(255,160,50,.9) 0 3px, transparent 4px);
  animation: announce-embers 9s linear infinite;
}
.announce-bg::after { animation-duration: 14s; animation-delay: -5s; }
@keyframes announce-embers {
  0%   { transform: translateY(0); opacity: 1; }
  80%  { opacity: 1; }
  100% { transform: translateY(-220%); opacity: 0; }
}"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ten_backgrounds_with_unique_ids_and_names() {
        assert_eq!(BACKGROUNDS.len(), 10);
        let ids: HashSet<&str> = BACKGROUNDS.iter().map(|(id, _, _)| *id).collect();
        let names: HashSet<&str> = BACKGROUNDS.iter().map(|(_, n, _)| *n).collect();
        assert_eq!(ids.len(), 10);
        assert_eq!(names.len(), 10);
    }

    #[test]
    fn resolver_accepts_names_and_numbers() {
        assert!(resolve("aurora").is_ok());
        assert!(resolve("AURORA").is_ok());
        assert!(resolve("Pulse-Grid").is_ok());
        assert!(resolve("1").is_ok());
        assert!(resolve("10").is_ok());
        assert_eq!(resolve("1").unwrap(), BACKGROUNDS[0].2);
        assert_eq!(resolve("10").unwrap(), BACKGROUNDS[9].2);
        assert_eq!(resolve("crt").unwrap(), BACKGROUNDS[3].2);
    }

    #[test]
    fn resolver_rejects_out_of_range_and_unknown() {
        assert!(resolve("0").is_err());
        assert!(resolve("11").is_err());
        let e = resolve("nope").unwrap_err();
        assert!(e.contains("unknown background 'nope'"), "{e}");
        assert!(e.contains("aurora") && e.contains("embers"), "{e}");
    }

    #[test]
    fn every_css_has_keyframes_and_reduced_motion_and_no_urls() {
        for (id, _, css) in BACKGROUNDS.iter() {
            assert!(css.contains("@keyframes"), "{id}: missing @keyframes");
            assert!(css.contains("prefers-reduced-motion"), "{id}: missing prefers-reduced-motion");
            assert!(!css.contains("url("), "{id}: contains url() reference");
            // behind the content + solid fallback color
            assert!(css.contains("z-index: -1"), "{id}: missing background layer");
            assert!(css.contains("background-color:"), "{id}: missing fallback color");
            // the celebrate page paints html,body opaque — every background
            // must override that so the layer is visible
            assert!(
                css.contains("html,body{background:transparent"),
                "{id}: missing transparent html,body override"
            );
        }
    }

    #[test]
    fn css_is_wrapped_in_a_style_block_on_injection() {
        let html = "<html><body><div id=\"banner\"></div></body></html>";
        let css = resolve("aurora").unwrap();
        let out = crate::inject_background(html, css);
        assert!(out.contains("<style>"));
        assert!(out.contains("</style>"));
        assert!(out.contains("announce-aurora"));
        // page HTML stays valid: exactly one closing </body> and it closes the doc
        assert_eq!(out.matches("</body>").count(), 1);
        assert!(out.rfind("</body>").unwrap() < out.rfind("</html>").unwrap());
        // style lands before </body>
        assert!(out.find("<style>").unwrap() < out.rfind("</body>").unwrap());
    }
}
