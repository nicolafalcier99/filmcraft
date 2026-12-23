//! More scenes with a known answer: the green and blue screens of the Ultra Key study (patterned
//! clothes, screen light on the subject, other screen colours), stripes across the edges, graphics
//! blended as graphics programs blend them, and pale or dark parts on a plain backing.

use crate::scene::{
    BLUE, GREEN, H, Paint, Rgb, SKIN, Scene, Shape, Store, W, enc, flat, glass, greens, hair, lin, motion, over, paint, painted, people, uneven, value_noise,
};

type Fg = (Vec<Rgb>, Vec<f32>);

fn scene(name: &'static str, store: Store, fg: Fg, bg: Vec<Rgb>) -> Scene {
    Scene { name, store, fg: fg.0, alpha: fg.1, bg, shot: None }
}

/// Cloth folds, checks and grain, so that a key cannot gain from flat colours.
fn textured(mut ca: Fg, strength: f32) -> Fg {
    for (i, c) in ca.0.iter_mut().enumerate() {
        let (x, y) = ((i % W) as f32, (i / W) as f32);
        let n = value_noise(x, y, 22.0, 31) - 0.5;
        let f = value_noise(x, y, 3.0, 32) - 0.5;
        let check = (((i % W) / 7 + (i / W) / 7) % 2) as f32 - 0.5;
        let lum = 1.0 + strength * (0.7 * n + 0.25 * f);
        let col = if y > 185.0 { [0.16 * check + 0.10 * f, 0.02 * check, -0.14 * check + 0.1 * n] } else { [0.0; 3] };
        let e = enc(*c);
        *c = lin(std::array::from_fn(|k| (e[k] * lum + col[k] * strength).clamp(0.0, 1.0)));
    }
    ca
}

/// A foreground smeared by 48 px of sideways travel while the shutter is open.
fn moved((fg, alpha): Fg) -> Fg {
    let (mut c, mut a) = (vec![[0.0f32; 3]; W * H], vec![0.0f32; W * H]);
    for step in 0..24usize {
        for i in 0..W * H {
            // 2 * step - 23 pixels to the right, wrapping round
            let from = i / W * W + (i % W + W + 23 - 2 * step) % W;
            c[i] = std::array::from_fn(|k| c[i][k] + fg[from][k] * alpha[from] / 24.0);
            a[i] += alpha[from] / 24.0;
        }
    }
    let fg = c.iter().zip(&a).map(|(c, &a)| if a > 1e-5 { c.map(|v| v / a) } else { [0.0; 3] }).collect();
    (fg, a)
}

/// Gaussian blur of a plane, mirrored at the borders.
fn gaussian(p: &[f32], sigma: f32) -> Vec<f32> {
    let r = (4.0 * sigma + 0.5) as isize;
    let weights: Vec<f32> = (-r..=r).map(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp()).collect();
    let total: f32 = weights.iter().sum();
    let mirror = |q: isize, n: isize| {
        (if q < 0 {
            -q - 1
        } else if q >= n {
            2 * n - q - 1
        } else {
            q
        })
        .clamp(0, n - 1) as usize
    };
    let pass = |from: &[f32], across: bool| -> Vec<f32> {
        (0..W * H)
            .map(|i| {
                let (x, y) = ((i % W) as isize, (i / W) as isize);
                let at = |d: isize| if across { from[y as usize * W + mirror(x + d, W as isize)] } else { from[mirror(y + d, H as isize) * W + x as usize] };
                (-r..=r).zip(&weights).map(|(d, w)| at(d) * w).sum::<f32>() / total
            })
            .collect()
    };
    pass(&pass(p, false), true)
}

/// The screen's light bounced off the subject, stronger towards its edge. The answer keeps the
/// subject's own colour; only the shot carries the light.
fn lit(name: &'static str, store: Store, fg: Fg, bg: Vec<Rgb>) -> Scene {
    let soft = gaussian(&fg.1, 14.0);
    let seen: Vec<Rgb> =
        fg.0.iter()
            .zip(&bg)
            .zip(&soft)
            .map(|((f, b), &m)| {
                let amount = 0.12 * (1.0 + 2.0 * (1.0 - m).clamp(0.0, 1.0));
                std::array::from_fn(|k| f[k] + (0.25 + 0.75 * f[k]) * b[k] * amount)
            })
            .collect();
    let shot = over(&seen, &fg.1, &bg);
    Scene { shot: Some(shot), ..scene(name, store, fg, bg) }
}

/// Screens of other greens and blues behind the people and behind the hair.
fn screens() -> Vec<Scene> {
    let all: [(&str, &str, Rgb); 6] = [
        ("real", "realH", [0.35, 0.62, 0.35]),
        ("dark", "darkH", [0.05, 0.25, 0.1]),
        ("bright", "brightH", [0.3, 0.9, 0.35]),
        ("card", "cardH", [0.16, 0.36, 0.82]),
        ("navy", "navyH", [0.05, 0.12, 0.4]),
        ("teal", "tealH", [0.05, 0.55, 0.45]),
    ];
    let (p, h) = (painted(&people()), hair());
    all.iter()
        .flat_map(|&(name, hairy, c)| [scene(name, Store::Yuv420Smooth, p.clone(), flat(c)), scene(hairy, Store::Yuv420Smooth, h.clone(), flat(c))])
        .collect()
}

/// The green and blue scenes of the Ultra Key study that [`crate::scene::scenes`] does not hold.
fn study() -> Vec<Scene> {
    use Store::{CameraSmooth, Yuv420Smooth as Smooth, Yuv444 as Full};
    let p = painted(&people());
    let h = hair();
    let g = || flat(GREEN);
    let u = || uneven(GREEN);
    let mut v = vec![
        scene("has_noisy_edges", CameraSmooth, p.clone(), g()),
        scene("hbs_noisy_hair", CameraSmooth, h.clone(), g()),
        scene("ta", Full, textured(p.clone(), 1.0), g()),
        scene("tas", Smooth, textured(p.clone(), 1.0), g()),
        scene("tc", Full, moved(textured(p.clone(), 1.0)), g()),
        scene("tcs", CameraSmooth, moved(textured(p.clone(), 1.0)), u()),
        scene("tb", Full, textured(h.clone(), 1.0), g()),
        scene("tbs", Smooth, textured(h.clone(), 1.0), g()),
        scene("tbn", CameraSmooth, textured(h.clone(), 1.0), u()),
        scene("fb", Full, h.clone(), flat(BLUE)),
        scene("dn", CameraSmooth, glass(), u()),
        lit("sa", Full, textured(p.clone(), 0.4), g()),
        lit("sas", CameraSmooth, textured(p.clone(), 0.4), u()),
        lit("sb", Smooth, h.clone(), g()),
        scene("fbs", Smooth, h.clone(), flat(BLUE)),
        scene("fbc", CameraSmooth, h, uneven(BLUE)),
        scene("fas", Smooth, p, flat(BLUE)),
        scene("fcs", CameraSmooth, motion(), uneven(BLUE)),
    ];
    v.extend(screens());
    v
}

/// Stripes of six colours, green among them, running into every edge of the people.
fn stripes() -> Vec<Scene> {
    let cols: [Rgb; 6] = [[0.1, 0.1, 0.13], [0.91, 0.9, 0.87], [0.42, 0.50, 0.24], [0.75, 0.15, 0.12], [0.12, 0.16, 0.38], [0.6, 0.6, 0.6]];
    let fg: Vec<Rgb> = (0..W * H).map(|i| lin(cols[(i % W + i / W) / 9 % 6])).collect();
    let alpha = painted(&people()).1;
    [("t_stripes", Store::Yuv444), ("t420s_stripes", Store::Yuv420Smooth)]
        .map(|(name, store)| scene(name, store, (fg.clone(), alpha.clone()), flat(GREEN)))
        .into()
}

/// The same scene with its edges blended in the encoded picture, as graphics programs blend them.
fn blended(name: &'static str, s: &Scene) -> Scene {
    let e = |v: &[Rgb]| -> Vec<Rgb> { v.iter().map(|&c| enc(c)).collect() };
    let shot = over(&e(&s.fg), &s.alpha, &e(&s.bg)).into_iter().map(lin).collect();
    Scene { name, store: s.store, fg: s.fg.clone(), alpha: s.alpha.clone(), bg: s.bg.clone(), shot: Some(shot) }
}

/// The logo with pale (on black: dark) flat parts beside its strong ones.
fn faint(s: &Scene, name: &'static str, pale: [Rgb; 2]) -> Scene {
    let (mut fg, mut alpha) = (s.fg.clone(), s.alpha.clone());
    for i in 0..W * H {
        let (x, y) = (i % W, i / W);
        if (500..590).contains(&x) && (250..320).contains(&y) {
            fg[i] = lin(pale[0]);
        }
        if (20..70).contains(&x) && (100..260).contains(&y) {
            (fg[i], alpha[i]) = (lin(pale[1]), 1.0);
        }
        if (590..610).contains(&x) && (250..320).contains(&y) {
            (fg[i], alpha[i]) = (lin([0.75, 0.1, 0.1]), 1.0);
        }
    }
    blended(name, &scene(name, s.store, (fg, alpha), s.bg.clone()))
}

fn graphics(base: &[Scene]) -> Vec<Scene> {
    let mut v = Vec::new();
    for s in base {
        let name = match s.name {
            "i_white_on_black" => "i_white_on_black_srgb",
            "i_black_on_white" => "i_black_on_white_srgb",
            "j_logo_white" => "j_logo_white_srgb",
            "j_logo_black" => "j_logo_black_srgb",
            "j_logo_yellow" => "j_logo_yellow_srgb",
            "k_flat_colour" => "k_flat_colour_srgb",
            _ => continue,
        };
        v.push(blended(name, s));
        if s.name == "j_logo_white" {
            v.push(faint(s, "j_pale_on_white_srgb", [[0.84, 0.84, 0.84], [0.93, 0.90, 0.80]]));
        }
        if s.name == "j_logo_black" {
            v.push(faint(s, "j_dark_on_black_srgb", [[0.16, 0.16, 0.17], [0.05, 0.08, 0.22]]));
        }
    }
    v
}

/// Each 4:2:0 scene that is only there in one of the two decodes, in the other one.
fn twins(all: &[Scene]) -> Vec<Scene> {
    all.iter()
        .filter_map(|s| {
            let other = match s.store {
                Store::Yuv420 => Store::Yuv420Smooth,
                Store::Yuv420Smooth => Store::Yuv420,
                Store::Camera => Store::CameraSmooth,
                Store::CameraSmooth => Store::Camera,
                Store::Rgb | Store::Yuv444 => return None,
            };
            // these pairs are already there under names of their own
            let paired = ["a420", "b420", "ha_", "has_", "hb_", "hbs_"].iter().any(|p| s.name.starts_with(p));
            let name: &'static str = String::leak(format!("{}+{}", s.name, if matches!(other, Store::Yuv420 | Store::Camera) { "rep" } else { "smooth" }));
            (!paired).then(|| Scene { name, store: other, fg: s.fg.clone(), alpha: s.alpha.clone(), bg: s.bg.clone(), shot: s.shot.clone() })
        })
        .collect()
}

/// Every scene: the first set, the study's, the stripes, the blended graphics and the other decodes.
pub fn all(base: Vec<Scene>) -> Vec<Scene> {
    let mut v = graphics(&base);
    v.extend(study());
    v.extend(stripes());
    let mut all = base;
    all.extend(v);
    let other = twins(&all);
    all.extend(other);
    all
}

/// Black block letters on a mid grey card, for keys that pick a grey.
pub fn lettering_on_grey() -> Scene {
    let strokes = [(80.0, 60.0, 80.0, 180.0), (80.0, 120.0, 140.0, 60.0), (80.0, 120.0, 140.0, 180.0), (200.0, 60.0, 200.0, 180.0), (200.0, 60.0, 260.0, 60.0)];
    let p: Vec<Paint> = strokes.iter().map(|&(a, b, c, d)| paint(Shape::Line(a, b, c, d, 18.0), [0.0; 3], 0.0)).collect();
    let mut p = p;
    p.push(paint(Shape::Ellipse(420.0, 200.0, 80.0, 80.0), SKIN, 0.0));
    scene("grey_card", Store::Rgb, painted(&p), flat([0.5; 3]))
}

/// The objects of the other-greens scene, by a pixel inside each.
pub const GREENS: [(&str, usize, usize); 4] = [("olive", 110, 250), ("teal", 245, 200), ("mint", 355, 200), ("forest", 460, 200)];

/// Whether the painted greens still sit where [`GREENS`] looks for them.
pub fn greens_cover(x: usize, y: usize) -> bool {
    greens().iter().any(|p| p.shape.dist(x as f32 + 0.5, y as f32 + 0.5) < -3.0)
}
