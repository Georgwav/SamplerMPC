<p align="center"><img src="assets/readme/hero.jpg" alt="SamplerMPC" width="760"></p>

<h3 align="center">SamplerMPC</h3>
<p align="center">An MPC-style sampler for the Mac.</p>
<p align="center"><a href="../../releases/latest">Download</a> &nbsp;·&nbsp; <a href="#build">Build</a></p>

<br>

```
PADS        16 × 8 banks, 8 layers each
STEMS       any song into vocals, drums, bass, other
SEQUENCER   960 ppq, swing, chance, rolls, knob recording
NOTES       scales, chords, arpeggio
EFFECTS     7 per pad, shared echo, master filter, XY pad
TOUCH       pads, step grid, piano roll, sample edit, program, mixer, sounds
APP         native, 17 MB, silent when idle
```

<br>

<sub>Apple silicon, macOS 14+. On first open: System Settings › Privacy & Security › Open Anyway.</sub>

### Windows

Download [`SamplerMPC-windows-x64.zip`](../../releases/latest), extract it anywhere and open `SamplerMPC.exe`.

<sub>Windows 10 or 11, 64-bit. On first open SmartScreen may warn: More info › Run anyway.</sub>

### Linux

Download [`SamplerMPC-linux-x86_64.tar.gz`](../../releases/latest), then:

```sh
tar xzf SamplerMPC-linux-x86_64.tar.gz
cd SamplerMPC-linux-x86_64
./samplermpc
```

<sub>x86_64, X11 or Wayland, sound through ALSA (PipeWire and PulseAudio included). `INSTALL.txt` inside adds it to the app menu.</sub>

### Build

```sh
cargo run --release
```

<sub>Rust stable. On Linux, first: `sudo apt install build-essential pkg-config libasound2-dev libssl-dev`. On Windows: the Visual Studio C++ build tools. ONNX Runtime is downloaded during the build.</sub>

<sub>GPL-3.0-or-later. Based on BeatPad by Eckehart Röscheisen.</sub>
