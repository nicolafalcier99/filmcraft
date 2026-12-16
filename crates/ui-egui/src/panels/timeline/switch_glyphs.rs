//! The pictures of the Timeline's three audio switches. Each switch shows the option it is on, so its two options
//! look different without the lit plate: the scale the waveforms are drawn on, where they stand in their row, and
//! what audio edits land on (the unit, fps or Hz).

use craft::ui::primitives::Glyph;
use craft::ui::style::UiTokens;
use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2};

/// The picture of one option of a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, craft::ui::contract::MemoProps)]
pub(crate) enum SwitchGlyph {
    /// Waveforms on the linear scale: quiet sound stays low beside the loud part.
    LinearWave,
    /// Waveforms on the decibel scale: quiet sound stands tall too.
    DecibelWave,
    /// Waveforms about the middle line of their row.
    CenteredWave,
    /// Waveforms standing on the bottom edge of their row.
    StandingWave,
    /// Audio edits land on frames: the word "fps".
    OnFrames,
    /// Audio edits land between frames, on the samples: the word "Hz".
    BetweenFrames,
}

pub(crate) const LINEAR_WAVE: SwitchGlyph = SwitchGlyph::LinearWave;
pub(crate) const DECIBEL_WAVE: SwitchGlyph = SwitchGlyph::DecibelWave;
pub(crate) const CENTERED_WAVE: SwitchGlyph = SwitchGlyph::CenteredWave;
pub(crate) const STANDING_WAVE: SwitchGlyph = SwitchGlyph::StandingWave;
pub(crate) const ON_FRAMES: SwitchGlyph = SwitchGlyph::OnFrames;
pub(crate) const BETWEEN_FRAMES: SwitchGlyph = SwitchGlyph::BetweenFrames;

// The pictures are drawn in a unit square: every measure below is a share of its side.

/// Where a picture's lines along the square begin and end.
const LEFT: f32 = 0.08;
const RIGHT: f32 = 0.92;
/// Where the five bars of a waveform picture stand.
const BARS: [f32; 5] = [0.14, 0.32, 0.50, 0.68, 0.86];
/// The heights of the bars on the linear scale, one loud bar among quiet ones, and of the same sound on the decibel
/// scale, which lifts the quiet ones.
const LINEAR: [f32; 5] = [0.12, 0.20, 0.78, 0.20, 0.12];
const DECIBEL: [f32; 5] = [0.50, 0.64, 0.78, 0.64, 0.50];
/// The heights of the bars of the place picture.
const PLACED: [f32; 5] = [0.30, 0.62, 0.44, 0.78, 0.36];
/// The middle line the centred bars stand about.
const MIDDLE: f32 = 0.50;
/// The line the standing bars and the ticks of the edit picture stand on.
const FLOOR: f32 = 0.88;
/// The widest share of the square the unit words of the edit picture take, and their size before they are fitted.
const UNIT_WIDTH: f32 = 0.96;
const UNIT_SIZE: f32 = 0.62;

impl Glyph for SwitchGlyph {
    fn paint(&self, painter: &Painter, tokens: &UiTokens, rect: Rect, color: Color32, _: bool) {
        let side = rect.width().min(rect.height());
        let square = Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
        let at = |x: f32, y: f32| pos2(square.left() + x * side, square.top() + y * side);
        let stroke = Stroke::new(tokens.stroke.icon * side, color);
        let line = |from: Pos2, to: Pos2| {
            painter.line_segment([from, to], stroke);
        };
        match self {
            SwitchGlyph::LinearWave | SwitchGlyph::DecibelWave => {
                let heights = if *self == SwitchGlyph::LinearWave { LINEAR } else { DECIBEL };
                for (x, height) in BARS.into_iter().zip(heights) {
                    line(at(x, MIDDLE - height / 2.0), at(x, MIDDLE + height / 2.0));
                }
            }
            SwitchGlyph::CenteredWave => {
                for (x, height) in BARS.into_iter().zip(PLACED) {
                    line(at(x, MIDDLE - height / 2.0), at(x, MIDDLE + height / 2.0));
                }
                line(at(LEFT, MIDDLE), at(RIGHT, MIDDLE));
            }
            SwitchGlyph::StandingWave => {
                for (x, height) in BARS.into_iter().zip(PLACED) {
                    line(at(x, FLOOR), at(x, FLOOR - height));
                }
                line(at(LEFT, FLOOR), at(RIGHT, FLOOR));
            }
            SwitchGlyph::OnFrames | SwitchGlyph::BetweenFrames => {
                // the unit audio edits move by: frames of the picture, or samples of the sound (Nick picked the words)
                let word = if *self == SwitchGlyph::BetweenFrames { "Hz" } else { "fps" };
                // both words at one size: the one that fits the wider word, so the pair reads as one switch
                let size = side * UNIT_SIZE;
                let wide = painter.layout_no_wrap("fps".to_owned(), egui::FontId::proportional(size), color).size().x;
                let size = if wide > side * UNIT_WIDTH { size * side * UNIT_WIDTH / wide } else { size };
                painter.text(square.center(), egui::Align2::CENTER_CENTER, word, egui::FontId::proportional(size), color);
            }
        }
    }
}
