# Silverfox

Simulates photographic film physically: scene light as spectra, exposure of each emulsion layer, light scatter and halation, development with layer interaction, grain, dyes, printing and viewing. Optional Black Mist diffuses highlights before film exposure. The full design is in [docs/FILM_SIM_SPEC.md](docs/FILM_SIM_SPEC.md).

Open a photo in the Silverfox desktop app (`silverfox`), or use `silverfox-cli` from a terminal. See [Linux on x86_64](#linux-on-x86_64) for the native build and download instructions.

Pick a film to start. For glow around bright lights, choose **Black Mist** under **Camera**. Export uses the original resolution by default. **Save a smaller copy** develops the original at half size, up to a 4096 px long edge.

### How Black Mist works

The engine takes a gradually increasing share of bright scene light and spreads it to nearby pixels before film exposure. It subtracts the contribution at the source and adds the diffused light back, with a soft limit on large changes. The spread scales with the image size. A red lamp casts red light and a neutral window adds no tint of its own. Film halation still happens separately.

This is a simplified optical scattering model. The settings are visual strengths and do not correspond to measured grades of a particular lens filter. Try **Subtle** on portraits, **Medium** for reflections or **Strong** for pronounced glow around lamps.

## Use

```
silverfox-cli list
silverfox-cli render photo.nef out.jpg --film kodak_portra_400
silverfox-cli render photo.nef glow.jpg --film kodak_portra_400 --black-mist subtle
silverfox-cli render photo.nef out.tif --film kodak_tri_x_400 --filter Red25 --grade 4
silverfox-cli render photo.nef out.jpg --film kodak_tri_x_400 --developer 1 --minutes 11 --celsius 20 --ev -1
silverfox-cli render photo.nef out.jpg --film kodak_portra_400 --crystals
silverfox-cli microscope photo.nef out.jpg --film kodak_portra_400 --at 0.5,0.5
silverfox-cli live photo.nef out.jpg --film kodak_portra_400 --at 0.5,0.5 --wide 48 --minute 2
```

Run these commands from the folder containing `profiles/`, or add `--profiles /path/to/profiles`. Without arguments the command-line program prints all options. `list` shows every film's developers and their published times.

`--crystals` develops every crystal of the film instead of using their statistics. It takes minutes.

## What you can change

| Stage | Settings | What it does |
|---|---|---|
| Camera | `--ev`, `--meter` | Exposure of the film in stops, or metered for mid grey |
| | `--recover` | Stops given back to lights the digital camera clipped. 3 to 5 makes lamps at night glow. RAW files with one or two clipped channels are repaired by themselves |
| | `--neutral-light` | Takes the colour of the light out before the film sees it |
| | `--black-mist` | Off (default), Subtle, Medium or Strong. Spreads bright reflections and lights before film exposure |
| | `--filter` | Yellow8, DeepYellow15, Orange21, Red25, Green58, Cooling80A, Warming85B |
| Film | `--film`, `--frame` | One of 30 films; size of the frame in mm, which sets grain, halation and sharpness |
| | `--halation`, `--interaction`, `--grain` | 1 is the real film |
| | `--seed` | Another piece of the same film |
| Development | `--developer`, `--minutes`, `--celsius`, `--agitation` | Simulated from the crystals up: speed, contrast, fog and grain follow |
| | `--dev` | A development the maker published curves for, such as a push |
| Print | `--print`, `--grade`, `--light` | Paper, print film or lab scan; paper grade; the light a grey card is printed neutral for |
| | `--brightness`, `--yellow`, `--magenta`, `--fixed-print` | Darkroom corrections. Fixed print: the lab does not correct for the exposure |
| | `--glare`, `--black` | Light reflected by the print, and how far its black is stretched to the screen's |
| Crystals | `--crystals`, `--cell`, `--pixel`, `--area` | Develops every crystal instead of using their statistics |

## Watching it develop

`silverfox-cli live`, or `live.rs` in the engine, shows the film at any minute of its development and at any magnification, from the whole photo down to single crystals.

- **Single crystals:** each starts at its own minute, turns to silver and makes a dye cloud. Neighbours compete for the same dye material, and the layers hold each other back. You can look from above, cut through the film, or pick one layer.
- **Zooming:** a place on the film always shows the same crystals. They appear by size while you zoom in; until then they are drawn as an average.
- **Brightness:** dye and silver follow the normal engine at every minute, so the finished film is the photo's own negative.
- **Pushes without a time:** some makers publish a push only as a curve. It gets the minutes after which a grey card is equally dense.

Where each crystal lies is random. When it starts follows from the photons it caught and the development law, not from a recording of real film. Kodachrome is not simulated. The scan and print pictures are illustrations: how paper develops over time is not simulated.

`filmprof/live.py` is the same in Python. The Rust version is tested against it: same crystals, same averages, same pictures.

## How close it is

`python filmprof/fidelity.py` compares every finished film with its published measurements. Reading the printed charts is itself only good to about 1 %, and to about 4 % for Vision3 250D, whose charts are pictures read by eye.

| What | Distance from the published figure |
|---|---|
| Density curves | 0.0 to 0.4 % of the density range. Against the sheet itself for Kodak negative and all black-and-white films, against spektrafilm's reading of the sheet for the others |
| Sharpness (MTF) | 0.0 to 0.4 points of 100 by formula, for the 17 films with a published curve. Read off a full run, colour films are 0.3 to 2.0 points away |
| Grain | Vision3 at every exposure: 0.1 to 0.9 % by formula, 1.4 to 3.7 % read off a full run. Other films have one published figure, which is met within 1 % |
| Light sensitivity, dye colours | Taken straight from the sheet for nine and four films. Others through spektrafilm |
| Colour of a real photographed chart | Average error 4.5 a*b* units, about a tenth of the colours' strength; hue 3 degrees. Vision 500T 5279 on print film, from US 5,985,529. The simulated film is its successor 5219. The layer interaction was fitted to this same chart; patches left out of the fit are 5.1 off |
| The same chart from an ordinary RGB photo | 11 units. RGB does not say which wavelengths a colour is made of, so the program has to guess. This is now the largest colour error |
| Development time, ECN-2 | 0.01 density over 2:20 to 3:40 (Kodak's plots for Vision3 200T), 0.02 over 102 to 110 F |
| Development time, other films | Portra 800 pushed 1 and 2 stops: about 2 % of the range, without fitting. Tri-X and T-MAX at 20 to 24 C: about 1 %. Ilford's push times for HP5 Plus gain 0.9 and 1.7 stops instead of 1 and 2 |

The program and the Python reference were compared on 1,365 combinations of film, print, grade, filter, exposure and development (2026-12-20): flat colours differ by 0.02 CIEDE2000 on average.

Developing every film crystal by crystal was compared with the normal engine in 118 cases, at 0.7, 1 and 1.5 times the normal time: 0.6 CIEDE2000 on average. Greys drifted most at long times, up to 3.5 for Vision3 500T on print film. Since then the crystal print is balanced on a grey card, as a lab does. In the Python version that leaves at most 0.9 in seven films, and 0.2 on the card itself.

In small pixels, grain averages over the dye clouds inside each pixel, and neighbouring pixels share clouds. Against simulated single crystals the strength is within 4 % from 4 to 24 um per pixel (Tri-X: 7 % at 4 um). A 36 mm frame 6,000 pixels wide has 6 um pixels.

No published measurement exists for halation, so it can only be checked against one real CineStill 800T photo. The glow's colour agrees.

## Compared with other open-source film simulations

Average distance from the manufacturers' published figures, tested on 2026-12-20. Lower is better. In brackets: how many films could be tested, and the worst one.

| | Silverfox | [spektrafilm](https://github.com/andreavolpato/spektrafilm) 0.3.4 | [fotufilm](https://github.com/DhaliwalX/fotufilm-engine) (film data only) |
|---|---|---|---|
| Density curves, % of range | **0.2** (9, worst 0.4) | 1.7 (9, worst 2.6) | 1.2 (8, worst 2.6) |
| Light sensitivity, % | taken from the same sheets | 6.8 (9, worst 34); without Portra 400: 3.4 | 4.7 (5, worst 6.9) |
| Dye colours, % of peak | taken from the same sheets | 5.1 (4, worst 6.7) | 1.8 (2, worst 2.8) |
| Sharpness, points of 100 | **0.8** (14, worst 2.0) | 8.6 (14, worst 14.5) | 4.2 (9, worst 10.1) |
| Grain, % | **1.1** (10, worst 3.7) | 36 (10, worst 75) | not run |
| Real photographed colour chart, a*b* units | **4.5**; 5.1 on patches left out of its fit | 9.1 | not run |
| The same chart from an ordinary RGB photo | **11.2** | 12.9 | not run |
| Development time and temperature | any, simulated | no; two push curves for Portra 800 | fixed push and pull steps, mostly estimated |

Read this with care:

- **The test favours Silverfox.** It was built from these same published figures, so most rows show how closely it was fitted, not how well it predicts film nobody measured. The layer interaction was fitted to this very chart. The fairest single number is 5.1 against 9.1. Silverfox's author also wrote the test.
- **The others aim at something else.** spektrafilm uses one sharpness and one grain setting for every film on purpose and leaves them to the user; its code calls its grain a very simple model. Silverfox's paper and slide data, and several of its films, come from spektrafilm.
- **fotufilm's engine was not run**, because it does not build on Windows. Its files were graded, and where its blur and layer effects could be combined in two ways it got the better one. Its documents report grain at 0.86 to 1.21 times the published figure.
- **Looks were not judged**, nor was halation, for which nothing is published.
- Versions: spektrafilm commit 3bb2c2d, fotufilm commit 3183d06, both with default settings. Repeat it with `filmprof/compare_engines.py`; every film's score is in `sources/digitised/engine_comparison.json`.

Other projects found but not tested: Lamphouse, Fixer and FilmLab (small projects), OpenEmulsion (creative looks without film data), Filmulator (no film stocks) and RawTherapee's film looks (lookup tables).

## What is measured and what is estimated

| Part | Source |
|---|---|
| Colour negative density curves | Kodak: the sheets' vector charts, read through the bands of a real densitometer. Others: spektrafilm |
| Colour paper curves, other sensitivities and dyes | Manufacturer sheets, through spektrafilm. Vision3 250D and Verita get the mean dye correction of the three Vision3 films with printed dye curves |
| Black-and-white curves, push curves, sensitivities | Kodak and Ilford sheets, read from the PDF's vector paths |
| Grain | Published rms granularity: every exposure for the four Vision3 films, one figure for E100, Tri-X, T-MAX and the Fuji films. Portra, Ektar, Gold and UltraMax: Kodak's Print Grain Index, put on the rms scale with two Kodak patents. C200 uses Superia 200's figure. Not published, so borrowed or scaled: Verita 200D and the Ilford films. Kodachrome 64's 10 is the commonly quoted figure, not confirmed |
| Sharpness (light scatter) | Published MTF curves, per layer for Kodak, one visual curve for Fuji. Gold, UltraMax, Verita and Kodachrome borrow a relative's. Ilford: estimate |
| Layer interaction, negative films | Fitted to the measured print of a ColorChecker on Vision 500T (US 5,985,529), printed at Kodak's laboratory aim density. Gold, UltraMax, Ektar, C200 and X-TRA: its split between layers with the strength measured on two consumer films in US 6,696,232. Slide films: estimate |
| Halation | Calculated: what the crystals and the orange mask let through, reflection at the back of the base at every angle, repeated bounces. Antihalation silver from US 5,318,885 and 6,696,232. Assumed: reflection of the undeveloped emulsion (35 %), the pressure plate (5 %) and rem-jet (1 %) |
| Development | A law for single crystals, see below |
| Crystal sizes, counts and layers | Inferred, see below. Real recipes are trade secrets |
| Dye diffusion (1 um) | Starting estimate |
| "Lab scan (generic)", "500T without rem-jet", "500T blue glow (imaginary)" | Designed for Silverfox, not fitted to a real scanner or film |

## How development works

Developer, time, temperature and agitation are free. `core/src/chemistry.rs` and `filmprof/chemistry.py` hold the same law:

1. A crystal starts to develop at a random moment, sooner the more photons it caught. Longer development lets crystals with fewer photons in, so speed and fog rise.
2. Once started it turns to silver, ever slower as it is used up. Longer development gives more silver and dye per crystal, so contrast and grain rise.
3. Temperature, agitation and developer set the speed of the clock.

`python filmprof/chemistry.py` fits and tests it. Two things are weaker than the rest. The E-6 first developer is set so that 8 minutes gain one stop, as Kodak says, and its temperature response is assumed. C-41 temperature comes from the chart of one kit maker. Colours shifting because a bottom layer develops late is not simulated.

## How the crystals are worked out

1. A crystal becomes developable after absorbing 6 photons. They arrive at random, so a film's published curve is really a list of crystal sizes, and can be read as one.
2. The published grain then says how many crystals there are.
3. Developed crystals compete for the coupler around them, so dye clouds merge instead of adding up.

`python filmprof/crystals.py` tests this on two 400-speed Kodak films whose full recipes and measurements are printed in US patent 6,696,232. Given only the recipe, the red and green layers come out within 0.2 log exposure of the measured speed (mean error -0.03, spread 0.07; a stop is 0.3). Grain is 6 % high, 7 % low and 8 % high for three layers and 79 % high for the fourth. The blue layers fail: their thick crystals come out about 1.5 to 2 stops too slow.

`--crystals` and `filmprof/develop.py` develop these crystals one by one, and balance the print on a grey card. Their density meets the published curve within 0.02. Their grain is within about 10 % of the published figure, except in the deepest shadows, where it comes out up to a quarter too fine.

Silver weight is never an input. The films come out at about 2 to 13 g/m2 (Superia X-TRA 400 at 20 is the exception); the patent's printed recipes contain 6.7 and 7.5.

## Where this differs from the spec

- **Print balance** is solved as one exposure offset per paper layer, not as lamp time plus yellow and magenta filters. The paper curves in use are already centred on a printed mid grey, so absolute filter numbers cannot be recovered. The yellow and magenta controls still act as real filters.
- **Layer interaction** comes from measurements for negative films. Part of it acts on the spot and part spreads sideways, which is what the MTF curves need. Slides keep the spec's 0.15, scaled down for their steeper curves. If the slider or long development asks for more than a curve allows, the engine uses the largest stable amount.
- **Scatter** uses the measured MTF curve itself instead of a Gaussian.
- **Push and pull** are real development times instead of a change of slope.
- **Print film** puts a grey card at visual density 1.0, as Kodak's laboratory aim asks, so cinema prints are darker than paper prints. Paper keeps L* 50.
- **Grain** follows coupler exhaustion instead of the spec's uniformity, and includes the crystals that develop without light.
- **Partly clipped RAW highlights** are rebuilt from the channels that are not clipped.
- **"Print neutral for"** is new: daylight, the film's own light, or the light the camera measured. Daylight is the default, so tungsten film does not turn daylight photos blue.
- **Colour negative films** use the generic lab scan by default. The papers are a choice.

Not built yet: scene light chosen by the user (4.1), viewing under anything but D50, crystal counting at extreme enlargement (4.5), and the calibration fitting in section 7.

## Linux on x86_64

The command-line program runs without a display or graphics driver. The desktop app has a few extra requirements.

- An X11 or Wayland session. On Ubuntu, X11 also needs `libxkbcommon-x11-0`.
- A graphics driver with compute shader and storage buffer support. Use the Vulkan loader (`libvulkan1` on Ubuntu) and the Vulkan driver for your GPU. An OpenGL-only setup may fail to draw the film.
- For open and save dialogs, `xdg-desktop-portal` with a file chooser for your desktop (such as `xdg-desktop-portal-gtk`). If the portal is unavailable, the app tries `zenity`.

### From GitHub Actions

Download the `silverfox-linux-x86_64` artifact from a run of the `build` workflow. Unzip it, then run these commands in the folder containing the tar file.

```sh
tar -xf silverfox-linux-x86_64.tar
cd silverfox-linux-x86_64
./silverfox-cli list
./silverfox
```

Keep `profiles/` with the two programs. The build uses Ubuntu 24.04 and may need a newer glibc than your distribution provides. If so, build from source.

### From source

Install current stable Rust and Cargo with [rustup](https://rustup.rs/). On Ubuntu 24.04, these commands install the build tools and libraries.

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libfontconfig-dev libwayland-dev libx11-dev libxkbcommon-dev
```

Build and run from the repository root so both programs can find the included film and print profiles.

```sh
cargo build --release --workspace
./target/release/silverfox-cli list
./target/release/silverfox
```

To open a photo directly, run `./target/release/silverfox /path/to/photo.nef`. For just the command-line program, build with `cargo build --release -p silverfox-core --bin silverfox-cli`.

The `build` workflow checks the engine on Windows and Linux, then builds, packs and tests the app on each system. The app's shader comparison runs on a simulated graphics card (Mesa's software Vulkan on Linux, Direct3D 12 WARP on Windows), and the workflow fails if it did not run. These headless checks do not exercise the desktop window, file dialogs or your GPU driver.

## Develop

- `core/`: the engine and command-line program (Rust). `cargo test --release -p silverfox-core` runs the checks from section 8 of the spec.
- `app/`: the desktop app (egui on wgpu). GitHub Actions builds both programs for Windows and Linux x86_64.
- `filmprof/`: builds the profiles (Python with numpy, scipy, Pillow). `from_spektrafilm.py`, `from_sheets.py` and `scan_profile.py` write `profiles/`, `make_data.py` writes the CIE table. `from_sheets.py`, `measured.py` and `colour_sheets.py` need the PDFs, which are not in the repo.
- `filmprof/measured.py` and `filmprof/colour_sheets.py`: digitise sharpness, grain, density, sensitivity and dyes from the colour sheets. `filmprof/crystals.py` turns them into crystals.
- `filmprof/fidelity.py`: scores every film against its published measurements. `filmprof/chart.py`: against the real colour chart.
- `filmprof/develop.py PHOTO FILM OUT.jpg`: develops the whole frame from every crystal, tens of billions of them, and prints it through the dye clouds. Takes minutes. `check` compares its density and grain with the published figures.
- `filmprof/live.py`: follows the crystals through the development; `python filmprof/live.py sample` renews the numbers `live.rs` is tested against. `filmprof/crystal_counts.py` works out how many crystals each film needs for its published grain.
- `filmprof/microscope.py`: shows the crystals, photons and dye clouds in a tiny patch of a photo.
- `filmprof/reference.py`: an independent, slow version of the whole simulation. `python filmprof/reference.py vectors` writes the numbers the Rust tests compare against.
