<p align="center"><img src="assets/icon/icon.png" alt="" width="96"></p>

<h1 align="center">SamplerMPC</h1>

<p align="center">A beat sampler you play like hardware. For Mac, Windows and Linux.</p>

<p align="center"><a href="../../releases/latest"><b>Download</b></a> · <a href="assets/readme/trailer.mp4">Trailer</a></p>

<p align="center"><img src="assets/readme/device.jpg" alt="SamplerMPC, held up at an angle" width="800"></p>

## Make a beat

1. **Bring your sounds.** Drag drums, loops or a whole folder onto the window. Nothing is preloaded: every sound is yours.
2. **Press STEPS** and tap pads to place hits. **PLAY** loops it.
3. Drop in any song or **SAMPLE** your own sound, **CHOP** it, and the slices land on the pads.
4. **SHIFT + SONG** saves. Export the mix as a WAV.

Every key is printed with what it does. Hold **SHIFT** to see the second job.

<p align="center">
<img src="assets/readme/top.jpg" alt="Building a beat with STEPS" width="49%">
<img src="assets/readme/front.jpg" alt="The settings knobs on the front edge" width="49%">
</p>

## Inside

- 16 pads × 8 banks, up to 8 layers per pad
- Splits any song into vocals, drums, bass and music
- Chops by hit, beat or bar, straight onto the pads
- Step grid, piano roll, swing, chance and rolls
- 7 effects per pad, a master filter and a mixer
- MIDI in, knob recording, light and dark screens

<p align="center">
<img src="assets/readme/screen-sample.jpg" alt="Sample page: chop a sound" width="49%">
<img src="assets/readme/screen-mixer.jpg" alt="Mixer page" width="49%">
<img src="assets/readme/screen-main.jpg" alt="Main page: the pads of a bank" width="49%">
<img src="assets/readme/screen-program.jpg" alt="Program page: how one pad plays" width="49%">
</p>

<p align="center"><img src="assets/readme/under.jpg" alt="The underside" width="600"></p>

## Build it

```sh
cargo run --release
```

Linux needs `libgtk-3-dev libasound2-dev libxdo-dev libssl-dev pkg-config`. `./bundle.sh` makes the Mac app; `packaging/` holds the Windows and Linux scripts.

<p align="center"><sub>GPL-3.0-or-later. Based on BeatPad by Eckehart Röscheisen.</sub></p>
