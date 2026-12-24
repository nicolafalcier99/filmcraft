//! Effect Controls with keyframes, graphs and masks, transition settings, the audio effect editors, the colour panels and
//! the scopes.

use filmcraft_project::graphic::{SHAPE_LAYER, TEXT_LAYER};

use super::rest::layer_setting;
use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    // the name of a row in Effect Controls says what the row says
    let key = key.strip_suffix(".name").filter(|row| row.starts_with("effectControls.")).unwrap_or(key);
    more_buttons(key).or_else(|| {
        // the more particular keys come first: the patterns of the effect rows would take them too
        transition(key)
            .or_else(|| effect_rows(key))
            .or_else(|| masks(key))
            .or_else(|| properties(key))
            .or_else(|| color(key))
            .or_else(|| sound(key))
            .or_else(|| sound_amount(key))
            .or_else(|| fx_editor(key))
            // last: it answers for every setting that has no text of its own
            .or_else(|| setting(key))
    })
}

/// The key of the slider that `key` is a part of, its number or its bar; else `key`.
fn slider(key: &str) -> &str {
    key.strip_suffix(".field").or_else(|| key.strip_suffix(".track")).unwrap_or(key)
}

/// The key of a transition's setting, in Effect Controls or in the Timeline's popup.
fn transition_part(key: &str) -> Option<&str> {
    key.strip_prefix("effectControls.transition.").or_else(|| key.strip_prefix("timeline.transitionSettings."))
}

fn transition(key: &str) -> Option<Explain> {
    Some(match transition_part(key)? {
        "duration" => Explain::new(tl!(
            "Sets how long this transition lasts, as far as its clips allow. For sound it counts audio samples while Edit Audio Between Frames is on."
        )),
        "alignment" => Explain::new(tl!("Chooses where the transition sits on the cut: centered on it, starting at it or ending at it."))
            .needs(tl!("Needs a clip on both sides.")),
        "reverse" => Explain::new(tl!("Plays this transition's movement backwards.")),
        "reset" => Explain::new(tl!("Puts this transition's effect settings back to their start values. Duration, alignment and Reverse stay.")),
        "resetCount" => Explain::new(tl!("Sets the number of tiles of this transition back to 8.")),
        "randomizeColors" => Explain::new(tl!("Picks new random colors for the tile tint and outline this transition uses, replacing the colors set now.")),
        "timeline.ruler" => Explain::new(tl!("Click or drag here to move the playhead through the transition.")),
        "timeline.span" => Explain::new(tl!("Drag to move the whole transition over the cut. Its length stays the same.")),
        "timeline.span.in" => Explain::new(tl!("Drag to make the transition start earlier or later.")),
        "timeline.span.out" => Explain::new(tl!("Drag to make the transition end earlier or later.")),
        "timeline.cut" | "timeline.cut.a" | "timeline.cut.b" => {
            Explain::new(tl!("Drag to move the cut: one clip gets longer and the other shorter, and the transition moves with it."))
        }
        part if like("param.*.swatch", part) => Explain::new(tl!("Opens a color picker for this setting of the transition.")),
        part if like("param.*.reset", part) => Explain::new(tl!("Puts only this setting of the transition back to its start value.")),
        _ => return None,
    })
}

fn effect_rows(key: &str) -> Option<Explain> {
    let found = match key {
        "transitionDuration.value" => Explain::new(tl!(
            "How long this transition lasts after OK, as far as its clips allow. For sound it counts audio samples while Edit Audio Between Frames is on."
        )),
        "effectControls.ruler" => Explain::new(tl!("Click or drag here to move the playhead inside this clip. Hold Shift to make it jump to keyframes.")),
        "effectControls.graphicTimeHint" => {
            Explain::new(tl!("Only information, clicking does nothing. It tells how this graphic's animation and the clip's effects follow time."))
        }

        "effectControls.motion.position.x" => Explain::new(tl!("Moves the picture of the selected clip left or right. Drag sideways or type a number.")),
        "effectControls.motion.position.y" => Explain::new(tl!("Moves the picture of the selected clip up or down. Drag sideways or type a number.")),
        "effectControls.motion.anchor.x" => Explain::new(tl!("Moves left or right the point of the picture that it turns and grows around.")),
        "effectControls.motion.anchor.y" => Explain::new(tl!("Moves up or down the point of the picture that it turns and grows around.")),
        "effectControls.motion.scale" => Explain::new(tl!("Makes the picture of the selected clip bigger or smaller, in percent.")),
        "effectControls.motion.scale_width" => Explain::new(tl!("Makes only the width of the picture bigger or smaller.")),
        "effectControls.motion.uniform_scale" => Explain::new(tl!("On: width and height change size together. Off: you can change each one alone.")),
        "effectControls.motion.rotation" => Explain::new(tl!("Turns the picture of the selected clip, in degrees.")),
        "effectControls.motion.anti_flicker" => Explain::new(tl!("This number is saved with the clip, but it does not change the picture yet.")),
        "effectControls.motion.motion_blur" => {
            Explain::new(tl!("Blurs the picture while keyframes here move it, as a real camera does. Without keyframes nothing changes."))
        }
        "effectControls.motion.shutter_angle" => Explain::new(tl!("Sets how strong the motion blur is. A bigger angle gives a longer blur.")),
        "effectControls.opacity.opacity" => Explain::new(tl!("Sets how solid the picture is. At 0% you cannot see it; lower tracks show through.")),
        "effectControls.opacity.blend" => Explain::new(tl!("Chooses how the colors of this clip mix with the picture on the tracks below.")),
        "effectControls.crop.left" => Explain::new(tl!("Cuts away part of the picture from the left edge, in percent.")),
        "effectControls.crop.top" => Explain::new(tl!("Cuts away part of the picture from the top edge, in percent.")),
        "effectControls.crop.right" => Explain::new(tl!("Cuts away part of the picture from the right edge, in percent.")),
        "effectControls.crop.bottom" => Explain::new(tl!("Cuts away part of the picture from the bottom edge, in percent.")),
        "effectControls.crop.zoom" => Explain::new(tl!("Stretches what is left after cropping so that it fills the frame. This can change its shape.")),
        "effectControls.crop.feather" => Explain::new(tl!("Makes the cut edges soft. It has no effect while Zoom is on.")),
        "effectControls.time_remap.speed" => {
            Explain::new(tl!("This number is saved, but playback does not use it yet. To change the clip's speed, use Speed/Duration."))
        }

        "effectControls.effect.time_remap.gate" => Explain::new(tl!("Turns this group off or on. It does not change how the clip plays yet.")),
        k if like("effectControls.effect.*.gate", k) => Explain::new(tl!("Turns this effect off or on for the selected clip. Its settings are kept.")),
        k if like("effectControls.effect.*.reset", k) => {
            Explain::new(tl!("Puts all settings of this effect back to start values. Animated ones get that value as a keyframe at the playhead."))
        }
        k if like("effectControls.effect.*.twirl", k) => Explain::new(tl!("Shows or hides the settings of this effect.")),
        k if like("effectControls.effect.*.edit", k) => Explain::new(tl!("Opens a window where you edit this audio effect with graphs and sliders.")),

        k if standard_effect(k) => Explain::new(tl!(
            "Click to select this effect, to copy or cut it. Pasted on this clip alone, the copy goes under it. Drag it up or down to change the order."
        )),

        // a graph has keyframes of its own, which also move up and down
        k if like("effectControls.*.keyframe.*", k) && !k.contains(".graph.") => {
            Explain::new(tl!("Drag to move this keyframe (a saved value) inside the clip. Hold Alt to copy it. Right-click for more."))
                .needs(tl!("Another setting of this effect turns it off."))
        }
        k if still_lane(k) => Explain::new(tl!("This setting cannot have keyframes (saved values). Drag a box from here to select those of other settings."))
            .needs(tl!("Another setting of this effect turns it off.")),
        k if like("effectControls.*.lane", k) => {
            Explain::new(tl!("Shows the keyframes (saved values) of this setting over time. Drag a box around several to select them."))
                .needs(tl!("Another setting of this effect turns it off."))
        }
        k if ultra_key_slider(k, ".stopwatch") => {
            Explain::new(tl!("Turns animation on or off, and Setting to Custom. On saves a keyframe (a value at one moment). Off deletes all its keyframes."))
        }
        k if ultra_key_slider(k, ".reset") => Explain::new(tl!(
            "Puts this setting back to its start value, and Setting to Custom. If it is animated, saves that value as a keyframe at the playhead."
        )),
        k if like("effectControls.*.stopwatch", k) => Explain::new(tl!(
            "Turns animation on or off. On saves a keyframe (a value at one moment). Off deletes all its keyframes; the value shown now stays."
        )),
        k if like("effectControls.*.prevKeyframe", k) => {
            Explain::new(tl!("Moves the playhead back to the previous keyframe of this setting.")).needs(tl!("There is none before the playhead."))
        }
        k if like("effectControls.*.nextKeyframe", k) => {
            Explain::new(tl!("Moves the playhead forward to the next keyframe of this setting.")).needs(tl!("There is none after the playhead."))
        }
        k if ultra_key_slider(k, ".addKeyframe") => {
            Explain::new(tl!("Adds a keyframe (a saved value) at the playhead, or removes the one that is there. Sets Setting to Custom."))
        }
        k if like("effectControls.*.addKeyframe", k) => Explain::new(tl!("Adds a keyframe (a saved value) at the playhead, or removes the one that is there.")),
        k if like("effectControls.*.position.graphs", k) => {
            Explain::new(tl!("Shows or hides separate rows for left-right (X) and up-down (Y), and a speed graph when the position is animated."))
        }
        k if like("effectControls.*.graphs", k) => Explain::new(tl!("Shows or hides the graph of how this setting changes over time.")),
        k if like("effectControls.*.graph.height", k) || like("effectControls.*.graph.velocityHeight", k) => {
            Explain::new(tl!("Drag up or down to make the graph shorter or taller."))
        }
        k if like("effectControls.*.twirl", k) => Explain::new(tl!("Shows or hides the settings in this group.")),
        k if like("effectControls.*.reset", k) => {
            Explain::new(tl!("Puts this setting back to its start value. If it is animated, saves that value as a keyframe at the playhead."))
        }
        k if like("effectControls.*.eyedropper", k) => {
            Explain::new(tl!("Click this, then click in the Program monitor to take a color from the picture. Click again to stop."))
        }
        k if like("effectControls.*.swatch", k) => Explain::new(tl!("Opens a color picker for this setting of the effect.")),
        k if like("effectControls.*.stabilize", k) => Explain::new(tl!(
            "Studies the selected clip to steady a shaky picture. Click again while it works to stop it. After changing a setting, run it again."
        )),
        _ => return None,
    };
    // the rows of these three are greyed out by another setting; their arrows also when no keyframe is that way
    Some(if key.ends_with("Keyframe") {
        found
    } else if like("effectControls.*.scale_width*", key) || key.ends_with(".scale_width") {
        found.needs(tl!("Turn off Uniform Scale first."))
    } else if key.starts_with("effectControls.motion.shutter_angle") {
        found.needs(tl!("Turn on Motion Blur first."))
    } else if key.starts_with("effectControls.color_key.thin.") {
        found.needs(tl!("Turn on Remove Fringe first."))
    } else {
        found
    })
}

/// Whether `key` is the header of an effect that can be moved among the others, cut and pasted: not of Motion and the other
/// fixed ones, nor of a title's layer.
fn standard_effect(key: &str) -> bool {
    let def = key.strip_prefix("effectControls.effect.").and_then(filmcraft_project::find_effect);
    def.is_some_and(|def| !def.intrinsic && !filmcraft_project::graphic::is_layer_id(def.id))
}

/// Whether `key` is the lane of a setting that cannot have keyframes, such as a switch or a list: every row has a lane.
fn still_lane(key: &str) -> bool {
    let row = key.strip_prefix("effectControls.").and_then(|key| key.strip_suffix(".lane")).and_then(|row| row.split_once('.'));
    let param = row.and_then(|(effect, param)| filmcraft_project::find_effect(effect)?.param(param));
    param.is_some_and(|param| !param.animatable)
}

/// Whether `key` is the `part` of an Ultra Key slider that its ready Settings fill: a change of one makes Setting Custom.
fn ultra_key_slider(key: &str, part: &str) -> bool {
    let slider = key.strip_prefix("effectControls.ultra_key.").and_then(|slider| slider.strip_suffix(part));
    let filled = filmcraft_project::effect::ultra_key_setting(0).unwrap_or_default();
    slider.is_some_and(|slider| filled.iter().any(|(id, _)| *id == slider))
}

fn masks(key: &str) -> Option<Explain> {
    Some(match key {
        "effectControls.opacity.mask.ellipse" => {
            Explain::new(tl!("Adds an oval mask (a shape that hides part of the picture): the clip then shows only inside it."))
        }
        "effectControls.opacity.mask.rectangle" => {
            Explain::new(tl!("Adds a rectangle mask (a shape that hides part of the picture): the clip then shows only inside it."))
        }
        k if like("effectControls.*.mask.ellipse", k) => {
            Explain::new(tl!("Adds an oval mask (a shape that limits where it works): this effect then applies only inside it."))
        }
        k if like("effectControls.*.mask.rectangle", k) => {
            Explain::new(tl!("Adds a rectangle mask (a shape that limits where it works): this effect then applies only inside it."))
        }
        k if like("effectControls.*.mask.pen", k) => {
            Explain::new(tl!("Draw your own mask shape by clicking points in the Program monitor. Click again to drop an unfinished shape."))
        }
        k if like("effectControls.*.track.back", k) => {
            Explain::new(tl!("Makes the mask follow the picture back to the clip start, replacing mask path keyframes. Click again to stop."))
        }
        k if like("effectControls.*.track.backFrame", k) => Explain::new(tl!(
            "Makes the mask follow the picture one frame back, replacing the mask path keyframe there. While tracking runs, a click stops it."
        )),
        k if like("effectControls.*.track.fwdFrame", k) => Explain::new(tl!(
            "Makes the mask follow the picture one frame forward, replacing the mask path keyframe there. While tracking runs, a click stops it."
        )),
        k if like("effectControls.*.track.fwd", k) => {
            Explain::new(tl!("Makes the mask follow the picture to the clip end, replacing mask path keyframes. Click again to stop."))
        }
        k if like("effectControls.*.trackMethod", k) => Explain::new(tl!("Chooses what mask tracking follows: movement only, or also turning and size.")),
        k if like("effectControls.*.mode", k) && k.contains(".mask") => Explain::new(tl!("Chooses how this mask combines with the other masks of the effect.")),
        k if like("effectControls.opacity.mask*.inverted", k) => {
            Explain::new(tl!("Swaps inside and outside: the clip then shows only outside the mask shape."))
        }
        k if like("effectControls.*.inverted", k) && k.contains(".mask") => {
            Explain::new(tl!("Swaps inside and outside: the effect then applies outside the mask shape."))
        }
        k if like("program.mask.vertex.*", k) => Explain::new(if cfg!(target_os = "macos") {
            tl!("Drag to move this mask point. Alt-click makes it a corner or smooth. Cmd-click deletes it; at least 3 points stay.")
        } else {
            tl!("Drag to move this mask point. Alt-click makes it a corner or smooth. Ctrl-click deletes it; at least 3 points stay.")
        }),
        "program.mask.offset.0" => Explain::new(tl!("Drag to make the edge of the selected mask softer or harder.")),
        "program.mask.offset.1" => Explain::new(tl!("Drag to make the selected mask area bigger or smaller.")),
        k if like("program.mask.widget.*", k) => Explain::new(tl!("Drag to make the sharp corners of the selected mask round.")),
        _ => return None,
    })
}

fn properties(key: &str) -> Option<Explain> {
    Some(match key {
        "properties.motion.position.value.x" => Explain::new(tl!("Moves the picture of the selected clip left or right.")),
        "properties.motion.position.value.y" => Explain::new(tl!("Moves the picture of the selected clip up or down.")),
        "properties.motion.anchor.value.x" => Explain::new(tl!("Moves left or right the point of the picture that it turns and grows around.")),
        "properties.motion.anchor.value.y" => Explain::new(tl!("Moves up or down the point of the picture that it turns and grows around.")),
        "properties.motion.scale.value" => Explain::new(tl!("Makes the picture of the selected clip bigger or smaller, in percent.")),
        "properties.motion.rotation.value" => Explain::new(tl!("Turns the picture of the selected clip, in degrees.")),
        "properties.opacity.opacity.value" => Explain::new(tl!("Sets how solid the picture is. At 0% you cannot see it; lower tracks show through.")),
        "properties.crop.left.value" => Explain::new(tl!("Cuts away part of the picture from the left edge, in percent.")),
        "properties.crop.top.value" => Explain::new(tl!("Cuts away part of the picture from the top edge, in percent.")),
        "properties.crop.right.value" => Explain::new(tl!("Cuts away part of the picture from the right edge, in percent.")),
        "properties.crop.bottom.value" => Explain::new(tl!("Cuts away part of the picture from the bottom edge, in percent.")),
        "properties.volume.level.value" => Explain::new(tl!("Makes the sound of the selected clip louder or quieter, in decibels.")),
        "properties.panner.balance.value" => Explain::new(tl!("Moves the sound of the selected clip toward the left or right speaker.")),
        "properties.speed" => Explain::new(tl!("Opens a window to change the speed or length of the clip, or to play it backwards.")),
        "properties.section.Transform" => Explain::new(tl!("Shows or hides the settings for size, place, turning and opacity.")),
        "properties.section.Crop" => Explain::new(tl!("Shows or hides the settings that cut away the edges of the picture.")),
        "properties.section.Audio" => Explain::new(tl!("Shows or hides the sound settings of the selected clip.")),
        k if like("properties.*.addKeyframe", k) => {
            Explain::new(tl!("Adds a keyframe (a saved value) at the playhead, or removes the one that is there. Keyframes animate the setting."))
        }
        k if like("properties.*.prevKeyframe", k) => {
            Explain::new(tl!("Moves the playhead back to the previous keyframe of this setting.")).needs(tl!("There is none before the playhead."))
        }
        k if like("properties.*.nextKeyframe", k) => {
            Explain::new(tl!("Moves the playhead forward to the next keyframe of this setting.")).needs(tl!("There is none after the playhead."))
        }
        _ => return None,
    })
}

fn color(key: &str) -> Option<Explain> {
    Some(match key {
        "scopes.wrench" => Explain::new(tl!("Opens the settings of the scopes (graphs that measure the picture). The video does not change.")),
        "scopes.clamp" => Explain::new(tl!("Holds the scope graphs inside the normal range, 0 to 100%. The video does not change.")),
        "scopes.scale" => Explain::new(tl!("Chooses the units of the scope graphs: 8 Bit, Float or HDR. The video does not change.")),

        "colorDialog.autoToneMap" => {
            Explain::new(tl!("Converts very bright (HDR) and flat (log) footage to fit a normal picture. It applies when you press OK."))
        }
        "colorDialog.wideGamut" => Explain::new(tl!("Mixes the sequence's picture with a wider range of colors. It applies when you press OK.")),
        "colorDialog.space.auto" => Explain::new(tl!("Reads the colors as the media file itself says. It applies when you press OK.")),
        k if like("colorDialog.space.*", k) => {
            Explain::new(tl!("Treats the chosen media as recorded in this color format. It applies when you press OK; the file is not changed."))
        }
        k if like("colorDialog.working.*", k) => Explain::new(tl!("Makes the whole sequence work in this color standard. It applies when you press OK.")),
        "colorDialog.hlgSdr.ootf" => {
            Explain::new(tl!("Converts HLG (a kind of HDR) to a normal picture the way Apple devices and phones do. It applies when you press OK."))
        }
        "colorDialog.hlgSdr.bt2446" => {
            Explain::new(tl!("Converts HLG (a kind of HDR) to a normal picture by the method used in TV broadcasting. It applies when you press OK."))
        }

        "lumetri.add" => Explain::new(tl!("Adds the color correction effect to the selected clip, so you can change its colors.")),
        "lumetri.enabled" => Explain::new(tl!("Turns this color correction effect off or on for the selected clip. Its settings are kept.")),
        k if like("lumetri.switch.*", k) => Explain::new(tl!("Turns this part of the color correction off or on. Its settings are kept.")),
        k if like("lumetri.section.*", k) => Explain::new(tl!("Shows or hides the settings of this part of the color correction.")),
        "lumetri.input_lut" | "effectControls.lumetri.input_lut" => {
            Explain::new(tl!("Chooses a LUT (a ready color conversion) applied first, mostly to make flat log footage look normal."))
        }
        "lumetri.look_lut" | "effectControls.lumetri.look_lut" => {
            Explain::new(tl!("Chooses a LUT (a ready color table) that gives the clip a style. Browse loads your own file."))
        }
        "lumetri.curveChannel.0" => Explain::new(tl!("The curve below then changes brightness.")),
        "lumetri.curveChannel.1" => Explain::new(tl!("The curve below then changes only the red part of the picture.")),
        "lumetri.curveChannel.2" => Explain::new(tl!("The curve below then changes only the green part of the picture.")),
        "lumetri.curveChannel.3" => Explain::new(tl!("The curve below then changes only the blue part of the picture.")),
        "lumetri.match.comparisonView" => Explain::new(tl!("Shows a second frame beside the current one in the Program monitor, to compare colors.")),
        "lumetri.match.reference" => Explain::new(tl!("Sets the time of the frame whose colors you want to copy. It must be outside this clip.")),
        "lumetri.match.faceDetection" => Explain::new(tl!("When matching colors, keeps skin colors from changing too much.")),
        "lumetri.match.apply" => Explain::new(tl!(
            "Makes the frame at the playhead look like the reference frame. Replaces the clip's color wheels and Saturation, also their keyframes."
        )),
        k if k.starts_with("lumetri.wheel.") => return color_wheel(k),
        k if k.starts_with("lumetri.curve.") => return color_curve(k),
        k => return color_slider(slider(k.strip_prefix("lumetri.param.")?)),
    })
}

fn color_wheel(key: &str) -> Option<Explain> {
    Some(Explain::new(match key.strip_prefix("lumetri.wheel.")? {
        "wheel_shadows" => tl!("Drag inside to push the dark parts toward a color. The slider beside it makes them brighter or darker. Double-click resets."),
        "wheel_midtones" => {
            tl!("Drag inside to push the middle tones toward a color. The slider beside it makes them brighter or darker. Double-click resets.")
        }
        "wheel_highlights" => {
            tl!("Drag inside to push the bright parts toward a color. The slider beside it makes them brighter or darker. Double-click resets.")
        }
        _ => return None,
    }))
}

fn color_curve(key: &str) -> Option<Explain> {
    Some(Explain::new(match key.strip_prefix("lumetri.curve.")? {
        "curve_luma" => {
            tl!("Drag up to make the picture brighter, down for darker. Left is the dark parts, right the bright ones. Right-click a point to remove it.")
        }
        "curve_red" => tl!("Drag up for more red, down for less. Left is the dark parts, right the bright ones. Right-click a point to remove it."),
        "curve_green" => tl!("Drag up for more green, down for less. Left is the dark parts, right the bright ones. Right-click a point to remove it."),
        "curve_blue" => tl!("Drag up for more blue, down for less. Left is the dark parts, right the bright ones. Right-click a point to remove it."),
        "hue_vs_sat" => tl!("Drag up at a color to make that color stronger, down to make it weaker. Right-click a point to remove it."),
        "hue_vs_hue" => tl!("Drag up or down at a color to turn that color into another one. Right-click a point to remove it."),
        "hue_vs_luma" => tl!("Drag up at a color to make that color brighter, down to make it darker. Right-click a point to remove it."),
        "luma_vs_sat" => {
            tl!("Drag up for stronger colors, down for weaker. Left is the dark parts, right the bright ones. Right-click a point to remove it.")
        }
        "sat_vs_sat" => {
            tl!("Drag up for stronger colors, down for weaker. Left is the weak colors, right the strong ones. Right-click a point to remove it.")
        }
        _ => return None,
    }))
}

fn color_slider(param: &str) -> Option<Explain> {
    Some(Explain::new(match param {
        "temperature" => tl!("Makes the picture colder (blue) or warmer (orange)."),
        "tint" => tl!("Moves the colors of the picture toward green or toward pink."),
        "saturation" | "creative_sat" => tl!("Makes all colors stronger or weaker. At 0 the picture is black and white."),
        "exposure" => tl!("Makes the whole picture brighter or darker."),
        "contrast" => tl!("Makes the difference between dark and bright parts bigger or smaller."),
        "highlights" => tl!("Makes the bright parts of the picture brighter or darker."),
        "shadows" => tl!("Makes the dark parts of the picture brighter or darker."),
        "whites" => tl!("Makes the very brightest parts of the picture brighter or darker."),
        "blacks" => tl!("Makes the very darkest parts of the picture brighter or darker."),
        "hdr_white" => tl!("Sets the brightness that the sliders of this part treat as white, for HDR (very bright) pictures."),
        "hdr_specular" => tl!("Makes only the light above HDR White, such as reflections, brighter or darker."),
        "look" => tl!("Gives the picture a ready style, such as warm film or black and white. A Look LUT, if one is chosen, is used instead."),
        "hsl_show_mask" => tl!("Shows which parts of the picture this section changes. Set it back to Off when you are done: exports show it too."),
        "look_intensity" => tl!("Sets how strongly the chosen look is applied."),
        "faded_film" => tl!("Makes the picture look like old faded film."),
        "sharpen" => tl!("Makes edges and details sharper, or softer below 0."),
        "vibrance" => tl!("Makes weak colors stronger, or weaker below 0. It changes strong colors less."),
        "curves_hdr_range" => tl!("Sets the brightest level that the curves cover in an HDR sequence."),
        "hsl_hue" => tl!("Chooses the color that the changes in this part will affect."),
        "hsl_hue_range" => tl!("Sets how many similar colors around the chosen one are also changed."),
        "hsl_sat_min" => tl!("Leaves out colors weaker than this from the selected area."),
        "hsl_luma_min" => tl!("Leaves out parts darker than this from the selected area."),
        "hsl_luma_max" => tl!("Leaves out parts brighter than this from the selected area."),
        "hsl_soft" => tl!("Makes the edge of the selected colors softer."),
        "hsl_denoise" => tl!("Removes small spots from the selected area."),
        "hsl_blur" => tl!("Blurs the edge of the selected area."),
        "hsl_temp" => tl!("Makes only the selected colors colder or warmer."),
        "hsl_tint" => tl!("Moves only the selected colors toward green or pink."),
        "hsl_sat" => tl!("Makes only the selected colors stronger or weaker."),
        "hsl_hue_shift" => tl!("Changes the selected colors into other colors."),
        "vignette_amount" => tl!("Makes the corners of the picture darker (below 0) or lighter."),
        "vignette_midpoint" => tl!("Sets how far from the center the darker or lighter corners begin."),
        "vignette_roundness" => tl!("Changes the shape of the corner shading: a circle above 0, a longer oval below 0."),
        "vignette_feather" => tl!("Makes the edge of the corner shading softer or harder."),
        _ => return None,
    }))
}

fn sound(key: &str) -> Option<Explain> {
    Some(match key {
        "essentialSound.type.Dialogue" => Explain::new(tl!(
            "Marks the selected audio clips as speech and shows the tools for voices. Clips of another type lose their settings from this panel."
        )),
        "essentialSound.type.Music" => Explain::new(tl!(
            "Marks the selected audio clips as music and shows the tools for music. Clips of another type lose their settings from this panel."
        )),
        "essentialSound.type.SFX" => Explain::new(tl!(
            "Marks the selected audio clips as sound effects and shows the tools for them. Clips of another type lose their settings from this panel."
        )),
        "essentialSound.type.Ambience" => Explain::new(tl!(
            "Marks the selected audio clips as background sound and shows the tools for it. Clips of another type lose their settings from this panel."
        )),
        "essentialSound.clearType" => {
            Explain::new(tl!("Removes the audio type from the selected clips and the sound settings made in this panel. Volume keyframes from ducking stay."))
        }
        "essentialSound.tab.Browse" => Explain::new(tl!("Shows the ready sound settings (presets) of each audio type.")),
        "essentialSound.tab.Edit" => Explain::new(tl!("Shows the sound settings of the selected audio clips.")),
        "essentialSound.preset" => {
            Explain::new(tl!("Applies a ready set of sound settings to the selected clips, replacing the current ones. Clip Volume and Mute stay."))
        }
        "essentialSound.preset.save" => Explain::new(tl!(
            "Asks for a name, then saves these sound settings as your own preset, without Clip Volume and Mute. The same name replaces the old one."
        )),
        "essentialSound.preset.ok" => Explain::new(tl!(
            "Saves these sound settings under this name. Your own preset of this audio type with the same name is replaced for good; Undo cannot help."
        )),
        "essentialSound.preset.delete" => {
            Explain::new(tl!("Deletes your own preset shown in the list. This cannot be undone.")).needs(tl!("Ready-made presets cannot be deleted."))
        }
        "essentialSound.autoMatch" => Explain::new(tl!("Measures the selected clips and changes their volume to the standard loudness for their audio type."))
            .needs(tl!("Turn this section on first.")),
        "essentialSound.generateDucking" => Explain::new(tl!("Lowers these clips while the chosen kinds of sound play. It replaces their volume keyframes."))
            .needs(tl!("Turn Ducking on first.")),
        "essentialSound.ducking.against.Dialogue" => {
            Explain::new(tl!("Sets whether these clips get quieter while speech plays. It works after you click Generate Keyframes."))
                .needs(tl!("Turn Ducking on first."))
        }
        "essentialSound.ducking.against.Music" => {
            Explain::new(tl!("Sets whether these clips get quieter while music plays. It works after you click Generate Keyframes."))
                .needs(tl!("Turn Ducking on first."))
        }
        "essentialSound.ducking.against.SFX" => {
            Explain::new(tl!("Sets whether these clips get quieter while sound effects play. It works after you click Generate Keyframes."))
                .needs(tl!("Turn Ducking on first."))
        }
        "essentialSound.ducking.against.Ambience" => {
            Explain::new(tl!("Sets whether these clips get quieter while background sound plays. It works after you click Generate Keyframes."))
                .needs(tl!("Turn Ducking on first."))
        }
        "essentialSound.ducking.against.Untagged" => {
            Explain::new(tl!("Sets whether these clips get quieter while clips with no audio type play. It works after you click Generate Keyframes."))
                .needs(tl!("Turn Ducking on first."))
        }
        "essentialSound.repair.noise.on" => {
            Explain::new(tl!("Lowers constant background noise in the selected clips.")).needs(tl!("Turn this section on first."))
        }
        "essentialSound.repair.rumble.on" => {
            Explain::new(tl!("Removes very low shaking sounds from the selected clips.")).needs(tl!("Turn this section on first."))
        }
        "essentialSound.repair.dehum.on" => {
            Explain::new(tl!("Removes the steady hum of electric power from the selected clips.")).needs(tl!("Turn this section on first."))
        }
        k if like("essentialSound.repair.humHz*", k) => {
            Explain::new(tl!("Chooses the pitch of the hum to remove. It depends on the electric power where you recorded."))
                .needs(tl!("Turn on Repair and DeHum first."))
        }
        "essentialSound.repair.deess.on" => {
            Explain::new(tl!("Softens sharp S sounds in speech in the selected clips.")).needs(tl!("Turn this section on first."))
        }
        "essentialSound.repair.reverb.on" => Explain::new(tl!("Lowers the echo of the room in the selected clips.")).needs(tl!("Turn this section on first.")),
        "essentialSound.clarity.dynamics.on" => {
            Explain::new(tl!("Makes quiet and loud parts of the voice closer in level.")).needs(tl!("Turn this section on first."))
        }
        "essentialSound.clarity.eq.on" => {
            Explain::new(tl!("Changes the strength of low and high sounds with the chosen preset.")).needs(tl!("Turn this section on first."))
        }
        "essentialSound.clarity.enhance.on" => {
            Explain::new(tl!("Makes speech in the selected clips clearer and easier to understand.")).needs(tl!("Turn this section on first."))
        }
        k if like("essentialSound.clarity.enhanceTone*", k) => {
            Explain::new(tl!("Chooses whether speech is made clearer for a low or a high voice.")).needs(tl!("Turn on Clarity and Enhance Speech first."))
        }
        "essentialSound.clarity.eqPreset" => {
            Explain::new(tl!("Chooses which ready EQ shape is used: which pitches get louder or quieter.")).needs(tl!("Turn on Clarity and EQ first."))
        }
        "essentialSound.creative.reverbPreset" => {
            Explain::new(tl!("Chooses what kind of room the added echo sounds like.")).needs(tl!("Turn on Creative and Reverb first."))
        }
        "essentialSound.creative.reverb.on" => Explain::new(tl!("Adds the echo of a room to the selected clips.")).needs(tl!("Turn this section on first.")),
        "essentialSound.creative.width.on" => {
            Explain::new(tl!("Spreads the sound wider between the left and right speakers.")).needs(tl!("Turn this section on first."))
        }
        "essentialSound.volume.on" => Explain::new(tl!("Turns this panel's volume change on or off for the selected clips.")),
        "essentialSound.mute" => Explain::new(tl!("Silences the selected clips, or lets you hear them again.")),
        "essentialSound.section.Ducking.toggle" => {
            Explain::new(tl!("Turns on or off the tools that lower these clips while other sound plays. Volume keyframes already made stay."))
        }
        k if like("essentialSound.section.*.toggle", k) => Explain::new(tl!("Turns this group of sound changes off or on. Its settings are kept.")),
        k if like("essentialSound.section.*", k) => Explain::new(tl!("Shows or hides the settings of this group.")),
        _ => return None,
    })
}

/// The amounts of the Essential Sound panel.
fn sound_amount(key: &str) -> Option<Explain> {
    let what = match slider(key.strip_prefix("essentialSound.")?) {
        "repair.noise.amount" => tl!("Sets how strongly constant background noise is lowered."),
        "repair.rumble.amount" => tl!("Sets how strongly very low shaking sounds are lowered."),
        "repair.dehum.amount" => tl!("Sets how strongly the hum of electric power is lowered."),
        "repair.deess.amount" => tl!("Sets how strongly sharp S sounds are softened."),
        "repair.reverb.amount" => tl!("Sets how strongly the echo of the room is lowered."),
        "clarity.dynamics.amount" => tl!("Sets how close together the quiet and loud parts of the voice are brought."),
        "clarity.eq.amount" => tl!("Sets how strongly the chosen EQ preset changes the sound."),
        "clarity.enhance.amount" => tl!("Sets how strongly speech is made clearer."),
        "creative.reverb.amount" => tl!("Sets how much room echo is added."),
        "creative.width.amount" => tl!("Sets how far the sound is spread between the left and right speakers."),
        "ducking.sensitivity" => {
            return Some(
                Explain::new(tl!("Sets how quiet the other sound may be and still lower these clips. A higher number reacts to quieter sound."))
                    .needs(tl!("Turn Ducking on first.")),
            );
        }
        "ducking.reduceDb" => {
            return Some(
                Explain::new(tl!("Sets how much quieter these clips get while the other sound plays, in dB (a unit of loudness)."))
                    .needs(tl!("Turn Ducking on first.")),
            );
        }
        "ducking.fadeS" => {
            return Some(Explain::new(tl!("Sets how long the volume takes to go down and to come back up.")).needs(tl!("Turn Ducking on first.")));
        }
        "pan.value" => {
            return Some(
                Explain::new(tl!("Moves the sound of the selected clips toward the left or right speaker. 0 is the middle."))
                    .needs(tl!("Turn this section on first.")),
            );
        }
        "volume.levelDb" => {
            return Some(Explain::new(tl!("Makes the selected clips louder (above 0) or quieter (below 0), in dB.")).needs(tl!("Turn on Clip Volume first.")));
        }
        "volume.levelDb.value" => {
            return Some(Explain::new(tl!(
                "The volume change of the selected clips in dB (a unit of loudness). It can be changed only while Clip Volume is on."
            )));
        }
        _ => return None,
    };
    Some(Explain::new(what).needs(tl!("Turn on this section and this tool first.")))
}

/// A value in the window of an audio effect: `id` is the parameter.
fn fx_value(effect: &str, id: &str) -> Explain {
    let graphic_eq = effect.starts_with("graphic_eq");
    let multiband = effect == "multiband_compressor";
    Explain::new(match (effect, id) {
        ("parametric_eq", "master_gain") => tl!("Makes the whole sound louder or quieter after all bands. 0 dB changes nothing."),
        ("parametric_eq", "hp_freq") => tl!("Sound below this pitch is cut away. A higher number cuts more."),
        ("parametric_eq", "lp_freq") => tl!("Sound above this pitch is cut away. A lower number cuts more."),
        ("parametric_eq", "low_freq") => tl!("This band changes the sounds below this pitch."),
        ("parametric_eq", "high_freq") => tl!("This band changes the sounds above this pitch."),
        ("parametric_eq", "low_q" | "high_q") => tl!("Sets how suddenly this band begins. A higher number is steeper."),
        ("parametric_eq", id) if id.ends_with("_freq") => tl!("The pitch in the middle of this band, in Hz. A higher number is a higher sound."),
        ("parametric_eq", id) if id.ends_with("_q") => tl!("Sets how narrow this band is. A higher number changes fewer sounds around its pitch."),
        ("parametric_eq", id) if id.ends_with("_gain") => tl!("Makes the sounds of this band louder (above 0) or quieter (below 0)."),
        ("parametric_eq", id) if id.ends_with("_slope") => tl!("Sets how suddenly the sound is cut away. A higher number cuts more sharply."),
        (_, "gain") if graphic_eq => tl!("Makes the whole sound louder or quieter after all bands. 0 dB changes nothing."),
        (_, id) if graphic_eq && id.starts_with('b') => tl!("Makes the sounds near this pitch louder (above 0) or quieter (below 0)."),
        ("dynamics_rack", "gate_threshold") => tl!("Sound quieter than this level is silenced by the gate."),
        ("dynamics_rack", "gate_attack") => tl!("Sets how fast the gate opens when the sound gets loud enough, in milliseconds."),
        ("dynamics_rack", "gate_release") => tl!("Sets how fast the gate closes when the sound gets quiet, in milliseconds."),
        ("dynamics_rack", "gate_hold") => tl!("Sets how long the gate stays open after the sound gets quiet, in milliseconds."),
        ("dynamics_rack", "comp_makeup") => tl!("Makes the sound louder again after the compressor has made it quieter."),
        ("dynamics_rack", "exp_threshold") => tl!("Sound quieter than this level is made even quieter."),
        ("dynamics_rack", "exp_ratio") => tl!("Sets how much quieter the quiet sound gets. 1 changes nothing."),
        (_, "lim_threshold") if multiband || effect == "dynamics_rack" => tl!("The limiter stops the sound from going above this level."),
        (_, "output") if multiband || effect == "dynamics_rack" => tl!("Makes the sound louder or quieter at the end of this effect. 0 dB changes nothing."),
        (_, id) if multiband && id.starts_with("xo") => tl!("The pitch where one band ends and the next begins."),
        (_, id) if multiband && id.ends_with("_gain") => tl!("Makes the sounds of this band louder (above 0) or quieter (below 0)."),
        (_, id) if (multiband || effect == "dynamics_rack") && id.ends_with("_threshold") => {
            tl!("Sound louder than this level is made quieter. A lower number changes more of the sound.")
        }
        (_, id) if (multiband || effect == "dynamics_rack") && id.ends_with("_ratio") => {
            tl!("Sets how much quieter the loud sound gets. 1 changes nothing.")
        }
        (_, id) if (multiband || effect == "dynamics_rack") && id.ends_with("_attack") => {
            tl!("Sets how fast loud sound is made quieter, in milliseconds.")
        }
        (_, id) if (multiband || effect == "dynamics_rack") && id.ends_with("_release") => {
            tl!("Sets how fast the normal level comes back after a loud sound, in milliseconds.")
        }
        _ => tl!("Changes this one setting of the effect. Listen to the result; Undo takes it back."),
    })
}

/// The settings that have no text of their own above: a value of an effect, of a mask or of a transition.
fn setting(key: &str) -> Option<Explain> {
    if let Some(param) = transition_part(key).and_then(|part| part.strip_prefix("param.")) {
        let changes = Explain::new(tl!("Changes this one setting of the transition. Play over the cut to see the result; Undo takes it back."));
        // two settings wait for another one
        return match param.split_once('.').map_or(param, |(id, _)| id) {
            "" => None,
            "motion_blur" => Some(changes.needs(tl!("Turn on Motion Blur first."))),
            "angle" => Some(changes.needs(tl!("Set Roundness below 100 first."))),
            _ => Some(changes),
        };
    }
    let (effect, param) = key.strip_prefix("effectControls.")?.split_once('.')?;
    // the settings of a title's layer, the same as in the Properties panel
    if effect == "text" {
        return layer_setting(param.split_once('.')?.1);
    }
    if effect == TEXT_LAYER || effect == SHAPE_LAYER {
        return layer_setting(param);
    }
    let (id, part) = param.split_once('.').unwrap_or((param, ""));
    if id.strip_prefix("mask").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        return Some(Explain::new(match part.split_once('.').map_or(part, |(id, _)| id) {
            "feather" => tl!("Makes the edge of this mask softer. 0 is a sharp edge."),
            "opacity" => tl!("Sets how strongly this mask works. At 0% it does nothing."),
            "expansion" => tl!("Makes the area of this mask bigger (above 0) or smaller (below 0)."),
            _ => return None,
        }));
    }
    filmcraft_project::find_effect(effect)?.param(id)?;
    Some(match (effect, id) {
        ("volume", "level") => Explain::new(tl!("Makes the sound of the selected clip louder or quieter, in dB (decibels, a unit of loudness).")),
        ("channel_volume", "left") => Explain::new(tl!("Makes only the left channel of the clip's sound louder or quieter, in dB (a unit of loudness).")),
        ("channel_volume", "right") => Explain::new(tl!("Makes only the right channel of the clip's sound louder or quieter, in dB (a unit of loudness).")),
        ("volume" | "channel_volume", "bypass") => {
            Explain::new(tl!("While this is ticked, the settings of this group do not change the sound. They are kept."))
        }
        ("panner", "balance") => Explain::new(tl!("Moves the sound of the selected clip toward the left or right speaker. 0 is the middle.")),
        _ => match keying(effect, id).or_else(|| color_slider(id).filter(|_| effect == "lumetri")) {
            Some(found) => found,
            None => Explain::new(tl!("Changes this one setting of the effect on the clip. Watch or listen to the result; Undo takes it back."))
                .needs(tl!("Another setting of this effect turns it off.")),
        },
    })
}

/// The settings of the effects that make a part of the picture see-through.
fn keying(effect: &str, id: &str) -> Option<Explain> {
    let explain = Explain::new(match (effect, id) {
        ("ultra_key", "key_color") => tl!("The color of the green or blue screen. The parts in this color become see-through."),
        ("ultra_key", "output") => tl!(
            "Composite is the result, Alpha Channel shows in white what stays, Color Channel removes nothing. Set it back to Composite: exports show it too."
        ),
        ("ultra_key", "setting") => {
            tl!("All but Custom fill the sliders from Transparency to Luma with ready values, except those with keyframes. Moving one sets this to Custom.")
        }
        ("ultra_key", "transparency") => tl!("A higher number makes the screen more see-through. Changing it sets Setting to Custom."),
        ("ultra_key", "highlight") => tl!("A higher number keeps more of what is brighter than Key Color. Changing it sets Setting to Custom."),
        ("ultra_key", "shadow") => tl!("A higher number keeps more of what is darker than Key Color. Changing it sets Setting to Custom."),
        ("ultra_key", "tolerance") => tl!("A higher number also removes colors less like Key Color. Changing it sets Setting to Custom."),
        ("ultra_key", "pedestal") => tl!("A higher number removes more of the faint leftovers of the screen. Changing it sets Setting to Custom."),
        ("ultra_key", "choke") => tl!("A higher number cuts more off the edges of what stays. Changing it sets Setting to Custom."),
        ("ultra_key", "soften") => tl!("A higher number makes the edges of what stays softer. Changing it sets Setting to Custom."),
        ("ultra_key", "contrast") => tl!("A higher number makes the edges of what stays harder. Changing it sets Setting to Custom."),
        ("ultra_key", "mid_point") => {
            tl!("A higher number lets Contrast remove more of the edges. It does nothing while Contrast is 0. Changing it sets Setting to Custom.")
        }
        ("ultra_key", "desaturate") => {
            tl!("Makes the colors weaker where Spill works. It does nothing while Spill is 0. Changing it sets Setting to Custom.")
        }
        ("ultra_key", "range") => {
            tl!("A higher number counts more colors as spill. It does nothing while Spill is 0. Changing it sets Setting to Custom.")
        }
        ("ultra_key", "spill") => {
            tl!("Removes the tint of the screen from the soft edges beside removed parts. The rest keeps its color. Changing it sets Setting to Custom.")
        }
        ("ultra_key", "spill_luma") => {
            tl!("Gives back brightness that Spill takes away. It does nothing while Spill is 0. Changing it sets Setting to Custom.")
        }
        ("ultra_key", "cc_saturation") => tl!("Makes the colors of what stays stronger (above 100) or weaker (below 100)."),
        ("ultra_key", "cc_hue") => tl!("Turns the colors of what stays into other colors. 0 changes nothing."),
        ("ultra_key", "cc_luminance") => tl!("Makes what stays brighter (above 100) or darker (below 100)."),

        ("color_key", "color") => tl!("The color to remove. The parts in this color become see-through."),
        ("color_key", "tolerance") => tl!("A higher number also removes colors less like Key Color."),
        ("color_key", "thin") => tl!("Above 0 cuts back the edges of what stays. Below 0 grows them."),
        ("color_key", "feather") => tl!("A higher number makes the edges of what stays softer."),
        ("color_key", "fringe") => tl!("On: works out soft edges more finely and takes the removed color out of them."),

        ("luma_key", "threshold") => {
            tl!("What is brighter than this stays solid; from here down to Cutoff it fades out. With Key Out Brights, it counts down from white.")
        }
        ("luma_key", "cutoff") => tl!("What is darker than this becomes see-through. With Key Out Brights, it counts down from white, so bright parts go."),
        ("luma_key", "invert") => tl!("On: the bright parts of the picture become see-through. Off: the dark parts do."),
        ("luma_key", "fringe") => tl!("On: works out soft edges more finely and takes the removed black, or white with Key Out Brights, out of them."),

        ("logo_cutout", "keep_colors") => {
            tl!("Keeps the colors of solid parts. Glows, shadows and blurred edges may keep a light rim: then switch it off. Works with Remove Fringe on.")
        }

        ("track_matte", "matte") => tl!("Chooses the video track whose picture decides where this clip shows. With None, all of the clip shows."),
        ("track_matte", "composite") => {
            tl!("Matte Alpha shows this clip where the picture of the chosen track is solid, Matte Luma where that picture is bright.")
        }
        ("track_matte", "reverse") => tl!("Shows this clip where it was hidden by the chosen track, and hides it where it showed."),
        _ => return None,
    });
    Some(match (effect, id) {
        ("color_key", "thin") => explain.needs(tl!("Turn on Remove Fringe first.")),
        _ => explain,
    })
}

fn fx_editor(key: &str) -> Option<Explain> {
    let (effect, part) = key.strip_prefix("fxEditor.")?.split_once('.')?;
    if let Some(id) = part.strip_prefix("param.").or_else(|| part.strip_prefix("choice.")) {
        return Some(fx_value(effect, id.split_once('.').map_or(id, |(id, _)| id)));
    }
    Some(match part {
        "reset" => Explain::new(tl!("Sets all bands of this equalizer back to 0 dB. Master Gain stays as it is.")),
        "node.hp" => Explain::new(tl!("Drag to set below which pitch sound is cut away. Double-click turns this filter on or off.")),
        "node.lp" => Explain::new(tl!("Drag to set above which pitch sound is cut away. Double-click turns this filter on or off.")),
        p if like("node.*", p) => {
            Explain::new(tl!("Drag to set this band's pitch and level. The mouse wheel makes it narrower or wider. Double-click turns it on or off."))
        }
        "toggle.hp_on" => Explain::new(tl!("Turns on or off the filter that cuts away low sounds.")),
        "toggle.lp_on" => Explain::new(tl!("Turns on or off the filter that cuts away high sounds.")),
        "toggle.low_on" => Explain::new(tl!("Turns on or off the band that changes the level of all low sounds.")),
        "toggle.high_on" => Explain::new(tl!("Turns on or off the band that changes the level of all high sounds.")),
        "toggle.b1_on" | "toggle.b2_on" | "toggle.mid_on" | "toggle.b4_on" | "toggle.b5_on" if effect == "parametric_eq" => {
            Explain::new(tl!("Turns on or off this band, which changes sounds near one pitch."))
        }
        "toggle.gate_on" => Explain::new(tl!("Turns on or off the gate, which silences sound quieter than its Threshold.")),
        "toggle.comp_on" => Explain::new(tl!("Turns on or off the compressor, which makes loud parts quieter.")),
        "toggle.comp_auto" => Explain::new(tl!("Raises the level by itself to make up for what the compressor takes away.")),
        "toggle.exp_on" => Explain::new(tl!("Turns on or off the expander, which makes quiet sound even quieter.")),
        "toggle.lim_on" => Explain::new(tl!("Turns on or off the limiter, which stops the sound from going above a set level.")),
        "toggle.soft_clip" => Explain::new(tl!("Rounds off the loudest peaks gently instead of cutting them hard. It works only while the Limiter is on.")),
        "toggle.link" => Explain::new(tl!("Lowers the left and right channels by the same amount, so the sound does not move to a side.")),
        p if like("toggle.b*_solo", p) => Explain::new(tl!("Lets you hear only this band and other Solo bands. It changes the output until turned off.")),
        p if like("toggle.b*_bypass", p) => Explain::new(tl!("Lets this band pass unchanged, with no compression and no band gain.")),
        p if like("toggle.*", p) => Explain::new(tl!("Turns this one setting of the effect on or off. Listen to the result; Undo takes it back.")),
        p if like("xo.thumb.*", p) => Explain::new(tl!("Drag to set the pitch where one band ends and the next begins.")),
        _ => return None,
    })
}

/// Buttons of shared widgets, number fields and lists.
fn more_buttons(key: &str) -> Option<Explain> {
    Some(match key {
        "effectControls.clipView.sequence" => Explain::new(tl!("These settings are for this clip in the sequence.")),
        "effectControls.clipView.source" => Explain::new(tl!("Would show the settings of the original clip. That is not possible yet.")),
        "effectControls.playhead" => Explain::new(tl!("Shows the time where the playhead is. You cannot change it here.")),
        "properties.section.Transform.reset" => {
            Explain::new(tl!("Resets size, place and turning of the clip. Opacity stays. Animated ones get the start value as a keyframe at the playhead."))
        }
        "properties.section.Crop.reset" => {
            Explain::new(tl!("Resets the crop settings of the clip. Animated ones get the start value as a keyframe at the playhead."))
        }
        "properties.section.Audio.reset" => {
            Explain::new(tl!("Resets the volume of the clip. Left and right stay. An animated volume gets the start value as a keyframe at the playhead."))
        }
        _ => return None,
    })
}
