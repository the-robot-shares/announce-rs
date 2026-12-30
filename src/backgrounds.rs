//! Animated announcement backgrounds: pure-CSS keyframe animations injected
//! as a `<style>` block into the temp page copy. No images, fonts, scripts,
//! or `url()` references — layered gradients only. Every background renders
//! a fixed full-viewport layer *behind* the page content (z-index -1) with a
//! solid fallback color, and disables its animation under
//! `prefers-reduced-motion: reduce`.

use std::sync::LazyLock;

/// (id, display name, css) for each background, in CLI/MCP numbering order
/// (1-11). Assembled once on first use (the CSS shells are formatted at
/// runtime, so a plain `const` table is not possible).
pub static BACKGROUNDS: LazyLock<Vec<(&'static str, &'static str, String)>> = LazyLock::new(|| {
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
        ("milady", "milady", wrap(MILADY_INNER)),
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

/// Resolve `<name|1-11>` (case-insensitive) to that background's CSS.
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
.announce-bg { background: #070714; }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: 0 0 -500px 0;
  animation: announce-stars 30s linear infinite;
}
.announce-bg::before {
  background:
    radial-gradient(circle at 40px 60px, rgba(255,255,255,.95) 0 2px, transparent 3px) 0 0/400px 500px,
    radial-gradient(circle at 170px 210px, rgba(255,255,255,.95) 0 1.5px, transparent 2.5px) 0 0/400px 500px,
    radial-gradient(circle at 290px 90px, rgba(170,200,255,.95) 0 2px, transparent 3px) 0 0/400px 500px,
    radial-gradient(circle at 360px 330px, rgba(255,255,255,.95) 0 1.5px, transparent 2.5px) 0 0/400px 500px,
    radial-gradient(circle at 110px 370px, rgba(255,230,190,.95) 0 2px, transparent 3px) 0 0/400px 500px,
    radial-gradient(circle at 230px 460px, rgba(255,255,255,.95) 0 1.5px, transparent 2.5px) 0 0/400px 500px;
}
.announce-bg::after {
  background:
    radial-gradient(circle at 70px 130px, rgba(255,255,255,.75) 0 1px, transparent 2px) 0 0/520px 500px,
    radial-gradient(circle at 210px 40px, rgba(200,215,255,.8) 0 1px, transparent 2px) 0 0/520px 500px,
    radial-gradient(circle at 330px 240px, rgba(255,255,255,.75) 0 1px, transparent 2px) 0 0/520px 500px,
    radial-gradient(circle at 480px 120px, rgba(255,255,255,.75) 0 1px, transparent 2px) 0 0/520px 500px,
    radial-gradient(circle at 150px 300px, rgba(255,255,255,.75) 0 1px, transparent 2px) 0 0/520px 500px,
    radial-gradient(circle at 420px 410px, rgba(200,215,255,.8) 0 1px, transparent 2px) 0 0/520px 500px,
    radial-gradient(circle at 40px 450px, rgba(255,255,255,.75) 0 1px, transparent 2px) 0 0/520px 500px;
  animation-duration: 55s;
}
/* One tile per loop, so the repeat has no visible jump. */
@keyframes announce-stars {
  from { transform: translateY(0); }
  to   { transform: translateY(-500px); }
}"#;

const BUBBLES_INNER: &str = r#"
.announce-bg { background: linear-gradient(180deg, #0a4668 0%, #06202f 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: 0 0 -600px 0;
  animation: announce-bubbles 14s linear infinite;
}
.announce-bg::before {
  background:
    radial-gradient(circle at 90px 120px, rgba(200,240,255,.10) 0 23px, rgba(200,240,255,.65) 24px 26px, transparent 27px) 0 0/540px 600px,
    radial-gradient(circle at 330px 60px, rgba(255,255,255,.10) 0 11px, rgba(255,255,255,.65) 12px 14px, transparent 15px) 0 0/540px 600px,
    radial-gradient(circle at 460px 340px, rgba(160,220,255,.10) 0 31px, rgba(160,220,255,.65) 32px 34px, transparent 35px) 0 0/540px 600px,
    radial-gradient(circle at 210px 430px, rgba(140,255,225,.10) 0 17px, rgba(140,255,225,.65) 18px 20px, transparent 21px) 0 0/540px 600px,
    radial-gradient(circle at 60px 540px, rgba(255,255,255,.10) 0 9px, rgba(255,255,255,.65) 10px 12px, transparent 13px) 0 0/540px 600px;
}
.announce-bg::after {
  background:
    radial-gradient(circle at 150px 80px, rgba(255,255,255,.10) 0 7px, rgba(255,255,255,.65) 8px 10px, transparent 11px) 0 0/700px 600px,
    radial-gradient(circle at 400px 200px, rgba(160,220,255,.10) 0 15px, rgba(160,220,255,.65) 16px 18px, transparent 19px) 0 0/700px 600px,
    radial-gradient(circle at 620px 460px, rgba(140,255,225,.10) 0 9px, rgba(140,255,225,.65) 10px 12px, transparent 13px) 0 0/700px 600px,
    radial-gradient(circle at 270px 350px, rgba(255,255,255,.10) 0 5px, rgba(255,255,255,.65) 6px 8px, transparent 9px) 0 0/700px 600px,
    radial-gradient(circle at 520px 560px, rgba(200,240,255,.10) 0 12px, rgba(200,240,255,.65) 13px 15px, transparent 16px) 0 0/700px 600px;
  animation-duration: 24s;
}
/* One tile per loop, so the repeat has no visible jump. */
@keyframes announce-bubbles {
  from { transform: translateY(0); }
  to   { transform: translateY(-600px); }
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
.announce-bg { background: linear-gradient(180deg, #2a1150 0%, #14101f 100%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: -480px 0 0 0;
  animation: announce-confetti 7s linear infinite;
}
.announce-bg::before {
  background:
    radial-gradient(6px 11px at 50px 60px, rgb(255,80,120) 92%, transparent) 0 0/440px 480px,
    radial-gradient(11px 5px at 190px 150px, rgb(80,220,255) 92%, transparent) 0 0/440px 480px,
    radial-gradient(5px 10px at 320px 40px, rgb(255,220,80) 92%, transparent) 0 0/440px 480px,
    radial-gradient(10px 6px at 120px 300px, rgb(120,255,150) 92%, transparent) 0 0/440px 480px,
    radial-gradient(6px 12px at 270px 390px, rgb(200,120,255) 92%, transparent) 0 0/440px 480px,
    radial-gradient(9px 5px at 380px 250px, rgb(255,150,60) 92%, transparent) 0 0/440px 480px,
    radial-gradient(8px 5px at 40px 430px, rgb(255,220,80) 92%, transparent) 0 0/440px 480px;
}
.announce-bg::after {
  background:
    radial-gradient(4px 8px at 90px 110px, rgba(120,255,150,.85) 92%, transparent) 0 0/580px 480px,
    radial-gradient(8px 4px at 260px 60px, rgba(255,80,120,.85) 92%, transparent) 0 0/580px 480px,
    radial-gradient(4px 7px at 430px 190px, rgba(80,220,255,.85) 92%, transparent) 0 0/580px 480px,
    radial-gradient(7px 4px at 170px 280px, rgba(255,220,80,.85) 92%, transparent) 0 0/580px 480px,
    radial-gradient(4px 8px at 350px 350px, rgba(255,150,60,.85) 92%, transparent) 0 0/580px 480px,
    radial-gradient(7px 4px at 520px 420px, rgba(200,120,255,.85) 92%, transparent) 0 0/580px 480px;
  animation-duration: 11s;
}
/* One tile per loop, so the repeat has no visible jump. */
@keyframes announce-confetti {
  from { transform: translateY(0); }
  to   { transform: translateY(480px); }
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
.announce-bg { background: linear-gradient(0deg, #4a1604 0%, #160703 70%); }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: 0 0 -560px 0;
  animation: announce-embers 11s linear infinite;
}
.announce-bg::before {
  background:
    radial-gradient(circle at 60px 90px, rgb(255,190,90) 0 3px, rgba(255,110,20,.35) 4px, transparent 12px) 0 0/460px 560px,
    radial-gradient(circle at 240px 220px, rgb(255,140,50) 0 2px, rgba(255,110,20,.35) 3px, transparent 8px) 0 0/460px 560px,
    radial-gradient(circle at 380px 60px, rgb(255,170,70) 0 4px, rgba(255,110,20,.35) 5px, transparent 16px) 0 0/460px 560px,
    radial-gradient(circle at 150px 400px, rgb(255,120,40) 0 3px, rgba(255,110,20,.35) 4px, transparent 12px) 0 0/460px 560px,
    radial-gradient(circle at 330px 480px, rgb(255,200,110) 0 2px, rgba(255,110,20,.35) 3px, transparent 8px) 0 0/460px 560px;
}
.announce-bg::after {
  background:
    radial-gradient(circle at 110px 160px, rgb(255,150,60) 0 2px, rgba(255,110,20,.35) 3px, transparent 8px) 0 0/600px 560px,
    radial-gradient(circle at 310px 310px, rgb(255,190,90) 0 2px, rgba(255,110,20,.35) 3px, transparent 8px) 0 0/600px 560px,
    radial-gradient(circle at 500px 120px, rgb(255,120,40) 0 3px, rgba(255,110,20,.35) 4px, transparent 12px) 0 0/600px 560px,
    radial-gradient(circle at 430px 470px, rgb(255,150,60) 0 2px, rgba(255,110,20,.35) 3px, transparent 8px) 0 0/600px 560px,
    radial-gradient(circle at 40px 520px, rgb(255,200,110) 0 2px, rgba(255,110,20,.35) 3px, transparent 8px) 0 0/600px 560px;
  animation-duration: 18s;
}
/* One tile per loop, so the repeat has no visible jump. */
@keyframes announce-embers {
  from { transform: translateY(0); }
  to   { transform: translateY(-560px); }
}"#;

/// Dark plum so the celebration page's light type stays readable, with
/// pastel pixel stars drifting over it.
const MILADY_INNER: &str = r#"
.announce-bg { background:
  radial-gradient(circle at 18% 22%, rgba(255,170,214,.55) 0 16%, transparent 42%),
  radial-gradient(circle at 80% 28%, rgba(186,168,255,.50) 0 14%, transparent 40%),
  radial-gradient(circle at 62% 78%, rgba(140,230,206,.40) 0 16%, transparent 46%),
  linear-gradient(180deg, #2a1840 0%, #1a1028 100%), #1a1028; }
.announce-bg::before, .announce-bg::after {
  content: ""; position: absolute; inset: 0;
  background:
    linear-gradient(#ff8ec4, #ff8ec4) 12% 20% / 6px 6px no-repeat,
    linear-gradient(#fff8fc, #fff8fc) 28% 70% / 4px 4px no-repeat,
    linear-gradient(#c9b6ff, #c9b6ff) 46% 32% / 6px 6px no-repeat,
    linear-gradient(#9be7d2, #9be7d2) 70% 62% / 5px 5px no-repeat,
    linear-gradient(#ffd0e8, #ffd0e8) 84% 18% / 4px 4px no-repeat,
    linear-gradient(#fff8fc, #fff8fc) 90% 78% / 6px 6px no-repeat;
  animation: announce-milady 16s ease-in-out infinite alternate;
}
.announce-bg::after { animation-duration: 22s; animation-direction: reverse; opacity: .7; }
@keyframes announce-milady {
  from { transform: translateY(0); }
  to   { transform: translateY(-2.5%); }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn backgrounds_have_unique_ids_and_names() {
        assert_eq!(BACKGROUNDS.len(), 11);
        let ids: HashSet<&str> = BACKGROUNDS.iter().map(|(id, _, _)| *id).collect();
        let names: HashSet<&str> = BACKGROUNDS.iter().map(|(_, n, _)| *n).collect();
        assert_eq!(ids.len(), 11);
        assert_eq!(names.len(), 11);
    }

    #[test]
    fn resolver_accepts_names_and_numbers() {
        assert!(resolve("aurora").is_ok());
        assert!(resolve("AURORA").is_ok());
        assert!(resolve("Pulse-Grid").is_ok());
        assert!(resolve("1").is_ok());
        assert!(resolve("10").is_ok());
        assert!(resolve("11").is_ok());
        assert!(resolve("milady").is_ok());
        assert_eq!(resolve("1").unwrap(), BACKGROUNDS[0].2);
        assert_eq!(resolve("10").unwrap(), BACKGROUNDS[9].2);
        assert_eq!(resolve("11").unwrap(), BACKGROUNDS[10].2);
        assert_eq!(resolve("crt").unwrap(), BACKGROUNDS[3].2);
    }

    #[test]
    fn resolver_rejects_out_of_range_and_unknown() {
        assert!(resolve("0").is_err());
        assert!(resolve("12").is_err());
        let e = resolve("nope").unwrap_err();
        assert!(e.contains("unknown background 'nope'"), "{e}");
        assert!(e.contains("aurora") && e.contains("embers"), "{e}");
    }

    #[test]
    fn every_css_has_keyframes_and_reduced_motion_and_no_urls() {
        for (id, _, css) in BACKGROUNDS.iter() {
            assert!(css.contains("@keyframes"), "{id}: missing @keyframes");
            assert!(
                css.contains("prefers-reduced-motion"),
                "{id}: missing prefers-reduced-motion"
            );
            assert!(!css.contains("url("), "{id}: contains url() reference");
            // behind the content + solid fallback color
            assert!(
                css.contains("z-index: -1"),
                "{id}: missing background layer"
            );
            assert!(
                css.contains("background-color:"),
                "{id}: missing fallback color"
            );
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
