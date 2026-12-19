//! The Sample tab: the selected pad's sound to trim, chop and shape, and what its clicks do.

use super::*;
use crate::app::pages::PARTS;
use crate::app::placing::Placing;
use crate::project::model::{Layer, Origin, SoundId};
use crate::screen::os::{Sample, SoundChoice, SoundList, Stems};

/// Bars in the outline of all of a sound, for the strip under a zoomed wave.
const OVERVIEW_BARS: usize = 240;
/// Frames looked at in each of those bars: enough to see its shape, few enough for every frame.
const PROBES: usize = 96;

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

    /// The Sample tab opens on the sound waiting for a pad (just dropped, recorded or picked
    /// from a list): it goes on the selected pad if that is empty, or else the next empty one,
    /// so it can be trimmed and chopped at once, as a second push on SOUNDS puts it there.
    pub(super) fn sample_takes_waiting(&mut self) {
        let Some(Placing::Sound(id)) = self.placing else {
            return;
        };
        // With every pad full it goes on waiting for the pad it should replace.
        if self.place_pad(id).is_none() {
            return;
        }
        self.placing = None;
        self.placing_tab = None;
        let new = self.place_pad(id).is_some_and(|(_, on)| !on);
        if self.place(id) && new {
            self.settle_put(id);
        }
        self.say(format!(
            "{} is on pad {}. Trim it or chop it here",
            self.name(),
            self.pad_name()
        ));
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
        // Unzoomed, the wave's own outline is all of it.
        let all = if (from, to) == (0.0, 1.0) {
            std::sync::Arc::clone(&peaks)
        } else {
            std::sync::Arc::new(self.whole_outline(layer.sound))
        };
        Some(Sample {
            name: self.name(),
            seconds: sound.seconds(),
            whole: all,
            fitted: self
                .fit_window()
                .is_none_or(|fit| close_to(fit, (from, to))),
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
                // Cuts by hand are asked about first: the same key again replaces them.
                let way = way.min(PARTS.len() - 1);
                let sure = self.chop_way_asked() == Some(way);
                self.choose_chop_way(way, sure);
                if !sure && let Some(way) = self.chop_way_asked() {
                    let cuts = self.cuts().len().saturating_sub(1);
                    self.say(format!(
                        "Your {cuts} cuts by hand stay. Press it again to chop {} instead",
                        crate::app::rows::way_words(way)
                    ));
                }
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
            Spot::ZoomFit => self.zoom_fit(),
            Spot::ZoomBar => self.overview_press(hit.across(x)),
            Spot::SoundMenu => {
                self.sample_tab.0 = match self.sample_tab.0 {
                    Some(_) => None,
                    // Opened where the sound shown is in sight.
                    None => Some(
                        self.sound_choices()
                            .iter()
                            .position(|(_, row)| row.shown)
                            .filter(|place| *place >= 6)
                            .map_or(0, |place| place - 2),
                    ),
                };
            }
            Spot::SoundPick(place) => {
                let picked = self.sound_choices().get(place).map(|(id, _)| *id);
                if let Some(id) = picked {
                    self.sample_tab.0 = None;
                    self.pick_sound(id);
                }
            }
            Spot::SoundListCard => {}
            Spot::SoundListBy(by) => self.page_sound_list(by),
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
            Spot::ZoomBar => self.overview_drag(hit.across(x)),
            _ => return false,
        }
        true
    }

    /// The wheel over the wave: up zooms in around the pointer, down zooms out.
    pub fn sample_wheel(&mut self, hit: Hit, x: f32, steps: f32) {
        let wave = match hit.spot {
            // Over the open list of sounds the wheel moves along it, three rows a step.
            Spot::SoundListCard | Spot::SoundPick(_) | Spot::SoundListBy(_) => {
                self.page_sound_list((-steps * 3.0).round() as i32);
                return;
            }
            Spot::ZoomBar => {
                self.zoom_by(steps, 0.5);
                return;
            }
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

    /// Shows the part of the selected sound between two shares of it, or all of it.
    fn show(&mut self, from: f32, to: f32) {
        let Some(sound) = self.selection.layer_of(&self.project).map(|one| one.sound) else {
            return;
        };
        self.zoom = (to - from < 0.999).then_some((sound, from, to));
        self.changed = true;
    }

    /// The fewest shares of the selected sound the wave may show: about a thousand frames.
    fn least_span(&self) -> f32 {
        let frames = self
            .selection
            .sound_of(&self.project)
            .map_or(1, |one| one.frames);
        (1_000.0 / frames.max(1) as f32).min(1.0)
    }

    /// Just the part that plays with a little either side, as shares of the whole sound;
    /// None when that is all of it.
    fn fit_window(&self) -> Option<(f32, f32)> {
        let sound = self.selection.sound_of(&self.project)?;
        let layer = self.selection.layer_of(&self.project)?;
        let length = sound.frames.max(1) as f32;
        let (start, end) = (layer.start as f32 / length, layer.end as f32 / length);
        let room = (end - start) * 0.04;
        let (from, to) = ((start - room).max(0.0), (end + room).min(1.0));
        let least = self.least_span();
        let (from, to) = if to - from < least {
            let from = ((from + to - least) / 2.0).clamp(0.0, 1.0 - least);
            (from, from + least)
        } else {
            (from, to)
        };
        (to - from < 0.999).then_some((from, to))
    }

    /// Zooms to just the part that plays, or back out to all of it once the wave shows that.
    fn zoom_fit(&mut self) {
        match self.fit_window() {
            Some(fit) if !close_to(fit, self.view_window()) => self.show(fit.0, fit.1),
            _ => self.show(0.0, 1.0),
        }
    }

    /// A press on the strip under the wave, at a share of the whole sound: on the box round
    /// what is in sight it takes hold of it; elsewhere it moves the box there, and a drag
    /// from there chooses the part to look at.
    fn overview_press(&mut self, at: f32) {
        let (from, to) = self.view_window();
        let zoomed = to - from < 0.999;
        if zoomed && (from..=to).contains(&at) {
            self.sample_tab.1 = Some((true, at - from));
            return;
        }
        if zoomed {
            let wide = to - from;
            let from = (at - wide / 2.0).clamp(0.0, 1.0 - wide);
            self.show(from, from + wide);
        }
        self.sample_tab.1 = Some((false, at));
    }

    /// A drag along the strip under the wave, as its press began it.
    fn overview_drag(&mut self, at: f32) {
        match self.sample_tab.1 {
            Some((true, held)) => {
                let (from, to) = self.view_window();
                let wide = to - from;
                let from = (at - held).clamp(0.0, 1.0 - wide);
                self.show(from, from + wide);
            }
            // A sweep wider than a sliver: the wave shows just that.
            Some((false, anchor)) if (at - anchor).abs() > 0.01 => {
                let (from, to) = (anchor.min(at), anchor.max(at));
                let least = self.least_span();
                let to = to.max(from + least).min(1.0);
                self.show((to - least).min(from), to);
            }
            _ => {}
        }
    }

    /// The project's sounds as the Sample tab lists them, newest first: each song followed by
    /// its stems.
    fn sound_choices(&self) -> Vec<(SoundId, SoundChoice)> {
        let shown = self.selection.layer_of(&self.project).map(|one| one.sound);
        let pads = self.pads();
        let row = |id: SoundId, stem: bool| {
            let sound = &self.project.sounds[&id];
            let pad = pads
                .iter()
                .position(|pad| pad.layers.iter().any(|layer| layer.sound == id))
                .map(super::sounds::pad_label);
            let choice = SoundChoice {
                name: sound.name.clone(),
                stem,
                pad,
                shown: shown == Some(id),
            };
            (id, choice)
        };
        let sounds = &self.project.sounds;
        let song_of = |id: &SoundId| match sounds[id].origin {
            Origin::Stem { song, .. } if sounds.contains_key(&song) => Some(song),
            _ => None,
        };
        // The newest first, as SOUNDS lists them: what was just brought in is at the top.
        let mut rows = Vec::with_capacity(sounds.len());
        for id in (self.project.listed().iter()).filter(|id| song_of(id).is_none()) {
            rows.push(row(*id, false));
            for stem in sounds.keys().filter(|stem| song_of(stem) == Some(*id)) {
                rows.push(row(*stem, true));
            }
        }
        rows
    }

    /// What the Sample tab's list of sounds shows. It shuts when another tab is shown.
    pub(super) fn os_sound_list(&mut self, tab: Tab) -> SoundList {
        if tab != Tab::Sample {
            self.sample_tab.0 = None;
            return SoundList::default();
        }
        let rows: Vec<SoundChoice> = self
            .sound_choices()
            .into_iter()
            .map(|(_, row)| row)
            .collect();
        let open = self
            .sample_tab
            .0
            .map(|from| from.min(rows.len().saturating_sub(1)));
        SoundList { open, rows }
    }

    /// Moves the open list of sounds on (or back) by this many rows.
    fn page_sound_list(&mut self, by: i32) {
        let Some(from) = self.sample_tab.0 else {
            return;
        };
        let last = self.project.sounds.len().saturating_sub(1);
        let from = (from as i64 + i64::from(by)).clamp(0, last as i64) as usize;
        self.sample_tab.0 = Some(from);
        self.changed = true;
    }

    /// Shuts the Sample tab's list of sounds, as Esc does. True if it was open.
    pub fn shut_sound_list(&mut self) -> bool {
        self.changed |= self.sample_tab.0.is_some();
        self.sample_tab.0.take().is_some()
    }

    /// The outline of all of a sound, looking at a few frames of each bar so it is quick
    /// enough to draw every frame, however long the sound.
    fn whole_outline(&self, sound: SoundId) -> Vec<f32> {
        let Some(audio) = self.audio.get(&sound) else {
            return Vec::new();
        };
        let frames = &audio.frames;
        let bar = (frames.len() / OVERVIEW_BARS).max(1);
        let step = (bar / PROBES).max(1);
        let mut peaks: Vec<f32> = frames
            .chunks(bar)
            .take(OVERVIEW_BARS)
            .map(|chunk| {
                chunk
                    .iter()
                    .step_by(step)
                    .flatten()
                    .fold(0.0f32, |peak, x| peak.max(x.abs()))
            })
            .collect();
        let loudest = peaks.iter().copied().fold(0.001, f32::max);
        peaks.iter_mut().for_each(|peak| *peak /= loudest);
        peaks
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

    /// Saves the part that plays, as it sounds, as a sound of its own, then waits for the pad
    /// it should go on.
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
            to: crate::app::worker::Goes::Edit,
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

/// Two windows on a sound are the same, near enough.
fn close_to(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4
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
            crate::app::worker::Goes::At(16),
            Ok(crate::app::worker::Added {
                to: crate::app::worker::Goes::At(16),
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
        app.parts = 1; // two parts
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
        // A way of chopping replaces what was done by hand, but only when pressed again.
        let chop = Hit {
            rect: [0.0; 4],
            spot: Spot::Chop(2),
        };
        app.sample_press(chop, 0.0);
        assert_eq!(app.cuts().len(), 2, "the cuts by hand stay");
        assert!(app.page().hint.contains("again"), "{}", app.page().hint);
        app.sample_press(chop, 0.0);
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
    fn fit_zooms_to_the_part_that_plays_and_the_overview_moves_and_chooses() {
        let mut app = with_tone();
        app.trim(false, 0.25);
        app.trim(true, 0.5);
        let press = |app: &mut App, spot: Spot, x: f32| {
            let hit = Hit {
                rect: [0.0, 0.0, 100.0, 10.0],
                spot,
            };
            app.sample_press(hit, x);
        };
        press(&mut app, Spot::ZoomFit, 0.0);
        let (from, to) = app.view_window();
        assert!(
            from < 0.25 && from > 0.2 && to > 0.5 && to < 0.55,
            "{from} {to}"
        );
        let layer = app.selection.layer_of(&app.project).unwrap().clone();
        assert!(app.os_sample(&layer).unwrap().fitted);
        // Again: back out to all of it.
        press(&mut app, Spot::ZoomFit, 0.0);
        assert_eq!(app.view_window(), (0.0, 1.0));
        // Unzoomed, a sweep along the overview shows just what it swept.
        press(&mut app, Spot::ZoomBar, 10.0);
        let drag = Hit {
            rect: [0.0, 0.0, 100.0, 10.0],
            spot: Spot::ZoomBar,
        };
        app.sample_drag(drag, 30.0);
        let (from, to) = app.view_window();
        assert!((from - 0.1).abs() < 1e-4 && (to - 0.3).abs() < 1e-4);
        // Taking hold of the box moves it without a jump.
        press(&mut app, Spot::ZoomBar, 15.0);
        app.sample_drag(drag, 55.0);
        let (from, to) = app.view_window();
        assert!((from - 0.5).abs() < 1e-4 && (to - 0.7).abs() < 1e-4);
        // A press beside the box moves it there.
        press(&mut app, Spot::ZoomBar, 20.0);
        let (from, to) = app.view_window();
        assert!((from - 0.1).abs() < 1e-4 && (to - 0.3).abs() < 1e-4);
    }

    #[test]
    fn the_list_of_sounds_puts_stems_under_their_song() {
        let mut app = with_tone();
        let sound = |name: &str, origin: crate::project::model::Origin| Sound {
            name: name.into(),
            file: String::new(),
            frames: 48_000,
            rate: 48_000,
            bpm: None,
            key: None,
            origin,
        };
        let song = app.project.add_sound(sound("Song", Origin::Song));
        let stem = |part| Origin::Stem { song, part };
        use crate::project::model::Part;
        app.project.add_sound(sound("Song B", Origin::Song));
        app.project
            .add_sound(sound("Vocals - Song", stem(Part::Vocals)));
        app.os = Some(Tab::Sample);
        let list = app.os_sound_list(Tab::Sample);
        // The newest first; the kit the app starts with comes last.
        let names: Vec<(&str, bool)> = list.rows[..4]
            .iter()
            .map(|row| (row.name.as_str(), row.stem))
            .collect();
        assert_eq!(
            names,
            [
                ("Song B", false),
                ("Song", false),
                ("Vocals - Song", true),
                ("Tone", false)
            ]
        );
        assert!(list.rows[3].shown && list.rows[3].pad.is_some());
        assert_eq!(list.rows[2].pad, None);
        assert_eq!(list.open, None);
        let press = |app: &mut App, spot| {
            app.sample_press(
                Hit {
                    rect: [0.0; 4],
                    spot,
                },
                0.0,
            )
        };
        press(&mut app, Spot::SoundMenu);
        // Open with the sound shown in sight.
        assert_eq!(app.os_sound_list(Tab::Sample).open, Some(0));
        assert!(app.shut_sound_list());
        press(&mut app, Spot::SoundMenu);
        press(&mut app, Spot::SoundPick(2));
        assert_eq!(app.os_sound_list(Tab::Sample).open, None);
        // Another tab shuts it.
        press(&mut app, Spot::SoundMenu);
        app.os_sound_list(Tab::Main);
        assert_eq!(app.os_sound_list(Tab::Sample).open, None);
    }

    /// A file dropped on the window waits for a pad. Opening the Sample tab then shows that
    /// sound, not the one that was selected: it is on the next empty pad, ready to chop, and
    /// first in the list of sounds.
    #[test]
    fn the_sample_tab_opens_on_the_sound_just_dropped() {
        use crate::app::worker::{Added, Goes};
        let mut app = with_tone();
        app.open_os();
        let before = app.selection.pad;
        app.added(
            Goes::Pad,
            Ok(Added {
                to: Goes::Pad,
                origin: Origin::File,
                name: "Loop".into(),
                file: "loop.wav".into(),
                audio: std::sync::Arc::new(crate::media::files::Audio {
                    frames: (0..96_000).map(|n| [(n as f32 * 0.03).sin(); 2]).collect(),
                    rate: 48_000,
                }),
            }),
        );
        assert_eq!(app.banner().unwrap().0, "Press a pad: Loop");
        // On any other tab it goes on waiting.
        app.os = Some(Tab::Grid);
        app.os_view();
        assert!(app.banner().is_some());
        app.os = Some(Tab::Sample);
        let view = app.os_view();
        assert_eq!(view.sample.as_ref().unwrap().name, "Loop");
        assert!(app.banner().is_none(), "it waits no more");
        assert_eq!(app.selection.pad, before + 1, "the next empty pad");
        assert!(view.hint.starts_with("Loop is on pad B02"), "{}", view.hint);
        let list = app.os_sound_list(Tab::Sample);
        assert!(list.rows[0].name == "Loop" && list.rows[0].shown);
        // Its chop tools work on it, and its slices go on pads as any sound's do.
        app.parts = 1; // two parts
        assert_eq!(app.cuts().len(), 2);
        let send = Hit {
            rect: [0.0; 4],
            spot: Spot::SendParts,
        };
        app.sample_press(send, 0.0);
        assert_eq!(app.banner().unwrap().0, "Press a pad: 2 slices, on 2 pads");
        app.cancel_placing();
        // One undo takes the dropped sound off its pad and out of the beat together.
        app.undo(true);
        assert!(app.pads()[before + 1].layers.is_empty());
        assert!(app.project.sounds.values().all(|one| one.name != "Loop"));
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
            crate::app::worker::Goes::Take,
            Ok(crate::app::worker::Added {
                to: crate::app::worker::Goes::Take,
                origin: crate::project::model::Origin::Take,
                name: "Take".into(),
                file: "take.wav".into(),
                audio: std::sync::Arc::new(crate::media::files::Audio {
                    frames,
                    rate: 48_000,
                }),
            }),
        );
        // A take waits for the pad pressed.
        assert!(app.banner().is_some());
        app.press_pad(4, 100);
        let take = app.selection.layer_of(&app.project).unwrap().clone();
        assert_eq!(app.selection.pad, 20, "a take goes on the pad pressed");
        assert_eq!(app.os_sample(&take).unwrap().stems, Stems::Can);
    }

    #[test]
    fn a_sound_goes_on_the_pad_you_press_and_back_cancels() {
        use crate::app::Key;
        let mut app = with_tone();
        let id = app.selection.layer_of(&app.project).unwrap().sound;
        let home = app.selection.pad;
        let at = app.bank * PADS_PER_BANK + 6;
        // On the device: SOUNDS, turn to it, push, then the pad.
        app.press(Key::Open(Screen::Sounds));
        app.row = 1;
        app.push_select();
        assert!(app.banner().unwrap().0.starts_with("Press a pad"));
        assert_eq!(app.pad_light(6).0, 3, "empty pads blink while waiting");
        app.press(Key::Back);
        assert!(app.banner().is_none());
        app.push_select();
        app.press_pad(6, 100);
        assert!(app.pads()[at].layers.iter().any(|one| one.sound == id));
        assert_eq!(app.selection.pad, at);
        // SOUNDS stays open with SELECT where it was, for the next sound of the kit.
        assert_eq!(app.screen, Screen::Sounds);
        assert_eq!(app.row, 1);
        // Turned to on SOUNDS, a press on an empty pad puts it there: no push needed.
        assert_eq!(app.pad_light(10).0, 3, "empty pads glow on SOUNDS");
        app.press_pad(10, 100);
        let ten = app.bank * PADS_PER_BANK + 10;
        assert!(app.pads()[ten].layers.iter().any(|one| one.sound == id));
        // From a list on the touch screen: it goes to the first pad it is on.
        app.select(at + 3);
        app.pick_sound(id);
        assert_eq!(app.selection.pad, home.min(at));
    }

    #[test]
    fn modes_that_change_the_pads_are_named_and_left_in_one_press() {
        use crate::app::Key;
        let mut app = with_tone();
        assert!(app.banner().is_none());
        app.press(Key::Levels);
        assert!(app.banner().unwrap().0.starts_with("Soft to hard"));
        app.leave_mode();
        assert!(!app.levels && app.banner().is_none());
        app.press(Key::Notes);
        assert!(app.banner().unwrap().0.starts_with("Notes"));
        app.leave_mode();
        assert!(app.scale.is_none() && app.banner().is_none());
    }

    #[test]
    fn parts_go_on_the_pad_pressed_and_the_empty_ones_after_it() {
        let mut app = with_tone();
        app.edit_sequence("tempo", |one| one.tempo = 120.0);
        let before = app.project.sequences.len();
        app.parts = 2; // four parts of a quarter second: half a beat each
        app.send_parts();
        assert_eq!(
            app.project.sequences.len(),
            before,
            "waits for the pad to put them on"
        );
        assert!(app.banner().is_some());
        app.press_pad(5, 100);
        let at = app.bank * PADS_PER_BANK + 5;
        assert!(app.banner().is_none());
        assert_eq!(
            app.selection.pad, at,
            "the first part is on the pad pressed"
        );
        assert!((at..at + 4).all(|pad| !app.pads()[pad].layers.is_empty()));
        assert_eq!(
            app.project.sequences.len(),
            before,
            "only the pads change: no new sequence"
        );
        // One undo takes the pads back.
        assert!(app.pads()[at + 4].layers.is_empty());
        app.undo(true);
        assert!(app.pads()[at].layers.is_empty());
    }

    #[test]
    fn chops_by_beats_and_bars_at_the_tempo() {
        let mut app = with_tone();
        app.edit_sequence("tempo", |one| one.tempo = 120.0);
        app.parts = 6; // beats: half a second each
        assert_eq!(app.cuts(), [(0, 24_000), (24_000, 48_000)]);
        app.parts = 7; // a 4/4 bar is two seconds: one part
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
