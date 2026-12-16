//! The Sample tab: the selected pad's sound to trim, chop and shape, and what its clicks do.

use super::*;
use crate::app::pages::PARTS;
use crate::project::model::{Layer, SoundId};
use crate::screen::os::{Sample, Stems};

impl App {
    /// The part of the selected sound the wave shows, as shares of it: all of it unless zoomed.
    pub(super) fn view_window(&self) -> (f32, f32) {
        let sound = self
            .selection
            .layer_of(&self.project)
            .map(|layer| layer.sound);
        match self.zoom {
            Some((id, from, to)) if Some(id) == sound => (from, to),
            _ => (0.0, 1.0),
        }
    }

    /// A share across the wave as drawn, as a share of the whole sound.
    fn unzoom(&self, across: f32) -> f32 {
        let (from, to) = self.view_window();
        from + across * (to - from)
    }

    /// What the Sample tab shows of the selected pad's sound.
    pub(super) fn os_sample(&mut self, layer: &Layer) -> Option<Sample> {
        let sound = self.selection.sound_of(&self.project)?.clone();
        let (from, to) = self.view_window();
        let frames = sound.frames.max(1);
        let peaks = self.outline_of(
            layer.sound,
            (f64::from(from) * frames as f64) as u64,
            (f64::from(to) * frames as f64).ceil() as u64,
        )?;
        let whole = sound.seconds() as f32;
        let span = (to - from).max(1e-6);
        // Shares of the whole sound, as shares of what is shown.
        let shown = |share: f32| (share - from) / span;
        let length = frames as f32;
        let (start, end) = (layer.start as f32 / length, layer.end as f32 / length);
        let (cuts, parts) = self.cuts_shown();
        let beats = self.beat_shares(&sound, start, end);
        Some(Sample {
            name: self.name(),
            seconds: sound.seconds(),
            peaks: std::sync::Arc::new(as_heard(
                &peaks,
                layer,
                shown(start),
                shown(end),
                whole * span,
            )),
            start: shown(start),
            end: shown(end),
            cuts: cuts.into_iter().map(shown).collect(),
            parts,
            chop: if self.marks.is_some() {
                crate::screen::os::BY_HAND
            } else {
                self.parts
            },
            sense: self.sense,
            reverse: layer.reverse,
            normalize: layer.normalize,
            gain: layer.gain,
            semitones: layer.semitones,
            cents: layer.cents,
            fade_in: layer.fade_in,
            fade_out: layer.fade_out,
            at: self
                .play_share()
                .map(|share| shown(start + share * (end - start))),
            view: (from, to),
            snap: self.snap,
            beats: beats.into_iter().map(shown).collect(),
            stems: match &self.splitting {
                Some(one) if one.song == layer.sound && one.parts.is_none() => {
                    Stems::Running(one.share, one.words.clone())
                }
                _ if self.splittable(layer.sound) => Stems::Can,
                _ => Stems::No,
            },
        })
    }

    /// A press on the Sample tab. True if it was one of its own.
    pub(super) fn sample_press(&mut self, hit: Hit, x: f32) -> bool {
        match hit.spot {
            Spot::Wave => self.hear_part(self.unzoom(hit.across(x))),
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.nudging = Some(end);
                self.trim_snapped(end, self.unzoom(along.across(x)));
            }
            Spot::Chop(way) => {
                self.parts = way.min(PARTS.len() - 1);
                self.marks = None;
            }
            Spot::CutAdd { wave } => {
                let along = Hit { rect: wave, ..hit };
                self.add_cut(self.unzoom(along.across(x)));
            }
            Spot::CutMove { .. } => {}
            Spot::CutRemove(index) => self.remove_cut(index),
            Spot::SendParts => self.send_parts(),
            Spot::Reverse => self.edit_layer("reverse", |layer| layer.reverse = !layer.reverse),
            Spot::Normalize => {
                self.edit_layer("normalise", |layer| layer.normalize = !layer.normalize);
            }
            Spot::BeatSnap => self.snap = !self.snap,
            Spot::Zoom(by) => self.zoom_by(by as f32, 0.5),
            Spot::ZoomBar => self.pan_to(hit, x),
            Spot::KeepEdit => self.keep_edit(),
            Spot::SplitHere => {
                let sound = self.selection.layer_of(&self.project).map(|one| one.sound);
                match sound {
                    Some(id) if self.splitting.as_ref().is_some_and(|one| one.song == id) => {
                        self.cancel_split();
                    }
                    Some(id) if self.splittable(id) => self.start_split(id),
                    _ => {}
                }
            }
            Spot::Preview => self.preview(),
            _ => return false,
        }
        true
    }

    /// A drag on the Sample tab. True if it was one of its own.
    pub(super) fn sample_drag(&mut self, hit: Hit, x: f32) -> bool {
        match hit.spot {
            Spot::CutMove { index, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.move_cut(index, self.unzoom(along.across(x)));
            }
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.trim_snapped(end, self.unzoom(along.across(x)));
            }
            Spot::ZoomBar => self.pan_to(hit, x),
            _ => return false,
        }
        true
    }

    /// The wheel over the wave: up zooms in around the pointer, down zooms out.
    pub fn sample_wheel(&mut self, hit: Hit, x: f32, steps: f32) {
        let wave = match hit.spot {
            Spot::Wave => hit.rect,
            Spot::Trim { wave, .. } | Spot::CutAdd { wave } | Spot::CutMove { wave, .. } => wave,
            _ => return,
        };
        let around = Hit { rect: wave, ..hit }.across(x);
        self.zoom_by(steps, around);
    }

    /// Zooms by `by` steps (in when more than 0), keeping the point `around` (a share across) still.
    fn zoom_by(&mut self, by: f32, around: f32) {
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return;
        };
        let sound = layer.sound;
        let frames = self
            .selection
            .sound_of(&self.project)
            .map_or(1, |one| one.frames);
        let (from, to) = self.view_window();
        let span = to - from;
        // Never closer than about a thousand frames across the wave.
        let least = (1_000.0 / frames.max(1) as f32).min(1.0);
        let wide = (span * 0.5f32.powf(by)).clamp(least, 1.0);
        let still = from + around * span;
        let from = (still - around * wide).clamp(0.0, 1.0 - wide);
        self.zoom = (wide < 0.999).then_some((sound, from, from + wide));
        self.changed = true;
    }

    /// Moves what is shown so the bar under the wave is centred on the pointer.
    fn pan_to(&mut self, hit: Hit, x: f32) {
        let Some((sound, from, to)) = self.zoom else {
            return;
        };
        let wide = to - from;
        let from = (hit.across(x) - wide / 2.0).clamp(0.0, 1.0 - wide);
        self.zoom = Some((sound, from, from + wide));
        self.changed = true;
    }

    /// The beats of the sound's own tempo (or the sequence's), as shares of it, from its start.
    fn beat_shares(&self, sound: &crate::project::model::Sound, start: f32, end: f32) -> Vec<f32> {
        if !self.snap {
            return Vec::new();
        }
        let tempo = sound.bpm.unwrap_or(self.sequence().tempo).max(1.0);
        let beat = (60.0 / tempo / sound.seconds().max(1e-6)) as f32;
        let count = ((end - start) / beat).ceil() as usize;
        if count > 512 {
            return Vec::new();
        }
        (0..=count)
            .map(|index| start + beat * index as f32)
            .filter(|share| *share <= end + 1e-4)
            .collect()
    }

    /// Trims to a point, pulled to the nearest beat when Snap is on.
    pub(in crate::app) fn trim_snapped(&mut self, end: bool, share: f32) {
        let share = if self.snap {
            let sound = self.selection.sound_of(&self.project).cloned();
            let layer = self.selection.layer_of(&self.project);
            match (sound, layer) {
                (Some(sound), Some(layer)) => {
                    // The beats run from the other end, so the part stays a whole number of them.
                    let length = sound.frames.max(1) as f32;
                    let anchor = if end { layer.start } else { layer.end } as f32 / length;
                    let tempo = sound.bpm.unwrap_or(self.sequence().tempo).max(1.0);
                    let beat = (60.0 / tempo / sound.seconds().max(1e-6)) as f32;
                    let beats = ((share - anchor) / beat).round();
                    let snapped = anchor + beats * beat;
                    if beats == 0.0 { share } else { snapped }
                }
                _ => share,
            }
        } else {
            share
        };
        self.trim(end, share.clamp(0.0, 1.0).into());
    }

    /// Saves the part that plays, as it sounds, as a sound of its own on the next empty pad.
    pub(in crate::app) fn keep_edit(&mut self) {
        let Some(layer) = self.selection.layer_of(&self.project).cloned() else {
            return;
        };
        let (Some(audio), Some(sound)) = (
            self.audio.get(&layer.sound).cloned(),
            self.project.sounds.get(&layer.sound).cloned(),
        ) else {
            return;
        };
        let clip = crate::audio::clip::render(&audio.frames, audio.rate, &layer, &[], self.rate);
        if clip.0.len() < 480 {
            return self.say("There is too little to save");
        }
        self.worker.send(crate::app::worker::Job::Keep {
            frames: clip.0,
            rate: self.rate,
            folder: self.folder.clone(),
            name: format!("{} edit", sound.name),
            origin: crate::project::model::Origin::File,
        });
        self.say(format!("Saving {} as a new sound", sound.name));
    }

    /// The arrow keys move a trim handle: one was touched on the Sample tab.
    pub fn nudges(&self) -> bool {
        self.os == Some(Tab::Sample) && self.nudging.is_some()
    }

    /// Moves the trim handle last touched by a few milliseconds, for the arrow keys.
    pub fn nudge_trim(&mut self, by: i32, fine: bool) {
        let Some(end) = self.nudging else { return };
        let Some(sound) = self.selection.sound_of(&self.project) else {
            return;
        };
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return;
        };
        let step = f64::from(sound.rate) * if fine { 0.001 } else { 0.01 };
        let at = if end { layer.end } else { layer.start } as f64;
        let to = (at + step * f64::from(by)).max(0.0);
        let length = sound.frames.max(1) as f64;
        let least = 480.min(sound.frames);
        let frame = to as u64;
        self.edit_layer("trim", |layer| {
            if end {
                layer.end = frame.clamp(
                    layer.start + least,
                    (length as u64).max(layer.start + least),
                );
            } else {
                layer.start = frame.min(layer.end.saturating_sub(least));
            }
        });
    }
}

impl App {
    /// The cuts inside the part that plays, as frames of the sound, from wherever they came.
    fn inner_marks(&self) -> Vec<u64> {
        self.cuts()
            .iter()
            .skip(1)
            .map(|(start, _)| *start as u64)
            .collect()
    }

    /// A frame of the selected sound at a share of it, on a quiet zero crossing.
    pub(in crate::app) fn frame_at(&self, share: f32) -> Option<(SoundId, u64, u64)> {
        let layer = self.selection.layer_of(&self.project)?;
        let audio = self.audio.get(&layer.sound)?;
        let frame = (share.clamp(0.0, 1.0) * audio.frames.len() as f32) as usize;
        let frame = crate::media::chop::snap_frames(&audio.frames, frame) as u64;
        let shortest = (crate::media::chop::MIN_SLICE * f64::from(audio.rate)) as u64;
        Some((layer.sound, frame, shortest))
    }

    fn set_marks(&mut self, sound: SoundId, mut marks: Vec<u64>) {
        marks.sort_unstable();
        self.marks = Some((sound, marks));
        self.changed = true;
    }

    /// A cut where the strip under the wave was clicked, unless it is too near another.
    pub(in crate::app) fn add_cut(&mut self, share: f32) {
        let Some((sound, frame, shortest)) = self.frame_at(share) else {
            return;
        };
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return;
        };
        let (start, end) = (layer.start, layer.end);
        let mut marks = self.inner_marks();
        let roomy = frame >= start + shortest
            && frame + shortest <= end
            && marks.iter().all(|mark| mark.abs_diff(frame) >= shortest);
        if roomy {
            marks.push(frame);
            self.set_marks(sound, marks);
        }
    }

    /// Moves one cut, never past its neighbours.
    fn move_cut(&mut self, index: usize, share: f32) {
        let Some((sound, frame, shortest)) = self.frame_at(share) else {
            return;
        };
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return;
        };
        let mut marks = self.inner_marks();
        if index >= marks.len() {
            return;
        }
        let before = index.checked_sub(1).map_or(layer.start, |one| marks[one]);
        let after = marks.get(index + 1).copied().unwrap_or(layer.end);
        let (low, high) = (before + shortest, after.saturating_sub(shortest));
        if low <= high {
            marks[index] = frame.clamp(low, high);
            self.set_marks(sound, marks);
        }
    }

    pub(in crate::app) fn remove_cut(&mut self, index: usize) {
        let Some(sound) = self
            .selection
            .layer_of(&self.project)
            .map(|layer| layer.sound)
        else {
            return;
        };
        let mut marks = self.inner_marks();
        if index < marks.len() {
            marks.remove(index);
            self.set_marks(sound, marks);
        }
    }
}

/// The outline as the pad plays it: the part that plays is drawn reversed, faded and as loud
/// as it sounds, so every switch and slider shows on the wave. `start` and `end` are shares of
/// what the peaks cover, and may lie outside it; `seconds` is how long the peaks cover.
fn as_heard(peaks: &[f32], layer: &Layer, start: f32, end: f32, seconds: f32) -> Vec<f32> {
    let mut peaks = peaks.to_vec();
    let bars = peaks.len();
    let index = |share: f32| ((share.clamp(0.0, 1.0) * bars as f32) as usize).min(bars);
    let (from, to) = (index(start), index(end + 0.999 / bars.max(1) as f32));
    let to = to.max(from);
    let part = &mut peaks[from..to];
    if part.is_empty() || end <= start {
        return peaks;
    }
    // Reversed only when all of it is in sight; the rest is not at hand.
    if layer.reverse && start >= 0.0 && end <= 1.0 {
        part.reverse();
    }
    let mut gain = layer.gain;
    if layer.normalize {
        gain /= part.iter().copied().fold(0.001, f32::max);
    }
    let length = (end - start) * seconds;
    for (offset, peak) in part.iter_mut().enumerate() {
        let share = (from + offset) as f32 / bars as f32 + 0.5 / bars as f32;
        let at = (share - start) * seconds;
        let rise = (at / layer.fade_in.max(1e-6)).clamp(0.0, 1.0);
        let fall = ((length - at) / layer.fade_out.max(1e-6)).clamp(0.0, 1.0);
        *peak = (*peak * gain * rise * fall).clamp(0.0, 1.0);
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::Sound;

    /// An app with one second of a steady tone on the selected pad.
    pub(in crate::app) fn with_tone() -> App {
        let mut app = super::super::tests::app();
        let frames: Vec<[f32; 2]> = (0..48_000).map(|n| [(n as f32 * 0.05).sin(); 2]).collect();
        let audio = std::sync::Arc::new(crate::media::files::Audio {
            frames,
            rate: 48_000,
        });
        app.added(
            crate::app::worker::Goes::Pad,
            Ok(crate::app::worker::Added {
                to: crate::app::worker::Goes::Pad,
                origin: crate::project::model::Origin::File,
                name: "Tone".into(),
                file: "tone.wav".into(),
                audio,
            }),
        );
        app
    }

    #[test]
    fn cuts_are_added_moved_and_taken_away_by_hand() {
        let mut app = with_tone();
        app.parts = 3; // two parts
        assert_eq!(app.cuts().len(), 2);
        app.add_cut(0.25);
        assert_eq!(app.cuts().len(), 3);
        let first = app.cuts()[1].0;
        assert!(first.abs_diff(12_000) < 600, "{first}");
        // Never past the next cut.
        app.move_cut(0, 0.9);
        let moved = app.cuts()[1].0;
        assert!(moved < 24_000 && moved > 20_000, "{moved}");
        // Too near another: no new cut.
        app.add_cut(0.5);
        assert_eq!(app.cuts().len(), 3);
        app.remove_cut(0);
        assert_eq!(app.cuts().len(), 2);
        // A way of chopping clears what was done by hand.
        app.sample_press(
            Hit {
                rect: [0.0; 4],
                spot: Spot::Chop(4),
            },
            0.0,
        );
        assert_eq!(app.cuts().len(), 4);
    }

    #[test]
    fn the_wheel_zooms_around_the_pointer_and_clicks_land_where_they_look() {
        let mut app = with_tone();
        let wave = Hit {
            rect: [0.0, 0.0, 100.0, 10.0],
            spot: Spot::Wave,
        };
        app.sample_wheel(wave, 25.0, 1.0);
        let (from, to) = app.view_window();
        assert!((to - from - 0.5).abs() < 1e-4 && (from - 0.125).abs() < 1e-4);
        // The left edge of the wave now is an eighth of the way into the sound.
        assert!((app.unzoom(0.0) - 0.125).abs() < 1e-4);
        let layer = app.selection.layer_of(&app.project).unwrap().clone();
        let shown = app.os_sample(&layer).unwrap();
        assert!(shown.start < 0.0 && shown.end > 1.0);
        app.sample_wheel(wave, 25.0, -1.0);
        assert_eq!(app.view_window(), (0.0, 1.0));
        assert!(app.zoom.is_none());
    }

    #[test]
    fn snap_trims_by_whole_beats_and_arrows_nudge() {
        let mut app = with_tone();
        app.open_os();
        app.os = Some(Tab::Sample);
        app.edit_sequence("tempo", |one| one.tempo = 240.0); // a beat is a quarter second
        app.snap = true;
        app.trim_snapped(true, 0.6);
        let end = app.selection.layer_of(&app.project).unwrap().end;
        assert!(end.abs_diff(24_000) < 600, "{end}");
        assert!(!app.nudges());
        app.nudging = Some(true);
        assert!(app.nudges());
        let before = app.selection.layer_of(&app.project).unwrap().end;
        app.nudge_trim(-1, false);
        let after = app.selection.layer_of(&app.project).unwrap().end;
        assert_eq!(before - after, 480);
    }

    #[test]
    fn any_sound_of_a_few_seconds_can_be_split_from_the_sample_tab() {
        let mut app = with_tone();
        let short = app.selection.layer_of(&app.project).unwrap().clone();
        assert_eq!(app.os_sample(&short).unwrap().stems, Stems::No);
        let frames = vec![[0.1f32; 2]; 48_000 * 5];
        app.select(20);
        app.added(
            crate::app::worker::Goes::Pad,
            Ok(crate::app::worker::Added {
                to: crate::app::worker::Goes::Pad,
                origin: crate::project::model::Origin::Take,
                name: "Take".into(),
                file: "take.wav".into(),
                audio: std::sync::Arc::new(crate::media::files::Audio {
                    frames,
                    rate: 48_000,
                }),
            }),
        );
        let take = app.selection.layer_of(&app.project).unwrap().clone();
        assert_eq!(
            app.selection.pad, 20,
            "a new sound goes on the empty pad you chose"
        );
        assert_eq!(app.os_sample(&take).unwrap().stems, Stems::Can);
    }

    #[test]
    fn parts_on_pads_come_with_a_sequence_that_plays_them_in_order() {
        let mut app = with_tone();
        app.edit_sequence("tempo", |one| one.tempo = 120.0);
        let before = app.project.sequences.len();
        app.parts = 4; // four parts of a quarter second: half a beat each
        app.send_parts();
        assert_eq!(app.project.sequences.len(), before + 1);
        let sequence = app.sequence();
        assert!(sequence.name.starts_with("Chop of"));
        let events = &sequence.tracks[0].events;
        assert_eq!(events.len(), 4);
        let ticks: Vec<u32> = events.iter().map(|one| one.tick).collect();
        let half = PPQ / 2;
        assert_eq!(ticks, [0, half, half * 2, half * 3]);
        assert_eq!(sequence.length, Length::Bars(1));
        // One undo takes the pads and the sequence back.
        app.undo(true);
        assert_eq!(app.project.sequences.len(), before);
    }

    #[test]
    fn chops_by_beats_and_bars_at_the_tempo() {
        let mut app = with_tone();
        app.edit_sequence("tempo", |one| one.tempo = 120.0);
        app.parts = 1; // beats: half a second each
        assert_eq!(app.cuts(), [(0, 24_000), (24_000, 48_000)]);
        app.parts = 2; // a 4/4 bar is two seconds: one part
        assert_eq!(app.cuts().len(), 1);
    }

    fn layer() -> Layer {
        let sound = Sound {
            name: String::new(),
            file: String::new(),
            frames: 48_000,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: crate::project::model::Origin::File,
        };
        Layer {
            normalize: false,
            fade_in: 0.0,
            fade_out: 0.0,
            ..Layer::whole(SoundId(1), &sound)
        }
    }

    #[test]
    fn the_wave_shows_reverse_gain_and_fades() {
        let peaks = [0.1, 0.2, 0.3, 0.4];
        let plain = as_heard(&peaks, &layer(), 0.0, 1.0, 1.0);
        assert_eq!(plain, peaks);
        let back = Layer {
            reverse: true,
            ..layer()
        };
        assert_eq!(as_heard(&peaks, &back, 0.5, 1.0, 1.0), [0.1, 0.2, 0.4, 0.3]);
        let loud = Layer {
            normalize: true,
            ..layer()
        };
        assert!((as_heard(&peaks, &loud, 0.0, 1.0, 1.0)[3] - 1.0).abs() < 1e-6);
        let faded = Layer {
            fade_in: 0.5,
            ..layer()
        };
        let shown = as_heard(&peaks, &faded, 0.0, 1.0, 1.0);
        assert!(shown[0] < 0.1 && (shown[3] - 0.4).abs() < 1e-6);
    }
}
